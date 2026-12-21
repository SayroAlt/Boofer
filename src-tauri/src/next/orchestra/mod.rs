//! Boofer Orchestra: missions given to real agents, in five modes (sequential, parallel,
//! debate, review, supervisor), with dependencies, file claims, an inter-agent bus, limits,
//! approvals and recovery after Boofer was closed.
//!
//! Each active run has one loop thread that alone writes the run and its missions; agent turns
//! run on worker threads and report back through the loop's channel. Outside calls (handoff,
//! new limits) go through that channel too, so nothing is overwritten.

pub mod git;
pub mod plan;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use plan::{MissionKind, MissionState, PromptInput};

use super::approvals::{self, NewApproval};
use super::config::clamp_limits;
use super::connectors::{CancelToken, TurnOutcome, TurnRequest};
use super::error::{BooferError, ErrorCode, NextResult};
use super::events;
use super::hub::Hub;
use super::types::*;
use super::util::{claim_covers, claims_overlap, clip, new_id, now_ms};
use super::workspace::{self, TurnSink};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    #[default]
    Start,
    Plan,
    Approve,
    Execute,
    Check,
    Done,
}

/// Internal state of a run (runs.internal).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunState {
    pub round: u32,
    pub stage: Stage,
    pub plan_attempts: u32,
    pub warned: Vec<String>,
    pub active_ms: u64,
    pub resumed_at: Option<i64>,
    pub run_approval: Option<String>,
    pub conflict_approvals: Vec<String>,
    pub pending_plan: Option<Vec<MissionSpec>>,
    pub enhance: bool,
    /// Why a finished run stopped short (review rounds used up…).
    pub note: Option<String>,
}

pub enum Msg {
    Wake,
    Done(String, NextResult<TurnOutcome>, Vec<String>),
    Handoff(String, String),
    Limits(RunLimits),
}

#[derive(Clone)]
pub struct RunControl {
    pub cancel: CancelToken,
    pub pause: Arc<AtomicBool>,
    tx: mpsc::Sender<Msg>,
}

struct Slot {
    m: Mission,
    ord: i64,
    s: MissionState,
}

struct Loaded {
    run: Run,
    st: RunState,
    slots: Vec<Slot>,
}

const RESUME_NOTE: &str = "Boofer stopped while you were working on this mission. Check what is already done, then continue where you stopped.";

fn load(hub: &Hub, run_id: &str) -> NextResult<Loaded> {
    let (run, internal) = hub.store.get_run(run_id)?.ok_or_else(|| BooferError::not_found("run", run_id))?;
    let st: RunState = serde_json::from_value(internal).unwrap_or_default();
    let slots = hub
        .store
        .list_missions(run_id)?
        .into_iter()
        .map(|(m, ord, s)| Slot { m, ord, s: serde_json::from_value(s).unwrap_or_default() })
        .collect();
    Ok(Loaded { run, st, slots })
}

fn counts(slots: &[Slot]) -> MissionCounts {
    let n = |f: &dyn Fn(MissionStatus) -> bool| slots.iter().filter(|s| f(s.m.status)).count() as u32;
    MissionCounts {
        total: slots.len() as u32,
        done: n(&|s| s == MissionStatus::Done),
        running: n(&|s| s == MissionStatus::Running),
        failed: n(&|s| s == MissionStatus::Failed),
        waiting: n(&|s| matches!(s, MissionStatus::Queued | MissionStatus::Blocked | MissionStatus::WaitingApproval | MissionStatus::WaitingHandoff | MissionStatus::Interrupted)),
    }
}

fn elapsed(st: &RunState) -> u64 {
    st.active_ms + st.resumed_at.map_or(0, |t| (now_ms() - t).max(0) as u64)
}

fn save_run(hub: &Hub, l: &mut Loaded) -> NextResult<()> {
    l.run.mission_counts = counts(&l.slots);
    l.run.usage.elapsed_ms = elapsed(&l.st);
    hub.store.put_run(&l.run, &serde_json::to_value(&l.st)?)?;
    hub.emit(events::RUN_UPDATED, &l.run);
    Ok(())
}

fn save_slot(hub: &Hub, slot: &Slot) -> NextResult<()> {
    hub.store.put_mission(&slot.m, slot.ord, &serde_json::to_value(&slot.s)?)?;
    hub.emit(events::MISSION_UPDATED, &slot.m);
    Ok(())
}

fn bus(hub: &Hub, run_id: &str, from: &str, to: &str, kind: BusKind, text: &str, mission_id: Option<&str>) -> NextResult<BusMessage> {
    let message = BusMessage {
        id: new_id("bus"),
        run_id: run_id.into(),
        from: from.into(),
        to: to.into(),
        kind,
        text: clip(text, 20_000),
        mission_id: mission_id.map(String::from),
        at: now_ms(),
    };
    hub.store.put_bus(&message)?;
    hub.emit(events::BUS_MESSAGE, &message);
    Ok(message)
}

fn system_line(hub: &Hub, run: &Run, text: &str) {
    let _ = workspace::post(hub, &run.conversation_id, MessageAuthor { kind: AuthorKind::System, participant_id: None, connector_id: None, model: None }, text, MessageStatus::Complete, None, vec![]);
}

fn is_reviewer(a: &Agent) -> bool {
    a.role.to_lowercase().contains("review")
}

fn is_supervisor(a: &Agent) -> bool {
    a.role.to_lowercase().contains("supervis")
}

fn author_of(run: &Run) -> &Agent {
    run.agents.iter().find(|a| !is_reviewer(a)).unwrap_or(&run.agents[0])
}

fn reviewers_of(run: &Run) -> Vec<&Agent> {
    let author = author_of(run).id.clone();
    let explicit: Vec<&Agent> = run.agents.iter().filter(|a| is_reviewer(a) && a.id != author).collect();
    if explicit.is_empty() { run.agents.iter().filter(|a| a.id != author).collect() } else { explicit }
}

fn supervisor_of(run: &Run) -> &Agent {
    run.agents.iter().find(|a| is_supervisor(a)).unwrap_or(&run.agents[0])
}

fn judge_and_debaters(run: &Run) -> (&Agent, Vec<&Agent>) {
    match run.agents.iter().find(|a| a.role.to_lowercase().contains("judge")) {
        Some(judge) if run.agents.len() >= 3 => (judge, run.agents.iter().filter(|a| a.id != judge.id).collect()),
        _ => (&run.agents[0], run.agents.iter().collect()),
    }
}

/// Adds a mission to a loaded run (saved and announced).
#[allow(clippy::too_many_arguments)]
fn add_mission(hub: &Hub, l: &mut Loaded, key: String, title: &str, brief: &str, agent_id: Option<String>, depends_on: Vec<String>, files: Vec<String>, kind: MissionKind, round: u32, of: Option<String>) -> NextResult<String> {
    let ord = l.slots.iter().map(|s| s.ord).max().unwrap_or(0) + 1;
    let slot = Slot {
        m: Mission {
            id: new_id("mis"),
            run_id: l.run.id.clone(),
            key,
            title: clip(title, 120),
            prompt: brief.to_string(),
            agent_id,
            status: if depends_on.is_empty() { MissionStatus::Queued } else { MissionStatus::Blocked },
            depends_on,
            files,
            attempt: 1,
            result: None,
            changed_files: vec![],
            error: None,
            started_at: None,
            ended_at: None,
        },
        ord,
        s: MissionState { brief: brief.to_string(), kind, round, of, ..Default::default() },
    };
    save_slot(hub, &slot)?;
    let id = slot.m.id.clone();
    l.slots.push(slot);
    Ok(id)
}

fn unique_key(l: &Loaded, base: &str) -> String {
    let mut n = 1;
    loop {
        let key = format!("{base}-{n}");
        if !l.slots.iter().any(|s| s.m.key == key) {
            return key;
        }
        n += 1;
    }
}

