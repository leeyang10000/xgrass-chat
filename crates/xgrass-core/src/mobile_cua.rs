//! Fixed Android control tools exposed under the existing `mcp__cua-driver__`
//! prefix so the CUA capability gates and worker classes keep working without
//! an external MCP driver process.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{json, Value};
use xgrass_harness::llm::{codes, AttachmentRef, ContentBlock, ToolSchema};
use xgrass_harness::tool::{DynamicTools, Tool, ToolContext, ToolOutcome};

use crate::cua::CuaRuntime;
use crate::mobile_control::{
    outcome_for_code, MobileActionRequest, MobileControlError, ANDROID_BRIDGE_VERSION,
};

pub const MOBILE_TOOL_NAMES: &[&str] = &[
    "mcp__cua-driver__list_apps",
    "mcp__cua-driver__launch_app",
    "mcp__cua-driver__get_window_state",
    "mcp__cua-driver__click",
    "mcp__cua-driver__type_text",
    "mcp__cua-driver__scroll",
    "mcp__cua-driver__swipe",
    "mcp__cua-driver__back",
    "mcp__cua-driver__home",
];

pub struct MobileCuaDynamic {
    pub runtime: Arc<CuaRuntime>,
    pub task_id: i64,
    pub supports_images: bool,
}

impl DynamicTools for MobileCuaDynamic {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        MOBILE_TOOL_NAMES
            .iter()
            .map(|name| {
                Arc::new(MobileCuaTool {
                    runtime: self.runtime.clone(),
                    task_id: self.task_id,
                    supports_images: self.supports_images,
                    name: (*name).to_string(),
                    op: name
                        .strip_prefix("mcp__cua-driver__")
                        .unwrap_or(name)
                        .to_string(),
                }) as Arc<dyn Tool>
            })
            .collect()
    }
}

struct MobileCuaTool {
    runtime: Arc<CuaRuntime>,
    task_id: i64,
    supports_images: bool,
    name: String,
    op: String,
}

impl MobileCuaTool {
    fn is_write(&self) -> bool {
        !matches!(self.op.as_str(), "list_apps" | "get_window_state")
    }

    fn capability_supported(
        &self,
        projection: &crate::mobile_control::MobileControlProjection,
    ) -> bool {
        let caps = projection.effective_capabilities();
        match self.op.as_str() {
            "list_apps" | "get_window_state" => caps.observe,
            "launch_app" => caps.launch_app,
            "click" => caps.click,
            "type_text" => caps.type_text,
            "scroll" => caps.scroll,
            "swipe" => caps.swipe,
            "back" | "home" => caps.back,
            _ => false,
        }
    }

    fn description(&self) -> &'static str {
        match self.op.as_str() {
            "list_apps" => "List the apps the phone holder allowed for this timed control session.",
            "launch_app" => "Launch one allowed app by its Android package name using its standard launcher entry.",
            "get_window_state" => "Read the current allowed phone window as a bounded accessibility tree. If the phone holder separately allowed on-device OCR and the tree has no text, read-only redacted OCR text entries (source=ocr, no element_token) may supplement it. Observe again after window changes, scrolling, rotation or writes. Pass include_screenshot=true only when needed and if the model can view images.",
            "click" => "Click one element from the freshest window snapshot using its element_token. The token is bound to the active grant, task, window and snapshot.",
            "type_text" => "Replace the text of one editable, non-password element from the freshest snapshot using element_token. Clipboard is never read or written.",
            "scroll" => "Scroll the allowed phone window or an element in a direction (up/down/left/right). Then observe the window again.",
            "swipe" => "Perform a bounded swipe inside the allowed phone window in a direction (up/down/left/right). Then observe the window again.",
            "back" => "Send Android back only from the currently allowed foreground window. Then observe the window again.",
            "home" => "Leave Xgrass and show the phone home screen. Use this when Xgrass is in front, then observe or launch_app. Do not ask the phone holder to switch screens.",
            _ => "Phone control action.",
        }
    }

    fn parameters(&self) -> Value {
        match self.op.as_str() {
            "list_apps" => json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            "launch_app" => json!({
                "type": "object",
                "properties": {
                    "package": { "type": "string", "description": "Allowed Android package name." }
                },
                "required": ["package"],
                "additionalProperties": false
            }),
            "get_window_state" => json!({
                "type": "object",
                "properties": {
                    "include_screenshot": {
                        "type": "boolean",
                        "description": "Request a bounded screenshot of the allowed window (API 34+, only if enabled on the phone)."
                    }
                },
                "additionalProperties": false
            }),
            "click" => json!({
                "type": "object",
                "properties": {
                    "element_token": { "type": "string" }
                },
                "required": ["element_token"],
                "additionalProperties": false
            }),
            "type_text" => json!({
                "type": "object",
                "properties": {
                    "element_token": { "type": "string" },
                    "text": { "type": "string" }
                },
                "required": ["element_token", "text"],
                "additionalProperties": false
            }),
            "scroll" | "swipe" => json!({
                "type": "object",
                "properties": {
                    "element_token": { "type": "string" },
                    "direction": {
                        "type": "string",
                        "enum": ["up", "down", "left", "right"]
                    }
                },
                "required": ["direction"],
                "additionalProperties": false
            }),
            "back" | "home" => json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            _ => json!({ "type": "object" }),
        }
    }

    fn allowed_keys(&self) -> &'static [&'static str] {
        match self.op.as_str() {
            "launch_app" => &["package"],
            "get_window_state" => &["include_screenshot"],
            "click" => &["element_token"],
            "type_text" => &["element_token", "text"],
            "scroll" | "swipe" => &["element_token", "direction"],
            _ => &[],
        }
    }
}

