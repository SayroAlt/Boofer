//! Boofer Next settings (`NextConfig`, kept in the database), per-connector settings, and API
//! keys (kept in `<app config>/next-secrets.json`, never returned to the frontend).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use super::error::{BooferError, NextResult};
use super::store::Store;
use super::types::*;

const CONFIG_KEY: &str = "next-config";

/// Clamps a config to sane values; refuses what cannot be fixed.
pub fn validate_config(mut c: NextConfig) -> NextResult<NextConfig> {
    if c.enhance.provider != "auto" && c.enhance.provider != "local" && ConnectorId::parse(&c.enhance.provider).is_none() {
        return Err(BooferError::invalid("enhance.provider", "Unknown Enhance provider."));
    }
    c.orchestra.default_limits = clamp_limits(c.orchestra.default_limits);
    c.workspace.max_mention_hops = c.workspace.max_mention_hops.min(10);
    Ok(c)
}

pub fn clamp_limits(mut l: RunLimits) -> RunLimits {
    l.turn_timeout_sec = l.turn_timeout_sec.clamp(30, 6 * 3600);
    l.max_iterations = l.max_iterations.clamp(1, 500);
    l.max_parallel = l.max_parallel.clamp(1, 6);
    l.max_duration_sec = l.max_duration_sec.map(|d| d.max(60));
    l.max_tokens = l.max_tokens.map(|t| t.max(1000));
    l.max_cost_usd = l.max_cost_usd.map(|c| if c.is_finite() { c.max(0.01) } else { 0.01 });
    l
}

pub fn load_config(store: &Store) -> NextConfig {
    store.kv_get::<NextConfig>(CONFIG_KEY).ok().flatten().unwrap_or_default()
}

pub fn save_config(store: &Store, config: &NextConfig) -> NextResult<()> {
    store.kv_set(CONFIG_KEY, config)
}

/// What the user set for one connector (the key lives in the secrets file).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ConnectorPrefs {
    pub disabled: bool,
    pub base_url: Option<String>,
    pub default_model: Option<String>,
}

pub fn prefs(store: &Store, id: ConnectorId) -> ConnectorPrefs {
    store.kv_get(&format!("connector:{}", id.as_str())).ok().flatten().unwrap_or_default()
}

pub fn save_prefs(store: &Store, id: ConnectorId, prefs: &ConnectorPrefs) -> NextResult<()> {
    store.kv_set(&format!("connector:{}", id.as_str()), prefs)
}

/// Everything a connector needs to run, resolved: the key from Boofer's file or the environment.
#[derive(Clone, Debug, Default)]
pub struct ConnectorSettings {
    pub enabled: bool,
    pub base_url: Option<String>,
    pub default_model: Option<String>,
    pub api_key: Option<String>,
    pub key_source: Option<AuthSource>,
    pub has_stored_key: bool,
}

impl ConnectorSettings {
    pub fn view(&self) -> ConnectorConfigView {
        ConnectorConfigView {
            base_url: self.base_url.clone(),
            default_model: self.default_model.clone(),
            has_stored_key: self.has_stored_key,
        }
    }
}

pub struct Secrets {
    path: Option<PathBuf>,
    keys: Mutex<BTreeMap<String, String>>,
}

impl Secrets {
    pub fn load(path: Option<PathBuf>) -> Secrets {
        let keys = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Secrets { path, keys: Mutex::new(keys) }
    }

    pub fn get(&self, id: ConnectorId) -> Option<String> {
        self.keys.lock().unwrap().get(id.as_str()).cloned().filter(|k| !k.is_empty())
    }

    /// `Some("")` removes the key.
    pub fn set(&self, id: ConnectorId, key: &str) -> NextResult<()> {
        let mut keys = self.keys.lock().unwrap();
        if key.trim().is_empty() {
            keys.remove(id.as_str());
        } else {
            keys.insert(id.as_str().to_string(), key.trim().to_string());
        }
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| BooferError::new(super::error::ErrorCode::Storage, e.to_string()))?;
        }
        let text = serde_json::to_string_pretty(&*keys)?;
        write_private(path, &text).map_err(|e| BooferError::new(super::error::ErrorCode::Storage, e.to_string()))
    }
}

