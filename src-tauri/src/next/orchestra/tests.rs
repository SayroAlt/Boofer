//! Multi-agent scenarios, end to end, with scripted agents.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::next::connectors::fake::{answer, Fake};
use crate::next::connectors::{manual::Manual, Connector};
use crate::next::workspace::tests::{hub_with, project};

fn agent(id: &str, role: &str, connector: ConnectorId) -> AgentSpec {
    AgentSpec { id: Some(id.into()), role: role.into(), connector_id: connector, model: None, permission: PermissionMode::ReadOnly, instructions: None }
}

fn mission(key: &str, agent: Option<&str>, deps: &[&str], files: &[&str]) -> MissionSpec {
    MissionSpec {
        key: key.into(),
        title: format!("Mission {key}"),
        prompt: format!("Do {key}."),
        agent_id: agent.map(String::from),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        files: files.iter().map(|f| f.to_string()).collect(),
    }
}

fn spec(mode: RunMode, agents: Vec<AgentSpec>, missions: Vec<MissionSpec>) -> RunSpec {
    RunSpec {
        title: "Test run".into(),
        goal: "Ship the feature.".into(),
        mode,
        project_path: project(),
        agents,
        missions,
        limits: RunLimits { max_duration_sec: None, turn_timeout_sec: 60, max_tokens: None, max_iterations: 20, max_cost_usd: None, max_parallel: 3 },
        context_share: ContextShare::Summaries,
        enhance_prompts: false,
    }
}

fn wait_for(hub: &Hub, run_id: &str, done: impl Fn(&Run) -> bool) -> RunDetail {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let d = detail(hub, run_id).unwrap();
        if done(&d.run) && !hub.runs.lock().unwrap().contains_key(run_id) {
            return d;
        }
        assert!(Instant::now() < deadline, "run stuck: {:?} {:?}", d.run.status, d.missions.iter().map(|m| (&m.key, m.status)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ended(run: &Run) -> bool {
    run.status.is_final() || run.status == RunStatus::Paused
}

fn wait_mission(hub: &Hub, run_id: &str, status: MissionStatus) -> RunDetail {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let d = detail(hub, run_id).unwrap();
        if d.missions.iter().any(|m| m.status == status) {
            return d;
        }
        assert!(Instant::now() < deadline, "no mission reached {status:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn sequential_runs_in_order_and_passes_results_on() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |req, n| answer(&format!("result {n}{}", if req.prompt.contains("result 0") { " (saw 0)" } else { "" })));
    let (hub, rec) = hub_with(vec![claude.clone()]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("builder", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[]), mission("b", None, &[], &[])])).unwrap();
    assert_eq!(run.status, RunStatus::Draft);
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed, "{:?}", d.run.status_reason);
    assert_eq!(d.missions[1].result.as_deref(), Some("result 1 (saw 0)"));
    assert_eq!(d.missions[1].depends_on, vec![d.missions[0].id.clone()]);
    let prompts = claude.prompts();
    assert!(prompts[1].contains("## Results you build on") && prompts[1].contains("### Mission a (@builder)"));
    // The same agent keeps its session from one mission to the next.
    assert_eq!(claude.calls.lock().unwrap()[1].resume.as_deref(), Some("sess-1"));
    assert_eq!((d.run.usage.iterations, d.run.usage.input_tokens, d.run.usage.output_tokens), (2, 200, 20));
    assert!((d.run.usage.cost_usd.unwrap() - 0.02).abs() < 1e-9);
    assert!(d.bus.iter().any(|b| b.kind == BusKind::Task) && d.bus.iter().filter(|b| b.kind == BusKind::Result).count() == 2);
    // The transcript holds every turn.
    let transcript = hub.store.list_messages(&d.run.conversation_id, None, 100).unwrap().0;
    assert!(transcript.iter().any(|m| m.text == "result 0"));
    assert!(!rec.named(events::RUN_UPDATED).is_empty() && !rec.named(events::MISSION_UPDATED).is_empty());
}

#[test]
fn parallel_runs_at_once_but_never_on_the_same_files() {
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let same_file_together = Arc::new(Mutex::new(false));
    let active: Arc<Mutex<Vec<String>>> = Arc::default();
    let (r, p, s, a) = (running.clone(), peak.clone(), same_file_together.clone(), active.clone());
    let claude = Fake::new(ConnectorId::ClaudeCode, move |req, _| {
        let key = ["a", "b", "c"].into_iter().find(|k| req.prompt.contains(&format!("## Mission: Mission {k}"))).unwrap().to_string();
        {
            let mut act = a.lock().unwrap();
            if (key == "a" && act.contains(&"b".to_string())) || (key == "b" && act.contains(&"a".to_string())) {
                *s.lock().unwrap() = true;
            }
            act.push(key.clone());
        }
        let now = r.fetch_add(1, SeqCst) + 1;
        p.fetch_max(now, SeqCst);
        // a and c share no file: each waits (a bounded time) to see the other one start.
        if key != "b" {
            let deadline = Instant::now() + Duration::from_secs(3);
            while r.load(SeqCst) < 2 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            p.fetch_max(r.load(SeqCst), SeqCst);
        }
        std::thread::sleep(Duration::from_millis(20));
        r.fetch_sub(1, SeqCst);
        a.lock().unwrap().retain(|k| k != &key);
        answer(&format!("did {key}"))
    });
    let (hub, _) = hub_with(vec![claude]);
    let agents = vec![agent("one", "builder", ConnectorId::ClaudeCode), agent("two", "builder", ConnectorId::ClaudeCode), agent("three", "builder", ConnectorId::ClaudeCode)];
    let missions = vec![mission("a", Some("one"), &[], &["src/a.rs"]), mission("b", Some("two"), &[], &["src/"]), mission("c", Some("three"), &[], &["docs/x.md"])];
    let run = create_run(&hub, spec(RunMode::Parallel, agents, missions)).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed, "{:?} {:?}", d.run.status_reason, d.missions.iter().map(|m| (&m.key, m.status, m.error.as_ref().map(|e| e.message.clone()))).collect::<Vec<_>>());
    assert!(peak.load(SeqCst) >= 2, "missions without shared files run together");
    assert!(!*same_file_together.lock().unwrap(), "a and b claim the same files");
}