/// Mission specs (user's or supervisor's) into missions, keys resolved to ids.
fn add_specs(hub: &Hub, l: &mut Loaded, specs: &[MissionSpec], chain: bool) -> NextResult<()> {
    let workers: Vec<String> = {
        let all: Vec<&Agent> = l.run.agents.iter().collect();
        let non_super: Vec<String> = all.iter().filter(|a| !is_supervisor(a)).map(|a| a.id.clone()).collect();
        if non_super.is_empty() { all.iter().map(|a| a.id.clone()).collect() } else { non_super }
    };
    let ids: HashMap<String, String> = specs.iter().map(|s| (s.key.clone(), new_id("mis"))).collect();
    let mut previous: Option<String> = None;
    for (i, spec) in specs.iter().enumerate() {
        let mut deps: Vec<String> = spec.depends_on.iter().filter_map(|k| ids.get(k).cloned()).collect();
        if chain {
            if let Some(p) = &previous {
                if !deps.contains(p) {
                    deps.push(p.clone());
                }
            }
        }
        let agent = spec.agent_id.clone().or_else(|| {
            if l.run.mode == RunMode::Review { Some(author_of(&l.run).id.clone()) } else { Some(workers[i % workers.len()].clone()) }
        });
        let ord = l.slots.iter().map(|s| s.ord).max().unwrap_or(0) + 1;
        let id = ids[&spec.key].clone();
        let slot = Slot {
            m: Mission {
                id: id.clone(),
                run_id: l.run.id.clone(),
                key: spec.key.clone(),
                title: clip(&spec.title, 120),
                prompt: spec.prompt.clone(),
                agent_id: agent,
                status: if deps.is_empty() { MissionStatus::Queued } else { MissionStatus::Blocked },
                depends_on: deps,
                files: spec.files.iter().map(|f| f.trim().replace('\\', "/")).filter(|f| !f.is_empty()).collect(),
                attempt: 1,
                result: None,
                changed_files: vec![],
                error: None,
                started_at: None,
                ended_at: None,
            },
            ord,
            s: MissionState { brief: spec.prompt.clone(), kind: MissionKind::Work, ..Default::default() },
        };
        save_slot(hub, &slot)?;
        l.slots.push(slot);
        previous = Some(id);
    }
    Ok(())
}

// ---------- commands ----------

pub fn create_run(hub: &Hub, mut spec: RunSpec) -> NextResult<Run> {
    plan::check_spec(&mut spec)?;
    let mut agents = Vec::new();
    let mut participants = Vec::new();
    for a in &spec.agents {
        let info = hub.registry.cached_info(a.connector_id).ok_or_else(|| {
            super::connectors::unavailable(a.connector_id, ConnectorStatus::Error, "has not been detected yet")
        })?;
        if info.has(Capability::Chat) {
            hub.registry.usable(a.connector_id, Capability::Chat)?;
            if info.has(Capability::Tools) && !info.permission_modes.contains(&a.permission) {
                return Err(BooferError::invalid("agents.permission", format!("{} does not offer this permission mode.", info.name)));
            }
        } else if !info.has(Capability::Handoff) {
            return Err(BooferError::new(ErrorCode::ConnectorUnsupported, format!("{} cannot take missions.", info.name)));
        }
        let id = a.id.clone().expect("check_spec gives ids");
        agents.push(Agent {
            id: id.clone(),
            role: clip(&a.role, 60),
            connector_id: a.connector_id,
            model: a.model.clone(),
            permission: a.permission,
            instructions: a.instructions.clone(),
            state: SessionState::Idle,
            external_session_id: None,
        });
        participants.push(Participant {
            id,
            connector_id: a.connector_id,
            model: a.model.clone(),
            display_name: format!("{} · {}", info.name, clip(&a.role, 40)),
            permission: a.permission,
            external_session_id: None,
        });
    }
    if matches!(spec.mode, RunMode::Supervisor | RunMode::Debate) {
        let lead = if spec.mode == RunMode::Supervisor { supervisor_of_agents(&agents) } else { &agents[0] };
        if !hub.registry.cached_info(lead.connector_id).is_some_and(|i| i.has(Capability::Chat)) {
            return Err(BooferError::invalid("agents", "The supervisor (or the debate's first agent) must be an agent Boofer can drive."));
        }
    }
    let now = now_ms();
    let conversation = Conversation {
        id: new_id("conv"),
        kind: ConversationKind::Native,
        title: format!("Run · {}", spec.title),
        participants,
        default_participant_id: None,
        project_path: Some(spec.project_path.clone()),
        archived: false,
        pinned: false,
        source: None,
        run_id: None,
        capabilities: ConversationCapabilities { can_send: false, can_resume: false, can_export: true, can_delete: false },
        busy: false,
        message_count: 0,
        last_message_preview: None,
        created_at: now,
        updated_at: now,
    };
    let run = Run {
        id: new_id("run"),
        title: spec.title.clone(),
        goal: spec.goal.trim().to_string(),
        mode: spec.mode,
        status: RunStatus::Draft,
        status_reason: None,
        project_path: spec.project_path.trim().to_string(),
        agents,
        mission_counts: MissionCounts { total: 0, done: 0, running: 0, failed: 0, waiting: 0 },
        limits: clamp_limits(spec.limits.clone()),
        usage: RunUsage { input_tokens: 0, output_tokens: 0, cost_usd: None, iterations: 0, elapsed_ms: 0 },
        context_share: spec.context_share,
        conversation_id: conversation.id.clone(),
        created_at: now,
        started_at: None,
        ended_at: None,
    };
    let conversation = Conversation { run_id: Some(run.id.clone()), ..conversation };
    let mut l = Loaded { run, st: RunState { enhance: spec.enhance_prompts, ..Default::default() }, slots: vec![] };
    save_run(hub, &mut l)?;
    hub.store.put_conversation(&conversation)?;
    match spec.mode {
        RunMode::Sequential => add_specs(hub, &mut l, &spec.missions, true)?,
        RunMode::Parallel => add_specs(hub, &mut l, &spec.missions, false)?,
        RunMode::Review if spec.missions.is_empty() => {
            let author = author_of(&l.run).id.clone();
            let goal = l.run.goal.clone();
            let title = l.run.title.clone();
            add_mission(hub, &mut l, "work".into(), &title, &goal, Some(author), vec![], vec![], MissionKind::Work, 0, None)?;
        }
        RunMode::Review => add_specs(hub, &mut l, &spec.missions, false)?,
        RunMode::Debate | RunMode::Supervisor => {}
    }
    save_run(hub, &mut l)?;
    Ok(l.run)
}

fn supervisor_of_agents(agents: &[Agent]) -> &Agent {
    agents.iter().find(|a| is_supervisor(a)).unwrap_or(&agents[0])
}

fn spawn_loop(hub: &Arc<Hub>, run_id: &str) -> NextResult<()> {
    let (tx, rx) = mpsc::channel();
    let control = RunControl { cancel: CancelToken::default(), pause: Arc::new(AtomicBool::new(false)), tx };
    {
        let mut runs = hub.runs.lock().unwrap();
        if runs.contains_key(run_id) {
            return Err(BooferError::conflict("This run is still stopping; try again in a moment."));
        }
        runs.insert(run_id.to_string(), control.clone());
    }
    let hub = hub.clone();
    let run_id = run_id.to_string();
    std::thread::spawn(move || run_loop(hub, run_id, rx, control));
    Ok(())
}

pub fn start(hub: &Arc<Hub>, run_id: &str) -> NextResult<Run> {
    let mut l = load(hub, run_id)?;
    if l.run.status != RunStatus::Draft {
        return Err(BooferError::conflict("Only a draft run can be started; resume it instead."));
    }
    let now = now_ms();
    l.run.started_at = Some(now);
    l.st.resumed_at = Some(now);
    let writers: Vec<&Agent> = l
        .run
        .agents
        .iter()
        .filter(|a| a.permission == PermissionMode::WorkspaceWrite && hub.registry.cached_info(a.connector_id).is_some_and(|i| i.has(Capability::FileEdit)))
        .collect();
    if hub.config().orchestra.confirm_writes && !writers.is_empty() {
        let names: Vec<String> = writers.iter().map(|a| format!("@{}", a.id)).collect();
        let approval = approvals::request(hub, NewApproval {
            kind: ApprovalKind::RunStart,
            title: format!("Start \"{}\"?", l.run.title),
            detail: format!("{} will be allowed to edit files in {}. Dangerous commands still go through Boofer's Stop! guard.", names.join(", "), l.run.project_path),
            run_id: Some(l.run.id.clone()),
            mission_id: None,
            conversation_id: None,
            connector_id: None,
            data: Some(serde_json::json!({ "agents": names })),
        })?;
        l.st.run_approval = Some(approval.id);
        l.run.status = RunStatus::WaitingApproval;
    } else {
        l.run.status = RunStatus::Running;
    }
    save_run(hub, &mut l)?;
    system_line(hub, &l.run, &format!("Run started: {}", l.run.goal));
    spawn_loop(hub, run_id)?;
    Ok(l.run)
}

