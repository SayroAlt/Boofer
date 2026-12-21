//! Antigravity has no officially supported interface to send it a prompt. Boofer already
//! follows its sessions live (src/antigravity.rs) and can import their transcripts read-only;
//! missions given to Antigravity are handed off: the user pastes the prompt, then the result.

use std::path::PathBuf;

use super::*;
use crate::next::util::home_dir;

pub struct Antigravity;

/// Where Antigravity keeps its conversations (the same roots the live watcher reads).
pub fn brain_roots() -> Vec<PathBuf> {
    let Some(home) = home_dir() else { return Vec::new() };
    ["antigravity", "antigravity-ide"]
        .iter()
        .map(|d| home.join(".gemini").join(d).join("brain"))
        .filter(|p| p.is_dir())
        .collect()
}

impl Connector for Antigravity {
    fn id(&self) -> ConnectorId {
        ConnectorId::Antigravity
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "Antigravity", ConnectorKind::Observer, settings);
        info.capabilities = vec![Capability::Observe, Capability::History, Capability::Handoff];
        info.limitations = vec![
            "Antigravity offers no supported way to receive a prompt from another app: Boofer cannot drive it.".into(),
            "Missions for Antigravity are handed off: copy the prompt into Antigravity, then paste its result back.".into(),
            "Its local conversations can be imported read-only.".into(),
        ];
        if brain_roots().is_empty() {
            info.status = ConnectorStatus::NotInstalled;
            info.status_detail = Some("No Antigravity conversations were found in ~/.gemini.".into());
        }
        info
    }

    fn models(&self, _: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        Ok(Vec::new())
    }

    fn run_turn(&self, _: &TurnRequest, _: &ConnectorSettings, _: &mut dyn FnMut(TurnEvent), _: &CancelToken) -> NextResult<TurnOutcome> {
        Err(BooferError::new(ErrorCode::ConnectorUnsupported, "Antigravity cannot be driven by Boofer: hand the mission off instead.")
            .with(serde_json::json!({ "connectorId": "antigravity", "capability": "chat" })))
    }
}