#[test]
fn a_failure_skips_what_depends_on_it() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |req, _| {
        if req.prompt.contains("Mission a") && !req.prompt.contains("Mission b") { Err(BooferError::new(ErrorCode::ConnectorFailed, "boom")) } else { answer("ok") }
    });
    let (hub, _) = hub_with(vec![claude]);
    let run = create_run(&hub, spec(RunMode::Parallel, vec![agent("one", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[]), mission("b", None, &["a"], &[]), mission("c", None, &[], &[])])).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    let status: Vec<MissionStatus> = d.missions.iter().map(|m| m.status).collect();
    assert_eq!(status, vec![MissionStatus::Failed, MissionStatus::Skipped, MissionStatus::Done]);
    assert_eq!(d.run.status, RunStatus::Failed);
    assert_eq!(d.missions[0].error.as_ref().unwrap().message, "boom");
    assert!(d.run.status_reason.unwrap().contains("Mission a"));
}

#[test]
fn review_loops_until_every_reviewer_approves() {
    let author = Fake::new(ConnectorId::ClaudeCode, |req, n| {
        if n == 1 {
            assert!(req.prompt.contains("Add the missing test."), "{}", req.prompt);
        }
        answer(&format!("work v{n}"))
    });
    let reviewer = Fake::new(ConnectorId::Codex, |req, n| {
        assert!(req.prompt.contains("VERDICT: APPROVED"));
        answer(if n == 0 { "Add the missing test.\nVERDICT: CHANGES_REQUESTED" } else { "Good.\nVERDICT: APPROVED" })
    });
    let (hub, _) = hub_with(vec![author.clone(), reviewer.clone()]);
    let run = create_run(&hub, spec(RunMode::Review, vec![agent("author", "builder", ConnectorId::ClaudeCode), agent("reviewer", "reviewer", ConnectorId::Codex)], vec![])).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed, "{:?}", d.run.status_reason);
    let keys: Vec<&str> = d.missions.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, vec!["work", "review-reviewer-1", "revision-1", "review-reviewer-2"]);
    assert_eq!(author.calls.lock().unwrap().len(), 2);
    assert!(d.bus.iter().any(|b| b.kind == BusKind::Critique && b.to == "author"));
    assert!(d.bus.iter().any(|b| b.kind == BusKind::Verdict && b.text.contains("approved")));
}

#[test]
fn review_stops_when_the_iteration_budget_is_spent() {
    let author = Fake::new(ConnectorId::ClaudeCode, |_, _| answer("work"));
    let reviewer = Fake::new(ConnectorId::Codex, |_, _| answer("No.\nVERDICT: CHANGES_REQUESTED"));
    let (hub, _) = hub_with(vec![author, reviewer]);
    let mut s = spec(RunMode::Review, vec![agent("author", "builder", ConnectorId::ClaudeCode), agent("reviewer", "reviewer", ConnectorId::Codex)], vec![]);
    s.limits.max_iterations = 5;
    let run = create_run(&hub, s).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert!(d.run.usage.iterations <= 5);
    assert!(d.run.status_reason.unwrap().contains("still requested"));
}

