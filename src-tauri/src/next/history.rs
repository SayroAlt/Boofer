//! Local sessions of installed agents, imported as read-only copies (kind "imported").
//! The agents' own files are only read, never written or deleted.

use serde_json::Value;
use std::path::{Path, PathBuf};

use super::connectors::antigravity::brain_roots;
use super::connectors::codex::codex_home;
use super::error::{BooferError, NextResult};
use super::events;
use super::hub::Hub;
use super::types::*;
use super::util::{clip, home_dir, new_id, now_ms};

const SCAN_LIMIT: usize = 150;

pub struct Parsed {
    pub connector: ConnectorId,
    pub external_id: String,
    pub path: PathBuf,
    pub title: String,
    pub project: Option<String>,
    pub messages: Vec<(AuthorKind, String, i64, Vec<ToolUse>)>,
    pub updated_at: i64,
}

/// "2026-12-21T17:20:16.329Z" → Unix ms (UTC).
pub fn parse_iso(s: &str) -> Option<i64> {
    let (date, time) = s.trim().trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':');
    let (h, mi) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let sec: f64 = t.next().map(|x| x.split('+').next().unwrap_or("0").parse().unwrap_or(0.0)).unwrap_or(0.0);
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400_000 + h * 3_600_000 + mi * 60_000 + (sec * 1000.0) as i64)
}

fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

fn recent(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.sort_by_key(|p| std::cmp::Reverse(mtime(p)));
    files.truncate(SCAN_LIMIT);
    files
}

fn claude_root() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(|v| PathBuf::from(v.to_string_lossy().split(',').next().unwrap_or("").trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| home_dir().map(|h| h.join(".claude")))
        .map(|d| d.join("projects"))
}

fn claude_files() -> Vec<PathBuf> {
    let Some(root) = claude_root() else { return vec![] };
    let mut out = Vec::new();
    for dir in std::fs::read_dir(root).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|e| e == "jsonl") {
                out.push(f.path());
            }
        }
    }
    recent(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() && depth < 4 {
            walk(&p, out, depth + 1);
        } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && (n.ends_with(".jsonl") || n.ends_with(".jsonl.zst"))) {
            out.push(p);
        }
    }
}

fn codex_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(home) = codex_home() {
        walk(&home.join("sessions"), &mut out, 0);
    }
    recent(out)
}

fn antigravity_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in brain_roots() {
        for d in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let t = d.path().join(".system_generated").join("logs").join("transcript.jsonl");
            if t.is_file() {
                out.push(t);
            }
        }
    }
    recent(out)
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b["type"] == "text" || b["type"] == "input_text" || b["type"] == "output_text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => String::new(),
    }
}

/// Text that the agent's harness wrote, not the user.
fn is_harness_text(t: &str) -> bool {
    let t = t.trim_start();
    ["<command-", "<local-command", "<system-reminder", "<environment_context", "<user_instructions", "Caveat:", "# AGENTS.md"].iter().any(|p| t.starts_with(p))
}

fn push(messages: &mut Vec<(AuthorKind, String, i64, Vec<ToolUse>)>, kind: AuthorKind, text: String, at: i64, tools: Vec<ToolUse>) {
    if let Some(last) = messages.last_mut() {
        if last.0 == kind && kind == AuthorKind::Agent {
            if !text.trim().is_empty() {
                if !last.1.is_empty() {
                    last.1.push_str("\n\n");
                }
                last.1.push_str(&text);
            }
            last.3.extend(tools);
            return;
        }
    }
    if !text.trim().is_empty() || !tools.is_empty() {
        messages.push((kind, text, at, tools));
    }
}

