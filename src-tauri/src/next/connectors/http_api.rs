//! Optional API providers: the Anthropic Messages API (your key) and any OpenAI-compatible
//! server (Ollama, LM Studio, OpenAI…). Answers are streamed (server-sent events). They have
//! no tools: they answer, they never touch files.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::time::Duration;

use super::*;
use crate::next::util::{clip, tail};

pub struct AnthropicApi;
pub struct OpenAiCompatible;

const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const ANTHROPIC_DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const ANTHROPIC_FAST_MODEL: &str = "claude-haiku-5-5";
pub const OPENAI_DEFAULT_URL: &str = "http://127.0.0.1:11434/v1";

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(timeout).build()
}

/// ureq's error, as the contract's: status 401/403 → sign-in, 429 → quota, others → failed.
fn http_error(e: ureq::Error, what: &str) -> BooferError {
    match e {
        ureq::Error::Status(status, response) => {
            let body = tail(&response.into_string().unwrap_or_default(), 500);
            let code = match status {
                401 | 403 => ErrorCode::AuthRequired,
                429 | 529 => ErrorCode::RateLimited,
                _ => ErrorCode::ConnectorFailed,
            };
            BooferError::new(code, format!("{what} answered {status}: {}", clip(&body, 300))).with(json!({ "status": status }))
        }
        ureq::Error::Transport(t) => {
            BooferError::new(ErrorCode::ConnectorUnavailable, format!("{what} could not be reached: {t}"))
        }
    }
}

/// Reads `data:` lines of a server-sent event stream until it ends, is cancelled or `[DONE]`.
fn read_sse(
    response: ureq::Response,
    cancel: &CancelToken,
    on_data: &mut dyn FnMut(&Value) -> NextResult<()>,
) -> NextResult<()> {
    let reader = BufReader::new(response.into_reader());
    for line in reader.lines() {
        if cancel.is_cancelled() {
            return Err(BooferError::cancelled());
        }
        let line = line.map_err(|e| {
            let code = if e.kind() == std::io::ErrorKind::TimedOut || e.kind() == std::io::ErrorKind::WouldBlock {
                ErrorCode::Timeout
            } else {
                ErrorCode::ConnectorFailed
            };
            BooferError::new(code, format!("The answer stream broke: {e}"))
        })?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            break;
        }
        if let Ok(value) = serde_json::from_str::<Value>(data) {
            on_data(&value)?;
        }
    }
    Ok(())
}

fn messages_of(request: &TurnRequest) -> Vec<Value> {
    let mut messages: Vec<Value> = request
        .history
        .iter()
        .map(|t| json!({ "role": if t.role == ChatRole::User { "user" } else { "assistant" }, "content": t.text }))
        .collect();
    messages.push(json!({ "role": "user", "content": request.prompt }));
    messages
}

/// $ per million tokens (input, output). An estimate: the frontend shows it as such.
pub fn anthropic_price(model: &str) -> (f64, f64) {
    let m = model.to_lowercase();
    if m.contains("haiku") {
        (1.0, 5.0)
    } else if m.contains("sonnet") {
        (3.0, 15.0)
    } else {
        (15.0, 75.0)
    }
}