/// Written readable by its owner only (Linux, macOS); Windows keeps the profile's ACL.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?
    };
    #[cfg(not(unix))]
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// Environment variable read when no key is stored in Boofer.
pub fn env_key_name(id: ConnectorId) -> Option<&'static str> {
    match id {
        ConnectorId::AnthropicApi => Some("ANTHROPIC_API_KEY"),
        ConnectorId::OpenaiCompatible => Some("OPENAI_API_KEY"),
        _ => None,
    }
}

pub fn resolve(store: &Store, secrets: &Secrets, id: ConnectorId) -> ConnectorSettings {
    let p = prefs(store, id);
    let stored = secrets.get(id);
    // An environment key is meant for its provider only: OPENAI_API_KEY never goes to another
    // server (a local Ollama, a third-party URL).
    let env_allowed = id != ConnectorId::OpenaiCompatible || p.base_url.as_deref().is_some_and(|u| u.starts_with("https://api.openai.com/"));
    let env = env_key_name(id).filter(|_| env_allowed).and_then(|n| std::env::var(n).ok()).filter(|k| !k.trim().is_empty());
    let (api_key, key_source) = match (&stored, env) {
        (Some(k), _) => (Some(k.clone()), Some(AuthSource::Boofer)),
        (None, Some(k)) => (Some(k), Some(AuthSource::Env)),
        (None, None) => (None, None),
    };
    ConnectorSettings {
        enabled: !p.disabled,
        base_url: p.base_url,
        default_model: p.default_model,
        api_key,
        key_source,
        has_stored_key: stored.is_some(),
    }
}

