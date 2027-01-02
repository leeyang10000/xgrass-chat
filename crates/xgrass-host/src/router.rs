//! Authenticated Harness router. Every `/api/*` route lives behind the unified
//! Bearer + CORS middleware in `auth.rs`.

use std::convert::Infallible;
use std::io::SeekFrom;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode, Uri};
use axum::middleware;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;
use tower_http::services::{ServeDir, ServeFile};
use xgrass_core::{
    AttachmentInput, ChatEvent, McpServerInput, ProviderInput, QuestionAnswer, Settings,
    WorkspaceMention,
};

use crate::apps_proxy::{
    app_router, relative_gateway_url, resolve_ticket_origin_for_state, ticket_origin_bindings,
};
use crate::auth::{api_middleware, json_error, no_store_headers};
use crate::keys::NodeKeyMeta;
use crate::state::{node_capabilities, Credential, HostState, PROTOCOL_VERSION};

/// Short enough that a TLS/HTTP2 write buffer cannot sit on the final `done`
/// frame for a noticeable pause after the answer already streamed.
const SSE_KEEP_ALIVE: Duration = Duration::from_secs(1);

enum EventsPending {
    Snapshot(String),
    Flush,
}

/// Outer guard for LAN listeners: node management never exists on LAN, and
/// Android nodes also refuse business key minting from remote clients.
async fn external_api_guard(
    State(state): State<HostState>,
    request: Request,
    next: middleware::Next,
) -> Response {
    let path = request.uri().path();
    let is_management = path == "/api/node" || path.starts_with("/api/node/");
    let is_key_mint = path == "/api/keys";
    if is_management || (state.mobile && is_key_mint) {
        return json_error(StatusCode::NOT_FOUND, "not_found", "unknown API route");
    }
    next.run(request).await
}

pub fn build_lan_router(state: HostState, ui_dir: Option<std::path::PathBuf>) -> Router {
    build_router(state.clone(), ui_dir)
        .layer(middleware::from_fn_with_state(state, external_api_guard))
}

pub fn build_router(state: HostState, ui_dir: Option<std::path::PathBuf>) -> Router {
    let api = api_routes();
    let api = if let Some(ui_dir) = ui_dir {
        let index = ui_dir.join("index.html");
        let fallback = Router::new()
            .fallback_service(ServeDir::new(&ui_dir).fallback(ServeFile::new(index)))
            .layer(DefaultBodyLimit::max(64 * 1024 * 1024));
        // Explicit `/api` 404s must never fall through to the SPA.
        api.fallback(unknown_api).merge(fallback)
    } else {
        api.fallback(unknown_api)
    };
    let api = api
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            api_middleware,
        ))
        .with_state(state.clone());
    Router::new()
        .merge(api)
        .merge(app_router().with_state(state))
}

/// Dedicated private loopback relay business router. It reuses the
/// authenticated business handlers behind an outer per-listener random token
/// check (the header is stripped before routing) and the strict relay
/// middleware:
/// - no node management/bootstrap/manage credentials or IPC;
/// - only `/api/*` (business allow-list) and protected `/apps/*` routes;
/// - exact Web/Node Origin checks and native no-Origin bearer support.
pub fn build_relay_tunnel_router(state: HostState, internal_token: String) -> Router {
    let api = relay_api_routes();
    let api = api
        .fallback(unknown_api)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            relay_api_middleware,
        ))
        .with_state(state.clone());
    let apps = app_router()
        .layer(middleware::from_fn_with_state(
            state.clone(),
            relay_app_origin_middleware,
        ))
        .with_state(state.clone());
    let token = Arc::new(internal_token);
    Router::new()
        .merge(api)
        .merge(apps)
        .layer(middleware::from_fn(
            move |request: Request, next: middleware::Next| {
                let token = token.clone();
                async move {
                    let provided = request
                        .headers()
                        .get(xgrass_relay_protocol::HEADER_INTERNAL_TOKEN)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    if !crate::keys::constant_time_eq(&token, &provided) {
                        return json_error(StatusCode::NOT_FOUND, "not_found", "unknown route");
                    }
                    let mut request = request;
                    request
                        .headers_mut()
                        .remove(xgrass_relay_protocol::HEADER_INTERNAL_TOKEN);
                    request
                        .extensions_mut()
                        .insert(crate::state::RelayRequestContext { secure: true });
                    next.run(request).await
                }
            },
        ))
        .with_state(state)
}

fn relay_api_routes() -> Router<HostState> {
    Router::new()
        .route("/api/chat", post(chat))
        .route("/api/steer", post(steer))
        .route("/api/abort", post(abort))
        .route("/api/compact", post(compact))
        .route("/api/approval", post(answer_approval))
        .route("/api/question", post(answer_question))
        .route("/api/mode", post(set_mode))
        .route("/api/plan-review", post(answer_plan_review))
        .route("/api/workspace-entries", get(workspace_entries))
        .route("/api/history", get(history))
        .route("/api/tasks", get(task_list))
        .route("/api/tasks/new", post(new_task))
        .route("/api/tasks/{id}/preview", get(task_preview))
        .route("/api/tasks/{id}/message", post(task_message))
        .route("/api/tasks/{id}/mode", post(task_mode))
        .route("/api/tasks/{id}/compact", post(task_compact))
        .route("/api/kb/page", get(kb_page))
        .route("/api/attachment", get(attachment))
        .route("/api/attachment/archive", get(attachment_archive))
        .route("/api/attachment/hls", get(attachment_hls_playlist))
        .route("/api/attachment/hls/seg", get(attachment_hls_segment))
        .route("/api/attachment/cues", get(attachment_cues))
        .route("/api/attachment/cues/file", get(attachment_cue_file))
        .route(
            "/api/attachment/danmaku/search",
            get(attachment_danmaku_search),
        )
        .route(
            "/api/attachment/danmaku/sync",
            post(attachment_danmaku_sync),
        )
        .route("/api/meta", get(meta))
        .route("/api/schedules", get(schedules))
        // Remote settings: Web/Android/iOS switch models through this tunnel.
        .route("/api/settings", get(get_settings).post(apply_settings))
        .route("/api/tts", get(tts_status))
        .route("/api/tts/ensure", post(tts_ensure))
        .route("/api/tts/speak", post(tts_speak))
        .route("/api/tts/speak/next", post(tts_speak_next))
        .route("/api/tts/stop", post(tts_stop))
        .route("/api/tts/voice", post(tts_voice))
        .route("/api/tts/clips/{id}", get(tts_clip))
        .route("/api/asr", get(asr_status))
        .route("/api/asr/ensure", post(asr_ensure))
        .route("/api/asr/transcribe", post(asr_transcribe))
        .route("/api/asr/stream", post(asr_stream))
        .route("/api/providers", get(list_providers).post(save_provider))
        .route("/api/providers/select", post(select_model))
        .route("/api/providers/worker-models", post(set_worker_models))
        .route("/api/providers/{id}", delete(delete_provider))
        .route("/api/models/list", post(list_remote_models))
        .route("/api/env-status", post(env_status))
        .route("/api/appearance", post(apply_appearance))
        .route("/api/open-url", post(open_url))
        .route("/api/browser-profile/clear", post(clear_browser_profile))
        .route("/api/cua/check", post(check_cua))
        .route("/api/cua/revoke", post(revoke_cua))
        .route("/api/sub-agents/{id}/interrupt", post(interrupt_subagent))
        .route("/api/mcp", post(save_mcp))
        .route("/api/mcp/toggle", post(toggle_mcp))
        .route("/api/mcp/{name}", delete(delete_mcp))
        .route("/api/skills", post(create_skill))
        .route("/api/skills/import", post(import_skills))
        .route("/api/skills/toggle", post(toggle_skill))
        .route("/api/apps", get(apps_list))
        .route("/api/apps/logo", get(apps_logo))
        .route("/api/apps/get", post(apps_get))
        .route("/api/apps/start", post(apps_start))
        .route("/api/apps/stop", post(apps_stop))
        .route("/api/apps/open", post(apps_open))
        .route("/api/apps/close", post(apps_close))
        .route("/api/apps/install-zip", post(apps_install_zip))
        .route("/api/apps/export-zip", post(apps_export_zip))
        .route("/api/apps/uninstall", post(apps_uninstall))
        .route("/api/apps/send-message", post(apps_send_message))
        .route("/api/events", get(events))
        // Business-credential key creation only (available through the relay).
        .route("/api/keys", post(api_key_create))
}

fn relay_origin_allowed(state: &HostState, origin: &str) -> bool {
    origin == state.relay_web_origin || state.allowed_origins.iter().any(|item| item == origin)
}

fn relay_cors_headers(response: &mut Response, origin: Option<&str>) {
    if let Some(origin) = origin {
        if relay_origin_allowed_unchecked(origin).is_some() {
            if let Ok(value) = HeaderValue::from_str(origin) {
                let headers = response.headers_mut();
                headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
                headers.insert(header::VARY, HeaderValue::from_static("Origin"));
                headers.insert(
                    header::ACCESS_CONTROL_EXPOSE_HEADERS,
                    HeaderValue::from_static(
                        "content-range, content-length, content-disposition, accept-ranges",
                    ),
                );
            }
        }
    }
}

