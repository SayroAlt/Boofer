//! The registry of AI connectors. Each connector declares exactly what it can do
//! (`ConnectorInfo.capabilities`, `limitations`); nothing is simulated: a connector that
//! cannot drive its agent says so and is used through handoff instead.

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod http_api;
pub mod manual;
pub mod process;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::config::ConnectorSettings;
use super::error::{BooferError, ErrorCode, NextResult};
use super::types::*;

/// Stops a turn: checked by the process loop and the HTTP readers.
#[derive(Clone, Default, Debug)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn cancel(&self) {
        self.0.store(true, Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Relaxed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Clone, Debug)]
pub struct ChatTurn {
    pub role: ChatRole,
    pub text: String,
}

/// One turn asked of an agent.
#[derive(Clone, Debug)]
pub struct TurnRequest {
    pub prompt: String,
    /// Instructions put before the prompt (CLIs) or as the system prompt (APIs).
    pub system: Option<String>,
    pub model: Option<String>,
    pub cwd: Option<PathBuf>,
    pub permission: PermissionMode,
    /// The agent's own session to continue (Claude session id, Codex thread id).
    pub resume: Option<String>,
    /// Earlier turns, for connectors without their own sessions (APIs).
    pub history: Vec<ChatTurn>,
    pub timeout: Duration,
    /// Claude Code's `--max-budget-usd` for this turn.
    pub max_budget_usd: Option<f64>,
}

impl TurnRequest {
    pub fn simple(prompt: impl Into<String>) -> TurnRequest {
        TurnRequest {
            prompt: prompt.into(),
            system: None,
            model: None,
            cwd: None,
            permission: PermissionMode::ReadOnly,
            resume: None,
            history: Vec::new(),
            timeout: Duration::from_secs(900),
            max_budget_usd: None,
        }
    }

    /// The text a CLI receives on stdin: instructions first, then the prompt.
    pub fn stdin_text(&self) -> String {
        match self.system.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(system) => format!("{system}\n\n---\n\n{}", self.prompt),
            None => self.prompt.clone(),
        }
    }
}

/// What a connector reports while a turn runs.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnEvent {
    /// The agent's own session id, as soon as it is known.
    Session(String),
    Activity { state: SessionState, detail: Option<String>, tool: Option<String> },
    Delta(String),
    ToolStarted(ToolUse),
    ToolFinished { ok: bool },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnOutcome {
    pub text: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub usage: TurnUsage,
    /// Tools the agent was refused by its permission mode (Claude Code reports them).
    pub denied_tools: Vec<String>,
}

pub trait Connector: Send + Sync {
    fn id(&self) -> ConnectorId;

    /// Detects the connector and describes it. May take a few seconds (runs `--version`,
    /// pings a server): never called on the UI thread.
    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo;

    fn models(&self, settings: &ConnectorSettings) -> NextResult<Vec<ModelInfo>>;

    /// Runs one turn, blocking, reporting progress through `on_event`.
    fn run_turn(
        &self,
        request: &TurnRequest,
        settings: &ConnectorSettings,
        on_event: &mut dyn FnMut(TurnEvent),
        cancel: &CancelToken,
    ) -> NextResult<TurnOutcome>;
}

/// The connectors and their last detection.
pub struct Registry {
    connectors: Vec<Arc<dyn Connector>>,
    infos: Mutex<Vec<ConnectorInfo>>,
}

impl Registry {
    pub fn standard() -> Registry {
        Registry::with(vec![
            Arc::new(claude_code::ClaudeCode),
            Arc::new(codex::Codex),
            Arc::new(antigravity::Antigravity),
            Arc::new(http_api::AnthropicApi),
            Arc::new(http_api::OpenAiCompatible),
            Arc::new(manual::Manual),
        ])
    }

    pub fn with(connectors: Vec<Arc<dyn Connector>>) -> Registry {
        Registry { connectors, infos: Mutex::new(Vec::new()) }
    }

    pub fn get(&self, id: ConnectorId) -> NextResult<Arc<dyn Connector>> {
        self.connectors.iter().find(|c| c.id() == id).cloned().ok_or_else(|| {
            BooferError::new(ErrorCode::ConnectorUnavailable, format!("{} is not available in this build.", id.as_str()))
                .with(serde_json::json!({ "connectorId": id, "status": "notInstalled" }))
        })
    }

    pub fn ids(&self) -> Vec<ConnectorId> {
        self.connectors.iter().map(|c| c.id()).collect()
    }

    pub fn cached(&self) -> Vec<ConnectorInfo> {
        self.infos.lock().unwrap().clone()
    }

    pub fn cached_info(&self, id: ConnectorId) -> Option<ConnectorInfo> {
        self.infos.lock().unwrap().iter().find(|i| i.id == id).cloned()
    }