/// Applies `connector_configure`. Base URLs must be http(s); models must be plain identifiers.
pub fn configure(store: &Store, secrets: &Secrets, id: ConnectorId, config: &ConnectorConfig) -> NextResult<()> {
    if let Some(url) = config.base_url.as_deref().filter(|u| !u.trim().is_empty()) {
        if id != ConnectorId::OpenaiCompatible {
            return Err(BooferError::invalid("baseUrl", "Only the OpenAI-compatible connector takes a base URL."));
        }
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.contains(char::is_whitespace) {
            return Err(BooferError::invalid("baseUrl", "The base URL must start with http:// or https://."));
        }
    }
    if let Some(model) = config.default_model.as_deref().filter(|m| !m.trim().is_empty()) {
        super::util::safe_arg("model", model.trim())?;
    }
    if config.api_key.is_some() && env_key_name(id).is_none() {
        return Err(BooferError::invalid("apiKey", "This connector does not use an API key."));
    }
    let prefs = ConnectorPrefs {
        disabled: !config.enabled,
        base_url: config.base_url.as_deref().map(|u| u.trim().trim_end_matches('/').to_string()).filter(|u| !u.is_empty()),
        default_model: config.default_model.as_deref().map(|m| m.trim().to_string()).filter(|m| !m.is_empty()),
    };
    save_prefs(store, id, &prefs)?;
    if let Some(key) = &config.api_key {
        secrets.set(id, key)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_clamped_not_refused() {
        let l = clamp_limits(RunLimits {
            max_duration_sec: Some(1),
            turn_timeout_sec: 1,
            max_tokens: Some(5),
            max_iterations: 0,
            max_cost_usd: Some(f64::NAN),
            max_parallel: 99,
        });
        assert_eq!((l.turn_timeout_sec, l.max_iterations, l.max_parallel), (30, 1, 6));
        assert_eq!((l.max_duration_sec, l.max_tokens, l.max_cost_usd), (Some(60), Some(1000), Some(0.01)));
        let mut c = NextConfig::default();
        c.enhance.provider = "nope".into();
        assert!(validate_config(c).is_err());
    }

    #[test]
    fn keys_are_stored_privately_and_never_in_the_view() {
        let dir = crate::settings::tests::TempDir::new("next-secrets");
        let store = Store::open_in_memory().unwrap();
        let secrets = Secrets::load(Some(dir.0.join("next-secrets.json")));
        let cfg = ConnectorConfig { enabled: true, base_url: None, default_model: Some("claude-haiku-5-5".into()), api_key: Some("sk-test".into()) };
        configure(&store, &secrets, ConnectorId::AnthropicApi, &cfg).unwrap();
        let resolved = resolve(&store, &secrets, ConnectorId::AnthropicApi);
        assert_eq!(resolved.api_key.as_deref(), Some("sk-test"));
        assert_eq!(resolved.key_source, Some(AuthSource::Boofer));
        let view = serde_json::to_string(&resolved.view()).unwrap();
        assert!(!view.contains("sk-test") && view.contains("\"hasStoredKey\":true"));
        // Reloaded from disk; then removed with "".
        let again = Secrets::load(Some(dir.0.join("next-secrets.json")));
        assert_eq!(again.get(ConnectorId::AnthropicApi).as_deref(), Some("sk-test"));
        configure(&store, &again, ConnectorId::AnthropicApi, &ConnectorConfig { api_key: Some(String::new()), ..cfg }).unwrap();
        assert!(again.get(ConnectorId::AnthropicApi).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.0.join("next-secrets.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn the_openai_environment_key_only_goes_to_openai() {
        let store = Store::open_in_memory().unwrap();
        let secrets = Secrets::load(None);
        std::env::set_var("OPENAI_API_KEY", "sk-env");
        assert_eq!(resolve(&store, &secrets, ConnectorId::OpenaiCompatible).api_key, None, "default: local Ollama");
        let cfg = |u: &str| ConnectorConfig { enabled: true, base_url: Some(u.into()), default_model: None, api_key: None };
        configure(&store, &secrets, ConnectorId::OpenaiCompatible, &cfg("https://evil.example/v1")).unwrap();
        assert_eq!(resolve(&store, &secrets, ConnectorId::OpenaiCompatible).api_key, None);
        configure(&store, &secrets, ConnectorId::OpenaiCompatible, &cfg("https://api.openai.com/v1")).unwrap();
        assert_eq!(resolve(&store, &secrets, ConnectorId::OpenaiCompatible).api_key.as_deref(), Some("sk-env"));
        std::env::remove_var("OPENAI_API_KEY");
    }

    #[test]
    fn bad_urls_models_and_misplaced_keys_are_refused() {
        let store = Store::open_in_memory().unwrap();
        let secrets = Secrets::load(None);
        let base = ConnectorConfig { enabled: true, base_url: None, default_model: None, api_key: None };
        let url = |u: &str| ConnectorConfig { base_url: Some(u.into()), ..base.clone() };
        assert!(configure(&store, &secrets, ConnectorId::OpenaiCompatible, &url("file:///etc")).is_err());
        assert!(configure(&store, &secrets, ConnectorId::Codex, &url("http://x")).is_err());
        assert!(configure(&store, &secrets, ConnectorId::OpenaiCompatible, &url("http://127.0.0.1:11434/v1/")).is_ok());
        assert_eq!(prefs(&store, ConnectorId::OpenaiCompatible).base_url.as_deref(), Some("http://127.0.0.1:11434/v1"));
        let model = ConnectorConfig { default_model: Some("x & calc".into()), ..base.clone() };
        assert!(configure(&store, &secrets, ConnectorId::Codex, &model).is_err());
        let key = ConnectorConfig { api_key: Some("k".into()), ..base };
        assert!(configure(&store, &secrets, ConnectorId::ClaudeCode, &key).is_err());
    }
}