impl Connector for AnthropicApi {
    fn id(&self) -> ConnectorId {
        ConnectorId::AnthropicApi
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "Anthropic API", ConnectorKind::Api, settings);
        info.capabilities =
            vec![Capability::Chat, Capability::Stream, Capability::Cancel, Capability::Usage, Capability::Cost, Capability::Models, Capability::Enhance];
        info.streaming = Streaming::Token;
        info.default_model = Some(settings.default_model.clone().unwrap_or_else(|| ANTHROPIC_DEFAULT_MODEL.into()));
        info.limitations = vec![
            "Billed by Anthropic on your API key, separately from any Claude plan.".into(),
            "No tools: it answers, it never reads or changes your files.".into(),
            "Cost is estimated from Boofer's price table.".into(),
        ];
        info.auth = ConnectorAuth { kind: AuthKind::ApiKey, configured: settings.api_key.is_some(), source: settings.key_source };
        match &settings.api_key {
            None => {
                info.status = ConnectorStatus::AuthRequired;
                info.status_detail = Some("Add an API key, or set ANTHROPIC_API_KEY.".into());
            }
            Some(key) => {
                // Listing models is free and proves the key works.
                if let Err(e) = agent(Duration::from_secs(8))
                    .get(&format!("{ANTHROPIC_URL}/models?limit=1"))
                    .set("x-api-key", key)
                    .set("anthropic-version", ANTHROPIC_VERSION)
                    .call()
                {
                    let e = http_error(e, "Anthropic");
                    info.status = if e.code == ErrorCode::AuthRequired { ConnectorStatus::AuthRequired } else { ConnectorStatus::Error };
                    info.status_detail = Some(e.message);
                }
            }
        }
        info
    }

    fn models(&self, settings: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        let key = settings.api_key.as_deref().ok_or_else(|| BooferError::new(ErrorCode::AuthRequired, "No Anthropic API key."))?;
        let body: Value = agent(Duration::from_secs(10))
            .get(&format!("{ANTHROPIC_URL}/models?limit=100"))
            .set("x-api-key", key)
            .set("anthropic-version", ANTHROPIC_VERSION)
            .call()
            .map_err(|e| http_error(e, "Anthropic"))?
            .into_json()
            .map_err(|e| BooferError::new(ErrorCode::ConnectorFailed, e.to_string()))?;
        let default = settings.default_model.as_deref().unwrap_or(ANTHROPIC_DEFAULT_MODEL);
        Ok(body["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                Some(ModelInfo {
                    id: id.into(),
                    label: m["display_name"].as_str().unwrap_or(id).into(),
                    connector_id: self.id(),
                    source: ModelSource::Api,
                    is_default: id == default,
                })
            })
            .collect())
    }

    fn run_turn(
        &self,
        request: &TurnRequest,
        settings: &ConnectorSettings,
        on_event: &mut dyn FnMut(TurnEvent),
        cancel: &CancelToken,
    ) -> NextResult<TurnOutcome> {
        let key = settings.api_key.as_deref().ok_or_else(|| BooferError::new(ErrorCode::AuthRequired, "No Anthropic API key."))?;
        let model = request.model.clone().or_else(|| settings.default_model.clone()).unwrap_or_else(|| ANTHROPIC_DEFAULT_MODEL.into());
        let mut body = json!({ "model": model, "max_tokens": 8192, "stream": true, "messages": messages_of(request) });
        if let Some(system) = request.system.as_deref().filter(|s| !s.trim().is_empty()) {
            body["system"] = json!(system);
        }
        on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None });
        let response = agent(request.timeout)
            .post(&format!("{ANTHROPIC_URL}/messages"))
            .set("x-api-key", key)
            .set("anthropic-version", ANTHROPIC_VERSION)
            .set("content-type", "application/json")
            .send_string(&body.to_string())
            .map_err(|e| http_error(e, "Anthropic"))?;
        let mut text = String::new();
        let mut usage = TurnUsage::default();
        let mut served_model = None;
        read_sse(response, cancel, &mut |v| {
            match v["type"].as_str().unwrap_or("") {
                "message_start" => {
                    served_model = v["message"]["model"].as_str().map(String::from);
                    usage.input_tokens = v["message"]["usage"]["input_tokens"].as_u64();
                }
                "content_block_delta" => {
                    if let Some(t) = v["delta"]["text"].as_str() {
                        if text.is_empty() {
                            on_event(TurnEvent::Activity { state: SessionState::Streaming, detail: None, tool: None });
                        }
                        text.push_str(t);
                        on_event(TurnEvent::Delta(t.to_string()));
                    }
                }
                "message_delta" => usage.output_tokens = v["usage"]["output_tokens"].as_u64().or(usage.output_tokens),
                "error" => {
                    let message = v["error"]["message"].as_str().unwrap_or("error").to_string();
                    return Err(BooferError::new(classify_failure(&message), message));
                }
                _ => {}
            }
            Ok(())
        })?;
        let (pin, pout) = anthropic_price(&model);
        usage.cost_usd = match (usage.input_tokens, usage.output_tokens) {
            (Some(i), Some(o)) => Some((i as f64 * pin + o as f64 * pout) / 1e6),
            _ => None,
        };
        Ok(TurnOutcome { text, session_id: None, model: served_model.or(Some(model)), usage, denied_tools: Vec::new() })
    }
}

