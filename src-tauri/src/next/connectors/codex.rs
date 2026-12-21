//! Codex, driven through its official non-interactive mode: `codex exec --json` (and
//! `codex exec resume <thread>`), prompt on stdin. Its sandbox does the permission work.

use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

use super::process::{cli_command, run_lines, version_of};
use super::*;
use crate::next::util::{home_dir, safe_arg};

pub struct Codex;

pub const PROGRAM: &str = "codex";

pub fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home_dir().map(|h| h.join(".codex")))
}

/// `model = "gpt-6-luna"` at the top level of ~/.codex/config.toml.
fn configured_model() -> Option<String> {
    let text = std::fs::read_to_string(codex_home()?.join("config.toml")).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break; // past the top-level keys
        }
        if let Some(rest) = line.strip_prefix("model") {
            let rest = rest.trim_start();
            if let Some(value) = rest.strip_prefix('=') {
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

pub fn sandbox(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::ReadOnly => "read-only",
        PermissionMode::WorkspaceWrite => "workspace-write",
    }
}

impl Connector for Codex {
    fn id(&self) -> ConnectorId {
        ConnectorId::Codex
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "Codex", ConnectorKind::Cli, settings);
        info.capabilities = vec![
            Capability::Chat,
            Capability::Stream,
            Capability::Resume,
            Capability::History,
            Capability::Tools,
            Capability::FileEdit,
            Capability::Cancel,
            Capability::Usage,
            Capability::Models,
        ];
        info.streaming = Streaming::Message;
        info.permission_modes = vec![PermissionMode::ReadOnly, PermissionMode::WorkspaceWrite];
        info.limitations = vec![
            "Runs on your Codex / ChatGPT account and its limits.".into(),
            "Answers arrive message by message, not word by word.".into(),
            "Reports tokens but not cost.".into(),
            "Commands its sandbox refuses fail inside the turn; Codex does not report them to Boofer.".into(),
        ];
        info.default_model = settings.default_model.clone().or_else(configured_model);
        match version_of(PROGRAM, Duration::from_secs(15)) {
            None => {
                info.status = ConnectorStatus::NotInstalled;
                info.status_detail = Some("The codex command was not found. Install Codex, then refresh.".into());
                info.auth.configured = false;
            }
            Some(version) => {
                info.version = Some(version);
                let signed = codex_home().is_some_and(|h| h.join("auth.json").exists())
                    || std::env::var("OPENAI_API_KEY").is_ok_and(|k| !k.trim().is_empty());
                info.auth = ConnectorAuth { kind: AuthKind::CliLogin, configured: signed, source: signed.then_some(AuthSource::Cli) };
                if !signed {
                    info.status = ConnectorStatus::AuthRequired;
                    info.status_detail = Some("Run `codex login` in a terminal.".into());
                }
            }
        }
        info
    }

    fn models(&self, settings: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        let model = settings.default_model.clone().or_else(configured_model);
        Ok(model
            .into_iter()
            .map(|m| ModelInfo { id: m.clone(), label: m, connector_id: self.id(), source: ModelSource::Config, is_default: true })
            .collect())
    }

    fn run_turn(
        &self,
        request: &TurnRequest,
        settings: &ConnectorSettings,
        on_event: &mut dyn FnMut(TurnEvent),
        cancel: &CancelToken,
    ) -> NextResult<TurnOutcome> {
        let mut cmd = cli_command(PROGRAM);
        cmd.arg("exec");
        if let Some(thread) = &request.resume {
            // `resume` has no --sandbox flag: the same setting through a config override.
            cmd.args(["resume", safe_arg("session id", thread)?]);
            cmd.args(["-c", &format!("sandbox_mode={}", sandbox(request.permission))]);
        } else {
            cmd.args(["--sandbox", sandbox(request.permission)]);
        }
        cmd.args(["--json", "--skip-git-repo-check"]);
        if let Some(model) = request.model.as_deref().or(settings.default_model.as_deref()) {
            cmd.args(["-m", safe_arg("model", model)?]);
        }
        cmd.arg("-");
        if let Some(cwd) = &request.cwd {
            cmd.current_dir(cwd);
        }
        let mut stream = CodexStream::default();
        let end = run_lines(cmd, Some(&request.stdin_text()), request.timeout, cancel, &mut |line| stream.feed(line, on_event))?;
        stream.finish(end.code, &end.stderr, request.model.clone().or_else(|| settings.default_model.clone()).or_else(configured_model))
    }
}

