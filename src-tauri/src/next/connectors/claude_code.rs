//! Claude Code, driven through its official headless mode:
//! `claude -p --output-format stream-json --verbose --include-partial-messages`.
//! The user's own hooks stay active, so Boofer's approval cards and Stop! guard still apply.

use serde_json::Value;
use std::time::Duration;

use super::process::{cli_command, run_lines, version_of};
use super::*;
use crate::next::util::{home_dir, safe_arg};

pub struct ClaudeCode;

pub const PROGRAM: &str = "claude";

/// Model aliases the CLI accepts (they follow the latest models).
const ALIASES: [(&str, &str); 4] = [
    ("default", "Your Claude Code default"),
    ("opus", "Claude Opus (latest)"),
    ("sonnet", "Claude Sonnet (latest)"),
    ("haiku", "Claude Haiku (latest)"),
];

fn signed_in() -> bool {
    if std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
        return true;
    }
    // Windows and Linux keep the login in this file; macOS keeps it in the keychain,
    // which Boofer does not read: there, a failed turn tells.
    if cfg!(target_os = "macos") {
        return true;
    }
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".claude")));
    dir.is_some_and(|d| d.join(".credentials.json").exists())
}

pub fn permission_flag(mode: PermissionMode) -> &'static str {
    match mode {
        // Plan mode: Claude Code analyses with read-only tools and changes nothing.
        PermissionMode::ReadOnly => "plan",
        // Edits inside the project are accepted; commands still go through the user's hooks.
        PermissionMode::WorkspaceWrite => "acceptEdits",
    }
}

impl Connector for ClaudeCode {
    fn id(&self) -> ConnectorId {
        ConnectorId::ClaudeCode
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "Claude Code", ConnectorKind::Cli, settings);
        info.capabilities = vec![
            Capability::Chat,
            Capability::Stream,
            Capability::Resume,
            Capability::History,
            Capability::Tools,
            Capability::FileEdit,
            Capability::Cancel,
            Capability::Usage,
            Capability::Cost,
            Capability::Models,
            Capability::Enhance,
        ];
        info.streaming = Streaming::Token;
        info.permission_modes = vec![PermissionMode::ReadOnly, PermissionMode::WorkspaceWrite];
        info.limitations = vec![
            "Runs on your Claude Code account and its plan limits.".into(),
            "Tool permissions it does not have are refused, not asked: Boofer offers to retry with more rights.".into(),
            "Read-only uses Claude Code's plan mode.".into(),
        ];
        match version_of(PROGRAM, Duration::from_secs(15)) {
            None => {
                info.status = ConnectorStatus::NotInstalled;
                info.status_detail = Some("The claude command was not found. Install Claude Code, then refresh.".into());
                info.auth.configured = false;
            }
            Some(version) => {
                info.version = Some(version);
                let signed = signed_in();
                info.auth = ConnectorAuth { kind: AuthKind::CliLogin, configured: signed, source: signed.then_some(AuthSource::Cli) };
                if !signed {
                    info.status = ConnectorStatus::AuthRequired;
                    info.status_detail = Some("Run `claude` once in a terminal and sign in.".into());
                }
            }
        }
        info
    }

    fn models(&self, settings: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        let default = settings.default_model.as_deref().unwrap_or("default");
        let mut list: Vec<ModelInfo> = ALIASES
            .iter()
            .map(|(id, label)| ModelInfo {
                id: id.to_string(),
                label: label.to_string(),
                connector_id: self.id(),
                source: ModelSource::Alias,
                is_default: *id == default,
            })
            .collect();
        if let Some(own) = settings.default_model.as_deref().filter(|m| !ALIASES.iter().any(|(a, _)| a == m)) {
            list.push(ModelInfo { id: own.into(), label: own.into(), connector_id: self.id(), source: ModelSource::Config, is_default: true });
        }
        Ok(list)
    }

    fn run_turn(
        &self,
        request: &TurnRequest,
        settings: &ConnectorSettings,
        on_event: &mut dyn FnMut(TurnEvent),
        cancel: &CancelToken,
    ) -> NextResult<TurnOutcome> {
        let mut cmd = cli_command(PROGRAM);
        cmd.args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
        cmd.args(["--permission-mode", permission_flag(request.permission)]);
        let model = request.model.as_deref().or(settings.default_model.as_deref()).filter(|m| *m != "default");
        if let Some(model) = model {
            cmd.args(["--model", safe_arg("model", model)?]);
        }
        if let Some(session) = &request.resume {
            cmd.args(["--resume", safe_arg("session id", session)?]);
        }
        if let Some(budget) = request.max_budget_usd.filter(|b| b.is_finite() && *b > 0.0) {
            cmd.args(["--max-budget-usd", &format!("{budget:.2}")]);
        }
        if let Some(cwd) = &request.cwd {
            cmd.current_dir(cwd);
        }
        let mut stream = ClaudeStream::default();
        let end = run_lines(cmd, Some(&request.stdin_text()), request.timeout, cancel, &mut |line| stream.feed(line, on_event))?;
        stream.finish(end.code, &end.stderr)
    }
}

