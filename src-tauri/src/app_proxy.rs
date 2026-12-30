//! Per-instance loopback application proxy for remote desktop connections.
//!
//! Each remote app instance gets its own `127.0.0.1:<random port>` listener and
//! an unguessable `/n/<random>/apps/...` path prefix. The native side performs
//! ticket exchange, keeps upstream `xg_app_*` cookies in memory, forwards HTTP,
//! SSE and WebSocket traffic using the same certificate trust rules as LAN
//! requests, and reports lifecycle phases to the main window.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message as AxumMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State as AxumState};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use futures::{SinkExt, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tokio_util::sync::CancellationToken;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const ENTRY_TIMEOUT: Duration = Duration::from_secs(30);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_EXCHANGE_BODY: usize = 64 * 1024;

const PROXY_STATUS_EVENT: &str = "app-proxy-status";
const DEFAULT_RELAY_SUFFIX: &str = "chat-nodes.example.com";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppProxyCreateRequest {
    pub node_id: String,
    pub generation: u64,
    pub instance_id: String,
    pub launch_seq: u64,
    pub app_key: String,
    pub node_base: String,
    #[serde(default)]
    pub ui_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppProxyInfo {
    pub handle: String,
    pub launch_url: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppProxyReleaseRequest {
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub generation: Option<u64>,
    #[serde(default)]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub launch_seq: Option<u64>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AppProxyStatusEvent {
    pub handle: String,
    pub node_id: String,
    pub generation: u64,
    pub instance_id: String,
    pub launch_seq: u64,
    pub phase: String,
    pub session_id: Option<String>,
    pub error_code: Option<String>,
    pub http_status: Option<u16>,
}

struct NodeBase {
    /// Node base without trailing slash. Relay bases include `/n/<label>`.
    base: String,
    url: url::Url,
    host_header: String,
    browser_origin: String,
    ca_pem: Option<String>,
}

struct InstanceState {
    cookies: Vec<(String, String)>,
    session_id: Option<String>,
    service_prefix: Option<String>,
    exchange_done: bool,
    /// First document/API request after ticket exchange reports launch success.
    entry_pending: bool,
    loaded: bool,
    failed: Option<String>,
    phase: &'static str,
}

struct ProxyInstance {
    handle: String,
    node_id: String,
    generation: u64,
    instance_id: String,
    launch_seq: u64,
    app_prefix: String,
    ui_type: String,
    token: String,
    local_origin: String,
    local_authority: String,
    node: NodeBase,
    client: reqwest::Client,
    ws_connector: Option<tokio_tungstenite::Connector>,
    cancel: CancellationToken,
    state: Mutex<InstanceState>,
    server_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

#[derive(Clone)]
struct ProxyRuntime {
    app: AppHandle,
    instance: Arc<ProxyInstance>,
}

impl ProxyInstance {
    fn emit(
        &self,
        app: &AppHandle,
        phase: &str,
        error_code: Option<&str>,
        http_status: Option<u16>,
    ) {
        let session_id = self
            .state
            .lock()
            .ok()
            .and_then(|state| state.session_id.clone());
        let _ = app.emit_to(
            "main",
            PROXY_STATUS_EVENT,
            AppProxyStatusEvent {
                handle: self.handle.clone(),
                node_id: self.node_id.clone(),
                generation: self.generation,
                instance_id: self.instance_id.clone(),
                launch_seq: self.launch_seq,
                phase: phase.to_string(),
                session_id,
                error_code: error_code.map(str::to_string),
                http_status,
            },
        );
    }

    fn fail(&self, app: &AppHandle, code: &str, http_status: Option<u16>) {
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.loaded || state.failed.is_some() {
                return;
            }
            state.failed = Some(code.to_string());
            state.phase = "failed";
        }
        self.emit(app, "failed", Some(code), http_status);
    }

    fn mark_loaded(&self, app: &AppHandle, http_status: u16) {
        let changed = {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.loaded || state.failed.is_some() || !state.exchange_done {
                false
            } else {
                state.loaded = true;
                state.phase = "loaded";
                true
            }
        };
        if changed {
            self.emit(app, "loaded", None, Some(http_status));
        }
    }

    fn is_canceled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

#[derive(Default)]
pub struct AppProxyManager {
    inner: Mutex<HashMap<String, Arc<ProxyInstance>>>,
}

impl AppProxyManager {
    fn stop_instance(instance: &Arc<ProxyInstance>) {
        instance.cancel.cancel();
        if let Ok(mut task) = instance.server_task.lock() {
            if let Some(task) = task.take() {
                task.abort();
            }
        }
        if let Ok(mut state) = instance.state.lock() {
            state.cookies.clear();
            state.session_id = None;
            state.service_prefix = None;
        }
    }

    pub fn clear_all(&self) {
        let instances: Vec<Arc<ProxyInstance>> = self
            .inner
            .lock()
            .map(|mut map| map.drain().map(|(_, instance)| instance).collect())
            .unwrap_or_default();
        for instance in instances {
            Self::stop_instance(&instance);
        }
    }
}

fn random_token(bytes: usize) -> String {
    use base64::Engine as _;
    // uuid v4 supplies 122 random bits per value; combine enough values to
    // cover the requested token size without pulling in another RNG crate.
    let mut raw = Vec::with_capacity(bytes + 32);
    while raw.len() < bytes {
        raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    raw.truncate(bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
}

fn relay_domain_suffix() -> String {
    std::env::var("XGRASS_RELAY_NODE_DOMAIN_SUFFIX")
        .ok()
        .map(|value| value.trim().trim_matches('.').to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_SUFFIX.to_string())
}

fn is_dns_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    bytes.iter().all(|b| allowed(*b)) && bytes[0] != b'-' && bytes[bytes.len() - 1] != b'-'
}

fn validate_relay_base(
    parsed: &url::Url,
    suffix: &str,
) -> Result<(String, String, String), String> {
    if parsed.scheme() != "https" {
        return Err("relay node base must use https".into());
    }
    if parsed.port().is_some() {
        return Err("relay node base must use the default https port".into());
    }
    let Some(host) = parsed.host_str() else {
        return Err("relay node base is missing a host".into());
    };
    let host = host.to_ascii_lowercase();
    if host != suffix {
        return Err("relay node base host is not the configured relay domain".into());
    }
    let raw_path = parsed.path().trim_end_matches('/');
    let Some(label) = raw_path.strip_prefix("/n/") else {
        return Err("relay node base must use /n/<label>".into());
    };
    if label.contains('/') || !is_dns_label(label) {
        return Err("relay node base has an invalid node label".into());
    }
    let path_prefix = format!("/n/{label}");
    let base = format!("https://{host}{path_prefix}");
    let browser_origin = format!("https://{host}");
    Ok((base, browser_origin, path_prefix))
}

fn parse_lan_trusted(raw: &str) -> HashMap<String, String> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return HashMap::new();
    };
    let mut trusted = HashMap::new();
    for (origin, pem) in map {
        if let Some(pem) = pem.as_str() {
            let origin = origin.trim().trim_end_matches('/').to_string();
            let pem = pem.trim().to_string();
            if !origin.is_empty() && !pem.is_empty() {
                trusted.insert(origin, pem);
            }
        }
    }
    trusted
}

fn trusted_lan_origin(app: &AppHandle, origin: &str) -> Result<Option<String>, String> {
    // The pinned certificate record is authoritative when present. Without a
    // pin the client still validates the node certificate against the normal
    // trust roots during TLS; a self-signed or mismatched certificate fails as
    // `certificate_untrusted`.
    let trusted = crate::desktop_prefs::get_pref(app, "lan_trusted")
        .map(|raw| parse_lan_trusted(&raw))
        .unwrap_or_default();
    Ok(trusted.get(origin).cloned())
}

fn validate_node_base(app: &AppHandle, raw: &str) -> Result<NodeBase, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.len() > 512 {
        return Err("invalid node base".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "invalid node base".to_string())?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("node base must not contain credentials, query or fragment".into());
    }
    let path = parsed.path();
    if path.starts_with("/n/") {
        let (base, browser_origin, _) = validate_relay_base(&parsed, &relay_domain_suffix())?;
        let host_header = parsed
            .host_str()
            .map(str::to_string)
            .ok_or_else(|| "relay node base is missing a host".to_string())?;
        let url = url::Url::parse(&base).map_err(|_| "invalid relay node base".to_string())?;
        return Ok(NodeBase {
            base,
            url,
            host_header,
            browser_origin,
            ca_pem: None,
        });
    }
    if parsed.scheme() == "http" {
        return validate_loopback_http_base(&parsed);
    }
    if parsed.scheme() != "https" {
        return Err("LAN node base must use https".into());
    }
    if path != "/" && !path.is_empty() {
        return Err("LAN node base must not include a path".into());
    }
    let origin = parsed.origin().ascii_serialization();
    if origin == "null" {
        return Err("invalid LAN node origin".into());
    }
    let ca_pem = trusted_lan_origin(app, &origin)?;
    let host_header = match parsed.port() {
        Some(port) => format!(
            "{}:{port}",
            parsed
                .host_str()
                .ok_or_else(|| "LAN node base is missing a host".to_string())?
        ),
        None => parsed
            .host_str()
            .ok_or_else(|| "LAN node base is missing a host".to_string())?
            .to_string(),
    };
    let base = format!("https://{host_header}");
    let url = url::Url::parse(&base).map_err(|_| "invalid LAN node base".to_string())?;
    Ok(NodeBase {
        base,
        url,
        host_header,
        browser_origin: origin,
        ca_pem,
    })
}

/// Local sidecar origin is always `http://127.0.0.1:<port>`. HTTP to any other
/// host is refused so the proxy cannot be pointed at a cleartext LAN target.
fn validate_loopback_http_base(parsed: &url::Url) -> Result<NodeBase, String> {
    if parsed.scheme() != "http" {
        return Err("loopback node base must use http".into());
    }
    let Some(host) = parsed.host_str() else {
        return Err("loopback node base is missing a host".into());
    };
    if host != "127.0.0.1" {
        return Err("HTTP node base must be 127.0.0.1".into());
    }
    let path = parsed.path();
    if path != "/" && !path.is_empty() {
        return Err("loopback node base must not include a path".into());
    }
    let Some(port) = parsed.port() else {
        return Err("loopback HTTP node base must include a port".into());
    };
    let host_header = format!("127.0.0.1:{port}");
    let base = format!("http://{host_header}");
    let url = url::Url::parse(&base).map_err(|_| "invalid loopback node base".to_string())?;
    Ok(NodeBase {
        base,
        url,
        host_header: host_header.clone(),
        browser_origin: format!("http://{host_header}"),
        ca_pem: None,
    })
}

fn parse_app_key(key: &str) -> Result<String, String> {
    if let Some(id) = key.strip_prefix("release:") {
        let valid = !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if valid {
            return Ok(format!("/apps/release/{id}"));
        }
        return Err("invalid release app key".into());
    }
    if let Some(rest) = key.strip_prefix("dev:") {
        let Some((task, id)) = rest.split_once(':') else {
            return Err("invalid dev app key".into());
        };
        let task_id: i64 = task
            .parse()
            .map_err(|_| "invalid dev task id".to_string())?;
        let valid = task_id > 0
            && !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if valid {
            return Ok(format!("/apps/dev/{task_id}/{id}"));
        }
    }
    Err("invalid app key".into())
}

fn validate_path_segments(raw: &str) -> Result<(), String> {
    if raw.is_empty()
        || !raw.starts_with('/')
        || raw.starts_with("//")
        || raw.contains('\\')
        || raw.contains("//")
        || raw.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err("invalid request path".into());
    }
    let decoded = {
        let mut out = Vec::with_capacity(raw.len());
        let bytes = raw.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return Err("invalid path escape".into());
                }
                let hex = |b: u8| match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                };
                let (Some(hi), Some(lo)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) else {
                    return Err("invalid path escape".into());
                };
                let value = (hi << 4) | lo;
                if value == 0
                    || value <= 0x20
                    || value == 0x7f
                    || matches!(value, b'\\' | b'%' | b'?' | b'#')
                {
                    return Err("invalid path escape".into());
                }
                out.push(value);
                index += 3;
            } else {
                out.push(bytes[index]);
                index += 1;
            }
        }
        out
    };
    if decoded.contains(&b'\\')
        || decoded
            .split(|b| *b == b'/')
            .any(|segment| segment == b"." || segment == b"..")
    {
        return Err("invalid request path".into());
    }
    if raw
        .split('/')
        .skip(1)
        .any(|segment| segment == "." || segment == "..")
    {
        return Err("invalid request path".into());
    }
    Ok(())
}

