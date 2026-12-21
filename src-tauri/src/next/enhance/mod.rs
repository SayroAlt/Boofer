//! Boofer Enhance: the successor of Reprompt. A local engine analyses the prompt and rebuilds
//! it; an AI provider (Claude Code, the Anthropic API, a local Ollama…) can polish the rewrite,
//! which is then checked against the request. Any failure falls back to the local result.

pub mod analyze;
pub mod lexicon;
pub mod rebuild;
pub mod validate;

use std::time::{Duration, Instant};

use super::connectors::{CancelToken, Registry, TurnRequest};
use super::error::{BooferError, NextResult};
use super::types::*;
use super::util::{estimate_tokens, safe_arg};

pub const MAX_TEXT: usize = 50_000;

/// What Enhance needs from the outside world: which AI to ask, and asking it.
pub trait EnhanceBackend {
    /// The provider to use for "auto" / a connector id; None means the local engine.
    fn pick(&self, requested: &str) -> Result<Option<ConnectorId>, String>;
    /// Sends a prompt to that provider: (answer, model used).
    fn ask(&self, provider: ConnectorId, prompt: &str) -> NextResult<(String, Option<String>)>;
}

/// The model each provider rewrites with: small and fast, the job is short.
pub fn rewrite_model(provider: ConnectorId) -> Option<&'static str> {
    match provider {
        ConnectorId::ClaudeCode => Some("haiku"),
        ConnectorId::AnthropicApi => Some(super::connectors::http_api::ANTHROPIC_FAST_MODEL),
        _ => None,
    }
}

pub fn check_request(request: &EnhanceRequest) -> NextResult<()> {
    let len = request.text.trim().chars().count();
    if len == 0 {
        return Err(BooferError::invalid("text", "The prompt is empty."));
    }
    if len > MAX_TEXT {
        return Err(BooferError::invalid("text", format!("The prompt is longer than {MAX_TEXT} characters.")));
    }
    if let Some(model) = &request.target.model {
        safe_arg("target.model", model)?;
    }
    Ok(())
}

pub fn analyze_only(request: &EnhanceRequest) -> NextResult<EnhanceAnalysis> {
    check_request(request)?;
    Ok(analyze::analyze(request).0)
}

fn family_name(family: TargetFamily) -> &'static str {
    match family {
        TargetFamily::Claude => "Claude (Anthropic)",
        TargetFamily::Gpt => "GPT (OpenAI)",
        TargetFamily::Gemini => "Gemini (Google)",
        TargetFamily::Generic => "any AI model",
    }
}

