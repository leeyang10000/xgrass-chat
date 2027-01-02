//! Loopback AppGateway shared by both shells. It listens on its own
//! `127.0.0.1:0` port (never the chat server's origin), writes the actual port
//! to `release_root/.gateway-port`, serves static app UIs / validates URL UIs
//! and accepts token-authenticated app messages into `AppInbox`.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, Stream, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio_stream::wrappers::BroadcastStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tokio_util::sync::CancellationToken;

use crate::catalog::{submit_message_inner, AppManager, CachedUiFile, InstalledApp, ManagerInner};
use crate::error::{codes, AppError};
use crate::manifest::{self, UiKind};
use crate::types::{AppKey, AppMessageInput, HostSettingsView};
use crate::ui_state::{self, UiStatePut, UpdateError};

const MAX_MESSAGE_BODY: usize = 256 * 1024;
const MAX_UI_FILE_BYTES: u64 = 64 * 1024 * 1024;
const UI_FILE_CACHE_MAX: usize = 256;
const UI_CACHE_CONTROL: &str = "private, no-cache";

#[derive(Clone)]
struct GatewayState {
    inner: Arc<ManagerInner>,
}

impl AppManager {
    /// Bind the loopback gateway if it is not running yet. Returns the port.
    pub async fn start_gateway(self: &Arc<Self>) -> Result<u16, AppError> {
        if let Some(port) = self.gateway_port() {
            return Ok(port);
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|error| AppError::new(codes::GATEWAY, format!("bind app gateway: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| {
                AppError::new(codes::GATEWAY, format!("app gateway address: {error}"))
            })?
            .port();
        let state = GatewayState {
            inner: self.inner.clone(),
        };
        let router = gateway_router(state);
        let cancel = CancellationToken::new();
        let cancel_task = cancel.clone();
        let join = tokio::spawn(async move {
            let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                cancel_task.cancelled().await;
            });
            if let Err(error) = server.await {
                tracing::warn!("app gateway stopped: {error}");
            }
        });
        self.register_gateway_handle(port, cancel, join);
        let release_root = self.release_root();
        if let Err(error) = write_gateway_port(&release_root, port) {
            // Roll back the listener on port-file failure.
            if let Some((cancel, join)) = self.take_gateway_handle() {
                cancel.cancel();
                let _ = join.await;
            }
            return Err(error);
        }
        Ok(port)
    }
}

fn write_gateway_port(release_root: &std::path::Path, port: u16) -> Result<(), AppError> {
    let temp = release_root.join(format!(
        ".gateway-port.tmp-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::write(&temp, format!("{port}\n"))
        .map_err(|error| AppError::io("write gateway port file", error))?;
    let target = release_root.join(".gateway-port");
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&temp, &target).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        AppError::io("commit gateway port file", error)
    })
}

fn gateway_router(state: GatewayState) -> Router {
    Router::new()
        .route("/apps/release/{id}/ui", get(ui_release_root))
        .route("/apps/release/{id}/ui/", get(ui_release_root))
        .route("/apps/release/{id}/ui/{*path}", get(ui_release_path))
        .route("/apps/release/{id}/pty", get(pty_release))
        .route(
            "/apps/release/{id}/pty/sessions",
            get(pty_sessions_release).post(pty_create_release),
        )
        .route(
            "/apps/release/{id}/pty/sessions/{session_id}",
            delete(pty_delete_release),
        )
        .route(
            "/apps/release/{id}/host/settings",
            get(host_settings_release),
        )
        .route(
            "/apps/release/{id}/host/settings/events",
            get(host_settings_events_release),
        )
        .route(
            "/apps/release/{id}/host/state",
            get(host_state_get_release).put(host_state_put_release),
        )
        .route(
            "/apps/release/{id}/host/activity/events",
            get(activity_events_release),
        )
        .route(
            "/apps/release/{id}/messages",
            post(message_release).options(preflight),
        )
        // Host capability routes. Builtin app id equals the capability name.
        // Relay forwards `x-{id}-access` for `GET …/focus` and `{METHOD}
        // …/{id}/{id}/{+rest}` by that convention; register new builtins the
        // same way. These routes sit before `/ui/{*path}` so they never fall
        // through to static files or service proxies.
        .route("/apps/release/{id}/focus", get(focus_release))
        .route(
            "/apps/release/{id}/browser/stream",
            get(browser_stream_release),
        )
        .route(
            "/apps/release/{id}/browser/tabs",
            get(browser_tabs_release).post(browser_tabs_create_release),
        )
        .route(
            "/apps/release/{id}/browser/tabs/{tab_id}",
            delete(browser_tab_delete_release),
        )
        // App-owned UI APIs: `/apps/release/{id}/{id}/…` is proxied to the
        // app's default service. Native executors (pty/browser) stay above.
        .route("/apps/release/{id}/{cap}", any(cap_proxy_release_root))
        .route(
            "/apps/release/{id}/{cap}/{*path}",
            any(cap_proxy_release_path),
        )
        .route("/apps/dev/{task_id}/{id}/ui", get(ui_dev_root))
        .route("/apps/dev/{task_id}/{id}/ui/", get(ui_dev_root))
        .route("/apps/dev/{task_id}/{id}/ui/{*path}", get(ui_dev_path))
        .route("/apps/dev/{task_id}/{id}/pty", get(pty_dev))
        .route(
            "/apps/dev/{task_id}/{id}/pty/sessions",
            get(pty_sessions_dev).post(pty_create_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/pty/sessions/{session_id}",
            delete(pty_delete_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/host/settings",
            get(host_settings_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/host/settings/events",
            get(host_settings_events_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/host/state",
            get(host_state_get_dev).put(host_state_put_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/host/activity/events",
            get(activity_events_dev),
        )
        .route(
            "/apps/dev/{task_id}/{id}/messages",
            post(message_dev).options(preflight),
        )
        .route("/apps/release/{id}/service", any(service_release_root))
        .route("/apps/release/{id}/service/", any(service_release_root))
        .route(
            "/apps/release/{id}/service/{*path}",
            any(service_release_path),
        )
        .route("/apps/dev/{task_id}/{id}/service", any(service_dev_root))
        .route("/apps/dev/{task_id}/{id}/service/", any(service_dev_root))
        .route(
            "/apps/dev/{task_id}/{id}/service/{*path}",
            any(service_dev_path),
        )
        // Generic service proxy used by new apps: the UI always accesses its
        // own service same-origin from the gateway. Declared MCP paths are
        // blocked inside the proxy.
        .route("/service/{id}/{service_id}", any(top_service_release_root))
        .route(
            "/service/{id}/{service_id}/{*path}",
            any(top_service_release_path),
        )
        .route(
            "/service/dev/{task_id}/{id}/{service_id}",
            any(top_service_dev_root),
        )
        .route(
            "/service/dev/{task_id}/{id}/{service_id}/{*path}",
            any(top_service_dev_path),
        )
        // Authenticated internal HTTP MCP bridge (worker only; never reached
        // through /service or the app UI/relay).
        .route(
            "/internal/mcp/v1/release/{id}/{server}",
            any(internal_mcp_release),
        )
        .route(
            "/internal/mcp/v1/dev/{task_id}/{id}/{server}",
            any(internal_mcp_dev),
        )
        // Versioned outbound Host API for app services (service token auth).
        .route("/internal/host-api/v1/{capability}", any(host_api_route))
        .fallback(not_found)
        .with_state(state)
}

/// The one iframe URL the UI may use. Static UIs point at their manifest
/// entry path; URL UIs point at the gateway route which redirects to the
/// manifest-validated loopback target.
pub(crate) fn ui_url(port: u16, app: &InstalledApp) -> Result<String, AppError> {
    let base = match app.key {
        AppKey::Release { ref id } => {
            format!("http://127.0.0.1:{port}/apps/release/{id}/ui")
        }
        AppKey::Dev { task_id, ref id } => {
            format!("http://127.0.0.1:{port}/apps/dev/{task_id}/{id}/ui")
        }
    };
    match app.manifest.ui.kind {
        UiKind::Url => {
            manifest::validate_loopback_url(&app.manifest.ui.entry, "ui.entry")?;
            Ok(base)
        }
        UiKind::Static => {
            let entry = manifest::validate_relative(&app.manifest.ui.entry, "ui.entry")?;
            let encoded = entry
                .components()
                .filter_map(|component| match component {
                    std::path::Component::Normal(part) => {
                        Some(percent_encode(&part.to_string_lossy()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/");
            Ok(format!("{base}/{encoded}"))
        }
    }
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn key_for(channel: &str, task_id: Option<i64>, id: &str) -> Result<AppKey, AppError> {
    match channel {
        "release" => Ok(AppKey::release(id)),
        "dev" => {
            let task_id = task_id.ok_or_else(|| {
                AppError::new(codes::INVALID_ARGUMENTS, "dev route requires a task id")
            })?;
            Ok(AppKey::dev(task_id, id))
        }
        other => Err(AppError::new(
            codes::INVALID_CHANNEL,
            format!("unknown app channel {other:?}"),
        )),
    }
}

fn app_for_route(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    require_running: bool,
) -> Result<Arc<InstalledApp>, AppError> {
    let app = inner
        .apps
        .read()
        .expect("apps lock")
        .get(key)
        .cloned()
        .ok_or_else(|| AppError::new(codes::UNKNOWN_APP, format!("unknown app {key}")))?;
    if require_running
        && !inner
            .running
            .lock()
            .expect("running lock")
            .contains_key(key)
    {
        return Err(AppError::new(
            codes::APP_STOPPED,
            format!("app {key} is not running"),
        ));
    }
    Ok(app)
}

async fn ui_release_root(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    serve_ui_root(state, key_for("release", None, &id), &headers).await
}

async fn ui_release_path(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    serve_ui_path(state, key_for("release", None, &id), path, &headers).await
}

async fn ui_dev_root(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    serve_ui_root(state, dev_key(&task_id, &id), &headers).await
}

async fn ui_dev_path(
    State(state): State<GatewayState>,
    Path((task_id, id, path)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    serve_ui_path(state, dev_key(&task_id, &id), path, &headers).await
}

fn dev_key(raw_task_id: &str, id: &str) -> Result<AppKey, AppError> {
    let task_id: i64 = raw_task_id.trim().parse().map_err(|_| {
        AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("dev route task id {raw_task_id:?} must be an integer"),
        )
    })?;
    key_for("dev", Some(task_id), id)
}

async fn serve_ui_root(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    headers: &HeaderMap,
) -> Response {
    match key {
        Ok(key) => match serve_ui(&state.inner, &key, None, headers).await {
            Ok(response) => response,
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

async fn serve_ui_path(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    path: String,
    headers: &HeaderMap,
) -> Response {
    match key {
        Ok(key) => match serve_ui(&state.inner, &key, Some(path), headers).await {
            Ok(response) => response,
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

fn service_public_base(key: &AppKey) -> String {
    match key {
        AppKey::Release { id } => format!("/apps/release/{id}/service"),
        AppKey::Dev { task_id, id } => format!("/apps/dev/{task_id}/{id}/service"),
    }
}

async fn serve_ui(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    requested: Option<String>,
    headers: &HeaderMap,
) -> Result<Response, AppError> {
    let app = app_for_route(inner, key, true)?;
    match app.manifest.ui.kind {
        UiKind::Url => {
            let target = app.manifest.ui.entry.trim();
            manifest::validate_loopback_url(target, "ui.entry")?;
            // Requests coming through the Harness app proxy (local desktop
            // sidecar or remote LAN/relay) redirect to the controlled service
            // subtree so a remote browser never follows a loopback URL. Direct
            // loopback gateway access keeps its historical absolute redirect.
            let proxied = headers
                .get("x-xgrass-app-proxy")
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.trim() == "1");
            let location_value = if proxied {
                format!("{}/", service_public_base(key))
            } else {
                target.to_string()
            };
            let location = HeaderValue::from_str(&location_value).map_err(|_| {
                AppError::invalid_manifest("ui.entry cannot be sent as a Location header")
            })?;
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::FOUND;
            let headers = response.headers_mut();
            headers.insert(header::LOCATION, location);
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            Ok(response)
        }
        UiKind::Static => {
            let if_none_match = headers.get(header::IF_NONE_MATCH).cloned();
            let inner = inner.clone();
            let key = key.clone();
            tokio::task::spawn_blocking(move || {
                serve_static_ui(&inner, &key, requested, if_none_match.as_ref())
            })
            .await
            .map_err(|_| AppError::new(codes::GATEWAY, "ui worker cancelled"))?
        }
    }
}

fn serve_static_ui(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    requested: Option<String>,
    if_none_match: Option<&HeaderValue>,
) -> Result<Response, AppError> {
    let app = app_for_route(inner, key, true)?;
    let requested_path = match requested {
        Some(path) if !path.trim_matches('/').is_empty() => {
            path.trim_start_matches('/').to_string()
        }
        _ => app.manifest.ui.entry.clone(),
    };
    let relative = manifest::validate_relative(&requested_path, "ui path")?;
    let cache_key = (key.as_string(), relative.to_string_lossy().into_owned());
    let app_dir = std::fs::canonicalize(&app.app_dir)
        .map_err(|error| AppError::io("resolve app directory", error))?;
    let candidate = app_dir.join(&relative);
    let canonical = match std::fs::canonicalize(&candidate) {
        Ok(path) => path,
        Err(_) => {
            return Err(AppError::new(
                codes::NOT_FOUND,
                format!("ui file {requested_path:?} was not found"),
            ))
        }
    };
    if !canonical.starts_with(&app_dir) || canonical == app_dir {
        return Err(AppError::new(
            codes::PATH_ESCAPE,
            "ui path escapes the app directory",
        ));
    }
    let meta = std::fs::metadata(&canonical).map_err(|error| {
        AppError::new(
            codes::NOT_FOUND,
            format!("ui file {requested_path:?} is not readable: {error}"),
        )
    })?;
    if !meta.is_file() {
        return Err(AppError::new(
            codes::NOT_FOUND,
            format!("ui path {requested_path:?} is not a file"),
        ));
    }
    if meta.len() > MAX_UI_FILE_BYTES {
        return Err(AppError::new(
            codes::PAYLOAD_TOO_LARGE,
            "ui file is too large to serve",
        ));
    }
    let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
    let len = meta.len();
    let cached = {
        let cache = inner.ui_files.lock().expect("ui file cache lock");
        cache.get(&cache_key).and_then(|entry| {
            (entry.mtime == mtime && entry.len == len).then(|| {
                (
                    entry.etag.clone(),
                    entry.mime,
                    Bytes::from(entry.bytes.clone()),
                )
            })
        })
    };
    let (etag, mime, bytes) = if let Some(hit) = cached {
        hit
    } else {
        let bytes =
            std::fs::read(&canonical).map_err(|error| AppError::io("read ui file", error))?;
        let mime = ui_mime(&canonical);
        let etag = ui_file_etag(mtime, len);
        {
            let mut cache = inner.ui_files.lock().expect("ui file cache lock");
            if cache.len() >= UI_FILE_CACHE_MAX {
                cache.clear();
            }
            cache.insert(
                cache_key,
                CachedUiFile {
                    etag: etag.clone(),
                    mime,
                    bytes: bytes.clone(),
                    mtime,
                    len,
                },
            );
        }
        (etag, mime, Bytes::from(bytes))
    };
    if if_none_match_hits(if_none_match, &etag) {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        fill_ui_headers(response.headers_mut(), mime, &etag);
        return Ok(response);
    }
    let mut response = Response::new(Body::from(bytes));
    fill_ui_headers(response.headers_mut(), mime, &etag);
    Ok(response)
}

fn ui_file_etag(mtime: SystemTime, len: u64) -> String {
    let nanos = mtime
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("\"{nanos:x}-{len:x}\"")
}

fn if_none_match_hits(header: Option<&HeaderValue>, etag: &str) -> bool {
    let Some(value) = header.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    value.split(',').any(|part| {
        let part = part.trim();
        part == "*"
            || part == etag
            || part
                .strip_prefix("W/")
                .is_some_and(|weak| weak.trim() == etag)
    })
}

fn fill_ui_headers(headers: &mut HeaderMap, mime: &'static str, etag: &str) {
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(UI_CACHE_CONTROL),
    );
    if let Ok(value) = HeaderValue::from_str(etag) {
        headers.insert(header::ETAG, value);
    }
}

fn ui_mime(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

struct PtyRoute {
    key: AppKey,
    host: Arc<dyn crate::pty::AppPtyHost>,
    cwd: std::path::PathBuf,
}

fn resolve_pty_route(
    inner: &Arc<ManagerInner>,
    key: Result<AppKey, AppError>,
) -> Result<PtyRoute, AppError> {
    let key = key?;
    let app = app_for_route(inner, &key, true)?;
    if !app.manifest.host.pty {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("app {key} does not expose a host PTY"),
        ));
    }
    let host = inner
        .pty
        .read()
        .expect("pty host lock")
        .clone()
        .ok_or_else(|| AppError::new(codes::GATEWAY, "host PTY bridge is not available"))?;
    let cwd = inner
        .config
        .read()
        .expect("app config lock")
        .workdir
        .clone();
    Ok(PtyRoute { key, host, cwd })
}

fn validate_pty_session_id(raw: Option<&str>) -> Result<String, AppError> {
    let value = raw.map(str::trim).unwrap_or_default();
    if value.is_empty() {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            "pty session query parameter is required",
        ));
    }
    if value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            "pty session id must be 1..=128 characters of ASCII letters, digits, '-' or '_'",
        ));
    }
    Ok(value.to_string())
}

fn validate_pty_owner(raw: Option<&str>) -> Result<Option<&'static str>, AppError> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some("user") => Ok(Some("user")),
        Some("worker") => Ok(Some("worker")),
        Some(other) => Err(AppError::new(
            codes::INVALID_ARGUMENTS,
            format!("unknown pty owner {other:?}; expected user or worker"),
        )),
    }
}

fn provided_pty_access<'a>(
    query: &'a std::collections::HashMap<String, String>,
    headers: &'a HeaderMap,
) -> Option<&'a str> {
    query.get("ptyAccess").map(String::as_str).or_else(|| {
        headers
            .get("x-pty-access")
            .and_then(|value| value.to_str().ok())
    })
}

fn require_pty_access(
    state: &GatewayState,
    route: &PtyRoute,
    query: &std::collections::HashMap<String, String>,
    headers: &HeaderMap,
) -> Result<(), AppError> {
    if crate::catalog::pty_access_valid(
        &state.inner,
        &route.key,
        provided_pty_access(query, headers),
    ) {
        Ok(())
    } else {
        Err(AppError::new(
            codes::UNAUTHORIZED,
            "missing or invalid pty access capability for this app instance",
        ))
    }
}

fn serve_pty_websocket(
    state: &GatewayState,
    key: Result<AppKey, AppError>,
    query: &std::collections::HashMap<String, String>,
    headers: &HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let route = match resolve_pty_route(&state.inner, key) {
        Ok(route) => route,
        Err(error) => return error_response(error),
    };
    let session_id = match validate_pty_session_id(query.get("session").map(String::as_str)) {
        Ok(session_id) => session_id,
        Err(error) => return error_response(error),
    };
    let owner = match validate_pty_owner(query.get("owner").map(String::as_str)) {
        Ok(owner) => owner,
        Err(error) => return error_response(error),
    };
    // New explicit-owner sockets are sensitive endpoints and require the
    // host-issued capability bound to this app run. The legacy no-owner user
    // socket keeps its documented behavior.
    if owner.is_some() {
        if let Err(error) = require_pty_access(state, &route, query, headers) {
            return error_response(error);
        }
    }
    let app_key = route.key.as_string();
    let session = match owner {
        None => route.host.user_session(&app_key, &session_id, &route.cwd),
        Some(owner) => route.host.existing_session(&app_key, owner, &session_id),
    };
    let session = match session {
        Ok(session) => session,
        Err(message) => {
            // Explicit owners require an existing session belonging to this
            // app; never create a replacement for a closed/exited target.
            let error = if owner.is_some() {
                AppError::new(codes::NOT_FOUND, message)
            } else {
                AppError::new(codes::SERVICE_FAILED, message)
            };
            return error_response(error);
        }
    };
    ws.on_upgrade(move |socket| handle_pty_socket(socket, session))
}

fn pty_sessions_response(
    state: &GatewayState,
    key: Result<AppKey, AppError>,
    query: &std::collections::HashMap<String, String>,
    headers: &HeaderMap,
) -> Response {
    let route = match resolve_pty_route(&state.inner, key) {
        Ok(route) => route,
        Err(error) => return error_response(error),
    };
    if query.get("view").map(String::as_str) == Some("all") {
        if let Err(error) = require_pty_access(state, &route, query, headers) {
            return error_response(error);
        }
        let sessions = route.host.list_sessions(&route.key.as_string());
        return (StatusCode::OK, Json(json!({ "sessions": sessions }))).into_response();
    }
    let sessions = route.host.list_user_sessions(&route.key.as_string());
    (StatusCode::OK, Json(json!({ "sessions": sessions }))).into_response()
}

fn pty_create_response(state: &GatewayState, key: Result<AppKey, AppError>) -> Response {
    let route = match resolve_pty_route(&state.inner, key) {
        Ok(route) => route,
        Err(error) => return error_response(error),
    };
    let session_id = format!("session-{}", uuid::Uuid::new_v4().simple());
    let app_key = route.key.as_string();
    match route.host.user_session(&app_key, &session_id, &route.cwd) {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "sessionId": session_id, "sessions": route.host.list_user_sessions(&app_key) })),
        )
            .into_response(),
        Err(message) => error_response(AppError::new(codes::SERVICE_FAILED, message)),
    }
}

fn pty_delete_response(
    state: &GatewayState,
    key: Result<AppKey, AppError>,
    session_id: String,
    query: &std::collections::HashMap<String, String>,
    headers: &HeaderMap,
) -> Response {
    let route = match resolve_pty_route(&state.inner, key) {
        Ok(route) => route,
        Err(error) => return error_response(error),
    };
    let session_id = match validate_pty_session_id(Some(&session_id)) {
        Ok(session_id) => session_id,
        Err(error) => return error_response(error),
    };
    let owner = match validate_pty_owner(query.get("owner").map(String::as_str)) {
        Ok(owner) => owner,
        Err(error) => return error_response(error),
    };
    if owner.is_some() {
        if let Err(error) = require_pty_access(state, &route, query, headers) {
            return error_response(error);
        }
    }
    let app_key = route.key.as_string();
    let closed = match owner {
        None => route.host.close_session(&app_key, "user", &session_id),
        Some(owner) => route.host.close_session(&app_key, owner, &session_id),
    };
    if closed {
        (
            StatusCode::OK,
            Json(json!({
                "closed": true,
                "sessions": route.host.list_user_sessions(&app_key),
            })),
        )
            .into_response()
    } else {
        error_response(AppError::new(
            codes::NOT_FOUND,
            format!("unknown pty session {session_id:?}"),
        ))
    }
}

async fn pty_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    serve_pty_websocket(&state, key_for("release", None, &id), &query, &headers, ws)
}

async fn pty_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    serve_pty_websocket(&state, dev_key(&task_id, &id), &query, &headers, ws)
}

async fn pty_sessions_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    pty_sessions_response(&state, key_for("release", None, &id), &query, &headers)
}

async fn pty_sessions_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    pty_sessions_response(&state, dev_key(&task_id, &id), &query, &headers)
}

async fn pty_create(state: GatewayState, key: Result<AppKey, AppError>) -> Response {
    // PTY creation performs blocking OS calls (openpty/ConPTY, shell spawn);
    // keep it off Tokio worker threads so a slow spawn cannot stall the gateway.
    match tokio::task::spawn_blocking(move || pty_create_response(&state, key)).await {
        Ok(response) => response,
        Err(error) => error_response(AppError::new(
            codes::GATEWAY,
            format!("pty creation task failed: {error}"),
        )),
    }
}

