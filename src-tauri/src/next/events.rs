//! Where Boofer Next pushes its events (contract § 4). In the app: Tauri events to every
//! window. In tests: a recorder, so the engines run without a window.

use serde::Serialize;


pub const CONNECTORS_CHANGED: &str = "next:connectors-changed";
pub const CONVERSATION_UPDATED: &str = "next:conversation-updated";
pub const MESSAGE: &str = "next:message";
pub const MESSAGE_DELTA: &str = "next:message-delta";
pub const MESSAGE_DONE: &str = "next:message-done";
pub const AGENT_ACTIVITY: &str = "next:agent-activity";
pub const RUN_UPDATED: &str = "next:run-updated";
pub const MISSION_UPDATED: &str = "next:mission-updated";
pub const BUS_MESSAGE: &str = "next:bus-message";
pub const APPROVAL_REQUESTED: &str = "next:approval-requested";
pub const APPROVAL_RESOLVED: &str = "next:approval-resolved";
pub const LIMIT_WARNING: &str = "next:limit-warning";

pub trait EventSink: Send + Sync {
    fn emit_value(&self, event: &str, payload: serde_json::Value);
}

pub fn emit<T: Serialize>(sink: &dyn EventSink, event: &str, payload: &T) {
    if let Ok(value) = serde_json::to_value(payload) {
        sink.emit_value(event, value);
    }
}

pub struct TauriSink(pub tauri::AppHandle);

impl EventSink for TauriSink {
    fn emit_value(&self, event: &str, payload: serde_json::Value) {
        use tauri::Emitter;
        let _ = self.0.emit(event, payload);
    }
}

/// Keeps every event, for tests.
#[cfg(test)]
#[derive(Default)]
pub struct Recorder(pub std::sync::Mutex<Vec<(String, serde_json::Value)>>);

#[cfg(test)]
impl EventSink for Recorder {
    fn emit_value(&self, event: &str, payload: serde_json::Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}

#[cfg(test)]
impl Recorder {
    pub fn named(&self, event: &str) -> Vec<serde_json::Value> {
        self.0.lock().unwrap().iter().filter(|(e, _)| e == event).map(|(_, v)| v.clone()).collect()
    }
}