/// The instructions the AI provider gets. It improves the local draft; it may not add anything.
fn meta_prompt(request: &EnhanceRequest, analysis: &EnhanceAnalysis, draft: &str, format: PromptFormat) -> String {
    let answers = request
        .answers
        .iter()
        .filter(|a| !a.answer.trim().is_empty())
        .map(|a| {
            let q = analysis.questions.iter().find(|q| q.id == a.question_id).map_or(a.question_id.as_str(), |q| q.text.as_str());
            format!("- {q} → {}", a.answer.trim())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let format_rule = match format {
        PromptFormat::Xml => "Use XML tags: <task>, then only if they have content <context>, <constraints>, <success_criteria>, <expected_output>, <assumptions>.",
        PromptFormat::Markdown => "Use Markdown sections with ## headings, as in the draft.",
        PromptFormat::Plain => "Plain text, no headings.",
    };
    let target = request.target.model.as_deref().map_or_else(|| family_name(request.target.family).to_string(), |m| format!("{m} ({})", family_name(request.target.family)));
    format!(
        "You rewrite prompts so that an AI understands them at the first read. The prompt will be sent to {target}.\n\
         Rules, all mandatory:\n\
         1. Keep the user's intent exactly. Do not add requirements, features, technologies, tests or steps the user did not ask for or answer.\n\
         2. Keep every one of these terms verbatim: {terms}.\n\
         3. Write in the language of the original request ({lang}). Keep code, paths, names and numbers exactly.\n\
         4. Be clear and complete, without filler or politeness. {format_rule}\n\
         5. Answer with the rewritten prompt only: no preface, no explanation, no code fence around it.\n\n\
         <original_request>\n{original}\n</original_request>\n\n\
         <user_answers>\n{answers}\n</user_answers>\n\n\
         <draft_rewrite>\n{draft}\n</draft_rewrite>",
        terms = if analysis.key_terms.is_empty() { "(none)".into() } else { analysis.key_terms.iter().map(|t| format!("«{t}»")).collect::<Vec<_>>().join(", ") },
        lang = serde_json::to_value(analysis.language).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
        original = request.text.trim(),
        answers = if answers.is_empty() { "(none)".into() } else { answers },
    )
}

/// Removes what models add around an answer: a fence, "Here is the rewritten prompt:".
pub fn clean_ai_output(text: &str) -> String {
    let mut s = text.trim().to_string();
    let first_line = s.lines().next().unwrap_or("").to_lowercase();
    if (first_line.starts_with("here is") || first_line.starts_with("voici") || first_line.starts_with("rewritten prompt"))
        && first_line.trim_end().ends_with(':')
    {
        s = s.split_once('\n').map_or(String::new(), |(_, rest)| rest.trim().to_string());
    }
    if s.starts_with("```") && s.ends_with("```") && s.len() > 6 {
        let inner = &s[3..s.len() - 3];
        s = inner.split_once('\n').map_or(inner, |(lang, rest)| if lang.trim().chars().all(|c| c.is_ascii_alphanumeric()) { rest } else { inner }).trim().to_string();
    }
    s
}

pub fn run(request: &EnhanceRequest, backend: &dyn EnhanceBackend) -> NextResult<EnhanceResult> {
    check_request(request)?;
    let started = Instant::now();
    let (analysis, _findings) = analyze::analyze(request);
    let tokens_before = estimate_tokens(&request.text);
    let local_provider = |degraded: bool, reason: Option<String>| EnhanceProviderUsed { id: "local".into(), model: None, degraded, reason };
    let format_for = |f: TargetFamily| if request.mode == EnhanceMode::Quick { PromptFormat::Plain } else if f == TargetFamily::Claude { PromptFormat::Xml } else { PromptFormat::Markdown };

    let status = match analysis.verdict {
        Verdict::NeedsAnswers => EnhanceStatus::NeedsAnswers,
        Verdict::Challenge => EnhanceStatus::Challenged,
        _ => EnhanceStatus::Done,
    };
    if status != EnhanceStatus::Done {
        // Rewriting now would mean guessing an answer, or picking a side for the user.
        return Ok(EnhanceResult {
            status,
            format: format_for(request.target.family),
            analysis,
            prompt: None,
            provider: local_provider(false, None),
            validation: None,
            stats: EnhanceStats { tokens_before, tokens_after: None, duration_ms: started.elapsed().as_millis() as u64 },
        });
    }

    let (draft, format) = rebuild::rebuild(request, &analysis);
    let local_validation = validate::validate(request, &analysis, &draft);
    let mut result = EnhanceResult {
        status,
        analysis,
        prompt: Some(draft.clone()),
        format,
        provider: local_provider(false, None),
        validation: Some(local_validation),
        stats: EnhanceStats { tokens_before, tokens_after: Some(estimate_tokens(&draft)), duration_ms: 0 },
    };

    let wants_ai = request.mode != EnhanceMode::Quick && request.provider != "local";
    if wants_ai {
        match backend.pick(&request.provider) {
            Ok(None) => {}
            Err(reason) => result.provider = local_provider(true, Some(reason)),
            Ok(Some(provider)) => match backend.ask(provider, &meta_prompt(request, &result.analysis, &draft, format)) {
                Err(e) => result.provider = local_provider(true, Some(format!("{}: {}", provider.as_str(), e.message))),
                Ok((answer, model)) => {
                    let rewrite = clean_ai_output(&answer);
                    let validation = validate::validate(request, &result.analysis, &rewrite);
                    if rewrite.is_empty() || !validation.preserved {
                        let mut v = validation;
                        v.preserved = false;
                        v.warnings.push(format!("The {} rewrite changed the request: the local rewrite is returned instead.", provider.as_str()));
                        result.validation = Some(v);
                        result.provider = local_provider(true, Some("The AI rewrite did not keep the request's intent.".into()));
                    } else {
                        result.stats.tokens_after = Some(estimate_tokens(&rewrite));
                        result.prompt = Some(rewrite);
                        result.validation = Some(validation);
                        result.provider = EnhanceProviderUsed { id: provider.as_str().into(), model, degraded: false, reason: None };
                    }
                }
            },
        }
    }
    result.stats.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

/// The real backend: the connector registry.
pub struct RegistryBackend<'a> {
    pub registry: &'a Registry,
    pub settings: &'a dyn Fn(ConnectorId) -> super::config::ConnectorSettings,
    /// `NextConfig.enhance.provider`, used when a request says "auto".
    pub configured: String,
    pub work_dir: std::path::PathBuf,
}

/// The order "auto" tries: free local models first, then the API key, then the plan.
const AUTO_ORDER: [ConnectorId; 3] = [ConnectorId::OpenaiCompatible, ConnectorId::AnthropicApi, ConnectorId::ClaudeCode];

impl EnhanceBackend for RegistryBackend<'_> {
    fn pick(&self, requested: &str) -> Result<Option<ConnectorId>, String> {
        let requested = if requested == "auto" { self.configured.as_str() } else { requested };
        match requested {
            "local" => Ok(None),
            "auto" => Ok(AUTO_ORDER.into_iter().find(|id| {
                let local_server = *id != ConnectorId::OpenaiCompatible
                    || self.registry.cached_info(*id).and_then(|i| i.config.base_url).is_some_and(|u| u.contains("127.0.0.1") || u.contains("localhost"));
                local_server && self.registry.usable(*id, Capability::Enhance).is_ok()
            })),
            id => {
                let id = ConnectorId::parse(id).ok_or_else(|| format!("Unknown provider {id}."))?;
                self.registry.usable(id, Capability::Enhance).map(|_| Some(id)).map_err(|e| e.message)
            }
        }
    }

    fn ask(&self, provider: ConnectorId, prompt: &str) -> NextResult<(String, Option<String>)> {
        let (connector, _) = self.registry.usable(provider, Capability::Enhance)?;
        let settings = (self.settings)(provider);
        let mut request = TurnRequest::simple(prompt);
        request.model = rewrite_model(provider).map(String::from).or(settings.default_model.clone());
        request.timeout = Duration::from_secs(120);
        // The ghost ignores sessions started in this folder (src/agents/claude-code.js).
        let _ = std::fs::create_dir_all(&self.work_dir);
        request.cwd = Some(self.work_dir.clone());
        let outcome = connector.run_turn(&request, &settings, &mut |_| {}, &CancelToken::default())?;
        Ok((outcome.text, outcome.model))
    }
}

pub fn providers(registry: &Registry) -> Vec<EnhanceProviderInfo> {
    let mut list = vec![EnhanceProviderInfo {
        id: "local".into(),
        name: "Boofer (local)".into(),
        available: true,
        detail: Some("Instant, offline, free.".into()),
        costs: ProviderCosts::Free,
    }];
    for info in registry.cached().into_iter().filter(|i| i.has(Capability::Enhance)) {
        let (name, costs) = match info.id {
            ConnectorId::ClaudeCode => ("Claude Code (Haiku)".to_string(), ProviderCosts::Plan),
            ConnectorId::AnthropicApi => ("Anthropic API (Haiku)".to_string(), ProviderCosts::ApiKey),
            ConnectorId::OpenaiCompatible => {
                let local = info.config.base_url.as_deref().is_some_and(|u| u.contains("127.0.0.1") || u.contains("localhost"));
                (
                    format!("{} ({})", info.name, info.default_model.clone().unwrap_or_else(|| "no model".into())),
                    if local { ProviderCosts::Free } else { ProviderCosts::ApiKey },
                )
            }
            _ => (info.name.clone(), ProviderCosts::Plan),
        };
        list.push(EnhanceProviderInfo {
            id: info.id.as_str().into(),
            name,
            available: info.status == ConnectorStatus::Ready,
            detail: info.status_detail.clone(),
            costs,
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Scripted {
        pick: Result<Option<ConnectorId>, String>,
        answer: NextResult<(String, Option<String>)>,
        asked: RefCell<Vec<String>>,
    }

    impl EnhanceBackend for Scripted {
        fn pick(&self, _: &str) -> Result<Option<ConnectorId>, String> {
            self.pick.clone()
        }
        fn ask(&self, _: ConnectorId, prompt: &str) -> NextResult<(String, Option<String>)> {
            self.asked.borrow_mut().push(prompt.to_string());
            self.answer.clone()
        }
    }

    fn scripted(answer: NextResult<(String, Option<String>)>) -> Scripted {
        Scripted { pick: Ok(Some(ConnectorId::ClaudeCode)), answer, asked: RefCell::new(vec![]) }
    }

    fn req(text: &str, mode: EnhanceMode) -> EnhanceRequest {
        EnhanceRequest {
            text: text.into(),
            mode,
            target: EnhanceTarget { family: TargetFamily::Claude, model: None, connector_id: None },
            answers: vec![],
            provider: "auto".into(),
            context: None,
        }
    }

    const CLEAR: &str = "In src/parser.rs make `parse_date` return an error for \"2026-02-30\" instead of panicking. Add a unit test.";

    #[test]
    fn a_faithful_ai_rewrite_is_used() {
        let backend = scripted(Ok((
            format!("Here is the rewritten prompt:\n```xml\n<task>\n{CLEAR}\n</task>\n```"),
            Some("claude-haiku-5-5".into()),
        )));
        let result = run(&req(CLEAR, EnhanceMode::Smart), &backend).unwrap();
        assert_eq!(result.status, EnhanceStatus::Done);
        assert_eq!(result.provider.id, "claude-code");
        assert!(!result.provider.degraded);
        assert_eq!(result.prompt.as_deref(), Some(format!("<task>\n{CLEAR}\n</task>").as_str()));
        let asked = &backend.asked.borrow()[0];
        assert!(asked.contains("«src/parser.rs»") && asked.contains("<draft_rewrite>"));
    }

    #[test]
    fn an_unfaithful_rewrite_falls_back_to_the_local_one() {
        let backend = scripted(Ok(("Rewrite the whole parser in Go.".into(), None)));
        let result = run(&req(CLEAR, EnhanceMode::Smart), &backend).unwrap();
        assert_eq!(result.provider.id, "local");
        assert!(result.provider.degraded);
        let v = result.validation.unwrap();
        assert!(!v.preserved && !v.missing_terms.is_empty());
        assert!(result.prompt.unwrap().contains("src/parser.rs"));
    }

    #[test]
    fn a_failing_or_missing_provider_degrades_to_local() {
        let backend = scripted(Err(BooferError::new(super::super::error::ErrorCode::RateLimited, "quota")));
        let result = run(&req(CLEAR, EnhanceMode::Smart), &backend).unwrap();
        assert!(result.provider.degraded && result.provider.reason.unwrap().contains("quota"));
        let backend = Scripted { pick: Err("Codex cannot enhance.".into()), answer: Ok(("x".into(), None)), asked: RefCell::new(vec![]) };
        let result = run(&req(CLEAR, EnhanceMode::Smart), &backend).unwrap();
        assert!(result.provider.degraded);
        assert!(backend.asked.borrow().is_empty());
    }

    #[test]
    fn quick_and_unanswered_requests_never_call_an_ai() {
        let backend = scripted(Ok(("x".into(), None)));
        let quick = run(&req("fix le bug du login stp", EnhanceMode::Quick), &backend).unwrap();
        assert_eq!((quick.status, quick.format), (EnhanceStatus::Done, PromptFormat::Plain));
        let smart = run(&req("fix le bug du login stp ça marche pas sur mobile", EnhanceMode::Smart), &backend).unwrap();
        assert_eq!(smart.status, EnhanceStatus::NeedsAnswers);
        assert!(smart.prompt.is_none() && smart.validation.is_none());
        let challenged = run(&req("Write a short but exhaustive summary", EnhanceMode::Expert), &backend).unwrap();
        assert_eq!(challenged.status, EnhanceStatus::Challenged);
        assert!(challenged.analysis.challenge.is_some());
        assert!(backend.asked.borrow().is_empty());
    }

    #[test]
    fn input_is_checked() {
        let backend = scripted(Ok(("x".into(), None)));
        assert!(run(&req("   ", EnhanceMode::Smart), &backend).is_err());
        assert!(run(&req(&"a".repeat(MAX_TEXT + 1), EnhanceMode::Smart), &backend).is_err());
        let mut r = req(CLEAR, EnhanceMode::Smart);
        r.target.model = Some("x & calc".into());
        assert!(run(&r, &backend).is_err());
    }

    #[test]
    fn cleans_what_models_add() {
        assert_eq!(clean_ai_output("```\nabc\n```"), "abc");
        assert_eq!(clean_ai_output("Voici le prompt réécrit :\n<task>x</task>"), "<task>x</task>");
        assert_eq!(clean_ai_output("plain"), "plain");
    }
}

#[cfg(test)]
mod demo {
    #[test]
    #[ignore]
    fn print_examples() {
        use super::*;
        struct Local;
        impl EnhanceBackend for Local {
            fn pick(&self, _: &str) -> Result<Option<ConnectorId>, String> { Ok(None) }
            fn ask(&self, _: ConnectorId, _: &str) -> NextResult<(String, Option<String>)> { unreachable!() }
        }
        for (text, answers, family, mode) in [
            ("fix le bug du login stp ça marche pas sur mobile", vec![("q_symptom", "après la connexion Google on revient sur /login en boucle"), ("q_platform", "iOS Safari")], TargetFamily::Claude, EnhanceMode::Smart),
            ("wesh tu peux m'ajouter un bouton pour exporter les stats en csv genre dans la page today, faut pas casser le reste", vec![], TargetFamily::Gpt, EnhanceMode::Expert),
        ] {
            let req = EnhanceRequest {
                text: text.into(), mode,
                target: EnhanceTarget { family, model: None, connector_id: None },
                answers: answers.into_iter().map(|(q, a)| QuestionAnswer { question_id: q.into(), answer: a.into() }).collect(),
                provider: "local".into(),
                context: Some(EnhanceContext { project: Some("Boofer".into()), files: vec![] }),
            };
            let r = run(&req, &Local).unwrap();
            println!("=== {text}\nstatus {:?} scores {:?} verdict {:?}\nquestions {:?}\n---\n{}\n", r.status, r.analysis.scores, r.analysis.verdict, r.analysis.questions.iter().map(|q| &q.text).collect::<Vec<_>>(), r.prompt.unwrap_or_default());
        }
    }
}