async fn pty_create_release(State(state): State<GatewayState>, Path(id): Path<String>) -> Response {
    pty_create(state, key_for("release", None, &id)).await
}

async fn pty_create_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
) -> Response {
    pty_create(state, dev_key(&task_id, &id)).await
}

async fn pty_delete_release(
    State(state): State<GatewayState>,
    Path((id, session_id)): Path<(String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    pty_delete_response(
        &state,
        key_for("release", None, &id),
        session_id,
        &query,
        &headers,
    )
}

async fn pty_delete_dev(
    State(state): State<GatewayState>,
    Path((task_id, id, session_id)): Path<(String, String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    pty_delete_response(&state, dev_key(&task_id, &id), session_id, &query, &headers)
}

async fn handle_pty_socket(mut socket: WebSocket, session: Arc<dyn crate::pty::AppPtySession>) {
    let mut attachment = session.attach();
    let snapshot = json!({
        "type": "raw_snapshot",
        "data": attachment.snapshot,
        "truncated": attachment.truncated,
    });
    if socket
        .send(Message::Text(snapshot.to_string().into()))
        .await
        .is_err()
    {
        return;
    }
    let mut pending = Vec::new();
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                            let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or_default();
                            match kind {
                                "input" => {
                                    let data = value
                                        .get("data")
                                        .or_else(|| value.get("text"))
                                        .and_then(|v| v.as_str())
                                        .unwrap_or_default();
                                    let _ = session.write_text(data);
                                }
                                "resize" => {
                                    let cols = value.get("cols").and_then(|v| v.as_u64()).unwrap_or(80);
                                    let rows = value.get("rows").and_then(|v| v.as_u64()).unwrap_or(24);
                                    let _ = session.resize(
                                        cols.clamp(2, 500) as u16,
                                        rows.clamp(1, 500) as u16,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Ok(Message::Binary(_))) => {}
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
            output = attachment.output.recv() => {
                match output {
                    Some(crate::pty::AppPtyOutput::Data(bytes)) => {
                        let text = decode_utf8_stream(&mut pending, &bytes);
                        if !text.is_empty() {
                            let message = json!({ "type": "data", "data": text });
                            if socket
                                .send(Message::Text(message.to_string().into()))
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                    Some(crate::pty::AppPtyOutput::Exit) => {
                        let tail = drain_utf8(&mut pending);
                        if !tail.is_empty() {
                            let message = json!({ "type": "data", "data": tail });
                            let _ = socket
                                .send(Message::Text(message.to_string().into()))
                                .await;
                        }
                        let _ = socket
                            .send(Message::Text(json!({ "type": "exit" }).to_string().into()))
                            .await;
                        break;
                    }
                    None => break,
                }
            }
        }
    }
}

/// Decode a raw byte stream into text without corrupting multi-byte UTF-8
/// sequences split across chunks.
fn decode_utf8_stream(pending: &mut Vec<u8>, bytes: &[u8]) -> String {
    pending.extend_from_slice(bytes);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    if let Ok(text) = std::str::from_utf8(&pending[..valid]) {
                        out.push_str(text);
                    }
                    pending.drain(..valid);
                }
                match error.error_len() {
                    Some(invalid) => {
                        out.push('\u{FFFD}');
                        pending.drain(..invalid);
                    }
                    None => break,
                }
            }
        }
    }
    out
}

fn drain_utf8(pending: &mut Vec<u8>) -> String {
    if pending.is_empty() {
        return String::new();
    }
    let text = String::from_utf8_lossy(pending).into_owned();
    pending.clear();
    text
}

fn current_host_settings(inner: &Arc<ManagerInner>) -> HostSettingsView {
    if let Some(view) = inner
        .host_settings
        .read()
        .expect("host settings lock")
        .clone()
    {
        return view;
    }
    let workdir = inner
        .config
        .read()
        .expect("app config lock")
        .workdir
        .to_string_lossy()
        .into_owned();
    HostSettingsView {
        locale: "zh".into(),
        theme: "dark".into(),
        palette: "neutral".into(),
        font_size: 13,
        workdir,
        color_scheme: "dark".into(),
    }
}

fn settings_event(view: HostSettingsView) -> Event {
    let data = serde_json::to_string(&view).unwrap_or_else(|_| "{}".into());
    Event::default().event("settings").data(data)
}

fn host_settings_for_route(
    inner: &Arc<ManagerInner>,
    key: Result<AppKey, AppError>,
) -> Result<HostSettingsView, AppError> {
    let key = key?;
    app_for_route(inner, &key, true)?;
    Ok(current_host_settings(inner))
}

fn host_settings_events_for_route(
    inner: &Arc<ManagerInner>,
    key: Result<AppKey, AppError>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, AppError> {
    let key = key?;
    app_for_route(inner, &key, true)?;
    // Subscribe before reading the snapshot so an update published between
    // the two cannot be missed.
    let receiver = inner.host_settings_tx.subscribe();
    let current = current_host_settings(inner);
    let first =
        futures_util::stream::once(async move { Ok::<Event, Infallible>(settings_event(current)) });
    let updates = BroadcastStream::new(receiver).filter_map(|result| async move {
        result
            .ok()
            .map(|view| Ok::<Event, Infallible>(settings_event(view)))
    });
    Ok(Sse::new(first.chain(updates)).keep_alive(KeepAlive::default()))
}

async fn host_settings_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
) -> Response {
    match host_settings_for_route(&state.inner, key_for("release", None, &id)) {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(error) => error_response(error),
    }
}

async fn host_settings_events_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
) -> Response {
    match host_settings_events_for_route(&state.inner, key_for("release", None, &id)) {
        Ok(stream) => stream.into_response(),
        Err(error) => error_response(error),
    }
}

async fn host_settings_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
) -> Response {
    match host_settings_for_route(&state.inner, dev_key(&task_id, &id)) {
        Ok(view) => (StatusCode::OK, Json(view)).into_response(),
        Err(error) => error_response(error),
    }
}

async fn host_settings_events_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
) -> Response {
    match host_settings_events_for_route(&state.inner, dev_key(&task_id, &id)) {
        Ok(stream) => stream.into_response(),
        Err(error) => error_response(error),
    }
}

// ---------------------------------------------------------------------------
// Host UI state: `GET`/`PUT .../host/state` (per-app document on the host)

/// `application/json`, optionally followed by parameters such as `; charset=utf-8`.
fn is_json_content_type(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return false;
    };
    value.to_str().is_ok_and(|raw| {
        raw.split(';')
            .next()
            .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
    })
}

fn host_state_doc_response(status: StatusCode, doc: &ui_state::UiStateDoc) -> Response {
    host_state_json_response(
        status,
        serde_json::to_value(doc).unwrap_or_else(|_| json!({})),
    )
}

fn host_state_json_response(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn host_state_get(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    headers: HeaderMap,
) -> Response {
    let app = match key.and_then(|key| app_for_route(&state.inner, &key, true)) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_loopback_headers(&headers) {
        return host_error_response(error);
    }
    let dir = app.data_dir.clone();
    let label = app.key.to_string();
    match tokio::task::spawn_blocking(move || ui_state::load(&dir, &label)).await {
        Ok(doc) => host_state_doc_response(StatusCode::OK, &doc),
        Err(_) => host_error_response(AppError::new(codes::IO, "could not read ui state")),
    }
}

async fn host_state_put(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let app = match key.and_then(|key| app_for_route(&state.inner, &key, true)) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_loopback_headers(&headers) {
        return host_error_response(error);
    }
    if !is_json_content_type(&headers) {
        return host_error_response(AppError::new(
            codes::INVALID_INPUT,
            "Content-Type must be application/json",
        ));
    }
    let bytes: Bytes = match axum::body::to_bytes(body, ui_state::MAX_REQUEST_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return host_error_response(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("request body exceeds {} bytes", ui_state::MAX_REQUEST_BYTES),
            ))
        }
    };
    let put: UiStatePut = match ui_state::parse_put(&bytes) {
        Ok(put) => put,
        Err(error) => {
            return host_error_response(AppError::new(
                codes::INVALID_INPUT,
                format!("invalid ui state request: {error}"),
            ))
        }
    };
    let dir = app.data_dir.clone();
    let label = app.key.to_string();
    let outcome = tokio::task::spawn_blocking(move || ui_state::update(&dir, &label, &put)).await;
    match outcome {
        Ok(Ok(doc)) => host_state_doc_response(StatusCode::OK, &doc),
        Ok(Err(UpdateError::Conflict(current))) => host_state_json_response(
            StatusCode::CONFLICT,
            json!({
                "code": codes::CONFLICT,
                "message": "expectedRevision does not match the current revision",
                "revision": current.revision,
                "state": current.state,
            }),
        ),
        Ok(Err(UpdateError::Invalid(message))) => {
            host_error_response(AppError::new(codes::INVALID_INPUT, message))
        }
        Ok(Err(UpdateError::TooLarge(message))) => {
            host_error_response(AppError::new(codes::PAYLOAD_TOO_LARGE, message))
        }
        Ok(Err(UpdateError::Io)) | Err(_) => {
            host_error_response(AppError::new(codes::IO, "could not persist ui state"))
        }
    }
}

async fn host_state_get_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    host_state_get(state, key_for("release", None, &id), headers).await
}

async fn host_state_get_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    host_state_get(state, dev_key(&task_id, &id), headers).await
}

async fn host_state_put_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    host_state_put(state, key_for("release", None, &id), headers, body).await
}

async fn host_state_put_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    host_state_put(state, dev_key(&task_id, &id), headers, body).await
}

fn activity_events_for_route(
    inner: &Arc<ManagerInner>,
    key: Result<AppKey, AppError>,
    headers: &HeaderMap,
    query: &std::collections::HashMap<String, String>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, AppError> {
    let key = key?;
    app_for_route(inner, &key, true)?;
    let header_last = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let last = header_last
        .map(str::to_string)
        .or_else(|| query.get("lastEventId").cloned());
    let subscription = crate::activity::subscribe(inner, &key, last.as_deref())?;
    Ok(Sse::new(subscription).keep_alive(KeepAlive::default()))
}

async fn activity_events_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    match activity_events_for_route(
        &state.inner,
        key_for("release", None, &id),
        &headers,
        &query,
    ) {
        Ok(stream) => stream.into_response(),
        Err(error) => error_response(error),
    }
}

async fn activity_events_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    headers: HeaderMap,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    match activity_events_for_route(&state.inner, dev_key(&task_id, &id), &headers, &query) {
        Ok(stream) => stream.into_response(),
        Err(error) => error_response(error),
    }
}

async fn message_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_message(state, key_for("release", None, &id), headers, body).await
}

async fn message_dev(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    handle_message(state, dev_key(&task_id, &id), headers, body).await
}

async fn handle_message(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let key = match key {
        Ok(key) => key,
        Err(error) => return error_response(error),
    };
    let app = match app_for_route(&state.inner, &key, false) {
        Ok(app) => app,
        Err(error) => return error_response(error),
    };
    if let Err(error) = authorize(&app, &headers) {
        return error_response(error);
    }
    let bytes: Bytes = match axum::body::to_bytes(body, MAX_MESSAGE_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return error_response(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("message body exceeds {MAX_MESSAGE_BODY} bytes"),
            ))
        }
    };
    let input: AppMessageInput = match serde_json::from_slice(&bytes) {
        Ok(input) => input,
        Err(error) => {
            return error_response(AppError::new(
                codes::INVALID_ARGUMENTS,
                format!("invalid message JSON: {error}"),
            ))
        }
    };
    match submit_message_inner(&state.inner, &key, input) {
        Ok(record) => {
            let mut response = (
                StatusCode::ACCEPTED,
                Json(json!({ "ok": true, "id": record.id })),
            )
                .into_response();
            add_cors(&mut response);
            response
        }
        Err(error) => error_response(error),
    }
}

fn authorize(app: &InstalledApp, headers: &HeaderMap) -> Result<(), AppError> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim();
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(str::trim);
    match token {
        Some(token) if !token.is_empty() && token == app.tokens.message => Ok(()),
        _ => Err(AppError::new(
            codes::UNAUTHORIZED,
            "missing or invalid app bearer token",
        )),
    }
}

async fn preflight() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    add_cors(&mut response);
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("POST, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type"),
    );
    response
}

fn add_cors(response: &mut Response) {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
}

// ---------------------------------------------------------------------------
// Host capability routes: Browser, Library and focus intent

const MAX_HOST_BODY: usize = 2 * 1024 * 1024;
const MAX_WS_MESSAGE: usize = 32 * 1024;
const WS_AUTH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const FOCUS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

fn host_error_response(error: AppError) -> Response {
    use crate::error::codes as c;
    let status = match error.code.as_str() {
        c::UNAUTHORIZED => StatusCode::UNAUTHORIZED,
        c::NOT_FOUND | c::UNKNOWN_APP => StatusCode::NOT_FOUND,
        c::APP_STOPPED
        | c::ALREADY_EXISTS
        | c::CONFLICT
        | c::CONFIRM_REQUIRED
        | c::TAB_NOT_FOUND
        | c::STALE_REF
        | c::STALE_SUBSCRIPTION
        | c::USER_DENIED
        | c::USER_CONTROLLING
        | "USER_CONTROLLING"
        | c::BROWSER_BUSY
        | c::BROWSER_PROFILE_INCOMPATIBLE
        | c::BROWSER_RESTART_REQUIRED => StatusCode::CONFLICT,
        c::BROWSER_NOT_INSTALLED | "BROWSER_SANDBOX_FAILED" => StatusCode::FAILED_DEPENDENCY,
        c::BROWSER_START_TIMEOUT | c::BROWSER_EXITED => StatusCode::GATEWAY_TIMEOUT,
        c::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
        c::VALIDATION | c::EXTRACT_FAILED | c::UNSUPPORTED => StatusCode::UNPROCESSABLE_ENTITY,
        c::SERVICE_FAILED | c::IO | c::GATEWAY => StatusCode::INTERNAL_SERVER_ERROR,
        c::RATE_LIMITED => StatusCode::TOO_MANY_REQUESTS,
        _ => StatusCode::BAD_REQUEST,
    };
    let body = json!({ "code": error.code, "message": error.message });
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn require_trusted_host_app(inner: &Arc<ManagerInner>, app: &InstalledApp) -> Result<(), AppError> {
    let trusted = app.channel == crate::types::AppChannel::Release
        && app.task_id.is_none()
        && app.builtin
        && inner.trusted_builtin_ids.contains(&app.manifest.id)
        && crate::catalog::builtin_marker_valid(&app.root_dir, &app.manifest.id);
    if !trusted {
        return Err(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "app {} is not a trusted built-in release app for host capabilities",
                app.key
            ),
        ));
    }
    Ok(())
}

fn host_route_app(
    inner: &Arc<ManagerInner>,
    key: Result<AppKey, AppError>,
    kind: crate::host::AccessKind,
) -> Result<Arc<InstalledApp>, AppError> {
    let key = key?;
    let app = app_for_route(inner, &key, true)?;
    let declared = match kind {
        crate::host::AccessKind::Browser => app.manifest.host.browser,
        crate::host::AccessKind::Library => app.manifest.host.library,
        crate::host::AccessKind::Tasks => app.manifest.host.tasks,
        crate::host::AccessKind::Knowledge => app.manifest.host.knowledge,
        crate::host::AccessKind::Schedule => app.manifest.host.schedule,
        crate::host::AccessKind::Tts => app.manifest.host.tts,
    };
    if !declared {
        return Err(AppError::new(
            codes::NOT_FOUND,
            format!("app {key} does not expose a host {}", kind.as_str()),
        ));
    }
    require_trusted_host_app(inner, &app)?;
    Ok(app)
}

fn provided_access_header(headers: &HeaderMap, kind: crate::host::AccessKind) -> Option<&str> {
    headers
        .get(kind.header_name())
        .and_then(|value| value.to_str().ok())
}

/// Host/Origin must name the loopback gateway. Tokens alone are not enough
/// if a page is loaded under a rebound Host.
fn hostname_of(host: &str) -> &str {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    if let Some((name, port)) = host.rsplit_once(':') {
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            return name;
        }
    }
    host
}

fn is_loopback_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    matches!(hostname_of(&host), "127.0.0.1" | "localhost" | "::1")
}

fn is_loopback_origin(origin: &str) -> bool {
    let origin = origin.trim();
    if origin.eq_ignore_ascii_case("null") {
        // sandboxed file origins; host routes still require the access token
        return true;
    }
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .or_else(|| origin.strip_prefix("ws://"))
        .or_else(|| origin.strip_prefix("wss://"));
    let Some(rest) = rest else {
        return false;
    };
    let hostport = rest.split('/').next().unwrap_or(rest);
    is_loopback_host(hostport)
}

fn require_loopback_headers(headers: &HeaderMap) -> Result<(), AppError> {
    if let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    {
        if !is_loopback_host(host) {
            return Err(AppError::new(
                codes::UNAUTHORIZED,
                "host capability routes only accept the loopback gateway Host",
            ));
        }
    }
    if let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if !is_loopback_origin(origin) {
            return Err(AppError::new(
                codes::UNAUTHORIZED,
                "host capability routes only accept a loopback Origin",
            ));
        }
    }
    Ok(())
}

fn require_host_access(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    kind: crate::host::AccessKind,
    headers: &HeaderMap,
) -> Result<(), AppError> {
    require_loopback_headers(headers)?;
    if crate::catalog::host_access_valid(inner, key, kind, provided_access_header(headers, kind)) {
        Ok(())
    } else {
        Err(AppError::new(
            codes::UNAUTHORIZED,
            format!(
                "missing or invalid {} access capability for this app instance",
                kind.as_str()
            ),
        ))
    }
}

async fn focus_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let app =
        match crate::catalog::app_for_running_key(&state.inner, &key_for("release", None, &id)) {
            Ok(app) => app,
            Err(error) => return host_error_response(error),
        };
    let key = app.key.clone();
    if let Err(error) = require_trusted_host_app(&state.inner, &app) {
        return host_error_response(error);
    }
    let kind = if app.manifest.host.browser {
        crate::host::AccessKind::Browser
    } else if app.manifest.host.library {
        crate::host::AccessKind::Library
    } else if app.manifest.host.tasks {
        crate::host::AccessKind::Tasks
    } else if app.manifest.host.knowledge {
        crate::host::AccessKind::Knowledge
    } else if app.manifest.host.schedule {
        crate::host::AccessKind::Schedule
    } else if app.manifest.host.tts {
        crate::host::AccessKind::Tts
    } else {
        return host_error_response(AppError::new(
            codes::NOT_FOUND,
            format!("app {key} does not expose a host focus endpoint"),
        ));
    };
    if let Err(error) = require_host_access(&state.inner, &key, kind, &headers) {
        return host_error_response(error);
    }
    let after = query
        .get("after")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let wait = query
        .get("wait")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_millis)
        .unwrap_or(FOCUS_WAIT)
        .min(std::time::Duration::from_secs(25));
    let deadline = tokio::time::Instant::now() + wait;
    let mut access_rx = state.inner.host_access_tx.subscribe();
    let intent = loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break None;
        }
        tokio::select! {
            intent = crate::catalog::wait_focus_inner(&state.inner, &key, after, remaining) => {
                break intent;
            }
            changed = access_rx.recv() => {
                match changed {
                    Ok(changed) if changed == key => {
                        if let Err(error) = require_host_access(&state.inner, &key, kind, &headers) {
                            return host_error_response(error);
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if let Err(error) = require_host_access(&state.inner, &key, kind, &headers) {
                            return host_error_response(error);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break None,
                }
            }
        }
    };
    // Re-check the runtime capability and running instance before returning
    // data: the poll may have spanned a stop, restart or token rotation.
    if let Err(error) = require_host_access(&state.inner, &key, kind, &headers) {
        return host_error_response(error);
    }
    let body = match intent {
        Some(intent) => json!({
            "intent": {
                "seq": intent.seq,
                "kind": intent.kind,
                "id": intent.id,
            }
        }),
        None => json!({ "intent": null }),
    };
    let mut response = (StatusCode::OK, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn browser_tabs_response(
    state: &GatewayState,
    key: Result<AppKey, AppError>,
    headers: &HeaderMap,
    action: BrowserAction,
    tab_id: Option<String>,
    body: Option<Bytes>,
) -> Response {
    let app = match host_route_app(&state.inner, key, crate::host::AccessKind::Browser) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Browser,
        headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .browser_host
        .read()
        .expect("browser host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Browser bridge is not available",
        ));
    };
    let app_key = app.key.as_string();
    let result = tokio::spawn({
        let app_key = app_key.clone();
        async move {
            match action {
                BrowserAction::List => host.list_tabs(&app_key).await,
                BrowserAction::Create => {
                    let parsed = match body {
                        Some(bytes) if !bytes.is_empty() => {
                            match serde_json::from_slice::<Value>(&bytes) {
                                Ok(value) => value,
                                Err(error) => {
                                    return Err(AppError::new(
                                        codes::INVALID_ARGUMENTS,
                                        format!("invalid JSON body: {error}"),
                                    ))
                                }
                            }
                        }
                        _ => json!({}),
                    };
                    host.create_tab(&app_key, parsed).await
                }
                BrowserAction::Delete => {
                    let Some(tab_id) = tab_id else {
                        return Err(AppError::new(
                            codes::INVALID_ARGUMENTS,
                            "tab id is required",
                        ));
                    };
                    host.delete_tab(&app_key, &tab_id).await
                }
            }
        }
    })
    .await;
    let result = match result {
        Ok(result) => result,
        Err(error) => Err(AppError::new(
            codes::SERVICE_FAILED,
            format!("browser host task failed: {error}"),
        )),
    };
    match result {
        Ok(value) => {
            let mut response = (StatusCode::OK, Json(value)).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => host_error_response(error),
    }
}

enum BrowserAction {
    List,
    Create,
    Delete,
}

async fn browser_tabs_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    browser_tabs_response(
        &state,
        key_for("release", None, &id),
        &headers,
        BrowserAction::List,
        None,
        None,
    )
    .await
}

async fn browser_tabs_create_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let bytes = match axum::body::to_bytes(body, MAX_HOST_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return host_error_response(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                format!("request body exceeds {MAX_HOST_BODY} bytes"),
            ))
        }
    };
    browser_tabs_response(
        &state,
        key_for("release", None, &id),
        &headers,
        BrowserAction::Create,
        None,
        Some(bytes),
    )
    .await
}

async fn browser_tab_delete_release(
    State(state): State<GatewayState>,
    Path((id, tab_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    browser_tabs_response(
        &state,
        key_for("release", None, &id),
        &headers,
        BrowserAction::Delete,
        Some(tab_id),
        None,
    )
    .await
}

const BROWSER_WS_MESSAGES: [&str; 18] = [
    "subscribe",
    "resize",
    "navigate",
    "back",
    "forward",
    "reload",
    "pointer",
    "wheel",
    "key",
    "text",
    "takeControl",
    "releaseControl",
    "frameAck",
    "setVisible",
    "rtcOffer",
    "rtcIce",
    "rtcPresented",
    "rtcStop",
];

/// Fixed JPEG capability always advertised. WebRTC is supplied by the host
/// only when the node is built with the encoder and `XGRASS_BROWSER_WEBRTC=auto`.
const BROWSER_BINARY_CAPABILITY: &str = "binary-jpeg-v1";
#[allow(dead_code)]
const BROWSER_VISIBILITY_CAPABILITY: &str = "visibility-v1";
#[allow(dead_code)]
const BROWSER_WEBRTC_CAPABILITY: &str = "webrtc-v1";
const BROWSER_MAX_RTC_CANDIDATES: usize = 32;
const BROWSER_MAX_RTC_CANDIDATE_BYTES: usize = 2048;

fn is_allowed_browser_message(value: &Value) -> bool {
    let Some(kind) = value.get("type").and_then(Value::as_str) else {
        return false;
    };
    BROWSER_WS_MESSAGES.contains(&kind)
}

fn compact_string_field(value: &Value, key: &str, max_len: usize) -> bool {
    value
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty() && text.len() <= max_len)
}

fn valid_rtc_candidate(value: &Value) -> bool {
    match value {
        Value::String(text) => !text.is_empty() && text.len() <= BROWSER_MAX_RTC_CANDIDATE_BYTES,
        Value::Object(_) => value
            .get("candidate")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty() && text.len() <= BROWSER_MAX_RTC_CANDIDATE_BYTES),
        _ => false,
    }
}

