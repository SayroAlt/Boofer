//! Boofer Workspace: conversations with one or several agents, streamed, stored locally.
//! Routing follows the contract (§ 5.5): @mentions choose who answers, an agent's own
//! @mention hands over to another one, up to `maxMentionHops`.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::approvals::{self, NewApproval};
use super::connectors::{CancelToken, ChatRole, ChatTurn, TurnEvent, TurnOutcome, TurnRequest};
use super::error::{BooferError, ErrorCode, NextResult};
use super::events;
use super::hub::Hub;
use super::types::*;
use super::util::{clip, new_id, now_ms, safe_arg};

pub const MAX_MESSAGE: usize = 100_000;
const TURN_TIMEOUT: Duration = Duration::from_secs(1800);

/// Hosts an external conversation link may point to.
pub const LINK_HOSTS: &[&str] = &[
    "claude.ai", "chatgpt.com", "chat.openai.com", "gemini.google.com", "aistudio.google.com", "grok.com",
    "perplexity.ai", "www.perplexity.ai", "chat.deepseek.com", "chat.mistral.ai", "copilot.microsoft.com",
];

fn default_alias(id: ConnectorId) -> &'static str {
    match id {
        ConnectorId::ClaudeCode => "claude",
        ConnectorId::Codex => "codex",
        ConnectorId::Antigravity => "antigravity",
        ConnectorId::AnthropicApi => "anthropic",
        ConnectorId::OpenaiCompatible => "local",
        ConnectorId::Manual => "manual",
    }
}

