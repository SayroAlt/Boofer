//! `BooferError`: what every Boofer Next command rejects with (contract § 7).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    #[serde(rename = "E_INVALID_INPUT")]
    InvalidInput,
    #[serde(rename = "E_NOT_FOUND")]
    NotFound,
    #[serde(rename = "E_CONFLICT")]
    Conflict,
    #[serde(rename = "E_BUSY")]
    Busy,
    #[serde(rename = "E_READ_ONLY")]
    ReadOnly,
    #[serde(rename = "E_CONNECTOR_UNAVAILABLE")]
    ConnectorUnavailable,
    #[serde(rename = "E_CONNECTOR_UNSUPPORTED")]
    ConnectorUnsupported,
    #[serde(rename = "E_AUTH_REQUIRED")]
    AuthRequired,
    #[serde(rename = "E_CONNECTOR_FAILED")]
    ConnectorFailed,
    #[serde(rename = "E_RATE_LIMITED")]
    RateLimited,
    #[serde(rename = "E_PERMISSION_DENIED")]
    PermissionDenied,
    #[serde(rename = "E_LIMIT_EXCEEDED")]
    LimitExceeded,
    #[serde(rename = "E_TIMEOUT")]
    Timeout,
    #[serde(rename = "E_CANCELLED")]
    Cancelled,
    #[serde(rename = "E_DEPENDENCY_CYCLE")]
    DependencyCycle,
    #[serde(rename = "E_FILE_CONFLICT")]
    FileConflict,
    #[serde(rename = "E_STORAGE")]
    Storage,
    #[serde(rename = "E_INTERNAL")]
    Internal,
}

impl ErrorCode {
    fn retryable(self) -> bool {
        matches!(
            self,
            ErrorCode::Busy
                | ErrorCode::ConnectorUnavailable
                | ErrorCode::ConnectorFailed
                | ErrorCode::RateLimited
                | ErrorCode::Timeout
                | ErrorCode::Storage
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct BooferError {
    pub code: ErrorCode,
    pub message: String,
    pub details: Option<Value>,
    pub retryable: bool,
}

pub type NextResult<T> = Result<T, BooferError>;

impl BooferError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), details: None, retryable: code.retryable() }
    }

    pub fn with(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn invalid(field: &str, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message).with(json!({ "field": field }))
    }

    pub fn not_found(what: &str, id: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("Unknown {what}: {id}")).with(json!({ "id": id }))
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "Stopped.")
    }
}

impl std::fmt::Display for BooferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", serde_json::to_value(self.code).unwrap_or_default().as_str().unwrap_or("E_INTERNAL"), self.message)
    }
}

impl From<rusqlite::Error> for BooferError {
    fn from(e: rusqlite::Error) -> Self {
        BooferError::new(ErrorCode::Storage, format!("Local database error: {e}"))
    }
}

impl From<serde_json::Error> for BooferError {
    fn from(e: serde_json::Error) -> Self {
        BooferError::new(ErrorCode::Storage, format!("Stored data could not be read: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_as_in_the_contract() {
        let e = BooferError::new(ErrorCode::ConnectorUnavailable, "Codex is not installed.");
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["code"], "E_CONNECTOR_UNAVAILABLE");
        assert_eq!(v["retryable"], true);
        assert!(v.get("details").unwrap().is_null());
        assert!(!BooferError::new(ErrorCode::DependencyCycle, "x").retryable);
    }
}