fn parse_xg_app_cookie(raw: &str, node_path_prefix: &str, app_prefix: &str) -> Option<String> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim();
    let value = value.trim();
    if !name.starts_with("xg_app_") || name.len() > 128 || value.is_empty() || value.len() > 1024 {
        return None;
    }
    let mut path = None;
    for attr in parts {
        let attr = attr.trim();
        let Some((key, val)) = attr.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if key.eq_ignore_ascii_case("domain") {
            return None;
        }
        if key.eq_ignore_ascii_case("path") {
            if (val.starts_with("/apps/") || val.starts_with("/n/"))
                && !val.contains("..")
                && !val.contains('\\')
            {
                path = Some(val.to_string());
            } else {
                return None;
            }
        }
    }
    let path = path?;
    let node_prefix = node_path_prefix.trim_end_matches('/');
    let allowed_prefix = if node_prefix.is_empty() {
        app_prefix.to_string()
    } else {
        format!("{node_prefix}{app_prefix}")
    };
    if path != allowed_prefix && !path.starts_with(&format!("{allowed_prefix}/")) {
        return None;
    }
    Some(format!("{name}={value}"))
}

fn rewrite_redirect_url(
    raw: &str,
    app_prefix: &str,
    ui_type: &str,
) -> Result<(String, Option<String>), String> {
    let parsed = url::Url::parse(&format!("http://proxy.invalid{raw}"))
        .map_err(|_| "invalid launch redirect".to_string())?;
    if parsed.host_str() != Some("proxy.invalid")
        || parsed.scheme() != "http"
        || raw.contains('\\')
        || raw.contains("..")
    {
        return Err("launch redirect is not a controlled app path".into());
    }
    let path = parsed.path();
    if path != app_prefix && !path.starts_with(&format!("{app_prefix}/")) {
        return Err("launch redirect escapes the opened app".into());
    }
    let mut out_path = path.to_string();
    let mut service_prefix = None;
    if ui_type == "url" {
        let service = format!("{app_prefix}/service");
        if path == service || path.starts_with(&format!("{service}/")) {
            out_path = path.to_string();
        } else if path == format!("{app_prefix}/ui")
            || path == format!("{app_prefix}/ui/")
            || path.starts_with(&format!("{app_prefix}/ui/"))
        {
            let rest = &path[format!("{app_prefix}/ui").len()..];
            if rest.is_empty() {
                out_path = format!("{service}/");
            } else {
                out_path = format!("{service}{rest}");
            }
        } else {
            return Err("service launch redirect does not target the app UI".into());
        }
        service_prefix = Some(service);
    }
    let mut out = out_path;
    if let Some(query) = parsed.query() {
        out.push('?');
        out.push_str(query);
    }
    if let Some(fragment) = parsed.fragment() {
        out.push('#');
        out.push_str(fragment);
    }
    Ok((out, service_prefix))
}