fn relay_origin_allowed_unchecked(origin: &str) -> Option<()> {
    (!origin.is_empty()).then_some(())
}

fn relay_preflight_response(origin: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "authorization, content-type, accept, cache-control, last-event-id, range, if-range, if-none-match, if-modified-since, x-xgrass-client, x-xgrass-relay-access",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    response
}

async fn relay_api_middleware(
    State(state): State<HostState>,
    request: Request,
    next: middleware::Next,
) -> Response {
    let path = request.uri().path().to_string();
    if path == "/api/node"
        || path.starts_with("/api/node/")
        || (state.mobile && path == "/api/keys")
        || !path.starts_with("/api/")
        || path.contains("..")
        || path.contains('%')
        || path.contains('\\')
        || path.contains("//")
    {
        return json_error(StatusCode::NOT_FOUND, "not_found", "unknown API route");
    }
    let method = request.method().clone();
    let target = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str().to_string())
        .unwrap_or_else(|| path.clone());
    if !xgrass_relay_protocol::is_allowed_api_request(method.as_str(), &target) {
        return json_error(StatusCode::NOT_FOUND, "not_found", "unknown API route");
    }
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let is_preflight = method == axum::http::Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if let Some(origin_value) = origin.as_deref() {
        if !relay_origin_allowed(&state, origin_value) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "request origin is not allowed through the node relay",
            );
        }
    }
    if is_preflight {
        let Some(origin_value) = origin.as_deref() else {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "relay preflight requires the configured Web Origin",
            );
        };
        return relay_preflight_response(origin_value);
    }
    // Relay never uses LAN-open. The protected default key is required here
    // and does not unlock missing/invalid Bearer, even when LAN is open.
    // Native Android requests omit Origin; they still require a valid node key.
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|raw| {
            let (scheme, token) = raw.trim().split_once(' ')?;
            if !scheme.eq_ignore_ascii_case("bearer") {
                return None;
            }
            let token = token.trim();
            (!token.is_empty()).then(|| token.to_string())
        });
    let authenticated = token
        .as_deref()
        .map(|token| state.store.authenticate_api_token(token));
    let key_id = match authenticated {
        Some(Ok(Some((key_id, _)))) => key_id,
        Some(Err(error)) => {
            tracing::error!(error = %error, "relay node key authentication lookup failed");
            let mut response = json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "auth_unavailable",
                "node authentication is temporarily unavailable",
            );
            relay_cors_headers(&mut response, origin.as_deref());
            return response;
        }
        Some(Ok(None)) | None => {
            let mut response = json_error(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or invalid node API key",
            );
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"xgrass-harness\""),
            );
            relay_cors_headers(&mut response, origin.as_deref());
            return response;
        }
    };
    state.store.touch_key(&key_id);
    let mut request = request;
    request.extensions_mut().insert(Credential::Api {
        key_id: key_id.clone(),
    });
    let mut response = next.run(request).await;
    relay_cors_headers(&mut response, origin.as_deref());
    response
}

fn origin_of_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?;
    Some(match parsed.port() {
        Some(port) => format!("{}://{}:{port}", parsed.scheme(), host),
        None => format!("{}://{}", parsed.scheme(), host),
    })
}

async fn relay_app_origin_middleware(
    State(state): State<HostState>,
    request: Request,
    next: middleware::Next,
) -> Response {
    let target = request
        .uri()
        .path_and_query()
        .map(|value| value.as_str().to_string())
        .unwrap_or_else(|| request.uri().path().to_string());
    if !xgrass_relay_protocol::is_allowed_app_request(request.method().as_str(), &target) {
        return json_error(StatusCode::NOT_FOUND, "not_found", "unknown app route");
    }
    let mut allowed = vec![state.relay_web_origin.clone()];
    if let Some(public) = state.relay_public_origin() {
        // Node bases carry `/n/<label>`; browser Origins and iframe
        // postMessage targets use only the shared origin.
        if let Some(browser_origin) = url::Url::parse(&public)
            .ok()
            .map(|parsed| parsed.origin().ascii_serialization())
            .filter(|origin| origin != "null")
        {
            if !allowed.contains(&browser_origin) {
                allowed.push(browser_origin);
            }
        }
    }
    for origin in state.allowed_origins.iter() {
        if !allowed.contains(origin) {
            allowed.push(origin.clone());
        }
    }
    let method = request.method().clone();
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let referer_origin = request
        .headers()
        .get(header::REFERER)
        .and_then(|value| value.to_str().ok())
        .and_then(origin_of_url);
    let is_websocket = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    if is_websocket {
        let ok = origin
            .as_deref()
            .is_some_and(|value| allowed.iter().any(|item| item == value));
        if !ok {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app WebSocket origin is not allowed through the node tunnel",
            );
        }
    } else if let Some(origin_value) = origin.as_deref() {
        if !allowed.iter().any(|item| item == origin_value) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app iframe origin is not allowed through the node tunnel",
            );
        }
    } else if matches!(
        method,
        axum::http::Method::POST
            | axum::http::Method::PUT
            | axum::http::Method::PATCH
            | axum::http::Method::DELETE
    ) {
        let ok = referer_origin
            .as_deref()
            .is_some_and(|value| allowed.iter().any(|item| item == value));
        if !ok {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app request origin cannot be verified",
            );
        }
    } else if let Some(referer) = referer_origin.as_deref() {
        if !allowed.iter().any(|item| item == referer) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app iframe referer is not allowed through the node tunnel",
            );
        }
    }
    next.run(request).await
}

fn api_routes() -> Router<HostState> {
    Router::new()
        .route("/api/chat", post(chat))
        .route("/api/steer", post(steer))
        .route("/api/abort", post(abort))
        .route("/api/compact", post(compact))
        .route("/api/approval", post(answer_approval))
        .route("/api/question", post(answer_question))
        .route("/api/mode", post(set_mode))
        .route("/api/plan-review", post(answer_plan_review))
        .route("/api/workspace-entries", get(workspace_entries))
        .route("/api/history", get(history))
        .route("/api/tasks", get(task_list))
        .route("/api/tasks/new", post(new_task))
        .route("/api/tasks/start", post(start_task))
        .route("/api/tasks/{id}/preview", get(task_preview))
        .route("/api/tasks/{id}/message", post(task_message))
        .route("/api/tasks/{id}/mode", post(task_mode))
        .route("/api/tasks/{id}/compact", post(task_compact))
        .route("/api/kb/page", get(kb_page))
        .route("/api/attachment", get(attachment))
        .route("/api/attachment/archive", get(attachment_archive))
        .route("/api/attachment/hls", get(attachment_hls_playlist))
        .route("/api/attachment/hls/seg", get(attachment_hls_segment))
        .route("/api/attachment/cues", get(attachment_cues))
        .route("/api/attachment/cues/file", get(attachment_cue_file))
        .route(
            "/api/attachment/danmaku/search",
            get(attachment_danmaku_search),
        )
        .route(
            "/api/attachment/danmaku/sync",
            post(attachment_danmaku_sync),
        )
        .route("/api/meta", get(meta))
        .route("/api/schedules", get(schedules))
        .route("/api/settings", get(get_settings).post(apply_settings))
        .route("/api/tts", get(tts_status))
        .route("/api/tts/ensure", post(tts_ensure))
        .route("/api/tts/speak", post(tts_speak))
        .route("/api/tts/speak/next", post(tts_speak_next))
        .route("/api/tts/stop", post(tts_stop))
        .route("/api/tts/voice", post(tts_voice))
        .route("/api/tts/clips/{id}", get(tts_clip))
        .route("/api/asr", get(asr_status))
        .route("/api/asr/ensure", post(asr_ensure))
        .route("/api/asr/transcribe", post(asr_transcribe))
        .route("/api/asr/stream", post(asr_stream))
        .route("/api/browser-profile/clear", post(clear_browser_profile))
        .route("/api/cua/check", post(check_cua))
        .route("/api/cua/revoke", post(revoke_cua))
        .route("/api/providers", get(list_providers).post(save_provider))
        .route("/api/providers/select", post(select_model))
        .route("/api/providers/worker-models", post(set_worker_models))
        .route("/api/providers/{id}", delete(delete_provider))
        .route("/api/sub-agents/{id}/interrupt", post(interrupt_subagent))
        .route("/api/mcp", post(save_mcp))
        .route("/api/mcp/toggle", post(toggle_mcp))
        .route("/api/mcp/{name}", delete(delete_mcp))
        .route("/api/skills", post(create_skill))
        .route("/api/skills/import", post(import_skills))
        .route("/api/skills/toggle", post(toggle_skill))
        .route("/api/env-status", post(env_status))
        .route("/api/models/list", post(list_remote_models))
        .route("/api/appearance", post(apply_appearance))
        .route("/api/open-url", post(open_url))
        .route("/api/apps", get(apps_list))
        .route("/api/apps/logo", get(apps_logo))
        .route("/api/apps/get", post(apps_get))
        .route("/api/apps/start", post(apps_start))
        .route("/api/apps/stop", post(apps_stop))
        .route("/api/apps/open", post(apps_open))
        .route("/api/apps/close", post(apps_close))
        .route("/api/apps/install-zip", post(apps_install_zip))
        .route("/api/apps/export-zip", post(apps_export_zip))
        .route("/api/apps/uninstall", post(apps_uninstall))
        .route("/api/apps/send-message", post(apps_send_message))
        .route("/api/events", get(events))
        .route("/api/keys", post(api_key_create))
        .route("/api/node/keys", get(node_keys_list).post(node_key_create))
        .route(
            "/api/node/keys/{id}",
            patch(node_key_rename).delete(node_key_revoke),
        )
        .route("/api/node/keys/{id}/reveal", post(node_key_reveal))
        .route("/api/node/status", get(node_status))
        .route("/api/node/name", patch(node_name_update))
        .route("/api/node/enroll", post(node_enroll))
        .route("/api/node/login-server", post(node_login_server))
        .route("/api/node/sync-now", post(node_sync_now))
        .route("/api/node/test-server", post(node_test_server))
        .route(
            "/api/node/relay",
            get(node_relay_status).put(node_relay_toggle),
        )
        .route("/api/node/lan", get(node_lan_status).put(node_lan_toggle))
        .route("/api/node/shutdown", post(node_shutdown))
}