impl OpenAiCompatible {
    fn base(settings: &ConnectorSettings) -> String {
        settings.base_url.clone().unwrap_or_else(|| OPENAI_DEFAULT_URL.into())
    }

    fn get(settings: &ConnectorSettings, path: &str, timeout: Duration) -> Result<ureq::Response, ureq::Error> {
        let mut req = agent(timeout).get(&format!("{}{path}", Self::base(settings)));
        if let Some(key) = &settings.api_key {
            req = req.set("authorization", &format!("Bearer {key}"));
        }
        req.call()
    }
}

impl Connector for OpenAiCompatible {
    fn id(&self) -> ConnectorId {
        ConnectorId::OpenaiCompatible
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "OpenAI-compatible server", ConnectorKind::Api, settings);
        info.capabilities = vec![Capability::Chat, Capability::Stream, Capability::Cancel, Capability::Usage, Capability::Models, Capability::Enhance];
        info.streaming = Streaming::Token;
        info.limitations = vec![
            "Any server speaking /v1/chat/completions: Ollama and LM Studio locally, or a paid provider with your key.".into(),
            "No tools: it answers, it never reads or changes your files.".into(),
            "Reports no cost.".into(),
        ];
        let base = Self::base(settings);
        info.config.base_url = Some(base.clone());
        let local = base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost");
        info.auth = ConnectorAuth {
            kind: if local { AuthKind::None } else { AuthKind::ApiKey },
            configured: local || settings.api_key.is_some(),
            source: settings.key_source,
        };
        match Self::get(settings, "/models", Duration::from_secs(3)) {
            Ok(response) => {
                if info.default_model.is_none() {
                    let body: Value = response.into_json().unwrap_or_default();
                    info.default_model = body["data"][0]["id"].as_str().map(String::from);
                }
                if info.default_model.is_none() {
                    info.status = ConnectorStatus::Error;
                    info.status_detail = Some(format!("{base} has no model. Pull or load one first."));
                }
            }
            Err(e) => {
                let e = http_error(e, &base);
                info.status = match e.code {
                    ErrorCode::AuthRequired => ConnectorStatus::AuthRequired,
                    ErrorCode::ConnectorUnavailable => ConnectorStatus::NotInstalled,
                    _ => ConnectorStatus::Error,
                };
                info.status_detail = Some(if e.code == ErrorCode::ConnectorUnavailable {
                    format!("No server answered at {base}. Start Ollama or LM Studio, or set another URL.")
                } else {
                    e.message
                });
            }
        }
        info
    }

    fn models(&self, settings: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        let body: Value = Self::get(settings, "/models", Duration::from_secs(5))
            .map_err(|e| http_error(e, &Self::base(settings)))?
            .into_json()
            .map_err(|e| BooferError::new(ErrorCode::ConnectorFailed, e.to_string()))?;
        let list: Vec<&str> = body["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
        let default = settings.default_model.as_deref().or(list.first().copied());
        Ok(list
            .iter()
            .map(|id| ModelInfo {
                id: id.to_string(),
                label: id.to_string(),
                connector_id: self.id(),
                source: ModelSource::Api,
                is_default: Some(*id) == default,
            })
            .collect())
    }

    fn run_turn(
        &self,
        request: &TurnRequest,
        settings: &ConnectorSettings,
        on_event: &mut dyn FnMut(TurnEvent),
        cancel: &CancelToken,
    ) -> NextResult<TurnOutcome> {
        let model = match request.model.clone().or_else(|| settings.default_model.clone()) {
            Some(m) => m,
            None => self.models(settings)?.into_iter().find(|m| m.is_default).map(|m| m.id).ok_or_else(|| {
                BooferError::new(ErrorCode::ConnectorUnavailable, "The server has no model to answer with.")
            })?,
        };
        let mut messages = messages_of(request);
        if let Some(system) = request.system.as_deref().filter(|s| !s.trim().is_empty()) {
            messages.insert(0, json!({ "role": "system", "content": system }));
        }
        let body = json!({ "model": model, "stream": true, "stream_options": { "include_usage": true }, "messages": messages });
        on_event(TurnEvent::Activity { state: SessionState::Thinking, detail: None, tool: None });
        let mut req = agent(request.timeout).post(&format!("{}/chat/completions", Self::base(settings))).set("content-type", "application/json");
        if let Some(key) = &settings.api_key {
            req = req.set("authorization", &format!("Bearer {key}"));
        }
        let response = req.send_string(&body.to_string()).map_err(|e| http_error(e, &Self::base(settings)))?;
        let mut text = String::new();
        let mut usage = TurnUsage::default();
        read_sse(response, cancel, &mut |v| {
            if let Some(t) = v["choices"][0]["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                if text.is_empty() {
                    on_event(TurnEvent::Activity { state: SessionState::Streaming, detail: None, tool: None });
                }
                text.push_str(t);
                on_event(TurnEvent::Delta(t.to_string()));
            }
            if v["usage"].is_object() {
                usage.input_tokens = v["usage"]["prompt_tokens"].as_u64();
                usage.output_tokens = v["usage"]["completion_tokens"].as_u64();
            }
            if let Some(message) = v["error"]["message"].as_str() {
                return Err(BooferError::new(classify_failure(message), message.to_string()));
            }
            Ok(())
        })?;
        Ok(TurnOutcome { text, session_id: None, model: Some(model), usage, denied_tools: Vec::new() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A one-shot HTTP server that answers with `body` (an SSE stream or JSON).
    fn serve(status: u16, content_type: &'static str, body: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                // Read the whole request: closing with unread bytes resets the connection on Windows.
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = std::io::Read::read(&mut stream, &mut buf).unwrap_or(0);
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if data.len() >= end + 4 + length {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        format!("http://127.0.0.1:{port}/v1")
    }

    fn settings(base: String) -> ConnectorSettings {
        ConnectorSettings { enabled: true, base_url: Some(base), default_model: Some("llama3".into()), ..Default::default() }
    }

    #[test]
    fn streams_an_openai_compatible_answer() {
        let base = serve(
            200,
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n",
        );
        let mut deltas = String::new();
        let out = OpenAiCompatible
            .run_turn(&TurnRequest::simple("hi"), &settings(base), &mut |e| if let TurnEvent::Delta(d) = e { deltas.push_str(&d) }, &CancelToken::default())
            .unwrap();
        assert_eq!((out.text.as_str(), deltas.as_str()), ("Hello", "Hello"));
        assert_eq!((out.usage.input_tokens, out.usage.output_tokens), (Some(12), Some(2)));
    }

    #[test]
    fn http_errors_map_to_the_contract() {
        let base = serve(401, "application/json", "{\"error\":{\"message\":\"bad key\"}}");
        let err = OpenAiCompatible.run_turn(&TurnRequest::simple("hi"), &settings(base), &mut |_| {}, &CancelToken::default()).unwrap_err();
        assert_eq!(err.code, ErrorCode::AuthRequired);
        let base = serve(429, "application/json", "{}");
        let err = OpenAiCompatible.run_turn(&TurnRequest::simple("hi"), &settings(base), &mut |_| {}, &CancelToken::default()).unwrap_err();
        assert_eq!(err.code, ErrorCode::RateLimited);
    }

    #[test]
    fn a_missing_server_is_not_installed() {
        let s = settings("http://127.0.0.1:9/v1".into());
        let info = OpenAiCompatible.describe(&s);
        assert_eq!(info.status, ConnectorStatus::NotInstalled);
        assert!(info.status_detail.unwrap().contains("127.0.0.1:9"));
    }

    #[test]
    fn lists_models_and_picks_a_default() {
        let base = serve(200, "application/json", "{\"data\":[{\"id\":\"qwen3\"},{\"id\":\"llama3\"}]}");
        let s = ConnectorSettings { enabled: true, base_url: Some(base), ..Default::default() };
        let models = OpenAiCompatible.models(&s).unwrap();
        assert_eq!(models.iter().filter(|m| m.is_default).map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["qwen3"]);
    }

    #[test]
    fn anthropic_without_key_asks_for_one() {
        let info = AnthropicApi.describe(&ConnectorSettings { enabled: true, ..Default::default() });
        assert_eq!(info.status, ConnectorStatus::AuthRequired);
        assert!(!info.auth.configured);
        assert_eq!(anthropic_price("claude-haiku-5-5"), (1.0, 5.0));
    }
}