fn rewrite_location(raw: &str, instance: &ProxyInstance) -> Result<String, String> {
    let value = raw.trim();
    if value.is_empty()
        || value.contains('\r')
        || value.contains('\n')
        || value.contains('\\')
        || value.contains("..")
    {
        return Err("invalid upstream redirect".into());
    }
    let token_prefix = format!("/n/{}", instance.token);
    if value.starts_with('/') {
        if value.starts_with("//") {
            return Err("external redirect blocked".into());
        }
        if value.starts_with("/apps/") {
            return Ok(format!("{token_prefix}{value}"));
        }
        // Root-relative redirects stay on the per-instance origin only for
        // authorized service UIs; the proxy maps them to the service subtree.
        let service_ready = instance
            .state
            .lock()
            .map(|state| state.exchange_done && state.service_prefix.is_some())
            .unwrap_or(false);
        if service_ready {
            return Ok(value.to_string());
        }
        return Err("external redirect blocked".into());
    }
    if value.starts_with("//") || value.contains("://") {
        let Ok(parsed) = url::Url::parse(value) else {
            return Err("external redirect blocked".into());
        };
        if parsed.origin() != instance.node.url.origin() {
            return Err("external redirect blocked".into());
        }
        let node_path = instance.node.url.path().trim_end_matches('/');
        let path = parsed.path();
        let rest = if node_path.is_empty() {
            path
        } else {
            path.strip_prefix(node_path)
                .ok_or_else(|| "external redirect blocked".to_string())?
        };
        if !rest.starts_with("/apps/") {
            return Err("external redirect blocked".into());
        }
        let mut out = format!("{token_prefix}{rest}");
        if let Some(query) = parsed.query() {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = parsed.fragment() {
            out.push('#');
            out.push_str(fragment);
        }
        return Ok(out);
    }
    Ok(value.to_string())
}

fn map_error_code(message: &str, generation: Option<String>) -> &'static str {
    let lower = message.to_ascii_lowercase();
    if crate::lan::certificate_error(&lower) {
        "certificate_untrusted"
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "timeout"
    } else if generation.as_deref().is_some_and(|code| {
        matches!(
            code,
            "forbidden_origin" | "forbidden_app_origin" | "forbidden_launch_origin"
        )
    }) {
        "origin_mismatch"
    } else if matches!(
        generation.as_deref(),
        Some("unauthorized" | "forbidden" | "invalid_launch_ticket" | "app_session_required")
    ) {
        "session_invalid"
    } else if matches!(
        generation.as_deref(),
        Some("unknown_app" | "app_stopped" | "not_found")
    ) {
        "app_not_started"
    } else if matches!(
        generation.as_deref(),
        Some("service_failed" | "gateway" | "service_unavailable")
    ) {
        "service_unavailable"
    } else {
        "service_unavailable"
    }
}

fn error_response(status: StatusCode, code: &str) -> Response {
    let mut response = (status, Json(json!({ "code": code, "message": code }))).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn local_origin_of_referer(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::REFERER)?.to_str().ok()?.trim();
    let parsed = url::Url::parse(raw).ok()?;
    let origin = parsed.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

fn validate_request_origin(
    instance: &ProxyInstance,
    headers: &HeaderMap,
    method: &Method,
    websocket: bool,
) -> Result<(), Response> {
    let origin = headers
        .get(header::ORIGIN)
        .map(|value| value.to_str().map(str::trim).map(str::to_string));
    if let Some(origin) = origin {
        match origin {
            Ok(value) if value == instance.local_origin => return Ok(()),
            _ => return Err(error_response(StatusCode::FORBIDDEN, "origin_mismatch")),
        }
    }
    if websocket {
        return Err(error_response(StatusCode::FORBIDDEN, "origin_mismatch"));
    }
    if let Some(referer) = local_origin_of_referer(headers) {
        if referer == instance.local_origin {
            return Ok(());
        }
        return Err(error_response(StatusCode::FORBIDDEN, "origin_mismatch"));
    }
    if matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return Err(error_response(StatusCode::FORBIDDEN, "origin_mismatch"));
    }
    Ok(())
}

fn validate_host_header(instance: &ProxyInstance, headers: &HeaderMap) -> Result<(), Response> {
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .unwrap_or("");
    if host.eq_ignore_ascii_case(&instance.local_authority) {
        Ok(())
    } else {
        Err(error_response(StatusCode::FORBIDDEN, "invalid_host"))
    }
}

#[derive(Debug)]
enum MappedRoute {
    LaunchAsset {
        upstream_path: String,
    },
    Exchange {
        upstream_path: String,
    },
    App {
        upstream_path: String,
        is_entry: bool,
    },
    ServiceRoot {
        upstream_path: String,
        is_entry: bool,
    },
}

