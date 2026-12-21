//! "Another tool": the user runs the mission wherever they like and pastes the result back.

use super::*;

pub struct Manual;

impl Connector for Manual {
    fn id(&self) -> ConnectorId {
        ConnectorId::Manual
    }

    fn describe(&self, settings: &ConnectorSettings) -> ConnectorInfo {
        let mut info = base_info(self.id(), "By hand", ConnectorKind::Manual, settings);
        info.capabilities = vec![Capability::Handoff];
        info.limitations = vec!["You copy the prompt to the tool of your choice and paste its result back.".into()];
        info
    }

    fn models(&self, _: &ConnectorSettings) -> NextResult<Vec<ModelInfo>> {
        Ok(Vec::new())
    }

    fn run_turn(&self, _: &TurnRequest, _: &ConnectorSettings, _: &mut dyn FnMut(TurnEvent), _: &CancelToken) -> NextResult<TurnOutcome> {
        Err(BooferError::new(ErrorCode::ConnectorUnsupported, "Missions done by hand are submitted with orchestra_submit_handoff.")
            .with(serde_json::json!({ "connectorId": "manual", "capability": "chat" })))
    }
}