    /// Detects every connector, in parallel (each may wait on a CLI or a server).
    pub fn refresh(&self, settings: impl Fn(ConnectorId) -> ConnectorSettings + Sync) -> Vec<ConnectorInfo> {
        let infos: Vec<ConnectorInfo> = std::thread::scope(|scope| {
            let handles: Vec<_> = self
                .connectors
                .iter()
                .map(|c| {
                    let s = settings(c.id());
                    scope.spawn(move || {
                        let mut info = c.describe(&s);
                        if !s.enabled {
                            info.enabled = false;
                            info.status = ConnectorStatus::Disabled;
                        }
                        info
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        *self.infos.lock().unwrap() = infos.clone();
        infos
    }

    /// Updates one connector's entry (after `connector_configure`).
    pub fn refresh_one(&self, id: ConnectorId, settings: &ConnectorSettings) -> NextResult<ConnectorInfo> {
        let mut info = self.get(id)?.describe(settings);
        if !settings.enabled {
            info.enabled = false;
            info.status = ConnectorStatus::Disabled;
        }
        let mut infos = self.infos.lock().unwrap();
        match infos.iter_mut().find(|i| i.id == id) {
            Some(slot) => *slot = info.clone(),
            None => infos.push(info.clone()),
        }
        Ok(info)
    }

    /// The connector, if it is ready and has the capability; otherwise the contract's error.
    pub fn usable(&self, id: ConnectorId, capability: Capability) -> NextResult<(Arc<dyn Connector>, ConnectorInfo)> {
        let connector = self.get(id)?;
        let info = self.cached_info(id).ok_or_else(|| unavailable(id, ConnectorStatus::Error, "has not been detected yet"))?;
        if !info.has(capability) {
            return Err(BooferError::new(
                ErrorCode::ConnectorUnsupported,
                format!("{} cannot do this ({}).", info.name, serde_json::to_value(capability).unwrap_or_default().as_str().unwrap_or("")),
            )
            .with(serde_json::json!({ "connectorId": id, "capability": capability })));
        }
        match info.status {
            ConnectorStatus::Ready => Ok((connector, info)),
            ConnectorStatus::AuthRequired => Err(BooferError::new(
                ErrorCode::AuthRequired,
                format!("{}: {}", info.name, info.status_detail.clone().unwrap_or_else(|| "sign in first.".into())),
            )
            .with(serde_json::json!({ "connectorId": id }))),
            status => Err(unavailable(id, status, info.status_detail.as_deref().unwrap_or("is not ready"))),
        }
    }
}

pub fn unavailable(id: ConnectorId, status: ConnectorStatus, detail: &str) -> BooferError {
    BooferError::new(ErrorCode::ConnectorUnavailable, format!("{}: {detail}", id.as_str()))
        .with(serde_json::json!({ "connectorId": id, "status": status }))
}

/// A base description most connectors fill in.
pub fn base_info(id: ConnectorId, name: &str, kind: ConnectorKind, settings: &ConnectorSettings) -> ConnectorInfo {
    ConnectorInfo {
        id,
        name: name.into(),
        kind,
        status: ConnectorStatus::Ready,
        status_detail: None,
        version: None,
        capabilities: Vec::new(),
        streaming: Streaming::None,
        permission_modes: Vec::new(),
        auth: ConnectorAuth { kind: AuthKind::None, configured: true, source: None },
        limitations: Vec::new(),
        default_model: settings.default_model.clone(),
        enabled: settings.enabled,
        config: settings.view(),
    }
}

/// Classifies an agent's error text: quota, sign-in, or a plain failure.
pub fn classify_failure(text: &str) -> ErrorCode {
    let lower = text.to_lowercase();
    if ["rate limit", "rate_limit", "429", "usage limit", "quota", "overloaded"].iter().any(|w| lower.contains(w)) {
        ErrorCode::RateLimited
    } else if ["not logged in", "please log in", "/login", "authentication", "unauthorized", "401", "invalid api key", "api key"]
        .iter()
        .any(|w| lower.contains(w))
    {
        ErrorCode::AuthRequired
    } else {
        ErrorCode::ConnectorFailed
    }
}

/// "Editing src/pet.rs", "Running: npm test", from a tool name and its input.
pub fn tool_summary(name: &str, input: &serde_json::Value) -> String {
    let field = |k: &str| input.get(k).and_then(|v| v.as_str()).map(|s| super::util::clip(s, 80));
    match name {
        "Bash" | "PowerShell" | "command_execution" => format!("Running: {}", field("command").unwrap_or_default()),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            format!("Editing {}", field("file_path").or_else(|| field("notebook_path")).unwrap_or_default())
        }
        "Read" => format!("Reading {}", field("file_path").unwrap_or_default()),
        "Grep" => format!("Searched \"{}\"", field("pattern").unwrap_or_default()),
        "Glob" => format!("Listed {}", field("pattern").unwrap_or_default()),
        "WebSearch" => format!("Web search: {}", field("query").unwrap_or_default()),
        "WebFetch" => format!("Reading {}", field("url").unwrap_or_default()),
        "Task" | "Agent" => format!("Subagent: {}", field("description").unwrap_or_default()),
        other => other.to_string(),
    }
    .trim()
    .to_string()
}

#[cfg(test)]
pub(crate) mod fake {
    //! A scripted connector for tests: answers from a function, records the requests.
    use super::*;

    pub type Script = dyn Fn(&TurnRequest, usize) -> NextResult<TurnOutcome> + Send + Sync;

    pub struct Fake {
        pub id: ConnectorId,
        pub caps: Vec<Capability>,
        pub script: Box<Script>,
        pub calls: Mutex<Vec<TurnRequest>>,
        pub delay: Duration,
    }

    impl Fake {
        pub fn new(id: ConnectorId, script: impl Fn(&TurnRequest, usize) -> NextResult<TurnOutcome> + Send + Sync + 'static) -> Arc<Fake> {
            Arc::new(Fake {
                id,
                caps: vec![
                    Capability::Chat,
                    Capability::Stream,
                    Capability::Resume,
                    Capability::Tools,
                    Capability::FileEdit,
                    Capability::Cancel,
                    Capability::Usage,
                    Capability::Cost,
                    Capability::Enhance,
                ],
                script: Box::new(script),
                calls: Mutex::new(Vec::new()),
                delay: Duration::from_millis(5),
            })
        }

        pub fn prompts(&self) -> Vec<String> {
            self.calls.lock().unwrap().iter().map(|r| r.prompt.clone()).collect()
        }
    }

    pub fn answer(text: &str) -> NextResult<TurnOutcome> {
        Ok(TurnOutcome {
            text: text.into(),
            session_id: Some("sess-1".into()),
            model: Some("fake-model".into()),
            usage: TurnUsage { input_tokens: Some(100), output_tokens: Some(10), cost_usd: Some(0.01) },
            denied_tools: Vec::new(),
        })
    }

    impl Connector for Fake {
        fn id(&self) -> ConnectorId {
            self.id
        }
        fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
            let mut info = base_info(self.id, &format!("Fake {}", self.id.as_str()), ConnectorKind::Cli, settings);
            info.capabilities = self.caps.clone();
            info.streaming = Streaming::Token;
            info.permission_modes = vec![PermissionMode::ReadOnly, PermissionMode::WorkspaceWrite];
            info
        }
        fn models(&self, _: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
            Ok(Vec::new())
        }
        fn run_turn(
            &self,
            request: &TurnRequest,
            _: &ConnectorSettings,
            on_event: &mut dyn FnMut(TurnEvent),
            cancel: &CancelToken,
        ) -> NextResult<TurnOutcome> {
            let n = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(request.clone());
                calls.len() - 1
            };
            on_event(TurnEvent::Session("sess-1".into()));
            on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None });
            let deadline = std::time::Instant::now() + self.delay;
            while std::time::Instant::now() < deadline {
                if cancel.is_cancelled() {
                    return Err(BooferError::cancelled());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            let outcome = (self.script)(request, n)?;
            for chunk in outcome.text.split_inclusive(' ') {
                on_event(TurnEvent::Delta(chunk.to_string()));
            }
            Ok(outcome)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_classified() {
        assert_eq!(classify_failure("API Error: 429 rate_limit_error"), ErrorCode::RateLimited);
        assert_eq!(classify_failure("Invalid API key · Please run /login"), ErrorCode::AuthRequired);
        assert_eq!(classify_failure("segfault"), ErrorCode::ConnectorFailed);
    }

    #[test]
    fn tool_summaries_read_like_the_ghost() {
        let input = serde_json::json!({ "command": "npm test", "file_path": "src/pet.rs", "pattern": "SameSite" });
        assert_eq!(tool_summary("Bash", &input), "Running: npm test");
        assert_eq!(tool_summary("Edit", &input), "Editing src/pet.rs");
        assert_eq!(tool_summary("Grep", &input), "Searched \"SameSite\"");
        assert_eq!(tool_summary("mcp__x__y", &input), "mcp__x__y");
    }

    #[test]
    fn unusable_connectors_give_the_contract_errors() {
        let registry = Registry::with(vec![fake::Fake::new(ConnectorId::Codex, |_, _| fake::answer("ok"))]);
        assert_eq!(registry.usable(ConnectorId::Codex, Capability::Chat).err().unwrap().code, ErrorCode::ConnectorUnavailable);
        registry.refresh(|_| ConnectorSettings { enabled: true, ..Default::default() });
        assert!(registry.usable(ConnectorId::Codex, Capability::Chat).is_ok());
        assert_eq!(registry.usable(ConnectorId::Codex, Capability::History).err().unwrap().code, ErrorCode::ConnectorUnsupported);
        registry.refresh(|_| ConnectorSettings { enabled: false, ..Default::default() });
        let err = registry.usable(ConnectorId::Codex, Capability::Chat).err().unwrap();
        assert_eq!((err.code, err.details.unwrap()["status"].as_str()), (ErrorCode::ConnectorUnavailable, Some("disabled")));
        assert_eq!(registry.get(ConnectorId::Manual).err().unwrap().code, ErrorCode::ConnectorUnavailable);
    }
}