pub fn pause(hub: &Arc<Hub>, run_id: &str) -> NextResult<Run> {
    let l = load(hub, run_id)?;
    match hub.runs.lock().unwrap().get(run_id) {
        Some(control) => {
            control.pause.store(true, Relaxed);
            let _ = control.tx.send(Msg::Wake);
        }
        None => return Err(BooferError::conflict("This run is not running.")),
    }
    Ok(l.run)
}

pub fn resume(hub: &Arc<Hub>, run_id: &str) -> NextResult<Run> {
    let mut l = load(hub, run_id)?;
    if !matches!(l.run.status, RunStatus::Paused | RunStatus::Interrupted) {
        return Err(BooferError::conflict("Only a paused or interrupted run can be resumed."));
    }
    if hub.runs.lock().unwrap().contains_key(run_id) {
        return Err(BooferError::conflict("This run is still stopping; try again in a moment."));
    }
    for slot in l.slots.iter_mut() {
        if slot.m.status == MissionStatus::Interrupted {
            slot.m.status = MissionStatus::Queued;
            slot.s.resume_note = Some(RESUME_NOTE.into());
            save_slot(hub, slot)?;
        }
    }
    for agent in l.run.agents.iter_mut() {
        agent.state = SessionState::Idle;
    }
    l.st.warned.retain(|w| !w.ends_with(":reached"));
    l.st.resumed_at = Some(now_ms());
    l.run.status = RunStatus::Running;
    l.run.status_reason = None;
    if l.run.started_at.is_none() {
        l.run.started_at = l.st.resumed_at;
    }
    save_run(hub, &mut l)?;
    system_line(hub, &l.run, "Run resumed.");
    spawn_loop(hub, run_id)?;
    Ok(l.run)
}

pub fn cancel(hub: &Arc<Hub>, run_id: &str) -> NextResult<Run> {
    let mut l = load(hub, run_id)?;
    if let Some(control) = hub.runs.lock().unwrap().get(run_id) {
        control.cancel.cancel();
        let _ = control.tx.send(Msg::Wake);
        return Ok(l.run);
    }
    if l.run.status.is_final() {
        return Err(BooferError::conflict("This run has already ended."));
    }
    finish(hub, &mut l, RunStatus::Cancelled, Some("Cancelled by you.".into()))?;
    Ok(l.run)
}

pub fn update_limits(hub: &Arc<Hub>, run_id: &str, limits: RunLimits) -> NextResult<Run> {
    let mut l = load(hub, run_id)?;
    let limits = clamp_limits(limits);
    if l.run.status.is_final() {
        return Err(BooferError::conflict("This run has already ended."));
    }
    let sent = hub.runs.lock().unwrap().get(run_id).is_some_and(|c| c.tx.send(Msg::Limits(limits.clone())).is_ok());
    l.run.limits = limits;
    if !sent {
        save_run(hub, &mut l)?;
    }
    Ok(l.run)
}

pub fn detail(hub: &Hub, run_id: &str) -> NextResult<RunDetail> {
    let mut l = load(hub, run_id)?;
    l.run.mission_counts = counts(&l.slots);
    l.run.usage.elapsed_ms = elapsed(&l.st);
    Ok(RunDetail {
        missions: l.slots.into_iter().map(|s| s.m).collect(),
        bus: hub.store.list_bus(run_id, 500)?,
        approvals: hub.store.pending_approvals(Some(run_id))?,
        run: l.run,
    })
}

pub fn post_message(hub: &Arc<Hub>, run_id: &str, to: &str, text: &str) -> NextResult<BusMessage> {
    let l = load(hub, run_id)?;
    if to != "all" && !l.run.agents.iter().any(|a| a.id == to) {
        return Err(BooferError::invalid("to", format!("No agent \"{to}\" in this run.")));
    }
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 10_000 {
        return Err(BooferError::invalid("text", "A message has 1 to 10 000 characters."));
    }
    let message = bus(hub, run_id, "user", to, if text.ends_with('?') { BusKind::Question } else { BusKind::Note }, text, None)?;
    let _ = workspace::post(hub, &l.run.conversation_id, MessageAuthor { kind: AuthorKind::User, participant_id: None, connector_id: None, model: None },
        &format!("To @{to}: {text}"), MessageStatus::Complete, None, if to == "all" { vec![] } else { vec![to.to_string()] });
    wake(hub, run_id);
    Ok(message)
}

pub fn submit_handoff(hub: &Arc<Hub>, run_id: &str, mission_id: &str, result: &str) -> NextResult<Mission> {
    let mut l = load(hub, run_id)?;
    let result = result.trim();
    if result.is_empty() || result.chars().count() > 100_000 {
        return Err(BooferError::invalid("result", "Paste what the agent produced (1 to 100 000 characters)."));
    }
    let slot = l.slots.iter_mut().find(|s| s.m.id == mission_id).ok_or_else(|| BooferError::not_found("mission", mission_id))?;
    if slot.m.status != MissionStatus::WaitingHandoff {
        return Err(BooferError::conflict("This mission is not waiting for a result by hand."));
    }
    let sent = hub.runs.lock().unwrap().get(run_id).is_some_and(|c| c.tx.send(Msg::Handoff(mission_id.into(), result.into())).is_ok());
    if sent {
        let mut m = slot.m.clone();
        m.status = MissionStatus::Done;
        m.result = Some(result.into());
        return Ok(m);
    }
    apply_handoff(hub, &mut l, mission_id, result)?;
    save_run(hub, &mut l)?;
    Ok(l.slots.into_iter().find(|s| s.m.id == mission_id).map(|s| s.m).expect("found"))
}

pub fn delete(hub: &Hub, run_id: &str) -> NextResult<()> {
    let l = load(hub, run_id)?;
    if hub.runs.lock().unwrap().contains_key(run_id) || matches!(l.run.status, RunStatus::Running | RunStatus::WaitingApproval) {
        return Err(BooferError::conflict("Cancel the run before deleting it."));
    }
    approvals::cancel_for_run(hub, run_id)?;
    hub.store.delete_run(run_id)?;
    hub.store.delete_conversation(&l.run.conversation_id)?;
    Ok(())
}

pub fn wake(hub: &Hub, run_id: &str) {
    if let Some(control) = hub.runs.lock().unwrap().get(run_id) {
        let _ = control.tx.send(Msg::Wake);
    }
}

// ---------- the loop ----------