fn map_route(
    instance: &ProxyInstance,
    path: &str,
    query: Option<&str>,
    method: &Method,
    exchange_done: bool,
    service_prefix: Option<&str>,
    entry_pending: bool,
) -> Result<MappedRoute, Response> {
    validate_path_segments(path)
        .map_err(|_| error_response(StatusCode::BAD_REQUEST, "invalid_path"))?;
    let token_prefix = format!("/n/{}", instance.token);
    if let Some(stripped) = path.strip_prefix(&token_prefix) {
        if !stripped.starts_with("/apps/") {
            return Err(error_response(StatusCode::NOT_FOUND, "not_found"));
        }
        let app_path = stripped;
        if app_path == "/apps/__launch" || app_path == "/apps/__launch.js" {
            if *method != Method::GET && *method != Method::HEAD {
                return Err(error_response(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "method_not_allowed",
                ));
            }
            return Ok(MappedRoute::LaunchAsset {
                upstream_path: with_query(app_path, query),
            });
        }
        if app_path == "/apps/__launch/exchange" {
            if *method != Method::POST {
                return Err(error_response(
                    StatusCode::METHOD_NOT_ALLOWED,
                    "method_not_allowed",
                ));
            }
            return Ok(MappedRoute::Exchange {
                upstream_path: with_query(app_path, query),
            });
        }
        if !(app_path == instance.app_prefix
            || app_path.starts_with(&format!("{}/", instance.app_prefix)))
        {
            return Err(error_response(StatusCode::FORBIDDEN, "cross_app_path"));
        }
        let is_entry = exchange_done
            && entry_pending
            && *method == Method::GET
            && !app_path.starts_with("/apps/__launch");
        return Ok(MappedRoute::App {
            upstream_path: with_query(app_path, query),
            is_entry,
        });
    }
    if path.starts_with("/n/") {
        return Err(error_response(StatusCode::NOT_FOUND, "not_found"));
    }
    // Root paths are only authorized for an established service UI instance
    // and always map into that app's controlled `/service` subtree, never the
    // Harness management API.
    let Some(service_prefix) = service_prefix else {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "root_path_not_authorized",
        ));
    };
    if !exchange_done {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "root_path_not_authorized",
        ));
    }
    let suffix = if path == "/" {
        "/".to_string()
    } else {
        path.to_string()
    };
    let upstream = format!("{service_prefix}{suffix}");
    Ok(MappedRoute::ServiceRoot {
        upstream_path: with_query(&upstream, query),
        is_entry: exchange_done && entry_pending && *method == Method::GET,
    })
}

fn with_query(path: &str, query: Option<&str>) -> String {
    match query.filter(|value| !value.is_empty()) {
        Some(query) => format!("{path}?{query}"),
        None => path.to_string(),
    }
}

fn upstream_url(instance: &ProxyInstance, upstream_path: &str) -> Result<url::Url, Response> {
    let raw = format!("{}{}", instance.node.base, upstream_path);
    let parsed = url::Url::parse(&raw)
        .map_err(|_| error_response(StatusCode::BAD_REQUEST, "invalid_upstream_url"))?;
    if parsed.origin() != instance.node.url.origin() {
        return Err(error_response(StatusCode::FORBIDDEN, "external_upstream"));
    }
    let node_path = instance.node.url.path().trim_end_matches('/');
    if !node_path.is_empty() && !parsed.path().starts_with(node_path) {
        return Err(error_response(StatusCode::FORBIDDEN, "external_upstream"));
    }
    Ok(parsed)
}

fn request_headers_for_upstream(
    instance: &ProxyInstance,
    headers: &HeaderMap,
    include_cookie: bool,
) -> reqwest::header::HeaderMap {
    let mut out = reqwest::header::HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower)
            || matches!(
                lower.as_str(),
                "host"
                    | "cookie"
                    | "origin"
                    | "referer"
                    | "content-length"
                    | "accept-encoding"
                    | "x-xgrass-app-proxy"
                    | "x-xgrass-relay-access"
                    | "authorization"
            )
            || lower.starts_with("sec-websocket-")
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_str().as_bytes()),
            reqwest::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            out.append(name, value);
        }
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&instance.node.host_header) {
        out.insert(reqwest::header::HOST, value);
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&instance.node.browser_origin) {
        out.insert(reqwest::header::ORIGIN, value);
    }
    if include_cookie {
        if let Ok(state) = instance.state.lock() {
            if !state.cookies.is_empty() {
                let joined = state
                    .cookies
                    .iter()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                if let Ok(value) = reqwest::header::HeaderValue::from_str(&joined) {
                    out.insert(reqwest::header::COOKIE, value);
                }
            }
        }
    }
    out
}

async fn exchange_request(
    runtime: &ProxyRuntime,
    request: Request,
    upstream_path: &str,
) -> Response {
    let instance = &runtime.instance;
    let app = &runtime.app;
    let url = match upstream_url(instance, upstream_path) {
        Ok(url) => url,
        Err(response) => return response,
    };
    let (parts, body) = request.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_EXCHANGE_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => return error_response(StatusCode::PAYLOAD_TOO_LARGE, "launch_failed"),
    };
    let mut builder = instance
        .client
        .request(Method::POST, url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json")
        .header(header::ORIGIN, &instance.node.browser_origin)
        .header(
            header::REFERER,
            format!("{}/apps/__launch", instance.node.base),
        )
        .body(bytes.to_vec());
    for (name, value) in parts.headers.iter() {
        if name.as_str().eq_ignore_ascii_case("x-xgrass-client") {
            if let Ok(value) = reqwest::header::HeaderValue::from_bytes(value.as_bytes()) {
                builder = builder.header("x-xgrass-client", value);
            }
        }
    }
    let send = builder.send();
    tokio::pin!(send);
    let response = tokio::select! {
        _ = instance.cancel.cancelled() => {
            return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout");
        }
        _ = tokio::time::sleep(EXCHANGE_TIMEOUT) => {
            instance.fail(app, "timeout", None);
            return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout");
        }
        result = &mut send => result,
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            let message = crate::lan::error_chain(&error);
            let code = map_error_code(&message, None);
            instance.fail(app, code, None);
            let status = if code == "certificate_untrusted" {
                StatusCode::from_u16(495).unwrap_or(StatusCode::BAD_GATEWAY)
            } else if code == "timeout" {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            };
            return error_response(status, code);
        }
    };
    let status = response.status();
    if !status.is_success() {
        let upstream_code = tokio::time::timeout(EXCHANGE_TIMEOUT, response.json::<Value>())
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(|value| {
                value
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        let code = map_error_code("", upstream_code);
        instance.fail(app, code, Some(status.as_u16()));
        let status_out = StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        return error_response(status_out, code);
    }
    let cookies: Vec<String> = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|raw| parse_xg_app_cookie(raw, instance.node.url.path(), &instance.app_prefix))
        .collect();
    if cookies.is_empty() {
        instance.fail(app, "session_invalid", Some(status.as_u16()));
        return error_response(StatusCode::BAD_GATEWAY, "app_session_unavailable");
    }
    let body = match tokio::time::timeout(EXCHANGE_TIMEOUT, response.json::<Value>()).await {
        Ok(Ok(value)) => value,
        _ => {
            instance.fail(app, "timeout", Some(status.as_u16()));
            return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout");
        }
    };
    let redirect_raw = body
        .get("redirect_url")
        .and_then(Value::as_str)
        .map(str::to_string);
    let Some(redirect_raw) = redirect_raw else {
        instance.fail(app, "launch_failed", Some(status.as_u16()));
        return error_response(StatusCode::BAD_GATEWAY, "launch_failed");
    };
    let (redirect_url, service_prefix) =
        match rewrite_redirect_url(&redirect_raw, &instance.app_prefix, &instance.ui_type) {
            Ok(value) => value,
            Err(_) => {
                instance.fail(app, "launch_failed", Some(status.as_u16()));
                return error_response(StatusCode::BAD_GATEWAY, "launch_failed");
            }
        };
    let session_id = body
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 256)
        .map(str::to_string);
    let parsed_cookies: Vec<(String, String)> = cookies
        .into_iter()
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((name.to_string(), value.to_string()))
        })
        .collect();
    {
        let Ok(mut state) = instance.state.lock() else {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal");
        };
        if state.failed.is_some() {
            return error_response(StatusCode::BAD_GATEWAY, "launch_failed");
        }
        state.cookies = parsed_cookies;
        state.session_id = session_id;
        state.service_prefix = service_prefix;
        state.exchange_done = true;
        state.entry_pending = true;
        state.phase = "loading";
    }
    instance.emit(app, "loading", None, Some(status.as_u16()));
    spawn_entry_timeout(app.clone(), instance.clone());
    let mut response = (
        StatusCode::OK,
        Json(json!({ "redirect_url": redirect_url })),
    )
        .into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn spawn_handshake_timeout(app: AppHandle, instance: Arc<ProxyInstance>) {
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = instance.cancel.cancelled() => {}
            _ = tokio::time::sleep(HANDSHAKE_TIMEOUT) => {
                let exchange_done = instance
                    .state
                    .lock()
                    .map(|state| state.exchange_done)
                    .unwrap_or(true);
                if !exchange_done {
                    instance.fail(&app, "timeout", None);
                }
            }
        }
    });
}