/// Reads Claude Code's stream-json, line by line.
#[derive(Default)]
pub struct ClaudeStream {
    session_id: Option<String>,
    model: Option<String>,
    streamed: String,
    result: Option<Value>,
    open_tool: bool,
}

impl ClaudeStream {
    pub fn feed(&mut self, line: &str, on_event: &mut dyn FnMut(TurnEvent)) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { return };
        // Subagents' own messages carry their parent tool: the turn's text is the top level's.
        let top_level = v.get("parent_tool_use_id").is_none_or(Value::is_null);
        if let Some(id) = v["session_id"].as_str() {
            if self.session_id.as_deref() != Some(id) {
                self.session_id = Some(id.to_string());
                on_event(TurnEvent::Session(id.to_string()));
            }
        }
        match v["type"].as_str().unwrap_or("") {
            "system" => match v["subtype"].as_str() {
                Some("init") => {
                    self.model = v["model"].as_str().map(String::from).or(self.model.take());
                    on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None });
                }
                Some("compact_boundary") => {
                    on_event(TurnEvent::Activity { state: SessionState::Compacting, detail: None, tool: None })
                }
                _ => {}
            },
            "stream_event" if top_level => {
                let e = &v["event"];
                match e["type"].as_str().unwrap_or("") {
                    "message_start" => {
                        if let Some(m) = e["message"]["model"].as_str() {
                            self.model = Some(m.to_string());
                        }
                    }
                    "content_block_start" => match e["content_block"]["type"].as_str() {
                        Some("text") => {
                            if !self.streamed.is_empty() && !self.streamed.ends_with("\n\n") {
                                self.streamed.push_str("\n\n");
                                on_event(TurnEvent::Delta("\n\n".into()));
                            }
                            on_event(TurnEvent::Activity { state: SessionState::Streaming, detail: None, tool: None })
                        }
                        Some("thinking") => on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None }),
                        _ => {}
                    },
                    "content_block_delta" if e["delta"]["type"] == "text_delta" => {
                        if let Some(text) = e["delta"]["text"].as_str() {
                            self.streamed.push_str(text);
                            on_event(TurnEvent::Delta(text.to_string()));
                        }
                    }
                    _ => {}
                }
            }
            "assistant" if top_level => {
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_use" {
                        let name = block["name"].as_str().unwrap_or("tool").to_string();
                        let summary = tool_summary(&name, &block["input"]);
                        self.open_tool = true;
                        on_event(TurnEvent::Activity { state: SessionState::Tool, detail: Some(summary.clone()), tool: Some(name.clone()) });
                        on_event(TurnEvent::ToolStarted(ToolUse { name, summary, status: ToolStatus::Running }));
                    }
                }
            }
            "user" if top_level => {
                for block in v["message"]["content"].as_array().into_iter().flatten() {
                    if block["type"] == "tool_result" && self.open_tool {
                        on_event(TurnEvent::ToolFinished { ok: !block["is_error"].as_bool().unwrap_or(false) });
                        on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None });
                    }
                }
            }
            "result" => self.result = Some(v),
            _ => {}
        }
    }

    pub fn finish(self, code: Option<i32>, stderr: &str) -> NextResult<TurnOutcome> {
        let Some(result) = self.result else {
            let text = if stderr.is_empty() { format!("Claude Code stopped without an answer (exit {code:?}).") } else { stderr.to_string() };
            return Err(BooferError::new(classify_failure(&text), crate::next::util::clip(&text, 500))
                .with(serde_json::json!({ "exitCode": code, "stderr": crate::next::util::tail(stderr, 500) })));
        };
        let usage = &result["usage"];
        let input = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
            .iter()
            .filter_map(|k| usage[*k].as_u64())
            .reduce(|a, b| a + b);
        let denied: Vec<String> = result["permission_denials"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["tool_name"].as_str().map(String::from))
            // Plan mode ends by asking to leave plan mode: that is not a refused action.
            .filter(|t| t != "ExitPlanMode")
            .fold(Vec::new(), |mut acc, t| {
                if !acc.contains(&t) {
                    acc.push(t);
                }
                acc
            });
        let text = result["result"].as_str().map(String::from).unwrap_or(self.streamed);
        if result["is_error"].as_bool().unwrap_or(false) {
            let message = if text.trim().is_empty() { result["subtype"].as_str().unwrap_or("error").to_string() } else { text };
            let kind = if result["subtype"] == "error_max_budget_usd" { ErrorCode::LimitExceeded } else { classify_failure(&message) };
            return Err(BooferError::new(kind, crate::next::util::clip(&message, 500))
                .with(serde_json::json!({ "exitCode": code, "subtype": result["subtype"] })));
        }
        Ok(TurnOutcome {
            text,
            session_id: result["session_id"].as_str().map(String::from).or(self.session_id),
            model: self.model,
            usage: TurnUsage { input_tokens: input, output_tokens: usage["output_tokens"].as_u64(), cost_usd: result["total_cost_usd"].as_f64() },
            denied_tools: denied,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of a real `claude -p --output-format stream-json --verbose --include-partial-messages`
    /// run (2.1.284), shortened, plus a tool call and a refused tool.
    const RUN: &str = r#"{"type":"system","subtype":"hook_started","hook_id":"x","session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb"}
{"type":"system","subtype":"init","cwd":"C:\\probe","session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","tools":["Bash"],"model":"claude-sonnet-5-5"}
{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-sonnet-5-5","role":"assistant","content":[]}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Looking"}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"assistant","message":{"model":"claude-sonnet-5-5","content":[{"type":"tool_use","id":"t1","name":"Grep","input":{"pattern":"SameSite"}}]},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"src/a.rs"}]},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ignored subagent text"}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":"t9"}
{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"pong"}},"session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","parent_tool_use_id":null}
{"duration_api_ms":2491,"stop_reason":"end_turn","session_id":"b664171c-978e-4eec-87f1-aa29436e3aeb","total_cost_usd":0.169642,"usage":{"input_tokens":2,"cache_creation_input_tokens":42160,"cache_read_input_tokens":0,"output_tokens":4},"permission_denials":[{"tool_name":"Edit","tool_use_id":"t2","tool_input":{}},{"tool_name":"ExitPlanMode","tool_use_id":"t3","tool_input":{}},{"tool_name":"Edit","tool_use_id":"t4","tool_input":{}}],"is_error":false,"num_turns":1,"subtype":"success","result":"pong","type":"result"}"#;

    #[test]
    fn reads_a_real_stream() {
        let mut stream = ClaudeStream::default();
        let mut events = Vec::new();
        for line in RUN.lines() {
            stream.feed(line, &mut |e| events.push(e));
        }
        let outcome = stream.finish(Some(0), "").unwrap();
        assert_eq!(outcome.text, "pong");
        assert_eq!(outcome.session_id.as_deref(), Some("b664171c-978e-4eec-87f1-aa29436e3aeb"));
        assert_eq!(outcome.model.as_deref(), Some("claude-sonnet-5-5"));
        assert_eq!(outcome.usage, TurnUsage { input_tokens: Some(42162), output_tokens: Some(4), cost_usd: Some(0.169642) });
        assert_eq!(outcome.denied_tools, vec!["Edit"]);
        assert_eq!(events.iter().filter(|e| matches!(e, TurnEvent::Session(_))).count(), 1);
        let deltas: String = events.iter().filter_map(|e| if let TurnEvent::Delta(d) = e { Some(d.as_str()) } else { None }).collect();
        assert_eq!(deltas, "Looking\n\npong");
        assert!(events.contains(&TurnEvent::ToolStarted(ToolUse { name: "Grep".into(), summary: "Searched \"SameSite\"".into(), status: ToolStatus::Running })));
        assert!(events.contains(&TurnEvent::ToolFinished { ok: true }));
    }

    #[test]
    fn errors_are_classified() {
        let mut stream = ClaudeStream::default();
        stream.feed(r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: 429 rate_limit_error","session_id":"s"}"#, &mut |_| {});
        assert_eq!(stream.finish(Some(1), "").unwrap_err().code, ErrorCode::RateLimited);

        let mut stream = ClaudeStream::default();
        stream.feed(r#"{"type":"result","subtype":"error_max_budget_usd","is_error":true,"session_id":"s"}"#, &mut |_| {});
        assert_eq!(stream.finish(Some(1), "").unwrap_err().code, ErrorCode::LimitExceeded);

        let err = ClaudeStream::default().finish(Some(1), "Invalid API key · Please run /login").unwrap_err();
        assert_eq!(err.code, ErrorCode::AuthRequired);
        assert_eq!(err.details.unwrap()["exitCode"], 1);
    }

    #[test]
    fn never_asks_for_bypass() {
        assert_eq!(permission_flag(PermissionMode::ReadOnly), "plan");
        assert_eq!(permission_flag(PermissionMode::WorkspaceWrite), "acceptEdits");
    }

    /// Real turn on the user's Claude Code account: `cargo test -- --ignored claude_code_live`.
    #[test]
    #[ignore]
    fn claude_code_live() {
        let settings = ConnectorSettings { enabled: true, ..Default::default() };
        let mut req = TurnRequest::simple("Reply with exactly: pong");
        req.model = Some("haiku".into());
        req.cwd = Some(std::env::temp_dir());
        let mut events = Vec::new();
        let out = ClaudeCode.run_turn(&req, &settings, &mut |e| events.push(e), &CancelToken::default()).unwrap();
        assert!(out.text.to_lowercase().contains("pong"), "{}", out.text);
        assert!(out.session_id.is_some());
        assert!(events.iter().any(|e| matches!(e, TurnEvent::Delta(_))));
    }
}