fn run_loop(hub: Arc<Hub>, run_id: String, rx: mpsc::Receiver<Msg>, control: RunControl) {
    let mut workers: HashMap<String, CancelToken> = HashMap::new();
    let mut immediate = true;
    loop {
        let mut messages = Vec::new();
        if !immediate {
            if let Ok(m) = rx.recv_timeout(Duration::from_millis(250)) {
                messages.push(m);
            }
        }
        immediate = false;
        while let Ok(m) = rx.try_recv() {
            messages.push(m);
        }
        let Ok(mut l) = load(&hub, &run_id) else { break };
        let step = tick(&hub, &mut l, messages, &mut workers, &control);
        match step {
            Ok(Step::Continue) => {}
            Ok(Step::Again) => immediate = true,
            Ok(Step::Stop(status, reason)) => {
                hub.runs.lock().unwrap().remove(&run_id);
                // Messages that arrived meanwhile (a handoff) are not lost.
                let late: Vec<Msg> = rx.try_iter().collect();
                for m in late {
                    if let Msg::Handoff(id, text) = m {
                        let _ = apply_handoff(&hub, &mut l, &id, &text);
                    }
                }
                let _ = match status {
                    RunStatus::Paused => {
                        l.st.active_ms = elapsed(&l.st);
                        l.st.resumed_at = None;
                        l.run.status = RunStatus::Paused;
                        l.run.status_reason = reason;
                        save_run(&hub, &mut l)
                    }
                    final_status => finish(&hub, &mut l, final_status, reason),
                };
                return;
            }
            Err(e) => {
                hub.runs.lock().unwrap().remove(&run_id);
                for t in workers.values() {
                    t.cancel();
                }
                let _ = finish(&hub, &mut l, RunStatus::Failed, Some(format!("Internal error: {}", e.message)));
                return;
            }
        }
    }
    hub.runs.lock().unwrap().remove(&run_id);
}

enum Step {
    Continue,
    Again,
    Stop(RunStatus, Option<String>),
}

fn finish(hub: &Hub, l: &mut Loaded, status: RunStatus, reason: Option<String>) -> NextResult<()> {
    let now = now_ms();
    for slot in l.slots.iter_mut().filter(|s| !s.m.status.is_final()) {
        slot.m.status = if status == RunStatus::Cancelled { MissionStatus::Cancelled } else { MissionStatus::Skipped };
        slot.m.ended_at = Some(now);
        save_slot(hub, slot)?;
    }
    for agent in l.run.agents.iter_mut() {
        agent.state = if status == RunStatus::Completed { SessionState::Done } else { SessionState::Idle };
    }
    l.st.active_ms = elapsed(&l.st);
    l.st.resumed_at = None;
    l.run.status = status;
    l.run.status_reason = reason.or_else(|| l.st.note.clone());
    l.run.ended_at = Some(now);
    approvals::cancel_for_run(hub, &l.run.id)?;
    save_run(hub, l)?;
    let line = match status {
        RunStatus::Completed => "Run completed.".to_string(),
        RunStatus::Cancelled => "Run cancelled.".to_string(),
        _ => format!("Run stopped: {}", l.run.status_reason.clone().unwrap_or_default()),
    };
    system_line(hub, &l.run, &line);
    Ok(())
}

fn tick(hub: &Arc<Hub>, l: &mut Loaded, messages: Vec<Msg>, workers: &mut HashMap<String, CancelToken>, control: &RunControl) -> NextResult<Step> {
    let mut again = false;
    for msg in messages {
        match msg {
            Msg::Wake => {}
            Msg::Limits(limits) => {
                l.run.limits = limits;
                l.st.warned.clear();
            }
            Msg::Handoff(id, text) => {
                apply_handoff(hub, l, &id, &text)?;
                again = true;
            }
            Msg::Done(id, outcome, changed) => {
                workers.remove(&id);
                on_done(hub, l, &id, outcome, changed, control)?;
                again = true;
            }
        }
    }

    if control.cancel.is_cancelled() {
        for t in workers.values() {
            t.cancel();
        }
        if workers.is_empty() {
            return Ok(Step::Stop(RunStatus::Cancelled, Some("Cancelled by you.".into())));
        }
        save_run(hub, l)?;
        return Ok(Step::Continue);
    }

    // The run's own approval: starting with write access, or the supervisor's plan.
    if let Some(id) = l.st.run_approval.clone() {
        let approval = hub.store.get_approval(&id)?;
        match approval.as_ref().map(|a| (a.kind, a.status)) {
            Some((_, ApprovalStatus::Pending)) => {
                if l.run.status != RunStatus::WaitingApproval {
                    l.run.status = RunStatus::WaitingApproval;
                    save_run(hub, l)?;
                }
                return Ok(Step::Continue);
            }
            Some((ApprovalKind::RunStart, ApprovalStatus::Allowed)) => l.st.run_approval = None,
            Some((ApprovalKind::PlanReview, ApprovalStatus::Allowed)) => {
                l.st.run_approval = None;
                if let Some(specs) = l.st.pending_plan.take() {
                    add_specs(hub, l, &specs, false)?;
                    l.st.stage = Stage::Execute;
                }
                again = true;
            }
            Some((ApprovalKind::RunStart, _)) => return Ok(Step::Stop(RunStatus::Cancelled, Some("You refused to start the run.".into()))),
            Some((ApprovalKind::PlanReview, _)) => return Ok(Step::Stop(RunStatus::Failed, Some("You rejected the supervisor's plan.".into()))),
            _ => l.st.run_approval = None,
        }
    }

    // Missions waiting for more rights.
    for i in 0..l.slots.len() {
        let Some(aid) = l.slots[i].s.approval_id.clone() else { continue };
        if l.slots[i].m.status != MissionStatus::WaitingApproval {
            continue;
        }
        let Some(a) = hub.store.get_approval(&aid)? else { continue };
        match a.status {
            ApprovalStatus::Pending => {}
            ApprovalStatus::Allowed => {
                let slot = &mut l.slots[i];
                slot.s.permission = Some(PermissionMode::WorkspaceWrite);
                slot.s.resume_note = Some("You now have permission to edit files in the project. Continue the mission you were refused, then summarise what you changed.".into());
                slot.s.approval_id = None;
                slot.m.status = MissionStatus::Queued;
                save_slot(hub, slot)?;
                again = true;
            }
            _ => {
                let slot = &mut l.slots[i];
                slot.s.approval_id = None;
                slot.m.status = MissionStatus::Done;
                slot.m.ended_at = Some(now_ms());
                save_slot(hub, slot)?;
                again = true;
            }
        }
    }
    // A refused file conflict pauses the run.
    let mut conflict_refused = false;
    let mut still_pending = Vec::new();
    for id in l.st.conflict_approvals.clone() {
        match hub.store.get_approval(&id)?.map(|a| a.status) {
            Some(ApprovalStatus::Pending) => still_pending.push(id),
            Some(ApprovalStatus::Denied) => conflict_refused = true,
            _ => {}
        }
    }
    l.st.conflict_approvals = still_pending;
    if conflict_refused {
        control.pause.store(true, Relaxed);
        l.st.note = Some("Paused after a file conflict.".into());
    }

    // Limits.
    if let Some(limit) = check_limits(hub, l) {
        for t in workers.values() {
            t.cancel();
        }
        if workers.is_empty() {
            return Ok(Step::Stop(RunStatus::Paused, Some(format!("Limit reached: {limit}"))));
        }
        save_run(hub, l)?;
        return Ok(Step::Continue);
    }
    if control.pause.load(Relaxed) {
        if workers.is_empty() {
            let reason = l.st.note.take().unwrap_or_else(|| "Paused by you.".into());
            return Ok(Step::Stop(RunStatus::Paused, Some(reason)));
        }
        save_run(hub, l)?;
        return Ok(Step::Continue);
    }

    refresh_statuses(hub, l)?;
    let started = schedule(hub, l, workers, control)?;
    if started {
        again = true;
    }

    let busy = l.slots.iter().any(|s| matches!(s.m.status, MissionStatus::Running | MissionStatus::Queued | MissionStatus::Blocked));
    let waiting = l.slots.iter().any(|s| matches!(s.m.status, MissionStatus::WaitingApproval | MissionStatus::WaitingHandoff));
    if workers.is_empty() && !waiting {
        let queued = l.slots.iter().any(|s| s.m.status == MissionStatus::Queued);
        if queued && l.run.usage.iterations >= l.run.limits.max_iterations {
            warn_limit(hub, l, LimitName::MaxIterations, LimitLevel::Reached, l.run.usage.iterations as f64, l.run.limits.max_iterations as f64);
            return Ok(Step::Stop(RunStatus::Paused, Some("Limit reached: maxIterations".into())));
        }
        if !busy {
            if advance(hub, l)? {
                again = true;
            } else {
                let failed = l.slots.iter().find(|s| s.m.status == MissionStatus::Failed);
                return Ok(match failed {
                    Some(f) => Step::Stop(RunStatus::Failed, Some(format!("A mission failed: {}", f.m.title))),
                    None if l.slots.iter().any(|s| s.m.status == MissionStatus::Done) => Step::Stop(RunStatus::Completed, None),
                    None => Step::Stop(RunStatus::Failed, Some("Nothing was done.".into())),
                });
            }
        }
    }
    let pending = !hub.store.pending_approvals(Some(&l.run.id))?.is_empty();
    l.run.status = if pending { RunStatus::WaitingApproval } else { RunStatus::Running };
    save_run(hub, l)?;
    Ok(if again { Step::Again } else { Step::Continue })
}

