//! The pure parts of Orchestra: checking a run's spec, dependency cycles, reading a reviewer's
//! verdict and a supervisor's plan, and writing the prompt each agent receives.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::next::error::{BooferError, ErrorCode, NextResult};
use crate::next::types::*;
use crate::next::util::{clip, safe_arg};

/// Internal state of a mission (missions.internal).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MissionState {
    /// What the mission asks, before Boofer adds context to it.
    pub brief: String,
    pub kind: MissionKind,
    pub round: u32,
    /// For a review: the mission it reviews. For a revision: the mission it revises.
    pub of: Option<String>,
    /// Reviews were created for this work (review mode).
    pub reviews_created: bool,
    /// Its reviews were read and acted on (review mode).
    pub decided: bool,
    /// Rights granted after a refusal.
    pub permission: Option<PermissionMode>,
    /// Said first when the mission is run again (interruption, more rights).
    pub resume_note: Option<String>,
    pub approval_id: Option<String>,
    /// Stopped by a limit or a pause: run it again on resume.
    pub requeue: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MissionKind {
    #[default]
    Work,
    Position,
    Judge,
    Review,
    Revision,
    Plan,
    Check,
}

/// The JSON block a supervisor answers with.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub missions: Vec<PlannedMission>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedMission {
    pub key: String,
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

pub fn slug(text: &str) -> String {
    let s: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    s.chars().take(20).collect::<String>().trim_end_matches('-').to_string()
}

