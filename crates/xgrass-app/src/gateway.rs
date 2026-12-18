//! Loopback AppGateway shared by both shells. It listens on its own
//! `127.0.0.1:0` port (never the chat server's origin), writes the actual port
//! to `release_root/.gateway-port`, serves static app UIs / validates URL UIs
//! and accepts token-authenticated app messages into `AppInbox`.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::catalog::{submit_message_inner, AppManager, InstalledApp, ManagerInner};
use crate::error::{codes, AppError};
use crate::manifest::{self, UiKind};
use crate::types::{AppKey, AppMessageInput};

const MAX_MESSAGE_BODY: usize = 256 * 1024;
const MAX_UI_FILE_BYTES: u64 = 64 * 1024 * 1024;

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
        .route(
            "/apps/release/{id}/messages",
            post(message_release).options(preflight),
        )
        .route("/apps/dev/{task_id}/{id}/ui", get(ui_dev_root))
        .route("/apps/dev/{task_id}/{id}/ui/", get(ui_dev_root))
        .route("/apps/dev/{task_id}/{id}/ui/{*path}", get(ui_dev_path))
        .route(
            "/apps/dev/{task_id}/{id}/messages",
            post(message_dev).options(preflight),
        )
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

async fn ui_release_root(State(state): State<GatewayState>, Path(id): Path<String>) -> Response {
    serve_ui_root(state, key_for("release", None, &id))
}

async fn ui_release_path(
    State(state): State<GatewayState>,
    Path((id, path)): Path<(String, String)>,
) -> Response {
    serve_ui_path(state, key_for("release", None, &id), path)
}

async fn ui_dev_root(
    State(state): State<GatewayState>,
    Path((task_id, id)): Path<(String, String)>,
) -> Response {
    serve_ui_root(state, dev_key(&task_id, &id))
}

async fn ui_dev_path(
    State(state): State<GatewayState>,
    Path((task_id, id, path)): Path<(String, String, String)>,
) -> Response {
    serve_ui_path(state, dev_key(&task_id, &id), path)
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

fn serve_ui_root(state: GatewayState, key: Result<AppKey, AppError>) -> Response {
    match key {
        Ok(key) => match serve_ui(&state.inner, &key, None) {
            Ok(response) => response,
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

fn serve_ui_path(state: GatewayState, key: Result<AppKey, AppError>, path: String) -> Response {
    match key {
        Ok(key) => match serve_ui(&state.inner, &key, Some(path)) {
            Ok(response) => response,
            Err(error) => error_response(error),
        },
        Err(error) => error_response(error),
    }
}

fn serve_ui(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    requested: Option<String>,
) -> Result<Response, AppError> {
    let app = app_for_route(inner, key, true)?;
    match app.manifest.ui.kind {
        UiKind::Url => {
            let target = app.manifest.ui.entry.trim();
            manifest::validate_loopback_url(target, "ui.entry")?;
            let location = HeaderValue::from_str(target).map_err(|_| {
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
            let requested_path = match requested {
                Some(path) if !path.trim_matches('/').is_empty() => {
                    path.trim_start_matches('/').to_string()
                }
                _ => app.manifest.ui.entry.clone(),
            };
            let relative = manifest::validate_relative(&requested_path, "ui path")?;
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
            let bytes =
                std::fs::read(&canonical).map_err(|error| AppError::io("read ui file", error))?;
            let mime = ui_mime(&canonical);
            let mut response = Response::new(Body::from(bytes));
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            Ok(response)
        }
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
        assert!(response.text().await.unwrap().contains("static gateway ui"));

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
}