fn warn_limit(hub: &Hub, l: &mut Loaded, limit: LimitName, level: LimitLevel, used: f64, max: f64) {
    let key = format!("{}:{}", serde_json::to_value(limit).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), if level == LimitLevel::Warning { "warning" } else { "reached" });
    if !l.st.warned.contains(&key) {
        l.st.warned.push(key);
        hub.emit(events::LIMIT_WARNING, &LimitWarning { run_id: l.run.id.clone(), limit, level, used, max });
    }
}

/// Warns at 80 %; returns the name of a limit reached (iterations are checked before starting a turn).
fn check_limits(hub: &Hub, l: &mut Loaded) -> Option<String> {
    let lim = l.run.limits.clone();
    let checks = [
        (LimitName::MaxDurationSec, elapsed(&l.st) as f64 / 1000.0, lim.max_duration_sec.map(|v| v as f64), "maxDurationSec"),
        (LimitName::MaxTokens, (l.run.usage.input_tokens + l.run.usage.output_tokens) as f64, lim.max_tokens.map(|v| v as f64), "maxTokens"),
        (LimitName::MaxCostUsd, l.run.usage.cost_usd.unwrap_or(0.0), lim.max_cost_usd, "maxCostUsd"),
        (LimitName::MaxIterations, l.run.usage.iterations as f64, Some(lim.max_iterations as f64), "maxIterations"),
    ];
    let mut reached = None;
    for (name, used, max, label) in checks {
        let Some(max) = max else { continue };
        if used >= max * 0.8 {
            warn_limit(hub, l, name, LimitLevel::Warning, used, max);
        }
        if used >= max && name != LimitName::MaxIterations && reached.is_none() {
            warn_limit(hub, l, name, LimitLevel::Reached, used, max);
            reached = Some(label.to_string());
        }
    }
    reached
}

fn refresh_statuses(hub: &Hub, l: &mut Loaded) -> NextResult<()> {
    let status_of: HashMap<String, MissionStatus> = l.slots.iter().map(|s| (s.m.id.clone(), s.m.status)).collect();
    for slot in l.slots.iter_mut() {
        if !matches!(slot.m.status, MissionStatus::Blocked | MissionStatus::Queued) {
            continue;
        }
        let deps: Vec<MissionStatus> = slot.m.depends_on.iter().map(|d| status_of.get(d).copied().unwrap_or(MissionStatus::Failed)).collect();
        let next = if deps.iter().any(|s| matches!(s, MissionStatus::Failed | MissionStatus::Skipped | MissionStatus::Cancelled)) {
            MissionStatus::Skipped
        } else if deps.iter().all(|s| *s == MissionStatus::Done) {
            MissionStatus::Queued
        } else {
            MissionStatus::Blocked
        };
        if next != slot.m.status {
            slot.m.status = next;
            if next == MissionStatus::Skipped {
                slot.m.ended_at = Some(now_ms());
            }
            save_slot(hub, slot)?;
        }
    }
    Ok(())
}

fn schedule(hub: &Arc<Hub>, l: &mut Loaded, workers: &mut HashMap<String, CancelToken>, control: &RunControl) -> NextResult<bool> {
    let max = if l.run.mode == RunMode::Sequential { 1 } else { l.run.limits.max_parallel.max(1) as usize };
    let mut started = false;
    for i in 0..l.slots.len() {
        if l.slots[i].m.status != MissionStatus::Queued {
            continue;
        }
        let Some(agent) = l.slots[i].m.agent_id.as_ref().and_then(|id| l.run.agents.iter().find(|a| &a.id == id)).cloned() else {
            let slot = &mut l.slots[i];
            slot.m.status = MissionStatus::Failed;
            slot.m.error = Some(BooferError::invalid("agentId", "This mission has no agent."));
            save_slot(hub, slot)?;
            continue;
        };
        let info = hub.registry.cached_info(agent.connector_id);
        if !info.as_ref().is_some_and(|i| i.has(Capability::Chat)) {
            // Antigravity, by hand: the user runs it and pastes the result.
            let prompt = build_prompt(hub, l, i, &agent)?;
            let slot = &mut l.slots[i];
            slot.m.prompt = prompt;
            slot.m.status = MissionStatus::WaitingHandoff;
            slot.m.started_at = Some(now_ms());
            save_slot(hub, slot)?;
            let (title, id) = (slot.m.title.clone(), slot.m.id.clone());
            bus(hub, &l.run.id, "boofer", &agent.id, BusKind::Task, &format!("Hand-off: copy the mission \"{title}\" into {} and paste its result back.", agent.connector_id.as_str()), Some(&id))?;
            continue;
        }
        if workers.len() >= max || l.run.usage.iterations >= l.run.limits.max_iterations {
            break;
        }
        let agent_busy = l.slots.iter().any(|s| s.m.status == MissionStatus::Running && s.m.agent_id.as_deref() == Some(agent.id.as_str()));
        let files_taken = l.slots.iter().filter(|s| s.m.status == MissionStatus::Running).any(|s| {
            s.m.files.iter().any(|a| l.slots[i].m.files.iter().any(|b| claims_overlap(a, b)))
        });
        if agent_busy || files_taken {
            continue;
        }
        dispatch(hub, l, i, &agent, workers, control)?;
        started = true;
    }
    Ok(started)
}

fn build_prompt(hub: &Hub, l: &Loaded, i: usize, agent: &Agent) -> NextResult<String> {
    let slot = &l.slots[i];
    let bus_messages = hub.store.list_bus(&l.run.id, 500)?;
    let mut state = slot.s.clone();
    if l.st.enhance && state.kind == MissionKind::Work {
        let request = EnhanceRequest {
            text: state.brief.clone(),
            mode: EnhanceMode::Smart,
            target: EnhanceTarget {
                family: if matches!(agent.connector_id, ConnectorId::ClaudeCode | ConnectorId::AnthropicApi) { TargetFamily::Claude } else { TargetFamily::Generic },
                model: agent.model.clone(),
                connector_id: Some(agent.connector_id),
            },
            answers: vec![],
            provider: "local".into(),
            context: None,
        };
        if let Ok(EnhanceResult { status: EnhanceStatus::Done, prompt: Some(p), .. }) = super::enhance::run(&request, &LocalOnly) {
            state.brief = p;
        }
    }
    let input = PromptInput {
        run: &l.run,
        agent,
        mission: &slot.m,
        state: &state,
        dependencies: l.slots.iter().filter(|s| slot.m.depends_on.contains(&s.m.id)).map(|s| &s.m).collect(),
        // Results of real work only (not plans or reviews), and not for a check that lists them already.
        finished: l
            .slots
            .iter()
            .filter(|_| !matches!(slot.s.kind, MissionKind::Check | MissionKind::Judge))
            .filter(|s| matches!(s.s.kind, MissionKind::Work | MissionKind::Revision))
            .filter(|s| s.m.status == MissionStatus::Done && s.m.id != slot.m.id && !slot.m.depends_on.contains(&s.m.id))
            .map(|s| &s.m)
            .collect(),
        notes: bus_messages
            .iter()
            .filter(|b| matches!(b.kind, BusKind::Note | BusKind::Question))
            .filter(|b| b.to == agent.id || (b.to == "all" && l.run.context_share == ContextShare::Full))
            .filter(|b| l.run.context_share != ContextShare::Isolated || b.from == "user")
            .filter(|b| b.from != agent.id)
            .collect(),
    };
    Ok(plan::prompt_for(&input))
}