fn spawn_entry_timeout(app: AppHandle, instance: Arc<ProxyInstance>) {
    tauri::async_runtime::spawn(async move {
        tokio::select! {
            _ = instance.cancel.cancelled() => {}
            _ = tokio::time::sleep(ENTRY_TIMEOUT) => {
                let loaded = instance
                    .state
                    .lock()
                    .map(|state| state.loaded || state.failed.is_some())
                    .unwrap_or(true);
                if !loaded {
                    instance.fail(&app, "timeout", None);
                }
            }
        }
    });
}

async fn forward_http(
    runtime: &ProxyRuntime,
    request: Request,
    upstream_path: String,
    is_entry: bool,
) -> Response {
    let instance = &runtime.instance;
    let app = &runtime.app;
    let url = match upstream_url(instance, &upstream_path) {
        Ok(url) => url,
        Err(response) => return response,
    };
    let method = request.method().clone();
    let headers = request_headers_for_upstream(instance, request.headers(), true);
    let body = request.into_body();
    let body_stream = body
        .into_data_stream()
        .map(|item| item.map_err(std::io::Error::other));
    let mut builder = instance
        .client
        .request(method.clone(), url)
        .headers(headers);
    if method != Method::GET && method != Method::HEAD {
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    }
    let send = builder.send();
    tokio::pin!(send);
    let upstream = tokio::select! {
        _ = instance.cancel.cancelled() => {
            return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout");
        }
        result = &mut send => result,
    };
    let upstream = match upstream {
        Ok(response) => response,
        Err(error) => {
            let message = crate::lan::error_chain(&error);
            let code = map_error_code(&message, None);
            if is_entry {
                instance.fail(app, code, None);
            }
            let status = if code == "certificate_untrusted" {
                StatusCode::from_u16(495).unwrap_or(StatusCode::BAD_GATEWAY)
            } else if code == "timeout" {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            };
            return error_response(status, code);
        }
    };
    let status = upstream.status();
    if is_entry && !status.is_redirection() {
        if let Ok(mut state) = instance.state.lock() {
            state.entry_pending = false;
        }
        if status.is_success() {
            instance.mark_loaded(app, status.as_u16());
        } else if status.is_client_error() || status.is_server_error() {
            let code = map_error_code("", Some(status.as_u16().to_string()));
            let mapped = match status.as_u16() {
                401 => "session_invalid",
                403 => "origin_mismatch",
                404 | 409 => "app_not_started",
                503 => "service_unavailable",
                504 => "timeout",
                _ => code,
            };
            instance.fail(app, mapped, Some(status.as_u16()));
        }
    }
    let headers = upstream.headers().clone();
    let mut out_headers = HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower) || lower == "content-length" || lower == "set-cookie" {
            continue;
        }
        if lower == "location" {
            let Ok(raw) = value.to_str() else { continue };
            match rewrite_location(raw, instance) {
                Ok(rewritten) => {
                    if let Ok(value) = HeaderValue::from_str(&rewritten) {
                        out_headers.append(HeaderName::from_static("location"), value);
                    }
                }
                Err(_) => {
                    return error_response(StatusCode::BAD_GATEWAY, "external_redirect_blocked");
                }
            }
            continue;
        }
        if let (Ok(header_name), Ok(header_value)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            out_headers.append(header_name, header_value);
        }
    }
    out_headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    let source = upstream.bytes_stream();
    let guard_cancel = instance.cancel.clone();
    let cancelled = Box::pin(guard_cancel.clone().cancelled_owned());
    let guarded = CancellableStream {
        inner: Box::pin(source),
        cancel: guard_cancel,
        cancelled,
    };
    let body = Body::from_stream(guarded.map(|item| item.map_err(std::io::Error::other)));
    let mut response = Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = out_headers;
    response
}

struct CancellableStream {
    inner: Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    cancel: CancellationToken,
    cancelled: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl Stream for CancellableStream {
    type Item = Result<Bytes, reqwest::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.cancel.is_cancelled() {
            return Poll::Ready(None);
        }
        if this.cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        this.inner.as_mut().poll_next(cx)
    }
}

async fn handle_websocket(
    runtime: &ProxyRuntime,
    request: Request,
    upstream_path: String,
) -> Response {
    let instance = &runtime.instance;
    let (mut parts, _body) = request.into_parts();
    let ws = match WebSocketUpgrade::from_request_parts(&mut parts, &runtime.app).await {
        Ok(ws) => ws,
        Err(_) => return error_response(StatusCode::BAD_REQUEST, "invalid_websocket"),
    };
    let Some(ws_url) = upstream_ws_url(instance, &upstream_path) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_upstream_url");
    };
    let mut client_request = match ws_url.as_str().into_client_request() {
        Ok(request) => request,
        Err(_) => return error_response(StatusCode::BAD_REQUEST, "invalid_upstream_url"),
    };
    for (name, value) in parts.headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower)
            || matches!(
                lower.as_str(),
                "host"
                    | "cookie"
                    | "origin"
                    | "referer"
                    | "content-length"
                    | "accept-encoding"
                    | "x-xgrass-app-proxy"
                    | "x-xgrass-relay-access"
                    | "authorization"
            )
            || lower.starts_with("sec-websocket-")
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_str().as_bytes()),
            tokio_tungstenite::tungstenite::http::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            client_request.headers_mut().insert(name, value);
        }
    }
    let offered = parts
        .headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(offered) = offered.as_deref() {
        if let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(offered) {
            client_request
                .headers_mut()
                .insert(header::SEC_WEBSOCKET_PROTOCOL, value);
        }
    }
    if let Ok(value) =
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&instance.node.browser_origin)
    {
        client_request
            .headers_mut()
            .insert(tokio_tungstenite::tungstenite::http::header::ORIGIN, value);
    }
    if let Ok(state) = instance.state.lock() {
        if !state.cookies.is_empty() {
            let joined = state
                .cookies
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join("; ");
            if let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&joined)
            {
                client_request.headers_mut().insert(header::COOKIE, value);
            }
        }
    }
    let connect = tokio_tungstenite::connect_async_tls_with_config(
        client_request,
        Some(tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()),
        true,
        instance.ws_connector.clone(),
    );
    let result = tokio::select! {
        _ = instance.cancel.cancelled() => {
            return error_response(StatusCode::BAD_GATEWAY, "timeout");
        }
        _ = tokio::time::sleep(CONNECT_TIMEOUT) => {
            return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout");
        }
        result = connect => result,
    };
    let (upstream, response) = match result {
        Ok(value) => value,
        Err(error) => {
            let message = error.to_string();
            let code = map_error_code(&message, None);
            let status = if code == "certificate_untrusted" {
                StatusCode::from_u16(495).unwrap_or(StatusCode::BAD_GATEWAY)
            } else if code == "timeout" {
                StatusCode::GATEWAY_TIMEOUT
            } else {
                StatusCode::BAD_GATEWAY
            };
            return error_response(status, code);
        }
    };
    let selected = response
        .headers()
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .filter(|selected| {
            offered.as_deref().is_some_and(|offered| {
                offered
                    .split(',')
                    .any(|item| item.trim() == selected.as_str())
            })
        });
    let ws = match selected {
        Some(protocol) => ws.protocols([protocol]),
        None => ws,
    };
    let cancel = instance.cancel.clone();
    ws.on_upgrade(move |socket| bridge_websocket(socket, upstream, cancel))
}