/// One-way receive-only video offer: exactly one `m=video` section and no
/// audio/application (DataChannel) media sections.
pub(crate) fn validate_receive_only_video_sdp(sdp: &str) -> bool {
    if sdp.is_empty() || sdp.len() > MAX_WS_MESSAGE || !sdp.contains("v=0") {
        return false;
    }
    let mut media = Vec::new();
    let mut recv_only = false;
    let mut in_video = false;
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(kind) = line.strip_prefix("m=") {
            let kind = kind.split_whitespace().next().unwrap_or_default();
            media.push(kind);
            in_video = kind == "video";
            continue;
        }
        if !in_video {
            continue;
        }
        match line {
            "a=recvonly" => recv_only = true,
            "a=sendonly" | "a=sendrecv" => return false,
            _ => {}
        }
    }
    media == ["video"] && recv_only
}

/// Validate client-to-host browser stream messages, including bounded RTC
/// signaling fields and the 32-candidate / 2 KiB limit per round.
fn validate_browser_message(value: &Value) -> Result<(), (&'static str, &'static str)> {
    let kind = value.get("type").and_then(Value::as_str).ok_or((
        "invalid_arguments",
        "browser stream message requires a type",
    ))?;
    if !is_allowed_browser_message(value) {
        return Err(("invalid_arguments", "unsupported browser stream message"));
    }
    match kind {
        "frameAck" => {
            if value.get("frameId").and_then(Value::as_u64).is_none() {
                return Err(("invalid_arguments", "frameAck requires frameId"));
            }
            if value.get("seq").and_then(Value::as_u64).is_none() {
                return Err(("invalid_arguments", "frameAck requires seq"));
            }
        }
        "setVisible" => {
            if value.get("visible").and_then(Value::as_bool).is_none() {
                return Err(("invalid_arguments", "setVisible requires visible"));
            }
        }
        "rtcOffer" => {
            if value.get("seq").and_then(Value::as_u64).is_none()
                || !compact_string_field(value, "tabId", 128)
            {
                return Err(("invalid_arguments", "rtcOffer requires tabId and seq"));
            }
            let sdp = value.get("sdp").and_then(Value::as_str).unwrap_or_default();
            if !validate_receive_only_video_sdp(sdp) {
                return Err((
                    "invalid_arguments",
                    "rtcOffer must contain one receive-only video media section",
                ));
            }
        }
        "rtcIce" => {
            if value.get("seq").and_then(Value::as_u64).is_none()
                || !compact_string_field(value, "rtcId", 128)
            {
                return Err(("invalid_arguments", "rtcIce requires rtcId and seq"));
            }
            let mut count = 0usize;
            if let Some(candidate) = value.get("candidate") {
                if !valid_rtc_candidate(candidate) {
                    return Err((
                        "invalid_arguments",
                        "rtcIce candidate is invalid or larger than 2 KiB",
                    ));
                }
                count += 1;
            }
            if let Some(candidates) = value.get("candidates") {
                let Some(list) = candidates.as_array() else {
                    return Err(("invalid_arguments", "rtcIce candidates must be an array"));
                };
                if list.len() > BROWSER_MAX_RTC_CANDIDATES || !list.iter().all(valid_rtc_candidate)
                {
                    return Err((
                        "invalid_arguments",
                        "rtcIce accepts at most 32 candidates of at most 2 KiB each",
                    ));
                }
                count += list.len();
            }
            if count == 0 || count > BROWSER_MAX_RTC_CANDIDATES {
                return Err(("invalid_arguments", "rtcIce requires 1 to 32 candidates"));
            }
        }
        "rtcPresented" | "rtcStop" => {
            if value.get("seq").and_then(Value::as_u64).is_none()
                || !compact_string_field(value, "rtcId", 128)
            {
                return Err((
                    "invalid_arguments",
                    "WebRTC control messages require rtcId and seq",
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn is_droppable_browser_overflow(value: &Value) -> bool {
    match value.get("type").and_then(Value::as_str) {
        Some("wheel") => true,
        Some("pointer") => value.get("event").and_then(Value::as_str) == Some("mouseMoved"),
        _ => false,
    }
}

async fn browser_stream_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Err(error) = require_loopback_headers(&headers) {
        return host_error_response(error);
    }
    let key = match key_for("release", None, &id) {
        Ok(key) => key,
        Err(error) => return host_error_response(error),
    };
    let app = match host_route_app(
        &state.inner,
        Ok(key.clone()),
        crate::host::AccessKind::Browser,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    let Some(host) = state
        .inner
        .browser_host
        .read()
        .expect("browser host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Browser bridge is not available",
        ));
    };
    let relay = headers
        .get("x-xgrass-app-relay")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value == "1");
    let inner = state.inner.clone();
    let app_key = app.key.as_string();
    ws.on_upgrade(move |socket| handle_browser_stream(socket, inner, key, app_key, host, relay))
}

async fn handle_browser_stream(
    mut socket: WebSocket,
    inner: Arc<ManagerInner>,
    key: AppKey,
    app_key: String,
    host: Arc<dyn crate::host::AppBrowserHost>,
    relay: bool,
) {
    // First packet must authenticate within the timeout; nothing is sent to
    // the host (and no stream data flows) before validation succeeds.
    let auth = tokio::time::timeout(WS_AUTH_TIMEOUT, socket.recv()).await;
    let mut requested_capabilities = Vec::new();
    let token = match auth {
        Ok(Some(Ok(Message::Text(text)))) if text.len() <= MAX_WS_MESSAGE => {
            serde_json::from_str::<Value>(&text)
                .ok()
                .filter(|value| value.get("type").and_then(Value::as_str) == Some("auth"))
                .and_then(|value| {
                    if let Some(caps) = value.get("capabilities").and_then(Value::as_array) {
                        for cap in caps.iter().take(16) {
                            if let Some(cap) = cap.as_str().filter(|cap| cap.len() <= 64) {
                                requested_capabilities.push(cap.to_string());
                            }
                        }
                    }
                    value
                        .get("access")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
        }
        Ok(Some(Ok(Message::Close(_)))) | Ok(None) => return,
        _ => None,
    };
    let Some(token) = token else {
        let _ = socket
            .send(Message::Text(
                json!({ "type": "error", "code": "unauthorized", "message": "browser stream requires auth as the first message" })
                    .to_string()
                    .into(),
            ))
            .await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    if !crate::catalog::host_access_valid(
        &inner,
        &key,
        crate::host::AccessKind::Browser,
        Some(&token),
    ) {
        let _ = socket
            .send(Message::Text(
                json!({ "type": "error", "code": "unauthorized", "message": "invalid or expired browser access capability" })
                    .to_string()
                    .into(),
            ))
            .await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    let binary_frames = requested_capabilities
        .iter()
        .any(|cap| cap == BROWSER_BINARY_CAPABILITY);
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Value>(32);
    let (frame_tx, mut frame_rx) =
        tokio::sync::mpsc::channel::<crate::host::BrowserStreamMessage>(1);
    let outbound = crate::host::BrowserStreamOutbound {
        control: out_tx,
        frames: frame_tx,
    };
    let options = crate::host::BrowserStreamOptions {
        binary_frames,
        relay,
    };
    let input_tx = match host.subscribe(&app_key, outbound, options) {
        Ok(tx) => tx,
        Err(error) => {
            let _ = socket
                .send(Message::Text(
                    json!({ "type": "error", "code": error.code, "message": error.message })
                        .to_string()
                        .into(),
                ))
                .await;
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
    };
    let capabilities = host.stream_capabilities();
    let _ = socket
        .send(Message::Text(
            json!({
                "type": "auth_ok",
                "capabilities": capabilities,
                "relay": relay,
            })
            .to_string()
            .into(),
        ))
        .await;
    let (mut sink, mut stream) = socket.split();
    let cancel = CancellationToken::new();
    let last_seen = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let (notice_tx, mut notice_rx) = tokio::sync::mpsc::channel::<Value>(8);
    // Reader task: parse, validate and enqueue input immediately without
    // waiting for socket writes (a slow preview connection must not block
    // keyboard/mouse input draining).
    let reader_cancel = cancel.clone();
    let reader_last_seen = last_seen.clone();
    let reader_input = input_tx.clone();
    let reader_key = key.clone();
    let reader_inner = inner.clone();
    let reader_token = token.clone();
    let reader = tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                biased;
                _ = reader_cancel.cancelled() => break,
                next = stream.next() => next,
            };
            let Some(message) = message else { break };
            match message {
                Ok(Message::Text(text)) => {
                    if let Ok(mut seen) = reader_last_seen.lock() {
                        *seen = std::time::Instant::now();
                    }
                    if text.len() > MAX_WS_MESSAGE {
                        let _ = notice_tx
                            .try_send(json!({ "type": "error", "code": "payload_too_large", "message": "message exceeds size limit" }));
                        continue;
                    }
                    let Ok(value) = serde_json::from_str::<Value>(&text) else {
                        let _ = notice_tx
                            .try_send(json!({ "type": "error", "code": "invalid_arguments", "message": "invalid JSON message" }));
                        continue;
                    };
                    if let Err((code, message)) = validate_browser_message(&value) {
                        let _ = notice_tx
                            .try_send(json!({ "type": "error", "code": code, "message": message }));
                        continue;
                    }
                    let droppable = is_droppable_browser_overflow(&value);
                    if reader_input.try_send(value).is_err() && !droppable {
                        let _ = notice_tx.try_send(json!({
                            "type": "error",
                            "code": "BUSY",
                            "message": "browser stream input queue is full; slow down input"
                        }));
                    }
                }
                Ok(Message::Binary(_)) => {
                    if let Ok(mut seen) = reader_last_seen.lock() {
                        *seen = std::time::Instant::now();
                    }
                }
                Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {
                    if let Ok(mut seen) = reader_last_seen.lock() {
                        *seen = std::time::Instant::now();
                    }
                }
                Ok(Message::Close(_)) | Err(_) => break,
            }
        }
        // Re-check access on a silent close path; any token revoke also
        // arrives through access_rx in the writer.
        let _ = crate::catalog::host_access_valid(
            &reader_inner,
            &reader_key,
            crate::host::AccessKind::Browser,
            Some(&reader_token),
        );
        reader_cancel.cancel();
    });
    let mut access_rx = inner.host_access_tx.subscribe();
    let mut keepalive = tokio::time::interval_at(
        tokio::time::Instant::now() + std::time::Duration::from_secs(5),
        std::time::Duration::from_secs(5),
    );
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut notices_open = true;
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            changed = access_rx.recv() => {
                let revoked = match changed {
                    Ok(changed) if changed == key => !crate::catalog::host_access_valid(
                        &inner,
                        &key,
                        crate::host::AccessKind::Browser,
                        Some(&token),
                    ),
                    Err(_) => !crate::catalog::host_access_valid(
                        &inner,
                        &key,
                        crate::host::AccessKind::Browser,
                        Some(&token),
                    ),
                    Ok(_) => false,
                };
                if revoked {
                    cancel.cancel();
                    break;
                }
            }
            notice = notice_rx.recv(), if notices_open => {
                match notice {
                    Some(value) => {
                        if sink.send(Message::Text(value.to_string().into())).await.is_err() {
                            cancel.cancel();
                            break;
                        }
                    }
                    None => notices_open = false,
                }
            }
            outgoing = out_rx.recv() => {
                match outgoing {
                    Some(value) => {
                        if sink.send(Message::Text(value.to_string().into())).await.is_err() {
                            cancel.cancel();
                            break;
                        }
                    }
                    None => {
                        cancel.cancel();
                        break;
                    }
                }
            }
            frame = frame_rx.recv() => {
                match frame {
                    Some(crate::host::BrowserStreamMessage::Json(value)) => {
                        if sink.send(Message::Text(value.to_string().into())).await.is_err() {
                            cancel.cancel();
                            break;
                        }
                    }
                    Some(crate::host::BrowserStreamMessage::Binary(bytes)) => {
                        if sink.send(Message::Binary(Bytes::from(bytes))).await.is_err() {
                            cancel.cancel();
                            break;
                        }
                    }
                    None => {
                        cancel.cancel();
                        break;
                    }
                }
            }
            _ = keepalive.tick() => {
                let idle = last_seen
                    .lock()
                    .map(|seen| seen.elapsed())
                    .unwrap_or_default();
                if idle >= std::time::Duration::from_secs(15) {
                    let _ = sink.send(Message::Close(None)).await;
                    cancel.cancel();
                    break;
                }
                if sink.send(Message::Ping(Bytes::new())).await.is_err() {
                    cancel.cancel();
                    break;
                }
            }
        }
    }
    cancel.cancel();
    drop(input_tx);
    let _ = reader.await;
    let _ = sink.close().await;
    // Dropping out_rx/frame_rx ends the host-side subscription task.
}

async fn library_host_release(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
    method: Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Library,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Library,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .library_host
        .read()
        .expect("library host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Library bridge is not available",
        ));
    };
    let body_value = if method == Method::GET || method == Method::HEAD {
        Value::Null
    } else {
        let bytes = match axum::body::to_bytes(body, MAX_HOST_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return host_error_response(AppError::new(
                    codes::PAYLOAD_TOO_LARGE,
                    format!("request body exceeds {MAX_HOST_BODY} bytes"),
                ))
            }
        };
        if bytes.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return host_error_response(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid JSON body: {error}"),
                    ))
                }
            }
        }
    };
    let normalized = if path.starts_with('/') {
        path.trim_start_matches('/').to_string()
    } else {
        path
    };
    // Encode the method into the request path for core dispatch: the host
    // contract sees `<METHOD> <path>` so GET/PUT schema can share one route.
    // Query values are merged into body query map by core callers.
    let request = crate::host::LibraryHostRequest {
        path: format!("{} {}", method.as_str(), normalized),
        query: query.into_iter().collect(),
        body: body_value,
    };
    match host.handle(&app.key.as_string(), request).await {
        Ok(value) => {
            let mut response = (StatusCode::OK, Json(value)).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => host_error_response(error),
    }
}

async fn knowledge_host_release(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
    method: Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Knowledge,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Knowledge,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .knowledge_host
        .read()
        .expect("knowledge host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Knowledge bridge is not available",
        ));
    };
    let body_value = if method == Method::GET || method == Method::HEAD {
        Value::Null
    } else {
        let bytes = match axum::body::to_bytes(body, MAX_HOST_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return host_error_response(AppError::new(
                    codes::PAYLOAD_TOO_LARGE,
                    format!("request body exceeds {MAX_HOST_BODY} bytes"),
                ))
            }
        };
        if bytes.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return host_error_response(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid JSON body: {error}"),
                    ))
                }
            }
        }
    };
    let normalized = if path.starts_with('/') {
        path.trim_start_matches('/').to_string()
    } else {
        path
    };
    // Encode the method into the request path for core dispatch: the host
    // contract sees `<METHOD> <path>` so GET/PUT schema can share one route.
    // Query values are merged into body query map by core callers.
    let request = crate::host::LibraryHostRequest {
        path: format!("{} {}", method.as_str(), normalized),
        query: query.into_iter().collect(),
        body: body_value,
    };
    match host.handle(&app.key.as_string(), request).await {
        Ok(value) => {
            let mut response = (StatusCode::OK, Json(value)).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => host_error_response(error),
    }
}

#[allow(dead_code)]
async fn schedule_host_release_root(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    method: Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    schedule_host_dispatch(state, id, String::new(), method, query, headers, body).await
}

#[allow(dead_code)]
async fn schedule_host_release(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
    method: Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    schedule_host_dispatch(state, id, path, method, query, headers, body).await
}

async fn schedule_host_dispatch(
    state: GatewayState,
    id: String,
    path: String,
    method: Method,
    query: std::collections::HashMap<String, String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Schedule,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Schedule,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .schedule_host
        .read()
        .expect("schedule host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Schedule bridge is not available",
        ));
    };
    let body_value = if method == Method::GET || method == Method::HEAD {
        Value::Null
    } else {
        let bytes = match axum::body::to_bytes(body, MAX_HOST_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return host_error_response(AppError::new(
                    codes::PAYLOAD_TOO_LARGE,
                    format!("request body exceeds {MAX_HOST_BODY} bytes"),
                ))
            }
        };
        if bytes.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return host_error_response(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid JSON body: {error}"),
                    ))
                }
            }
        }
    };
    let normalized = path.trim_start_matches('/').to_string();
    let request = crate::host::LibraryHostRequest {
        path: format!("{} {}", method.as_str(), normalized),
        query: query.into_iter().collect(),
        body: body_value,
    };
    match host.handle(&app.key.as_string(), request).await {
        Ok(value) => host_json_response(value),
        Err(error) => host_error_response(error),
    }
}

async fn tts_host_dispatch(
    state: GatewayState,
    id: String,
    path: String,
    method: Method,
    query: std::collections::HashMap<String, String>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Tts,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Tts,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .tts_host
        .read()
        .expect("tts host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host TTS bridge is not available",
        ));
    };
    let body_value = if method == Method::GET || method == Method::HEAD {
        Value::Null
    } else {
        let bytes = match axum::body::to_bytes(body, MAX_HOST_BODY).await {
            Ok(bytes) => bytes,
            Err(_) => {
                return host_error_response(AppError::new(
                    codes::PAYLOAD_TOO_LARGE,
                    format!("request body exceeds {MAX_HOST_BODY} bytes"),
                ))
            }
        };
        if bytes.is_empty() {
            Value::Null
        } else {
            match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(error) => {
                    return host_error_response(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid JSON body: {error}"),
                    ))
                }
            }
        }
    };
    let normalized = path.trim_start_matches('/').to_string();
    let request = crate::host::LibraryHostRequest {
        path: format!("{} {}", method.as_str(), normalized),
        query: query.into_iter().collect(),
        body: body_value,
    };
    match host.handle(&app.key.as_string(), request).await {
        Ok(value) => host_json_response(value),
        Err(error) => host_error_response(error),
    }
}

struct ScheduleEventState {
    inner: Arc<ManagerInner>,
    key: AppKey,
    token: String,
    changes: tokio::sync::broadcast::Receiver<()>,
    access: tokio::sync::broadcast::Receiver<AppKey>,
    started: bool,
}

fn schedule_event(event: &str) -> Event {
    Event::default().event(event).data("{}")
}