pub fn parse_claude(path: &Path) -> Option<Parsed> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let (mut title, mut project, mut messages) = (None::<String>, None::<String>, Vec::new());
    for line in text.lines() {
        if !(line.contains("\"type\":\"user\"") || line.contains("\"type\":\"assistant\"") || line.contains("\"ai-title\"") || line.contains("\"summary\"")) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        match v["type"].as_str().unwrap_or("") {
            "ai-title" => title = v["aiTitle"].as_str().map(String::from).or(title),
            "summary" if title.is_none() => title = v["summary"].as_str().map(String::from),
            kind @ ("user" | "assistant") if !v["isSidechain"].as_bool().unwrap_or(false) && !v["isMeta"].as_bool().unwrap_or(false) => {
                if project.is_none() {
                    project = v["cwd"].as_str().map(String::from);
                }
                let at = v["timestamp"].as_str().and_then(parse_iso).unwrap_or(0);
                let content = &v["message"]["content"];
                if kind == "user" {
                    let t = text_of(content);
                    if !t.trim().is_empty() && !is_harness_text(&t) {
                        push(&mut messages, AuthorKind::User, t, at, vec![]);
                    }
                } else {
                    let tools = content
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|b| b["type"] == "tool_use")
                        .map(|b| {
                            let name = b["name"].as_str().unwrap_or("tool").to_string();
                            ToolUse { summary: super::connectors::tool_summary(&name, &b["input"]), name, status: ToolStatus::Ok }
                        })
                        .collect();
                    push(&mut messages, AuthorKind::Agent, text_of(content), at, tools);
                }
            }
            _ => {}
        }
    }
    let first_user = messages.iter().find(|m| m.0 == AuthorKind::User).map(|m| clip(m.1.lines().next().unwrap_or(""), 80));
    Some(Parsed {
        connector: ConnectorId::ClaudeCode,
        external_id: id,
        path: path.into(),
        title: title.or(first_user).unwrap_or_else(|| "Claude Code session".into()),
        project,
        updated_at: mtime(path),
        messages,
    })
}

pub fn parse_codex(path: &Path) -> Option<Parsed> {
    let text = if path.extension().is_some_and(|e| e == "zst") { crate::codex::decode_partial(path) } else { std::fs::read_to_string(path).ok()? };
    let (mut id, mut project, mut messages) = (None::<String>, None::<String>, Vec::new());
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let p = &v["payload"];
        let at = v["timestamp"].as_str().and_then(parse_iso).unwrap_or(0);
        match (v["type"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or("")) {
            ("session_meta", _) => {
                id = p["id"].as_str().map(String::from).or(id);
                project = p["cwd"].as_str().map(String::from).or(project);
            }
            ("event_msg", "user_message") => {
                let t = p["message"].as_str().unwrap_or("").to_string();
                if !is_harness_text(&t) {
                    push(&mut messages, AuthorKind::User, t, at, vec![]);
                }
            }
            ("event_msg", "agent_message") => push(&mut messages, AuthorKind::Agent, p["message"].as_str().unwrap_or("").to_string(), at, vec![]),
            _ => {}
        }
    }
    let title = messages.iter().find(|m| m.0 == AuthorKind::User).map(|m| clip(m.1.lines().next().unwrap_or(""), 80)).unwrap_or_else(|| "Codex session".into());
    Some(Parsed { connector: ConnectorId::Codex, external_id: id?, path: path.into(), title, project, updated_at: mtime(path), messages })
}

pub fn parse_antigravity(path: &Path) -> Option<Parsed> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = path.parent()?.parent()?.parent()?.file_name()?.to_string_lossy().into_owned();
    let mut messages = Vec::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let at = v["created_at"].as_str().and_then(parse_iso).unwrap_or(0);
        let content = v["content"].as_str().unwrap_or("");
        match v["type"].as_str().unwrap_or("") {
            "USER_INPUT" => {
                let t = content.replace("<USER_REQUEST>", "").replace("</USER_REQUEST>", "");
                push(&mut messages, AuthorKind::User, t.trim().to_string(), at, vec![]);
            }
            "PLANNER_RESPONSE" => push(&mut messages, AuthorKind::Agent, content.to_string(), at, vec![]),
            _ => {}
        }
    }
    let title = messages.iter().find(|m| m.0 == AuthorKind::User).map(|m| clip(m.1.lines().next().unwrap_or(""), 80)).unwrap_or_else(|| "Antigravity conversation".into());
    Some(Parsed { connector: ConnectorId::Antigravity, external_id: id, path: path.into(), title, project: None, updated_at: mtime(path), messages })
}

fn candidate_id(c: ConnectorId, id: &str) -> String {
    format!("imp_{}_{id}", c.as_str())
}

fn resumable(p: &Parsed) -> bool {
    p.connector != ConnectorId::Antigravity && p.project.as_deref().is_some_and(|d| Path::new(d).is_dir())
}