fn upstream_ws_url(instance: &ProxyInstance, upstream_path: &str) -> Option<url::Url> {
    let raw = upstream_url(instance, upstream_path).ok()?.to_string();
    let converted = if let Some(rest) = raw.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = raw.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return None;
    };
    url::Url::parse(&converted).ok()
}

async fn bridge_websocket(
    socket: WebSocket,
    upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    cancel: CancellationToken,
) {
    let (mut client_tx, mut client_rx) = socket.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();
    let client_to_upstream = async {
        loop {
            let Some(message) = client_rx.next().await else {
                break;
            };
            let Ok(message) = message else { break };
            match message {
                AxumMessage::Text(text) => {
                    if upstream_tx
                        .send(UpstreamMessage::Text(text.as_str().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                AxumMessage::Binary(bytes) => {
                    if upstream_tx
                        .send(UpstreamMessage::Binary(bytes.to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                AxumMessage::Ping(bytes) => {
                    let _ = upstream_tx
                        .send(UpstreamMessage::Ping(bytes.to_vec().into()))
                        .await;
                }
                AxumMessage::Pong(bytes) => {
                    let _ = upstream_tx
                        .send(UpstreamMessage::Pong(bytes.to_vec().into()))
                        .await;
                }
                AxumMessage::Close(frame) => {
                    let close = frame.map(|frame| tokio_tungstenite::tungstenite::protocol::CloseFrame {
                        code: tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::from(frame.code),
                        reason: frame.reason.as_str().into(),
                    });
                    let _ = upstream_tx.send(UpstreamMessage::Close(close)).await;
                    break;
                }
            }
        }
    };
    let upstream_to_client = async {
        loop {
            let Some(message) = upstream_rx.next().await else {
                break;
            };
            let Ok(message) = message else { break };
            match message {
                UpstreamMessage::Text(text) => {
                    if client_tx
                        .send(AxumMessage::Text(text.as_str().to_string().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                UpstreamMessage::Binary(bytes) => {
                    if client_tx
                        .send(AxumMessage::Binary(Bytes::from(bytes.to_vec())))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                UpstreamMessage::Ping(bytes) => {
                    let _ = client_tx
                        .send(AxumMessage::Ping(Bytes::from(bytes.to_vec())))
                        .await;
                }
                UpstreamMessage::Pong(bytes) => {
                    let _ = client_tx
                        .send(AxumMessage::Pong(Bytes::from(bytes.to_vec())))
                        .await;
                }
                UpstreamMessage::Close(frame) => {
                    let close = frame.map(|frame| axum::extract::ws::CloseFrame {
                        code: frame.code.into(),
                        reason: frame.reason.as_str().to_string().into(),
                    });
                    let _ = client_tx.send(AxumMessage::Close(close)).await;
                    break;
                }
                _ => {}
            }
        }
    };
    tokio::select! {
        _ = client_to_upstream => {}
        _ = upstream_to_client => {}
        _ = cancel.cancelled() => {}
    }
    let _ = client_tx.close().await;
    let _ = upstream_tx.close().await;
}

async fn proxy_handler(AxumState(runtime): AxumState<ProxyRuntime>, request: Request) -> Response {
    let instance = &runtime.instance;
    if instance.is_canceled() {
        return error_response(StatusCode::GONE, "proxy_closed");
    }
    if let Err(response) = validate_host_header(instance, request.headers()) {
        return response;
    }
    let websocket = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let method = request.method().clone();
    if let Err(response) = validate_request_origin(instance, request.headers(), &method, websocket)
    {
        return response;
    }
    let path = request.uri().path().to_string();
    let query = request.uri().query().map(str::to_string);
    let (exchange_done, service_prefix, entry_pending) = instance
        .state
        .lock()
        .map(|state| {
            (
                state.exchange_done,
                state.service_prefix.clone(),
                state.entry_pending,
            )
        })
        .unwrap_or((false, None, false));
    let route = match map_route(
        instance,
        &path,
        query.as_deref(),
        &method,
        exchange_done,
        service_prefix.as_deref(),
        entry_pending,
    ) {
        Ok(route) => route,
        Err(response) => return response,
    };
    match route {
        MappedRoute::Exchange { upstream_path } => {
            exchange_request(&runtime, request, &upstream_path).await
        }
        MappedRoute::LaunchAsset { upstream_path } => {
            let url = match upstream_url(instance, &upstream_path) {
                Ok(url) => url,
                Err(response) => return response,
            };
            let headers = request_headers_for_upstream(instance, request.headers(), false);
            let send = instance
                .client
                .request(method.clone(), url)
                .headers(headers)
                .send();
            let upstream = tokio::select! {
                _ = instance.cancel.cancelled() => return error_response(StatusCode::GATEWAY_TIMEOUT, "timeout"),
                result = send => result,
            };
            match upstream {
                Ok(upstream) => {
                    let status = upstream.status();
                    let mut out = HeaderMap::new();
                    for (name, value) in upstream.headers().iter() {
                        let lower = name.as_str().to_ascii_lowercase();
                        if is_hop_by_hop(&lower)
                            || lower == "content-length"
                            || lower == "set-cookie"
                        {
                            continue;
                        }
                        if let (Ok(header_name), Ok(header_value)) = (
                            HeaderName::from_bytes(name.as_str().as_bytes()),
                            HeaderValue::from_bytes(value.as_bytes()),
                        ) {
                            out.append(header_name, header_value);
                        }
                    }
                    let stream = upstream
                        .bytes_stream()
                        .map(|item| item.map_err(std::io::Error::other));
                    let mut response = Response::new(Body::from_stream(stream));
                    *response.status_mut() = status;
                    *response.headers_mut() = out;
                    response
                }
                Err(error) => {
                    let message = crate::lan::error_chain(&error);
                    let code = map_error_code(&message, None);
                    let status = if code == "certificate_untrusted" {
                        StatusCode::from_u16(495).unwrap_or(StatusCode::BAD_GATEWAY)
                    } else {
                        StatusCode::BAD_GATEWAY
                    };
                    error_response(status, code)
                }
            }
        }
        MappedRoute::App {
            upstream_path,
            is_entry,
        }
        | MappedRoute::ServiceRoot {
            upstream_path,
            is_entry,
        } => {
            if !exchange_done {
                return error_response(StatusCode::UNAUTHORIZED, "session_invalid");
            }
            if websocket {
                handle_websocket(&runtime, request, upstream_path).await
            } else {
                forward_http(&runtime, request, upstream_path, is_entry).await
            }
        }
    }
}

fn release_inner(manager: &AppProxyManager, request: &AppProxyReleaseRequest) -> bool {
    let Ok(mut map) = manager.inner.lock() else {
        return false;
    };
    let target = if let Some(handle) = request.handle.as_deref() {
        map.get(handle).and_then(|instance| {
            if request
                .node_id
                .as_deref()
                .is_some_and(|node| instance.node_id != node)
                || request
                    .generation
                    .is_some_and(|generation| instance.generation != generation)
                || request
                    .instance_id
                    .as_deref()
                    .is_some_and(|instance_id| instance.instance_id != instance_id)
                || request
                    .launch_seq
                    .is_some_and(|launch_seq| instance.launch_seq != launch_seq)
            {
                None
            } else {
                Some(handle.to_string())
            }
        })
    } else {
        let (Some(node_id), Some(generation), Some(instance_id), Some(launch_seq)) = (
            request.node_id.as_deref(),
            request.generation,
            request.instance_id.as_deref(),
            request.launch_seq,
        ) else {
            return false;
        };
        map.iter()
            .find(|(_, instance)| {
                instance.node_id == node_id
                    && instance.generation == generation
                    && instance.instance_id == instance_id
                    && instance.launch_seq == launch_seq
            })
            .map(|(handle, _)| handle.clone())
    };
    let Some(handle) = target else {
        return false;
    };
    if let Some(instance) = map.remove(&handle) {
        AppProxyManager::stop_instance(&instance);
        return true;
    }
    false
}

#[tauri::command]
pub fn app_proxy_create(
    app: AppHandle,
    manager: tauri::State<'_, AppProxyManager>,
    request: AppProxyCreateRequest,
) -> Result<AppProxyInfo, String> {
    if request.node_id.trim().is_empty()
        || request.instance_id.trim().is_empty()
        || request.instance_id.len() > 128
        || request.app_key.trim().is_empty()
    {
        return Err("invalid app proxy request".into());
    }
    let node = validate_node_base(&app, &request.node_base)?;
    let app_prefix = parse_app_key(&request.app_key)?;
    let ui_type = request
        .ui_type
        .as_deref()
        .unwrap_or("static")
        .trim()
        .to_ascii_lowercase();
    let client = crate::lan::build_client(node.ca_pem.as_deref(), None, CONNECT_TIMEOUT)?;
    let ws_connector = crate::lan::build_tls_connector(node.ca_pem.as_deref())?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("bind app proxy listener: {error}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("configure app proxy listener: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| format!("app proxy listener address: {error}"))?
        .port();
    let local_origin = format!("http://127.0.0.1:{port}");
    let local_authority = format!("127.0.0.1:{port}");
    let handle = format!("apx_{}", uuid::Uuid::new_v4().simple());
    // 24 random bytes -> 32-character hex-like URL-safe token; never a public
    // node label, just an unguessable local path segment.
    let token = random_token(24);
    let cancel = CancellationToken::new();
    let instance = Arc::new(ProxyInstance {
        handle: handle.clone(),
        node_id: request.node_id.clone(),
        generation: request.generation,
        instance_id: request.instance_id.clone(),
        launch_seq: request.launch_seq,
        app_prefix,
        ui_type,
        token: token.clone(),
        local_origin: local_origin.clone(),
        local_authority,
        node,
        client,
        ws_connector,
        cancel: cancel.clone(),
        state: Mutex::new(InstanceState {
            cookies: Vec::new(),
            session_id: None,
            service_prefix: None,
            exchange_done: false,
            entry_pending: false,
            loaded: false,
            failed: None,
            phase: "establishing",
        }),
        server_task: Mutex::new(None),
    });
    // Replace only an older launch sequence of the same instance in the same
    // connection generation; a late older create can never supersede a newer
    // launch.
    {
        let mut map = manager
            .inner
            .lock()
            .map_err(|_| "app proxy lock poisoned".to_string())?;
        let stale: Vec<String> = map
            .iter()
            .filter(|(_, existing)| {
                existing.instance_id == request.instance_id
                    && existing.generation == request.generation
            })
            .filter_map(|(key, existing)| {
                (existing.launch_seq > request.launch_seq).then(|| key.clone())
            })
            .collect();
        if !stale.is_empty() {
            return Err("stale_launch_sequence".into());
        }
        let previous: Vec<String> = map
            .iter()
            .filter(|(_, existing)| {
                existing.instance_id == request.instance_id
                    && existing.generation == request.generation
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in previous {
            if let Some(old) = map.remove(&key) {
                AppProxyManager::stop_instance(&old);
            }
        }
        map.insert(handle.clone(), instance.clone());
    }
    let runtime = ProxyRuntime {
        app: app.clone(),
        instance: instance.clone(),
    };
    let router = Router::new()
        .fallback(any(proxy_handler))
        .with_state(runtime);
    let server_cancel = cancel.clone();
    let task = tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(_) => return,
        };
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            server_cancel.cancelled().await;
        });
        let _ = server.await;
    });
    if let Ok(mut slot) = instance.server_task.lock() {
        *slot = Some(task);
    }
    spawn_handshake_timeout(app.clone(), instance.clone());
    Ok(AppProxyInfo {
        handle,
        launch_url: format!("{local_origin}/n/{token}/apps/__launch"),
    })
}

#[tauri::command]
pub fn app_proxy_release(
    manager: tauri::State<'_, AppProxyManager>,
    request: AppProxyReleaseRequest,
) -> bool {
    release_inner(&manager, &request)
}

#[tauri::command]
pub fn app_proxy_clear(
    manager: tauri::State<'_, AppProxyManager>,
    generation: Option<u64>,
    node_id: Option<String>,
) -> usize {
    let mut removed = Vec::new();
    if let Ok(mut map) = manager.inner.lock() {
        let handles: Vec<String> = map
            .iter()
            .filter(|(_, instance)| {
                let other_generation = generation.is_some_and(|value| instance.generation != value);
                let other_node = node_id
                    .as_deref()
                    .is_some_and(|value| instance.node_id != value);
                if generation.is_none() && node_id.is_none() {
                    true
                } else {
                    other_generation || other_node
                }
            })
            .map(|(handle, _)| handle.clone())
            .collect();
        for handle in handles {
            if let Some(instance) = map.remove(&handle) {
                removed.push(instance);
            }
        }
    }
    for instance in &removed {
        AppProxyManager::stop_instance(instance);
    }
    removed.len()
}

/// Exposed helper so the main window close/exit path can drop every listener.
pub fn clear_all_from_app(app: &AppHandle) {
    if let Some(manager) = app.try_state::<AppProxyManager>() {
        manager.clear_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_http_node_base_accepts_sidecar_origin_only() {
        let ok = url::Url::parse("http://127.0.0.1:18789").unwrap();
        let node = validate_loopback_http_base(&ok).unwrap();
        assert_eq!(node.base, "http://127.0.0.1:18789");
        assert_eq!(node.browser_origin, "http://127.0.0.1:18789");
        assert_eq!(node.host_header, "127.0.0.1:18789");
        assert!(node.ca_pem.is_none());
        for bad in [
            "http://127.0.0.1",
            "http://localhost:18789",
            "http://192.168.1.9:18789",
            "http://127.0.0.1:18789/apps",
            "https://127.0.0.1:18789",
        ] {
            let parsed = url::Url::parse(bad).unwrap();
            assert!(
                validate_loopback_http_base(&parsed).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn relay_node_base_requires_exact_domain_and_single_label() {
        let ok = url::Url::parse("https://chat-nodes.example.com/n/abc-1").unwrap();
        assert_eq!(
            validate_relay_base(&ok, "chat-nodes.example.com").unwrap(),
            (
                "https://chat-nodes.example.com/n/abc-1".to_string(),
                "https://chat-nodes.example.com".to_string(),
                "/n/abc-1".to_string()
            )
        );
        for bad in [
            "https://evil.example/n/abc",
            "https://chat-nodes.example.com/n/abc/extra",
            "https://chat-nodes.example.com/apps/__launch",
            "https://chat-nodes.example.com/n/BAD",
            "http://chat-nodes.example.com/n/abc",
            "https://chat-nodes.example.com:8443/n/abc",
        ] {
            let parsed = url::Url::parse(bad).unwrap();
            assert!(
                validate_relay_base(&parsed, "chat-nodes.example.com").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn app_key_derives_controlled_prefix_and_rejects_escapes() {
        assert_eq!(
            parse_app_key("release:terminal").unwrap(),
            "/apps/release/terminal"
        );
        assert_eq!(
            parse_app_key("dev:7:demo-app").unwrap(),
            "/apps/dev/7/demo-app"
        );
        for bad in [
            "release:",
            "release:../x",
            "release:a/b",
            "dev:0:demo",
            "dev:7:",
            "dev:x:demo",
            "other:demo",
        ] {
            assert!(parse_app_key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn proxy_paths_reject_traversal_and_encoded_separators() {
        assert!(validate_path_segments("/n/abc/apps/release/demo/ui/index.html").is_ok());
        for bad in [
            "//evil",
            "/n/abc/apps/../api/meta",
            "/n/abc/apps/%2e%2e/api/meta",
            "/n/abc\\apps/x",
            "/n/abc/apps/x%5c",
            "/n/abc/apps/a//b",
            "relative",
        ] {
            assert!(validate_path_segments(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn cookie_parser_accepts_only_matching_app_path() {
        assert_eq!(
            parse_xg_app_cookie(
                "xg_app_a=as_value; Path=/apps/release/demo; HttpOnly; Secure; SameSite=None",
                "",
                "/apps/release/demo"
            )
            .as_deref(),
            Some("xg_app_a=as_value")
        );
        assert_eq!(
            parse_xg_app_cookie(
                "xg_app_a=as_value; Path=/n/abc/apps/release/demo; HttpOnly; Secure",
                "/n/abc",
                "/apps/release/demo"
            )
            .as_deref(),
            Some("xg_app_a=as_value")
        );
        assert!(parse_xg_app_cookie(
            "xg_app_a=as_value; Path=/apps/release/other; HttpOnly",
            "",
            "/apps/release/demo"
        )
        .is_none());
        assert!(parse_xg_app_cookie(
            "xg_app_a=as_value; Path=/apps/release/demo; Domain=chat-nodes.example.com",
            "",
            "/apps/release/demo"
        )
        .is_none());
        assert!(parse_xg_app_cookie(
            "other=value; Path=/apps/release/demo",
            "",
            "/apps/release/demo"
        )
        .is_none());
    }

    #[test]
    fn redirect_rewrite_maps_service_ui_to_controlled_subtree() {
        assert_eq!(
            rewrite_redirect_url(
                "/apps/release/demo/ui/ui/index.html?x=1#frag",
                "/apps/release/demo",
                "static"
            )
            .unwrap(),
            (
                "/apps/release/demo/ui/ui/index.html?x=1#frag".to_string(),
                None
            )
        );
        assert_eq!(
            rewrite_redirect_url(
                "/apps/dev/7/demo/ui?ptyAccess=abc",
                "/apps/dev/7/demo",
                "url"
            )
            .unwrap(),
            (
                "/apps/dev/7/demo/service/?ptyAccess=abc".to_string(),
                Some("/apps/dev/7/demo/service".to_string())
            )
        );
        for bad in [
            "/api/meta",
            "/apps/release/other/ui",
            "/apps/release/demo/../other/ui",
            "https://evil.example/apps/release/demo/ui",
            "//evil.example/apps/release/demo/ui",
        ] {
            assert!(
                rewrite_redirect_url(bad, "/apps/release/demo", "static").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn launch_prefix_feature_matches_local_instance_token() {
        assert_eq!(
            xgrass_relay_protocol::launch_apps_prefix("/n/inst/apps/__launch"),
            "/n/inst"
        );
    }

    #[test]
    fn first_document_after_exchange_is_the_only_entry_request() {
        // Regression: every follow-up CSS/API request used to count as the
        // launch entry, so a 404 favicon could fail a successful page load.
        let app_prefix = "/apps/release/demo".to_string();
        let token = "tok".to_string();
        let instance = ProxyInstance {
            handle: "apx".into(),
            node_id: "n".into(),
            generation: 1,
            instance_id: "i".into(),
            launch_seq: 1,
            app_prefix: app_prefix.clone(),
            ui_type: "static".into(),
            token: token.clone(),
            local_origin: "http://127.0.0.1:9".into(),
            local_authority: "127.0.0.1:9".into(),
            node: NodeBase {
                base: "https://192.168.1.9:3443".into(),
                url: url::Url::parse("https://192.168.1.9:3443").unwrap(),
                host_header: "192.168.1.9:3443".into(),
                browser_origin: "https://192.168.1.9:3443".into(),
                ca_pem: None,
            },
            client: reqwest::Client::new(),
            ws_connector: None,
            cancel: CancellationToken::new(),
            state: Mutex::new(InstanceState {
                cookies: Vec::new(),
                session_id: None,
                service_prefix: None,
                exchange_done: true,
                entry_pending: true,
                loaded: false,
                failed: None,
                phase: "loading",
            }),
            server_task: Mutex::new(None),
        };
        let first = map_route(
            &instance,
            "/n/tok/apps/release/demo/ui/ui/index.html",
            None,
            &Method::GET,
            true,
            None,
            true,
        )
        .unwrap();
        match first {
            MappedRoute::App { is_entry, .. } => assert!(is_entry),
            other => panic!("expected app entry, got {other:?}"),
        }
        let asset = map_route(
            &instance,
            "/n/tok/apps/release/demo/ui/style.css",
            None,
            &Method::GET,
            true,
            None,
            false,
        )
        .unwrap();
        match asset {
            MappedRoute::App { is_entry, .. } => assert!(!is_entry),
            other => panic!("expected non-entry app route, got {other:?}"),
        }
    }
}