fn valid_id(id: &str) -> bool {
    (1..=24).contains(&id.len()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && id != "all" && id != "user" && id != "boofer"
}

/// A cycle among `deps` (key → keys it depends on), as the list of keys around it.
pub fn find_cycle(deps: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    fn visit(k: &str, deps: &HashMap<String, Vec<String>>, state: &mut HashMap<String, u8>, path: &mut Vec<String>) -> Option<Vec<String>> {
        match state.get(k) {
            Some(1) => {
                let start = path.iter().position(|p| p == k).unwrap_or(0);
                let mut cycle = path[start..].to_vec();
                cycle.push(k.to_string());
                return Some(cycle);
            }
            Some(2) => return None,
            _ => {}
        }
        state.insert(k.to_string(), 1);
        path.push(k.to_string());
        for d in deps.get(k).into_iter().flatten() {
            if let Some(c) = visit(d, deps, state, path) {
                return Some(c);
            }
        }
        path.pop();
        state.insert(k.to_string(), 2);
        None
    }
    let mut state = HashMap::new();
    let mut keys: Vec<&String> = deps.keys().collect();
    keys.sort();
    for k in keys {
        let mut path = Vec::new();
        if let Some(c) = visit(k, deps, &mut state, &mut path) {
            return Some(c);
        }
    }
    None
}

/// Mission specs: keys unique, agents known, dependencies known and without cycle.
pub fn check_missions(missions: &[MissionSpec], agent_ids: &[String]) -> NextResult<()> {
    let mut keys = HashSet::new();
    for m in missions {
        if m.key.trim().is_empty() || m.key.len() > 64 {
            return Err(BooferError::invalid("missions.key", "Every mission needs a key of 1 to 64 characters."));
        }
        if !keys.insert(m.key.as_str()) {
            return Err(BooferError::invalid("missions.key", format!("The key \"{}\" is used twice.", m.key)));
        }
        if m.title.trim().is_empty() || m.prompt.trim().is_empty() {
            return Err(BooferError::invalid("missions", format!("The mission \"{}\" needs a title and a prompt.", m.key)));
        }
        if m.prompt.chars().count() > 50_000 {
            return Err(BooferError::invalid("missions.prompt", format!("The prompt of \"{}\" is too long.", m.key)));
        }
        if let Some(a) = &m.agent_id {
            if !agent_ids.contains(a) {
                return Err(BooferError::invalid("missions.agentId", format!("No agent \"{a}\" in this run.")));
            }
        }
    }
    let mut deps = HashMap::new();
    for m in missions {
        for d in &m.depends_on {
            if !keys.contains(d.as_str()) {
                return Err(BooferError::invalid("missions.dependsOn", format!("\"{}\" depends on an unknown mission \"{d}\".", m.key)));
            }
        }
        deps.insert(m.key.clone(), m.depends_on.clone());
    }
    if let Some(cycle) = find_cycle(&deps) {
        return Err(BooferError::new(ErrorCode::DependencyCycle, format!("These missions wait for each other: {}.", cycle.join(" → ")))
            .with(serde_json::json!({ "cycle": cycle })));
    }
    Ok(())
}

/// Gives agents their ids and checks the spec, connectors aside.
pub fn check_spec(spec: &mut RunSpec) -> NextResult<()> {
    spec.title = clip(&spec.title, 120);
    if spec.title.is_empty() {
        return Err(BooferError::invalid("title", "The run needs a title."));
    }
    if spec.goal.trim().is_empty() || spec.goal.chars().count() > 20_000 {
        return Err(BooferError::invalid("goal", "The goal has 1 to 20 000 characters."));
    }
    let path = std::path::Path::new(spec.project_path.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err(BooferError::invalid("projectPath", "The project folder must be an existing absolute path."));
    }
    if spec.agents.is_empty() || spec.agents.len() > 8 {
        return Err(BooferError::invalid("agents", "A run has 1 to 8 agents."));
    }
    let mut ids: Vec<String> = Vec::new();
    for (i, agent) in spec.agents.iter_mut().enumerate() {
        if let Some(model) = &agent.model {
            safe_arg("model", model)?;
        }
        let id = match agent.id.clone() {
            Some(id) if !valid_id(&id) => return Err(BooferError::invalid("agents.id", "Agent ids use 1 to 24 lowercase letters, digits or dashes.")),
            Some(id) => id,
            None => {
                let base = if slug(&agent.role).is_empty() { format!("agent-{}", i + 1) } else { slug(&agent.role) };
                let mut candidate = base.clone();
                let mut n = 2;
                while ids.contains(&candidate) {
                    candidate = format!("{base}-{n}");
                    n += 1;
                }
                candidate
            }
        };
        if ids.contains(&id) {
            return Err(BooferError::invalid("agents.id", format!("The agent id \"{id}\" is used twice.")));
        }
        agent.id = Some(id.clone());
        ids.push(id);
    }
    let min_agents = match spec.mode {
        RunMode::Debate | RunMode::Review => 2,
        _ => 1,
    };
    if spec.agents.len() < min_agents {
        return Err(BooferError::invalid("agents", "This mode needs at least two agents."));
    }
    if matches!(spec.mode, RunMode::Sequential | RunMode::Parallel) && spec.missions.is_empty() {
        return Err(BooferError::invalid("missions", "This mode needs at least one mission."));
    }
    if spec.mode == RunMode::Supervisor {
        spec.missions.clear(); // the supervisor plans them
    }
    if spec.missions.len() > 50 {
        return Err(BooferError::invalid("missions", "A run has at most 50 missions."));
    }
    check_missions(&spec.missions, &ids)
}

/// A reviewer approves only with the exact verdict line.
pub fn approved(review: &str) -> bool {
    review
        .lines()
        .rev()
        .map(|l| l.trim().trim_matches(['*', '`', '_']).trim())
        .find(|l| l.to_uppercase().starts_with("VERDICT"))
        .is_some_and(|l| {
            let v = l.to_uppercase().replace(' ', "");
            v == "VERDICT:APPROVED"
        })
}

/// The last JSON object of an answer that has a "missions" list.
pub fn parse_plan(answer: &str) -> Result<Plan, String> {
    let mut candidates: Vec<&str> = Vec::new();
    let mut rest = answer;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else { break };
        let block = &after[..end];
        candidates.push(block.split_once('\n').map_or(block, |(first, body)| if first.trim().is_empty() || first.trim().chars().all(char::is_alphanumeric) { body } else { block }));
        rest = &after[end + 3..];
    }
    if let (Some(s), Some(e)) = (answer.find('{'), answer.rfind('}')) {
        if s < e {
            candidates.push(&answer[s..=e]);
        }
    }
    let mut last_error = "No JSON plan was found in the answer.".to_string();
    for c in candidates.iter().rev() {
        match serde_json::from_str::<Plan>(c.trim()) {
            Ok(plan) if !plan.missions.is_empty() => return Ok(plan),
            Ok(_) => last_error = "The plan has no mission.".into(),
            Err(e) => last_error = format!("The plan is not valid JSON: {e}"),
        }
    }
    Err(last_error)
}