#[derive(Default)]
pub struct CodexStream {
    thread: Option<String>,
    messages: Vec<String>,
    usage: TurnUsage,
    failure: Option<String>,
    completed: bool,
}

impl CodexStream {
    pub fn feed(&mut self, line: &str, on_event: &mut dyn FnMut(TurnEvent)) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        match v["type"].as_str().unwrap_or("") {
            "thread.started" => {
                if let Some(id) = v["thread_id"].as_str() {
                    self.thread = Some(id.to_string());
                    on_event(TurnEvent::Session(id.to_string()));
                }
            }
            "turn.started" => on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None }),
            "item.started" => {
                let item = &v["item"];
                if let Some((tool, summary)) = describe_item(item) {
                    on_event(TurnEvent::Activity { state: SessionState::Tool, detail: Some(summary.clone()), tool: Some(tool.clone()) });
                    on_event(TurnEvent::ToolStarted(ToolUse { name: tool, summary, status: ToolStatus::Running }));
                }
            }
            "item.completed" => {
                let item = &v["item"];
                match item["type"].as_str().unwrap_or("") {
                    "agent_message" => {
                        if let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty()) {
                            let chunk = if self.messages.is_empty() { text.to_string() } else { format!("\n\n{text}") };
                            on_event(TurnEvent::Activity { state: SessionState::Streaming, detail: None, tool: None });
                            on_event(TurnEvent::Delta(chunk));
                            self.messages.push(text.to_string());
                        }
                    }
                    "reasoning" => on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None }),
                    "error" => self.failure = item["message"].as_str().map(String::from),
                    _ => {
                        if describe_item(item).is_some() {
                            let ok = item["status"].as_str() != Some("failed")
                                && item["exit_code"].as_i64().is_none_or(|c| c == 0);
                            on_event(TurnEvent::ToolFinished { ok });
                        }
                    }
                }
            }
            "turn.completed" => {
                self.completed = true;
                let u = &v["usage"];
                self.usage = TurnUsage { input_tokens: u["input_tokens"].as_u64(), output_tokens: u["output_tokens"].as_u64(), cost_usd: None };
            }
            "turn.failed" => self.failure = v["error"]["message"].as_str().map(String::from).or(Some("The turn failed.".into())),
            "error" => self.failure = v["message"].as_str().map(String::from),
            _ => {}
        }
    }

    pub fn finish(self, code: Option<i32>, stderr: &str, model: Option<String>) -> NextResult<TurnOutcome> {
        if let Some(message) = self.failure.filter(|_| !self.completed) {
            return Err(BooferError::new(classify_failure(&message), crate::next::util::clip(&message, 500))
                .with(serde_json::json!({ "exitCode": code, "stderr": crate::next::util::tail(stderr, 500) })));
        }
        if !self.completed && self.messages.is_empty() {
            let text = if stderr.is_empty() { format!("Codex stopped without an answer (exit {code:?}).") } else { stderr.to_string() };
            return Err(BooferError::new(classify_failure(&text), crate::next::util::clip(&text, 500))
                .with(serde_json::json!({ "exitCode": code, "stderr": crate::next::util::tail(stderr, 500) })));
        }
        Ok(TurnOutcome { text: self.messages.join("\n\n"), session_id: self.thread, model, usage: self.usage, denied_tools: Vec::new() })
    }
}

