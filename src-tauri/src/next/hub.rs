//! The Boofer Next service: storage, connectors, settings and what is running right now.
//! One per app (managed by Tauri); tests build their own with a recorder and fake connectors.

use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::config::{self, ConnectorSettings, Secrets};
use super::connectors::{CancelToken, Registry};
use super::error::{BooferError, NextResult};
use super::events::{self, EventSink};
use super::store::Store;
use super::types::*;

pub struct Hub {
    pub store: Store,
    pub sink: Arc<dyn EventSink>,
    pub registry: Registry,
    pub secrets: Secrets,
    pub config: Mutex<NextConfig>,
    /// Where Enhance runs its AI rewrites (the ghost ignores sessions there).
    pub work_dir: PathBuf,
    /// `<Downloads>/Boofer` for exports.
    pub export_dir: Option<PathBuf>,
    /// Conversations with a turn running, and how to stop it.
    pub busy: Mutex<HashMap<String, CancelToken>>,
    /// Orchestra runs with a live loop.
    pub runs: Mutex<HashMap<String, super::orchestra::RunControl>>,
}

impl Hub {
    #[cfg(test)]
    pub fn new(store: Store, sink: Arc<dyn EventSink>, registry: Registry, secrets: Secrets) -> Arc<Hub> {
        Hub::build(store, sink, registry, secrets, None)
    }

    pub fn build(store: Store, sink: Arc<dyn EventSink>, registry: Registry, secrets: Secrets, export_dir: Option<PathBuf>) -> Arc<Hub> {
        let config = config::load_config(&store);
        Arc::new(Hub {
            store,
            sink,
            registry,
            secrets,
            config: Mutex::new(config),
            work_dir: std::env::temp_dir().join("booffer-compress"),
            export_dir,
            busy: Mutex::new(HashMap::new()),
            runs: Mutex::new(HashMap::new()),
        })
    }

    pub fn emit<T: Serialize>(&self, event: &str, payload: &T) {
        events::emit(self.sink.as_ref(), event, payload);
    }

    pub fn settings(&self, id: ConnectorId) -> ConnectorSettings {
        config::resolve(&self.store, &self.secrets, id)
    }

    pub fn config(&self) -> NextConfig {
        self.config.lock().unwrap().clone()
    }

    pub fn refresh_connectors(&self) -> Vec<ConnectorInfo> {
        let infos = self.registry.refresh(|id| self.settings(id));
        self.emit(events::CONNECTORS_CHANGED, &infos);
        infos
    }

    /// The cached detection, detecting first if it never ran.
    pub fn connectors(&self) -> Vec<ConnectorInfo> {
        let cached = self.registry.cached();
        if cached.is_empty() {
            self.refresh_connectors()
        } else {
            cached
        }
    }

    pub fn is_busy(&self, conversation_id: &str) -> bool {
        self.busy.lock().unwrap().contains_key(conversation_id)
    }

    pub fn conversation(&self, id: &str) -> NextResult<Conversation> {
        let mut c = self.store.get_conversation(id)?.ok_or_else(|| BooferError::not_found("conversation", id))?;
        c.busy = self.is_busy(id);
        Ok(c)
    }

    pub fn publish_conversation(&self, id: &str) {
        if let Ok(c) = self.conversation(id) {
            self.emit(events::CONVERSATION_UPDATED, &c);
        }
    }
}