/// A plan is usable when its missions pass the same checks as a user's spec.
pub fn check_plan(plan: &Plan, agent_ids: &[String], taken_keys: &[String]) -> Result<Vec<MissionSpec>, String> {
    let specs: Vec<MissionSpec> = plan
        .missions
        .iter()
        .map(|m| MissionSpec {
            key: m.key.clone(),
            title: clip(&m.title, 120),
            prompt: m.prompt.clone(),
            agent_id: m.agent_id.clone().filter(|a| !a.is_empty()),
            depends_on: m.depends_on.clone(),
            files: m.files.clone(),
        })
        .collect();
    if specs.len() > 20 {
        return Err("A plan has at most 20 missions.".into());
    }
    if let Some(k) = specs.iter().find(|m| taken_keys.contains(&m.key)) {
        return Err(format!("The key \"{}\" is already used by an earlier mission.", k.key));
    }
    check_missions(&specs, agent_ids).map_err(|e| e.message)?;
    Ok(specs)
}

pub const PLAN_FORMAT: &str = "Answer with your reasoning in a few lines, then ONE JSON block:\n\
```json\n{\"missions\":[{\"key\":\"short-key\",\"title\":\"…\",\"prompt\":\"what the agent must do, self-contained\",\"agentId\":\"one of the agent ids\",\"dependsOn\":[\"keys of missions that must finish first\"],\"files\":[\"paths it will change\"]}]}\n```\n\
Rules: give each mission to the agent best suited for it; missions that do not depend on each other can run in parallel only if their files do not overlap; at most 20 missions.";

pub const VERDICT_RULE: &str = "End your answer with exactly one line: `VERDICT: APPROVED` if the work can be accepted as it is, or `VERDICT: CHANGES_REQUESTED` followed by nothing else.";

/// Everything an agent needs for one mission, without what it should not see.
pub struct PromptInput<'a> {
    pub run: &'a Run,
    pub agent: &'a Agent,
    pub mission: &'a Mission,
    pub state: &'a MissionState,
    pub dependencies: Vec<&'a Mission>,
    pub finished: Vec<&'a Mission>,
    pub notes: Vec<&'a BusMessage>,
}

