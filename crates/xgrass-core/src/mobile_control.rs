//! Cross-language mobile control boundary shared by the Android accessibility
//! executor and the Rust CUA tool pipeline.
//!
//! The phone (Kotlin) is the only authority that can create or extend a grant.
//! Rust keeps a read-only projection for tool availability / prompt wording and
//! sends versioned action requests that Kotlin validates again before touching
//! the accessibility tree.

use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use xgrass_harness::tool::ToolOutcome;

pub const ANDROID_BRIDGE_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MobileControlProjection {
    /// Off / NeedsAccessibility / ReadyToGrant / Active / Paused / Expired.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub grant_epoch: u64,
    #[serde(default)]
    pub host_epoch: String,
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub allow_screenshot: bool,
    #[serde(default)]
    pub accessibility_bound: bool,
    #[serde(default)]
    pub remaining_ms: Option<u64>,
    #[serde(default)]
    pub reason: Option<String>,
    /// `main` (default for old projections) or `background`.
    #[serde(default)]
    pub route: String,
    /// Screen/surface instance epoch bound by the phone holder's grant.
    #[serde(default)]
    pub surface_epoch: u64,
    /// Whether on-device OCR is separately allowed for this grant.
    #[serde(default)]
    pub allow_local_ocr: bool,
}

impl MobileControlProjection {
    pub fn active(&self) -> bool {
        self.state == "Active"
    }

    pub fn effective_route(&self) -> &str {
        let route = self.route.trim();
        if route.is_empty() {
            "main"
        } else {
            route
        }
    }

    pub fn expired_without_revoke(&self) -> bool {
        self.state == "Paused" || self.state == "Expired"
    }

