//! Independent MCP client for the built-in DeepSeek CUA `cua-mcp` runtime.
//!
//! Ordinary configured MCP servers keep using [`crate::mcp::McpManager`].
//! Built-in desktop CUA needs form elicitation for per-request consent and one
//! stateful connection per worker task, so it connects through this small
//! client while reusing the hidden stdio process lifecycle.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientInfo, ElicitRequestParams,
    ElicitResult, ElicitationAction, ElicitationCapability, FormElicitationCapability,
    Implementation,
};
use rmcp::service::{MaybeSendFuture, Peer, RequestContext, RoleClient, RunningService};
use rmcp::{ClientHandler, ServiceError, ServiceExt};
use serde_json::{json, Map, Value};

use crate::llm::{AttachmentRef, ContentBlock, ToolSchema};
use crate::mcp::spawn_stdio;

pub const CUA_TOOL_REFERENCE: &str = "cua_get_api_reference";
pub const CUA_TOOL_RUN_CODE: &str = "cua_run_code";
pub const CUA_TOOL_RESET: &str = "cua_reset";
pub const CUA_TOOL_NAMES: [&str; 3] = [CUA_TOOL_REFERENCE, CUA_TOOL_RUN_CODE, CUA_TOOL_RESET];

/// Structured consent metadata attached by the xgrass runtime patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CuaConsentMetadata {
    pub kind: String,
    pub request_id: Option<String>,
    pub app_id: Option<String>,
    pub display_name: Option<String>,
    pub options: Vec<String>,
    pub approve: Option<String>,
    pub reject: Option<String>,
    pub remember_approve: Option<String>,
    pub remember_reject: Option<String>,
    pub rememberable: bool,
}

#[derive(Clone, Debug)]
pub struct CuaConsentRequest {
    pub message: String,
    pub metadata: CuaConsentMetadata,
    pub raw_schema: Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CuaConsentOutcome {
    AllowOnce,
    AllowAlways,
    Deny,
    Cancel,
}

pub type CuaConsentFuture =
    Pin<Box<dyn Future<Output = CuaConsentOutcome> + Send + 'static>>;
pub type CuaConsentHandler =
    Arc<dyn Fn(CuaConsentRequest) -> CuaConsentFuture + Send + Sync>;

#[derive(Clone)]
struct CuaClientHandler {
    consent: CuaConsentHandler,
}

impl ClientHandler for CuaClientHandler {
    fn get_info(&self) -> ClientInfo {
        let mut elicitation = ElicitationCapability::default();
        elicitation.form = Some(FormElicitationCapability::default());
        let mut capabilities = ClientCapabilities::default();
        capabilities.elicitation = Some(elicitation);
        let mut info = ClientInfo::default();
        info.capabilities = capabilities;
        info.client_info = Implementation::new("xgrass-cua-client", env!("CARGO_PKG_VERSION"));
        info
    }

    fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> impl Future<Output = Result<ElicitResult, rmcp::model::ErrorData>> + MaybeSendFuture + '_
    {
        let handler = self.consent.clone();
        async move {
            let ElicitRequestParams::FormElicitationParams {
                message,
                requested_schema,
                ..
            } = request
            else {
                return Ok(ElicitResult::new(ElicitationAction::Decline));
            };
            let raw_schema = serde_json::to_value(&requested_schema).unwrap_or(Value::Null);
            let metadata = parse_consent_metadata(&raw_schema);
            let outcome = handler(CuaConsentRequest {
                message,
                metadata: metadata.clone(),
                raw_schema,
            })
            .await;
            Ok(elicit_result_for(outcome, &metadata))
        }
    }
}

fn parse_consent_metadata(schema: &Value) -> CuaConsentMetadata {
    let raw = schema
        .get("properties")
        .and_then(|properties| properties.get("xgrass"))
        .and_then(|entry| entry.get("title"))
        .and_then(Value::as_str)
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let Some(raw) = raw else {
        return CuaConsentMetadata::default();
    };
    let text = |key: &str| {
        raw.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let options = raw
        .get("options")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    CuaConsentMetadata {
        kind: text("kind").unwrap_or_default(),
        request_id: text("requestId"),
        app_id: text("appId"),
        display_name: text("displayName"),
        options,
        approve: text("approve"),
        reject: text("reject"),
        remember_approve: text("rememberApprove"),
        remember_reject: text("rememberReject"),
        rememberable: raw
            .get("rememberable")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn label_or_none(labels: &[String], candidate: Option<&str>) -> Option<String> {
    let candidate = candidate?;
    labels
        .iter()
        .find(|label| label.as_str() == candidate)
        .cloned()
}

fn elicit_result_for(outcome: CuaConsentOutcome, metadata: &CuaConsentMetadata) -> ElicitResult {
    let labels = &metadata.options;
    let accept = |label: String| {
        ElicitResult::new(ElicitationAction::Accept)
            .with_content(json!({ "decision": label }))
    };
    match outcome {
        CuaConsentOutcome::AllowAlways => {
            if let Some(label) = label_or_none(labels, metadata.remember_approve.as_deref())
                .or_else(|| label_or_none(labels, metadata.approve.as_deref()))
            {
                accept(label)
            } else {
                ElicitResult::new(ElicitationAction::Cancel)
            }
        }
        CuaConsentOutcome::AllowOnce => {
            if let Some(label) = label_or_none(labels, metadata.approve.as_deref())
                .or_else(|| labels.first().cloned())
            {
                accept(label)
            } else {
                ElicitResult::new(ElicitationAction::Cancel)
            }
        }
        CuaConsentOutcome::Deny => {
            if let Some(label) = label_or_none(labels, metadata.reject.as_deref()) {
                accept(label)
            } else {
                ElicitResult::new(ElicitationAction::Decline)
            }
        }
        CuaConsentOutcome::Cancel => ElicitResult::new(ElicitationAction::Cancel),
    }
}

/// Process environment allowlist for the CUA runtime and its programs. The
/// model-controlled program runs in this process tree, so host management
/// tokens, provider API keys and unrelated Xgrass/DSH variables are removed.
fn sanitized_env(
    extra: BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeSet<String>) {
    let allowed: &[&str] = &[
        "PATH",
        "PATHEXT",
        "PATH_EXT",
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "TMPDIR",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "COMMONPROGRAMFILES",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "PROCESSOR_IDENTIFIER",
        "OS",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "DBUS_SESSION_BUS_ADDRESS",
    ];
    let mut remove = BTreeSet::new();
    for key in std::env::vars_os().filter_map(|(key, _)| key.into_string().ok()) {
        let upper = key.to_ascii_uppercase();
        let keep = allowed.iter().any(|name| upper == *name);
        if !keep {
            remove.insert(key);
        }
    }
    let mut env = extra;
    // Never let a caller-supplied override reintroduce a removed name.
    for key in env.keys() {
        remove.remove(key);
    }
    env.entry("XGRASS_USE_SYSTEM_ENV".into()).or_default();
    env.remove("XGRASS_USE_SYSTEM_ENV");
    (env, remove)
}

pub struct CuaClient {
    service: tokio::sync::Mutex<Option<RunningService<RoleClient, CuaClientHandler>>>,
    peer: Peer<RoleClient>,
}

impl CuaClient {
    pub async fn connect(
        node: &str,
        launcher: &std::path::Path,
        home: &std::path::Path,
        workspace: &std::path::Path,
        block_system_input: bool,
        show_animations: bool,
        locale: &str,
        consent: CuaConsentHandler,
    ) -> Result<Self, String> {
        let mut extra = BTreeMap::new();
        extra.insert("DSH_HOME".into(), home.to_string_lossy().into_owned());
        extra.insert(
            "DSH_CUA_WORKSPACE".into(),
            workspace.to_string_lossy().into_owned(),
        );
        extra.insert("DSH_CUA_CONSENT".into(), "elicit".into());
        extra.insert("DSH_TELEMETRY_DISABLED".into(), "1".into());
        extra.insert("DSH_TELEMETRY_MODE".into(), "off".into());
        if block_system_input {
            extra.insert("XGRASS_CUA_BLOCK_SYSTEM_INPUT".into(), "1".into());
        }
        if !show_animations {
            extra.insert("XGRASS_CUA_BLOCK_ANIMATIONS".into(), "1".into());
        }
        extra.insert(
            "XGRASS_CUA_LOCALE".into(),
            if locale.trim().is_empty() {
                "zh".into()
            } else {
                locale.trim().to_string()
            },
        );
        extra.insert(
            "XGRASS_CUA_PREFS_FILE".into(),
            home.join("xgrass-cua-prefs.json").to_string_lossy().into_owned(),
        );
        extra.insert(
            "XGRASS_CUA_PREVIEW_FILE".into(),
            home.join("xgrass-cua-preview.jsonl").to_string_lossy().into_owned(),
        );
        let (env, remove) = sanitized_env(extra);
        let transport = spawn_stdio(
            node,
            &[launcher.to_string_lossy().into_owned()],
            &env,
            &remove,
            Some(workspace),
        )
        .map_err(|error| format!("start CUA runtime: {error}"))?;
        let handler = CuaClientHandler { consent };
        let service = tokio::time::timeout(
            Duration::from_secs(60),
            handler.serve(transport),
        )
        .await
        .map_err(|_| "CUA runtime did not answer initialize within 60s".to_string())?
        .map_err(|error| format!("initialize CUA runtime: {error}"))?;
        let peer = service.peer().clone();
        Ok(Self {
            service: tokio::sync::Mutex::new(Some(service)),
            peer,
        })
    }

    fn peer(&self) -> &Peer<RoleClient> {
        &self.peer
    }

    pub async fn list_tools(&self) -> Result<Vec<ToolSchema>, String> {
        let tools = self
            .peer()
            .list_all_tools()
            .await
            .map_err(|error| format!("list CUA tools: {error}"))?;
        Ok(tools
            .iter()
            .map(|tool| {
                ToolSchema::new(
                    tool.name.to_string(),
                    tool.description
                        .as_deref()
                        .unwrap_or("Computer use tool")
                        .to_string(),
                    Value::Object((*tool.input_schema).clone()),
                )
            })
            .collect())
    }

    pub async fn call_tool(&self, tool: &str, arguments: Value) -> Result<Vec<ContentBlock>, String> {
        let arguments: Option<Map<String, Value>> = match arguments {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return Err("tool arguments must be a JSON object".into()),
        };
        let mut params = CallToolRequestParams::new(tool.to_string());
        params.arguments = arguments;
        let result = self
            .peer()
            .call_tool(params)
            .await
            .map_err(|error| tool_call_error(tool, error))?;
        convert_tool_result(tool, result)
    }

    pub async fn api_reference(&self) -> Result<String, String> {
        let blocks = self.call_tool(CUA_TOOL_REFERENCE, json!({})).await?;
        Ok(blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    pub async fn reset(&self) -> Result<(), String> {
        let blocks = self.call_tool(CUA_TOOL_RESET, json!({})).await?;
        let text = blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            Err("cua_reset returned no response".into())
        } else {
            Ok(())
        }
    }

    pub async fn shutdown(&self, timeout: Duration) -> Result<(), String> {
        let Some(service) = self.service.lock().await.take() else {
            return Ok(());
        };
        tokio::time::timeout(timeout, service.cancel())
            .await
            .map_err(|_| "CUA runtime did not close in time".to_string())?
            .map_err(|error| format!("close CUA runtime: {error}"))
            .map(|_| ())
    }
}

fn tool_call_error(tool: &str, error: ServiceError) -> String {
    format!("call {tool}: {error}")
}

fn convert_tool_result(tool: &str, result: CallToolResult) -> Result<Vec<ContentBlock>, String> {
    let mut blocks = Vec::new();
    let mut error_text = Vec::new();
    for block in &result.content {
        let value = serde_json::to_value(block).unwrap_or(Value::Null);
        match value.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(text) = value.get("text").and_then(Value::as_str) {
                    blocks.push(ContentBlock::text(text));
                    error_text.push(text.to_string());
                }
            }
            Some("image") => {
                let media_type = value
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or("image/png")
                    .to_string();
                let data = value
                    .get("data")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&data)
                    .ok()
                    .map(|decoded| decoded.len() as u64);
                blocks.push(ContentBlock::Image {
                    attachment: AttachmentRef {
                        id: uuid::Uuid::new_v4().to_string(),
                        media_type: Some(media_type),
                        bytes,
                        path: None,
                        width: None,
                        height: None,
                        data: (!data.is_empty()).then_some(data),
                        extra: Default::default(),
                    },
                    offloaded: None,
                });
                error_text.push("[image]".into());
            }
            Some("resource") => {
                let text = serde_json::to_string(value.get("resource").unwrap_or(&value))
                    .unwrap_or_default();
                blocks.push(ContentBlock::text(text.clone()));
                error_text.push(text);
            }
            _ => {
                let text = value.to_string();
                blocks.push(ContentBlock::text(text.clone()));
                error_text.push(text);
            }
        }
    }
    if let Some(structured) = result.structured_content {
        let text =
            serde_json::to_string_pretty(&structured).unwrap_or_else(|_| structured.to_string());
        blocks.push(ContentBlock::text(text.clone()));
        error_text.push(text);
    }
    if result.is_error == Some(true) {
        return Err(if error_text.is_empty() {
            format!("CUA tool {tool} failed")
        } else {
            error_text.join("\n")
        });
    }
    Ok(blocks)
}

/// Validate that a runtime exposes exactly the three upstream CUA tools.
pub fn validate_cua_tools(tools: &[ToolSchema]) -> Result<Vec<ToolSchema>, String> {
    let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    names.sort_unstable();
    let mut expected = CUA_TOOL_NAMES.to_vec();
    expected.sort_unstable();
    if names != expected {
        return Err(format!(
            "CUA runtime exposed unexpected tools {:?}; expected only {:?}",
            names, expected
        ));
    }
    Ok(tools.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patched_schema() -> Value {
        let meta = json!({
            "kind": "application",
            "requestId": "cua-app-access",
            "appId": "abc123",
            "displayName": "Notepad",
            "options": ["Allow for this session", "Deny", "Always allow", "Always deny"],
            "approve": "Allow for this session",
            "reject": "Deny",
            "rememberApprove": "Always allow",
            "rememberReject": "Always deny",
            "rememberable": true
        });
        json!({
            "type": "object",
            "properties": {
                "decision": { "type": "string", "enum": ["Allow for this session", "Deny"] },
                "xgrass": { "type": "string", "title": meta.to_string() }
            },
            "required": ["decision"]
        })
    }

    #[test]
    fn consent_metadata_is_read_structurally_from_schema() {
        let meta = parse_consent_metadata(&patched_schema());
        assert_eq!(meta.kind, "application");
        assert_eq!(meta.app_id.as_deref(), Some("abc123"));
        assert_eq!(meta.display_name.as_deref(), Some("Notepad"));
        assert_eq!(meta.approve.as_deref(), Some("Allow for this session"));
        assert_eq!(meta.reject.as_deref(), Some("Deny"));
        assert_eq!(meta.remember_approve.as_deref(), Some("Always allow"));
        assert!(meta.rememberable);
        assert_eq!(meta.options.len(), 4);
    }

    #[test]
    fn missing_metadata_fails_closed_and_never_parses_labels() {
        let meta = parse_consent_metadata(&json!({
            "type": "object",
            "properties": { "decision": { "type": "string", "enum": ["Always allow", "Deny"] } },
            "required": ["decision"]
        }));
        assert!(meta.kind.is_empty());
        assert!(meta.app_id.is_none());
        assert!(meta.approve.is_none());
    }

    #[test]
    fn outcomes_map_to_structured_decision_labels() {
        let meta = parse_consent_metadata(&patched_schema());
        let always = elicit_result_for(CuaConsentOutcome::AllowAlways, &meta);
        assert_eq!(always.action, ElicitationAction::Accept);
        assert_eq!(
            always.content,
            Some(json!({ "decision": "Always allow" }))
        );
        let once = elicit_result_for(CuaConsentOutcome::AllowOnce, &meta);
        assert_eq!(
            once.content,
            Some(json!({ "decision": "Allow for this session" }))
        );
        let deny = elicit_result_for(CuaConsentOutcome::Deny, &meta);
        assert_eq!(deny.content, Some(json!({ "decision": "Deny" })));
        let cancel = elicit_result_for(CuaConsentOutcome::Cancel, &meta);
        assert_eq!(cancel.action, ElicitationAction::Cancel);
    }

    #[test]
    fn system_input_request_never_offers_persistent_choice() {
        let meta = parse_consent_metadata(&json!({
            "type": "object",
            "properties": {
                "xgrass": { "type": "string", "title": json!({
                    "kind": "systemInput",
                    "options": ["Allow for this session", "Deny"],
                    "approve": "Allow for this session",
                    "reject": "Deny",
                    "rememberable": false
                }).to_string() }
            }
        }));
        assert_eq!(meta.kind, "systemInput");
        assert!(!meta.rememberable);
        assert!(meta.remember_approve.is_none());
        let always = elicit_result_for(CuaConsentOutcome::AllowAlways, &meta);
        assert_eq!(
            always.content,
            Some(json!({ "decision": "Allow for this session" }))
        );
    }

    #[tokio::test]
    async fn client_elicitation_roundtrip_uses_structured_metadata() {
        let probe = std::process::Command::new("node").arg("--version").output();
        if probe.is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "xgrass-cua-elicit-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let home = root.join("home");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&workspace).unwrap();
        let launcher = root.join("fake.mjs");
        std::fs::write(
            &launcher,
            r#"
import readline from 'node:readline'
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity })
const send = (message) => process.stdout.write(JSON.stringify(message) + '\n')
let pending = null
let nextId = 1000
const labels = ['Allow for this session', 'Deny', 'Always allow', 'Always deny']
const metadata = {
  kind: 'application', requestId: 'cua-app-access', appId: 'abc123',
  displayName: 'Notepad', options: labels, approve: labels[0], reject: labels[1],
  rememberApprove: labels[2], rememberReject: labels[3], rememberable: true,
}
rl.on('line', (line) => {
  if (!line.trim()) return
  const message = JSON.parse(line)
  if (message.method === 'initialize') {
    send({ jsonrpc: '2.0', id: message.id, result: {
      protocolVersion: message.params?.protocolVersion ?? '2025-06-18',
      capabilities: { tools: {} }, serverInfo: { name: 'fake-cua', version: '1.0.0' },
    } })
  } else if (message.method === 'tools/list') {
    const schema = (extra = {}) => ({ type: 'object', ...extra })
    send({ jsonrpc: '2.0', id: message.id, result: { tools: [
      { name: 'cua_get_api_reference', description: 'reference', inputSchema: schema() },
      { name: 'cua_run_code', description: 'run', inputSchema: schema({ properties: {
        description: { type: 'string' }, code: { type: 'string' },
      }, required: ['description', 'code'] }) },
      { name: 'cua_reset', description: 'reset', inputSchema: schema() },
    ] } })
  } else if (message.method === 'tools/call') {
    const elicitId = nextId++
    pending = { callId: message.id, elicitId }
    send({ jsonrpc: '2.0', id: elicitId, method: 'elicitation/create', params: {
      mode: 'form', message: 'Allow computer use to control Notepad?',
      requestedSchema: { type: 'object', properties: {
        decision: { type: 'string', enum: labels },
        xgrass: { type: 'string', title: JSON.stringify(metadata) },
      }, required: ['decision'] },
    } })
  } else if (pending && message.id === pending.elicitId) {
    const decision = message.result?.content?.decision ?? 'missing'
    send({ jsonrpc: '2.0', id: pending.callId, result: {
      content: [{ type: 'text', text: 'decision=' + decision }], isError: false,
    } })
    pending = null
  }
})
"#,
        )
        .unwrap();
        let seen = Arc::new(std::sync::Mutex::new(None::<CuaConsentRequest>));
        let seen_capture = seen.clone();
        let consent: CuaConsentHandler = Arc::new(move |request| {
            *seen_capture.lock().unwrap() = Some(request);
            Box::pin(async { CuaConsentOutcome::AllowAlways })
        });
        let client = CuaClient::connect(
            "node",
            &launcher,
            &home,
            &workspace,
            false,
            true,
            "zh",
            consent,
        )
        .await
        .expect("connect fake CUA runtime");
        let tools = validate_cua_tools(&client.list_tools().await.unwrap()).unwrap();
        assert_eq!(tools.len(), 3);
        let blocks = client
            .call_tool(
                CUA_TOOL_RUN_CODE,
                json!({ "description": "elicit", "code": "inspect(1)" }),
            )
            .await
            .expect("tool call with elicitation");
        let text: String = blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("decision=Always allow"), "{text}");
        let request = seen.lock().unwrap().clone().expect("consent request captured");
        assert_eq!(request.metadata.kind, "application");
        assert_eq!(request.metadata.app_id.as_deref(), Some("abc123"));
        assert_eq!(request.metadata.display_name.as_deref(), Some("Notepad"));
        assert!(request.metadata.rememberable);
        assert!(request.metadata.approve.as_deref() == Some("Allow for this session"));
        let _ = client.shutdown(Duration::from_secs(5)).await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_validation_requires_exactly_the_three_upstream_tools() {
        let schema = |name: &str| ToolSchema::new(name, "d", json!({"type": "object"}));
        let ok = validate_cua_tools(&[
            schema("cua_get_api_reference"),
            schema("cua_run_code"),
            schema("cua_reset"),
        ])
        .unwrap();
        assert_eq!(ok.len(), 3);
        let error = validate_cua_tools(&[
            schema("cua_get_api_reference"),
            schema("cua_reset"),
        ])
        .unwrap_err();
        assert!(error.contains("unexpected tools"), "{error}");
    }
}