#[test]
fn a_debate_has_rounds_then_a_verdict() {
    let a = Fake::new(ConnectorId::ClaudeCode, |req, n| answer(&format!("{} position {n}", if req.prompt.contains("As the judge") { "verdict" } else { "claude" })));
    let b = Fake::new(ConnectorId::Codex, |req, n| {
        if n == 1 {
            assert!(req.prompt.contains("### @claude\nclaude position 0"), "{}", req.prompt);
        }
        answer(&format!("codex position {n}"))
    });
    let (hub, _) = hub_with(vec![a, b]);
    let mut s = spec(RunMode::Debate, vec![agent("claude", "debater", ConnectorId::ClaudeCode), agent("codex", "debater", ConnectorId::Codex)], vec![]);
    s.limits.max_iterations = 5;
    let run = create_run(&hub, s).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed, "{:?}", d.run.status_reason);
    assert_eq!(d.missions.len(), 5, "2 rounds of 2 positions and a verdict");
    let verdict = d.missions.last().unwrap();
    assert_eq!(verdict.title, "Verdict");
    assert!(verdict.result.as_deref().unwrap().starts_with("verdict"));
    assert!(d.run.usage.iterations <= 5);
}

#[test]
fn a_supervisor_plans_retries_a_bad_plan_runs_it_and_checks() {
    let sup = Fake::new(ConnectorId::ClaudeCode, |req, n| {
        let plan = "```json\n{\"missions\":[{\"key\":\"api\",\"title\":\"API\",\"prompt\":\"Build the API\",\"agentId\":\"builder\"},{\"key\":\"ui\",\"title\":\"UI\",\"prompt\":\"Build the UI\",\"agentId\":\"builder\",\"dependsOn\":[\"api\"]}]}\n```";
        match n {
            0 => answer("Here is my plan: {not json"),
            1 => {
                assert!(req.prompt.contains("could not be used"));
                answer(plan)
            }
            _ => {
                assert!(req.prompt.contains("built API") && req.prompt.contains("built UI"), "{}", req.prompt);
                answer("Everything is in place.\nDONE")
            }
        }
    });
    let builder = Fake::new(ConnectorId::Codex, |req, _| answer(if req.prompt.contains("## Mission: API") { "built API" } else { "built UI" }));
    let (hub, _) = hub_with(vec![sup.clone(), builder]);
    let run = create_run(&hub, spec(RunMode::Supervisor, vec![agent("lead", "supervisor", ConnectorId::ClaudeCode), agent("builder", "builder", ConnectorId::Codex)], vec![mission("ignored", None, &[], &[])])).unwrap();
    assert_eq!(detail(&hub, &run.id).unwrap().missions.len(), 0, "the supervisor plans the missions");
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed, "{:?}", d.run.status_reason);
    let keys: Vec<&str> = d.missions.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, vec!["plan-1", "plan-2", "api", "ui", "check-1"]);
    assert_eq!(d.missions[3].depends_on, vec![d.missions[2].id.clone()]);
    assert!(sup.prompts()[0].contains("\"missions\"") && sup.prompts()[0].contains("builder (builder, codex)"));
    assert!(!sup.prompts()[2].contains("## Other finished missions"), "results are already in the check's brief");
}

#[test]
fn limits_pause_the_run_and_raising_them_resumes_it() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |_, _| answer("ok"));
    let (hub, rec) = hub_with(vec![claude]);
    let missions: Vec<MissionSpec> = (0..12).map(|i| mission(&format!("m{i}"), None, &[], &[])).collect();
    let mut s = spec(RunMode::Sequential, vec![agent("one", "builder", ConnectorId::ClaudeCode)], missions);
    s.limits.max_tokens = Some(1000); // each turn uses 110
    let run = create_run(&hub, s).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Paused);
    assert_eq!(d.run.status_reason.as_deref(), Some("Limit reached: maxTokens"));
    let warnings = rec.named(events::LIMIT_WARNING);
    assert!(warnings.iter().any(|w| w["level"] == "warning") && warnings.iter().any(|w| w["level"] == "reached" && w["limit"] == "maxTokens"));
    let done_before = d.missions.iter().filter(|m| m.status == MissionStatus::Done).count();
    assert!((9..12).contains(&done_before), "{done_before}");

    let mut limits = d.run.limits.clone();
    limits.max_tokens = Some(100_000);
    update_limits(&hub, &run.id, limits).unwrap();
    resume(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert_eq!(d.missions.iter().filter(|m| m.status == MissionStatus::Done).count(), 12);
}