async fn schedule_events_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Schedule,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Schedule,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .schedule_host
        .read()
        .expect("schedule host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Schedule bridge is not available",
        ));
    };
    let changes = match host.subscribe_changes(&app.key.as_string()) {
        Ok(receiver) => receiver,
        Err(error) => return host_error_response(error),
    };
    let token = provided_access_header(&headers, crate::host::AccessKind::Schedule)
        .unwrap_or_default()
        .to_string();
    let initial = ScheduleEventState {
        inner: state.inner.clone(),
        key: app.key.clone(),
        token,
        changes,
        access: state.inner.host_access_tx.subscribe(),
        started: false,
    };
    let stream = futures_util::stream::unfold(
        Some(initial),
        |state: Option<ScheduleEventState>| async move {
            let mut state = state?;
            if !state.started {
                if !crate::catalog::host_access_valid(
                    &state.inner,
                    &state.key,
                    crate::host::AccessKind::Schedule,
                    Some(&state.token),
                ) {
                    return None;
                }
                state.started = true;
                return Some((
                    Ok::<Event, Infallible>(schedule_event("ready")),
                    Some(state),
                ));
            }
            loop {
                if !crate::catalog::host_access_valid(
                    &state.inner,
                    &state.key,
                    crate::host::AccessKind::Schedule,
                    Some(&state.token),
                ) {
                    return None;
                }
                tokio::select! {
                    changed = state.changes.recv() => {
                        match changed {
                            Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Schedule,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                                return Some((Ok(schedule_event("changed")), Some(state)));
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                    access = state.access.recv() => {
                        match access {
                            Ok(changed) if changed == state.key => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Schedule,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                            }
                            Ok(_) => {}
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Schedule,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                }
            }
        },
    );
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn host_json_response(value: Value) -> Response {
    let mut response = (StatusCode::OK, Json(value)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn tasks_board_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Tasks,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Tasks,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .tasks_host
        .read()
        .expect("tasks host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Tasks bridge is not available",
        ));
    };
    let app_key = app.key.as_string();
    let result = host.board(&app_key).await;
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Tasks,
        &headers,
    ) {
        return host_error_response(error);
    }
    match result {
        Ok(value) => host_json_response(value),
        Err(error) => host_error_response(error),
    }
}

struct TasksEventState {
    inner: Arc<ManagerInner>,
    key: AppKey,
    token: String,
    changes: tokio::sync::broadcast::Receiver<()>,
    access: tokio::sync::broadcast::Receiver<AppKey>,
    started: bool,
}

fn tasks_event(event: &str) -> Event {
    Event::default().event(event).data("{}")
}

async fn tasks_events_release(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let app = match host_route_app(
        &state.inner,
        key_for("release", None, &id),
        crate::host::AccessKind::Tasks,
    ) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    if let Err(error) = require_host_access(
        &state.inner,
        &app.key,
        crate::host::AccessKind::Tasks,
        &headers,
    ) {
        return host_error_response(error);
    }
    let Some(host) = state
        .inner
        .tasks_host
        .read()
        .expect("tasks host lock")
        .clone()
    else {
        return host_error_response(AppError::new(
            codes::SERVICE_FAILED,
            "host Tasks bridge is not available",
        ));
    };
    let changes = match host.subscribe_changes(&app.key.as_string()) {
        Ok(receiver) => receiver,
        Err(error) => return host_error_response(error),
    };
    let token = provided_access_header(&headers, crate::host::AccessKind::Tasks)
        .unwrap_or_default()
        .to_string();
    let initial = TasksEventState {
        inner: state.inner.clone(),
        key: app.key.clone(),
        token,
        changes,
        access: state.inner.host_access_tx.subscribe(),
        started: false,
    };
    let stream =
        futures_util::stream::unfold(Some(initial), |state: Option<TasksEventState>| async move {
            let mut state = state?;
            if !state.started {
                if !crate::catalog::host_access_valid(
                    &state.inner,
                    &state.key,
                    crate::host::AccessKind::Tasks,
                    Some(&state.token),
                ) {
                    return None;
                }
                state.started = true;
                return Some((Ok::<Event, Infallible>(tasks_event("ready")), Some(state)));
            }
            loop {
                if !crate::catalog::host_access_valid(
                    &state.inner,
                    &state.key,
                    crate::host::AccessKind::Tasks,
                    Some(&state.token),
                ) {
                    return None;
                }
                tokio::select! {
                    changed = state.changes.recv() => {
                        match changed {
                            Ok(()) => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Tasks,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                                return Some((Ok(tasks_event("changed")), Some(state)));
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Tasks,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                                return Some((Ok(tasks_event("changed")), Some(state)));
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                    access = state.access.recv() => {
                        match access {
                            Ok(changed) if changed == state.key => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Tasks,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                            }
                            Ok(_) => {}
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                if !crate::catalog::host_access_valid(
                                    &state.inner,
                                    &state.key,
                                    crate::host::AccessKind::Tasks,
                                    Some(&state.token),
                                ) {
                                    return None;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                }
            }
        });
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

// ---------------------------------------------------------------------------
// Controlled service UI proxy (UiKind::Url)

struct ServiceTarget {
    port: u16,
    base_path: String,
    base_query: Option<String>,
    base_origin: String,
}

fn resolve_service_target(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
) -> Result<ServiceTarget, Response> {
    let app = app_for_route(inner, key, true).map_err(error_response)?;
    if app.manifest.ui.kind != UiKind::Url {
        return Err(service_failure(
            StatusCode::NOT_FOUND,
            codes::NOT_FOUND,
            format!("app {key} does not use a service URL UI"),
        ));
    }
    let entry = app.manifest.ui.entry.trim();
    if let Err(error) = manifest::validate_loopback_url(entry, "ui.entry") {
        return Err(error_response(error));
    }
    let parsed = url::Url::parse(entry)
        .map_err(|_| error_response(AppError::invalid_manifest("ui.entry is not a valid URL")))?;
    if parsed.scheme() != "http" || parsed.host_str() != Some("127.0.0.1") {
        return Err(error_response(AppError::invalid_manifest(
            "ui.entry must be an explicit http://127.0.0.1 address",
        )));
    }
    let port = parsed.port().unwrap_or(80);
    let Some(service) = app
        .manifest
        .services
        .iter()
        .find(|service| service.port == Some(port))
    else {
        return Err(error_response(AppError::new(
            codes::INVALID_MANIFEST,
            format!(
                "service ui.entry port {port} is not declared by any service in app {key}; declare the owning service port before using the remote UI route"
            ),
        )));
    };
    {
        let mut running = inner.running.lock().expect("running lock");
        let Some(entry) = running.get_mut(key) else {
            return Err(service_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                format!("app {key} is not running"),
            ));
        };
        let Some(process) = entry
            .processes
            .iter_mut()
            .find(|process| process.id == service.id)
        else {
            return Err(service_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                format!("service {:?} is not running for app {key}", service.id),
            ));
        };
        match process.child.try_wait() {
            Ok(Some(status)) => {
                return Err(service_failure(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "service_unavailable",
                    format!("service {:?} exited with {status}", service.id),
                ));
            }
            Err(error) => {
                return Err(service_failure(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "service_unavailable",
                    format!("service {:?} status is unavailable: {error}", service.id),
                ));
            }
            Ok(None) => {}
        }
    }
    let raw_path = parsed.path().trim_end_matches('/');
    let base_path = if raw_path.is_empty() || raw_path == "/" {
        String::new()
    } else {
        raw_path.to_string()
    };
    Ok(ServiceTarget {
        port,
        base_path,
        base_query: parsed.query().map(str::to_string),
        base_origin: format!("http://127.0.0.1:{port}"),
    })
}

fn service_failure(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    let mut response = (
        status,
        Json(json!({ "error": { "code": code, "message": message.into() } })),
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

fn validate_service_request_path(raw: &str) -> Result<String, Response> {
    let trimmed = raw.trim_start_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let decoded = {
        let mut out = Vec::with_capacity(trimmed.len());
        let bytes = trimmed.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return Err(service_failure(
                        StatusCode::BAD_REQUEST,
                        codes::INVALID_ARGUMENTS,
                        "invalid service path escape",
                    ));
                }
                let hex = |b: u8| match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                };
                let (Some(hi), Some(lo)) = (hex(bytes[index + 1]), hex(bytes[index + 2])) else {
                    return Err(service_failure(
                        StatusCode::BAD_REQUEST,
                        codes::INVALID_ARGUMENTS,
                        "invalid service path escape",
                    ));
                };
                let value = (hi << 4) | lo;
                if value == 0
                    || value <= 0x20
                    || value == 0x7f
                    || matches!(value, b'/' | b'\\' | b'%' | b'?' | b'#')
                {
                    return Err(service_failure(
                        StatusCode::BAD_REQUEST,
                        codes::INVALID_ARGUMENTS,
                        "invalid service path escape",
                    ));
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
    if trimmed.contains('\\')
        || trimmed.contains("//")
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(service_failure(
            StatusCode::BAD_REQUEST,
            codes::INVALID_ARGUMENTS,
            "invalid service path",
        ));
    }
    if decoded.contains(&b'\\')
        || decoded.windows(2).any(|pair| pair == b"..")
        || trimmed
            .split('/')
            .any(|segment| segment == "." || segment == ".." || segment.is_empty())
    {
        return Err(service_failure(
            StatusCode::BAD_REQUEST,
            codes::INVALID_ARGUMENTS,
            "invalid service path",
        ));
    }
    Ok(trimmed.to_string())
}

fn service_upstream_path(target: &ServiceTarget, requested: &str, query: Option<&str>) -> String {
    let mut path = String::new();
    if target.base_path.is_empty() {
        if requested.is_empty() {
            path.push('/');
        } else {
            path.push('/');
            path.push_str(requested);
        }
    } else {
        path.push_str(&target.base_path);
        if !requested.is_empty() {
            path.push('/');
            path.push_str(requested);
        }
    }
    let mut query_parts: Vec<&str> = Vec::new();
    if let Some(base) = target.base_query.as_deref() {
        if !base.is_empty() {
            query_parts.push(base);
        }
    }
    if let Some(query) = query {
        if !query.is_empty() {
            query_parts.push(query);
        }
    }
    if !query_parts.is_empty() {
        path.push('?');
        path.push_str(&query_parts.join("&"));
    }
    path
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

fn service_http_client() -> Result<reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(5))
                .build()
                .map_err(|error| error.to_string())
        })
        .clone()
}

fn is_hop_by_hop_header(name: &str) -> bool {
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

fn service_forward_headers(
    headers: &HeaderMap,
    target: &ServiceTarget,
) -> reqwest::header::HeaderMap {
    let mut out = reqwest::header::HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower)
            || matches!(
                lower.as_str(),
                "host" | "cookie" | "content-length" | "origin" | "referer" | "accept-encoding"
            )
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
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("127.0.0.1:{}", target.port))
    {
        out.insert(reqwest::header::HOST, value);
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&target.base_origin) {
        out.insert(reqwest::header::ORIGIN, value);
    }
    out
}

fn rewrite_service_location(
    raw: &str,
    target: &ServiceTarget,
    public_base: &str,
) -> Result<String, ()> {
    let value = raw.trim();
    if value.is_empty() || value.contains('\r') || value.contains('\n') || value.contains('\\') {
        return Err(());
    }
    if let Some(rest) = value.strip_prefix(&target.base_origin) {
        if !rest.starts_with('/') {
            return Err(());
        }
        if rest.contains("..") {
            return Err(());
        }
        return Ok(format!("{public_base}{rest}"));
    }
    if value.starts_with('/') {
        if value.starts_with("//") || value.contains("..") {
            return Err(());
        }
        return Ok(format!("{public_base}{value}"));
    }
    if value.starts_with("//")
        || value.contains("://")
        || value.starts_with("http:")
        || value.starts_with("https:")
    {
        return Err(());
    }
    if value.contains("..") {
        return Err(());
    }
    Ok(value.to_string())
}

fn resolve_service_target_by_id(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    service_id: &str,
) -> Result<ServiceTarget, Response> {
    let app = app_for_route(inner, key, true).map_err(error_response)?;
    let Some(service) = app
        .manifest
        .services
        .iter()
        .find(|service| service.id == service_id)
    else {
        return Err(service_failure(
            StatusCode::NOT_FOUND,
            codes::NOT_FOUND,
            format!("service {service_id:?} is not declared by app {key}"),
        ));
    };
    let mut running = inner.running.lock().expect("running lock");
    let Some(entry) = running.get_mut(key) else {
        return Err(service_failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "service_unavailable",
            format!("app {key} is not running"),
        ));
    };
    let Some(port) = entry.service_ports.get(&service.id).copied() else {
        return Err(service_failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "service_unavailable",
            format!("service {:?} is not running for app {key}", service.id),
        ));
    };
    let Some(process) = entry
        .processes
        .iter_mut()
        .find(|process| process.id == service.id)
    else {
        return Err(service_failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "service_unavailable",
            format!("service {:?} is not running for app {key}", service.id),
        ));
    };
    match process.child.try_wait() {
        Ok(Some(status)) => {
            return Err(service_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                format!("service {:?} exited with {status}", service.id),
            ));
        }
        Ok(None) => {}
        Err(error) => {
            return Err(service_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                format!("service {:?} status is unavailable: {error}", service.id),
            ));
        }
    }
    Ok(ServiceTarget {
        port,
        base_path: String::new(),
        base_query: None,
        base_origin: format!("http://127.0.0.1:{port}"),
    })
}

async fn service_proxy_request(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    requested: String,
    request: Request,
) -> Response {
    let key = match key {
        Ok(key) => key,
        Err(error) => return error_response(error),
    };
    let target = match resolve_service_target(&state.inner, &key) {
        Ok(target) => target,
        Err(response) => return response,
    };
    let public_base = service_public_base(&key);
    service_proxy_resolved(state, key, target, public_base, requested, request).await
}

const RESERVED_APP_CAPS: &[&str] = &[
    "ui", "host", "pty", "messages", "focus", "service", "browser",
];

fn default_service_id(app: &InstalledApp) -> Option<String> {
    app.manifest
        .services
        .first()
        .map(|service| service.id.clone())
}

async fn cap_proxy_release_root(
    State(state): State<GatewayState>,
    Path((id, cap)): Path<(String, String)>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    cap_proxy_release(state, id, cap, String::new(), headers, request).await
}

async fn cap_proxy_release_path(
    State(state): State<GatewayState>,
    Path((id, cap, path)): Path<(String, String, String)>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    cap_proxy_release(state, id, cap, path, headers, request).await
}

fn request_query(request: &Request) -> std::collections::HashMap<String, String> {
    request
        .uri()
        .query()
        .map(|raw| {
            url::form_urlencoded::parse(raw.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default()
}

async fn cap_proxy_release(
    state: GatewayState,
    id: String,
    cap: String,
    path: String,
    headers: HeaderMap,
    request: Request,
) -> Response {
    if RESERVED_APP_CAPS.contains(&cap.as_str()) {
        return host_error_response(AppError::new(
            codes::NOT_FOUND,
            format!("no app route for {cap}"),
        ));
    }
    let key = match key_for("release", None, &id) {
        Ok(key) => key,
        Err(error) => return host_error_response(error),
    };
    let app = match crate::catalog::app_for_running_key(&state.inner, &Ok(key.clone())) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    // Host TTS is `/apps/release/{id}/tts` even when the app id is not
    // `tts` (Local Models owns the management UI and its default `{id}/{id}`
    // route is the Python service).
    if cap == "tts" {
        if !app.manifest.host.tts {
            return host_error_response(AppError::new(
                codes::NOT_FOUND,
                format!("app {id} does not expose capability tts"),
            ));
        }
        let method = request.method().clone();
        let query = request_query(&request);
        let body = request.into_body();
        return tts_host_dispatch(state, id, path, method, query, headers, body).await;
    }
    if cap != id {
        return host_error_response(AppError::new(
            codes::NOT_FOUND,
            format!("app {id} does not expose capability {cap}"),
        ));
    }
    let kind = crate::host::AccessKind::from_app_id(&id);
    if let Some(kind) = kind {
        if let Err(error) = require_host_access(&state.inner, &app.key, kind, &headers) {
            return host_error_response(error);
        }
    }
    if let Some(service_id) = default_service_id(&app) {
        if resolve_service_target_by_id(&state.inner, &key, &service_id).is_ok() {
            return service_by_id_proxy(state, Ok(key), service_id, path, request).await;
        }
    }
    fallback_legacy_host_cap(state, &app, id, path, headers, request).await
}

/// Tests and unmigrated fixtures still attach in-process host bridges without
/// a Node service. Running protocol apps always take the service proxy above.
async fn fallback_legacy_host_cap(
    state: GatewayState,
    app: &InstalledApp,
    id: String,
    path: String,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let method = request.method().clone();
    let query: std::collections::HashMap<String, String> = request
        .uri()
        .query()
        .map(|raw| {
            url::form_urlencoded::parse(raw.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    let body = request.into_body();
    if app.manifest.host.library {
        return library_host_release(
            State(state),
            Path((id, path)),
            method,
            Query(query),
            headers,
            body,
        )
        .await;
    }
    if app.manifest.host.knowledge {
        return knowledge_host_release(
            State(state),
            Path((id, path)),
            method,
            Query(query),
            headers,
            body,
        )
        .await;
    }
    if app.manifest.host.tasks {
        return match path.as_str() {
            "board" | "" => tasks_board_release(State(state), Path(id), headers).await,
            "events" => tasks_events_release(State(state), Path(id), headers).await,
            _ => host_error_response(AppError::new(
                codes::NOT_FOUND,
                format!("no app route for tasks/{path}"),
            )),
        };
    }
    if app.manifest.host.schedule {
        return if path == "events" {
            schedule_events_release(State(state), Path(id), headers).await
        } else {
            schedule_host_dispatch(state, id, path, method, query, headers, body).await
        };
    }
    if app.manifest.host.tts {
        return tts_host_dispatch(state, id, path, method, query, headers, body).await;
    }
    host_error_response(AppError::new(
        codes::NOT_FOUND,
        format!("app {id} has no service to proxy"),
    ))
}

async fn service_by_id_proxy(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    service_id: String,
    requested: String,
    request: Request,
) -> Response {
    let key = match key {
        Ok(key) => key,
        Err(error) => return error_response(error),
    };
    let target = match resolve_service_target_by_id(&state.inner, &key, &service_id) {
        Ok(target) => target,
        Err(response) => return response,
    };
    let public_base = match &key {
        AppKey::Release { id } => format!("/service/{id}/{service_id}"),
        AppKey::Dev { task_id, id } => format!("/service/dev/{task_id}/{id}/{service_id}"),
    };
    service_proxy_resolved(state, key, target, public_base, requested, request).await
}

/// True when `requested` (without leading slash) is the declared internal MCP
/// endpoint of this app or below it. Such paths are never served by the UI
/// service proxy.
fn is_declared_mcp_path(app: &InstalledApp, requested: &str) -> bool {
    let requested = requested.trim_start_matches('/');
    for server in &app.manifest.mcp {
        let Some(path) = server.path.as_deref() else {
            continue;
        };
        let path = path.trim_start_matches('/');
        if requested == path || requested.starts_with(&format!("{path}/")) {
            return true;
        }
    }
    false
}

async fn service_proxy_resolved(
    state: GatewayState,
    key: AppKey,
    target: ServiceTarget,
    public_base: String,
    requested: String,
    request: Request,
) -> Response {
    let requested = match validate_service_request_path(&requested) {
        Ok(path) => path,
        Err(response) => return response,
    };
    if let Ok(app) = app_for_route(&state.inner, &key, true) {
        if is_declared_mcp_path(&app, &requested) {
            return service_failure(
                StatusCode::NOT_FOUND,
                codes::NOT_FOUND,
                "internal app endpoint is not exposed through the UI service proxy",
            );
        }
    }
    if is_websocket_upgrade(request.headers()) {
        let (mut parts, _body) = request.into_parts();
        let ws = match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
            Ok(ws) => ws,
            Err(_) => {
                return service_failure(
                    StatusCode::BAD_REQUEST,
                    codes::INVALID_ARGUMENTS,
                    "invalid WebSocket upgrade request",
                )
            }
        };
        let upstream_path = service_upstream_path(&target, &requested, parts.uri.query());
        let upstream = format!("ws://127.0.0.1:{}{}", target.port, upstream_path);
        let (upstream_stream, selected) =
            match connect_service_websocket(&upstream, &parts.headers, &target).await {
                Ok(value) => value,
                Err(message) => {
                    return service_failure(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "service_unavailable",
                        format!("app service WebSocket is unreachable: {message}"),
                    )
                }
            };
        let ws = match selected {
            Some(protocol) => ws.protocols([protocol]),
            None => ws,
        };
        return ws.on_upgrade(move |socket| bridge_service_websocket(socket, upstream_stream));
    }
    let client = match service_http_client() {
        Ok(client) => client,
        Err(error) => {
            return service_failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                codes::GATEWAY,
                format!("service proxy client failed: {error}"),
            )
        }
    };
    let method = request.method().clone();
    let query = request.uri().query().map(str::to_string);
    let upstream_path = service_upstream_path(&target, &requested, query.as_deref());
    let upstream_url = format!("{}{}", target.base_origin, upstream_path);
    let upstream_headers = service_forward_headers(request.headers(), &target);
    let body = request.into_body();
    let body_stream = body
        .into_data_stream()
        .map(|item| item.map_err(std::io::Error::other));
    let mut builder = client
        .request(method.clone(), &upstream_url)
        .headers(upstream_headers);
    if method != Method::GET && method != Method::HEAD {
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    }
    let upstream_response = match builder.send().await {
        Ok(response) => response,
        Err(error) => {
            return service_failure(
                StatusCode::SERVICE_UNAVAILABLE,
                "service_unavailable",
                format!("app service is unreachable: {error}"),
            )
        }
    };
    let status = upstream_response.status();
    let headers = upstream_response.headers().clone();
    let mut out_headers = HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower) || lower == "content-length" {
            continue;
        }
        if lower == "location" {
            let Ok(raw) = value.to_str() else { continue };
            match rewrite_service_location(raw, &target, &public_base) {
                Ok(rewritten) => {
                    if let Ok(value) = HeaderValue::from_str(&rewritten) {
                        out_headers.append(HeaderName::from_static("location"), value);
                    }
                }
                Err(()) => {
                    return service_failure(
                        StatusCode::BAD_GATEWAY,
                        "external_redirect_blocked",
                        "app service attempted an external redirect",
                    )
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
    let stream = upstream_response
        .bytes_stream()
        .map(|item| item.map_err(std::io::Error::other));
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = out_headers;
    response
}

async fn top_service_release_root(
    State(state): State<GatewayState>,
    Path((id, service_id)): Path<(String, String)>,
    request: Request,
) -> Response {
    service_by_id_proxy(
        state,
        key_for("release", None, &id),
        service_id,
        String::new(),
        request,
    )
    .await
}

async fn top_service_release_path(
    State(state): State<GatewayState>,
    Path((id, service_id, path)): Path<(String, String, String)>,
    request: Request,
) -> Response {
    service_by_id_proxy(
        state,
        key_for("release", None, &id),
        service_id,
        path,
        request,
    )
    .await
}

async fn top_service_dev_root(
    State(state): State<GatewayState>,
    Path((task_id, id, service_id)): Path<(String, String, String)>,
    request: Request,
) -> Response {
    service_by_id_proxy(
        state,
        dev_key(&task_id, &id),
        service_id,
        String::new(),
        request,
    )
    .await
}

async fn top_service_dev_path(
    State(state): State<GatewayState>,
    Path((task_id, id, service_id, path)): Path<(String, String, String, String)>,
    request: Request,
) -> Response {
    service_by_id_proxy(state, dev_key(&task_id, &id), service_id, path, request).await
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim();
    raw.strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

async fn internal_mcp_release(
    State(state): State<GatewayState>,
    Path((id, server)): Path<(String, String)>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    internal_mcp_proxy(
        state,
        key_for("release", None, &id),
        server,
        headers,
        request,
    )
    .await
}

async fn internal_mcp_dev(
    State(state): State<GatewayState>,
    Path((task_id, id, server)): Path<(String, String, String)>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    internal_mcp_proxy(state, dev_key(&task_id, &id), server, headers, request).await
}

async fn internal_mcp_proxy(
    state: GatewayState,
    key: Result<AppKey, AppError>,
    server_name: String,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let key = match key {
        Ok(key) => key,
        Err(error) => return host_error_response(error),
    };
    let app = match app_for_route(&state.inner, &key, true) {
        Ok(app) => app,
        Err(error) => return host_error_response(error),
    };
    let Some(server) = app
        .manifest
        .mcp
        .iter()
        .find(|server| server.name == server_name && server.is_http_mcp())
    else {
        return host_error_response(AppError::new(
            codes::NOT_FOUND,
            format!("HTTP MCP server {server_name:?} is not declared by app {key}"),
        ));
    };
    let Some(token) = bearer_token(&headers) else {
        return host_error_response(AppError::new(
            codes::UNAUTHORIZED,
            "missing MCP bearer token",
        ));
    };
    let binding = match state
        .inner
        .resolve_mcp_token(&token, &key, &server_name, None)
    {
        Ok(binding) => binding,
        Err(error) => return host_error_response(error),
    };
    let Some(service_id) = server.service.as_deref() else {
        return host_error_response(AppError::new(
            codes::INVALID_MANIFEST,
            "HTTP MCP server is missing service",
        ));
    };
    let Some(path) = server.path.as_deref() else {
        return host_error_response(AppError::new(
            codes::INVALID_MANIFEST,
            "HTTP MCP server is missing path",
        ));
    };
    let port = {
        let mut running = state.inner.running.lock().expect("running lock");
        let Some(entry) = running.get_mut(&key) else {
            return host_error_response(AppError::new(
                codes::APP_STOPPED,
                format!("app {key} is not running"),
            ));
        };
        let Some(process) = entry
            .processes
            .iter_mut()
            .find(|process| process.id == service_id)
        else {
            return host_error_response(AppError::new(
                codes::SERVICE_FAILED,
                format!("service {service_id:?} is not running for app {key}"),
            ));
        };
        if let Ok(Some(status)) = process.child.try_wait() {
            return host_error_response(AppError::new(
                codes::SERVICE_FAILED,
                format!("service {service_id:?} exited with {status}"),
            ));
        }
        match entry.service_ports.get(service_id).copied() {
            Some(port) => port,
            None => {
                return host_error_response(AppError::new(
                    codes::SERVICE_FAILED,
                    format!("service {service_id:?} has no allocated port"),
                ))
            }
        }
    };
    let client = match service_http_client() {
        Ok(client) => client,
        Err(error) => {
            return host_error_response(AppError::new(
                codes::GATEWAY,
                format!("internal MCP client failed: {error}"),
            ))
        }
    };
    let mut upstream_url = format!("http://127.0.0.1:{port}{path}");
    if let Some(query) = request.uri().query().filter(|q| !q.is_empty()) {
        upstream_url.push('?');
        upstream_url.push_str(query);
    }
    let method = request.method().clone();
    let mut upstream_headers = reqwest::header::HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower)
            || matches!(
                lower.as_str(),
                "host"
                    | "cookie"
                    | "content-length"
                    | "authorization"
                    | "x-xgrass-app-proxy"
                    | "accept-encoding"
            )
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_str().as_bytes()),
            reqwest::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            upstream_headers.append(name, value);
        }
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("127.0.0.1:{port}")) {
        upstream_headers.insert(reqwest::header::HOST, value);
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&binding.task_id.to_string()) {
        upstream_headers.insert(
            reqwest::header::HeaderName::from_static("x-xgrass-task-id"),
            value,
        );
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&binding.generation.to_string()) {
        upstream_headers.insert(
            reqwest::header::HeaderName::from_static("x-xgrass-generation"),
            value,
        );
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&binding.server) {
        upstream_headers.insert(
            reqwest::header::HeaderName::from_static("x-xgrass-mcp-server"),
            value,
        );
    }
    let mut builder = client
        .request(method.clone(), &upstream_url)
        .headers(upstream_headers);
    if method != Method::GET && method != Method::HEAD {
        let body_stream = request
            .into_body()
            .into_data_stream()
            .map(|item| item.map_err(std::io::Error::other));
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    }
    let upstream = match builder.send().await {
        Ok(response) => response,
        Err(error) => {
            return host_error_response(AppError::new(
                codes::SERVICE_FAILED,
                format!("app MCP endpoint is unreachable: {error}"),
            ))
        }
    };
    let status = upstream.status();
    let mut out_headers = HeaderMap::new();
    for (name, value) in upstream.headers().iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower) || lower == "content-length" || lower == "location" {
            continue;
        }
        if let (Ok(header_name), Ok(header_value)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            out_headers.append(header_name, header_value);
        }
    }
    let stream = upstream
        .bytes_stream()
        .map(|item| item.map_err(std::io::Error::other));
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    *response.headers_mut() = out_headers;
    response
}

const MAX_HOST_API_BODY: usize = 2 * 1024 * 1024;

async fn host_api_route(
    State(state): State<GatewayState>,
    Path(capability): Path<String>,
    headers: HeaderMap,
    request: Request,
) -> Response {
    let app = {
        let Some(token) = bearer_token(&headers) else {
            return error_response(AppError::new(
                codes::UNAUTHORIZED,
                "missing app service bearer token",
            ));
        };
        let apps = state.inner.apps.read().expect("apps lock");
        let Some(app) = apps
            .values()
            .find(|app| app.tokens.service == token)
            .cloned()
        else {
            return error_response(AppError::new(
                codes::UNAUTHORIZED,
                "invalid app service bearer token",
            ));
        };
        app
    };
    let Some(generation_before) = state.inner.current_generation(&app.key) else {
        return error_response(AppError::new(
            codes::APP_STOPPED,
            format!("app {} is not running", app.key),
        ));
    };
    if !app
        .manifest
        .capabilities
        .iter()
        .any(|declared| declared == &capability)
    {
        return error_response(AppError::new(
            codes::UNAUTHORIZED,
            format!(
                "app {} did not declare host capability {capability:?}",
                app.key
            ),
        ));
    }
    let method = request.method().clone();
    let query: Vec<(String, String)> = request
        .uri()
        .query()
        .map(|raw| {
            url::form_urlencoded::parse(raw.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    let body_bytes = match axum::body::to_bytes(request.into_body(), MAX_HOST_API_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return error_response(AppError::new(
                codes::PAYLOAD_TOO_LARGE,
                "host API request body is too large",
            ))
        }
    };
    let body: Value = if body_bytes.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body_bytes) {
            Ok(value) => value,
            Err(_) => {
                return error_response(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "host API body must be valid JSON",
                ))
            }
        }
    };
    let result = match capability.as_str() {
        "identity.read" => {
            if method != Method::GET {
                Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "identity.read requires GET",
                ))
            } else {
                let generation = state.inner.current_generation(&app.key).unwrap_or(0);
                Ok(json!({
                    "app": {
                        "key": app.key.as_string(),
                        "id": app.manifest.id,
                        "name": app.manifest.name,
                        "channel": app.channel,
                        "taskId": app.task_id,
                    },
                    "generation": generation,
                    "protocolVersion": app.manifest.protocol_version,
                    "capabilities": app.manifest.capabilities,
                    "services": app.manifest.services.iter().map(|service| json!({
                        "id": service.id,
                        "runtime": service.runtime.as_str(),
                    })).collect::<Vec<_>>(),
                }))
            }
        }
        "settings.read" => {
            if method != Method::GET {
                Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "settings.read requires GET",
                ))
            } else {
                let settings = state
                    .inner
                    .host_settings
                    .read()
                    .expect("host settings lock")
                    .clone();
                match settings {
                    Some(settings) => Ok(serde_json::to_value(settings).unwrap_or(Value::Null)),
                    None => Err(AppError::new(
                        codes::NOT_FOUND,
                        "host settings snapshot is not available",
                    )),
                }
            }
        }
        "events.poll" => {
            if method != Method::GET {
                Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "events.poll requires GET",
                ))
            } else {
                let after = query
                    .iter()
                    .find(|(name, _)| name == "after")
                    .and_then(|(_, value)| value.trim().parse::<u64>().ok())
                    .unwrap_or(0);
                let limit = query
                    .iter()
                    .find(|(name, _)| name == "limit")
                    .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                    .unwrap_or(64);
                state.inner.outbox.poll(&app.key.as_string(), after, limit)
            }
        }
        "events.ack" => {
            if method != Method::POST {
                Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "events.ack requires POST",
                ))
            } else {
                match body.get("cursor").and_then(Value::as_u64) {
                    Some(cursor) => state
                        .inner
                        .outbox
                        .ack(&app.key.as_string(), cursor)
                        .map(|acked| json!({ "cursor": acked })),
                    None => Err(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        "events.ack requires a numeric cursor",
                    )),
                }
            }
        }
        "messages.deliver" => {
            if method != Method::POST {
                Err(AppError::new(
                    codes::INVALID_ARGUMENTS,
                    "messages.deliver requires POST",
                ))
            } else {
                match serde_json::from_value::<AppMessageInput>(body.clone()) {
                    Ok(input) => {
                        crate::catalog::submit_message_inner(&state.inner, &app.key, input)
                            .and_then(|record| {
                                serde_json::to_value(record).map_err(|error| {
                                    AppError::new(codes::IO, format!("serialize message: {error}"))
                                })
                            })
                    }
                    Err(error) => Err(AppError::new(
                        codes::INVALID_ARGUMENTS,
                        format!("invalid message payload: {error}"),
                    )),
                }
            }
        }
        _ => {
            let dispatcher = state.inner.host_api.read().expect("host api lock").clone();
            match dispatcher {
                Some(dispatcher) => {
                    let request = crate::host::HostApiRequest {
                        capability: capability.clone(),
                        method: method.to_string(),
                        query,
                        body,
                    };
                    let timeout_secs = if matches!(
                        capability.as_str(),
                        "browser.tabs"
                            | "pty.session"
                            | "documents.handle"
                            | "approval.request"
                            | "onnx.load"
                            | "tts.load"
                    ) {
                        130
                    } else {
                        10
                    };
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(timeout_secs),
                        dispatcher.handle(&app.key.as_string(), request),
                    )
                    .await
                    {
                        Ok(result) => result,
                        Err(_) => Err(AppError::new(
                            codes::UNSUPPORTED,
                            format!("host capability {capability:?} timed out"),
                        )),
                    }
                }
                None => Err(AppError::new(
                    codes::UNSUPPORTED,
                    format!("host capability {capability:?} is not available on this host"),
                )),
            }
        }
    };
    // The app may have been stopped or restarted while the request was in
    // flight. A Host API call is bound to the run generation it started in.
    if state.inner.current_generation(&app.key) != Some(generation_before) {
        return error_response(AppError::new(
            codes::APP_STOPPED,
            format!(
                "app {} is no longer running in generation {generation_before}",
                app.key
            ),
        ));
    }
    match result {
        Ok(value) => {
            let mut response = (StatusCode::OK, Json(value)).into_response();
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => error_response(error),
    }
}

