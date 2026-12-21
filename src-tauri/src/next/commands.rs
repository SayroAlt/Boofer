//! The Tauri commands of docs/boofer-next-contract.md § 3. Each one runs off the UI thread and
//! rejects with a `BooferError`.

use std::sync::Arc;
use tauri::State;

use super::error::{BooferError, NextResult};
use super::hub::Hub;
use super::types::*;
use super::{approvals, config, enhance, history, orchestra, workspace, CONTRACT_VERSION};

type Next<'a> = State<'a, Arc<Hub>>;

/// Runs blocking work on a worker thread.
async fn blocking<T: Send + 'static>(hub: &Arc<Hub>, f: impl FnOnce(Arc<Hub>) -> NextResult<T> + Send + 'static) -> NextResult<T> {
    let hub = hub.clone();
    tauri::async_runtime::spawn_blocking(move || f(hub)).await.map_err(|e| BooferError::internal(e.to_string()))?
}

fn connector(id: &str) -> NextResult<ConnectorId> {
    ConnectorId::parse(id).ok_or_else(|| BooferError::invalid("id", format!("Unknown connector {id}.")))
}

#[tauri::command]
pub fn next_contract_info() -> ContractInfo {
    ContractInfo {
        version: CONTRACT_VERSION.into(),
        features: ["enhance", "enhanceAi", "orchestra", "workspace", "import", "approvals", "export", "search"].map(String::from).to_vec(),
    }
}

// ---------- connectors ----------

#[tauri::command]
pub async fn connectors_list(hub: Next<'_>) -> NextResult<Vec<ConnectorInfo>> {
    blocking(&hub, |h| Ok(h.connectors())).await
}

#[tauri::command]
pub async fn connectors_refresh(hub: Next<'_>) -> NextResult<Vec<ConnectorInfo>> {
    blocking(&hub, |h| Ok(h.refresh_connectors())).await
}

#[tauri::command]
pub async fn connector_configure(hub: Next<'_>, id: String, config: ConnectorConfig) -> NextResult<ConnectorInfo> {
    blocking(&hub, move |h| {
        let id = connector(&id)?;
        config::configure(&h.store, &h.secrets, id, &config)?;
        let info = h.registry.refresh_one(id, &h.settings(id))?;
        h.emit(super::events::CONNECTORS_CHANGED, &h.registry.cached());
        Ok(info)
    })
    .await
}

#[tauri::command]
pub async fn models_list(hub: Next<'_>, connector_id: Option<String>) -> NextResult<Vec<ModelInfo>> {
    blocking(&hub, move |h| {
        let single = connector_id.is_some();
        let ids = match connector_id {
            Some(id) => vec![connector(&id)?],
            None => h.registry.ids(),
        };
        let mut out = Vec::new();
        for id in ids {
            match h.registry.get(id)?.models(&h.settings(id)) {
                Ok(list) => out.extend(list),
                Err(e) if single => return Err(e),
                Err(_) => {}
            }
        }
        Ok(out)
    })
    .await
}

// ---------- enhance ----------

#[tauri::command]
pub fn enhance_analyze(request: EnhanceRequest) -> NextResult<EnhanceAnalysis> {
    enhance::analyze_only(&request)
}

#[tauri::command]
pub async fn enhance_run(hub: Next<'_>, request: EnhanceRequest) -> NextResult<EnhanceResult> {
    blocking(&hub, move |h| {
        h.connectors();
        let settings = |id| h.settings(id);
        let backend = enhance::RegistryBackend { registry: &h.registry, settings: &settings, configured: h.config().enhance.provider, work_dir: h.work_dir.clone() };
        enhance::run(&request, &backend)
    })
    .await
}

#[tauri::command]
pub async fn enhance_providers(hub: Next<'_>) -> NextResult<Vec<EnhanceProviderInfo>> {
    blocking(&hub, |h| {
        h.connectors();
        Ok(enhance::providers(&h.registry))
    })
    .await
}

// ---------- orchestra ----------

#[tauri::command]
pub async fn orchestra_create_run(hub: Next<'_>, spec: RunSpec) -> NextResult<Run> {
    blocking(&hub, move |h| {
        h.connectors();
        orchestra::create_run(&h, spec)
    })
    .await
}

#[tauri::command]
pub async fn orchestra_start_run(hub: Next<'_>, run_id: String) -> NextResult<Run> {
    blocking(&hub, move |h| orchestra::start(&h, &run_id)).await
}

#[tauri::command]
pub async fn orchestra_pause_run(hub: Next<'_>, run_id: String) -> NextResult<Run> {
    blocking(&hub, move |h| orchestra::pause(&h, &run_id)).await
}

#[tauri::command]
pub async fn orchestra_resume_run(hub: Next<'_>, run_id: String) -> NextResult<Run> {
    blocking(&hub, move |h| {
        h.connectors();
        orchestra::resume(&h, &run_id)
    })
    .await
}

#[tauri::command]
pub async fn orchestra_cancel_run(hub: Next<'_>, run_id: String) -> NextResult<Run> {
    blocking(&hub, move |h| orchestra::cancel(&h, &run_id)).await
}

#[tauri::command]
pub async fn orchestra_update_limits(hub: Next<'_>, run_id: String, limits: RunLimits) -> NextResult<Run> {
    blocking(&hub, move |h| orchestra::update_limits(&h, &run_id, limits)).await
}

#[tauri::command]
pub async fn orchestra_get_run(hub: Next<'_>, run_id: String) -> NextResult<RunDetail> {
    blocking(&hub, move |h| orchestra::detail(&h, &run_id)).await
}