pub fn prompt_for(input: &PromptInput) -> String {
    let PromptInput { run, agent, mission, state, .. } = input;
    let mut out = String::new();
    if let Some(note) = &state.resume_note {
        out += &format!("{note}\n\n");
    }
    out += &format!("[Boofer Orchestra · run \"{}\" · mode {}]\n", run.title, serde_json::to_value(run.mode).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default());
    out += &format!("Goal of the run: {}\n", run.goal.trim());
    let others: Vec<String> = run.agents.iter().filter(|a| a.id != agent.id).map(|a| format!("@{} ({})", a.id, a.role)).collect();
    out += &format!("You are @{} ({}).", agent.id, agent.role);
    if !others.is_empty() {
        out += &format!(" Other agents: {}.", others.join(", "));
    }
    out += "\n";
    if let Some(i) = agent.instructions.as_deref().filter(|i| !i.trim().is_empty()) {
        out += &format!("Your instructions: {}\n", i.trim());
    }
    out += &format!("\n## Mission: {}\n{}\n", mission.title, state.brief.trim());
    if !mission.files.is_empty() {
        out += &format!("\nFiles this mission is expected to change: {}. Do not change files other missions own.\n", mission.files.join(", "));
    }
    if !input.dependencies.is_empty() {
        out += "\n## Results you build on\n";
        for d in &input.dependencies {
            out += &format!("### {} (@{})\n{}\n", d.title, d.agent_id.as_deref().unwrap_or("?"), clip(d.result.as_deref().unwrap_or("(no result)"), 6000));
            if !d.changed_files.is_empty() {
                out += &format!("Files changed: {}\n", d.changed_files.join(", "));
            }
        }
    }
    if run.context_share != ContextShare::Isolated && !input.finished.is_empty() {
        out += "\n## Other finished missions\n";
        for m in &input.finished {
            out += &format!("- {} (@{}): {}\n", m.title, m.agent_id.as_deref().unwrap_or("?"), clip(&m.result.clone().unwrap_or_default().replace('\n', " "), 300));
        }
    }
    if run.context_share != ContextShare::Isolated && !input.notes.is_empty() {
        out += "\n## Messages for you\n";
        for n in &input.notes {
            out += &format!("- from @{}: {}\n", n.from, clip(&n.text, 2000));
        }
    }
    out += match state.kind {
        MissionKind::Review => "\n## How to answer\nReview the work above against the goal: correctness, edge cases, tests, files it should not have touched. Be concrete and short.\n",
        MissionKind::Plan | MissionKind::Check => "\n## How to answer\n",
        _ => "\n## How to answer\nDo the mission, stay within it, and end with a short summary of what you did and what is left. To hand a note to another agent, mention them with their @id.\n",
    };
    match state.kind {
        MissionKind::Review => {
            out += VERDICT_RULE;
            out += "\n";
        }
        MissionKind::Plan => {
            let roster: Vec<String> = run.agents.iter().map(|a| format!("{} ({}, {})", a.id, a.role, a.connector_id.as_str())).collect();
            out += &format!("Split the goal into missions for these agents: {}.\n{PLAN_FORMAT}\n", roster.join("; "));
        }
        MissionKind::Check => {
            out += &format!("Check the results above against the goal. If the goal is reached, answer with a short assessment and a last line `DONE`. Otherwise give a plan for what is left.\n{PLAN_FORMAT}\n");
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(key: &str, deps: &[&str]) -> MissionSpec {
        MissionSpec { key: key.into(), title: key.into(), prompt: "do".into(), agent_id: None, depends_on: deps.iter().map(|d| d.to_string()).collect(), files: vec![] }
    }

    #[test]
    fn cycles_are_found_and_named() {
        let err = check_missions(&[m("a", &["c"]), m("b", &["a"]), m("c", &["b"])], &[]).unwrap_err();
        assert_eq!(err.code, ErrorCode::DependencyCycle);
        let cycle = err.details.unwrap()["cycle"].as_array().unwrap().len();
        assert_eq!(cycle, 4);
        assert_eq!(check_missions(&[m("a", &["a"])], &[]).unwrap_err().code, ErrorCode::DependencyCycle);
        assert!(check_missions(&[m("a", &[]), m("b", &["a"]), m("c", &["a", "b"])], &[]).is_ok());
        assert_eq!(check_missions(&[m("a", &["zzz"])], &[]).unwrap_err().code, ErrorCode::InvalidInput);
        assert_eq!(check_missions(&[m("a", &[]), m("a", &[])], &[]).unwrap_err().code, ErrorCode::InvalidInput);
    }

    #[test]
    fn verdicts_need_the_exact_line() {
        assert!(approved("Looks good.\n\nVERDICT: APPROVED"));
        assert!(approved("ok\n**VERDICT: APPROVED**\n"));
        assert!(!approved("I would have APPROVED but\nVERDICT: CHANGES_REQUESTED"));
        assert!(!approved("VERDICT: APPROVED\nActually no.\nVERDICT: CHANGES_REQUESTED"));
        assert!(!approved("approved"));
    }

    #[test]
    fn plans_are_read_from_fences_or_bare_json() {
        let fenced = "Reasoning.\n```json\n{\"missions\":[{\"key\":\"a\",\"title\":\"A\",\"prompt\":\"do a\",\"agentId\":\"builder\"}]}\n```";
        assert_eq!(parse_plan(fenced).unwrap().missions[0].key, "a");
        let bare = "Plan: {\"missions\":[{\"key\":\"b\",\"title\":\"B\",\"prompt\":\"do b\",\"dependsOn\":[]}]} done";
        assert_eq!(parse_plan(bare).unwrap().missions[0].key, "b");
        assert!(parse_plan("no plan here").is_err());
        assert!(parse_plan("```json\n{\"missions\":[]}\n```").unwrap_err().contains("no mission"));
        let plan = parse_plan(fenced).unwrap();
        assert!(check_plan(&plan, &["builder".into()], &[]).is_ok());
        assert!(check_plan(&plan, &["other".into()], &[]).unwrap_err().contains("No agent"));
        assert!(check_plan(&plan, &["builder".into()], &["a".into()]).unwrap_err().contains("already used"));
    }

    #[test]
    fn agent_ids_come_from_roles() {
        let mut spec = RunSpec {
            title: "T".into(),
            goal: "G".into(),
            mode: RunMode::Review,
            project_path: std::env::temp_dir().to_string_lossy().into_owned(),
            agents: vec![
                AgentSpec { id: None, role: "Lead Builder".into(), connector_id: ConnectorId::ClaudeCode, model: None, permission: PermissionMode::ReadOnly, instructions: None },
                AgentSpec { id: None, role: "Lead Builder".into(), connector_id: ConnectorId::Codex, model: None, permission: PermissionMode::ReadOnly, instructions: None },
            ],
            missions: vec![],
            limits: RunLimits::default(),
            context_share: ContextShare::Summaries,
            enhance_prompts: false,
        };
        check_spec(&mut spec).unwrap();
        assert_eq!(spec.agents[0].id.as_deref(), Some("lead-builder"));
        assert_eq!(spec.agents[1].id.as_deref(), Some("lead-builder-2"));
        spec.project_path = "relative/path".into();
        assert!(check_spec(&mut spec).is_err());
    }
}