/// A tool-like item: (tool name, "Running: cargo test").
fn describe_item(item: &Value) -> Option<(String, String)> {
    let kind = item["type"].as_str()?;
    let summary = match kind {
        "command_execution" => format!("Running: {}", crate::next::util::clip(item["command"].as_str().unwrap_or(""), 80)),
        "file_change" => {
            let files: Vec<&str> = item["changes"].as_array().into_iter().flatten().filter_map(|c| c["path"].as_str()).collect();
            format!("Editing {}", crate::next::util::clip(&files.join(", "), 80))
        }
        "mcp_tool_call" => format!("{} · {}", item["server"].as_str().unwrap_or("mcp"), item["tool"].as_str().unwrap_or("tool")),
        "web_search" => format!("Web search: {}", item["query"].as_str().unwrap_or("")),
        _ => return None,
    };
    Some((kind.to_string(), summary.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real `codex exec --json` run (codex-cli 0.172.0), plus a command item.
    const RUN: &str = r#"{"type":"thread.started","thread_id":"01a299a0-7672-7ed1-b13d-20a60fcaf5b1"}
{"type":"turn.started"}
{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"cargo test","status":"in_progress"}}
{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"cargo test","exit_code":0,"status":"completed"}}
{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"pong"}}
{"type":"turn.completed","usage":{"input_tokens":18833,"cached_input_tokens":12800,"cache_write_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0}}"#;

    #[test]
    fn reads_a_real_run() {
        let mut stream = CodexStream::default();
        let mut events = Vec::new();
        for line in RUN.lines() {
            stream.feed(line, &mut |e| events.push(e));
        }
        let out = stream.finish(Some(0), "", Some("gpt-6-luna".into())).unwrap();
        assert_eq!(out.text, "pong");
        assert_eq!(out.session_id.as_deref(), Some("01a299a0-7672-7ed1-b13d-20a60fcaf5b1"));
        assert_eq!(out.usage, TurnUsage { input_tokens: Some(18833), output_tokens: Some(5), cost_usd: None });
        assert!(events.contains(&TurnEvent::ToolStarted(ToolUse {
            name: "command_execution".into(),
            summary: "Running: cargo test".into(),
            status: ToolStatus::Running
        })));
        assert!(events.contains(&TurnEvent::ToolFinished { ok: true }));
        assert!(events.contains(&TurnEvent::Delta("pong".into())));
    }

    #[test]
    fn a_failed_turn_is_an_error() {
        let mut stream = CodexStream::default();
        stream.feed(r#"{"type":"thread.started","thread_id":"t"}"#, &mut |_| {});
        stream.feed(r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#, &mut |_| {});
        assert_eq!(stream.finish(Some(1), "", None).unwrap_err().code, ErrorCode::RateLimited);
        assert_eq!(CodexStream::default().finish(Some(2), "boom", None).unwrap_err().code, ErrorCode::ConnectorFailed);
    }

    #[test]
    fn sandbox_modes_never_bypass() {
        assert_eq!(sandbox(PermissionMode::ReadOnly), "read-only");
        assert_eq!(sandbox(PermissionMode::WorkspaceWrite), "workspace-write");
    }

    /// Real turn on the user's Codex account: `cargo test -- --ignored codex_live`.
    #[test]
    #[ignore]
    fn codex_live() {
        let settings = ConnectorSettings { enabled: true, ..Default::default() };
        let mut req = TurnRequest::simple("Reply with exactly: pong");
        req.cwd = Some(std::env::temp_dir());
        let out = Codex.run_turn(&req, &settings, &mut |_| {}, &CancelToken::default()).unwrap();
        assert!(out.text.to_lowercase().contains("pong"), "{}", out.text);
        let mut again = TurnRequest::simple("Repeat your previous answer.");
        again.resume = out.session_id.clone();
        again.cwd = Some(std::env::temp_dir());
        let out2 = Codex.run_turn(&again, &settings, &mut |_| {}, &CancelToken::default()).unwrap();
        assert!(out2.text.to_lowercase().contains("pong"), "{}", out2.text);
    }
}