pub fn scan(hub: &Hub) -> NextResult<Vec<ImportCandidate>> {
    let mut out = Vec::new();
    let sources: [(Vec<PathBuf>, fn(&Path) -> Option<Parsed>); 3] =
        [(claude_files(), parse_claude), (codex_files(), parse_codex), (antigravity_files(), parse_antigravity)];
    for (files, parse) in sources {
        for f in files {
            let Some(p) = parse(&f) else { continue };
            if p.messages.is_empty() {
                continue;
            }
            out.push(ImportCandidate {
                id: candidate_id(p.connector, &p.external_id),
                connector_id: p.connector,
                already_imported: hub.store.conversation_by_external(p.connector, &p.external_id)?.is_some(),
                resumable: resumable(&p),
                external_id: p.external_id,
                title: p.title,
                project_path: p.project,
                message_count: p.messages.len() as u32,
                updated_at: p.updated_at,
            });
        }
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
    Ok(out)
}

fn locate(connector: ConnectorId, id: &str) -> Option<Parsed> {
    let (files, parse): (Vec<PathBuf>, fn(&Path) -> Option<Parsed>) = match connector {
        ConnectorId::ClaudeCode => (claude_files(), parse_claude),
        ConnectorId::Codex => (codex_files(), parse_codex),
        ConnectorId::Antigravity => (antigravity_files(), parse_antigravity),
        _ => return None,
    };
    files.iter().filter(|f| f.to_string_lossy().contains(id)).find_map(|f| parse(f).filter(|p| p.external_id == id))
}

pub fn import(hub: &Hub, candidate_id: &str) -> NextResult<Conversation> {
    let rest = candidate_id.strip_prefix("imp_").ok_or_else(|| BooferError::invalid("candidateId", "Unknown import id."))?;
    let connector = ConnectorId::ALL.into_iter().find(|c| rest.starts_with(&format!("{}_", c.as_str()))).ok_or_else(|| BooferError::invalid("candidateId", "Unknown import id."))?;
    let external = &rest[connector.as_str().len() + 1..];
    let parsed = locate(connector, external).ok_or_else(|| BooferError::not_found("session", external))?;
    import_parsed(hub, parsed)
}

pub fn import_parsed(hub: &Hub, p: Parsed) -> NextResult<Conversation> {
    let existing = hub.store.conversation_by_external(p.connector, &p.external_id)?.and_then(|id| hub.store.get_conversation(&id).ok().flatten());
    if let Some(c) = &existing {
        if hub.is_busy(&c.id) {
            return Err(BooferError::new(super::error::ErrorCode::Busy, "This conversation is busy."));
        }
        hub.store.delete_conversation(&c.id)?;
    }
    let resumable = resumable(&p);
    let info = hub.registry.cached_info(p.connector);
    let alias = match p.connector {
        ConnectorId::ClaudeCode => "claude",
        ConnectorId::Codex => "codex",
        _ => "antigravity",
    };
    let now = now_ms();
    let c = Conversation {
        id: existing.as_ref().map_or_else(|| new_id("conv"), |c| c.id.clone()),
        kind: ConversationKind::Imported,
        title: existing.as_ref().map_or_else(|| clip(&p.title, 120), |c| c.title.clone()),
        participants: vec![Participant {
            id: alias.into(),
            connector_id: p.connector,
            model: None,
            display_name: info.map_or_else(|| p.connector.as_str().to_string(), |i| i.name),
            permission: PermissionMode::ReadOnly,
            external_session_id: resumable.then(|| p.external_id.clone()),
        }],
        default_participant_id: Some(alias.into()),
        project_path: p.project.clone().filter(|d| Path::new(d).is_dir()),
        archived: existing.as_ref().is_some_and(|c| c.archived),
        pinned: existing.as_ref().is_some_and(|c| c.pinned),
        source: Some(ConversationSource { connector_id: p.connector, external_id: p.external_id.clone(), path: Some(p.path.to_string_lossy().into_owned()), url: None }),
        run_id: None,
        capabilities: ConversationCapabilities { can_send: resumable, can_resume: resumable, can_export: true, can_delete: true },
        busy: false,
        message_count: 0,
        last_message_preview: None,
        created_at: p.messages.first().map_or(now, |m| m.2),
        updated_at: p.updated_at,
    };
    hub.store.put_conversation(&c)?;
    for (kind, text, at, tools) in p.messages {
        let m = Message {
            id: new_id("msg"),
            conversation_id: c.id.clone(),
            seq: 0,
            author: MessageAuthor {
                kind,
                participant_id: (kind == AuthorKind::Agent).then(|| alias.to_string()),
                connector_id: (kind == AuthorKind::Agent).then_some(p.connector),
                model: None,
            },
            text,
            status: MessageStatus::Complete,
            mentions: vec![],
            reply_to: None,
            tools,
            usage: None,
            error: None,
            created_at: at,
            completed_at: Some(at),
        };
        hub.store.append_message(m)?;
    }
    let mut c = hub.conversation(&c.id)?;
    c.updated_at = p.updated_at;
    hub.store.put_conversation(&c)?;
    hub.emit(events::CONVERSATION_UPDATED, &c);
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::next::workspace::tests::hub_with;

    #[test]
    fn iso_dates() {
        assert_eq!(parse_iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso("2026-12-21T16:40:34.567Z"), Some(1_797_871_234_567));
    }

    #[test]
    fn imports_a_claude_session_without_harness_noise_and_reimports_in_place() {
        let dir = crate::settings::tests::TempDir::new("next-import");
        let path = dir.0.join("b664171c-978e-4eec-87f1-aa29436e3aeb.jsonl");
        let cwd = dir.0.to_string_lossy().replace('\\', "\\\\");
        std::fs::write(&path, format!(r#"{{"type":"ai-title","aiTitle":"Fix login"}}
{{"type":"user","cwd":"{cwd}","timestamp":"2026-12-21T17:20:16.329Z","message":{{"role":"user","content":"Why does login loop?"}}}}
{{"type":"user","cwd":"{cwd}","isMeta":true,"message":{{"role":"user","content":"<command-name>/clear</command-name>"}}}}
{{"type":"assistant","timestamp":"2026-12-21T17:20:19Z","message":{{"content":[{{"type":"tool_use","name":"Grep","input":{{"pattern":"SameSite"}}}}]}}}}
{{"type":"user","timestamp":"2026-12-21T17:20:20Z","message":{{"content":[{{"type":"tool_result","content":"x"}}]}}}}
{{"type":"assistant","timestamp":"2026-12-21T17:20:21Z","message":{{"content":[{{"type":"text","text":"The cookie is SameSite=Strict."}}]}}}}
{{"type":"assistant","isSidechain":true,"message":{{"content":[{{"type":"text","text":"subagent"}}]}}}}
"#)).unwrap();
        let parsed = parse_claude(&path).unwrap();
        assert_eq!(parsed.title, "Fix login");
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.messages[1].1, "The cookie is SameSite=Strict.");
        assert_eq!(parsed.messages[1].3[0].summary, "Searched \"SameSite\"");
        let (hub, _) = hub_with(vec![]);
        let c = import_parsed(&hub, parsed).unwrap();
        assert_eq!((c.kind, c.message_count, c.capabilities.can_send), (ConversationKind::Imported, 2, true));
        assert_eq!(c.participants[0].external_session_id.as_deref(), Some("b664171c-978e-4eec-87f1-aa29436e3aeb"));
        let again = import_parsed(&hub, parse_claude(&path).unwrap()).unwrap();
        assert_eq!((again.id, again.message_count), (c.id, 2));
        assert!(path.exists(), "the original is never touched");
    }

    #[test]
    fn imports_codex_and_antigravity_formats() {
        let dir = crate::settings::tests::TempDir::new("next-import-2");
        let codex = dir.0.join("rollout-x.jsonl");
        std::fs::write(&codex, r#"{"timestamp":"2026-12-16T20:21:18Z","type":"session_meta","payload":{"id":"01a2","cwd":"Z:\\none"}}
{"timestamp":"2026-12-16T20:21:18Z","type":"event_msg","payload":{"type":"user_message","message":"fix bot.py"}}
{"timestamp":"2026-12-16T20:21:21Z","type":"event_msg","payload":{"type":"agent_message","message":"Done."}}
"#).unwrap();
        let p = parse_codex(&codex).unwrap();
        assert_eq!((p.external_id.as_str(), p.title.as_str(), p.messages.len()), ("01a2", "fix bot.py", 2));
        assert!(!resumable(&p), "its project folder does not exist here");
        let ag = dir.0.join("conv-1").join(".system_generated").join("logs");
        std::fs::create_dir_all(&ag).unwrap();
        std::fs::write(ag.join("transcript.jsonl"), r#"{"type":"USER_INPUT","created_at":"2026-12-21T17:20:11Z","content":"<USER_REQUEST>\nBuild the UI\n</USER_REQUEST>"}
{"type":"PLANNER_RESPONSE","created_at":"2026-12-21T17:21:11Z","content":"UI built."}
"#).unwrap();
        let p = parse_antigravity(&ag.join("transcript.jsonl")).unwrap();
        assert_eq!((p.external_id.as_str(), p.messages[0].1.as_str(), p.messages[1].1.as_str()), ("conv-1", "Build the UI", "UI built."));
        let (hub, _) = hub_with(vec![]);
        let c = import_parsed(&hub, p).unwrap();
        assert!(!c.capabilities.can_send, "Antigravity cannot be driven");
    }
}
