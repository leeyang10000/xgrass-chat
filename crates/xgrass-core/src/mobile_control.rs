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

pub const BACKEND_ACCESSIBILITY: &str = "accessibility";
pub const BACKEND_SHIZUKU: &str = "shizuku";
pub const BACKEND_WIRELESS_ADB: &str = "wireless_adb";
pub const ROUTE_MAIN: &str = "main";
pub const ROUTE_BACKGROUND: &str = "background";
pub const OWNER_WORKER: &str = "worker";
pub const OWNER_LIVE: &str = "live";
pub const SCOPE_SELECTED: &str = "selected";
pub const SCOPE_SYSTEM: &str = "system";
pub const ALL_PACKAGES_TOKEN: &str = "*";

/// Xgrass itself is never controllable. System UI is eligible under a system
/// grant or when explicitly allowlisted.
pub fn eligible_mobile_package(package: &str) -> bool {
    let pkg = package.trim();
    if pkg.is_empty() || pkg == ALL_PACKAGES_TOKEN {
        return false;
    }
    if pkg == "com.xgrass.chat" || pkg.starts_with("com.android.internal") {
        return false;
    }
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MobileControlCapabilities {
    #[serde(default)]
    pub observe: bool,
    #[serde(default)]
    pub launch_app: bool,
    #[serde(default)]
    pub click: bool,
    #[serde(default)]
    pub type_text: bool,
    #[serde(default)]
    pub scroll: bool,
    #[serde(default)]
    pub swipe: bool,
    #[serde(default)]
    pub back: bool,
    #[serde(default)]
    pub window_frame: bool,
    #[serde(default)]
    pub local_ocr: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MobileControlProjection {
    /// Off / NeedsAccessibility / NeedsBackend / ReadyToGrant / Active / Paused / Expired.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub grant_epoch: u64,
    #[serde(default)]
    pub host_epoch: String,
    #[serde(default)]
    pub packages: Vec<String>,
    /// `selected` allowlist, or `system` for every eligible package.
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub allow_screenshot: bool,
    #[serde(default)]
    pub accessibility_bound: bool,
    #[serde(default)]
    pub remaining_ms: Option<u64>,
    #[serde(default)]
    pub unlimited: bool,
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
    /// Executing backend: accessibility | shizuku | wireless_adb. Old
    /// projections omitting it only ever mean accessibility.
    #[serde(default)]
    pub backend: String,
    /// Execution channel instance epoch. Old projections omit it (0).
    #[serde(default)]
    pub backend_epoch: u64,
    /// Whether the selected backend is currently ready to observe/act.
    #[serde(default)]
    pub ready: bool,
    /// Who owns the task lease: worker | live. Old projections mean worker.
    #[serde(default)]
    pub owner: String,
    /// Backend-reported bounded capabilities. `None` keeps legacy behavior
    /// for old bridge messages that never carried capabilities.
    #[serde(default)]
    pub capabilities: Option<MobileControlCapabilities>,
}

impl MobileControlProjection {
    pub fn active(&self) -> bool {
        self.state == "Active"
    }

    pub fn effective_route(&self) -> &str {
        let route = self.route.trim();
        if route.is_empty() {
            ROUTE_MAIN
        } else {
            route
        }
    }

    pub fn effective_backend(&self) -> &str {
        let backend = self.backend.trim();
        if backend.is_empty() {
            BACKEND_ACCESSIBILITY
        } else {
            backend
        }
    }

    pub fn effective_owner(&self) -> &str {
        let owner = self.owner.trim();
        if owner.is_empty() {
            OWNER_WORKER
        } else {
            owner
        }
    }

    pub fn effective_scope(&self) -> &str {
        let scope = self.scope.trim();
        if scope.is_empty() {
            SCOPE_SELECTED
        } else {
            scope
        }
    }

    pub fn allows_all_eligible(&self) -> bool {
        self.effective_scope() == SCOPE_SYSTEM
            || self
                .packages
                .iter()
                .any(|package| package.trim() == ALL_PACKAGES_TOKEN)
    }

    pub fn allows_package(&self, package: &str) -> bool {
        if !eligible_mobile_package(package) {
            return false;
        }
        if self.allows_all_eligible() {
            return true;
        }
        self.packages.iter().any(|item| item == package)
    }

    /// Old messages (no backend/owner/backendEpoch) are legacy accessibility
    /// worker grants and may never borrow privileged backends or Live ownership.
    pub fn legacy_shape(&self) -> bool {
        self.backend.trim().is_empty() && self.owner.trim().is_empty() && self.backend_epoch == 0
    }

    pub fn backend_valid(&self) -> bool {
        matches!(
            self.effective_backend(),
            BACKEND_ACCESSIBILITY | BACKEND_SHIZUKU | BACKEND_WIRELESS_ADB
        )
    }

    pub fn owner_valid(&self) -> bool {
        matches!(self.effective_owner(), OWNER_WORKER | OWNER_LIVE)
    }

    /// Legacy projections fall back to real accessibility binding; new
    /// projections require the explicit `ready` flag for the selected backend.
    pub fn effective_ready(&self) -> bool {
        if self.legacy_shape() {
            return self.accessibility_bound;
        }
        self.ready
    }

    /// Capabilities used for tool availability. Old messages without the
    /// object keep legacy accessibility semantics.
    pub fn effective_capabilities(&self) -> MobileControlCapabilities {
        self.capabilities.clone().unwrap_or_else(|| {
            if self.effective_backend() == BACKEND_ACCESSIBILITY {
                MobileControlCapabilities {
                    observe: true,
                    launch_app: true,
                    click: true,
                    type_text: true,
                    scroll: true,
                    swipe: true,
                    back: true,
                    window_frame: self.allow_screenshot,
                    local_ocr: self.allow_local_ocr,
                }
            } else {
                MobileControlCapabilities::default()
            }
        })
    }

    pub fn expired_without_revoke(&self) -> bool {
        self.state == "Paused" || self.state == "Expired"
    }

    /// Structured refusal code when control cannot be used right now.
    pub fn unavailable_code(&self) -> Option<&'static str> {
        if !self.active() {
            return Some(match self.state.as_str() {
                "Expired" => "CONTROL_EXPIRED",
                "Paused" => "CONTROL_PAUSED",
                "NeedsAccessibility" => "ACCESSIBILITY_UNAVAILABLE",
                "NeedsBackend" => "BACKEND_UNAVAILABLE",
                "ReadyToGrant" | "Off" | "" => "CONTROL_NOT_GRANTED",
                _ => "CONTROL_NOT_GRANTED",
            });
        }
        if !self.backend_valid() || !self.owner_valid() {
            return Some("BACKEND_UNAVAILABLE");
        }
        if !self.effective_ready() {
            return Some("BACKEND_UNAVAILABLE");
        }
        None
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
            "Expired" => "The phone control grant expired. If a voice call is open, it will re-grant automatically; otherwise ask the phone holder to grant a new timed control session in 手机控制."
                .into(),
            "NeedsAccessibility" => "The phone accessibility service is not enabled. Ask the phone holder to enable Xgrass accessibility in system settings. A voice call grants unlimited control automatically after that; otherwise grant a timed session in 手机控制."
                .into(),
            "NeedsBackend" => "The selected phone control backend is not ready. Ask the phone holder to reconnect it. A voice call retries automatically; otherwise grant a new timed session in 手机控制."
                .into(),
            "Paused" => "Phone control is paused. Ask the phone holder to resume. A voice call retries automatically; otherwise grant a new timed session in 手机控制."
                .into(),
            _ if self.active() && !self.effective_ready() => {
                "The selected phone control backend is not ready. Ask the phone holder to reconnect it."
                    .into()
            }
            _ => "Phone control is not granted. If a voice call is open, enable accessibility and notifications on the call screen. Otherwise open 本机节点 → 手机控制, choose allowed apps and start a timed control session."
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
    /// Trusted backend/owner/backend-epoch fields. Old requests omit them and
    /// are only accepted for a legacy accessibility worker main-screen grant.
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub backend_epoch: u64,
    #[serde(default)]
    pub owner: String,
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
        | "ROUTE_UNAVAILABLE"
        | "BACKEND_UNAVAILABLE"
        | "BACKEND_MISMATCH"
        | "OWNER_MISMATCH" => ToolOutcome::failure(tool_name, upper, message),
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
        p.state = "NeedsBackend".into();
        assert_eq!(p.unavailable_code(), Some("BACKEND_UNAVAILABLE"));
        p.state = "Expired".into();
        assert_eq!(p.unavailable_code(), Some("CONTROL_EXPIRED"));
        p.state = "Active".into();
        // Legacy Active projection requires the real accessibility binding.
        assert_eq!(p.unavailable_code(), Some("BACKEND_UNAVAILABLE"));
        p.accessibility_bound = true;
        assert_eq!(p.unavailable_code(), None);
        // Explicit new backends require explicit readiness even if accessibility
        // happens to be bound.
        p.backend = BACKEND_SHIZUKU.into();
        p.backend_epoch = 1;
        p.ready = false;
        assert_eq!(p.unavailable_code(), Some("BACKEND_UNAVAILABLE"));
        assert_eq!(p.effective_backend(), BACKEND_SHIZUKU);
        assert_eq!(p.effective_owner(), OWNER_WORKER);
        p.ready = true;
        assert_eq!(p.unavailable_code(), None);
        p.owner = OWNER_LIVE.into();
        assert_eq!(p.effective_owner(), OWNER_LIVE);
        p.owner = "bogus".into();
        assert_eq!(p.unavailable_code(), Some("BACKEND_UNAVAILABLE"));
        p.owner = OWNER_WORKER.into();
        p.state = "Paused".into();
        assert_eq!(p.unavailable_code(), Some("CONTROL_PAUSED"));
        assert!(p.expired_without_revoke());
    }

    #[test]
    fn old_projection_and_requests_default_to_main_route() {
        let projection: MobileControlProjection = serde_json::from_str(
            r#"{"state":"Active","hostEpoch":"h","grantEpoch":1,"accessibilityBound":true}"#,
        )
        .unwrap();
        assert_eq!(projection.effective_route(), "main");
        assert_eq!(projection.effective_backend(), BACKEND_ACCESSIBILITY);
        assert_eq!(projection.effective_owner(), OWNER_WORKER);
        assert!(projection.legacy_shape());
        assert_eq!(projection.backend_epoch, 0);
        assert!(!projection.ready);
        assert_eq!(projection.surface_epoch, 0);
        assert!(!projection.allow_local_ocr);
        assert_eq!(projection.unavailable_code(), None);
        assert!(projection.effective_capabilities().type_text);
        let request: MobileActionRequest = serde_json::from_str(
            r#"{"version":1,"hostEpoch":"h","grantEpoch":1,"taskId":1,"requestId":"r","op":"list_apps","args":{},"timeoutMs":1000}"#,
        )
        .unwrap();
        assert_eq!(request.route, "main");
        assert_eq!(request.surface_epoch, 0);
        assert!(request.backend.is_empty());
        assert!(request.owner.is_empty());
        assert_eq!(request.backend_epoch, 0);
    }

    #[test]
    fn explicit_route_and_ocr_fields_round_trip() {
        let projection = MobileControlProjection {
            state: "Active".into(),
            route: "background".into(),
            surface_epoch: 3,
            allow_local_ocr: true,
            backend: BACKEND_WIRELESS_ADB.into(),
            backend_epoch: 2,
            ready: true,
            owner: OWNER_LIVE.into(),
            capabilities: Some(MobileControlCapabilities {
                observe: true,
                type_text: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let value = serde_json::to_value(&projection).unwrap();
        assert_eq!(value["route"], "background");
        assert_eq!(value["surfaceEpoch"], 3);
        assert_eq!(value["allowLocalOcr"], true);
        assert_eq!(value["backend"], "wireless_adb");
        assert_eq!(value["backendEpoch"], 2);
        assert_eq!(value["ready"], true);
        assert_eq!(value["owner"], "live");
        assert_eq!(value["capabilities"]["observe"], true);
        assert_eq!(value["capabilities"]["typeText"], true);
        assert_eq!(value["capabilities"]["click"], false);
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
            backend: BACKEND_WIRELESS_ADB.into(),
            backend_epoch: 2,
            owner: OWNER_LIVE.into(),
        };
        let raw = serde_json::to_string(&request).unwrap();
        assert!(raw.contains("\"route\":\"background\""));
        assert!(raw.contains("\"surfaceEpoch\":3"));
        assert!(raw.contains("\"backend\":\"wireless_adb\""));
        assert!(raw.contains("\"backendEpoch\":2"));
        assert!(raw.contains("\"owner\":\"live\""));
    }

    #[test]
    fn legacy_projection_capabilities_keep_accessibility_semantics() {
        let legacy: MobileControlProjection = serde_json::from_str(
            r#"{"state":"Active","accessibilityBound":true,"allowScreenshot":true,"allowLocalOcr":true}"#,
        )
        .unwrap();
        let caps = legacy.effective_capabilities();
        assert!(caps.observe && caps.click && caps.type_text && caps.scroll && caps.back);
        assert!(caps.window_frame && caps.local_ocr);
        // A new non-accessibility backend without capabilities is conservative.
        let mut shizuku = legacy.clone();
        shizuku.backend = BACKEND_SHIZUKU.into();
        shizuku.backend_epoch = 1;
        shizuku.ready = true;
        assert_eq!(
            shizuku.effective_capabilities(),
            MobileControlCapabilities::default()
        );
    }

    #[test]
    fn system_scope_allows_every_eligible_package() {
        let mut p = MobileControlProjection {
            state: "Active".into(),
            scope: SCOPE_SYSTEM.into(),
            packages: vec![ALL_PACKAGES_TOKEN.into()],
            accessibility_bound: true,
            ready: true,
            ..Default::default()
        };
        assert!(p.allows_all_eligible());
        assert!(p.allows_package("com.android.settings"));
        assert!(p.allows_package("com.example.notes"));
        assert!(!p.allows_package("com.xgrass.chat"));
        p.scope = SCOPE_SELECTED.into();
        p.packages = vec!["com.example.notes".into()];
        assert!(!p.allows_all_eligible());
        assert!(p.allows_package("com.example.notes"));
        assert!(!p.allows_package("com.android.settings"));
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
            "live_write.json",
            "backend_unavailable.json",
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
        let live_raw = std::fs::read_to_string(dir.join("live_projection.json")).unwrap();
        let live_value: Value = serde_json::from_str(&live_raw).unwrap();
        let projection: MobileControlProjection =
            serde_json::from_value(live_value["projection"].clone()).unwrap();
        assert_eq!(projection.effective_backend(), BACKEND_SHIZUKU);
        assert_eq!(projection.effective_owner(), OWNER_LIVE);
        assert_eq!(projection.backend_epoch, 4);
        assert!(projection.ready);
        assert!(!projection.accessibility_bound);
        assert_eq!(projection.unavailable_code(), None);
        assert!(projection.effective_capabilities().type_text);
        let live_write_raw = std::fs::read_to_string(dir.join("live_write.json")).unwrap();
        let live_write: Value = serde_json::from_str(&live_write_raw).unwrap();
        let request: MobileActionRequest =
            serde_json::from_value(live_write["request"].clone()).unwrap();
        assert_eq!(request.backend, BACKEND_SHIZUKU);
        assert_eq!(request.owner, OWNER_LIVE);
        assert_eq!(request.backend_epoch, 4);
        let legacy_raw = std::fs::read_to_string(dir.join("success.json")).unwrap();
        let legacy: Value = serde_json::from_str(&legacy_raw).unwrap();
        let legacy_request: MobileActionRequest =
            serde_json::from_value(legacy["request"].clone()).unwrap();
        assert!(legacy_request.backend.is_empty());
        assert!(legacy_request.owner.is_empty());
        assert_eq!(legacy_request.backend_epoch, 0);
    }
}