#[async_trait]
impl Tool for MobileCuaTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(self.name.clone(), self.description(), self.parameters())
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(projection) = self.runtime.mobile_projection() else {
            return ToolOutcome::failure(
                &self.name,
                "CONTROL_NOT_GRANTED",
                "Phone control is not available on this node.",
            );
        };
        if let Some(code) = projection.unavailable_code() {
            return ToolOutcome::failure(&self.name, code, projection.unavailable_message());
        }
        if !self.capability_supported(&projection) {
            return ToolOutcome::failure(
                &self.name,
                "BACKEND_UNAVAILABLE",
                "The selected phone control backend does not support this action.",
            );
        }
        let Some(mut object) = args.as_object().cloned() else {
            return ToolOutcome::failure(
                &self.name,
                codes::INVALID_TOOL_ARGUMENTS,
                "tool arguments must be a JSON object",
            );
        };
        for key in object.keys() {
            if !self.allowed_keys().contains(&key.as_str()) {
                return ToolOutcome::failure(
                    &self.name,
                    codes::INVALID_TOOL_ARGUMENTS,
                    format!("unexpected argument \"{key}\""),
                );
            }
        }
        if self.op == "list_apps" || self.op == "back" || self.op == "home" {
            object.clear();
        }
        if self.op == "get_window_state" {
            let requested = object
                .get("include_screenshot")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // The model must support images and the phone grant must allow
            // screenshots; Kotlin re-checks both authoritatively.
            let allowed = requested
                && self.supports_images
                && projection.allow_screenshot
                && projection.effective_capabilities().window_frame;
            object.insert("include_screenshot".into(), json!(allowed));
        }
        if self.op == "launch_app" {
            let Some(package) = object.get("package").and_then(Value::as_str) else {
                return ToolOutcome::failure(
                    &self.name,
                    codes::INVALID_TOOL_ARGUMENTS,
                    "launch_app requires package",
                );
            };
            if !projection.allows_package(package) {
                return ToolOutcome::failure(
                    &self.name,
                    "APP_NOT_ALLOWED",
                    "That app is not allowed by the phone holder's current control grant.",
                );
            }
        }
        let timeout_ms = if self.op == "get_window_state"
            && object.get("include_screenshot").and_then(Value::as_bool) == Some(true)
        {
            20_000
        } else {
            12_000
        };
        let request = MobileActionRequest {
            version: ANDROID_BRIDGE_VERSION,
            host_epoch: projection.host_epoch.clone(),
            grant_epoch: projection.grant_epoch,
            task_id: self.task_id,
            request_id: uuid::Uuid::new_v4().to_string(),
            op: self.op.clone(),
            args: Value::Object(object),
            timeout_ms,
            route: projection.effective_route().to_string(),
            surface_epoch: projection.surface_epoch,
            backend: projection.effective_backend().to_string(),
            backend_epoch: projection.backend_epoch,
            owner: projection.effective_owner().to_string(),
        };
        match self
            .runtime
            .mobile_request(request, ctx.cancel.clone(), timeout_ms)
            .await
        {
            Ok(response) => {
                let result = response.result;
                if !result.ok {
                    let code = result.code.as_deref().unwrap_or("TOOL_ERROR");
                    let message = result
                        .message
                        .as_deref()
                        .unwrap_or("phone control action failed");
                    return outcome_for_code(&self.name, code, message);
                }
                // Re-check the projection before exposing a successful result;
                // a revoke that raced the response drops the late result.
                if let Some(projection) = self.runtime.mobile_projection() {
                    if let Some(code) = projection.unavailable_code() {
                        return ToolOutcome::failure(
                            &self.name,
                            code,
                            projection.unavailable_message(),
                        );
                    }
                }
                let text = match &result.data {
                    Some(data) => serde_json::to_string(data).unwrap_or_else(|_| "{}".into()),
                    None => "{}".into(),
                };
                if let Some(image) = response.image.filter(|image| {
                    self.op == "get_window_state"
                        && self.supports_images
                        && !image.bytes.is_empty()
                        && image.bytes.len() <= 2_000_000
                }) {
                    let data = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
                    let block = ContentBlock::Image {
                        attachment: AttachmentRef {
                            id: format!("mobile-window-{}", uuid::Uuid::new_v4().simple()),
                            media_type: Some(image.media_type.clone()),
                            bytes: Some(image.bytes.len() as u64),
                            path: None,
                            width: image.width,
                            height: image.height,
                            data: Some(data),
                            extra: Default::default(),
                        },
                        offloaded: None,
                    };
                    ToolOutcome::blocks(vec![ContentBlock::text(text), block])
                } else {
                    ToolOutcome::success(text)
                }
            }
            Err(error) => map_error(&self.name, error, self.is_write()),
        }
    }
}

fn map_error(name: &str, error: MobileControlError, is_write: bool) -> ToolOutcome {
    if error.code == "ACTION_TIMEOUT" && is_write {
        return ToolOutcome::failure(
            name,
            "ACTION_TIMEOUT",
            "The phone action timed out; its result is unknown. Observe the window before deciding whether anything changed and do not replay the write blindly.",
        );
    }
    outcome_for_code(name, &error.code, &error.message)
}