#[test]
fn cancel_stops_running_agents() {
    let slow = Arc::new(Fake { delay: Duration::from_secs(10), ..Arc::try_unwrap(Fake::new(ConnectorId::ClaudeCode, |_, _| answer("late"))).ok().unwrap() });
    let (hub, _) = hub_with(vec![slow]);
    let run = create_run(&hub, spec(RunMode::Parallel, vec![agent("one", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[]), mission("b", None, &["a"], &[])])).unwrap();
    start(&hub, &run.id).unwrap();
    wait_mission(&hub, &run.id, MissionStatus::Running);
    let started = Instant::now();
    cancel(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(d.run.status, RunStatus::Cancelled);
    assert!(d.missions.iter().all(|m| m.status == MissionStatus::Cancelled));
    assert_eq!(cancel(&hub, &run.id).unwrap_err().code, ErrorCode::Conflict);
}

#[test]
fn handoff_missions_wait_for_the_pasted_result() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |req, _| {
        assert!(req.prompt.contains("Gemini made the mockup"));
        answer("integrated")
    });
    let (hub, _) = hub_with(vec![claude, Arc::new(Manual) as Arc<dyn Connector>]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("gemini", "designer", ConnectorId::Manual), agent("claude", "builder", ConnectorId::ClaudeCode)], vec![mission("design", Some("gemini"), &[], &[]), mission("build", Some("claude"), &[], &[])])).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_mission(&hub, &run.id, MissionStatus::WaitingHandoff);
    let design = &d.missions[0];
    assert!(design.prompt.contains("## Mission: Mission design"), "the prompt to copy has its context");
    assert_eq!(submit_handoff(&hub, &run.id, &d.missions[1].id, "x").unwrap_err().code, ErrorCode::Conflict);
    submit_handoff(&hub, &run.id, &design.id, "Gemini made the mockup").unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert_eq!(d.missions[1].result.as_deref(), Some("integrated"));
}

#[test]
fn refused_tools_wait_for_approval_then_rerun_with_write_access() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |req, _| {
        let mut out = answer(if req.permission == PermissionMode::WorkspaceWrite { "edited" } else { "need to edit" })?;
        if req.permission == PermissionMode::ReadOnly {
            out.denied_tools = vec!["Edit".into(), "Write".into()];
        }
        Ok(out)
    });
    let (hub, _) = hub_with(vec![claude.clone()]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("one", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[])])).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_mission(&hub, &run.id, MissionStatus::WaitingApproval);
    assert_eq!(d.approvals.len(), 1);
    assert_eq!(d.approvals[0].data.as_ref().unwrap()["tools"], serde_json::json!(["Edit", "Write"]));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(detail(&hub, &run.id).unwrap().run.status, RunStatus::WaitingApproval);
    approvals::resolve(&hub, &d.approvals[0].id, Decision::Allow, None).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert_eq!(d.missions[0].result.as_deref(), Some("edited"));
    assert_eq!(d.missions[0].attempt, 2);
    let calls = claude.calls.lock().unwrap();
    assert_eq!((calls[1].permission, calls[1].resume.as_deref()), (PermissionMode::WorkspaceWrite, Some("sess-1")));
    assert!(calls[1].prompt.starts_with("You now have permission"));
}

#[test]
fn writing_agents_need_a_go_and_a_refusal_cancels() {
    let (hub, _) = hub_with(vec![Fake::new(ConnectorId::ClaudeCode, |_, _| answer("ok"))]);
    let mut writer = agent("one", "builder", ConnectorId::ClaudeCode);
    writer.permission = PermissionMode::WorkspaceWrite;
    let run = create_run(&hub, spec(RunMode::Sequential, vec![writer], vec![mission("a", None, &[], &[])])).unwrap();
    let started = start(&hub, &run.id).unwrap();
    assert_eq!(started.status, RunStatus::WaitingApproval);
    let pending = hub.store.pending_approvals(Some(&run.id)).unwrap();
    assert_eq!(pending[0].kind, ApprovalKind::RunStart);
    approvals::resolve(&hub, &pending[0].id, Decision::Deny, None).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Cancelled);
    assert_eq!(d.missions[0].status, MissionStatus::Cancelled);
}