    /// Structured refusal code when control cannot be used right now.
    pub fn unavailable_code(&self) -> Option<&'static str> {
        if self.active() {
            return None;
        }
        Some(match self.state.as_str() {
            "Expired" => "CONTROL_EXPIRED",
            "Paused" => "CONTROL_PAUSED",
            "NeedsAccessibility" => "ACCESSIBILITY_UNAVAILABLE",
            "ReadyToGrant" | "Off" | "" => "CONTROL_NOT_GRANTED",
            _ => "CONTROL_NOT_GRANTED",
        })
    }

    pub fn unavailable_message(&self) -> String {
        if let Some(reason) = self
            .reason
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            return reason.to_string();
        }
        match self.state.as_str() {
            "Expired" => "The phone control grant expired. Ask the phone holder to grant a new timed control session in 手机控制."
                .into(),
            "NeedsAccessibility" => "The phone accessibility service is not enabled. Ask the phone holder to enable Xgrass accessibility in system settings and grant a timed control session."
                .into(),
            "Paused" => "Phone control is paused. Ask the phone holder to resume or grant a new timed control session."
                .into(),
            _ => "Phone control is not granted. Ask the phone holder to open 本机节点 → 手机控制, choose allowed apps and start a timed control session."
                .into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileActionRequest {
    pub version: u32,
    pub host_epoch: String,
    pub grant_epoch: u64,
    pub task_id: i64,
    pub request_id: String,
    pub op: String,
    pub args: Value,
    pub timeout_ms: u64,
    /// Trusted route and screen epoch carried outside model-controlled `args`.
    /// Old bridge requests omit them and default to `main` / `0`.
    #[serde(default = "default_mobile_route")]
    pub route: String,
    #[serde(default)]
    pub surface_epoch: u64,
}

fn default_mobile_route() -> String {
    "main".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MobileActionResult {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct MobileImage {
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct MobileActionResponse {
    pub result: MobileActionResult,
    pub image: Option<MobileImage>,
}

#[derive(Clone, Debug)]
pub struct MobileControlError {
    pub code: String,
    pub message: String,
}

impl MobileControlError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[async_trait]
pub trait MobileControlBackend: Send + Sync {
    /// Current read-only projection pushed by the authoritative Kotlin holder.
    fn projection(&self) -> MobileControlProjection;

    /// Send one versioned action request. The implementation must resolve
    /// exactly once (result, error, timeout or cancellation).
    async fn request(
        &self,
        request: MobileActionRequest,
        cancel: Option<CancellationToken>,
    ) -> Result<MobileActionResponse, MobileControlError>;

    /// Release per-task snapshots/leases on the phone without ending the
    /// timed grant.
    fn release_task(&self, host_epoch: &str, grant_epoch: u64, task_id: i64);

    /// Tell the phone to settle one pending request as cancelled even if the
    /// Rust caller's future was dropped by a timeout. Default no-op for fake
    /// backends.
    fn cancel_request(&self, _host_epoch: &str, _request_id: &str) {}

    /// Explicit revocation ends the whole phone grant.
    fn revoke(&self);

    /// Service/node shutdown: reject actions and drop pending requests.
    fn shutdown(&self);
}

static MOBILE_BACKEND: OnceLock<Mutex<Option<Arc<dyn MobileControlBackend>>>> = OnceLock::new();

fn backend_slot() -> &'static Mutex<Option<Arc<dyn MobileControlBackend>>> {
    MOBILE_BACKEND.get_or_init(|| Mutex::new(None))
}

pub fn register_mobile_backend(backend: Arc<dyn MobileControlBackend>) {
    if let Ok(mut slot) = backend_slot().lock() {
        *slot = Some(backend);
    }
}

pub fn mobile_backend() -> Option<Arc<dyn MobileControlBackend>> {
    backend_slot().lock().ok().and_then(|slot| slot.clone())
}

pub fn clear_mobile_backend() {
    if let Ok(mut slot) = backend_slot().lock() {
        *slot = None;
    }
}

/// Map a phone-side error code onto the structured `ToolOutcome`.
pub fn outcome_for_code(tool_name: &str, code: &str, message: &str) -> ToolOutcome {
    let upper = code.trim().to_ascii_uppercase();
    match upper.as_str() {
        "CONTROL_NOT_GRANTED"
        | "CONTROL_EXPIRED"
        | "CONTROL_PAUSED"
        | "ACCESSIBILITY_UNAVAILABLE"
        | "APP_NOT_ALLOWED"
        | "WINDOW_CHANGED"
        | "STALE_ELEMENT"
        | "SENSITIVE_UI"
        | "USER_ACTION_REQUIRED"
        | "CONTROL_BUSY"
        | "ACTION_TIMEOUT"
        | "CANCELLED"
        | "ROUTE_MISMATCH"
        | "SURFACE_CHANGED"
        | "ROUTE_UNAVAILABLE" => ToolOutcome::failure(tool_name, upper, message),
        _ => ToolOutcome::failure(tool_name, "TOOL_ERROR", message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_projection_codes_are_structured() {
        let mut p = MobileControlProjection::default();
        assert_eq!(p.unavailable_code(), Some("CONTROL_NOT_GRANTED"));
        p.state = "NeedsAccessibility".into();
        assert_eq!(p.unavailable_code(), Some("ACCESSIBILITY_UNAVAILABLE"));
        p.state = "Expired".into();
        assert_eq!(p.unavailable_code(), Some("CONTROL_EXPIRED"));
        p.state = "Active".into();
        assert_eq!(p.unavailable_code(), None);
        p.state = "Paused".into();
        assert_eq!(p.unavailable_code(), Some("CONTROL_PAUSED"));
        assert!(p.expired_without_revoke());
    }

    #[test]
    fn old_projection_and_requests_default_to_main_route() {
        let projection: MobileControlProjection =
            serde_json::from_str(r#"{"state":"Active","hostEpoch":"h","grantEpoch":1}"#).unwrap();
        assert_eq!(projection.effective_route(), "main");
        assert_eq!(projection.surface_epoch, 0);
        assert!(!projection.allow_local_ocr);
        let request: MobileActionRequest = serde_json::from_str(
            r#"{"version":1,"hostEpoch":"h","grantEpoch":1,"taskId":1,"requestId":"r","op":"list_apps","args":{},"timeoutMs":1000}"#,
        )
        .unwrap();
        assert_eq!(request.route, "main");
        assert_eq!(request.surface_epoch, 0);
    }

    #[test]
    fn explicit_route_and_ocr_fields_round_trip() {
        let projection = MobileControlProjection {
            state: "Active".into(),
            route: "background".into(),
            surface_epoch: 3,
            allow_local_ocr: true,
            ..Default::default()
        };
        let value = serde_json::to_value(&projection).unwrap();
        assert_eq!(value["route"], "background");
        assert_eq!(value["surfaceEpoch"], 3);
        assert_eq!(value["allowLocalOcr"], true);
        let request = MobileActionRequest {
            version: 1,
            host_epoch: "h".into(),
            grant_epoch: 2,
            task_id: 9,
            request_id: "r".into(),
            op: "get_window_state".into(),
            args: serde_json::json!({}),
            timeout_ms: 1000,
            route: "background".into(),
            surface_epoch: 3,
        };
        let raw = serde_json::to_string(&request).unwrap();
        assert!(raw.contains("\"route\":\"background\""));
        assert!(raw.contains("\"surfaceEpoch\":3"));
    }

    #[test]
    fn outcome_maps_known_and_unknown_codes() {
        let out = outcome_for_code("mcp__cua-driver__click", "stale_element", "stale");
        assert!(out.is_error);
        assert_eq!(out.error.unwrap().code, "STALE_ELEMENT");
        let out = outcome_for_code("mcp__cua-driver__click", "weird", "x");
        assert_eq!(out.error.unwrap().code, "TOOL_ERROR");
    }

    #[test]
    fn contract_fixtures_deserialize() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/android-bridge/v1");
        for name in [
            "success.json",
            "expired.json",
            "window_changed.json",
            "task_cancelled.json",
        ] {
            let raw = std::fs::read_to_string(dir.join(name))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let value: Value = serde_json::from_str(&raw).unwrap();
            let request: MobileActionRequest =
                serde_json::from_value(value["request"].clone()).unwrap();
            assert_eq!(request.version, ANDROID_BRIDGE_VERSION, "{name}");
            let result: MobileActionResult =
                serde_json::from_value(value["result"].clone()).unwrap();
            assert_eq!(result.version, ANDROID_BRIDGE_VERSION, "{name}");
            assert_eq!(result.request_id, request.request_id, "{name}");
        }
    }
}