struct LocalOnly;

impl super::enhance::EnhanceBackend for LocalOnly {
    fn pick(&self, _: &str) -> Result<Option<ConnectorId>, String> {
        Ok(None)
    }
    fn ask(&self, _: ConnectorId, _: &str) -> NextResult<(String, Option<String>)> {
        Err(BooferError::internal("local only"))
    }
}

fn dispatch(hub: &Arc<Hub>, l: &mut Loaded, i: usize, agent: &Agent, workers: &mut HashMap<String, CancelToken>, control: &RunControl) -> NextResult<()> {
    let prompt = build_prompt(hub, l, i, agent)?;
    let info = hub.registry.cached_info(agent.connector_id).expect("checked");
    let remaining_budget = match (l.run.limits.max_cost_usd, info.has(Capability::Cost)) {
        (Some(max), true) => Some((max - l.run.usage.cost_usd.unwrap_or(0.0)).max(0.01)),
        _ => None,
    };
    let slot = &mut l.slots[i];
    if slot.m.started_at.is_some() {
        slot.m.attempt += 1;
    }
    slot.m.prompt = prompt.clone();
    slot.m.status = MissionStatus::Running;
    slot.m.started_at = Some(now_ms());
    slot.m.ended_at = None;
    slot.m.error = None;
    let permission = slot.s.permission.unwrap_or(agent.permission);
    slot.s.resume_note = None;
    save_slot(hub, slot)?;
    let (mission_id, title) = (slot.m.id.clone(), slot.m.title.clone());
    l.run.usage.iterations += 1;
    if let Some(a) = l.run.agents.iter_mut().find(|a| a.id == agent.id) {
        a.state = SessionState::Starting;
    }
    bus(hub, &l.run.id, "boofer", &agent.id, BusKind::Task, &format!("Mission \"{title}\""), Some(&mission_id))?;
    system_line(hub, &l.run, &format!("▶ {title} → @{}", agent.id));
    let participant = Participant {
        id: agent.id.clone(),
        connector_id: agent.connector_id,
        model: agent.model.clone(),
        display_name: info.name.clone(),
        permission,
        external_session_id: None,
    };
    let placeholder = workspace::post(hub, &l.run.conversation_id, workspace::agent_author(&participant), "", MessageStatus::Pending, None, vec![])?;
    let request = TurnRequest {
        prompt,
        system: None,
        model: agent.model.clone(),
        cwd: Some(l.run.project_path.clone().into()),
        permission,
        resume: agent.external_session_id.clone().filter(|_| info.has(Capability::Resume)),
        history: vec![],
        timeout: Duration::from_secs(l.run.limits.turn_timeout_sec),
        max_budget_usd: remaining_budget,
    };
    let token = CancelToken::default();
    workers.insert(mission_id.clone(), token.clone());
    let (hub2, tx, run_id, conversation_id, project) = (hub.clone(), control.tx.clone(), l.run.id.clone(), l.run.conversation_id.clone(), l.run.project_path.clone());
    let (agent_id, connector_id) = (agent.id.clone(), agent.connector_id);
    std::thread::spawn(move || {
        let before = git::snapshot(&project);
        let sink = TurnSink { hub: &hub2, conversation_id, participant_id: agent_id, connector_id, run_id: Some(run_id), mission_id: Some(mission_id.clone()) };
        // A connector bug must fail the mission, not leave it running forever.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| workspace::stream_turn(&sink, placeholder.clone(), &request, &token).1))
            .unwrap_or_else(|_| {
                let error = BooferError::internal("The agent connector crashed during this turn.");
                let mut m = placeholder;
                m.status = MessageStatus::Error;
                m.error = Some(error.clone());
                m.completed_at = Some(now_ms());
                let _ = hub2.store.put_message(&m);
                hub2.emit(events::MESSAGE_DONE, &m);
                Err(error)
            });
        let changed = match (before, git::snapshot(&project)) {
            (Some(b), Some(a)) => git::changed(&b, &a),
            _ => vec![],
        };
        let _ = tx.send(Msg::Done(mission_id, outcome, changed));
    });
    Ok(())
}

fn on_done(hub: &Arc<Hub>, l: &mut Loaded, id: &str, outcome: NextResult<TurnOutcome>, changed: Vec<String>, control: &RunControl) -> NextResult<()> {
    let Some(i) = l.slots.iter().position(|s| s.m.id == id) else { return Ok(()) };
    let agent_id = l.slots[i].m.agent_id.clone().unwrap_or_default();
    let now = now_ms();
    if let Some(a) = l.run.agents.iter_mut().find(|a| a.id == agent_id) {
        a.state = SessionState::Idle;
    }
    match outcome {
        Ok(out) => {
            if let Some(u) = out.usage.input_tokens {
                l.run.usage.input_tokens += u;
            }
            if let Some(u) = out.usage.output_tokens {
                l.run.usage.output_tokens += u;
            }
            if let Some(c) = out.usage.cost_usd {
                l.run.usage.cost_usd = Some(l.run.usage.cost_usd.unwrap_or(0.0) + c);
            }
            let agent = l.run.agents.iter_mut().find(|a| a.id == agent_id);
            let (connector, permission) = match agent {
                Some(a) => {
                    if out.session_id.is_some() {
                        a.external_session_id = out.session_id.clone();
                    }
                    (a.connector_id, l.slots[i].s.permission.unwrap_or(a.permission))
                }
                None => (ConnectorId::Manual, PermissionMode::ReadOnly),
            };
            let slot = &mut l.slots[i];
            slot.m.result = Some(out.text.clone());
            for f in changed {
                if !slot.m.changed_files.contains(&f) {
                    slot.m.changed_files.push(f);
                }
            }
            let can_write = hub.registry.cached_info(connector).is_some_and(|i| i.permission_modes.contains(&PermissionMode::WorkspaceWrite));
            if !out.denied_tools.is_empty() && permission == PermissionMode::ReadOnly && can_write {
                let approval = approvals::request(hub, NewApproval {
                    kind: ApprovalKind::PermissionEscalation,
                    title: format!("@{agent_id} wants to change files"),
                    detail: format!(
                        "The mission \"{}\" was refused: {}. Allow re-runs it with permission to edit files in {}.",
                        slot.m.title,
                        out.denied_tools.join(", "),
                        l.run.project_path
                    ),
                    run_id: Some(l.run.id.clone()),
                    mission_id: Some(slot.m.id.clone()),
                    conversation_id: None,
                    connector_id: Some(connector),
                    data: Some(serde_json::json!({ "tools": out.denied_tools })),
                })?;
                slot.s.approval_id = Some(approval.id);
                slot.m.status = MissionStatus::WaitingApproval;
            } else {
                slot.m.status = MissionStatus::Done;
                slot.m.ended_at = Some(now);
            }
            save_slot(hub, slot)?;
            let (mission_kind, of) = (slot.s.kind, slot.s.of.clone());
            let (kind, to) = match mission_kind {
                MissionKind::Review => {
                    let author = of.as_ref().and_then(|of| l.slots.iter().find(|s| &s.m.id == of)).and_then(|s| s.m.agent_id.clone()).unwrap_or_else(|| "all".into());
                    (BusKind::Critique, author)
                }
                MissionKind::Plan => (BusKind::Plan, "all".to_string()),
                MissionKind::Judge | MissionKind::Check => (BusKind::Verdict, "all".to_string()),
                _ => (BusKind::Result, "all".to_string()),
            };
            let mission_id = l.slots[i].m.id.clone();
            bus(hub, &l.run.id, &agent_id, &to, kind, &out.text, Some(&mission_id))?;
            // Notes to agents the answer mentions.
            let agents: Vec<Participant> = l.run.agents.iter().map(|a| Participant {
                id: a.id.clone(), connector_id: a.connector_id, model: None, display_name: a.role.clone(), permission: a.permission, external_session_id: None,
            }).collect();
            for mention in workspace::parse_mentions(&out.text, &agents).into_iter().filter(|m| *m != agent_id) {
                bus(hub, &l.run.id, &agent_id, &mention, BusKind::Note, &clip(&out.text, 4000), Some(&mission_id))?;
            }
            // Files a still-running mission declared.
            let changed_files = l.slots[i].m.changed_files.clone();
            for other in l.slots.iter().filter(|s| s.m.status == MissionStatus::Running && s.m.id != mission_id) {
                let hits: Vec<String> = changed_files.iter().filter(|f| other.m.files.iter().any(|c| claim_covers(c, f))).cloned().collect();
                if hits.is_empty() {
                    continue;
                }
                let approval = approvals::request(hub, NewApproval {
                    kind: ApprovalKind::FileConflict,
                    title: format!("@{agent_id} changed files of \"{}\"", other.m.title),
                    detail: format!("{} belong to a mission that is still running. Allow keeps going; Deny pauses the run so you can check.", hits.join(", ")),
                    run_id: Some(l.run.id.clone()),
                    mission_id: Some(other.m.id.clone()),
                    conversation_id: None,
                    connector_id: None,
                    data: Some(serde_json::json!({ "files": hits, "by": mission_id })),
                })?;
                l.st.conflict_approvals.push(approval.id);
            }
        }
        Err(e) if e.code == ErrorCode::Cancelled || (e.code == ErrorCode::LimitExceeded && !control.cancel.is_cancelled()) => {
            let slot = &mut l.slots[i];
            if control.cancel.is_cancelled() {
                slot.m.status = MissionStatus::Cancelled;
                slot.m.ended_at = Some(now);
            } else {
                // Stopped by a pause or a limit: it runs again on resume.
                slot.m.status = MissionStatus::Queued;
                slot.s.requeue = true;
                slot.s.resume_note = Some(RESUME_NOTE.into());
            }
            save_slot(hub, slot)?;
        }
        Err(e) => {
            let slot = &mut l.slots[i];
            slot.m.status = MissionStatus::Failed;
            slot.m.error = Some(e.clone());
            slot.m.ended_at = Some(now);
            save_slot(hub, slot)?;
            let (title, mid) = (slot.m.title.clone(), slot.m.id.clone());
            bus(hub, &l.run.id, "boofer", "all", BusKind::System, &format!("\"{title}\" failed: {}", e.message), Some(&mid))?;
        }
    }
    Ok(())
}