fn valid_alias(id: &str) -> bool {
    (1..=24).contains(&id.len()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && id != "all"
}

/// `@claude`, `@all`: the participant ids mentioned, in the order written, without repeats.
pub fn parse_mentions(text: &str, participants: &[Participant]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '@' || (i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '.')) {
            continue; // e-mail addresses, decorators like foo@bar
        }
        let name: String = chars[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == '-').collect::<String>().to_lowercase();
        let name = name.trim_end_matches('-').to_string();
        if name == "all" {
            for p in participants {
                if !out.contains(&p.id) {
                    out.push(p.id.clone());
                }
            }
        } else if participants.iter().any(|p| p.id == name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Checks participant specs against the connectors; gives each a unique alias.
pub fn build_participants(hub: &Hub, specs: &[ParticipantSpec], existing: &[Participant], project: Option<&str>) -> NextResult<Vec<Participant>> {
    let default_permission = hub.config().workspace.default_permission;
    let mut taken: Vec<String> = existing.iter().map(|p| p.id.clone()).collect();
    let mut out = Vec::new();
    for spec in specs {
        let info = hub.registry.cached_info(spec.connector_id).ok_or_else(|| {
            super::connectors::unavailable(spec.connector_id, ConnectorStatus::Error, "has not been detected yet")
        })?;
        if !info.has(Capability::Chat) {
            return Err(BooferError::new(ErrorCode::ConnectorUnsupported, format!("{} cannot take part in a conversation.", info.name))
                .with(serde_json::json!({ "connectorId": spec.connector_id, "capability": "chat" })));
        }
        if info.has(Capability::Tools) && project.is_none() {
            return Err(BooferError::invalid("projectPath", format!("{} works in a project folder: choose one.", info.name)));
        }
        if let Some(model) = &spec.model {
            safe_arg("model", model)?;
        }
        let permission = spec.permission.unwrap_or(default_permission);
        if info.has(Capability::Tools) && !info.permission_modes.contains(&permission) {
            return Err(BooferError::invalid("permission", format!("{} does not offer this permission mode.", info.name)));
        }
        let id = match &spec.id {
            Some(id) if !valid_alias(id) => return Err(BooferError::invalid("participants.id", "Use 1 to 24 lowercase letters, digits or dashes.")),
            Some(id) if taken.contains(id) => return Err(BooferError::invalid("participants.id", format!("@{id} is already in the conversation."))),
            Some(id) => id.clone(),
            None => {
                let base = default_alias(spec.connector_id);
                let mut candidate = base.to_string();
                let mut n = 2;
                while taken.contains(&candidate) {
                    candidate = format!("{base}-{n}");
                    n += 1;
                }
                candidate
            }
        };
        taken.push(id.clone());
        out.push(Participant {
            id,
            connector_id: spec.connector_id,
            model: spec.model.clone(),
            display_name: info.name.clone(),
            permission,
            external_session_id: None,
        });
    }
    Ok(out)
}

fn check_project(path: Option<&str>) -> NextResult<Option<String>> {
    match path.map(str::trim).filter(|p| !p.is_empty()) {
        None => Ok(None),
        Some(p) if Path::new(p).is_absolute() && Path::new(p).is_dir() => Ok(Some(p.to_string())),
        Some(_) => Err(BooferError::invalid("projectPath", "The project folder must be an existing absolute path.")),
    }
}

pub fn create(hub: &Hub, request: ConversationCreate) -> NextResult<Conversation> {
    if request.participants.is_empty() || request.participants.len() > 6 {
        return Err(BooferError::invalid("participants", "A conversation has 1 to 6 participants."));
    }
    let project = check_project(request.project_path.as_deref())?;
    let participants = build_participants(hub, &request.participants, &[], project.as_deref())?;
    let now = now_ms();
    let conversation = Conversation {
        id: new_id("conv"),
        kind: ConversationKind::Native,
        title: request.title.map(|t| clip(&t, 120)).filter(|t| !t.is_empty()).unwrap_or_else(|| "New conversation".into()),
        default_participant_id: participants.first().map(|p| p.id.clone()),
        participants,
        project_path: project,
        archived: false,
        pinned: false,
        source: None,
        run_id: None,
        capabilities: ConversationCapabilities { can_send: true, can_resume: true, can_export: true, can_delete: true },
        busy: false,
        message_count: 0,
        last_message_preview: None,
        created_at: now,
        updated_at: now,
    };
    hub.store.put_conversation(&conversation)?;
    hub.emit(events::CONVERSATION_UPDATED, &conversation);
    Ok(conversation)
}

/// A new message, appended and announced.
pub fn post(hub: &Hub, conversation_id: &str, author: MessageAuthor, text: &str, status: MessageStatus, reply_to: Option<String>, mentions: Vec<String>) -> NextResult<Message> {
    let message = Message {
        id: new_id("msg"),
        conversation_id: conversation_id.into(),
        seq: 0,
        author,
        text: text.into(),
        status,
        mentions,
        reply_to,
        tools: Vec::new(),
        usage: None,
        error: None,
        created_at: now_ms(),
        completed_at: if matches!(status, MessageStatus::Complete) { Some(now_ms()) } else { None },
    };
    let message = hub.store.append_message(message)?;
    hub.emit(events::MESSAGE, &message);
    Ok(message)
}

pub fn agent_author(p: &Participant) -> MessageAuthor {
    MessageAuthor { kind: AuthorKind::Agent, participant_id: Some(p.id.clone()), connector_id: Some(p.connector_id), model: p.model.clone() }
}

/// Where a streamed turn reports to.
pub struct TurnSink<'a> {
    pub hub: &'a Hub,
    pub conversation_id: String,
    pub participant_id: String,
    pub connector_id: ConnectorId,
    pub run_id: Option<String>,
    pub mission_id: Option<String>,
}

/// Runs one agent turn into `message` (already posted, `pending`): deltas, tools and activity
/// are streamed as events, the message is saved as it grows and finished at the end.
pub fn stream_turn(sink: &TurnSink, mut message: Message, request: &TurnRequest, cancel: &CancelToken) -> (Message, NextResult<TurnOutcome>) {
    let hub = sink.hub;
    let activity = |state: SessionState, detail: Option<String>, tool: Option<String>| AgentActivity {
        conversation_id: Some(sink.conversation_id.clone()),
        run_id: sink.run_id.clone(),
        mission_id: sink.mission_id.clone(),
        participant_id: sink.participant_id.clone(),
        connector_id: sink.connector_id,
        state,
        detail,
        tool,
        at: now_ms(),
    };
    hub.emit(events::AGENT_ACTIVITY, &activity(SessionState::Starting, None, None));
    let outcome = hub.registry.usable(sink.connector_id, Capability::Chat).and_then(|(connector, _)| {
        let settings = hub.settings(sink.connector_id);
        let mut seq = 0u32;
        let mut saved = Instant::now();
        connector.run_turn(request, &settings, &mut |event| match event {
            TurnEvent::Session(_) => {}
            TurnEvent::Activity { state, detail, tool } => hub.emit(events::AGENT_ACTIVITY, &activity(state, detail, tool)),
            TurnEvent::Delta(text) => {
                message.text.push_str(&text);
                message.status = MessageStatus::Streaming;
                hub.emit(events::MESSAGE_DELTA, &MessageDelta { conversation_id: message.conversation_id.clone(), message_id: message.id.clone(), seq, text });
                seq += 1;
                if saved.elapsed() > Duration::from_secs(1) {
                    let _ = hub.store.put_message(&message);
                    saved = Instant::now();
                }
            }
            TurnEvent::ToolStarted(tool) => {
                message.tools.push(tool);
                let _ = hub.store.put_message(&message);
            }
            TurnEvent::ToolFinished { ok } => {
                if let Some(t) = message.tools.iter_mut().rev().find(|t| t.status == ToolStatus::Running) {
                    t.status = if ok { ToolStatus::Ok } else { ToolStatus::Error };
                }
            }
        }, cancel)
    });
    for tool in message.tools.iter_mut().filter(|t| t.status == ToolStatus::Running) {
        tool.status = if outcome.is_ok() { ToolStatus::Ok } else { ToolStatus::Error };
    }
    message.completed_at = Some(now_ms());
    let final_state = match &outcome {
        Ok(out) => {
            if !out.text.trim().is_empty() {
                message.text = out.text.clone();
            }
            message.status = MessageStatus::Complete;
            message.author.model = out.model.clone().or(message.author.model.take());
            message.usage = Some(MessageUsage { input_tokens: out.usage.input_tokens, output_tokens: out.usage.output_tokens, cost_usd: out.usage.cost_usd });
            SessionState::Done
        }
        Err(e) if e.code == ErrorCode::Cancelled => {
            message.status = MessageStatus::Cancelled;
            message.error = Some(e.clone());
            SessionState::Cancelled
        }
        Err(e) => {
            message.status = MessageStatus::Error;
            message.error = Some(e.clone());
            SessionState::Error
        }
    };
    let _ = hub.store.put_message(&message);
    hub.emit(events::MESSAGE_DONE, &message);
    hub.emit(events::AGENT_ACTIVITY, &activity(final_state, None, None));
    (message, outcome)
}

fn speaker(m: &Message, conversation: &Conversation) -> String {
    match m.author.kind {
        AuthorKind::User => "User".into(),
        AuthorKind::System => "Boofer".into(),
        AuthorKind::Agent => {
            let id = m.author.participant_id.clone().unwrap_or_default();
            let name = conversation.participants.iter().find(|p| p.id == id).map_or(id.clone(), |p| p.display_name.clone());
            format!("{name} (@{id})")
        }
    }
}

fn preamble(conversation: &Conversation, me: &Participant) -> Option<String> {
    if conversation.participants.len() < 2 {
        return None;
    }
    let others: Vec<String> = conversation
        .participants
        .iter()
        .filter(|p| p.id != me.id)
        .map(|p| format!("@{} ({})", p.id, p.display_name))
        .collect();
    Some(format!(
        "You are {} (@{}) in a group conversation in Boofer with the user and: {}. Messages from the others are prefixed with their name. \
         To hand something to another participant, mention them with their @name; otherwise answer the user directly.",
        me.display_name,
        me.id,
        others.join(", ")
    ))
}

/// The prompt (and, for APIs, the history) for `me`'s next turn. Agents with their own session
/// get only what happened since they last spoke; the others get the conversation as chat turns.
pub fn build_turn(hub: &Hub, conversation: &Conversation, me: &Participant, before_seq: u32) -> NextResult<(String, Vec<ChatTurn>, Option<String>)> {
    let (all, _) = hub.store.list_messages(&conversation.id, Some(before_seq), 1000)?;
    let all: Vec<Message> = all.into_iter().filter(|m| m.status == MessageStatus::Complete && !m.text.trim().is_empty()).collect();
    let mine = |m: &Message| m.author.participant_id.as_deref() == Some(me.id.as_str()) && m.author.kind == AuthorKind::Agent;
    let last_mine = all.iter().rposition(mine);
    let new: Vec<&Message> = all.iter().skip(last_mine.map_or(0, |i| i + 1)).collect();
    let group = conversation.participants.len() > 1;
    let line = |m: &Message| if group || m.author.kind != AuthorKind::User { format!("{}: {}", speaker(m, conversation), m.text) } else { m.text.clone() };
    let prompt = new.iter().map(|m| line(m)).collect::<Vec<_>>().join("\n\n");
    let info = hub.registry.cached_info(me.connector_id);
    let has_session = info.as_ref().is_some_and(|i| i.has(Capability::Resume)) && me.external_session_id.is_some();
    let is_api = info.as_ref().is_some_and(|i| i.kind == ConnectorKind::Api);
    let mut history = Vec::new();
    let mut prompt = prompt;
    if is_api {
        // Each earlier message as a chat turn; consecutive non-own turns merged.
        for m in all.iter().take(last_mine.map_or(0, |i| i + 1)) {
            let role = if mine(m) { ChatRole::Assistant } else { ChatRole::User };
            let text = if role == ChatRole::Assistant { m.text.clone() } else { line(m) };
            match history.last_mut() {
                Some(ChatTurn { role: r, text: t }) if *r == role => {
                    t.push_str("\n\n");
                    t.push_str(&text);
                }
                _ => history.push(ChatTurn { role, text }),
            }
        }
    } else if !has_session && last_mine.is_some() {
        // The agent lost its session: give it the whole conversation again.
        prompt = format!(
            "Conversation so far:\n\n{}",
            all.iter().map(|m| line(m)).collect::<Vec<_>>().join("\n\n")
        );
    }
    let system = preamble(conversation, me);
    let system = if has_session { None } else { system };
    Ok((prompt, history, system))
}

pub fn send(hub: &Arc<Hub>, request: SendRequest) -> NextResult<SendAccepted> {
    let conversation = hub.conversation(&request.conversation_id)?;
    if !conversation.capabilities.can_send {
        return Err(BooferError::new(ErrorCode::ReadOnly, "This conversation can only be read."));
    }
    let text = request.text.trim().to_string();
    if text.is_empty() || text.chars().count() > MAX_MESSAGE {
        return Err(BooferError::invalid("text", format!("A message has 1 to {MAX_MESSAGE} characters.")));
    }
    if hub.is_busy(&conversation.id) {
        return Err(BooferError::new(ErrorCode::Busy, "An agent is still answering in this conversation."));
    }
    let mut mentions = parse_mentions(&text, &conversation.participants);
    let responders: Vec<String> = if mentions.is_empty() {
        conversation.default_participant_id.clone().or_else(|| conversation.participants.first().map(|p| p.id.clone())).into_iter().collect()
    } else {
        mentions.clone()
    };
    if responders.is_empty() {
        return Err(BooferError::conflict("This conversation has no participant to answer."));
    }
    for id in &responders {
        let p = conversation.participants.iter().find(|p| &p.id == id).expect("checked");
        hub.registry.usable(p.connector_id, Capability::Chat)?;
    }
    let mut text = text;
    if let Some(mode) = request.enhance {
        let first = conversation.participants.iter().find(|p| p.id == responders[0]).expect("checked");
        let family = match first.connector_id {
            ConnectorId::ClaudeCode | ConnectorId::AnthropicApi => TargetFamily::Claude,
            ConnectorId::Codex => TargetFamily::Gpt,
            _ => TargetFamily::Generic,
        };
        let req = EnhanceRequest {
            text: text.clone(),
            mode,
            target: EnhanceTarget { family, model: first.model.clone(), connector_id: Some(first.connector_id) },
            answers: vec![],
            provider: "local".into(),
            context: Some(EnhanceContext { project: conversation.project_path.clone(), files: vec![] }),
        };
        struct Local;
        impl super::enhance::EnhanceBackend for Local {
            fn pick(&self, _: &str) -> Result<Option<ConnectorId>, String> {
                Ok(None)
            }
            fn ask(&self, _: ConnectorId, _: &str) -> NextResult<(String, Option<String>)> {
                Err(BooferError::internal("local only"))
            }
        }
        if let Ok(EnhanceResult { prompt: Some(p), status: EnhanceStatus::Done, .. }) = super::enhance::run(&req, &Local) {
            text = p;
            mentions = parse_mentions(&request.text, &conversation.participants);
        }
    }
    let cancel = CancelToken::default();
    {
        let mut busy = hub.busy.lock().unwrap();
        if busy.contains_key(&conversation.id) {
            return Err(BooferError::new(ErrorCode::Busy, "An agent is still answering in this conversation."));
        }
        busy.insert(conversation.id.clone(), cancel.clone());
    }
    let started = (|| -> NextResult<(Message, Vec<(String, Message)>)> {
        let user = post(hub, &conversation.id, MessageAuthor { kind: AuthorKind::User, participant_id: None, connector_id: None, model: None }, &text, MessageStatus::Complete, None, mentions)?;
        if conversation.title == "New conversation" {
            let mut c = hub.store.get_conversation(&conversation.id)?.expect("exists");
            c.title = clip(request.text.lines().next().unwrap_or("Conversation"), 60);
            hub.store.put_conversation(&c)?;
        }
        let mut queue = Vec::new();
        for id in &responders {
            let p = conversation.participants.iter().find(|p| &p.id == id).expect("checked");
            let placeholder = post(hub, &conversation.id, agent_author(p), "", MessageStatus::Pending, Some(user.id.clone()), vec![])?;
            queue.push((id.clone(), placeholder));
        }
        Ok((user, queue))
    })();
    let (user, queue) = match started {
        Ok(v) => v,
        Err(e) => {
            hub.busy.lock().unwrap().remove(&conversation.id);
            return Err(e);
        }
    };
    let accepted = SendAccepted { user_message: user, agent_message_ids: queue.iter().map(|(_, m)| m.id.clone()).collect() };
    hub.publish_conversation(&conversation.id);
    let hub = hub.clone();
    let conversation_id = conversation.id.clone();
    std::thread::spawn(move || {
        run_queue(&hub, &conversation_id, queue, &cancel, None);
        hub.busy.lock().unwrap().remove(&conversation_id);
        hub.publish_conversation(&conversation_id);
    });
    Ok(accepted)
}

/// Answers each queued participant in turn, following agents' own @mentions.
fn run_queue(hub: &Arc<Hub>, conversation_id: &str, mut queue: Vec<(String, Message)>, cancel: &CancelToken, permission_override: Option<PermissionMode>) {
    let max_hops = hub.config().workspace.max_mention_hops;
    let mut hops = 0u32;
    let mut i = 0;
    while i < queue.len() {
        let (participant_id, placeholder) = queue[i].clone();
        i += 1;
        if cancel.is_cancelled() {
            finish_cancelled(hub, placeholder);
            continue;
        }
        let Ok(conversation) = hub.conversation(conversation_id) else { return };
        let Some(me) = conversation.participants.iter().find(|p| p.id == participant_id).cloned() else {
            finish_cancelled(hub, placeholder);
            continue;
        };
        let answer = match turn_for(hub, &conversation, &me, placeholder.clone(), cancel, permission_override, None) {
            Ok(m) => m,
            Err(e) => {
                let mut m = placeholder;
                m.status = MessageStatus::Error;
                m.error = Some(e);
                m.completed_at = Some(now_ms());
                let _ = hub.store.put_message(&m);
                hub.emit(events::MESSAGE_DONE, &m);
                continue;
            }
        };
        if answer.status != MessageStatus::Complete {
            continue;
        }
        // The agent handed over to someone else.
        for other in answer.mentions.iter().filter(|m| **m != me.id) {
            let already = queue[i..].iter().any(|(id, _)| id == other);
            if already || hops >= max_hops {
                continue;
            }
            let Some(p) = conversation.participants.iter().find(|p| &p.id == other) else { continue };
            if hub.registry.usable(p.connector_id, Capability::Chat).is_err() {
                continue;
            }
            if let Ok(placeholder) = post(hub, conversation_id, agent_author(p), "", MessageStatus::Pending, Some(answer.id.clone()), vec![]) {
                hops += 1;
                queue.push((other.clone(), placeholder));
            }
        }
    }
}

fn finish_cancelled(hub: &Hub, mut m: Message) {
    m.status = MessageStatus::Cancelled;
    m.error = Some(BooferError::cancelled());
    m.completed_at = Some(now_ms());
    let _ = hub.store.put_message(&m);
    hub.emit(events::MESSAGE_DONE, &m);
}

/// One participant's turn into `placeholder`; records its session id and asks for more rights
/// when its connector refused tools.
fn turn_for(
    hub: &Arc<Hub>,
    conversation: &Conversation,
    me: &Participant,
    placeholder: Message,
    cancel: &CancelToken,
    permission_override: Option<PermissionMode>,
    prompt_override: Option<String>,
) -> NextResult<Message> {
    let (prompt, history, system) = build_turn(hub, conversation, me, placeholder.seq)?;
    let request = TurnRequest {
        prompt: prompt_override.unwrap_or(prompt),
        system,
        model: me.model.clone(),
        cwd: conversation.project_path.as_ref().map(Into::into),
        permission: permission_override.unwrap_or(me.permission),
        resume: me.external_session_id.clone(),
        history,
        timeout: TURN_TIMEOUT,
        max_budget_usd: None,
    };
    let sink = TurnSink {
        hub,
        conversation_id: conversation.id.clone(),
        participant_id: me.id.clone(),
        connector_id: me.connector_id,
        run_id: None,
        mission_id: None,
    };
    let (mut message, outcome) = stream_turn(&sink, placeholder, &request, cancel);
    if let Ok(out) = &outcome {
        message.mentions = parse_mentions(&message.text, &conversation.participants).into_iter().filter(|m| *m != me.id).collect();
        hub.store.put_message(&message)?;
        if let Some(session) = &out.session_id {
            let mut c = hub.store.get_conversation(&conversation.id)?.ok_or_else(|| BooferError::not_found("conversation", &conversation.id))?;
            if let Some(p) = c.participants.iter_mut().find(|p| p.id == me.id) {
                p.external_session_id = Some(session.clone());
            }
            hub.store.put_conversation(&c)?;
        }
        let can_write = hub.registry.cached_info(me.connector_id).is_some_and(|i| i.permission_modes.contains(&PermissionMode::WorkspaceWrite));
        if !out.denied_tools.is_empty() && request.permission == PermissionMode::ReadOnly && can_write {
            approvals::request(hub, NewApproval {
                kind: ApprovalKind::PermissionEscalation,
                title: format!("{} wants to change files", me.display_name),
                detail: format!(
                    "In \"{}\", @{} was refused: {}. Allow runs one more turn where it may edit files in {}.",
                    conversation.title,
                    me.id,
                    out.denied_tools.join(", "),
                    conversation.project_path.as_deref().unwrap_or("the project")
                ),
                run_id: None,
                mission_id: None,
                conversation_id: Some(conversation.id.clone()),
                connector_id: Some(me.connector_id),
                data: Some(serde_json::json!({ "participantId": me.id, "messageId": message.id, "tools": out.denied_tools })),
            })?;
        }
    }
    Ok(message)
}

/// The user allowed (or refused) more rights for a conversation turn.
pub fn on_escalation_decided(hub: &Arc<Hub>, approval: &Approval) {
    if approval.status != ApprovalStatus::Allowed {
        return;
    }
    let (Some(conversation_id), Some(participant_id)) =
        (approval.conversation_id.clone(), approval.data.as_ref().and_then(|d| d["participantId"].as_str()).map(String::from))
    else {
        return;
    };
    let Ok(conversation) = hub.conversation(&conversation_id) else { return };
    let Some(me) = conversation.participants.iter().find(|p| p.id == participant_id).cloned() else { return };
    let cancel = CancelToken::default();
    {
        let mut busy = hub.busy.lock().unwrap();
        if busy.contains_key(&conversation_id) {
            return;
        }
        busy.insert(conversation_id.clone(), cancel.clone());
    }
    let hub = hub.clone();
    std::thread::spawn(move || {
        let note = post(&hub, &conversation_id, MessageAuthor { kind: AuthorKind::System, participant_id: None, connector_id: None, model: None },
            &format!("You allowed @{} to edit files for one turn.", me.id), MessageStatus::Complete, None, vec![]);
        if let Ok(note) = note {
            if let Ok(placeholder) = post(&hub, &conversation_id, agent_author(&me), "", MessageStatus::Pending, Some(note.id), vec![]) {
                let prompt = "The user granted you permission to edit files in the project. Continue the task you were refused, then summarise what you changed.".to_string();
                let _ = turn_for(&hub, &conversation, &me, placeholder, &cancel, Some(PermissionMode::WorkspaceWrite), Some(prompt));
            }
        }
        hub.busy.lock().unwrap().remove(&conversation_id);
        hub.publish_conversation(&conversation_id);
    });
}

pub fn cancel(hub: &Hub, id: &str) -> NextResult<()> {
    hub.conversation(id)?;
    if let Some(token) = hub.busy.lock().unwrap().get(id) {
        token.cancel();
    }
    Ok(())
}

pub fn update(hub: &Hub, id: &str, patch: ConversationPatch) -> NextResult<Conversation> {
    let mut c = hub.conversation(id)?;
    if let Some(title) = patch.title {
        let title = clip(&title, 120);
        if title.is_empty() {
            return Err(BooferError::invalid("title", "The title is empty."));
        }
        c.title = title;
    }
    if let Some(archived) = patch.archived {
        c.archived = archived;
    }
    if let Some(pinned) = patch.pinned {
        c.pinned = pinned;
    }
    let changes_people = !patch.add_participants.is_empty() || !patch.remove_participant_ids.is_empty();
    if changes_people {
        if c.kind != ConversationKind::Native || c.run_id.is_some() {
            return Err(BooferError::conflict("Only your own conversations can change participants."));
        }
        if hub.is_busy(id) {
            return Err(BooferError::new(ErrorCode::Busy, "Wait for the current answer first."));
        }
        c.participants.retain(|p| !patch.remove_participant_ids.contains(&p.id));
        let added = build_participants(hub, &patch.add_participants, &c.participants, c.project_path.as_deref())?;
        c.participants.extend(added);
        if c.participants.is_empty() || c.participants.len() > 6 {
            return Err(BooferError::invalid("participants", "A conversation has 1 to 6 participants."));
        }
        if c.default_participant_id.as_ref().is_some_and(|d| !c.participants.iter().any(|p| &p.id == d)) {
            c.default_participant_id = c.participants.first().map(|p| p.id.clone());
        }
    }
    if let Some(default) = patch.default_participant_id {
        if !c.participants.iter().any(|p| p.id == default) {
            return Err(BooferError::invalid("defaultParticipantId", format!("@{default} is not in the conversation.")));
        }
        c.default_participant_id = Some(default);
    }
    c.updated_at = now_ms();
    hub.store.put_conversation(&c)?;
    let c = hub.conversation(id)?;
    hub.emit(events::CONVERSATION_UPDATED, &c);
    Ok(c)
}

pub fn delete(hub: &Hub, id: &str) -> NextResult<()> {
    let c = hub.conversation(id)?;
    if hub.is_busy(id) {
        return Err(BooferError::new(ErrorCode::Busy, "Stop the current answer first."));
    }
    if let Some(run_id) = &c.run_id {
        if hub.store.get_run(run_id)?.is_some() {
            return Err(BooferError::conflict("This is the transcript of a run: delete the run instead."));
        }
    }
    hub.store.delete_conversation(id)?;
    Ok(())
}

fn date(ms: i64) -> String {
    // UTC, without a date library: days since 1970 → civil date (Howard Hinnant's algorithm).
    let secs = ms.div_euclid(1000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

fn file_safe(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() { "conversation".into() } else { clip(&s, 80).trim_end_matches('…').to_string() }
}

pub fn export(hub: &Hub, id: &str, format: &str, save: bool) -> NextResult<ExportResult> {
    let c = hub.conversation(id)?;
    let (messages, _) = hub.store.list_messages(id, None, 100_000)?;
    let (content, ext, mime) = match format {
        "json" => (serde_json::to_string_pretty(&serde_json::json!({ "conversation": c, "messages": messages }))?, "json", "application/json"),
        "markdown" => {
            let mut md = format!("# {}\n\n", c.title);
            let who: Vec<String> = c.participants.iter().map(|p| format!("{} (@{})", p.display_name, p.id)).collect();
            md += &format!("_{} · {} · {}_\n\n", serde_json::to_value(c.kind)?.as_str().unwrap_or(""), if who.is_empty() { "link".into() } else { who.join(", ") }, date(c.created_at));
            if let Some(url) = c.source.as_ref().and_then(|s| s.url.as_deref()) {
                md += &format!("Link: <{url}>\n\n");
            }
            for m in &messages {
                md += &format!("### {} · {}\n\n{}\n\n", speaker(m, &c), date(m.created_at), if m.text.is_empty() { "_(no text)_" } else { m.text.as_str() });
                if !m.tools.is_empty() {
                    md += &m.tools.iter().map(|t| format!("> {} — {}\n", t.name, t.summary)).collect::<String>();
                    md += "\n";
                }
            }
            (md, "md", "text/markdown")
        }
        _ => return Err(BooferError::invalid("format", "Use \"markdown\" or \"json\".")),
    };
    let file_name = format!("{}.{ext}", file_safe(&c.title));
    let saved_path = if save {
        let dir = hub.export_dir.clone().ok_or_else(|| BooferError::new(ErrorCode::Storage, "No Downloads folder was found."))?;
        std::fs::create_dir_all(&dir).map_err(|e| BooferError::new(ErrorCode::Storage, e.to_string()))?;
        let mut path = dir.join(&file_name);
        let mut n = 2;
        while path.exists() {
            path = dir.join(format!("{} ({n}).{ext}", file_safe(&c.title)));
            n += 1;
        }
        std::fs::write(&path, &content).map_err(|e| BooferError::new(ErrorCode::Storage, e.to_string()))?;
        Some(path.to_string_lossy().into_owned())
    } else {
        None
    };
    Ok(ExportResult { file_name, mime: mime.into(), content, saved_path })
}

/// The host of an https link to a known AI chat site, or the contract's error.
pub fn add_link_check(url: &str) -> NextResult<String> {
    let host = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .filter(|h| !h.contains('@') && !h.contains(':'))
        .map(str::to_lowercase)
        .filter(|h| LINK_HOSTS.contains(&h.as_str()))
        .ok_or_else(|| BooferError::invalid("url", "Only https links to a known AI chat site are accepted."))?;
    if url.chars().any(|c| c.is_whitespace() || c == '"' || c.is_control()) || url.len() > 2000 {
        return Err(BooferError::invalid("url", "This link is not valid."));
    }
    Ok(host)
}

pub fn add_link(hub: &Hub, request: LinkCreate) -> NextResult<Conversation> {
    let url = request.url.trim();
    let host = add_link_check(url)?;
    if let Some(existing) = hub.store.conversation_by_external(request.connector_id.unwrap_or(ConnectorId::Manual), url)? {
        return hub.conversation(&existing);
    }
    let now = now_ms();
    let c = Conversation {
        id: new_id("conv"),
        kind: ConversationKind::External,
        title: request.title.map(|t| clip(&t, 120)).filter(|t| !t.is_empty()).unwrap_or(host),
        participants: vec![],
        default_participant_id: None,
        project_path: None,
        archived: false,
        pinned: false,
        source: Some(ConversationSource { connector_id: request.connector_id.unwrap_or(ConnectorId::Manual), external_id: url.into(), path: None, url: Some(url.into()) }),
        run_id: None,
        capabilities: ConversationCapabilities { can_send: false, can_resume: false, can_export: true, can_delete: true },
        busy: false,
        message_count: 0,
        last_message_preview: None,
        created_at: now,
        updated_at: now,
    };
    hub.store.put_conversation(&c)?;
    hub.emit(events::CONVERSATION_UPDATED, &c);
    Ok(c)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::next::config::Secrets;
    use crate::next::connectors::fake::{answer, Fake};
    use crate::next::connectors::{Connector, Registry, TurnOutcome};
    use crate::next::events::Recorder;
    use crate::next::store::Store;

    pub fn hub_with(connectors: Vec<Arc<dyn Connector>>) -> (Arc<Hub>, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        let hub = Hub::new(Store::open_in_memory().unwrap(), recorder.clone(), Registry::with(connectors), Secrets::load(None));
        hub.refresh_connectors();
        (hub, recorder)
    }

    pub fn wait_idle(hub: &Hub, id: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while hub.is_busy(id) {
            assert!(Instant::now() < deadline, "conversation still busy");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn project() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    fn spec(id: Option<&str>, connector: ConnectorId) -> ParticipantSpec {
        ParticipantSpec { id: id.map(String::from), connector_id: connector, model: None, permission: None }
    }

    #[test]
    fn mentions_are_parsed_in_order_without_emails() {
        let ps: Vec<Participant> = ["claude", "codex"].iter().map(|id| Participant {
            id: id.to_string(), connector_id: ConnectorId::ClaudeCode, model: None, display_name: id.to_string(),
            permission: PermissionMode::ReadOnly, external_session_id: None,
        }).collect();
        assert_eq!(parse_mentions("@codex then @claude, @codex again", &ps), vec!["codex", "claude"]);
        assert_eq!(parse_mentions("mail me@claude.dev or @nobody", &ps), Vec::<String>::new());
        assert_eq!(parse_mentions("@ALL look", &ps), vec!["claude", "codex"]);
        assert_eq!(parse_mentions("(@claude-)", &ps), vec!["claude"]);
    }

    #[test]
    fn a_conversation_streams_stores_and_resumes_the_agent_session() {
        let claude = Fake::new(ConnectorId::ClaudeCode, |req, n| answer(&format!("answer {n} to [{}]", req.prompt)));
        let (hub, rec) = hub_with(vec![claude.clone()]);
        let c = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::ClaudeCode)], project_path: Some(project()) }).unwrap();
        assert_eq!(c.participants[0].id, "claude");
        let accepted = send(&hub, SendRequest { conversation_id: c.id.clone(), text: "hello there".into(), enhance: None }).unwrap();
        assert_eq!(accepted.agent_message_ids.len(), 1);
        assert_eq!(send(&hub, SendRequest { conversation_id: c.id.clone(), text: "again".into(), enhance: None }).err().map(|e| e.code), Some(ErrorCode::Busy));
        wait_idle(&hub, &c.id);
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "second".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);

        let calls = claude.calls.lock().unwrap().clone();
        assert_eq!(calls[0].prompt, "hello there");
        assert_eq!(calls[0].resume, None);
        assert_eq!((calls[1].prompt.as_str(), calls[1].resume.as_deref()), ("second", Some("sess-1")));
        let detail = hub.store.list_messages(&c.id, None, 50).unwrap().0;
        assert_eq!(detail.len(), 4);
        assert_eq!(detail[1].text, "answer 0 to [hello there]");
        assert_eq!(detail[1].status, MessageStatus::Complete);
        assert_eq!(detail[1].usage.as_ref().unwrap().cost_usd, Some(0.01));
        let c = hub.conversation(&c.id).unwrap();
        assert_eq!(c.title, "hello there");
        assert_eq!(c.participants[0].external_session_id.as_deref(), Some("sess-1"));
        // Events: message, deltas in order, done.
        let deltas = rec.named(events::MESSAGE_DELTA);
        let first: Vec<u64> = deltas.iter().filter(|d| d["messageId"] == detail[1].id.as_str()).map(|d| d["seq"].as_u64().unwrap()).collect();
        assert_eq!(first, (0..first.len() as u64).collect::<Vec<_>>());
        assert!(rec.named(events::MESSAGE_DONE).iter().any(|m| m["id"] == detail[1].id.as_str() && m["status"] == "complete"));
    }

    #[test]
    fn a_group_routes_mentions_and_agents_hand_over() {
        let claude = Fake::new(ConnectorId::ClaudeCode, |_, n| answer(if n == 0 { "Found it. @codex can you check the cookie flags?" } else { "ok" }));
        let codex = Fake::new(ConnectorId::Codex, |req, n| {
            if n == 0 {
                assert!(req.prompt.contains("Fake claude-code (@claude): Found it."), "{}", req.prompt);
            }
            answer("Flags are fine.")
        });
        let (hub, _) = hub_with(vec![claude.clone(), codex.clone()]);
        let c = create(&hub, ConversationCreate {
            title: Some("Group".into()),
            participants: vec![spec(None, ConnectorId::ClaudeCode), spec(None, ConnectorId::Codex)],
            project_path: Some(project()),
        }).unwrap();
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "@claude why does login loop?".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        let messages = hub.store.list_messages(&c.id, None, 50).unwrap().0;
        let authors: Vec<Option<String>> = messages.iter().map(|m| m.author.participant_id.clone()).collect();
        assert_eq!(authors, vec![None, Some("claude".into()), Some("codex".into())]);
        assert_eq!(messages[1].mentions, vec!["codex"]);
        assert_eq!(messages[2].reply_to.as_deref(), Some(messages[1].id.as_str()));
        assert!(claude.calls.lock().unwrap()[0].system.as_deref().unwrap().contains("@codex (Fake codex)"));
        // @all: both answer, in order.
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "@all summary please".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        assert_eq!(hub.store.list_messages(&c.id, None, 50).unwrap().0.len(), 6);
    }

    #[test]
    fn mention_chains_stop_after_the_limit() {
        let claude = Fake::new(ConnectorId::ClaudeCode, |_, _| answer("@codex your turn"));
        let codex = Fake::new(ConnectorId::Codex, |_, _| answer("@claude your turn"));
        let (hub, _) = hub_with(vec![claude, codex]);
        let c = create(&hub, ConversationCreate {
            title: None,
            participants: vec![spec(None, ConnectorId::ClaudeCode), spec(None, ConnectorId::Codex)],
            project_path: Some(project()),
        }).unwrap();
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "start".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        // user + first answer + 3 hops.
        assert_eq!(hub.store.list_messages(&c.id, None, 50).unwrap().0.len(), 5);
    }

    #[test]
    fn failures_and_cancel_end_the_message_properly() {
        let slow = Arc::new(Fake {
            delay: Duration::from_secs(5),
            ..Arc::try_unwrap(Fake::new(ConnectorId::ClaudeCode, |_, _| answer("late"))).ok().unwrap()
        });
        let broken = Fake::new(ConnectorId::Codex, |_, _| Err(BooferError::new(ErrorCode::RateLimited, "quota")));
        let (hub, _) = hub_with(vec![slow, broken]);
        let c = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::ClaudeCode), spec(None, ConnectorId::Codex)], project_path: Some(project()) }).unwrap();
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "@claude go".into(), enhance: None }).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        cancel(&hub, &c.id).unwrap();
        wait_idle(&hub, &c.id);
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "@codex go".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        let m = hub.store.list_messages(&c.id, None, 50).unwrap().0;
        assert_eq!(m[1].status, MessageStatus::Cancelled);
        assert_eq!((m[3].status, m[3].error.as_ref().unwrap().code), (MessageStatus::Error, ErrorCode::RateLimited));
    }

    #[test]
    fn refused_tools_ask_for_more_rights_and_allowing_runs_one_writing_turn() {
        let claude = Fake::new(ConnectorId::ClaudeCode, |req, _| {
            let mut out = answer(if req.permission == PermissionMode::WorkspaceWrite { "Edited." } else { "I need to edit." })?;
            if req.permission == PermissionMode::ReadOnly {
                out.denied_tools = vec!["Edit".into()];
            }
            Ok::<TurnOutcome, BooferError>(out)
        });
        let (hub, rec) = hub_with(vec![claude.clone()]);
        let c = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::ClaudeCode)], project_path: Some(project()) }).unwrap();
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "rename foo".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        let pending = hub.store.pending_approvals(None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, ApprovalKind::PermissionEscalation);
        assert_eq!(rec.named(events::APPROVAL_REQUESTED).len(), 1);
        approvals::resolve(&hub, &pending[0].id, Decision::Allow, None).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        wait_idle(&hub, &c.id);
        let calls = claude.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[1].permission, calls[1].resume.as_deref()), (PermissionMode::WorkspaceWrite, Some("sess-1")));
        assert_eq!(hub.store.list_messages(&c.id, None, 50).unwrap().0.last().unwrap().text, "Edited.");
        assert!(approvals::resolve(&hub, &pending[0].id, Decision::Deny, None).is_err());
        // The participant keeps its read-only default.
        assert_eq!(hub.conversation(&c.id).unwrap().participants[0].permission, PermissionMode::ReadOnly);
    }

    #[test]
    fn inputs_are_checked() {
        let (hub, _) = hub_with(vec![Fake::new(ConnectorId::ClaudeCode, |_, _| answer("x"))]);
        let tools_without_project = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::ClaudeCode)], project_path: None });
        assert_eq!(tools_without_project.unwrap_err().code, ErrorCode::InvalidInput);
        let bad_alias = create(&hub, ConversationCreate { title: None, participants: vec![spec(Some("Bad Name"), ConnectorId::ClaudeCode)], project_path: Some(project()) });
        assert!(bad_alias.is_err());
        let missing = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::Codex)], project_path: Some(project()) });
        assert_eq!(missing.unwrap_err().code, ErrorCode::ConnectorUnavailable);
        let c = create(&hub, ConversationCreate { title: None, participants: vec![spec(None, ConnectorId::ClaudeCode)], project_path: Some(project()) }).unwrap();
        assert!(send(&hub, SendRequest { conversation_id: c.id.clone(), text: "  ".into(), enhance: None }).is_err());
        assert_eq!(send(&hub, SendRequest { conversation_id: "conv_x".into(), text: "x".into(), enhance: None }).unwrap_err().code, ErrorCode::NotFound);
    }

    #[test]
    fn links_are_read_only_and_limited_to_known_sites() {
        let (hub, _) = hub_with(vec![]);
        for bad in ["http://claude.ai/chat/1", "https://evil.example/chat", "https://claude.ai@evil.example/", "javascript:alert(1)"] {
            assert!(add_link(&hub, LinkCreate { url: bad.into(), title: None, connector_id: None }).is_err(), "{bad}");
        }
        let c = add_link(&hub, LinkCreate { url: "https://claude.ai/chat/abc".into(), title: None, connector_id: None }).unwrap();
        assert_eq!((c.kind, c.title.as_str(), c.capabilities.can_send), (ConversationKind::External, "claude.ai", false));
        assert_eq!(send(&hub, SendRequest { conversation_id: c.id.clone(), text: "hi".into(), enhance: None }).unwrap_err().code, ErrorCode::ReadOnly);
        let again = add_link(&hub, LinkCreate { url: "https://claude.ai/chat/abc".into(), title: None, connector_id: None }).unwrap();
        assert_eq!(again.id, c.id);
    }

    #[test]
    fn export_rename_archive_and_delete() {
        let (hub, _) = hub_with(vec![Fake::new(ConnectorId::ClaudeCode, |_, _| answer("Done."))]);
        let dir = crate::settings::tests::TempDir::new("next-export");
        let hub = {
            let mut h = Arc::try_unwrap(hub).ok().unwrap();
            h.export_dir = Some(dir.0.clone());
            Arc::new(h)
        };
        hub.refresh_connectors();
        let c = create(&hub, ConversationCreate { title: Some("Bug: login/mobile?".into()), participants: vec![spec(None, ConnectorId::ClaudeCode)], project_path: Some(project()) }).unwrap();
        send(&hub, SendRequest { conversation_id: c.id.clone(), text: "go".into(), enhance: None }).unwrap();
        wait_idle(&hub, &c.id);
        let md = export(&hub, &c.id, "markdown", true).unwrap();
        assert_eq!(md.file_name, "Bug_ login_mobile_.md");
        assert!(md.content.starts_with("# Bug: login/mobile?") && md.content.contains("### Fake claude-code (@claude)") && md.content.contains("Done."));
        assert!(Path::new(md.saved_path.as_deref().unwrap()).exists());
        let second = export(&hub, &c.id, "markdown", true).unwrap();
        assert_ne!(second.saved_path, md.saved_path);
        let json: serde_json::Value = serde_json::from_str(&export(&hub, &c.id, "json", false).unwrap().content).unwrap();
        assert_eq!(json["messages"].as_array().unwrap().len(), 2);
        assert!(export(&hub, &c.id, "pdf", false).is_err());

        let patch = ConversationPatch { title: Some("Renamed".into()), archived: Some(true), pinned: None, default_participant_id: None, add_participants: vec![], remove_participant_ids: vec![] };
        let c2 = update(&hub, &c.id, patch).unwrap();
        assert_eq!((c2.title.as_str(), c2.archived), ("Renamed", true));
        delete(&hub, &c.id).unwrap();
        assert_eq!(hub.conversation(&c.id).unwrap_err().code, ErrorCode::NotFound);
        assert_eq!(date(0), "1970-01-01 00:00 UTC");
        assert_eq!(date(1_797_871_234_567), "2026-12-21 16:40 UTC");
    }
}
