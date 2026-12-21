//! Decisions Boofer Next waits for (contract § 5.6). Claude Code's own permission prompts keep
//! going through the existing card (permission.rs); these are Boofer's.

use serde_json::Value;
use std::sync::Arc;

use super::error::{BooferError, NextResult};
use super::events;
use super::hub::Hub;
use super::types::*;
use super::util::{new_id, now_ms};

pub struct NewApproval {
    pub kind: ApprovalKind,
    pub title: String,
    pub detail: String,
    pub run_id: Option<String>,
    pub mission_id: Option<String>,
    pub conversation_id: Option<String>,
    pub connector_id: Option<ConnectorId>,
    pub data: Option<Value>,
}

pub fn request(hub: &Hub, a: NewApproval) -> NextResult<Approval> {
    let approval = Approval {
        id: new_id("apr"),
        kind: a.kind,
        status: ApprovalStatus::Pending,
        title: a.title,
        detail: a.detail,
        run_id: a.run_id,
        mission_id: a.mission_id,
        conversation_id: a.conversation_id,
        connector_id: a.connector_id,
        data: a.data,
        created_at: now_ms(),
        expires_at: None,
        decided_at: None,
        note: None,
    };
    hub.store.put_approval(&approval)?;
    hub.emit(events::APPROVAL_REQUESTED, &approval);
    Ok(approval)
}

pub fn resolve(hub: &Arc<Hub>, id: &str, decision: Decision, note: Option<String>) -> NextResult<Approval> {
    let mut approval = hub.store.get_approval(id)?.ok_or_else(|| BooferError::not_found("approval", id))?;
    if approval.status != ApprovalStatus::Pending {
        return Err(BooferError::conflict("This approval was already decided.").with(serde_json::json!({ "status": approval.status })));
    }
    approval.status = match decision {
        Decision::Allow => ApprovalStatus::Allowed,
        Decision::Deny => ApprovalStatus::Denied,
    };
    approval.decided_at = Some(now_ms());
    approval.note = note.map(|n| super::util::clip(&n, 2000));
    hub.store.put_approval(&approval)?;
    hub.emit(events::APPROVAL_RESOLVED, &approval);
    // Conversations act on the decision here; runs read it in their loop.
    if approval.conversation_id.is_some() && approval.run_id.is_none() && approval.kind == ApprovalKind::PermissionEscalation {
        super::workspace::on_escalation_decided(hub, &approval);
    }
    if let Some(run_id) = &approval.run_id {
        super::orchestra::wake(hub, run_id);
    }
    Ok(approval)
}

/// A run ended or was cancelled: what it still waited for is cancelled.
pub fn cancel_for_run(hub: &Hub, run_id: &str) -> NextResult<()> {
    for mut a in hub.store.pending_approvals(Some(run_id))? {
        a.status = ApprovalStatus::Cancelled;
        a.decided_at = Some(now_ms());
        hub.store.put_approval(&a)?;
        hub.emit(events::APPROVAL_RESOLVED, &a);
    }
    Ok(())
}