fn apply_handoff(hub: &Hub, l: &mut Loaded, id: &str, text: &str) -> NextResult<()> {
    let Some(slot) = l.slots.iter_mut().find(|s| s.m.id == id && s.m.status == MissionStatus::WaitingHandoff) else { return Ok(()) };
    slot.m.status = MissionStatus::Done;
    slot.m.result = Some(text.to_string());
    slot.m.ended_at = Some(now_ms());
    save_slot(hub, slot)?;
    let (agent, mid, title) = (slot.m.agent_id.clone().unwrap_or_default(), slot.m.id.clone(), slot.m.title.clone());
    bus(hub, &l.run.id, &agent, "all", BusKind::Result, text, Some(&mid))?;
    system_line(hub, &l.run, &format!("✓ {title}: result pasted for @{agent}."));
    Ok(())
}

/// What a mode does when nothing is running: new missions (true) or the end (false).
fn advance(hub: &Hub, l: &mut Loaded) -> NextResult<bool> {
    let budget_left = l.run.limits.max_iterations.saturating_sub(l.run.usage.iterations);
    match l.run.mode {
        RunMode::Sequential | RunMode::Parallel => Ok(false),
        RunMode::Debate => advance_debate(hub, l, budget_left),
        RunMode::Review => advance_review(hub, l, budget_left),
        RunMode::Supervisor => advance_supervisor(hub, l, budget_left),
    }
}

fn advance_debate(hub: &Hub, l: &mut Loaded, budget_left: u32) -> NextResult<bool> {
    let (judge, debaters) = judge_and_debaters(&l.run);
    let (judge, debaters): (Agent, Vec<Agent>) = (judge.clone(), debaters.into_iter().cloned().collect());
    let rounds = ((l.run.limits.max_iterations.saturating_sub(1)) / debaters.len().max(1) as u32).clamp(1, 3);
    if l.slots.iter().any(|s| s.s.kind == MissionKind::Judge) {
        return Ok(false);
    }
    let positions = |l: &Loaded, round: u32| -> Vec<(String, String)> {
        l.slots
            .iter()
            .filter(|s| s.s.kind == MissionKind::Position && s.s.round == round && s.m.status == MissionStatus::Done)
            .map(|s| (s.m.agent_id.clone().unwrap_or_default(), s.m.result.clone().unwrap_or_default()))
            .collect()
    };
    let goal = l.run.goal.clone();
    if l.st.round == 0 || (l.st.round < rounds && budget_left as usize > debaters.len()) {
        let next = l.st.round + 1;
        let previous = positions(l, l.st.round);
        if l.st.round > 0 && previous.is_empty() {
            l.st.note = Some("No position was given.".into());
            return Ok(false);
        }
        for d in &debaters {
            let brief = if next == 1 {
                format!("{goal}\n\nGive your position on this with your reasoning. Be concrete and say what you are unsure about.")
            } else {
                let others: Vec<String> = previous.iter().filter(|(a, _)| a != &d.id).map(|(a, p)| format!("### @{a}\n{}", clip(p, 4000))).collect();
                format!("{goal}\n\nRound {next}. The other agents' latest positions:\n\n{}\n\nDefend or revise your position: answer their strongest arguments, concede what is right.", others.join("\n\n"))
            };
            let key = unique_key(l, &format!("position-r{next}-{}", d.id));
            add_mission(hub, l, key, &format!("Position, round {next} (@{})", d.id), &brief, Some(d.id.clone()), vec![], vec![], MissionKind::Position, next, None)?;
        }
        l.st.round = next;
        return Ok(true);
    }
    let finals = positions(l, l.st.round);
    if finals.is_empty() {
        l.st.note = Some("No position was given.".into());
        return Ok(false);
    }
    let all: Vec<String> = finals.iter().map(|(a, p)| format!("### @{a}\n{}", clip(p, 6000))).collect();
    let brief = format!("{goal}\n\nThe debate is over. Final positions:\n\n{}\n\nAs the judge, give the final answer: the decision, why, and what remains disputed.", all.join("\n\n"));
    let key = unique_key(l, "verdict");
    add_mission(hub, l, key, "Verdict", &brief, Some(judge.id.clone()), vec![], vec![], MissionKind::Judge, l.st.round, None)?;
    Ok(true)
}

