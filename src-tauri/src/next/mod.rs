//! Boofer Next: Enhance, Orchestra and Workspace (docs/boofer-next-contract.md).

pub mod approvals;
pub mod commands;
pub mod config;
pub mod connectors;
#[cfg(test)]
mod contract_tests;
pub mod enhance;
pub mod error;
pub mod events;
pub mod history;
pub mod hub;
pub mod orchestra;
pub mod store;
pub mod types;
pub mod util;
pub mod workspace;

use std::sync::Arc;
use tauri::Manager;

pub const CONTRACT_VERSION: &str = "1.0.1";

/// Opens the database (marking what Boofer's last exit interrupted) and detects the connectors
/// in the background.
pub fn init(app: &tauri::AppHandle) -> Arc<hub::Hub> {
    let paths = app.path();
    let store = paths
        .app_data_dir()
        .ok()
        .and_then(|dir| store::Store::open(&dir.join("boofer-next.sqlite")).ok())
        .or_else(|| store::Store::open_in_memory().ok())
        .expect("an in-memory SQLite database always opens");
    let secrets = config::Secrets::load(paths.app_config_dir().ok().map(|d| d.join("next-secrets.json")));
    let export_dir = paths.download_dir().ok().map(|d| d.join("Boofer"));
    let hub = hub::Hub::build(store, Arc::new(events::TauriSink(app.clone())), connectors::Registry::standard(), secrets, export_dir);
    let _ = hub.store.mark_interrupted();
    let background = hub.clone();
    std::thread::spawn(move || {
        background.refresh_connectors();
    });
    hub
}