#[tauri::command]
pub async fn orchestra_list_runs(hub: Next<'_>, filter: RunFilter) -> NextResult<Vec<Run>> {
    blocking(&hub, move |h| h.store.list_runs(&filter)).await
}

#[tauri::command]
pub async fn orchestra_post_message(hub: Next<'_>, run_id: String, to: String, text: String) -> NextResult<BusMessage> {
    blocking(&hub, move |h| orchestra::post_message(&h, &run_id, &to, &text)).await
}

#[tauri::command]
pub async fn orchestra_submit_handoff(hub: Next<'_>, run_id: String, mission_id: String, result: String) -> NextResult<Mission> {
    blocking(&hub, move |h| orchestra::submit_handoff(&h, &run_id, &mission_id, &result)).await
}

#[tauri::command]
pub async fn orchestra_delete_run(hub: Next<'_>, run_id: String) -> NextResult<()> {
    blocking(&hub, move |h| orchestra::delete(&h, &run_id)).await
}

// ---------- workspace ----------

#[tauri::command]
pub async fn conversations_list(hub: Next<'_>, filter: ConversationFilter) -> NextResult<ConversationPage> {
    blocking(&hub, move |h| {
        let mut page = h.store.list_conversations(&filter)?;
        for c in page.items.iter_mut() {
            c.busy = h.is_busy(&c.id);
        }
        Ok(page)
    })
    .await
}

#[tauri::command]
pub async fn conversation_get(hub: Next<'_>, id: String, before: Option<u32>, limit: Option<u32>) -> NextResult<ConversationDetail> {
    blocking(&hub, move |h| {
        let conversation = h.conversation(&id)?;
        let (messages, has_more) = h.store.list_messages(&id, before, limit.unwrap_or(100))?;
        Ok(ConversationDetail { conversation, messages, has_more })
    })
    .await
}

#[tauri::command]
pub async fn conversation_create(hub: Next<'_>, request: ConversationCreate) -> NextResult<Conversation> {
    blocking(&hub, move |h| {
        h.connectors();
        workspace::create(&h, request)
    })
    .await
}

#[tauri::command]
pub async fn conversation_send(hub: Next<'_>, request: SendRequest) -> NextResult<SendAccepted> {
    blocking(&hub, move |h| {
        h.connectors();
        workspace::send(&h, request)
    })
    .await
}

#[tauri::command]
pub async fn conversation_cancel(hub: Next<'_>, id: String) -> NextResult<()> {
    blocking(&hub, move |h| workspace::cancel(&h, &id)).await
}

#[tauri::command]
pub async fn conversation_update(hub: Next<'_>, id: String, patch: ConversationPatch) -> NextResult<Conversation> {
    blocking(&hub, move |h| workspace::update(&h, &id, patch)).await
}

#[tauri::command]
pub async fn conversation_delete(hub: Next<'_>, id: String) -> NextResult<()> {
    blocking(&hub, move |h| workspace::delete(&h, &id)).await
}

#[tauri::command]
pub async fn conversation_export(hub: Next<'_>, id: String, format: String, save: bool) -> NextResult<ExportResult> {
    blocking(&hub, move |h| workspace::export(&h, &id, &format, save)).await
}

#[tauri::command]
pub async fn conversations_search(hub: Next<'_>, query: String, limit: Option<u32>) -> NextResult<Vec<SearchHit>> {
    blocking(&hub, move |h| h.store.search(&query, limit.unwrap_or(50))).await
}

#[tauri::command]
pub async fn sessions_scan(hub: Next<'_>) -> NextResult<Vec<ImportCandidate>> {
    blocking(&hub, |h| history::scan(&h)).await
}

#[tauri::command]
pub async fn sessions_import(hub: Next<'_>, candidate_id: String) -> NextResult<Conversation> {
    blocking(&hub, move |h| {
        h.connectors();
        history::import(&h, &candidate_id)
    })
    .await
}

#[tauri::command]
pub async fn conversation_add_link(hub: Next<'_>, request: LinkCreate) -> NextResult<Conversation> {
    blocking(&hub, move |h| workspace::add_link(&h, request)).await
}

#[tauri::command]
pub async fn conversation_open_external(hub: Next<'_>, id: String) -> NextResult<()> {
    blocking(&hub, move |h| {
        let c = h.conversation(&id)?;
        let url = c.source.and_then(|s| s.url).filter(|_| c.kind == ConversationKind::External).ok_or_else(|| BooferError::conflict("This conversation has no link."))?;
        // add_link only stored https links to known AI sites; checked again before opening.
        workspace::add_link_check(&url)?;
        crate::open_target(&url).map_err(|e| BooferError::new(super::error::ErrorCode::Internal, e))
    })
    .await
}

// ---------- approvals and settings ----------

#[tauri::command]
pub async fn approvals_list(hub: Next<'_>) -> NextResult<Vec<Approval>> {
    blocking(&hub, |h| h.store.pending_approvals(None)).await
}

#[tauri::command]
pub async fn approvals_resolve(hub: Next<'_>, id: String, decision: Decision, note: Option<String>) -> NextResult<Approval> {
    blocking(&hub, move |h| approvals::resolve(&h, &id, decision, note)).await
}

#[tauri::command]
pub async fn next_config_get(hub: Next<'_>) -> NextResult<NextConfig> {
    Ok(hub.config())
}

#[tauri::command]
pub async fn next_config_set(hub: Next<'_>, config: NextConfig) -> NextResult<NextConfig> {
    blocking(&hub, move |h| {
        let c = config::validate_config(config)?;
        config::save_config(&h.store, &c)?;
        *h.config.lock().unwrap() = c.clone();
        Ok(c)
    })
    .await
}