async fn service_release_root(
    State(state): State<GatewayState>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    service_proxy_request(state, key_for("release", None, &id), String::new(), request).await
}

async fn service_release_path(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
    request: Request,
) -> Response {
    service_proxy_request(state, key_for("release", None, &id), path, request).await
}

async fn service_dev_root(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    service_proxy_request(state, dev_key(&task_id, &id), String::new(), request).await
}

async fn service_dev_path(
    State(state): State<GatewayState>,
    Path((task_id, id, path)): Path<(String, String, String)>,
    request: Request,
) -> Response {
    service_proxy_request(state, dev_key(&task_id, &id), path, request).await
}

async fn connect_service_websocket(
    upstream_url: &str,
    headers: &HeaderMap,
    target: &ServiceTarget,
) -> Result<
    (
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        Option<String>,
    ),
    String,
> {
    let mut request = upstream_url
        .into_client_request()
        .map_err(|_| "invalid upstream websocket URL".to_string())?;
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop_header(&lower)
            || matches!(
                lower.as_str(),
                "host" | "cookie" | "origin" | "referer" | "content-length"
            )
            || lower.starts_with("sec-websocket-")
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_str().as_bytes()),
            tokio_tungstenite::tungstenite::http::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            request.headers_mut().insert(name, value);
        }
    }
    let offered = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(offered) = offered.as_deref() {
        if let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(offered) {
            request
                .headers_mut()
                .insert(header::SEC_WEBSOCKET_PROTOCOL, value);
        }
    }
    if let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!(
        "127.0.0.1:{}",
        target.port
    )) {
        request.headers_mut().insert(header::HOST, value);
    }
    if let Ok(value) =
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&target.base_origin)
    {
        request
            .headers_mut()
            .insert(tokio_tungstenite::tungstenite::http::header::ORIGIN, value);
    }
    let (upstream, response) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|error| error.to_string())?;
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
    Ok((upstream, selected))
}

