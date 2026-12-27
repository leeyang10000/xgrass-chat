//! Structured errors shared by the app manager, the gateway handlers and the
//! shells. Every failure carries a stable machine code plus a readable message
//! so Axum and Tauri never drift in wording or status mapping.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Stable error codes. Callers branch on these, not on message text.
pub mod codes {
    pub const INVALID_MANIFEST: &str = "invalid_manifest";
    pub const INVALID_ID: &str = "invalid_id";
    pub const INVALID_CHANNEL: &str = "invalid_channel";
    pub const PATH_ESCAPE: &str = "path_escape";
    pub const NOT_FOUND: &str = "not_found";
    pub const ALREADY_EXISTS: &str = "already_exists";
    pub const TASK_REQUIRED: &str = "task_required";
    pub const INVALID_ZIP: &str = "invalid_zip";
    pub const ZIP_SLIP: &str = "zip_slip";
    pub const SERVICE_FAILED: &str = "service_failed";
    pub const WAIT_TIMEOUT: &str = "wait_timeout";
    pub const DEPENDENCY_CYCLE: &str = "dependency_cycle";
    pub const DUPLICATE_SERVICE: &str = "duplicate_service";
    pub const PORT_CONFLICT: &str = "port_conflict";
    pub const INVALID_ARGUMENTS: &str = "invalid_arguments";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const PAYLOAD_TOO_LARGE: &str = "payload_too_large";
    pub const APP_STOPPED: &str = "app_stopped";
    pub const UNKNOWN_APP: &str = "unknown_app";
    pub const BUILTIN_APP: &str = "builtin_app";
    pub const IO: &str = "io";
    pub const GATEWAY: &str = "gateway";
    pub const CONFLICT: &str = "conflict";
    pub const INVALID_INPUT: &str = "invalid_input";
    pub const VALIDATION: &str = "validation";
    pub const EXTRACT_FAILED: &str = "extract_failed";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const CONFIRM_REQUIRED: &str = "confirm_required";
    pub const TAB_NOT_FOUND: &str = "tab_not_found";
    pub const STALE_REF: &str = "stale_ref";
    pub const STALE_SUBSCRIPTION: &str = "stale_subscription";
    pub const USER_DENIED: &str = "user_denied";
    pub const USER_CONTROLLING: &str = "user_controlling";
    pub const BROWSER_NOT_INSTALLED: &str = "browser_not_installed";
    pub const BROWSER_START_TIMEOUT: &str = "browser_start_timeout";
    pub const BROWSER_BUSY: &str = "browser_busy";
    pub const BROWSER_EXITED: &str = "browser_exited";
    pub const BROWSER_PROFILE_INCOMPATIBLE: &str = "browser_profile_incompatible";
    pub const BROWSER_RESTART_REQUIRED: &str = "browser_restart_required";
}

/// One structured failure with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppError {
    pub code: String,
    pub message: String,
}

impl AppError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn invalid_manifest(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_MANIFEST, message)
    }

    pub fn io(context: impl fmt::Display, error: impl fmt::Display) -> Self {
        Self::new(codes::IO, format!("{context}: {error}"))
    }

    pub fn not_found(key: impl fmt::Display) -> Self {
        Self::new(codes::NOT_FOUND, format!("app {key} is not installed"))
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self::new(codes::IO, error.to_string())
    }
}

impl From<zip::result::ZipError> for AppError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::new(codes::INVALID_ZIP, error.to_string())
    }
}