#[test]
fn an_interrupted_run_resumes_its_missions() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |_, _| answer("finished"));
    let (hub, _) = hub_with(vec![claude.clone()]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("one", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[])])).unwrap();
    // Boofer closed while "a" was running.
    let mut l = load(&hub, &run.id).unwrap();
    l.run.status = RunStatus::Running;
    l.run.agents[0].external_session_id = Some("sess-old".into());
    l.slots[0].m.status = MissionStatus::Running;
    l.slots[0].m.started_at = Some(now_ms());
    save_slot(&hub, &l.slots[0]).unwrap();
    save_run(&hub, &mut l).unwrap();
    assert_eq!(hub.store.mark_interrupted().unwrap(), vec![run.id.clone()]);
    let d = detail(&hub, &run.id).unwrap();
    assert_eq!((d.run.status, d.missions[0].status), (RunStatus::Interrupted, MissionStatus::Interrupted));

    resume(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert_eq!(d.missions[0].attempt, 2);
    let call = claude.calls.lock().unwrap()[0].clone();
    assert_eq!(call.resume.as_deref(), Some("sess-old"), "the agent continues its own session");
    assert!(call.prompt.starts_with(RESUME_NOTE));
}

#[test]
fn bad_specs_are_refused_before_anything_runs() {
    let (hub, _) = hub_with(vec![Fake::new(ConnectorId::ClaudeCode, |_, _| answer("ok"))]);
    let one = || vec![agent("one", "builder", ConnectorId::ClaudeCode)];
    let cycle = create_run(&hub, spec(RunMode::Parallel, one(), vec![mission("a", None, &["b"], &[]), mission("b", None, &["a"], &[])]));
    assert_eq!(cycle.unwrap_err().code, ErrorCode::DependencyCycle);
    let missing = create_run(&hub, spec(RunMode::Parallel, vec![agent("one", "builder", ConnectorId::Codex)], vec![mission("a", None, &[], &[])]));
    assert_eq!(missing.unwrap_err().code, ErrorCode::ConnectorUnavailable);
    assert!(create_run(&hub, spec(RunMode::Review, one(), vec![])).is_err());
    assert!(create_run(&hub, spec(RunMode::Parallel, one(), vec![])).is_err());
    let run = create_run(&hub, spec(RunMode::Parallel, one(), vec![mission("a", None, &[], &[])])).unwrap();
    assert_eq!(resume(&hub, &run.id).unwrap_err().code, ErrorCode::Conflict);
    delete(&hub, &run.id).unwrap();
    assert_eq!(detail(&hub, &run.id).unwrap_err().code, ErrorCode::NotFound);
    assert!(hub.store.get_conversation(&run.conversation_id).unwrap().is_none());
}

#[test]
fn the_user_and_agents_talk_through_the_bus() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |req, n| {
        if n == 1 {
            assert!(req.prompt.contains("from @user: Use the v2 endpoint") && req.prompt.contains("from @codex: @claude the schema"), "{}", req.prompt);
        }
        answer("ok")
    });
    let codex = Fake::new(ConnectorId::Codex, |_, _| answer("@claude the schema changed, see db.sql"));
    let (hub, _) = hub_with(vec![claude.clone(), codex]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("claude", "builder", ConnectorId::ClaudeCode), agent("codex", "builder", ConnectorId::Codex)], vec![mission("a", Some("codex"), &[], &[]), mission("b", Some("claude"), &[], &[]), mission("c", Some("claude"), &[], &[])])).unwrap();
    assert!(post_message(&hub, &run.id, "nobody", "x").is_err());
    post_message(&hub, &run.id, "claude", "Use the v2 endpoint").unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Completed);
    assert!(d.bus.iter().any(|b| b.from == "codex" && b.to == "claude" && b.kind == BusKind::Note));
}

#[test]
fn a_crashing_agent_fails_its_mission_instead_of_hanging() {
    let claude = Fake::new(ConnectorId::ClaudeCode, |_, _| panic!("connector bug"));
    let (hub, _) = hub_with(vec![claude]);
    let run = create_run(&hub, spec(RunMode::Sequential, vec![agent("one", "builder", ConnectorId::ClaudeCode)], vec![mission("a", None, &[], &[])])).unwrap();
    start(&hub, &run.id).unwrap();
    let d = wait_for(&hub, &run.id, ended);
    assert_eq!(d.run.status, RunStatus::Failed);
    assert_eq!(d.missions[0].error.as_ref().unwrap().code, ErrorCode::Internal);
}