async fn bridge_service_websocket(
    socket: WebSocket,
    upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) {
    let (mut client_tx, mut client_rx) = socket.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();
    let client_to_upstream = async {
        loop {
            let Some(message) = client_rx.next().await else {
                break;
            };
            let Ok(message) = message else { break };
            let mapped = match message {
                Message::Text(text) => Some(UpstreamMessage::Text(text.as_str().into())),
                Message::Binary(bytes) => Some(UpstreamMessage::Binary(bytes.to_vec().into())),
                Message::Ping(bytes) => Some(UpstreamMessage::Ping(bytes.to_vec().into())),
                Message::Pong(bytes) => Some(UpstreamMessage::Pong(bytes.to_vec().into())),
                Message::Close(_) => {
                    let _ = upstream_tx.send(UpstreamMessage::Close(None)).await;
                    break;
                }
            };
            if let Some(mapped) = mapped {
                if upstream_tx.send(mapped).await.is_err() {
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
            let mapped = match message {
                UpstreamMessage::Text(text) => {
                    Some(Message::Text(text.as_str().to_string().into()))
                }
                UpstreamMessage::Binary(bytes) => {
                    Some(Message::Binary(Bytes::from(bytes.to_vec())))
                }
                UpstreamMessage::Ping(bytes) => Some(Message::Ping(Bytes::from(bytes.to_vec()))),
                UpstreamMessage::Pong(bytes) => Some(Message::Pong(Bytes::from(bytes.to_vec()))),
                UpstreamMessage::Close(_) => {
                    let _ = client_tx.close().await;
                    break;
                }
                _ => None,
            };
            if let Some(mapped) = mapped {
                if client_tx.send(mapped).await.is_err() {
                    break;
                }
            }
        }
    };
    tokio::select! {
        _ = client_to_upstream => {}
        _ = upstream_to_client => {}
    }
    let _ = client_tx.close().await;
    let _ = upstream_tx.close().await;
}

async fn not_found() -> Response {
    error_response(AppError::new(codes::NOT_FOUND, "route not found"))
}

fn error_response(error: AppError) -> Response {
    let status = match error.code.as_str() {
        codes::UNAUTHORIZED => StatusCode::UNAUTHORIZED,
        codes::UNKNOWN_APP | codes::NOT_FOUND => StatusCode::NOT_FOUND,
        codes::APP_STOPPED => StatusCode::CONFLICT,
        codes::RATE_LIMITED => StatusCode::TOO_MANY_REQUESTS,
        codes::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
        codes::GATEWAY | codes::SERVICE_FAILED => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    let body = json!({
        "error": {
            "code": error.code,
            "message": error.message,
        }
    });
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{AppConfig, AppManager};
    use crate::types::{AppChannel, TaskContext};
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn is_droppable_browser_overflow_only_drops_moves_and_wheels() {
        assert!(is_droppable_browser_overflow(&json!({ "type": "wheel" })));
        assert!(is_droppable_browser_overflow(
            &json!({ "type": "pointer", "event": "mouseMoved" })
        ));
        assert!(!is_droppable_browser_overflow(
            &json!({ "type": "pointer", "event": "mousePressed" })
        ));
        assert!(!is_droppable_browser_overflow(
            &json!({ "type": "pointer", "event": "mouseReleased" })
        ));
        assert!(!is_droppable_browser_overflow(&json!({ "type": "key" })));
        assert!(!is_droppable_browser_overflow(&json!({ "type": "text" })));
        assert!(!is_droppable_browser_overflow(
            &json!({ "type": "navigate" })
        ));
        assert!(!is_droppable_browser_overflow(
            &json!({ "type": "takeControl" })
        ));
        assert!(is_allowed_browser_message(
            &json!({ "type": "takeControl" })
        ));
        assert!(is_allowed_browser_message(
            &json!({ "type": "releaseControl" })
        ));
        assert!(
            validate_browser_message(&json!({ "type": "frameAck", "seq": 1, "frameId": 2 }))
                .is_ok()
        );
        assert!(validate_browser_message(&json!({ "type": "frameAck", "seq": 1 })).is_err());
        assert!(
            validate_browser_message(&json!({ "type": "setVisible", "visible": false })).is_ok()
        );
        assert!(validate_browser_message(&json!({ "type": "setVisible" })).is_err());
        let offer = "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=recvonly\r\na=mid:0\r\n";
        assert!(validate_receive_only_video_sdp(offer));
        let sendrecv = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=sendrecv\r\n";
        assert!(!validate_receive_only_video_sdp(sendrecv));
        assert!(validate_browser_message(&json!({
            "type": "rtcOffer", "tabId": "tab-user-1", "seq": 1, "sdp": offer
        }))
        .is_ok());
        let audio_offer =
            "v=0\r\ns=-\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\n";
        assert!(!validate_receive_only_video_sdp(audio_offer));
        assert!(validate_browser_message(&json!({
            "type": "rtcOffer", "tabId": "tab-user-1", "seq": 1, "sdp": audio_offer
        }))
        .is_err());
        let candidate = json!({
            "type": "rtcIce", "seq": 1, "rtcId": "rtc-1",
            "candidate": { "candidate": "candidate:1 1 udp 1 127.0.0.1 9 typ host", "sdpMLineIndex": 0 }
        });
        assert!(validate_browser_message(&candidate).is_ok());
        let too_many = json!({
            "type": "rtcIce", "seq": 1, "rtcId": "rtc-1",
            "candidates": (0..33).map(|_| "candidate:x").collect::<Vec<_>>()
        });
        assert!(validate_browser_message(&too_many).is_err());
        let oversized = json!({
            "type": "rtcIce", "seq": 1, "rtcId": "rtc-1",
            "candidate": "a".repeat(2049)
        });
        assert!(validate_browser_message(&oversized).is_err());
        assert!(validate_browser_message(&json!({
            "type": "rtcPresented", "seq": 1, "rtcId": "rtc-1"
        }))
        .is_ok());
        assert!(validate_browser_message(&json!({ "type": "rtcStop", "seq": 1 })).is_err());
    }

    #[tokio::test]
    async fn browser_stream_negotiates_binary_capability_and_forwards_binary_frames() {
        use futures_util::{SinkExt, StreamExt};
        let (manager, root, token, _url) = setup_builtin_host_apps("host-binary").await;
        let port = manager.gateway_port().unwrap();
        let ws_url = format!("ws://127.0.0.1:{port}/apps/release/fakebrowser/browser/stream");
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "type": "auth",
                "access": token,
                "capabilities": ["binary-jpeg-v1"]
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        let auth = ws.next().await.unwrap().unwrap();
        let auth: Value = serde_json::from_str(auth.to_text().unwrap()).unwrap();
        assert_eq!(auth["type"], "auth_ok");
        let capabilities = auth["capabilities"].as_array().unwrap();
        assert!(capabilities.iter().any(|cap| cap == "binary-jpeg-v1"));
        assert!(capabilities
            .iter()
            .any(|cap| cap == BROWSER_VISIBILITY_CAPABILITY));
        assert!(
            !capabilities
                .iter()
                .any(|cap| cap == BROWSER_WEBRTC_CAPABILITY),
            "mock host does not compile a WebRTC encoder"
        );
        // A legacy client (no capabilities) still gets auth_ok and works.
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "type": "subscribe",
                "tabId": "tab-user-1",
                "width": 800,
                "height": 600,
                "dpr": 1,
                "testBinary": true
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        let echo = ws.next().await.unwrap().unwrap();
        let echo: Value = serde_json::from_str(echo.to_text().unwrap()).unwrap();
        assert_eq!(echo["type"], "echo");
        let binary = ws.next().await.unwrap().unwrap();
        assert!(
            binary.is_binary(),
            "negotiated client receives binary frames"
        );
        assert_eq!(binary.into_data().as_ref()[0], 1);
        // RTC signaling with extra media is rejected before reaching the host.
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "type": "rtcOffer",
                "tabId": "tab-user-1",
                "seq": 1,
                "sdp": "v=0\r\ns=-\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\n"
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        let rejected = ws.next().await.unwrap().unwrap();
        let rejected: Value = serde_json::from_str(rejected.to_text().unwrap()).unwrap();
        assert_eq!(rejected["type"], "error");
        assert_eq!(rejected["code"], "invalid_arguments");
        // Legacy client never receives binary frames and can still subscribe.
        let (mut legacy, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        legacy
            .send(tokio_tungstenite::tungstenite::Message::Text(
                json!({ "type": "auth", "access": token })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let auth = legacy.next().await.unwrap().unwrap();
        let auth: Value = serde_json::from_str(auth.to_text().unwrap()).unwrap();
        assert_eq!(auth["type"], "auth_ok");
        legacy
            .send(tokio_tungstenite::tungstenite::Message::Text(
                json!({
                    "type": "subscribe",
                    "tabId": "tab-user-1",
                    "width": 800,
                    "height": 600,
                    "dpr": 1,
                    "testBinary": true
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
        let echo = legacy.next().await.unwrap().unwrap();
        let echo: Value = serde_json::from_str(echo.to_text().unwrap()).unwrap();
        assert_eq!(echo["type"], "echo");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    fn temp_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-app-gw-{}-{}-{}",
            label,
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_source(source: &Path, manifest: Value, ui: Option<&str>) {
        let app = source.join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        if let Some(ui) = ui {
            std::fs::write(app.join("ui/index.html"), ui).unwrap();
        }
    }

    async fn setup(
        label: &str,
        id: &str,
        ui: Value,
        ui_file: Option<&str>,
    ) -> (Arc<AppManager>, PathBuf, AppKey, String) {
        let root = temp_root(label);
        let manager = AppManager::start_with_gateway(AppConfig::new(
            root.join("home/apps"),
            root.join("work"),
        ))
        .await
        .unwrap();
        let source = root.join("src");
        let manifest = json!({
            "id": id,
            "name": "Gateway App",
            "version": "0.1.0",
            "description": "gateway test",
            "channel": "dev",
            "ui": ui
        });
        write_source(&source, manifest, ui_file);
        manager
            .install(&source, AppChannel::Dev, Some(TaskContext::new(7)))
            .await
            .unwrap();
        let key = AppKey::dev(7, id);
        manager.start(&key).await.unwrap();
        let token = manager.app(&key).unwrap().tokens.message.clone();
        (manager, root, key, token)
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    #[tokio::test]
    async fn static_ui_is_served_from_gateway_and_unknown_or_stopped_apps_are_rejected() {
        let (manager, root, key, _token) = setup(
            "static",
            "gwapp",
            json!({ "type": "static", "entry": "ui/index.html" }),
            Some("<h1>static gateway ui</h1>"),
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let record = manager.open_record(&key).unwrap();
        assert_eq!(
            record.url,
            format!("http://127.0.0.1:{port}/apps/dev/7/gwapp/ui/ui/index.html")
        );
        let response = http.get(&record.url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert!(response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        assert_eq!(
            response
                .headers()
                .get("cache-control")
                .and_then(|value| value.to_str().ok()),
            Some("private, no-cache")
        );
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .expect("static ui etag")
            .to_string();
        assert!(etag.starts_with('"') && etag.ends_with('"'), "{etag}");
        assert!(response.text().await.unwrap().contains("static gateway ui"));
        let not_modified = http
            .get(&record.url)
            .header("if-none-match", &etag)
            .send()
            .await
            .unwrap();
        assert_eq!(not_modified.status(), reqwest::StatusCode::NOT_MODIFIED);
        assert_eq!(
            not_modified
                .headers()
                .get("etag")
                .and_then(|value| value.to_str().ok()),
            Some(etag.as_str())
        );
        assert!(not_modified.bytes().await.unwrap().is_empty());

        // Non-numeric task id on the dev route is structured, not a panic.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/not-a-number/gwapp/ui/ui/index.html"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_arguments");

        // Unknown app.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/release/nope/ui/ui/index.html"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "unknown_app");

        // Path traversal attempts never expose data/.
        std::fs::create_dir_all(root.join("home/apps/gwapp/data")).ok();
        std::fs::write(root.join("home/apps/gwapp/data/secret.txt"), b"top secret").unwrap();
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/gwapp/ui/%2e%2e%2fdata%2fsecret.txt"
            ))
            .send()
            .await
            .unwrap();
        assert!(response.status().is_client_error());
        let body = response.text().await.unwrap();
        assert!(!body.contains("top secret"), "{body}");

        manager.stop(&key).await.unwrap();
        let response = http.get(&record.url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "app_stopped");
        assert!(!serde_json::to_string(&manager.list())
            .unwrap()
            .contains("XGRASS_APP_MESSAGE_TOKEN"));
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn messages_require_token_validation_and_drain_into_inbox() {
        let (manager, root, key, token) = setup(
            "messages",
            "chatty",
            json!({ "type": "static", "entry": "ui/index.html" }),
            Some("<h1>chatty</h1>"),
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let url = format!("http://127.0.0.1:{port}/apps/dev/7/chatty/messages");
        let http = client();

        // Missing / wrong token.
        let response = http
            .post(&url)
            .json(&json!({ "text": "hi" }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "unauthorized");

        let response = http
            .post(&url)
            .bearer_auth("wrong-token")
            .json(&json!({ "text": "hi" }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Unknown app is rejected before anything enters the inbox.
        let response = http
            .post(format!(
                "http://127.0.0.1:{port}/apps/release/missing/messages"
            ))
            .bearer_auth(&token)
            .json(&json!({ "text": "hi" }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "unknown_app");

        // Invalid shape and too-large bodies.
        let response = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "text": "hi", "extra": true }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_arguments");

        let response = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "text": "   " }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);

        let huge = json!({ "text": "x".repeat(300 * 1024) }).to_string();
        let response = http
            .post(&url)
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(huge)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "payload_too_large");
        assert!(manager.inbox().is_empty());

        // Valid message queues once and notifies core.
        let mut rx = manager.subscribe();
        let response = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({
                "text": "build finished",
                "markdown": "**build finished**",
                "metadata": { "job": 3 }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::ACCEPTED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert!(body["id"].as_str().is_some_and(|id| !id.is_empty()));
        assert_eq!(manager.inbox().len(), 1);
        let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match event {
            crate::types::AppEvent::MessageQueued { key: event_key } => assert_eq!(event_key, key),
            other => panic!("unexpected event: {other:?}"),
        }
        let drained = manager.drain_inbox();
        assert_eq!(drained.len(), 1);
        let record = &drained[0];
        assert_eq!(record.app_key, "dev:7:chatty");
        assert_eq!(record.app_id, "chatty");
        assert_eq!(record.app_name, "Gateway App");
        assert_eq!(record.app_channel, AppChannel::Dev);
        assert_eq!(record.app_task_id, Some(7));
        assert_eq!(record.text, "build finished");
        assert_eq!(record.markdown.as_deref(), Some("**build finished**"));
        assert_eq!(record.metadata, Some(json!({ "job": 3 })));
        assert!(record.timestamp > 0);
        let record_json = serde_json::to_string(record).unwrap();
        assert!(!record_json.contains(&token), "token leaked into record");
        assert!(manager.drain_inbox().is_empty());

        // Stopped apps reject both messages and UI.
        manager.stop(&key).await.unwrap();
        let response = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "text": "after stop" }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "app_stopped");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn url_ui_redirects_to_validated_loopback_and_rate_limit_applies() {
        let (manager, root, key, token) = setup(
            "urlui",
            "panel",
            json!({ "type": "url", "entry": "http://127.0.0.1:59999/panel" }),
            None,
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let record = manager.open_record(&key).unwrap();
        assert_eq!(
            record.url,
            format!("http://127.0.0.1:{port}/apps/dev/7/panel/ui")
        );
        let response = http.get(&record.url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(
            response
                .headers()
                .get("location")
                .unwrap()
                .to_str()
                .unwrap(),
            "http://127.0.0.1:59999/panel"
        );

        // Rate limit: 20 accepted, the 21st is rejected.
        let url = format!("http://127.0.0.1:{port}/apps/dev/7/panel/messages");
        for index in 0..20 {
            let response = http
                .post(&url)
                .bearer_auth(&token)
                .json(&json!({ "text": format!("msg {index}") }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::ACCEPTED,
                "msg {index}"
            );
        }
        let response = http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "text": "one too many" }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "rate_limited");
        assert_eq!(manager.drain_inbox().len(), 20);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn url_ui_proxied_redirect_uses_controlled_service_subtree_and_rejects_undeclared_port() {
        let (manager, root, key, _token) = setup(
            "serviceui",
            "svcpanel",
            json!({ "type": "url", "entry": "http://127.0.0.1:59998/sub?x=1" }),
            None,
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let url = format!("http://127.0.0.1:{port}/apps/dev/7/svcpanel/ui");

        // Direct local gateway access keeps the historical absolute loopback
        // redirect.
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(
            response
                .headers()
                .get("location")
                .unwrap()
                .to_str()
                .unwrap(),
            "http://127.0.0.1:59998/sub?x=1"
        );

        // Requests through the Harness app proxy get a relative controlled
        // service subtree instead of handing out the node loopback port.
        let response = http
            .get(&url)
            .header("x-xgrass-app-proxy", "1")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(
            response
                .headers()
                .get("location")
                .unwrap()
                .to_str()
                .unwrap(),
            "/apps/dev/7/svcpanel/service/"
        );

        // No service declares port 59998, so the remote service route reports
        // the concrete undeclared-port reason instead of proxying arbitrary
        // loopback ports.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/svcpanel/service/"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_manifest");
        assert!(body["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("59998"));

        // Static/unknown service routes are rejected with concrete errors too.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/svcpanel/service/api/meta"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);

        // Path escape attempts never reach the service resolver.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/svcpanel/service/%2e%2e/api"
            ))
            .send()
            .await
            .unwrap();
        assert!(matches!(
            response.status(),
            reqwest::StatusCode::BAD_REQUEST | reqwest::StatusCode::NOT_FOUND
        ));

        let target = ServiceTarget {
            port: 12345,
            base_path: "/sub".into(),
            base_query: Some("a=1".into()),
            base_origin: "http://127.0.0.1:12345".into(),
        };
        assert_eq!(
            service_upstream_path(&target, "api/items", Some("x=2")),
            "/sub/api/items?a=1&x=2"
        );
        assert_eq!(service_upstream_path(&target, "", None), "/sub?a=1");
        assert!(rewrite_service_location(
            "https://evil.example/x",
            &target,
            "/apps/dev/7/svcpanel/service"
        )
        .is_err());
        assert_eq!(
            rewrite_service_location("/login?next=1", &target, "/apps/dev/7/svcpanel/service")
                .unwrap(),
            "/apps/dev/7/svcpanel/service/login?next=1"
        );

        let _ = key;
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[derive(Default)]
    struct MockPtySessionState {
        app_key: String,
        session_id: String,
        owner: String,
        writes: std::sync::Mutex<Vec<String>>,
        sizes: std::sync::Mutex<Vec<(u16, u16)>>,
        output:
            std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<crate::pty::AppPtyOutput>>>,
    }

    #[derive(Default)]
    struct MockPtyState {
        sessions: std::sync::Mutex<
            std::collections::BTreeMap<(String, String), Arc<MockPtySessionState>>,
        >,
        closed_sessions: std::sync::Mutex<Vec<(String, String)>>,
        closed: std::sync::Mutex<Vec<String>>,
    }

    struct MockPtyHost {
        state: Arc<MockPtyState>,
    }

    struct MockPtySession {
        state: Arc<MockPtySessionState>,
    }

    impl crate::pty::AppPtySession for MockPtySession {
        fn write_text(&self, text: &str) -> Result<(), String> {
            self.state.writes.lock().unwrap().push(text.to_string());
            Ok(())
        }

        fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
            self.state.sizes.lock().unwrap().push((cols, rows));
            Ok(())
        }

        fn attach(&self) -> crate::pty::AppPtyAttachment {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            *self.state.output.lock().unwrap() = Some(tx);
            crate::pty::AppPtyAttachment {
                snapshot: "snapshot-data".into(),
                truncated: false,
                output: rx,
                forward_task: None,
            }
        }
    }

    impl crate::pty::AppPtyHost for MockPtyHost {
        fn user_session(
            &self,
            app_key: &str,
            session_id: &str,
            _cwd: &Path,
        ) -> Result<Arc<dyn crate::pty::AppPtySession>, String> {
            let key = (app_key.to_string(), session_id.to_string());
            let session_state = {
                let mut sessions = self.state.sessions.lock().unwrap();
                sessions
                    .entry(key)
                    .or_insert_with(|| {
                        Arc::new(MockPtySessionState {
                            app_key: app_key.to_string(),
                            session_id: session_id.to_string(),
                            owner: "user".into(),
                            ..Default::default()
                        })
                    })
                    .clone()
            };
            Ok(Arc::new(MockPtySession {
                state: session_state,
            }))
        }

        fn existing_session(
            &self,
            app_key: &str,
            owner: &str,
            session_id: &str,
        ) -> Result<Arc<dyn crate::pty::AppPtySession>, String> {
            let sessions = self.state.sessions.lock().unwrap();
            let session = sessions
                .get(&(app_key.to_string(), session_id.to_string()))
                .filter(|session| session.owner == owner)
                .cloned()
                .ok_or_else(|| format!("unknown {owner} pty session {session_id:?}"))?;
            drop(sessions);
            Ok(Arc::new(MockPtySession { state: session }))
        }

        fn list_user_sessions(&self, app_key: &str) -> Vec<String> {
            self.state
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|session| session.app_key == app_key && session.owner == "user")
                .map(|session| session.session_id.clone())
                .collect()
        }

        fn list_sessions(&self, app_key: &str) -> Vec<crate::types::AppPtySessionInfo> {
            self.state
                .sessions
                .lock()
                .unwrap()
                .values()
                .filter(|session| session.app_key == app_key)
                .map(|session| crate::types::AppPtySessionInfo {
                    id: session.session_id.clone(),
                    owner: session.owner.clone(),
                    name: "shell".into(),
                    alive: true,
                    total_lines: 0,
                })
                .collect()
        }

        fn close_session(&self, app_key: &str, owner: &str, session_id: &str) -> bool {
            let removed = {
                let mut sessions = self.state.sessions.lock().unwrap();
                let key = (app_key.to_string(), session_id.to_string());
                if sessions
                    .get(&key)
                    .is_some_and(|session| session.owner == owner)
                {
                    sessions.remove(&key)
                } else {
                    None
                }
            };
            if removed.is_some() {
                self.state
                    .closed_sessions
                    .lock()
                    .unwrap()
                    .push((app_key.to_string(), session_id.to_string()));
                true
            } else {
                false
            }
        }

        fn close_app(&self, app_key: &str) {
            self.state.closed.lock().unwrap().push(app_key.to_string());
        }
    }

    async fn connect_mock_pty_socket(
        port: u16,
        key: &AppKey,
        session: &str,
    ) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>
    {
        let base = match key {
            AppKey::Release { id } => format!("/apps/release/{id}"),
            AppKey::Dev { task_id, id } => format!("/apps/dev/{task_id}/{id}"),
        };
        let (ws, _) = tokio_tungstenite::connect_async(format!(
            "ws://127.0.0.1:{port}{base}/pty?session={session}"
        ))
        .await
        .unwrap();
        ws
    }

    async fn next_ws_json(
        ws: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    ) -> Value {
        let message =
            tokio::time::timeout(Duration::from_secs(3), futures_util::StreamExt::next(ws))
                .await
                .expect("timed out waiting for pty message")
                .expect("socket closed")
                .expect("pty message");
        let text = match message {
            tokio_tungstenite::tungstenite::Message::Text(text) => text.to_string(),
            other => panic!("expected text message, got {other:?}"),
        };
        serde_json::from_str::<Value>(&text).unwrap()
    }

    #[tokio::test]
    async fn pty_websocket_streams_snapshot_input_resize_and_output() {
        use futures_util::SinkExt;

        let root = temp_root("pty-ws");
        let release_root = root.join("home/apps");
        std::fs::create_dir_all(&release_root).unwrap();
        let host_root = release_root.join("ptyapp");
        std::fs::create_dir_all(host_root.join("app/ui")).unwrap();
        std::fs::write(host_root.join(".builtin"), "builtin\n").unwrap();
        std::fs::write(host_root.join("app/ui/index.html"), "<h1>pty</h1>").unwrap();
        std::fs::write(
            host_root.join("app/app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "ptyapp",
                "name": "PTY App",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "pty": true },
                "mcp": [{ "name": "pty", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        let manager = AppManager::start_with_gateway(
            AppConfig::new(&release_root, root.join("work")).with_builtin_apps(&release_root),
        )
        .await
        .unwrap();
        let state = Arc::new(MockPtyState::default());
        manager.attach_pty(Arc::new(MockPtyHost {
            state: state.clone(),
        }));
        let port = manager.gateway_port().unwrap();
        let key = AppKey::release("ptyapp");
        manager.start(&key).await.unwrap();

        let (mut ws, _) = tokio_tungstenite::connect_async(format!(
            "ws://127.0.0.1:{port}/apps/release/ptyapp/pty?session=main"
        ))
        .await
        .unwrap();
        let snapshot = next_ws_json(&mut ws).await;
        assert_eq!(snapshot["type"], "raw_snapshot");
        assert_eq!(snapshot["data"], "snapshot-data");
        assert_eq!(snapshot["truncated"], false);
        let session = state
            .sessions
            .lock()
            .unwrap()
            .get(&("release:ptyapp".to_string(), "main".to_string()))
            .cloned()
            .expect("mock session registered");

        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"input","data":"echo hi\r"}"#.into(),
        ))
        .await
        .unwrap();
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"resize","cols":120,"rows":40}"#.into(),
        ))
        .await
        .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while (session.writes.lock().unwrap().is_empty()
            || session.sizes.lock().unwrap().is_empty())
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(session.writes.lock().unwrap().as_slice(), ["echo hi\r"]);
        assert_eq!(session.sizes.lock().unwrap().as_slice(), [(120, 40)]);

        let sender = session
            .output
            .lock()
            .unwrap()
            .clone()
            .expect("attached output");
        sender
            .send(crate::pty::AppPtyOutput::Data(b"live\r\n".to_vec()))
            .unwrap();
        let live = next_ws_json(&mut ws).await;
        assert_eq!(live["type"], "data");
        assert_eq!(live["data"], "live\r\n");

        sender.send(crate::pty::AppPtyOutput::Exit).unwrap();
        let exit = next_ws_json(&mut ws).await;
        assert_eq!(exit["type"], "exit");
        let _ = ws.close(None).await;

        // Stopping the app closes its PTY sessions; closing the tab did not.
        assert!(state.closed.lock().unwrap().is_empty());
        manager.stop(&key).await.unwrap();
        assert_eq!(state.closed.lock().unwrap().as_slice(), ["release:ptyapp"]);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn pty_sessions_are_isolated_listed_created_and_deleted() {
        use futures_util::SinkExt;

        let root = temp_root("pty-sessions");
        let release_root = root.join("home/apps");
        std::fs::create_dir_all(&release_root).unwrap();
        let host_root = release_root.join("ptyapp");
        std::fs::create_dir_all(host_root.join("app/ui")).unwrap();
        std::fs::write(host_root.join(".builtin"), "builtin\n").unwrap();
        std::fs::write(host_root.join("app/ui/index.html"), "<h1>pty</h1>").unwrap();
        std::fs::write(
            host_root.join("app/app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "ptyapp",
                "name": "PTY App",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "pty": true },
                "mcp": [{ "name": "pty", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        let manager = AppManager::start_with_gateway(
            AppConfig::new(&release_root, root.join("work")).with_builtin_apps(&release_root),
        )
        .await
        .unwrap();
        let state = Arc::new(MockPtyState::default());
        manager.attach_pty(Arc::new(MockPtyHost {
            state: state.clone(),
        }));
        let port = manager.gateway_port().unwrap();
        let key = AppKey::release("ptyapp");
        manager.start(&key).await.unwrap();
        let http = client();
        let open_url = manager.open_record(&key).unwrap().url;
        let pty_access = open_url
            .split("ptyAccess=")
            .nth(1)
            .expect("host pty open URL carries a run capability")
            .to_string();
        assert!(!pty_access.starts_with("xg_"));
        assert!(!open_url.contains("XGRASS_APP"));

        // A session query parameter is required and validated.
        let response = http
            .get(format!("http://127.0.0.1:{port}/apps/release/ptyapp/pty"))
            .header("connection", "Upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_arguments");

        let mut alpha = connect_mock_pty_socket(port, &key, "alpha").await;
        assert_eq!(next_ws_json(&mut alpha).await["type"], "raw_snapshot");
        let mut beta = connect_mock_pty_socket(port, &key, "beta").await;
        assert_eq!(next_ws_json(&mut beta).await["type"], "raw_snapshot");

        let list_url = format!("http://127.0.0.1:{port}/apps/release/ptyapp/pty/sessions");
        let listed: Value = http
            .get(&list_url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(listed["sessions"], json!(["alpha", "beta"]));

        let (alpha_state, beta_state) = {
            let sessions = state.sessions.lock().unwrap();
            (
                sessions
                    .get(&("release:ptyapp".to_string(), "alpha".to_string()))
                    .cloned()
                    .unwrap(),
                sessions
                    .get(&("release:ptyapp".to_string(), "beta".to_string()))
                    .cloned()
                    .unwrap(),
            )
        };

        // Output only reaches the attached socket of the same session.
        alpha_state
            .output
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .send(crate::pty::AppPtyOutput::Data(b"alpha-only\r\n".to_vec()))
            .unwrap();
        let alpha_message = next_ws_json(&mut alpha).await;
        assert_eq!(alpha_message["type"], "data");
        assert_eq!(alpha_message["data"], "alpha-only\r\n");
        assert!(
            tokio::time::timeout(
                Duration::from_millis(150),
                futures_util::StreamExt::next(&mut beta),
            )
            .await
            .is_err(),
            "beta socket must not receive alpha output"
        );

        // Input and resize only reach the addressed session.
        beta.send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"input","data":"beta\r"}"#.into(),
        ))
        .await
        .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while beta_state.writes.lock().unwrap().is_empty() && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(beta_state.writes.lock().unwrap().as_slice(), ["beta\r"]);
        assert!(alpha_state.writes.lock().unwrap().is_empty());

        // Explicit create returns a fresh session slot.
        let created: Value = http
            .post(&list_url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let created_id = created["sessionId"].as_str().unwrap().to_string();
        assert!(created_id.starts_with("session-"));
        let listed: Value = http
            .get(&list_url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            listed["sessions"],
            json!(["alpha", "beta", created_id.as_str()])
        );

        // Delete closes only that session slot.
        let deleted = http
            .delete(format!("{list_url}/alpha"))
            .send()
            .await
            .unwrap();
        assert_eq!(deleted.status(), reqwest::StatusCode::OK);
        let deleted_body: Value = deleted.json().await.unwrap();
        assert_eq!(deleted_body["closed"], true);
        assert_eq!(
            state.closed_sessions.lock().unwrap().as_slice(),
            [("release:ptyapp".to_string(), "alpha".to_string())]
        );
        let listed: Value = http
            .get(&list_url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(listed["sessions"], json!(["beta", created_id.as_str()]));
        let missing = http
            .delete(format!("{list_url}/alpha"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

        // view=all lists owner/name/alive/totalLines metadata for both kinds.
        let worker_id = "term-worker1".to_string();
        state.sessions.lock().unwrap().insert(
            (key.as_string(), worker_id.clone()),
            Arc::new(MockPtySessionState {
                app_key: key.as_string(),
                session_id: worker_id.clone(),
                owner: "worker".into(),
                ..Default::default()
            }),
        );
        // New-sensitive PTY views reject missing/invalid host capabilities.
        let no_access = http
            .get(format!("{list_url}?view=all"))
            .send()
            .await
            .unwrap();
        assert_eq!(no_access.status(), reqwest::StatusCode::UNAUTHORIZED);
        let wrong_access = http
            .get(format!("{list_url}?view=all&ptyAccess=wrong"))
            .send()
            .await
            .unwrap();
        assert_eq!(wrong_access.status(), reqwest::StatusCode::UNAUTHORIZED);
        let all: Value = http
            .get(format!("{list_url}?view=all&ptyAccess={pty_access}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let sessions = all["sessions"].as_array().unwrap();
        let worker = sessions
            .iter()
            .find(|entry| entry["id"] == worker_id.as_str())
            .expect("worker session in view=all");
        assert_eq!(worker["owner"], "worker");
        assert_eq!(worker["alive"], true);
        assert!(worker["name"].is_string());
        assert!(worker["totalLines"].as_u64().is_some());
        assert!(sessions
            .iter()
            .any(|entry| entry["id"] == "beta" && entry["owner"] == "user"));

        // Explicit owner WebSockets attach only existing sessions belonging
        // to this app; they never create a missing user PTY.
        let (mut worker_ws, _) = tokio_tungstenite::connect_async(format!(
            "ws://127.0.0.1:{port}/apps/release/ptyapp/pty?owner=worker&session={worker_id}&ptyAccess={pty_access}"
        ))
        .await
        .unwrap();
        assert_eq!(next_ws_json(&mut worker_ws).await["type"], "raw_snapshot");
        let _ = worker_ws.close(None).await;

        let upgrade = |query: &str| {
            http.get(format!(
                "http://127.0.0.1:{port}/apps/release/ptyapp/pty?{query}"
            ))
            .header("connection", "Upgrade")
            .header("upgrade", "websocket")
            .header("sec-websocket-version", "13")
            .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
            .send()
        };
        let unauth_worker = upgrade(&format!("owner=worker&session={worker_id}"))
            .await
            .unwrap();
        assert_eq!(unauth_worker.status(), reqwest::StatusCode::UNAUTHORIZED);
        let unknown_owner = upgrade(&format!("owner=bot&session=beta&ptyAccess={pty_access}"))
            .await
            .unwrap();
        assert_eq!(unknown_owner.status(), reqwest::StatusCode::BAD_REQUEST);
        let missing_worker = upgrade(&format!(
            "owner=worker&session=missing-worker&ptyAccess={pty_access}"
        ))
        .await
        .unwrap();
        assert_eq!(missing_worker.status(), reqwest::StatusCode::NOT_FOUND);
        let missing_user = upgrade(&format!(
            "owner=user&session=missing-user&ptyAccess={pty_access}"
        ))
        .await
        .unwrap();
        assert_eq!(missing_user.status(), reqwest::StatusCode::NOT_FOUND);
        assert!(!state
            .sessions
            .lock()
            .unwrap()
            .contains_key(&(key.as_string(), "missing-worker".to_string())));
        assert!(!state
            .sessions
            .lock()
            .unwrap()
            .contains_key(&(key.as_string(), "missing-user".to_string())));

        // Owner mismatch never closes the other owner's session; a matching
        // owner removes it so a later refresh cannot resurrect it.
        let unauth_delete = http
            .delete(format!("{list_url}/{worker_id}?owner=worker"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_delete.status(), reqwest::StatusCode::UNAUTHORIZED);
        let mismatch = http
            .delete(format!(
                "{list_url}/{worker_id}?owner=user&ptyAccess={pty_access}"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(mismatch.status(), reqwest::StatusCode::NOT_FOUND);
        let closed_worker = http
            .delete(format!(
                "{list_url}/{worker_id}?owner=worker&ptyAccess={pty_access}"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(closed_worker.status(), reqwest::StatusCode::OK);
        let after_worker: Value = http
            .get(format!("{list_url}?view=all&ptyAccess={pty_access}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(after_worker["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["id"] != worker_id.as_str()));
        let unknown_owner_delete = http
            .delete(format!("{list_url}/beta?owner=bot&ptyAccess={pty_access}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            unknown_owner_delete.status(),
            reqwest::StatusCode::BAD_REQUEST
        );

        let _ = alpha.close(None).await;
        let _ = beta.close(None).await;
        manager.stop(&key).await.unwrap();
        assert_eq!(state.closed.lock().unwrap().as_slice(), ["release:ptyapp"]);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn pty_websocket_route_requires_a_running_host_pty_app() {
        let root = temp_root("pty");
        let release_root = root.join("home/apps");
        let workdir = root.join("work");
        std::fs::create_dir_all(&release_root).unwrap();
        // Simulate a seeded built-in app with host.pty (ordinary installs reject it).
        let host_root = release_root.join("ptyapp");
        std::fs::create_dir_all(host_root.join("app/ui")).unwrap();
        std::fs::write(host_root.join(".builtin"), "builtin\n").unwrap();
        std::fs::write(host_root.join("app/ui/index.html"), "<h1>pty</h1>").unwrap();
        std::fs::write(
            host_root.join("app/app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "ptyapp",
                "name": "PTY App",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "pty": true },
                "mcp": [{ "name": "pty", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        // Ordinary app without host.pty.
        write_source(
            &root.join("plain-src"),
            json!({
                "id": "plain",
                "name": "Plain",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" }
            }),
            Some("<h1>plain</h1>"),
        );
        let manager = AppManager::start_with_gateway(
            AppConfig::new(&release_root, &workdir).with_builtin_apps(&release_root),
        )
        .await
        .unwrap();
        let port = manager.gateway_port().unwrap();
        let http = client();
        let upgrade = |path: String| {
            http.get(path)
                .header("connection", "Upgrade")
                .header("upgrade", "websocket")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                .send()
        };

        // Unknown app.
        let response = upgrade(format!(
            "http://127.0.0.1:{port}/apps/release/missing/pty?session=s1"
        ))
        .await
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "unknown_app");

        // Not running yet.
        let response = upgrade(format!(
            "http://127.0.0.1:{port}/apps/release/ptyapp/pty?session=s1"
        ))
        .await
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "app_stopped");

        // Running host.pty app without an attached PTY bridge fails cleanly.
        let key = AppKey::release("ptyapp");
        manager.start(&key).await.unwrap();
        let response = upgrade(format!(
            "http://127.0.0.1:{port}/apps/release/ptyapp/pty?session=s1"
        ))
        .await
        .unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::INTERNAL_SERVER_ERROR
        );
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "gateway");

        // Running app without host.pty is rejected.
        manager
            .install(&root.join("plain-src"), AppChannel::Release, None)
            .await
            .unwrap();
        manager.start(&AppKey::release("plain")).await.unwrap();
        let response = upgrade(format!(
            "http://127.0.0.1:{port}/apps/release/plain/pty?session=s1"
        ))
        .await
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "invalid_arguments");

        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    fn host_view(theme: &str, font_size: u32, locale: &str) -> HostSettingsView {
        HostSettingsView {
            locale: locale.into(),
            theme: theme.into(),
            palette: "neutral".into(),
            font_size,
            workdir: "D:/work/project".into(),
            color_scheme: if theme == "light" { "light" } else { "dark" }.into(),
        }
    }

    #[tokio::test]
    async fn host_settings_route_is_readonly_and_contains_no_secrets() {
        let (manager, root, key, _token) = setup(
            "host-settings",
            "hsapp",
            json!({ "type": "static", "entry": "ui/index.html" }),
            Some("<h1>host settings</h1>"),
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let dev_url = format!("http://127.0.0.1:{port}/apps/dev/7/hsapp/host/settings");
        let response = http.get(&dev_url).send().await.unwrap();
        let fallback: HostSettingsView = response.json().await.unwrap();
        assert_eq!(fallback.palette, "neutral");
        assert_eq!(fallback.font_size, 13);

        let mut view = host_view("dark", 16, "en");
        view.palette = "ocean".into();
        manager.publish_host_settings(view.clone());
        let response = http.get(&dev_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["locale"], "en");
        assert_eq!(body["theme"], "dark");
        assert_eq!(body["palette"], "ocean");
        assert_eq!(body["fontSize"], 16);
        assert_eq!(body["workdir"], "D:/work/project");
        assert_eq!(body["colorScheme"], "dark");
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "colorScheme",
                "fontSize",
                "locale",
                "palette",
                "theme",
                "workdir"
            ]
        );
        let serialized = body.to_string().to_ascii_lowercase();
        for forbidden in [
            "apikey",
            "token",
            "baseurl",
            "websearch",
            "httpproxy",
            "permission",
            "browser",
            "cua",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "leaked {forbidden}: {serialized}"
            );
        }

        // Release route serves the same snapshot.
        let release_source = root.join("release-hs");
        write_source(
            &release_source,
            json!({
                "id": "relhs",
                "name": "Release Host Settings",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" }
            }),
            Some("<h1>release host settings</h1>"),
        );
        manager
            .install(&release_source, AppChannel::Release, None)
            .await
            .unwrap();
        let release_key = AppKey::release("relhs");
        manager.start(&release_key).await.unwrap();
        let updated = host_view("light", 12, "zh");
        manager.publish_host_settings(updated.clone());
        let release_url = format!("http://127.0.0.1:{port}/apps/release/relhs/host/settings");
        let response = http.get(&release_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: HostSettingsView = response.json().await.unwrap();
        assert_eq!(body, updated);

        // Writes on settings or events are always 405.
        let events_url = format!("http://127.0.0.1:{port}/apps/dev/7/hsapp/host/settings/events");
        let release_events_url =
            format!("http://127.0.0.1:{port}/apps/release/relhs/host/settings/events");
        for url in [&dev_url, &release_url, &events_url, &release_events_url] {
            let response = http
                .post(url)
                .json(&json!({ "theme": "dark" }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::METHOD_NOT_ALLOWED,
                "POST {url}"
            );
            let response = http
                .put(url)
                .json(&json!({ "theme": "dark" }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::METHOD_NOT_ALLOWED,
                "PUT {url}"
            );
            let response = http
                .patch(url)
                .json(&json!({ "theme": "dark" }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::METHOD_NOT_ALLOWED,
                "PATCH {url}"
            );
            let response = http.delete(url).send().await.unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::METHOD_NOT_ALLOWED,
                "DELETE {url}"
            );
        }

        // Unknown app -> 404; stopped app -> same error as UI routes.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/missing/host/settings"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        manager.stop(&key).await.unwrap();
        let response = http.get(&dev_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "app_stopped");
        let response = http.get(&events_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);

        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn host_settings_sse_sends_current_snapshot_then_updates() {
        use futures_util::StreamExt;

        let (manager, root, _key, _token) = setup(
            "host-settings-sse",
            "sseapp",
            json!({ "type": "static", "entry": "ui/index.html" }),
            Some("<h1>sse</h1>"),
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let events_url = format!("http://127.0.0.1:{port}/apps/dev/7/sseapp/host/settings/events");
        let first_view = host_view("dark", 15, "en");
        manager.publish_host_settings(first_view.clone());

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let handle = tokio::spawn(async move {
            let response = client().get(&events_url).send().await.unwrap();
            assert_eq!(response.status(), reqwest::StatusCode::OK);
            let content_type = response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .to_ascii_lowercase();
            assert!(
                content_type.starts_with("text/event-stream"),
                "{content_type}"
            );
            let mut stream = response.bytes_stream();
            let mut buffer = String::new();
            while let Some(chunk) = stream.next().await {
                let bytes = match chunk {
                    Ok(bytes) => bytes,
                    Err(_) => break,
                };
                buffer.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(position) = buffer.find("\n\n") {
                    let block = buffer[..position].to_string();
                    buffer.drain(..position + 2);
                    let mut event_name: Option<String> = None;
                    let mut data_lines = Vec::new();
                    for line in block.lines() {
                        if let Some(value) = line.strip_prefix("event:") {
                            event_name = Some(value.trim().to_string());
                        } else if let Some(value) = line.strip_prefix("data:") {
                            data_lines.push(value.trim_start().to_string());
                        }
                    }
                    if event_name.as_deref() == Some("settings") && !data_lines.is_empty() {
                        if tx.send(data_lines.join("\n")).is_err() {
                            return;
                        }
                    }
                }
            }
        });

        let first = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("first SSE frame timed out")
            .expect("SSE stream closed");
        let first_parsed: HostSettingsView = serde_json::from_str(&first).unwrap();
        assert_eq!(first_parsed, first_view);

        let second_view = host_view("light", 18, "zh");
        manager.publish_host_settings(second_view.clone());
        let second = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("second SSE frame timed out")
            .expect("SSE stream closed");
        let second_parsed: HostSettingsView = serde_json::from_str(&second).unwrap();
        assert_eq!(second_parsed, second_view);

        handle.abort();
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    async fn spawn_sse_reader(
        url: String,
        last_event_id: Option<String>,
    ) -> (
        tokio::sync::mpsc::UnboundedReceiver<(String, String, String)>,
        tokio::task::JoinHandle<()>,
    ) {
        use futures_util::StreamExt;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<(String, String, String)>();
        let handle = tokio::spawn(async move {
            let mut request = client().get(&url);
            if let Some(last) = last_event_id {
                request = request.header("last-event-id", last);
            }
            let response = request.send().await.unwrap();
            if response.status() != reqwest::StatusCode::OK {
                return;
            }
            let mut stream = response.bytes_stream();
            let mut buffer = String::new();
            while let Some(chunk) = stream.next().await {
                let bytes = match chunk {
                    Ok(bytes) => bytes,
                    Err(_) => break,
                };
                buffer.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(position) = buffer.find("\n\n") {
                    let block = buffer[..position].to_string();
                    buffer.drain(..position + 2);
                    let mut name = String::new();
                    let mut id = String::new();
                    let mut data = Vec::new();
                    for line in block.lines() {
                        if let Some(value) = line.strip_prefix("event:") {
                            name = value.trim().to_string();
                        } else if let Some(value) = line.strip_prefix("id:") {
                            id = value.trim().to_string();
                        } else if let Some(value) = line.strip_prefix("data:") {
                            data.push(value.trim_start().to_string());
                        }
                    }
                    if !name.is_empty() && !data.is_empty() {
                        if tx.send((name, id, data.join("\n"))).is_err() {
                            return;
                        }
                    }
                }
            }
        });
        (rx, handle)
    }

    #[tokio::test]
    async fn activity_sse_snapshot_increments_replay_overflow_and_cleanup() {
        let (manager, root, key, _token) = setup(
            "activity-sse",
            "actapp",
            json!({ "type": "static", "entry": "ui/index.html" }),
            Some("<h1>activity</h1>"),
        )
        .await;
        let port = manager.gateway_port().unwrap();
        let url = format!("http://127.0.0.1:{port}/apps/dev/7/actapp/host/activity/events");
        let http = client();

        // Read-only and running-only routes.
        let response = http.post(&url).json(&json!({})).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::METHOD_NOT_ALLOWED);
        let missing = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/missing/host/activity/events"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), reqwest::StatusCode::NOT_FOUND);

        // First connection starts with an empty snapshot.
        let (mut rx, first_handle) = spawn_sse_reader(url.clone(), None).await;
        let (name, id, data) = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "snapshot");
        let snapshot: Value = serde_json::from_str(&data).unwrap();
        let generation = snapshot["generation"].as_u64().unwrap();
        let snapshot_seq = snapshot["seq"].as_u64().unwrap();
        assert_eq!(id, format!("{generation}:{snapshot_seq}"));
        assert_eq!(snapshot["events"], json!([]));

        // Sensitive fields must be stripped from detail even if a caller sends them.
        let call = manager
            .activity_started(
                &key,
                "call-1",
                "app-actapp-tools",
                "update",
                Some(json!({
                    "sessionId": "term-abc",
                    "submitted": true,
                    "text": "rm -rf secret",
                    "token": "tok-secret",
                    "output": "hidden output",
                    "path": "C:\\private\\file",
                })),
            )
            .expect("activity call");
        manager.activity_finished(
            &call,
            "succeeded",
            Some(json!({
                "submitted": true,
                "lineBegin": 0,
                "lineEnd": 3,
                "totalLines": 9,
                "truncated": false,
                "output": "hidden output",
                "token": "tok-secret",
            })),
        );

        let (name, id, data) = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "activity");
        assert_eq!(id, format!("{generation}:{}", snapshot_seq + 1));
        let started: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(started["callId"], "call-1");
        assert_eq!(started["source"], "worker");
        assert_eq!(started["server"], "app-actapp-tools");
        assert_eq!(started["tool"], "update");
        assert_eq!(started["phase"], "started");
        assert!(started["ts"].as_i64().is_some());
        let detail = started["detail"].as_object().unwrap();
        assert_eq!(
            detail.get("sessionId").and_then(Value::as_str),
            Some("term-abc")
        );
        assert_eq!(detail.get("submitted").and_then(Value::as_bool), Some(true));
        assert!(detail.get("text").is_none());
        assert!(detail.get("token").is_none());
        assert!(detail.get("output").is_none());
        assert!(detail.get("path").is_none());

        let (name, id, data) = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "activity");
        assert_eq!(id, format!("{generation}:{}", snapshot_seq + 2));
        let finished: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(finished["phase"], "succeeded");
        let detail = finished["detail"].as_object().unwrap();
        assert_eq!(detail.get("lineEnd").and_then(Value::as_u64), Some(3));
        assert_eq!(detail.get("totalLines").and_then(Value::as_u64), Some(9));
        assert!(detail.get("output").is_none());
        assert!(detail.get("token").is_none());
        let serialized = format!("{started}{finished}");
        assert!(!serialized.contains("hidden output"));
        assert!(!serialized.contains("tok-secret"));
        assert!(!serialized.contains("private"));

        // Reconnect with Last-Event-ID replays only the missing increment.
        let (mut replay_rx, replay_handle) = spawn_sse_reader(
            url.clone(),
            Some(format!("{generation}:{}", snapshot_seq + 1)),
        )
        .await;
        let (name, id, data) = tokio::time::timeout(Duration::from_secs(3), replay_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "activity");
        assert_eq!(id, format!("{generation}:{}", snapshot_seq + 2));
        let replayed: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(replayed["phase"], "succeeded");
        replay_handle.abort();
        first_handle.abort();

        // A stale generation or an overflowed log falls back to a snapshot,
        // and the snapshot stays bounded to at most 64 records.
        let (mut stale_rx, stale_handle) =
            spawn_sse_reader(url.clone(), Some("999:1".to_string())).await;
        let (name, _id, data) = tokio::time::timeout(Duration::from_secs(3), stale_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "snapshot");
        let _: Value = serde_json::from_str(&data).unwrap();
        stale_handle.abort();

        for index in 0..70u32 {
            let call = manager
                .activity_started(
                    &key,
                    &format!("bulk-{index}"),
                    "app-actapp-tools",
                    "list",
                    None,
                )
                .unwrap();
            manager.activity_finished(&call, "succeeded", None);
        }
        let (mut overflow_rx, overflow_handle) = spawn_sse_reader(
            url.clone(),
            Some(format!("{generation}:{}", snapshot_seq + 2)),
        )
        .await;
        let (name, _id, data) = tokio::time::timeout(Duration::from_secs(3), overflow_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(name, "snapshot");
        let snapshot: Value = serde_json::from_str(&data).unwrap();
        let events = snapshot["events"].as_array().unwrap();
        assert!(!events.is_empty() && events.len() <= 64, "{}", events.len());
        assert!(events.iter().all(|event| event.get("seq").is_some()));
        overflow_handle.abort();

        manager.stop(&key).await.unwrap();
        assert!(manager
            .activity_started(&key, "after-stop", "srv", "tool", None)
            .is_none());
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "app_stopped");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn gateway_port_file_is_written_and_cleaned_on_shutdown() {
        let root = temp_root("port");
        let manager = AppManager::start_with_gateway(AppConfig::new(
            root.join("home/apps"),
            root.join("work"),
        ))
        .await
        .unwrap();
        let port = manager.gateway_port().unwrap();
        let port_file = root.join("home/apps/.gateway-port");
        assert_eq!(
            std::fs::read_to_string(&port_file).unwrap().trim(),
            port.to_string()
        );
        let http = client();
        let response = http
            .get(format!("http://127.0.0.1:{port}/unknown"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "not_found");
        manager.shutdown().await;
        assert!(!port_file.exists());
        assert!(manager.gateway_port().is_none());
        assert!(http
            .get(format!("http://127.0.0.1:{port}/unknown"))
            .send()
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    struct MockBrowserHost {
        closed: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl crate::host::AppBrowserHost for MockBrowserHost {
        fn list_tabs<'a>(
            &'a self,
            _app_key: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "tabs": [{
                        "id": "tab-user-1",
                        "owner": "user",
                        "taskId": null,
                        "title": "Mock",
                        "url": "https://example.test/",
                        "active": false
                    }]
                }))
            })
        }

        fn create_tab<'a>(
            &'a self,
            _app_key: &'a str,
            body: Value,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "id": "tab-created",
                    "owner": "user",
                    "taskId": null,
                    "title": "",
                    "url": body.get("url").and_then(Value::as_str).unwrap_or("about:blank"),
                    "active": false
                }))
            })
        }

        fn delete_tab<'a>(
            &'a self,
            _app_key: &'a str,
            tab_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move { Ok(json!({ "closed": true, "id": tab_id })) })
        }

        fn subscribe(
            &self,
            _app_key: &str,
            outbound: crate::host::BrowserStreamOutbound,
            options: crate::host::BrowserStreamOptions,
        ) -> Result<tokio::sync::mpsc::Sender<Value>, AppError> {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Value>(8);
            let control = outbound.control;
            let frames = outbound.frames;
            let binary_allowed = options.binary_frames;
            tokio::spawn(async move {
                while let Some(message) = rx.recv().await {
                    let binary = binary_allowed
                        && message.get("testBinary").and_then(Value::as_bool) == Some(true);
                    if control
                        .send(json!({ "type": "echo", "value": message }))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    if binary {
                        let _ = frames
                            .send(crate::host::BrowserStreamMessage::Binary(vec![
                                1, 0, 0, 0, 2, b'{', b'}', 0xff, 0xd8,
                            ]))
                            .await;
                    }
                }
            });
            Ok(tx)
        }

        fn close_app(&self, _app_key: &str) {
            self.closed
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }

        fn shutdown(&self) {}
    }

    struct MockLibraryHost;

    impl crate::host::AppLibraryHost for MockLibraryHost {
        fn handle<'a>(
            &'a self,
            _app_key: &'a str,
            request: crate::host::LibraryHostRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "ok": true,
                    "path": request.path,
                    "offset": request
                        .query
                        .iter()
                        .find(|(name, _)| name == "offset")
                        .map(|(_, value)| value.clone()),
                }))
            })
        }
    }

    async fn setup_builtin_host_apps(label: &str) -> (Arc<AppManager>, PathBuf, String, String) {
        let root = temp_root(label);
        let builtin = root.join("builtin");
        for id in ["fakebrowser", "otherbrowser"] {
            let app = builtin.join(id).join("app");
            std::fs::create_dir_all(app.join("ui")).unwrap();
            std::fs::write(
                app.join("app.json"),
                serde_json::to_string_pretty(&json!({
                    "id": id,
                    "name": id,
                    "version": "0.1.0",
                    "channel": "release",
                    "ui": { "type": "static", "entry": "ui/index.html" },
                    "host": { "browser": true },
                    "mcp": [{ "name": "browser", "command": "host", "args": [] }]
                }))
                .unwrap(),
            )
            .unwrap();
            std::fs::write(app.join("ui/index.html"), "<h1>host ui</h1>").unwrap();
        }
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        manager.attach_browser(Arc::new(MockBrowserHost {
            closed: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }));
        let key = AppKey::release("fakebrowser");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        let token = url
            .split('#')
            .nth(1)
            .and_then(|fragment| fragment.strip_prefix("browserAccess="))
            .expect("browser access fragment")
            .split('&')
            .next()
            .unwrap()
            .to_string();
        assert!(!url.contains("browserAccess=") || url.starts_with("http://127.0.0.1:"));
        assert!(
            !url.contains('?'),
            "access token must be in the fragment, not query: {url}"
        );
        (manager, root, token, url)
    }

    #[tokio::test]
    async fn host_browser_routes_require_per_run_tokens_and_reject_cross_app_or_stale_tokens() {
        use futures_util::{SinkExt, StreamExt};
        let (manager, root, token, open_url) = setup_builtin_host_apps("host-access").await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let base = format!("http://127.0.0.1:{port}/apps/release");

        // Missing token (even if placed in a query string) is rejected.
        let response = http
            .get(format!(
                "{base}/fakebrowser/browser/tabs?browserAccess={token}"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");
        assert!(body.get("error").is_none());
        // Wrong token.
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", "wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        // Correct token (dedicated header) works.
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["tabs"][0]["id"], "tab-user-1");
        // POST / DELETE routes also require the header.
        let response = http
            .post(format!("{base}/fakebrowser/browser/tabs"))
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .post(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.json::<Value>().await.unwrap()["id"], "tab-created");

        // Another host app has its own token; the first token is rejected.
        let other_key = AppKey::release("otherbrowser");
        manager.start(&other_key).await.unwrap();
        let other_url = manager.open_record(&other_key).unwrap().url;
        let other_token = other_url
            .split("#browserAccess=")
            .nth(1)
            .unwrap()
            .to_string();
        assert_ne!(token, other_token);
        let response = http
            .get(format!("{base}/otherbrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(format!("{base}/otherbrowser/browser/tabs"))
            .header("x-browser-access", &other_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);

        // WebSocket: first packet auth is mandatory and whitelisted only.
        let ws_url = format!("ws://127.0.0.1:{port}/apps/release/fakebrowser/browser/stream");
        let (mut bad, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        bad.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({ "type": "auth", "access": "bad-token" })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let message = bad.next().await.unwrap().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["type"], "error");
        assert_eq!(value["code"], "unauthorized");

        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        // A non-auth first packet must not reach the host.
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({ "type": "subscribe", "tabId": "x" })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let message = ws.next().await.unwrap().unwrap();
        let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_eq!(value["code"], "unauthorized");
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({ "type": "auth", "access": token })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        macro_rules! next_json {
            () => {{
                let message = ws.next().await.unwrap().unwrap();
                let text = message.to_text().unwrap();
                serde_json::from_str::<Value>(text).unwrap()
            }};
        }
        assert_eq!(next_json!()["type"], "auth_ok");
        // Raw CDP-ish message not on the whitelist gets an error and is not forwarded.
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({ "type": "rawCdp", "method": "Runtime.evaluate" })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let error = next_json!();
        assert_eq!(error["type"], "error");
        assert_eq!(error["code"], "invalid_arguments");
        // Whitelisted message is forwarded to the host.
        ws.send(tokio_tungstenite::tungstenite::Message::Text(
            json!({ "type": "subscribe", "tabId": "tab-user-1", "width": 800, "height": 600, "dpr": 1 })
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        let echo = next_json!();
        assert_eq!(echo["type"], "echo");
        assert_eq!(echo["value"]["type"], "subscribe");

        // A non-loopback Origin is rejected even with a valid token.
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .header("host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Stopping revokes the token and closes the old stream; restarting
        // issues a fresh token and old intents/tokens stay invalid.
        let key = AppKey::release("fakebrowser");
        manager.stop(&key).await.unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .expect("old websocket should end after stop");
        assert!(
            matches!(
                closed,
                None | Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) | Some(Err(_))
            ),
            "expected the old stream to close, got {closed:?}"
        );
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        manager.start(&key).await.unwrap();
        let new_url = manager.open_record(&key).unwrap().url;
        let new_token = new_url.split("#browserAccess=").nth(1).unwrap().to_string();
        assert_ne!(token, new_token);
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(format!("{base}/fakebrowser/browser/tabs"))
            .header("x-browser-access", &new_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert!(open_url.starts_with("http://127.0.0.1:"));
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn focus_long_poll_returns_latest_intent_after_sequence_and_clears_on_restart() {
        let (manager, root, token, _url) = setup_builtin_host_apps("host-focus").await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let url = format!("http://127.0.0.1:{port}/apps/release/fakebrowser/focus");
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");

        // Timeout with no intent yet.
        let body: Value = http
            .get(format!("{url}?after=0&wait=30"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());

        let key = AppKey::release("fakebrowser");
        let first = manager.publish_focus(&key, "tab", "tab-user-1").unwrap();
        assert_eq!(first, 1);
        let body: Value = http
            .get(format!("{url}?after=0&wait=500"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(body["intent"]["seq"], 1);
        assert_eq!(body["intent"]["kind"], "tab");
        assert_eq!(body["intent"]["id"], "tab-user-1");
        // Waiting after the current sequence times out instead of repeating.
        let body: Value = http
            .get(format!("{url}?after=1&wait=30"))
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());

        // Concurrent publish wakes a waiting long poll.
        let token_clone = token.clone();
        let url_clone = url.clone();
        let waiter = tokio::spawn(async move {
            let http = client();
            let response = http
                .get(format!("{url_clone}?after=1&wait=3000"))
                .header("x-browser-access", &token_clone)
                .send()
                .await
                .unwrap();
            response.json::<Value>().await.unwrap()
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
        let second = manager.publish_focus(&key, "document", "doc-7").unwrap();
        assert_eq!(second, 2);
        let body = waiter.await.unwrap();
        assert_eq!(body["intent"]["seq"], 2);
        assert_eq!(body["intent"]["kind"], "document");
        assert_eq!(body["intent"]["id"], "doc-7");

        // Restart invalidates the old intent and old token.
        manager.stop(&key).await.unwrap();
        manager.start(&key).await.unwrap();
        let new_token = manager
            .open_record(&key)
            .unwrap()
            .url
            .split("#browserAccess=")
            .nth(1)
            .unwrap()
            .to_string();
        let body: Value = http
            .get(format!("{url}?after=0&wait=30"))
            .header("x-browser-access", &new_token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    async fn setup_builtin_library(label: &str) -> (Arc<AppManager>, PathBuf, String, String) {
        let root = temp_root(label);
        let builtin = root.join("builtin");
        let app = builtin.join("library").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "library",
                "name": "library",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "library": true },
                "mcp": [{ "name": "library", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>library ui</h1>").unwrap();
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        manager.attach_library(Arc::new(MockLibraryHost));
        let key = AppKey::release("library");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        let token = url
            .split('#')
            .nth(1)
            .and_then(|fragment| fragment.strip_prefix("libraryAccess="))
            .expect("library access fragment")
            .split('&')
            .next()
            .unwrap()
            .to_string();
        assert!(
            !url.contains('?'),
            "access token must be in the fragment, not query: {url}"
        );
        (manager, root, token, url)
    }

    #[tokio::test]
    async fn host_library_routes_require_per_run_tokens_and_reject_stale_or_foreign_origins() {
        let (manager, root, token, open_url) = setup_builtin_library("host-library").await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let url = format!("http://127.0.0.1:{port}/apps/release/library/library/documents");

        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");

        let response = http
            .get(&url)
            .header("x-library-access", "wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        let response = http
            .get(format!("{url}?offset=2&limit=5"))
            .header("x-library-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(
            response.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["path"], "GET documents");
        assert_eq!(body["offset"], "2");

        let response = http
            .get(&url)
            .header("x-library-access", &token)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Browser tokens never unlock Library routes.
        let response = http
            .get(&url)
            .header("x-browser-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        let key = AppKey::release("library");
        manager.stop(&key).await.unwrap();
        manager.start(&key).await.unwrap();
        let new_token = manager
            .open_record(&key)
            .unwrap()
            .url
            .split("#libraryAccess=")
            .nth(1)
            .unwrap()
            .to_string();
        assert_ne!(token, new_token);
        let response = http
            .get(&url)
            .header("x-library-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&url)
            .header("x-library-access", &new_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert!(open_url.starts_with("http://127.0.0.1:"));
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    struct MockKnowledgeHost;

    impl crate::host::AppKnowledgeHost for MockKnowledgeHost {
        fn handle<'a>(
            &'a self,
            _app_key: &'a str,
            request: crate::host::LibraryHostRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "ok": true,
                    "path": request.path,
                    "collectionId": request
                        .query
                        .iter()
                        .find(|(name, _)| name == "collectionId")
                        .map(|(_, value)| value.clone()),
                    "body": request.body,
                }))
            })
        }
    }

    async fn setup_builtin_knowledge() -> (Arc<AppManager>, PathBuf) {
        let root = temp_root("host-knowledge");
        let builtin = root.join("builtin");
        let app = builtin.join("knowledge").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "knowledge",
                "name": "knowledge",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "knowledge": true },
                "mcp": [{ "name": "knowledge", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>knowledge ui</h1>").unwrap();
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        manager.attach_knowledge(Arc::new(MockKnowledgeHost));
        let key = AppKey::release("knowledge");
        manager.start(&key).await.unwrap();
        (manager, root)
    }

    #[tokio::test]
    async fn host_knowledge_routes_require_per_run_tokens_and_reject_foreign_origins() {
        let (manager, root) = setup_builtin_knowledge().await;
        let key = AppKey::release("knowledge");
        let url = manager.open_record(&key).unwrap().url;
        let token = url
            .split('#')
            .nth(1)
            .and_then(|fragment| fragment.strip_prefix("knowledgeAccess="))
            .expect("knowledge access fragment")
            .split('&')
            .next()
            .unwrap()
            .to_string();
        assert!(!url.contains('?'), "token must be in fragment: {url}");
        let port = manager.gateway_port().unwrap();
        let http = client();
        let endpoint =
            format!("http://127.0.0.1:{port}/apps/release/knowledge/knowledge/collections");
        let response = http.get(&endpoint).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .post(&endpoint)
            .header("x-knowledge-access", "wrong")
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .post(&endpoint)
            .header("x-knowledge-access", &token)
            .header("content-type", "application/json")
            .body(r#"{"name":"Work"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["path"], "POST collections");
        assert_eq!(body["body"]["name"], "Work");
        let response = http
            .post(&endpoint)
            .header("x-knowledge-access", &token)
            .header("content-type", "application/json")
            .header("origin", "https://evil.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .post(&endpoint)
            .header("x-library-access", &token)
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        // Restart rotates the per-run token.
        manager.stop(&key).await.unwrap();
        manager.start(&key).await.unwrap();
        let response = http
            .post(&endpoint)
            .header("x-knowledge-access", &token)
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    struct MockTasksHost {
        board: std::sync::Mutex<Value>,
        changed: tokio::sync::broadcast::Sender<()>,
    }

    impl MockTasksHost {
        fn new(board: Value) -> Self {
            let (changed, _) = tokio::sync::broadcast::channel(8);
            Self {
                board: std::sync::Mutex::new(board),
                changed,
            }
        }

        fn set_board(&self, board: Value) {
            *self.board.lock().unwrap() = board;
        }
    }

    impl crate::host::AppTasksHost for MockTasksHost {
        fn board<'a>(
            &'a self,
            _app_key: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            let value = self.board.lock().unwrap().clone();
            Box::pin(async move { Ok(value) })
        }

        fn subscribe_changes(
            &self,
            _app_key: &str,
        ) -> Result<tokio::sync::broadcast::Receiver<()>, AppError> {
            Ok(self.changed.subscribe())
        }
    }

    fn sample_tasks_board() -> Value {
        json!({
            "classes": [{ "id": 1, "name": "Research" }],
            "subAgents": [{
                "id": 4,
                "classId": 1,
                "name": "Reader",
                "status": "working"
            }],
            "tasks": [{
                "id": 12,
                "classId": 1,
                "subAgentId": 4,
                "task": "核对资料",
                "status": "running",
                "createdAt": "2026-12-19T00:00:00Z",
                "updatedAt": "2026-12-19T00:01:00Z",
                "todos": [{
                    "id": "a",
                    "content": "核对来源",
                    "status": "in_progress"
                }]
            }]
        })
    }

    fn write_builtin_tasks_app(builtin: &Path, id: &str) {
        let app = builtin.join(id).join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": id,
                "name": if id == "tasks" { "Tasks" } else { id },
                "version": "0.1.0",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "tasks": true },
                "mcp": [{ "name": "tasks", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>tasks ui</h1>").unwrap();
    }

    async fn setup_builtin_tasks(
        label: &str,
        include_other: bool,
    ) -> (Arc<AppManager>, PathBuf, String, String, Arc<MockTasksHost>) {
        let root = temp_root(label);
        let builtin = root.join("builtin");
        write_builtin_tasks_app(&builtin, "tasks");
        if include_other {
            write_builtin_tasks_app(&builtin, "othertasks");
        }
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        let host = Arc::new(MockTasksHost::new(sample_tasks_board()));
        manager.attach_tasks(host.clone());
        let key = AppKey::release("tasks");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        let token = url
            .split('#')
            .nth(1)
            .and_then(|fragment| fragment.strip_prefix("tasksAccess="))
            .expect("tasks access fragment")
            .split('&')
            .next()
            .unwrap()
            .to_string();
        assert!(
            !url.contains("tasksAccess=") || url.starts_with("http://127.0.0.1:"),
            "{url}"
        );
        assert!(
            !url.contains('?'),
            "access token must be in the fragment, not query: {url}"
        );
        (manager, root, token, url, host)
    }

    #[tokio::test]
    async fn host_tasks_routes_require_tokens_serve_board_and_reject_stopped_or_dev_routes() {
        let (manager, root, token, _url, host) = setup_builtin_tasks("host-tasks", true).await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let base = format!("http://127.0.0.1:{port}/apps/release");
        let board_url = format!("{base}/tasks/tasks/board");
        let events_url = format!("{base}/tasks/tasks/events");

        // Missing / wrong / query-string token and non-loopback headers.
        let response = http.get(&board_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");
        assert!(body.get("error").is_none());
        assert!(body.get("message").is_some());
        let response = http
            .get(format!("{board_url}?tasksAccess={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", "wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .header("origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .header("host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        // Browser/Library headers never unlock Tasks.
        let response = http
            .get(&board_url)
            .header("x-browser-access", &token)
            .header("x-library-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Valid token returns the raw snapshot (no data wrapper, no store).
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
        assert_eq!(
            response.headers().get("x-content-type-options").unwrap(),
            "nosniff"
        );
        let body: Value = response.json().await.unwrap();
        assert_eq!(body, sample_tasks_board());
        assert!(body.get("data").is_none());
        let updated = json!({ "classes": [], "subAgents": [], "tasks": [] });
        host.set_board(updated.clone());
        let body: Value = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(body, updated);

        // Another trusted Tasks app has its own token; tokens are not portable.
        let other_key = AppKey::release("othertasks");
        manager.start(&other_key).await.unwrap();
        let other_token = manager
            .open_record(&other_key)
            .unwrap()
            .url
            .split("#tasksAccess=")
            .nth(1)
            .unwrap()
            .to_string();
        assert_ne!(token, other_token);
        let other_board = format!("{base}/othertasks/othertasks/board");
        let response = http
            .get(&other_board)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &other_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&other_board)
            .header("x-tasks-access", &other_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);

        // No dev route exists for the Tasks host capability.
        for path in [
            format!("http://127.0.0.1:{port}/apps/dev/7/tasks/tasks/board"),
            format!("http://127.0.0.1:{port}/apps/dev/7/tasks/tasks/events"),
        ] {
            let response = http
                .get(path)
                .header("x-tasks-access", &token)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        }
        // Events route also validates before opening a stream.
        let response = http.get(&events_url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Stopped apps reject board/events; restart rotates the token and
        // invalidates the old one.
        let key = AppKey::release("tasks");
        manager.stop(&key).await.unwrap();
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "app_stopped");
        let response = http
            .get(&events_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        manager.start(&key).await.unwrap();
        let new_token = manager
            .open_record(&key)
            .unwrap()
            .url
            .split("#tasksAccess=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        assert_ne!(token, new_token);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&board_url)
            .header("x-tasks-access", &new_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn host_tasks_routes_report_missing_bridge_diagnostic() {
        let root = temp_root("host-tasks-missing");
        let builtin = root.join("builtin");
        write_builtin_tasks_app(&builtin, "tasks");
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        let key = AppKey::release("tasks");
        manager.start(&key).await.unwrap();
        let token = manager
            .open_record(&key)
            .unwrap()
            .url
            .split("#tasksAccess=")
            .nth(1)
            .unwrap()
            .to_string();
        let port = manager.gateway_port().unwrap();
        let http = client();
        for suffix in ["tasks/board", "tasks/events"] {
            let response = http
                .get(format!(
                    "http://127.0.0.1:{port}/apps/release/tasks/{suffix}"
                ))
                .header("x-tasks-access", &token)
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                reqwest::StatusCode::INTERNAL_SERVER_ERROR
            );
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["code"], "service_failed");
            assert!(
                body["message"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("bridge is not available"),
                "{body}"
            );
        }
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn host_tasks_sse_sends_ready_changed_and_ends_on_stop_and_disconnect() {
        use futures_util::StreamExt;
        let (manager, root, token, _url, host) = setup_builtin_tasks("host-tasks-sse", false).await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let events_url = format!("http://127.0.0.1:{port}/apps/release/tasks/tasks/events");
        let response = http
            .get(&events_url)
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let ready = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let chunk = stream.next().await.expect("stream item").unwrap();
                buffer.push_str(&String::from_utf8_lossy(&chunk));
                if buffer.contains("event: ready") && buffer.contains("data: {}") {
                    break;
                }
            }
        })
        .await;
        assert!(ready.is_ok(), "expected ready frame, got {buffer:?}");
        assert!(buffer.contains("event: ready\ndata: {}\n\n"), "{buffer:?}");
        assert!(host.changed.receiver_count() >= 1);

        host.changed.send(()).unwrap();
        let changed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let chunk = stream.next().await.expect("stream item").unwrap();
                buffer.push_str(&String::from_utf8_lossy(&chunk));
                if buffer.contains("event: changed") {
                    break;
                }
            }
        })
        .await;
        assert!(changed.is_ok(), "expected changed frame, got {buffer:?}");
        assert!(
            buffer.contains("event: changed\ndata: {}\n\n"),
            "{buffer:?}"
        );
        // No chat events or snapshot payloads travel on the invalidation stream.
        assert!(!buffer.contains("核对资料"));
        assert!(!buffer.contains("payload"));
        assert!(!buffer.contains("message"));

        // Stopping the app ends the open stream and releases its subscription.
        let key = AppKey::release("tasks");
        manager.stop(&key).await.unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match stream.next().await {
                    None => break true,
                    Some(Ok(chunk)) => {
                        buffer.push_str(&String::from_utf8_lossy(&chunk));
                    }
                    Some(Err(_)) => break true,
                }
            }
        })
        .await;
        assert!(ended.is_ok(), "stream did not end after stop");
        for _ in 0..100 {
            if host.changed.receiver_count() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(host.changed.receiver_count(), 0);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn tasks_focus_long_poll_times_out_returns_latest_and_revokes_on_stop() {
        let (manager, root, token, _url, _host) =
            setup_builtin_tasks("host-tasks-focus", false).await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let url = format!("http://127.0.0.1:{port}/apps/release/tasks/focus");
        let response = http.get(&url).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&url)
            .header("x-tasks-access", "wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&url)
            .header("x-library-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

        // Timeout with no intent yet.
        let body: Value = http
            .get(format!("{url}?after=0&wait=30"))
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());

        let key = AppKey::release("tasks");
        let first = manager.publish_focus(&key, "task", "12").unwrap();
        assert_eq!(first, 1);
        let body: Value = http
            .get(format!("{url}?after=0&wait=500"))
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(body["intent"]["seq"], 1);
        assert_eq!(body["intent"]["kind"], "task");
        assert_eq!(body["intent"]["id"], "12");
        // Waiting after the current sequence times out instead of repeating.
        let body: Value = http
            .get(format!("{url}?after=1&wait=30"))
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());

        // Only the latest intent is retained; after=0 gets seq 2, after=1 too.
        let second = manager.publish_focus(&key, "task", "13").unwrap();
        assert_eq!(second, 2);
        for after in [0u64, 1] {
            let body: Value = http
                .get(format!("{url}?after={after}&wait=300"))
                .header("x-tasks-access", &token)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(body["intent"]["seq"], 2);
            assert_eq!(body["intent"]["id"], "13");
        }

        // Concurrent publish wakes a waiting long poll.
        let token_clone = token.clone();
        let url_clone = url.clone();
        let waiter = tokio::spawn(async move {
            let http = client();
            let response = http
                .get(format!("{url_clone}?after=2&wait=3000"))
                .header("x-tasks-access", &token_clone)
                .send()
                .await
                .unwrap();
            response.json::<Value>().await.unwrap()
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
        let third = manager.publish_focus(&key, "task", "14").unwrap();
        assert_eq!(third, 3);
        let body = waiter.await.unwrap();
        assert_eq!(body["intent"]["seq"], 3);
        assert_eq!(body["intent"]["kind"], "task");
        assert_eq!(body["intent"]["id"], "14");

        // Stopping revokes the run and wakes an in-flight long poll promptly.
        let token_clone = token.clone();
        let url_clone = url.clone();
        let waiter = tokio::spawn(async move {
            let http = client();
            let started = tokio::time::Instant::now();
            let response = http
                .get(format!("{url_clone}?after=3&wait=5000"))
                .header("x-tasks-access", &token_clone)
                .send()
                .await
                .unwrap();
            (response.status(), started.elapsed())
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
        manager.stop(&key).await.unwrap();
        let (status, elapsed) = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("long poll should wake on stop")
            .unwrap();
        assert!(
            status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::CONFLICT,
            "{status}"
        );
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");

        // Restart issues a new token and clears the old focus intent.
        manager.start(&key).await.unwrap();
        let new_token = manager
            .open_record(&key)
            .unwrap()
            .url
            .split("#tasksAccess=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let response = http
            .get(format!("{url}?after=0&wait=30"))
            .header("x-tasks-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let body: Value = http
            .get(format!("{url}?after=0&wait=30"))
            .header("x-tasks-access", &new_token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(body["intent"].is_null());
        let fresh = manager.publish_focus(&key, "task", "15").unwrap();
        assert_eq!(fresh, 1);
        let body: Value = http
            .get(format!("{url}?after=0&wait=300"))
            .header("x-tasks-access", &new_token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(body["intent"]["seq"], 1);
        assert_eq!(body["intent"]["id"], "15");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    struct MockScheduleHost {
        changed: tokio::sync::broadcast::Sender<()>,
    }

    impl MockScheduleHost {
        fn new() -> Self {
            let (changed, _) = tokio::sync::broadcast::channel(8);
            Self { changed }
        }
    }

    impl crate::host::AppScheduleHost for MockScheduleHost {
        fn handle<'a>(
            &'a self,
            _app_key: &'a str,
            request: crate::host::LibraryHostRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "ok": true,
                    "path": request.path,
                    "body": request.body,
                    "query": request.query,
                }))
            })
        }

        fn subscribe_changes(
            &self,
            _app_key: &str,
        ) -> Result<tokio::sync::broadcast::Receiver<()>, AppError> {
            Ok(self.changed.subscribe())
        }
    }

    fn write_builtin_schedule_app(builtin: &Path) {
        let app = builtin.join("schedule").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "schedule",
                "name": "Schedules",
                "version": "0.1.0",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "schedule": true },
                "mcp": [{ "name": "schedule", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>schedule ui</h1>").unwrap();
    }

    async fn setup_builtin_schedule() -> (Arc<AppManager>, PathBuf, String, Arc<MockScheduleHost>) {
        let root = temp_root("host-schedule");
        let builtin = root.join("builtin");
        write_builtin_schedule_app(&builtin);
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        let host = Arc::new(MockScheduleHost::new());
        manager.attach_schedule(host.clone());
        let key = AppKey::release("schedule");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        assert!(
            url.contains("#scheduleAccess="),
            "missing schedule access fragment: {url}"
        );
        assert!(!url.contains('?'), "token must stay in fragment: {url}");
        let token = url
            .split("#scheduleAccess=")
            .nth(1)
            .expect("schedule access fragment")
            .split('&')
            .next()
            .unwrap()
            .to_string();
        (manager, root, token, host)
    }

    #[tokio::test]
    async fn host_schedule_routes_require_tokens_and_reject_forged_or_dev_routes() {
        let (manager, root, token, _host) = setup_builtin_schedule().await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let base = format!("http://127.0.0.1:{port}/apps/release/schedule/schedule");
        let response = http.get(&base).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&base)
            .header("x-schedule-access", "wrong")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&base)
            .header("x-schedule-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["path"], "GET ");
        let response = http
            .patch(format!("{base}/abc"))
            .header("x-schedule-access", &token)
            .header("content-type", "application/json")
            .body(r#"{"paused":true}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["path"], "PATCH abc");
        assert_eq!(body["body"]["paused"], true);
        // The SSE endpoint is separate from the JSON catch-all and validates
        // the same access capability before opening a stream.
        let events = format!("http://127.0.0.1:{port}/apps/release/schedule/schedule/events");
        let response = http.get(&events).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        // No dev host route exists.
        let response = http
            .get(format!(
                "http://127.0.0.1:{port}/apps/dev/7/schedule/schedule"
            ))
            .header("x-schedule-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        let key = AppKey::release("schedule");
        manager.stop(&key).await.unwrap();
        let response = http
            .get(&base)
            .header("x-schedule-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        manager.start(&key).await.unwrap();
        let response = http
            .get(&base)
            .header("x-schedule-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);

        // A forged non-builtin release app named `schedule` never gains host
        // capabilities or a scheduleAccess fragment.
        let forged_root = temp_root("host-schedule-forged");
        let forged_app = forged_root.join("home/apps/schedule");
        std::fs::create_dir_all(forged_app.join("app/ui")).unwrap();
        std::fs::write(
            forged_app.join("app/app.json"),
            serde_json::to_string(&json!({
                "id": "schedule",
                "name": "Schedules",
                "version": "0.1.0",
                "channel": "release",
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "schedule": true },
                "mcp": [{ "name": "schedule", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(forged_app.join("app/ui/index.html"), "forged").unwrap();
        std::fs::write(forged_app.join(".builtin"), b"builtin\nschedule\n").unwrap();
        let forged = AppManager::new(AppConfig::new(
            forged_root.join("home/apps"),
            forged_root.join("work"),
        ))
        .unwrap();
        assert_eq!(
            forged.start(&key).await.unwrap_err().code,
            codes::INVALID_MANIFEST
        );
        assert!(forged.open_record(&key).is_err());
        let _ = std::fs::remove_dir_all(forged_root);
    }

    struct MockTtsHost;

    impl crate::host::AppTtsHost for MockTtsHost {
        fn handle<'a>(
            &'a self,
            _app_key: &'a str,
            request: crate::host::LibraryHostRequest,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, AppError>> + Send + 'a>>
        {
            Box::pin(async move {
                Ok(json!({
                    "ok": true,
                    "engine": "mili-tts",
                    "path": request.path,
                    "body": request.body,
                }))
            })
        }
    }

    fn write_builtin_tts_app(builtin: &std::path::Path) {
        let app = builtin.join("tts").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "tts",
                "name": "Speech",
                "version": "0.1.0",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "tts": true },
                "mcp": [{ "name": "tts", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>tts ui</h1>").unwrap();
    }

    async fn setup_builtin_tts() -> (Arc<AppManager>, PathBuf, String) {
        let root = temp_root("host-tts");
        let builtin = root.join("builtin");
        write_builtin_tts_app(&builtin);
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        manager.attach_tts(Arc::new(MockTtsHost));
        let key = AppKey::release("tts");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        assert!(
            url.contains("#ttsAccess="),
            "missing tts access fragment: {url}"
        );
        let token = url
            .split("#ttsAccess=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        (manager, root, token)
    }

    #[tokio::test]
    async fn host_tts_routes_require_tokens() {
        let (manager, root, token) = setup_builtin_tts().await;
        let port = manager.gateway_port().unwrap();
        let http = client();
        let base = format!("http://127.0.0.1:{port}/apps/release/tts/tts");
        let response = http.get(&base).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&base)
            .header("x-tts-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["engine"], "mili-tts");
        assert_eq!(body["path"], "GET ");
        let response = http
            .post(format!("{base}/speak"))
            .header("x-tts-access", &token)
            .header("content-type", "application/json")
            .body(r#"{"text":"hello"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["path"], "POST speak");
        assert_eq!(body["body"]["text"], "hello");
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    fn write_builtin_local_models_tts_app(builtin: &std::path::Path) {
        let app = builtin.join("local-models").join("app");
        std::fs::create_dir_all(app.join("ui")).unwrap();
        std::fs::write(
            app.join("app.json"),
            serde_json::to_string_pretty(&json!({
                "id": "local-models",
                "name": "Local Models",
                "version": "0.1.3",
                "channel": "release",
                "category": "system",
                "multiInstance": false,
                "autostart": false,
                "ui": { "type": "static", "entry": "ui/index.html" },
                "host": { "tts": true },
                "mcp": [{ "name": "tts", "command": "host", "args": [] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(app.join("ui/index.html"), "<h1>local-models ui</h1>").unwrap();
    }

    #[tokio::test]
    async fn host_tts_routes_on_local_models_without_stealing_default_cap() {
        let root = temp_root("host-tts-local-models");
        let builtin = root.join("builtin");
        write_builtin_local_models_tts_app(&builtin);
        let manager = AppManager::start_with_gateway(
            AppConfig::new(root.join("home/apps"), root.join("work")).with_builtin_apps(&builtin),
        )
        .await
        .unwrap();
        manager.attach_tts(Arc::new(MockTtsHost));
        let key = AppKey::release("local-models");
        manager.start(&key).await.unwrap();
        let url = manager.open_record(&key).unwrap().url;
        assert!(
            url.contains("#ttsAccess="),
            "missing tts access fragment: {url}"
        );
        let token = url
            .split("#ttsAccess=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let port = manager.gateway_port().unwrap();
        let http = client();
        let tts = format!("http://127.0.0.1:{port}/apps/release/local-models/tts");
        let response = http.get(&tts).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
        let response = http
            .get(&tts)
            .header("x-tts-access", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["engine"], "mili-tts");
        assert_eq!(body["path"], "GET ");
        let unknown = format!("http://127.0.0.1:{port}/apps/release/local-models/not-a-cap");
        let response = http.get(&unknown).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
        manager.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