async fn unknown_api() -> Response {
    json_error(StatusCode::NOT_FOUND, "not_found", "unknown API route")
}

// ---------------------------------------------------------------- node mgmt

#[derive(Debug, Deserialize)]
struct KeyNameRequest {
    name: String,
}

#[derive(Debug, Deserialize)]
struct CreateKeyRequest {
    name: String,
    #[serde(default)]
    token: Option<String>,
}

async fn node_keys_list(State(state): State<HostState>) -> Response {
    match state.store.list_keys() {
        Ok((revision, keys)) => {
            let mut response = (
                StatusCode::OK,
                Json(json!({ "revision": revision, "keys": keys })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

fn create_key_response(state: &HostState, request: CreateKeyRequest) -> Response {
    match state
        .store
        .create_key(&request.name, request.token.as_deref())
    {
        Ok(created) => {
            state.apps.revoke_key(crate::state::OPEN_LAN_KEY_ID);
            state.cancels.cancel_key(crate::state::OPEN_LAN_KEY_ID);
            state.notify_key_change();
            let mut response = (
                StatusCode::OK,
                Json(json!({
                    "revision": created.revision,
                    "key": created.meta,
                    "token": created.token,
                    "token_once": true,
                })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

async fn node_key_create(
    State(state): State<HostState>,
    Json(request): Json<CreateKeyRequest>,
) -> Response {
    create_key_response(&state, request)
}

/// Business-key entry point (`POST /api/keys`) for creating an ordinary node
/// key, reachable through the relay and on open LAN.
///
/// Permission boundary: any client holding one valid node API key — or an
/// open LAN session before user keys exist — may mint another ordinary key.
/// It cannot touch the relay default key or list/rename/revoke keys; those
/// stay behind management credentials on `/api/node/*`. This is the smallest
/// privilege Android needs to create a key without receiving the management
/// token.
async fn api_key_create(
    State(state): State<HostState>,
    Json(request): Json<CreateKeyRequest>,
) -> Response {
    if state.mobile {
        let mut response = json_error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "create keys through local node management on this device",
        );
        no_store_headers(response.headers_mut());
        return response;
    }
    create_key_response(&state, request)
}

async fn node_key_rename(
    State(state): State<HostState>,
    Path(id): Path<String>,
    Json(request): Json<KeyNameRequest>,
) -> Response {
    match state.store.rename_key(&id, &request.name) {
        Ok(change) => {
            if change.changed {
                state.notify_key_change();
            }
            let mut response = (
                StatusCode::OK,
                Json(json!({ "revision": change.revision, "key": change.meta })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

async fn node_key_revoke(State(state): State<HostState>, Path(id): Path<String>) -> Response {
    match state.store.revoke_key(&id) {
        Ok(change) => {
            if change.changed {
                state.cancels.cancel_key(&id);
                state.apps.revoke_key(&id);
                let _ = state.revoked_tx.send(id.clone());
                state.notify_key_change();
            }
            let mut response = (
                StatusCode::OK,
                Json(json!({ "revision": change.revision, "key": change.meta })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

/// Explicit local-management copy of an active key (restricted to bootstrap /
/// manage credentials by the API middleware; never exposed to business keys).
async fn node_key_reveal(State(state): State<HostState>, Path(id): Path<String>) -> Response {
    if !state.store.key_is_active(&id) {
        return node_store_error("key_not_found: node key does not exist or was revoked".into());
    }
    match state.store.decrypt_key_token(&id) {
        Ok(token) => {
            let mut response = (
                StatusCode::OK,
                Json(json!({ "id": id, "token": token, "token_once": true })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

fn node_store_error(error: String) -> Response {
    let (status, code) = if error.starts_with("key_not_found") {
        (StatusCode::NOT_FOUND, "key_not_found")
    } else if error.starts_with("invalid_name") {
        (StatusCode::BAD_REQUEST, "invalid_name")
    } else if error.starts_with("invalid_token") {
        (StatusCode::BAD_REQUEST, "invalid_token")
    } else if error.starts_with("default_key_protected") {
        (StatusCode::CONFLICT, "default_key_protected")
    } else if error.starts_with("token_conflict") {
        (StatusCode::CONFLICT, "token_conflict")
    } else if error.starts_with("key_revoked") {
        (StatusCode::CONFLICT, "key_revoked")
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "store_error")
    };
    let mut response = json_error(status, code, &error);
    no_store_headers(response.headers_mut());
    response
}

async fn node_name_update(
    State(state): State<HostState>,
    Json(request): Json<KeyNameRequest>,
) -> Response {
    match state.store.set_harness_name(&request.name) {
        Ok(harness_name) => {
            state.sync_notify.notify_one();
            let mut response = (
                StatusCode::OK,
                Json(json!({ "harness_name": harness_name })),
            )
                .into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => node_store_error(error),
    }
}

async fn node_status(State(state): State<HostState>) -> Response {
    let mut value = match state.store.sync_status_view() {
        Ok(value) => value,
        Err(error) => return node_store_error(error),
    };
    if let Some(object) = value.as_object_mut() {
        let lan = state.lan.status_view();
        object.insert("lan_enabled".into(), json!(lan.enabled));
        object.insert("lan".into(), json!(lan));
        object.insert("tls".into(), json!(state.tls));
        object.insert("relay".into(), json!(state.relay.status_view()));
        object.insert("mobile".into(), json!(state.mobile));
        object.insert("control".into(), state.service.check_cua());
        object.insert(
            "manage_credentials".into(),
            json!({
                "manage_token": state.manage_token.is_some(),
                "bootstrap": state.bootstrap_token.is_some(),
            }),
        );
    }
    let mut response = (StatusCode::OK, Json(value)).into_response();
    no_store_headers(response.headers_mut());
    response
}

#[derive(Debug, Deserialize)]
struct EnrollRequest {
    server_url: String,
    code: String,
    #[serde(default)]
    name: Option<String>,
}

async fn node_enroll(
    State(state): State<HostState>,
    Json(request): Json<EnrollRequest>,
) -> Response {
    match crate::sync::enroll_node(&state, &request.server_url, &request.code, request.name).await {
        Ok(value) => {
            state.sync_notify.notify_one();
            let mut response = (StatusCode::OK, Json(value)).into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => {
            let mut response = json_error(StatusCode::BAD_REQUEST, "enroll_failed", &error);
            no_store_headers(response.headers_mut());
            response
        }
    }
}

#[derive(Debug, Deserialize)]
struct LoginServerRequest {
    server_url: String,
    session_token: String,
    #[serde(default)]
    name: Option<String>,
}

async fn node_login_server(
    State(state): State<HostState>,
    Json(request): Json<LoginServerRequest>,
) -> Response {
    match crate::sync::login_node_with_session_token(
        &state,
        &request.server_url,
        &request.session_token,
        request.name,
    )
    .await
    {
        Ok(value) => {
            state.sync_notify.notify_one();
            let mut response = (StatusCode::OK, Json(value)).into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => {
            let mut response = json_error(StatusCode::BAD_REQUEST, "login_failed", &error);
            no_store_headers(response.headers_mut());
            response
        }
    }
}

async fn node_sync_now(State(state): State<HostState>) -> Response {
    state.sync_notify.notify_one();
    state.relay.notify();
    let mut response = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    no_store_headers(response.headers_mut());
    response
}

#[derive(Debug, Deserialize)]
struct TestServerRequest {
    #[serde(default)]
    server_url: Option<String>,
}

async fn node_test_server(
    State(state): State<HostState>,
    Json(request): Json<TestServerRequest>,
) -> Response {
    match crate::sync::test_server(&state.store, request.server_url.as_deref()).await {
        Ok(result) => {
            let mut response = (StatusCode::OK, Json(result.to_json())).into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => {
            let mut response = json_error(StatusCode::BAD_REQUEST, "test_server_failed", &error);
            no_store_headers(response.headers_mut());
            response
        }
    }
}

async fn node_relay_status(State(state): State<HostState>) -> Response {
    let mut response = (StatusCode::OK, Json(json!(state.relay.status_view()))).into_response();
    no_store_headers(response.headers_mut());
    response
}

#[derive(Debug, Deserialize)]
struct RelayToggleRequest {
    enabled: bool,
}

async fn node_relay_toggle(
    State(state): State<HostState>,
    Json(request): Json<RelayToggleRequest>,
) -> Response {
    match state.relay.set_enabled(&state, request.enabled).await {
        Ok(view) => {
            let mut response = (StatusCode::OK, Json(json!(view))).into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => {
            let code = error
                .split_once(':')
                .map(|(code, _)| code)
                .unwrap_or("relay_error");
            let status = if code == "enrollment_required" {
                StatusCode::CONFLICT
            } else if code == "managed_by_env" {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            let mut response = json_error(status, code, &error);
            no_store_headers(response.headers_mut());
            response
        }
    }
}

async fn node_lan_status(State(state): State<HostState>) -> Response {
    let mut response = (StatusCode::OK, Json(json!(state.lan.status_view()))).into_response();
    no_store_headers(response.headers_mut());
    response
}

#[derive(Debug, Deserialize)]
struct LanToggleRequest {
    enabled: bool,
}

async fn node_lan_toggle(
    State(state): State<HostState>,
    Json(request): Json<LanToggleRequest>,
) -> Response {
    match state.lan.set_enabled(&state, request.enabled).await {
        Ok(view) => {
            let mut response = (StatusCode::OK, Json(json!(view))).into_response();
            no_store_headers(response.headers_mut());
            response
        }
        Err(error) => {
            let code = error
                .split_once(':')
                .map(|(code, _)| code)
                .unwrap_or("lan_error");
            let status = if code == "managed_by_cli" || code == "lan_requires_tls" {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            let mut response = json_error(status, code, &error);
            no_store_headers(response.headers_mut());
            response
        }
    }
}

async fn node_shutdown(State(state): State<HostState>) -> Response {
    state.request_shutdown();
    let mut response = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    no_store_headers(response.headers_mut());
    response
}

// ---------------------------------------------------------------- chat API

#[derive(Debug, Deserialize)]
struct ChatRequest {
    text: String,
    #[serde(default)]
    attachments: Vec<AttachmentInput>,
    #[serde(default)]
    mentions: Vec<WorkspaceMention>,
    #[serde(default)]
    now: bool,
    #[serde(default)]
    plan: bool,
}

async fn chat(
    State(state): State<HostState>,
    Json(request): Json<ChatRequest>,
) -> impl IntoResponse {
    let result = if request.now {
        state
            .service
            .send_user_message_now(
                request.text,
                request.attachments,
                request.mentions,
                request.plan,
            )
            .await
    } else {
        state.service.send_user_message(
            request.text,
            request.attachments,
            request.mentions,
            request.plan,
        )
    };
    match result {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

async fn steer(
    State(state): State<HostState>,
    Json(request): Json<ChatRequest>,
) -> impl IntoResponse {
    match state.service.steer_user_message(
        request.text,
        request.attachments,
        request.mentions,
        request.plan,
    ) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppearanceRequest {
    theme: Option<String>,
    palette: Option<String>,
    locale: Option<String>,
    busy_send: Option<String>,
    after_dispatch: Option<String>,
    on_crash_tasks: Option<String>,
    on_interrupt: Option<String>,
    font_size: Option<u32>,
    transcript_view: Option<String>,
    collapse_timing: Option<String>,
    folded_replies: Option<String>,
    image_read: Option<String>,
    screenshot_shortcut: Option<String>,
    multi_task: Option<String>,
    app_split_ratio: Option<f64>,
    code_block_collapsed: Option<bool>,
    allow_unlimited_thinking: Option<bool>,
    preview_mode: Option<String>,
    link_open: Option<String>,
    auto_tts: Option<bool>,
    auto_tts_model: Option<String>,
    auto_asr_model: Option<String>,
    auto_asr_send: Option<bool>,
}

async fn apply_appearance(
    State(state): State<HostState>,
    Json(request): Json<AppearanceRequest>,
) -> impl IntoResponse {
    match state.service.save_appearance(
        request.theme,
        request.palette,
        request.locale,
        request.busy_send,
        request.after_dispatch,
        request.on_crash_tasks,
        request.on_interrupt,
        request.font_size,
        request.transcript_view,
        request.collapse_timing,
        request.folded_replies,
        request.image_read,
        request.screenshot_shortcut,
        request.multi_task,
        request.app_split_ratio,
        request.code_block_collapsed,
        request.allow_unlimited_thinking,
        request.preview_mode,
        request.link_open,
    ) {
        Ok(value) => {
            if request.auto_tts.is_none()
                && request.auto_asr_send.is_none()
                && request.auto_tts_model.is_none()
                && request.auto_asr_model.is_none()
            {
                (StatusCode::OK, Json(value))
            } else {
                match state.service.save_voice(
                    request.auto_tts,
                    request.auto_asr_send,
                    request.auto_tts_model,
                    request.auto_asr_model,
                ) {
                    Ok(value) => (StatusCode::OK, Json(value)),
                    Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
                }
            }
        }
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct OpenUrlRequest {
    url: String,
}

async fn open_url(
    State(state): State<HostState>,
    Json(request): Json<OpenUrlRequest>,
) -> impl IntoResponse {
    match state.service.open_link(&request.url).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

// ------------------------------------------------------------------- apps

fn app_ok<T: Serialize>(value: &T) -> Response {
    match serde_json::to_value(value) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

fn app_error(error: impl ToString) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": error.to_string() })),
    )
        .into_response()
}

async fn apps_list(State(state): State<HostState>) -> Response {
    app_ok(&state.service.apps_list())
}

/// `GET /api/apps/logo?key=<app key>&rev=<optional>`: the validated PNG logo of
/// one app. Auth and relay reachability are identical to `GET /api/apps` (the
/// route lives in the same guarded routers). A `rev` equal to the current one
/// makes the response immutable; anything else must revalidate. Errors:
/// malformed query or key -> 400 `invalid_input`; unknown app, no logo or an
/// invalid logo file -> 404 `not_found` (messages never contain paths).
async fn apps_logo(
    State(state): State<HostState>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
    headers: axum::http::HeaderMap,
) -> Response {
    let Some(parsed) = xgrass_relay_protocol::parse_logo_query(query.as_deref()) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "expected query parameters key (release:{id} or dev:{taskId}:{id}) and optional rev",
        );
    };
    let service = state.service.clone();
    let key = parsed.key.clone();
    // File read + hashing are bounded (<= 256 KiB) but still blocking IO.
    let lookup = tokio::task::spawn_blocking(move || service.apps_logo(&key)).await;
    let logo = match lookup {
        Ok(Ok(logo)) => logo,
        Ok(Err(error)) => {
            return match error.code.as_str() {
                "invalid_arguments" | "invalid_id" => json_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    "invalid app key; expected release:{id} or dev:{taskId}:{id}",
                ),
                "not_found" => json_error(StatusCode::NOT_FOUND, "not_found", &error.message),
                _ => json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "app logo is temporarily unavailable",
                ),
            };
        }
        Err(_) => {
            return json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "app logo is temporarily unavailable",
            );
        }
    };

    let etag = format!("\"{}\"", logo.rev);
    let immutable = parsed.rev.as_deref() == Some(logo.rev.as_str());
    let cache_control = if immutable {
        "private, max-age=31536000, immutable"
    } else {
        "private, no-cache"
    };
    let not_modified = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| if_none_match_hits(value, &etag));
    let mut response = if not_modified {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        response
    } else {
        let mut response = Response::new(Body::from(logo.bytes));
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
        response
    };
    let response_headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&etag) {
        response_headers.insert(header::ETAG, value);
    }
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    response_headers.insert(
        header::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// `If-None-Match` evaluation: `*` or any listed entity tag (weak prefix
/// ignored) equal to the current strong `etag`.
fn if_none_match_hits(value: &str, etag: &str) -> bool {
    value.split(',').map(str::trim).any(|candidate| {
        candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
    })
}

#[derive(Debug, Deserialize)]
struct AppKeyRequest {
    key: String,
    #[serde(default)]
    session_id: Option<String>,
}

async fn apps_get(State(state): State<HostState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_get(&request.key) {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_start(
    State(state): State<HostState>,
    Json(request): Json<AppKeyRequest>,
) -> Response {
    match state.service.apps_start(&request.key).await {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn apps_stop(State(state): State<HostState>, Json(request): Json<AppKeyRequest>) -> Response {
    match state.service.apps_stop(&request.key).await {
        Ok(value) => {
            state.apps.revoke_app(&request.key);
            app_ok(&value)
        }
        Err(error) => app_error(error),
    }
}

async fn apps_open(
    State(state): State<HostState>,
    Extension(credential): Extension<Credential>,
    relay_ctx: Option<Extension<crate::state::RelayRequestContext>>,
    headers: HeaderMap,
    uri: Uri,
    Json(request): Json<AppKeyRequest>,
) -> Response {
    let Some(key_id) = credential.stream_key_id().map(str::to_string) else {
        return json_error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "app open requires a node API key",
        );
    };
    let relay = relay_ctx.is_some();
    let (parent_origin, candidate_origin) = match ticket_origin_bindings(
        &resolve_ticket_origin_for_state(&state, &headers, &uri, relay),
    ) {
        Some(pair) => pair,
        None => {
            return json_error(
                StatusCode::BAD_REQUEST,
                "invalid_origin",
                "request Origin or Host authority is invalid",
            )
        }
    };
    let record = match state.service.apps_open(&request.key).await {
        Ok(record) => record,
        Err(error) => return app_error(error),
    };
    let relative = match relative_gateway_url(&record.url) {
        Ok(relative) => relative,
        Err(error) => return app_error(format!("invalid_app_url: {error}")),
    };
    let app_key = record.app.key.clone();
    let (ticket, expires_at) = match state.apps.issue_ticket(
        &key_id,
        &app_key,
        &relative,
        parent_origin,
        candidate_origin,
    ) {
        Ok(value) => value,
        Err(error) => return app_error(error),
    };
    let mut body = match serde_json::to_value(&record) {
        Ok(Value::Object(map)) => map,
        _ => return app_error("cannot serialize app open record"),
    };
    body.insert("url".into(), json!(relative));
    body.insert("launch_url".into(), json!("/apps/__launch"));
    body.insert("launch_ticket".into(), json!(ticket));
    body.insert("ticket_expires_at".into(), json!(expires_at));
    let mut response = (StatusCode::OK, Json(Value::Object(body))).into_response();
    no_store_headers(response.headers_mut());
    response
}

async fn apps_close(
    State(state): State<HostState>,
    Extension(credential): Extension<Credential>,
    Json(request): Json<AppKeyRequest>,
) -> Response {
    if let Err(error) = state.service.apps_close(&request.key) {
        return app_error(error);
    }
    let revoked = match request.session_id.as_deref() {
        Some(session_id) => {
            let Some(key_id) = credential.stream_key_id() else {
                return json_error(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "session app close requires a node API key",
                );
            };
            if session_id.trim().is_empty() {
                false
            } else {
                state
                    .apps
                    .revoke_session_for(key_id, &request.key, session_id.trim())
            }
        }
        None => {
            if let Some(key_id) = credential.stream_key_id() {
                state.apps.revoke_key_app(key_id, &request.key);
            }
            true
        }
    };
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "revoked": revoked })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppInstallZipRequest {
    #[serde(default)]
    data: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    task_id: Option<i64>,
}

async fn apps_install_zip(
    State(state): State<HostState>,
    Json(request): Json<AppInstallZipRequest>,
) -> Response {
    if request
        .path
        .as_deref()
        .is_some_and(|path| !path.trim().is_empty())
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "forbidden_path",
            "installing by node filesystem path is not available over HTTP; upload the zip content",
        );
    }
    if request.data.is_empty() {
        return app_error("missing zip data");
    }
    let bytes = match base64::engine::general_purpose::STANDARD.decode(request.data) {
        Ok(bytes) => bytes,
        Err(error) => return app_error(format!("invalid zip data: {error}")),
    };
    match state
        .service
        .apps_install_zip(&bytes, request.task_id)
        .await
    {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppExportZipRequest {
    key: String,
    #[serde(default)]
    destination: Option<String>,
}

async fn apps_export_zip(
    State(state): State<HostState>,
    Json(request): Json<AppExportZipRequest>,
) -> Response {
    if request
        .destination
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "forbidden_path",
            "exporting directly to a node filesystem path is not available over HTTP; download the returned bytes",
        );
    }
    match state.service.apps_export_zip_bytes(&request.key) {
        Ok((file_name, bytes)) => (
            StatusCode::OK,
            Json(json!({
                "fileName": file_name,
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            })),
        )
            .into_response(),
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppUninstallRequest {
    key: String,
    #[serde(default)]
    purge_data: bool,
}

async fn apps_uninstall(
    State(state): State<HostState>,
    Json(request): Json<AppUninstallRequest>,
) -> Response {
    match state
        .service
        .apps_uninstall(&request.key, request.purge_data)
        .await
    {
        Ok(value) => {
            state.apps.revoke_app(&request.key);
            app_ok(&value)
        }
        Err(error) => app_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct AppSendMessageRequest {
    key: String,
    text: String,
    #[serde(default)]
    markdown: Option<String>,
    #[serde(default)]
    metadata: Option<Value>,
}

async fn apps_send_message(
    State(state): State<HostState>,
    Json(request): Json<AppSendMessageRequest>,
) -> Response {
    match state.service.apps_send_message(
        &request.key,
        request.text,
        request.markdown,
        request.metadata,
    ) {
        Ok(value) => app_ok(&value),
        Err(error) => app_error(error),
    }
}

async fn abort(State(state): State<HostState>) -> Json<Value> {
    state.service.abort();
    Json(json!({ "ok": true }))
}

async fn compact(State(state): State<HostState>) -> impl IntoResponse {
    match state.service.compact_now().await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct TaskMessageRequest {
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<AttachmentInput>,
    #[serde(default)]
    mentions: Vec<WorkspaceMention>,
    #[serde(default)]
    now: bool,
    #[serde(default)]
    plan: bool,
    /// Optional batch used by multi-message interjection; each entry matches
    /// the single `/api/chat` payload shape.
    #[serde(default)]
    messages: Vec<ChatRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartTaskRequest {
    text: String,
    #[serde(default)]
    title: String,
}

async fn start_task(
    State(state): State<HostState>,
    Json(request): Json<StartTaskRequest>,
) -> impl IntoResponse {
    match state
        .service
        .start_direct_worker_task(request.text, request.title)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

/// Optional placeholder title of `POST /api/tasks/new`. Parsed by hand so a
/// malformed body gets the same `{ok:false,error}` shape as other failures.
fn new_task_title(body: &[u8]) -> Result<Option<String>, String> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let value: Value =
        serde_json::from_slice(body).map_err(|error| format!("invalid JSON body: {error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "body must be a JSON object".to_string())?;
    match object.get("title") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(title)) => Ok(Some(title.clone())),
        Some(_) => Err("title must be a string".into()),
    }
}

/// Create (or reuse) a blank draft task.
async fn new_task(State(state): State<HostState>, body: axum::body::Bytes) -> impl IntoResponse {
    match new_task_title(&body).and_then(|title| state.service.create_draft_task(title.as_deref()))
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

async fn task_message(
    State(state): State<HostState>,
    Path(id): Path<i64>,
    Json(request): Json<TaskMessageRequest>,
) -> impl IntoResponse {
    let result = if request.messages.is_empty() {
        state
            .service
            .send_task_message(
                id,
                request.text,
                request.attachments,
                request.mentions,
                request.now,
                request.plan,
            )
            .await
            .map(|_| json!({ "ok": true }))
    } else {
        let items = request
            .messages
            .into_iter()
            .map(|message| xgrass_core::chat::TaskMessageInput {
                text: message.text,
                attachments: message.attachments,
                mentions: message.mentions,
                plan: message.plan,
            })
            .collect();
        state
            .service
            .send_task_messages(id, items, request.now)
            .await
            .map(|value| json!({ "ok": true, "result": value }))
    };
    match result {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

async fn task_mode(
    State(state): State<HostState>,
    Path(id): Path<i64>,
    Json(request): Json<ModeRequest>,
) -> impl IntoResponse {
    match state.service.set_task_mode(id, request.active) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

async fn task_compact(State(state): State<HostState>, Path(id): Path<i64>) -> impl IntoResponse {
    match state.service.compact_task_now(id).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalAnswer {
    request_id: String,
    allowed: bool,
    #[serde(default)]
    always: bool,
}

async fn answer_approval(
    State(state): State<HostState>,
    Json(answer): Json<ApprovalAnswer>,
) -> impl IntoResponse {
    match state
        .service
        .answer_approval(&answer.request_id, answer.allowed, answer.always)
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct ModeRequest {
    active: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanReviewRequest {
    request_id: String,
    approved: bool,
    #[serde(default)]
    feedback: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceEntriesQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestionAnswerRequest {
    request_id: String,
    #[serde(default)]
    answers: Vec<QuestionAnswer>,
    #[serde(default)]
    cancelled: bool,
}

async fn answer_question(
    State(state): State<HostState>,
    Json(answer): Json<QuestionAnswerRequest>,
) -> impl IntoResponse {
    let result = if answer.cancelled {
        state.service.cancel_question(&answer.request_id)
    } else {
        state
            .service
            .answer_question(&answer.request_id, answer.answers)
    };
    match result {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct HistoryQuery {
    #[serde(rename = "beforeSeq")]
    before_seq: Option<u64>,
}

async fn history(State(state): State<HostState>, Query(query): Query<HistoryQuery>) -> Json<Value> {
    Json(match query.before_seq {
        Some(before_seq) => state.service.history_older(before_seq),
        None => state.service.history(),
    })
}

#[derive(Debug, Deserialize)]
struct TaskListQuery {
    #[serde(rename = "beforeId")]
    before_id: Option<i64>,
}

async fn task_list(
    State(state): State<HostState>,
    Query(query): Query<TaskListQuery>,
) -> Json<Value> {
    Json(state.service.task_list(query.before_id))
}

#[derive(Debug, Deserialize)]
struct KbPageQuery {
    #[serde(rename = "docId")]
    doc_id: String,
    page: u32,
}

#[derive(Debug, Deserialize)]
struct TaskPreviewQuery {
    view: Option<String>,
    seq: Option<u64>,
}

async fn task_preview(
    State(state): State<HostState>,
    Path(id): Path<i64>,
    Query(query): Query<TaskPreviewQuery>,
) -> impl IntoResponse {
    let service = Arc::clone(&state.service);
    let result = tokio::task::spawn_blocking(move || match query.view.as_deref() {
        Some("turn") => {
            let seq = query.seq.ok_or_else(|| "seq is required".to_string())?;
            service.task_preview_turn(id, seq)
        }
        Some("meta") => service.task_preview_view(id, true),
        Some("outline") => service.task_preview_view(id, false),
        _ => service.task_preview(id),
    })
    .await
    .unwrap_or_else(|_| Err("task preview task failed".into()));
    match result {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn kb_page(
    State(state): State<HostState>,
    Query(query): Query<KbPageQuery>,
) -> impl IntoResponse {
    match state.service.kb_page(&query.doc_id, query.page) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct AttachmentQuery {
    path: String,
}

#[derive(Debug, Deserialize)]
struct HlsSegmentQuery {
    path: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct CueFileQuery {
    path: String,
    id: String,
}

#[derive(Debug, Deserialize)]
struct DanmakuSearchQuery {
    path: Option<String>,
    q: Option<String>,
}

async fn attachment(
    State(state): State<HostState>,
    Query(query): Query<AttachmentQuery>,
    headers: HeaderMap,
) -> Response {
    const MAX_BYTES: u64 = 64 * 1024 * 1024;

    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response()
    };
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return not_found();
    };
    let Some(mime) = attachment_mime(&path) else {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Json(json!({ "error": "attachment type cannot be previewed" })),
        )
            .into_response();
    };
    let metadata = match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.len() > MAX_BYTES => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({ "error": "attachment is too large to preview" })),
            )
                .into_response();
        }
        Ok(metadata) if !metadata.is_file() => return not_found(),
        Ok(metadata) => metadata,
        Err(_) => return not_found(),
    };
    let total = metadata.len();
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(|value| parse_range(value, total));
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, total.saturating_sub(1)),
        Some(Some((start, end))) => (StatusCode::PARTIAL_CONTENT, start, end),
        Some(None) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            response.headers_mut().insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes */{total}"))
                    .unwrap_or(HeaderValue::from_static("bytes */*")),
            );
            return response;
        }
    };
    let length = if total == 0 { 0 } else { end - start + 1 };
    let body = if total == 0 {
        Body::empty()
    } else {
        let mut file = match tokio::fs::File::open(&path).await {
            Ok(file) => file,
            Err(_) => return not_found(),
        };
        if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
            return not_found();
        }
        Body::from_stream(ReaderStream::new(file.take(length)))
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&length.to_string()).unwrap_or(HeaderValue::from_static("0")),
    );
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        headers.insert(
            header::CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {start}-{end}/{total}"))
                .unwrap_or(HeaderValue::from_static("bytes */*")),
        );
    }
    let disposition = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            format!(
                "inline; filename=\"{}\"",
                name.replace(|c: char| matches!(c, '"' | '\\' | '\r' | '\n'), "_")
            )
        })
        .filter(|value| value.is_ascii())
        .unwrap_or_else(|| "inline".to_string());
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    response
}

async fn attachment_archive(
    State(state): State<HostState>,
    Query(query): Query<AttachmentQuery>,
) -> Response {
    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response()
    };
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return not_found();
    };
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(kind) = xgrass_core::archive::ArchiveKind::from_name(&file_name) else {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_archive",
            "archive format is not supported for preview",
        );
    };
    match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.len() > xgrass_core::archive::MAX_ARCHIVE_BYTES => {
            return json_error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "archive is too large to preview",
            );
        }
        Ok(metadata) if !metadata.is_file() => return not_found(),
        Ok(_) => {}
        Err(_) => return not_found(),
    }
    let result =
        tokio::task::spawn_blocking(move || xgrass_core::archive::list_archive(&path, kind))
            .await
            .unwrap_or_else(|_| {
                Err(xgrass_core::archive::ArchiveError::Invalid(
                    "archive listing task failed".into(),
                ))
            });
    match result {
        Ok(listing) => (StatusCode::OK, Json(listing)).into_response(),
        Err(xgrass_core::archive::ArchiveError::Unsupported) => json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_archive",
            "archive format is not supported for preview",
        ),
        Err(xgrass_core::archive::ArchiveError::Invalid(message)) => {
            json_error(StatusCode::BAD_REQUEST, "invalid_archive", &message)
        }
        Err(xgrass_core::archive::ArchiveError::Encrypted) => json_error(
            StatusCode::BAD_REQUEST,
            "encrypted_archive",
            "archive is encrypted and its directory cannot be listed",
        ),
        Err(xgrass_core::archive::ArchiveError::TooLarge) => json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "archive is too large to preview",
        ),
    }
}

fn attachment_is_hls_media(path: &std::path::Path) -> bool {
    attachment_mime(path)
        .is_some_and(|mime| mime.starts_with("video/") || mime.starts_with("audio/"))
}

fn hls_error_response(error: crate::hls::HlsError) -> Response {
    let status = match error {
        crate::hls::HlsError::FfmpegMissing => StatusCode::SERVICE_UNAVAILABLE,
        crate::hls::HlsError::Timeout => StatusCode::GATEWAY_TIMEOUT,
        crate::hls::HlsError::Failed(_) => StatusCode::UNPROCESSABLE_ENTITY,
    };
    json_error(status, error.code(), &error.message())
}

async fn attachment_hls_playlist(
    State(state): State<HostState>,
    Query(query): Query<AttachmentQuery>,
) -> Response {
    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response()
    };
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return not_found();
    };
    if !attachment_is_hls_media(&path) {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media",
            "HLS preview is only available for audio and video attachments",
        );
    }
    match tokio::fs::metadata(&path).await {
        Ok(metadata) if metadata.is_file() => {}
        _ => return not_found(),
    }
    let job = match state.hls.ensure(&path) {
        Ok(job) => job,
        Err(error) => return hls_error_response(error),
    };
    if let Err(error) = job.wait_ready(std::time::Duration::from_secs(60)).await {
        return hls_error_response(error);
    }
    let raw = match tokio::fs::read_to_string(job.dir.join("index.m3u8")).await {
        Ok(raw) => raw,
        Err(_) => {
            return json_error(
                StatusCode::NOT_FOUND,
                "hls_playlist_missing",
                "HLS playlist is not ready",
            );
        }
    };
    let rewritten = match crate::hls::rewrite_playlist(
        &raw,
        &crate::hls::encode_hls_path(&query.path),
        job.is_complete(),
    ) {
        Ok(body) => body,
        Err(message) => {
            return json_error(StatusCode::UNPROCESSABLE_ENTITY, "hls_playlist", &message);
        }
    };
    let mut response = Response::new(Body::from(rewritten));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.apple.mpegurl; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn attachment_hls_segment(
    State(state): State<HostState>,
    Query(query): Query<HlsSegmentQuery>,
) -> Response {
    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response()
    };
    if !crate::hls::is_hls_segment_name(&query.name) {
        return json_error(
            StatusCode::BAD_REQUEST,
            "invalid_hls_segment",
            "HLS segment name is invalid",
        );
    }
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return not_found();
    };
    if !attachment_is_hls_media(&path) {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media",
            "HLS preview is only available for audio and video attachments",
        );
    }
    let Some(job) = state.hls.job_for(&path) else {
        // First segment request can race the playlist; start the job.
        if let Err(error) = state.hls.ensure(&path) {
            return hls_error_response(error);
        }
        return json_error(
            StatusCode::NOT_FOUND,
            "hls_segment_missing",
            "HLS segment is not ready",
        );
    };
    let file = job.dir.join(&query.name);
    if !file.is_file() {
        return json_error(
            StatusCode::NOT_FOUND,
            "hls_segment_missing",
            "HLS segment is not ready",
        );
    }
    let bytes = match tokio::fs::read(&file).await {
        Ok(bytes) => bytes,
        Err(_) => return not_found(),
    };
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp2t"));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

async fn attachment_cues(
    State(state): State<HostState>,
    Query(query): Query<AttachmentQuery>,
) -> Response {
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response();
    };
    if !attachment_is_hls_media(&path) {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media",
            "captions are only available for audio and video attachments",
        );
    }
    let tracks = crate::cues::list_tracks(&state.data_dir, &path).await;
    Json(json!({ "tracks": tracks })).into_response()
}

fn cue_error_response(error: crate::cues::CueError) -> Response {
    json_error(
        StatusCode::from_u16(error.status_code()).unwrap_or(StatusCode::BAD_REQUEST),
        error.code(),
        error.message(),
    )
}

async fn attachment_cue_file(
    State(state): State<HostState>,
    Query(query): Query<CueFileQuery>,
) -> Response {
    let Ok(path) = state.service.attachment_path(&query.path) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response();
    };
    if !attachment_is_hls_media(&path) {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media",
            "captions are only available for audio and video attachments",
        );
    }
    match crate::cues::read_track(&state.data_dir, &path, &query.id).await {
        Ok(body) => {
            let mut response = Response::new(Body::from(body));
            *response.status_mut() = StatusCode::OK;
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            headers.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-store"),
            );
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => cue_error_response(error),
    }
}

fn danmaku_error_response(error: crate::danmaku_box::DanmakuBoxError) -> Response {
    json_error(
        StatusCode::from_u16(error.status_code()).unwrap_or(StatusCode::BAD_REQUEST),
        error.code(),
        error.message(),
    )
}

fn attachment_is_video(path: &std::path::Path) -> bool {
    attachment_mime(path).is_some_and(|mime| mime.starts_with("video/"))
}

fn danmaku_query_from_path(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(crate::danmaku_box::query_from_filename)
        .unwrap_or_default()
}

async fn attachment_danmaku_search(
    State(state): State<HostState>,
    Query(query): Query<DanmakuSearchQuery>,
) -> Response {
    let mut q = query.q.unwrap_or_default();
    if let Some(raw) = query.path.as_deref() {
        let Ok(path) = state.service.attachment_path(raw) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "attachment not found" })),
            )
                .into_response();
        };
        if !attachment_is_video(&path) {
            return json_error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media",
                "danmaku search is only available for video attachments",
            );
        }
        if q.trim().is_empty() {
            q = danmaku_query_from_path(&path);
        }
    }
    match crate::danmaku_box::search(&q).await {
        Ok(body) => Json(body).into_response(),
        Err(error) => danmaku_error_response(error),
    }
}

async fn attachment_danmaku_sync(
    State(state): State<HostState>,
    Json(body): Json<crate::danmaku_box::DanmakuSyncRequest>,
) -> Response {
    let Ok(path) = state.service.attachment_path(&body.path) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "attachment not found" })),
        )
            .into_response();
    };
    if !attachment_is_video(&path) {
        return json_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media",
            "danmaku sync is only available for video attachments",
        );
    }
    match crate::danmaku_box::sync_sidecar(&path, &body.repo, &body.file).await {
        Ok(track) => Json(json!({ "track": track })).into_response(),
        Err(error) => danmaku_error_response(error),
    }
}

fn parse_range(value: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = value.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start, end) = first.split_once('-')?;
    let start = start.trim();
    let end = end.trim();
    if start.is_empty() {
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end.is_empty() {
        total - 1
    } else {
        end.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn attachment_mime(path: &std::path::Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "opus" | "weba" => "audio/ogg",
        "mid" | "midi" => "audio/midi",
        "mp4" => "video/mp4",
        "m4v" => "video/x-m4v",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "ogv" => "video/ogg",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "3gp" => "video/3gpp",
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "json" | "jsonc" => "application/json",
        "xml" => "application/xml",
        "csv" => "text/csv; charset=utf-8",
        "md" | "markdown" | "txt" | "text" | "toml" | "yaml" | "yml" | "log" | "ini" | "conf"
        | "cfg" | "env" | "html" | "htm" | "css" | "scss" | "less" | "js" | "jsx" | "ts"
        | "tsx" | "mjs" | "cjs" | "vue" | "svelte" | "py" | "rs" | "go" | "java" | "kt" | "kts"
        | "c" | "cc" | "cpp" | "h" | "hpp" | "cs" | "rb" | "php" | "swift" | "sh" | "bash"
        | "zsh" | "ps1" | "bat" | "sql" | "r" | "lua" | "pl" | "pm" | "dart" | "scala" | "clj"
        | "ex" | "exs" | "hs" | "fs" | "vb" | "graphql" | "gql" | "proto" | "hcl" | "tf"
        | "nix" | "gradle" | "mk" | "tsv" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

async fn meta(State(state): State<HostState>) -> Json<Value> {
    let mut value = state.service.meta();
    if let Some(object) = value.as_object_mut() {
        object.insert("harness_id".into(), json!(state.harness_id));
        object.insert("protocol_version".into(), json!(PROTOCOL_VERSION));
        object.insert(
            "capabilities".into(),
            node_capabilities(
                state.relay.is_active(),
                state.lan.is_listening(),
                state.mobile,
            ),
        );
        if state.mobile {
            object.insert("cua_control".into(), state.service.check_cua());
        }
    }
    Json(value)
}

async fn schedules(State(state): State<HostState>) -> Json<Value> {
    Json(json!({ "schedules": state.service.schedules() }))
}

async fn get_settings(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.settings())
}

async fn apply_settings(
    State(state): State<HostState>,
    Json(settings): Json<Settings>,
) -> impl IntoResponse {
    match state.service.apply_settings(settings).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn clear_browser_profile(State(state): State<HostState>) -> impl IntoResponse {
    match state.service.clear_browser_profile().await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn tts_status(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.tts_status().await)
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct VoiceEnsureRequest {
    catalog_id: Option<String>,
}

async fn tts_ensure(
    State(state): State<HostState>,
    Json(request): Json<VoiceEnsureRequest>,
) -> impl IntoResponse {
    match state.service.tts_ensure(request.catalog_id).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct TtsSpeakRequest {
    text: String,
    #[serde(default)]
    voice: Option<String>,
    #[serde(default)]
    play: Option<bool>,
    #[serde(default)]
    stream: Option<bool>,
}

async fn tts_speak(
    State(state): State<HostState>,
    Json(request): Json<TtsSpeakRequest>,
) -> impl IntoResponse {
    match state
        .service
        .tts_speak(
            request.text,
            request.voice,
            request.play.unwrap_or(true),
            request.stream.unwrap_or(false),
        )
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct TtsSpeakNextRequest {
    id: String,
}

async fn tts_speak_next(
    State(state): State<HostState>,
    Json(request): Json<TtsSpeakNextRequest>,
) -> impl IntoResponse {
    match state.service.tts_speak_next(request.id).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
struct TtsVoiceRequest {
    voice: String,
}

async fn tts_voice(
    State(state): State<HostState>,
    Json(request): Json<TtsVoiceRequest>,
) -> impl IntoResponse {
    match state.service.tts_set_voice(&request.voice) {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

async fn asr_status(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.asr_status().await)
}

async fn asr_ensure(
    State(state): State<HostState>,
    Json(request): Json<VoiceEnsureRequest>,
) -> impl IntoResponse {
    match state.service.asr_ensure(request.catalog_id).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

async fn asr_transcribe(
    State(state): State<HostState>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    match state.service.asr_transcribe(body).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

async fn asr_stream(State(state): State<HostState>, Json(body): Json<Value>) -> impl IntoResponse {
    match state.service.asr_stream(body).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

async fn tts_stop(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.tts_stop())
}

async fn tts_clip(State(state): State<HostState>, Path(id): Path<String>) -> impl IntoResponse {
    match state.service.tts_clip(&id) {
        Some(wav) => {
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            (StatusCode::OK, headers, wav).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "tts clip not found" })),
        )
            .into_response(),
    }
}

async fn check_cua(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.check_cua())
}

async fn revoke_cua(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.revoke_cua())
}

async fn list_providers(State(state): State<HostState>) -> Json<Value> {
    Json(state.service.providers())
}

#[derive(Debug, Deserialize)]
struct EnvStatusRequest {
    #[serde(default)]
    names: Vec<String>,
}

async fn env_status(
    State(state): State<HostState>,
    Json(request): Json<EnvStatusRequest>,
) -> Json<Value> {
    Json(state.service.env_status(request.names))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteModelsRequest {
    #[serde(default)]
    base_url: String,
    api_key: Option<String>,
    provider_id: Option<String>,
}

async fn list_remote_models(
    State(state): State<HostState>,
    Json(request): Json<RemoteModelsRequest>,
) -> impl IntoResponse {
    match state
        .service
        .list_remote_models(&request.base_url, request.api_key, request.provider_id)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn save_provider(
    State(state): State<HostState>,
    Json(provider): Json<ProviderInput>,
) -> impl IntoResponse {
    match state.service.save_provider(provider).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn delete_provider(
    State(state): State<HostState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.service.delete_provider(&id).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct SelectModelRequest {
    provider: String,
    model: String,
}

async fn select_model(
    State(state): State<HostState>,
    Json(request): Json<SelectModelRequest>,
) -> impl IntoResponse {
    match state
        .service
        .select_model(&request.provider, &request.model)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct WorkerModelsRequest {
    #[serde(default)]
    models: Vec<xgrass_core::WorkerModel>,
}

async fn set_worker_models(
    State(state): State<HostState>,
    Json(request): Json<WorkerModelsRequest>,
) -> impl IntoResponse {
    match state.service.set_worker_models(request.models) {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Default, Deserialize)]
struct InterruptSubagentRequest {
    /// `"stop"` cancels immediately (worker composer). Absent follows General.
    #[serde(default)]
    mode: Option<String>,
}

async fn interrupt_subagent(
    State(state): State<HostState>,
    Path(id): Path<i64>,
    Json(request): Json<InterruptSubagentRequest>,
) -> impl IntoResponse {
    let force_stop = request.mode.as_deref() == Some("stop");
    match state.service.interrupt_subagent(id, force_stop).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn save_mcp(
    State(state): State<HostState>,
    Json(server): Json<McpServerInput>,
) -> impl IntoResponse {
    match state.service.save_mcp(server).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct ToggleMcpRequest {
    name: String,
    enabled: bool,
}

async fn toggle_mcp(
    State(state): State<HostState>,
    Json(request): Json<ToggleMcpRequest>,
) -> impl IntoResponse {
    match state
        .service
        .toggle_mcp(&request.name, request.enabled)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn delete_mcp(State(state): State<HostState>, Path(name): Path<String>) -> impl IntoResponse {
    match state.service.delete_mcp(&name).await {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct CreateSkillRequest {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

async fn create_skill(
    State(state): State<HostState>,
    Json(request): Json<CreateSkillRequest>,
) -> impl IntoResponse {
    match state
        .service
        .create_skill(
            &request.name,
            request.description.as_deref(),
            request.content.as_deref(),
        )
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct ImportSkillsRequest {
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    markdown: Option<String>,
    #[serde(default, rename = "fileName")]
    file_name: Option<String>,
    #[serde(default)]
    source: Option<String>,
}

fn file_stem_from_name(name: Option<&str>) -> Option<String> {
    let name = name?.rsplit(['/', '\\']).next()?.trim();
    if name.is_empty() {
        return None;
    }
    let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name);
    let stem = stem.trim();
    (!stem.is_empty()).then(|| stem.to_string())
}

async fn import_skills(
    State(state): State<HostState>,
    Json(request): Json<ImportSkillsRequest>,
) -> impl IntoResponse {
    let zip = match request
        .data
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(data) => match base64::engine::general_purpose::STANDARD.decode(data) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("invalid zip data: {error}") })),
                )
            }
        },
        None => None,
    };
    let stem = file_stem_from_name(request.file_name.as_deref());
    match state
        .service
        .import_skills(
            zip.as_deref(),
            request.markdown.as_deref(),
            stem.as_deref(),
            request.source.as_deref(),
        )
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

#[derive(Debug, Deserialize)]
struct ToggleSkillRequest {
    name: String,
    disabled: bool,
}

async fn set_mode(
    State(state): State<HostState>,
    Json(request): Json<ModeRequest>,
) -> impl IntoResponse {
    (StatusCode::OK, Json(state.service.set_mode(request.active)))
}

async fn answer_plan_review(
    State(state): State<HostState>,
    Json(request): Json<PlanReviewRequest>,
) -> impl IntoResponse {
    match state
        .service
        .answer_plan_review(&request.request_id, request.approved, request.feedback)
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn workspace_entries(
    State(state): State<HostState>,
    Query(query): Query<WorkspaceEntriesQuery>,
) -> impl IntoResponse {
    match state
        .service
        .workspace_entries(query.q, query.limit.unwrap_or(50))
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

async fn toggle_skill(
    State(state): State<HostState>,
    Json(request): Json<ToggleSkillRequest>,
) -> impl IntoResponse {
    match state
        .service
        .toggle_skill(&request.name, request.disabled)
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))),
    }
}

// ------------------------------------------------------------------ events

fn event_payload(event: &ChatEvent) -> String {
    let mut value = serde_json::to_value(event).unwrap_or(Value::Null);
    let is_app_open = value.get("type").and_then(Value::as_str) == Some("app-open");
    if is_app_open {
        if let Some(app) = value.get_mut("app").and_then(Value::as_object_mut) {
            let raw_url = app
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Ok(relative) = relative_gateway_url(&raw_url) {
                app.insert("url".into(), json!(relative));
            }
            // Never attach a launch ticket to SSE. Tickets are one-time and
            // bound to the opener's Origin. User opens do not broadcast a
            // page; worker `app-open` is only a show signal. A client that
            // displays the iframe POSTs /api/apps/open for its own ticket.
            app.remove("launch_ticket");
            app.remove("launch_url");
            app.remove("ticket_expires_at");
        }
    }
    value.to_string()
}

async fn events(
    State(state): State<HostState>,
    Extension(credential): Extension<Credential>,
) -> Response {
    let Some(key_id) = credential.stream_key_id().map(str::to_string) else {
        return json_error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "events require a node API key",
        );
    };
    // Subscribe and snapshot the live turn under one lock: the first SSE frame
    // is the snapshot, followed by every event broadcast after subscribe.
    let (receiver, snapshot) = state.service.subscribe_with_snapshot();
    let (_, cancel, guard) = state.cancels.register(&key_id);
    let stream_state = (
        receiver,
        cancel,
        guard,
        Some(EventsPending::Snapshot(snapshot.to_json())),
    );
    let stream = futures::stream::unfold(
        stream_state,
        |(mut rx, cancel, guard, mut pending)| async move {
            loop {
                if let Some(next) = pending.take() {
                    let frame = match next {
                        EventsPending::Snapshot(data) => {
                            pending = Some(EventsPending::Flush);
                            Ok::<Event, Infallible>(Event::default().data(data))
                        }
                        EventsPending::Flush => {
                            // A comment after each data frame forces a write so
                            // TLS/HTTP2 cannot hold `done` until keep-alive.
                            Ok::<Event, Infallible>(Event::default().comment("flush"))
                        }
                    };
                    return Some((frame, (rx, cancel, guard, pending)));
                }
                tokio::select! {
                    _ = cancel.cancelled() => return None,
                    result = rx.recv() => {
                        match result {
                            Ok(event) => {
                                let data = event_payload(&event);
                                let frame = Ok::<Event, Infallible>(Event::default().data(data));
                                pending = Some(EventsPending::Flush);
                                return Some((frame, (rx, cancel, guard, pending)));
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                // Clients reload history/meta on reconnect and
                                // dedupe by event content; skip missed frames.
                                continue;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                }
            }
        },
    );
    let sse =
        Sse::new(stream).keep_alive(KeepAlive::new().interval(SSE_KEEP_ALIVE).text("heartbeat"));
    let mut response = sse.into_response();
    let out = response.headers_mut();
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store"),
    );
    out.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

#[allow(dead_code)]
fn _keep_meta_type(_: NodeKeyMeta) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_task_body_accepts_an_optional_title() {
        assert_eq!(new_task_title(b"").unwrap(), None);
        assert_eq!(new_task_title(b"{}").unwrap(), None);
        assert_eq!(new_task_title(br#"{"title":null}"#).unwrap(), None);
        assert_eq!(
            new_task_title(r#"{"title":"新任务"}"#.as_bytes()).unwrap(),
            Some("新任务".to_string())
        );
        assert!(new_task_title(b"{").is_err());
        assert!(new_task_title(b"[]").is_err());
        assert!(new_task_title(br#"{"title":3}"#).is_err());
    }

    #[test]
    fn ranges_support_closed_open_and_suffix_forms() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=9-1", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }

    #[test]
    fn preview_types_map_to_mime() {
        assert_eq!(
            attachment_mime(std::path::Path::new("a.mp3")),
            Some("audio/mpeg")
        );
        assert_eq!(
            attachment_mime(std::path::Path::new("a.pdf")),
            Some("application/pdf")
        );
        assert!(attachment_mime(std::path::Path::new("a.docx")).is_some());
        assert!(attachment_mime(std::path::Path::new("a.exe")).is_none());
        assert!(attachment_mime(std::path::Path::new("a.zip")).is_none());
        assert!(attachment_mime(std::path::Path::new("a.tar")).is_none());
        assert!(attachment_mime(std::path::Path::new("a.tgz")).is_none());
        assert!(attachment_mime(std::path::Path::new("a.rar")).is_none());
        assert!(attachment_mime(std::path::Path::new("a.7z")).is_none());
    }

    #[test]
    fn sse_app_open_strips_launch_tickets_for_every_client() {
        let event = ChatEvent::AppOpen {
            app: json!({
                "url": "http://127.0.0.1:9/apps/release/terminal/ui/index.html",
                "launch_ticket": "lt_shared",
                "launch_url": "/apps/__launch",
                "ticket_expires_at": "2099-01-01T00:00:00Z",
                "app": { "key": "release:terminal" }
            }),
            source: Some("worker".into()),
        };
        let payload: Value = serde_json::from_str(&event_payload(&event)).unwrap();
        assert_eq!(payload["type"], "app-open");
        assert_eq!(payload["source"], "worker");
        assert_eq!(
            payload["app"]["url"],
            "/apps/release/terminal/ui/index.html"
        );
        assert!(payload["app"].get("launch_ticket").is_none());
        assert!(payload["app"].get("launch_url").is_none());
        assert!(payload["app"].get("ticket_expires_at").is_none());
    }

    #[test]
    fn sse_keep_alive_is_short_enough_to_flush_the_last_frame() {
        assert!(SSE_KEEP_ALIVE <= Duration::from_secs(1));
    }

    #[test]
    fn if_none_match_matches_current_etag_lists_weak_tags_and_star() {
        let etag = "\"0123456789ab\"";
        assert!(if_none_match_hits("\"0123456789ab\"", etag));
        assert!(if_none_match_hits("W/\"0123456789ab\"", etag));
        assert!(if_none_match_hits("\"other\", \"0123456789ab\"", etag));
        assert!(if_none_match_hits("*", etag));
        assert!(!if_none_match_hits("\"other\"", etag));
        assert!(!if_none_match_hits("0123456789ab", etag));
        assert!(!if_none_match_hits("", etag));
    }
}