fn advance_review(hub: &Hub, l: &mut Loaded, budget_left: u32) -> NextResult<bool> {
    let reviewers: Vec<Agent> = reviewers_of(&l.run).into_iter().cloned().collect();
    let mut progressed = false;
    // Finished work without reviews: ask the reviewers.
    let to_review: Vec<usize> = (0..l.slots.len())
        .filter(|&i| matches!(l.slots[i].s.kind, MissionKind::Work | MissionKind::Revision) && l.slots[i].m.status == MissionStatus::Done && !l.slots[i].s.reviews_created)
        .collect();
    for i in to_review {
        if budget_left < reviewers.len() as u32 {
            l.st.note = Some("Stopped before review: the iteration limit was reached.".into());
            break;
        }
        let (work_id, title, result, files) = {
            let m = &l.slots[i].m;
            (m.id.clone(), m.title.clone(), m.result.clone().unwrap_or_default(), m.changed_files.clone())
        };
        for r in &reviewers {
            let brief = format!(
                "Review this work for the mission \"{title}\".\n\nWhat the author reported:\n{}\n\nFiles changed: {}",
                clip(&result, 8000),
                if files.is_empty() { "(none reported)".into() } else { files.join(", ") }
            );
            let key = unique_key(l, &format!("review-{}", r.id));
            add_mission(hub, l, key, &format!("Review of \"{title}\" (@{})", r.id), &brief, Some(r.id.clone()), vec![work_id.clone()], files.clone(), MissionKind::Review, 0, Some(work_id.clone()))?;
        }
        l.slots[i].s.reviews_created = true;
        save_slot(hub, &l.slots[i])?;
        progressed = true;
    }
    // Reviews in: approved, or one more revision.
    let decided: Vec<usize> = (0..l.slots.len())
        .filter(|&i| l.slots[i].s.reviews_created && !l.slots[i].s.decided)
        .filter(|&i| {
            let id = &l.slots[i].m.id;
            let reviews: Vec<&Slot> = l.slots.iter().filter(|s| s.s.kind == MissionKind::Review && s.s.of.as_ref() == Some(id)).collect();
            !reviews.is_empty() && reviews.iter().all(|s| s.m.status.is_final())
        })
        .collect();
    for i in decided {
        let work_id = l.slots[i].m.id.clone();
        let reviews: Vec<(String, String, bool)> = l
            .slots
            .iter()
            .filter(|s| s.s.kind == MissionKind::Review && s.s.of.as_ref() == Some(&work_id) && s.m.status == MissionStatus::Done)
            .map(|s| {
                let text = s.m.result.clone().unwrap_or_default();
                (s.m.agent_id.clone().unwrap_or_default(), text.clone(), plan::approved(&text))
            })
            .collect();
        l.slots[i].s.decided = true;
        save_slot(hub, &l.slots[i])?;
        let approved = !reviews.is_empty() && reviews.iter().all(|(_, _, ok)| *ok);
        let cycle = l.slots[i].s.round + 1;
        if approved {
            bus(hub, &l.run.id, "boofer", "all", BusKind::Verdict, &format!("\"{}\" approved by every reviewer.", l.slots[i].m.title), Some(&work_id))?;
            continue;
        }
        if budget_left <= reviewers.len() as u32 + 1 {
            l.st.note = Some(format!("Stopped after {cycle} review round(s): changes are still requested and the iteration limit is reached."));
            continue;
        }
        let critiques: Vec<String> = reviews.iter().filter(|(_, _, ok)| !ok).map(|(a, t, _)| format!("### @{a}\n{}", clip(t, 6000))).collect();
        let (author, title, files) = (l.slots[i].m.agent_id.clone(), l.slots[i].m.title.clone(), l.slots[i].m.files.clone());
        let brief = format!("The reviewers asked for changes on \"{title}\":\n\n{}\n\nAddress every point (or explain why not), then summarise what you changed.", critiques.join("\n\n"));
        let key = unique_key(l, "revision");
        let review_ids: Vec<String> = l.slots.iter().filter(|s| s.s.kind == MissionKind::Review && s.s.of.as_ref() == Some(&work_id)).map(|s| s.m.id.clone()).collect();
        let id = add_mission(hub, l, key, &format!("Revision {cycle} of \"{title}\""), &brief, author, review_ids, files, MissionKind::Revision, cycle, Some(work_id))?;
        if let Some(slot) = l.slots.iter_mut().find(|s| s.m.id == id) {
            slot.s.round = cycle;
            save_slot(hub, slot)?;
        }
        progressed = true;
    }
    Ok(progressed)
}

fn advance_supervisor(hub: &Hub, l: &mut Loaded, budget_left: u32) -> NextResult<bool> {
    let supervisor = supervisor_of(&l.run).clone();
    let agent_ids: Vec<String> = l.run.agents.iter().map(|a| a.id.clone()).collect();
    let last_of = |l: &Loaded, kind: MissionKind| l.slots.iter().rev().find(|s| s.s.kind == kind).map(|s| (s.m.status, s.m.result.clone().unwrap_or_default()));
    match l.st.stage {
        Stage::Start => {
            let key = unique_key(l, "plan");
            let goal = l.run.goal.clone();
            add_mission(hub, l, key, "Plan the run", &goal, Some(supervisor.id.clone()), vec![], vec![], MissionKind::Plan, 0, None)?;
            l.st.stage = Stage::Plan;
            Ok(true)
        }
        Stage::Plan | Stage::Check => {
            let kind = if l.st.stage == Stage::Plan { MissionKind::Plan } else { MissionKind::Check };
            let Some((MissionStatus::Done, answer)) = last_of(l, kind) else { return Ok(false) };
            if l.st.stage == Stage::Check && answer.lines().rev().any(|line| line.trim().trim_matches(['*', '`']).eq_ignore_ascii_case("done")) && plan::parse_plan(&answer).is_err() {
                l.st.stage = Stage::Done;
                return Ok(false);
            }
            let taken: Vec<String> = l.slots.iter().map(|s| s.m.key.clone()).collect();
            let checked = plan::parse_plan(&answer).and_then(|p| plan::check_plan(&p, &agent_ids, &taken));
            match checked {
                Err(reason) if l.st.plan_attempts < 1 && budget_left > 0 => {
                    l.st.plan_attempts += 1;
                    let brief = format!("{}\n\nYour previous plan could not be used: {reason}\nSend a corrected plan.", l.run.goal);
                    let key = unique_key(l, "plan");
                    add_mission(hub, l, key, "Plan the run (corrected)", &brief, Some(supervisor.id.clone()), vec![], vec![], kind, 0, None)?;
                    Ok(true)
                }
                Err(reason) => {
                    if l.st.stage == Stage::Check {
                        l.st.note = Some(format!("The supervisor's follow-up plan could not be used: {reason}"));
                        l.st.stage = Stage::Done;
                        return Ok(false);
                    }
                    let slot = l.slots.iter_mut().rev().find(|s| s.s.kind == MissionKind::Plan).expect("plan exists");
                    slot.m.status = MissionStatus::Failed;
                    slot.m.error = Some(BooferError::invalid("plan", reason));
                    save_slot(hub, slot)?;
                    Ok(false)
                }
                Ok(specs) if budget_left < specs.len() as u32 + 1 => {
                    l.st.note = Some("The supervisor's plan needs more turns than the iteration limit leaves.".into());
                    Ok(false)
                }
                Ok(specs) => {
                    l.st.plan_attempts = 0;
                    bus(hub, &l.run.id, &supervisor.id, "all", BusKind::Plan, &format!("{} mission(s): {}", specs.len(), specs.iter().map(|s| s.title.clone()).collect::<Vec<_>>().join(", ")), None)?;
                    if hub.config().orchestra.review_plans {
                        let approval = approvals::request(hub, NewApproval {
                            kind: ApprovalKind::PlanReview,
                            title: format!("Plan for \"{}\"", l.run.title),
                            detail: specs.iter().map(|s| format!("• {} → @{}", s.title, s.agent_id.clone().unwrap_or_else(|| "auto".into()))).collect::<Vec<_>>().join("\n"),
                            run_id: Some(l.run.id.clone()),
                            mission_id: None,
                            conversation_id: None,
                            connector_id: None,
                            data: Some(serde_json::json!({ "plan": specs })),
                        })?;
                        l.st.pending_plan = Some(specs);
                        l.st.run_approval = Some(approval.id);
                        l.st.stage = Stage::Approve;
                    } else {
                        add_specs(hub, l, &specs, false)?;
                        l.st.stage = Stage::Execute;
                    }
                    Ok(true)
                }
            }
        }
        Stage::Approve => Ok(false),
        Stage::Execute => {
            if budget_left == 0 {
                l.st.note = Some("Finished without the supervisor's final check: the iteration limit was reached.".into());
                return Ok(false);
            }
            let results: Vec<String> = l
                .slots
                .iter()
                .filter(|s| s.s.kind == MissionKind::Work)
                .map(|s| format!("### {} (@{}) — {}\n{}", s.m.title, s.m.agent_id.clone().unwrap_or_default(), serde_json::to_value(s.m.status).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), clip(&s.m.result.clone().unwrap_or_default(), 3000)))
                .collect();
            let brief = format!("{}\n\nResults of the missions:\n\n{}", l.run.goal, results.join("\n\n"));
            let key = unique_key(l, "check");
            add_mission(hub, l, key, "Check the results", &brief, Some(supervisor.id.clone()), vec![], vec![], MissionKind::Check, 0, None)?;
            l.st.stage = Stage::Check;
            Ok(true)
        }
        Stage::Done => Ok(false),
    }
}
