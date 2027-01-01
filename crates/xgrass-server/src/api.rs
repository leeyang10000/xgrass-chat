//! `/v1/*` control-plane HTTP API and static SPA hosting.

use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::header::{self, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower::ServiceExt as _;
use tower_http::services::{ServeDir, ServeFile};

use crate::auth::{
    append_set_cookie, clear_cookie_headers, client_cookie_header, csrf_cookie_header,
    error_response, hash_password, session_cookie_header, verify_password, AdminUser, AuthUser,
    ServerState, CLIENT_COOKIE, CLIENT_INSTALL_HEADER,
};
use crate::push::{fanout_push, FanoutRecipient, NotifyKind, PUSH_SEND_TIMEOUT};
use crate::store::{
    random_token, AdminUserError, ClaimError, DeviceError, DeviceInfo, EnrollError, HarnessRecord,
    LoginHarnessError, LoginSessionError, RegisterError, SyncError, SyncKeyInput, User,
    SESSION_TTL_SECS,
};

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn html_no_store(response: Response) -> Response {
    let html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            let media = value.split(';').next().unwrap_or(value).trim();
            media.eq_ignore_ascii_case("text/html")
        });
    if html {
        no_store(response)
    } else {
        response
    }
}

fn json_no_store(value: Value) -> Response {
    no_store((StatusCode::OK, Json(value)).into_response())
}

fn origin_authority(origin: &str) -> String {
    origin
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(origin)
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn strip_default_port(scheme: &str, authority: &str) -> String {
    let lower = authority.to_ascii_lowercase();
    let suffix = match scheme {
        "https" => ":443",
        "http" => ":80",
        _ => "",
    };
    if !suffix.is_empty() && lower.ends_with(suffix) {
        lower[..lower.len() - suffix.len()].to_string()
    } else {
        lower
    }
}

fn origin_allowed(state: &ServerState, headers: &axum::http::HeaderMap, origin: &str) -> bool {
    if origin == state.relay.config.web_origin {
        return true;
    }
    if state.allowed_origins.iter().any(|item| item == origin) {
        return true;
    }
    let Some((scheme, _rest)) = origin.split_once("://") else {
        return false;
    };
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    !host.is_empty()
        && strip_default_port(scheme, &origin_authority(origin))
            == strip_default_port(scheme, &host)
}

/// Exact-origin CORS for Tauri/dev clients, plus same-origin browser requests.
/// Account cookies are same-origin only; cross-origin callers use Bearer auth.
async fn cors_middleware(
    State(state): State<ServerState>,
    request: Request,
    next: Next,
) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let Some(origin_value) = origin.as_deref() else {
        return next.run(request).await;
    };
    if !origin_allowed(&state, request.headers(), origin_value) {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "request origin is not allowed by this server",
        );
    }
    let preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if preflight {
        let mut response = Response::new(axum::body::Body::empty());
        *response.status_mut() = StatusCode::NO_CONTENT;
        let headers = response.headers_mut();
        if let Ok(value) = HeaderValue::from_str(origin_value) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        }
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, DELETE, PATCH, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("authorization, content-type, x-csrf-token, x-xgrass-client"),
        );
        headers.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
        return response;
    }
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(origin_value) {
        response
            .headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        response
            .headers_mut()
            .insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    response
}

pub fn build_router(state: ServerState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/auth/logout", post(logout))
        .route("/v1/auth/me", get(me))
        .route("/v1/auth/tokens", get(list_pats).post(create_pat))
        .route("/v1/auth/tokens/{id}", delete(delete_pat))
        .route("/v1/admin/stats", get(admin_stats))
        .route(
            "/v1/admin/invites",
            get(admin_list_invites).post(admin_create_invite),
        )
        .route("/v1/admin/invites/{id}", delete(admin_revoke_invite))
        .route("/v1/admin/users", get(admin_list_users))
        .route("/v1/admin/users/{id}", patch(admin_update_user))
        .route("/v1/harness/enroll", post(enroll_harness))
        .route("/v1/harness/login", post(login_harness))
        .route("/v1/harness/sync", post(sync_harness))
        .route("/v1/harness/relay", axum::routing::put(put_harness_relay))
        .route(
            "/v1/harnesses/{id}/relay-policy",
            axum::routing::put(put_harness_relay_policy),
        )
        .route("/v1/harness/notify", post(harness_notify))
        .route(
            "/v1/relay/sessions",
            get(list_relay_sessions).post(create_relay_session),
        )
        .route("/v1/relay/sessions/{id}/renew", post(renew_relay_session))
        .route("/v1/relay/sessions/{id}", delete(end_relay_session))
        .route("/v1/devices", get(list_devices).post(register_device))
        .route(
            "/v1/devices/{id}/notifications",
            get(get_device_notifications).put(put_device_notifications),
        )
        .route("/v1/devices/{id}", delete(delete_device))
        .route("/v1/keys/claim", post(claim_key))
        .route("/v1/keys", get(list_keys))
        .route("/internal/caddy/ask", get(caddy_ask))
        .route("/v1/{*path}", axum::routing::any(unknown_api))
        .route("/api/{*path}", axum::routing::any(unknown_api))
        .merge(crate::relay::control::routes())
        .merge(crate::admin::admin_routes())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            cors_middleware,
        ))
        .fallback(serve_spa)
        .with_state(state);

    api.layer(DefaultBodyLimit::max(4 * 1024 * 1024))
}

fn host_matches_admin(hosts: &[String], host_header: Option<&str>) -> bool {
    let Some(raw) = host_header else {
        return false;
    };
    let host = raw.trim().to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let bare = host.split(':').next().unwrap_or(&host).to_string();
    hosts.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        !entry.is_empty() && (entry == host || entry == bare)
    })
}

async fn serve_spa(State(state): State<ServerState>, request: Request) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let admin = host_matches_admin(&state.admin_hosts, host.as_deref());
    if admin {
        let Some(admin_dir) = state.admin_dir.clone() else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "code": "admin_ui_not_found",
                    "message": "admin/dist is not built; run pnpm --dir admin build"
                })),
            )
                .into_response();
        };
        let index = admin_dir.join("index.html");
        let service = ServeDir::new(&admin_dir).fallback(ServeFile::new(index));
        return match service.oneshot(request).await {
            Ok(response) => html_no_store(response.into_response()),
            Err(error) => error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "static_error",
                &error.to_string(),
            ),
        };
    }
    let Some(ui_dir) = state.ui_dir.clone() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "code": "ui_not_found",
                "message": "ui/dist is not built; run pnpm --dir ui build"
            })),
        )
            .into_response();
    };
    let index = ui_dir.join("index.html");
    let service = ServeDir::new(&ui_dir).fallback(ServeFile::new(index));
    match service.oneshot(request).await {
        Ok(response) => html_no_store(response.into_response()),
        Err(error) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "static_error",
            &error.to_string(),
        ),
    }
}

async fn health() -> Response {
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

async fn unknown_api() -> Response {
    error_response(
        StatusCode::NOT_FOUND,
        "not_found",
        "unknown control-plane API route",
    )
}

fn is_bearer_client_name(value: &str) -> bool {
    value.eq_ignore_ascii_case("desktop")
        || value.eq_ignore_ascii_case("tauri")
        || value.eq_ignore_ascii_case("android")
        || value.eq_ignore_ascii_case("ios")
}

fn wants_desktop_client(body_client: Option<&str>, headers: &axum::http::HeaderMap) -> bool {
    body_client.map(is_bearer_client_name).unwrap_or(false)
        || headers
            .get("x-xgrass-client")
            .and_then(|value| value.to_str().ok())
            .is_some_and(is_bearer_client_name)
}

fn user_json(user: &User) -> Value {
    json!({
        "id": user.id,
        "email": user.email,
        "created_at": user.created_at,
        "role": user.role,
    })
}

#[derive(Debug, Deserialize)]
struct CredentialsRequest {
    email: String,
    password: String,
    #[serde(default)]
    client: Option<String>,
    #[serde(default)]
    client_install: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RegisterRequest {
    email: String,
    password: String,
    #[serde(default)]
    invite_code: Option<String>,
    #[serde(default)]
    client: Option<String>,
    #[serde(default)]
    client_install: Option<String>,
}

fn cookie_install(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|piece| piece.trim().split_once('='))
        .find(|(name, _)| *name == CLIENT_COOKIE)
        .map(|(_, value)| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn provided_client_install(
    headers: &axum::http::HeaderMap,
    body: Option<&str>,
    web: bool,
) -> Option<String> {
    headers
        .get(CLIENT_INSTALL_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            body.map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .or_else(|| if web { cookie_install(headers) } else { None })
}

fn client_kind_of(
    desktop: bool,
    headers: &axum::http::HeaderMap,
    body: Option<&str>,
) -> &'static str {
    if !desktop {
        return "web";
    }
    let header_client = headers
        .get("x-xgrass-client")
        .and_then(|value| value.to_str().ok());
    let is_android = header_client.is_some_and(|value| value.eq_ignore_ascii_case("android"))
        || body.is_some_and(|value| value.eq_ignore_ascii_case("android"));
    if is_android {
        return "android";
    }
    let is_ios = header_client.is_some_and(|value| value.eq_ignore_ascii_case("ios"))
        || body.is_some_and(|value| value.eq_ignore_ascii_case("ios"));
    if is_ios {
        "ios"
    } else {
        "desktop"
    }
}

async fn issue_web_or_desktop_session(
    state: &ServerState,
    headers: &axum::http::HeaderMap,
    user: &User,
    desktop: bool,
    body_client: Option<&str>,
    body_install: Option<&str>,
) -> Response {
    let csrf = if desktop {
        None
    } else {
        Some(random_token("xcs_"))
    };
    let install = provided_client_install(headers, body_install, !desktop);
    let kind = client_kind_of(desktop, headers, body_client);
    let label = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(120).collect::<String>());
    let created = match state
        .store
        .create_login_session(
            &user.id,
            &user.email,
            kind,
            label.as_deref(),
            install.as_deref(),
            csrf.as_deref(),
            SESSION_TTL_SECS,
        )
        .await
    {
        Ok(created) => created,
        Err(LoginSessionError::Unauthorized) => {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "account not found",
            )
        }
        Err(LoginSessionError::Disabled) => {
            return error_response(
                StatusCode::FORBIDDEN,
                "account_disabled",
                "account is disabled",
            )
        }
        Err(LoginSessionError::Banned(code)) => {
            return error_response(StatusCode::FORBIDDEN, code, "access is banned")
        }
        Err(LoginSessionError::Denied(code)) => {
            return error_response(
                StatusCode::FORBIDDEN,
                code,
                "login is not allowed by policy",
            )
        }
        Err(LoginSessionError::InvalidInstallation) => {
            return error_response(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "client installation credential is not valid for this account",
            )
        }
        Err(LoginSessionError::Quota { code, used, limit }) => {
            let kind = if code == "login_client_limit" {
                crate::policy::LimitKind::LoginClients
            } else {
                crate::policy::LimitKind::LoginClients
            };
            return json_no_store_status(
                StatusCode::CONFLICT,
                crate::policy::quota_error_json(kind, used, limit),
            );
        }
        Err(LoginSessionError::Store(error)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    if desktop {
        let mut body = json!({
            "user": user_json(user),
            "token": created.token,
            "session_id": created.session_id,
            "expires_at": created.expires_at,
            "token_kind": "session",
            "client_id": created.client_id,
        });
        if let Some(credential) = &created.client_credential {
            body["client_credential"] = json!(credential);
        }
        return json_no_store(body);
    }
    let mut response = json_no_store(json!({
        "user": user_json(user),
        "session_id": created.session_id,
        "expires_at": created.expires_at,
        "csrf_token": csrf.clone().unwrap_or_default(),
        "client_id": created.client_id,
    }));
    if let Some(credential) = &created.client_credential {
        append_set_cookie(&mut response, &client_cookie_header(state, credential));
    }
    append_set_cookie(
        &mut response,
        &session_cookie_header(state, &created.token, SESSION_TTL_SECS),
    );
    if let Some(csrf) = csrf {
        append_set_cookie(
            &mut response,
            &csrf_cookie_header(state, &csrf, SESSION_TTL_SECS),
        );
    }
    response
}

fn json_no_store_status(status: StatusCode, value: Value) -> Response {
    let mut response = (status, Json(value)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn register(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<RegisterRequest>,
) -> Response {
    let email_key = request.email.trim().to_ascii_lowercase();
    let rate_key = format!("register:{email_key}");
    if !state.rate.allow(&rate_key, 5, Duration::from_secs(60)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many registration attempts; wait a minute and retry",
        );
    }
    let email = match crate::store::normalize_email_public(&request.email) {
        Ok(email) => email,
        Err(error) => return error_response(StatusCode::BAD_REQUEST, "invalid_email", &error),
    };
    if let Err(error) = crate::auth::validate_password(&request.password) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_password", &error);
    }
    let invite_code = request.invite_code.unwrap_or_default();
    if invite_code.trim().is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invite_required",
            "an invite code is required to register",
        );
    }
    let hash = match hash_password(&request.password) {
        Ok(hash) => hash,
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "hash_error", &error)
        }
    };
    let user = match state
        .store
        .register_with_invite(&email, &hash, &invite_code)
        .await
    {
        Ok(user) => user,
        Err(RegisterError::EmailTaken) => {
            return error_response(
                StatusCode::CONFLICT,
                "email_taken",
                "an account with this email already exists",
            )
        }
        Err(RegisterError::InviteRequired) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_required",
                "an invite code is required to register",
            )
        }
        Err(RegisterError::InviteInvalid) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_invalid",
                "invite code is invalid",
            )
        }
        Err(RegisterError::InviteExpired) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_expired",
                "invite code has expired",
            )
        }
        Err(RegisterError::InviteExhausted) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_exhausted",
                "invite code has no remaining uses",
            )
        }
        Err(RegisterError::InviteRevoked) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invite_revoked",
                "invite code has been revoked",
            )
        }
        Err(RegisterError::Store(error)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    let desktop = wants_desktop_client(request.client.as_deref(), &headers);
    if !desktop {
        state.rate.reset(&rate_key);
    }
    let response = issue_web_or_desktop_session(
        &state,
        &headers,
        &user,
        desktop,
        request.client.as_deref(),
        request.client_install.as_deref(),
    )
    .await;
    if !desktop {
        // The installation cookie is only set on a successful login; keep the
        // reset even when quota/bans rejected above.
    }
    response
}

async fn login(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<CredentialsRequest>,
) -> Response {
    let email_key = request.email.trim().to_ascii_lowercase();
    let rate_key = format!("login:{email_key}");
    if !state.rate.allow(&rate_key, 8, Duration::from_secs(300)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many login attempts; wait a few minutes and retry",
        );
    }
    let found = match state.store.find_user_by_email(&request.email).await {
        Ok(found) => found,
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    let Some((user, hash)) = found else {
        // Spend similar work for unknown accounts to reduce timing leakage.
        let _ = verify_password(&request.password, "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        return error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "invalid email or password",
        );
    };
    if !verify_password(&request.password, &hash) {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_credentials",
            "invalid email or password",
        );
    }
    if user.disabled_at.is_some() {
        return error_response(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "account is disabled",
        );
    }
    state.rate.reset(&rate_key);
    let desktop = wants_desktop_client(request.client.as_deref(), &headers);
    issue_web_or_desktop_session(
        &state,
        &headers,
        &user,
        desktop,
        request.client.as_deref(),
        request.client_install.as_deref(),
    )
    .await
}

async fn logout(State(state): State<ServerState>, user: AuthUser) -> Response {
    if let Err(error) = state
        .store
        .revoke_by_id_any_user(&user.session.session_id)
        .await
    {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error);
    }
    state
        .relay
        .access
        .cancel_login_session(&state.store, &user.session.session_id)
        .await;
    let mut response = json_no_store(json!({ "ok": true }));
    for cookie in clear_cookie_headers(&state) {
        append_set_cookie(&mut response, &cookie);
    }
    response
}

async fn me(State(state): State<ServerState>, user: AuthUser) -> Response {
    match state.store.get_user(&user.session.user_id).await {
        Ok(Some(account)) => json_no_store(json!({
            "user": user_json(&account),
            "session": {
                "id": user.session.session_id,
                "kind": user.session.kind,
                "scopes": user.session.scopes,
                "created_at": user.session.created_at,
                "expires_at": user.session.expires_at,
            }
        })),
        Ok(None) => error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "account no longer exists",
        ),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

// --------------------------------------------------------------------- PATs

#[derive(Debug, Deserialize)]
struct CreatePatRequest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scopes: Option<Vec<String>>,
    #[serde(default)]
    expires_in_days: Option<i64>,
}

async fn create_pat(
    State(state): State<ServerState>,
    user: AuthUser,
    Json(request): Json<CreatePatRequest>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "a PAT cannot create another PAT",
        );
    }
    let name = request
        .name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Personal access token")
        .to_string();
    if name.chars().count() > 80 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_name",
            "token name is too long",
        );
    }
    let scopes: Vec<String> = request
        .scopes
        .unwrap_or_else(|| vec!["keys:read".to_string()]);
    if scopes.is_empty() || scopes.iter().any(|scope| scope != "keys:read") {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_scope",
            "supported PAT scope is keys:read (read claimed keys only)",
        );
    }
    let days = request.expires_in_days.unwrap_or(30);
    if !(1..=365).contains(&days) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_expiry",
            "expires_in_days must be between 1 and 365",
        );
    }
    let ttl = days * 24 * 60 * 60;
    let (token, id, expires_at) = match state
        .store
        .create_session(
            &user.session.user_id,
            "pat",
            Some(&name),
            &scopes,
            ttl,
            None,
        )
        .await
    {
        Ok(value) => value,
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    json_no_store(json!({
        "token": token,
        "token_once": true,
        "token_meta": {
            "id": id,
            "name": name,
            "scopes": scopes,
            "created_at": crate::store::now_utc(),
            "expires_at": expires_at,
            "revoked_at": null,
        }
    }))
}

async fn list_pats(State(state): State<ServerState>, user: AuthUser) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "PAT metadata requires a user session",
        );
    }
    match state.store.list_pats(&user.session.user_id).await {
        Ok(tokens) => json_no_store(json!({ "tokens": tokens })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

async fn delete_pat(
    State(state): State<ServerState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "revoking a PAT requires a user session",
        );
    }
    match state.store.revoke_pat(&user.session.user_id, &id).await {
        Ok(_) => json_no_store(json!({ "ok": true })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

// ----------------------------------------------------------------- Harness

#[derive(Debug, Deserialize)]
struct EnrollRequest {
    harness_id: String,
    name: String,
    enroll_code: String,
}

async fn enroll_harness(
    State(state): State<ServerState>,
    Json(request): Json<EnrollRequest>,
) -> Response {
    if !state
        .rate
        .allow("enroll:global", 120, Duration::from_secs(60))
    {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many enrollment attempts",
        );
    }
    match state
        .store
        .enroll_harness(&request.harness_id, &request.name, &request.enroll_code)
        .await
    {
        Ok((harness, device_credential)) => json_no_store(json!({
            "harness_id": harness.id,
            "device_credential": device_credential,
            "protocol_version": 1,
        })),
        Err(EnrollError::InvalidCode) => error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_enroll_code",
            "enrollment code is invalid, expired, or already used",
        ),
        Err(EnrollError::AlreadyEnrolled) => error_response(
            StatusCode::CONFLICT,
            "harness_already_enrolled",
            "this harness id is already bound; an administrator must rebind it locally",
        ),
        Err(EnrollError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

#[derive(Debug, Deserialize)]
struct LoginHarnessRequest {
    harness_id: String,
    name: String,
}

async fn login_harness(
    State(state): State<ServerState>,
    user: AuthUser,
    Json(request): Json<LoginHarnessRequest>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "a read-only PAT cannot enroll a harness",
        );
    }
    let rate_key = format!("harness_login:{}", user.session.user_id);
    if !state.rate.allow(&rate_key, 10, Duration::from_secs(60)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many harness login attempts; wait a minute and retry",
        );
    }
    if state
        .store
        .active_ban("user", &user.session.user_id, "remote")
        .await
        .ok()
        .flatten()
        .is_some()
    {
        return error_response(
            StatusCode::FORBIDDEN,
            "user_banned",
            "account is banned from binding harnesses",
        );
    }
    let policy = match state.store.effective_policy(&user.session.user_id).await {
        Ok(policy) => policy,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "policy lookup failed",
            )
        }
    };
    if policy.source == "denied" || !policy.permissions.allow_bind {
        return error_response(
            StatusCode::FORBIDDEN,
            "remote_denied",
            "binding harnesses is not allowed by account policy",
        );
    }
    match state
        .store
        .login_harness(&user.session.user_id, &request.harness_id, &request.name)
        .await
    {
        Ok((harness, device_credential)) => {
            let _ = crate::relay::store::bump_relay_epoch(&state.store, &harness.id, false).await;
            state.relay.cancel_harness(&harness.id);
            json_no_store(json!({
                "harness_id": harness.id,
                "device_credential": device_credential,
                "protocol_version": 1,
            }))
        }
        Err(LoginHarnessError::InvalidInput(message)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        Err(LoginHarnessError::AlreadyEnrolled) => error_response(
            StatusCode::CONFLICT,
            "harness_already_enrolled",
            "this harness id is already bound to another account or enrolled locally",
        ),
        Err(LoginHarnessError::BoundLimit { used, limit }) => json_no_store_status(
            StatusCode::CONFLICT,
            crate::policy::quota_error_json(crate::policy::LimitKind::BoundHarnesses, used, limit),
        ),
        Err(LoginHarnessError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

#[derive(Debug, Deserialize)]
struct SyncRelayRequest {
    #[serde(default)]
    protocol: Option<String>,
    #[serde(default)]
    local_enabled: bool,
}

#[derive(Debug, Deserialize)]
struct SyncRequest {
    harness_id: String,
    name: String,
    revision: i64,
    #[serde(default)]
    keys: Vec<SyncKeyInput>,
    #[serde(default)]
    relay: Option<SyncRelayRequest>,
}

fn harness_bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

async fn sync_harness(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<SyncRequest>,
) -> Response {
    let started = Instant::now();
    tracing::debug!("harness sync handler entered");
    let response = sync_harness_inner(&state, &headers, request, started).await;
    tracing::debug!(
        response_ms = started.elapsed().as_millis() as u64,
        status = response.status().as_u16(),
        "harness sync response ready"
    );
    response
}

async fn sync_harness_inner(
    state: &ServerState,
    headers: &axum::http::HeaderMap,
    request: SyncRequest,
    started: Instant,
) -> Response {
    let Some(token) = harness_bearer(headers) else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing harness device credential",
        );
    };
    let harness = match state.store.authenticate_harness(&token).await {
        Ok(Some(harness)) => harness,
        Ok(None) => {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid harness device credential",
            )
        }
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    tracing::debug!(
        auth_ms = started.elapsed().as_millis() as u64,
        "harness sync authenticated"
    );
    let (relay_protocol, relay_local_enabled) = match request.relay.as_ref() {
        Some(relay) => (relay.protocol.as_deref(), relay.local_enabled),
        None => (None, false),
    };
    let store_started = Instant::now();
    let store_result = state
        .store
        .sync_harness_with_relay(
            &harness,
            &request.harness_id,
            &request.name,
            request.revision,
            &request.keys,
            relay_protocol,
            relay_local_enabled,
        )
        .await;
    tracing::debug!(
        store_ms = store_started.elapsed().as_millis() as u64,
        ok = store_result.is_ok(),
        "harness sync store finished"
    );
    let outcome = match store_result {
        Ok(outcome) => outcome,
        Err(SyncError::Forbidden) => {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden",
                "device credential does not belong to this harness id",
            )
        }
        Err(SyncError::StaleRevision) => {
            return error_response(
                StatusCode::CONFLICT,
                "stale_revision",
                "snapshot revision is older than the last accepted revision",
            )
        }
        Err(SyncError::RevisionConflict) => {
            return error_response(
                StatusCode::CONFLICT,
                "revision_conflict",
                "same revision with different content",
            )
        }
        Err(SyncError::TombstoneRevive) => {
            return error_response(
                StatusCode::CONFLICT,
                "tombstone_revive",
                "a revoked key id cannot be revived",
            )
        }
        Err(SyncError::TokenConflict) => {
            return error_response(
                StatusCode::CONFLICT,
                "token_conflict",
                "token digest is already assigned to another key",
            )
        }
        Err(SyncError::InvalidInput(message)) => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        Err(SyncError::Store(error)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    if !outcome.idempotent {
        // Key snapshot changes/credential rotation bump the relay epoch: stop
        // current streams so Host must revalidate and reconnect.
        state.relay.cancel_harness(&harness.id);
        state
            .relay
            .access
            .cancel_harness(&state.store, &harness.id)
            .await;
    }
    let record = crate::relay::store::relay_record(&state.store, &harness.id)
        .await
        .ok()
        .flatten();
    let view = crate::relay::store::relay_view(
        &state.relay.config,
        &harness.id,
        record.as_ref(),
        &state.relay,
    );
    json_no_store(json!({
        "accepted_revision": outcome.accepted_revision,
        "relay": view.to_json(),
    }))
}

#[derive(Debug, Deserialize)]
struct PutHarnessRelayRequest {
    enabled: bool,
    #[serde(default)]
    expected_epoch: u64,
}

async fn put_harness_relay(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<PutHarnessRelayRequest>,
) -> Response {
    let Some(token) = harness_bearer(&headers) else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing harness device credential",
        );
    };
    let harness = match state.store.authenticate_harness(&token).await {
        Ok(Some(harness)) => harness,
        Ok(None) => {
            return error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid harness device credential",
            )
        }
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    match crate::relay::store::toggle_relay_intent(
        &state.store,
        &harness.id,
        request.enabled,
        request.expected_epoch,
    )
    .await
    {
        Ok((_record, changed)) => {
            if changed {
                state.relay.cancel_harness(&harness.id);
                state
                    .relay
                    .access
                    .cancel_harness(&state.store, &harness.id)
                    .await;
            }
            let record = crate::relay::store::relay_record(&state.store, &harness.id)
                .await
                .ok()
                .flatten();
            let view = crate::relay::store::relay_view(
                &state.relay.config,
                &harness.id,
                record.as_ref(),
                &state.relay,
            );
            json_no_store(json!({ "relay": view.to_json() }))
        }
        Err(crate::relay::store::RelayToggleError::NotFound) => error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "harness relay authorization does not exist; sync locally-enabled first",
        ),
        Err(crate::relay::store::RelayToggleError::NoOwner) => error_response(
            StatusCode::FORBIDDEN,
            "remote_denied",
            "harness has no bound owner account",
        ),
        Err(crate::relay::store::RelayToggleError::ProtocolUnsupported) => error_response(
            StatusCode::FORBIDDEN,
            "unsupported_protocol",
            "harness protocol is not xgrass_relay_v1",
        ),
        Err(crate::relay::store::RelayToggleError::Conflict(current)) => {
            let extra = json!({ "policy_epoch": current });
            let mut response = error_response(
                StatusCode::CONFLICT,
                "policy_conflict",
                "relay policy epoch changed; sync and retry",
            );
            if let Some(map) = extra.as_object() {
                let mut value = json!({
                    "code": "policy_conflict",
                    "message": "relay policy epoch changed; sync and retry",
                    "policy_epoch": map.get("policy_epoch").cloned().unwrap_or(json!(0)),
                });
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("policy_epoch".into(), json!(current));
                }
                response = json_no_store_status(StatusCode::CONFLICT, value);
            }
            response
        }
        Err(crate::relay::store::RelayToggleError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

#[derive(Debug, Deserialize)]
struct RelayPolicyRequest {
    action: String,
    #[serde(default)]
    expected_epoch: u64,
}

async fn put_harness_relay_policy(
    State(state): State<ServerState>,
    Path(id): Path<String>,
    user: AuthUser,
    Json(request): Json<RelayPolicyRequest>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "an owner interactive session is required to change relay authorisation",
        );
    }
    let revoke = match request.action.as_str() {
        "revoke" => true,
        "approve" => false,
        _ => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_action",
                "action must be revoke or approve",
            )
        }
    };
    match crate::relay::store::set_owner_revoked(
        &state.store,
        &id,
        &user.session.user_id,
        revoke,
        request.expected_epoch,
    )
    .await
    {
        Ok(_record) => {
            state.relay.cancel_harness(&id);
            state.relay.access.cancel_harness(&state.store, &id).await;
            let record = crate::relay::store::relay_record(&state.store, &id)
                .await
                .ok()
                .flatten();
            let view = crate::relay::store::relay_view(
                &state.relay.config,
                &id,
                record.as_ref(),
                &state.relay,
            );
            json_no_store(json!({ "relay": view.to_json() }))
        }
        Err(crate::relay::store::OwnerPolicyError::NotFound) => error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "harness relay record not found",
        ),
        Err(crate::relay::store::OwnerPolicyError::NotOwner) => error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "only the harness owner can change relay authorisation",
        ),
        Err(crate::relay::store::OwnerPolicyError::Conflict(current)) => json_no_store_status(
            StatusCode::CONFLICT,
            json!({
                "code": "policy_conflict",
                "message": "relay policy epoch changed; refresh and retry",
                "policy_epoch": current,
            }),
        ),
        Err(crate::relay::store::OwnerPolicyError::InvalidInput(message)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        Err(crate::relay::store::OwnerPolicyError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

// -------------------------------------------------------- relay access

#[derive(Debug, Deserialize)]
struct CreateRelaySessionRequest {
    harness_id: String,
    key_id: String,
}

fn relay_origin_allowed(state: &ServerState, origin: &str) -> bool {
    origin == state.relay.config.web_origin
        || state.allowed_origins.iter().any(|item| item == origin)
}

fn relay_access_error(err: crate::relay::access::AccessError) -> Response {
    let mut response = (err.status, Json(err.body())).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn require_interactive_session(user: &AuthUser) -> Result<(), Response> {
    if !user.is_web_session() {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "interactive login session required; PATs, device credentials and node keys cannot issue relay access",
        ));
    }
    Ok(())
}

async fn interactive_client_id(
    state: &ServerState,
    user: &AuthUser,
    headers: &axum::http::HeaderMap,
) -> Result<String, Response> {
    require_interactive_session(user)?;
    if let Some(client_id) = user
        .session
        .client_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(client_id.to_string());
    }
    let kind = if user.via_cookie {
        "web"
    } else {
        client_kind_of(true, headers, None)
    };
    let label = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(120).collect::<String>());
    match state
        .store
        .ensure_session_client(
            &user.session.session_id,
            &user.session.user_id,
            kind,
            label.as_deref(),
        )
        .await
    {
        Ok(client_id) => Ok(client_id),
        Err(LoginSessionError::Unauthorized) => Err(error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "login session is no longer valid",
        )),
        Err(LoginSessionError::Quota { code, used, limit }) => Err(json_no_store_status(
            StatusCode::CONFLICT,
            crate::policy::quota_error_json(
                if code == "login_client_limit" {
                    crate::policy::LimitKind::LoginClients
                } else {
                    crate::policy::LimitKind::LoginClients
                },
                used,
                limit,
            ),
        )),
        Err(LoginSessionError::Store(error)) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            &error,
        )),
        Err(_) => Err(error_response(
            StatusCode::FORBIDDEN,
            "remote_denied",
            "could not register a trusted client installation for this login session",
        )),
    }
}

fn relay_request_origin(
    state: &ServerState,
    headers: &axum::http::HeaderMap,
) -> Result<Option<String>, Response> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(origin) = &origin {
        if !relay_origin_allowed(state, origin) {
            return Err(error_response(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "request origin is not allowed for relay access",
            ));
        }
    }
    Ok(origin)
}

async fn create_relay_session(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    user: AuthUser,
    Json(request): Json<CreateRelaySessionRequest>,
) -> Response {
    let client_id = match interactive_client_id(&state, &user, &headers).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let origin = match relay_request_origin(&state, &headers) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let harness_id = request.harness_id.trim();
    let key_id = request.key_id.trim();
    if harness_id.is_empty() || key_id.is_empty() || harness_id.len() > 128 || key_id.len() > 128 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "harness_id and key_id are required",
        );
    }
    let rate_key = format!("relay-session:issue:{}", user.session.user_id);
    if !state.rate.allow(&rate_key, 120, Duration::from_secs(60)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay session attempts",
        );
    }
    match state
        .relay
        .access
        .issue(
            &state.relay,
            &state.store,
            &state.relay.config,
            &user.session.user_id,
            &user.session.session_id,
            Some(&client_id),
            harness_id,
            key_id,
            origin.as_deref(),
        )
        .await
    {
        Ok(created) => json_no_store(json!({
            "id": created.id,
            "harness_id": created.harness_id,
            "key_id": created.key_id,
            "client_id": created.client_id,
            "endpoint": created.endpoint,
            "origin": created.origin,
            "access_token": created.access_token,
            "expires_at": created.expires_at,
            "renew_after": created.renew_after,
            "generation": created.generation,
        })),
        Err(err) => relay_access_error(err),
    }
}

async fn renew_relay_session(
    State(state): State<ServerState>,
    Path(id): Path<String>,
    headers: axum::http::HeaderMap,
    user: AuthUser,
) -> Response {
    let client_id = match interactive_client_id(&state, &user, &headers).await {
        Ok(value) => value,
        Err(response) => return response,
    };
    let origin = match relay_request_origin(&state, &headers) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let rate_key = format!("relay-session:renew:{}", user.session.user_id);
    if !state.rate.allow(&rate_key, 600, Duration::from_secs(60)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay session renewals",
        );
    }
    match state
        .relay
        .access
        .renew(
            &state.relay,
            &state.store,
            &user.session.user_id,
            &user.session.session_id,
            Some(&client_id),
            &id,
            origin.as_deref(),
        )
        .await
    {
        Ok(renewed) => json_no_store(json!({
            "id": renewed.id,
            "access_token": renewed.access_token,
            "expires_at": renewed.expires_at,
            "renew_after": renewed.renew_after,
        })),
        Err(err) => relay_access_error(err),
    }
}

async fn end_relay_session(
    State(state): State<ServerState>,
    Path(id): Path<String>,
    user: AuthUser,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "interactive login session required",
        );
    }
    match state
        .relay
        .access
        .end(&state.store, &user.session.user_id, &id)
        .await
    {
        Ok(_) => json_no_store(json!({ "ok": true })),
        Err(err) => relay_access_error(err),
    }
}

async fn list_relay_sessions(State(state): State<ServerState>, user: AuthUser) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "interactive login session required",
        );
    }
    let sessions: Vec<Value> = state
        .relay
        .access
        .snapshot_active()
        .into_iter()
        .filter(|value| {
            value.get("user_id").and_then(Value::as_str) == Some(user.session.user_id.as_str())
        })
        .collect();
    json_no_store(json!({ "sessions": sessions }))
}

// ----------------------------------------------------------------- devices

const MAX_DEVICE_BODY_BYTES: usize = 8 * 1024;
const MAX_NOTIFY_BODY_BYTES: usize = 2 * 1024;
const MAX_NOTIFY_EVENT_ID_LEN: usize = 128;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceRegisterRequest {
    pub platform: String,
    pub device_id: String,
    pub push_provider: String,
    #[serde(default)]
    pub push_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceResponse {
    pub device: DeviceInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceListResponse {
    pub devices: Vec<DeviceInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceDeleteResponse {
    pub ok: bool,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceNotificationsResponse {
    pub preferences: crate::store::NotificationPrefs,
}

fn validate_device_row_id(id: &str) -> Result<(), Response> {
    if id.is_empty() || id.len() > 128 || id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "invalid device id",
        ));
    }
    Ok(())
}

async fn get_device_notifications(
    State(state): State<ServerState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "device notifications require a user session",
        );
    }
    if let Err(response) = validate_device_row_id(&id) {
        return response;
    }
    match state
        .store
        .device_notification_prefs(&user.session.user_id, &id)
        .await
    {
        Ok(Some(preferences)) => json_no_store(json!(DeviceNotificationsResponse { preferences })),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "not_found", "device not found"),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

async fn put_device_notifications(
    State(state): State<ServerState>,
    user: AuthUser,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "device notifications require a user session",
        );
    }
    if let Err(response) = validate_device_row_id(&id) {
        return response;
    }
    let preferences: crate::store::NotificationPrefs =
        match parse_strict_body(&body, MAX_DEVICE_BODY_BYTES) {
            Ok(preferences) => preferences,
            Err(response) => return response,
        };
    match state
        .store
        .set_device_notification_prefs(&user.session.user_id, &id, &preferences)
        .await
    {
        Ok(true) => json_no_store(json!(DeviceNotificationsResponse { preferences })),
        Ok(false) => error_response(StatusCode::NOT_FOUND, "not_found", "device not found"),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

/// Parse a JSON request body strictly with a small explicit size cap. Unknown
/// fields are rejected by `#[serde(deny_unknown_fields)]` on the request type.
fn parse_strict_body<T: DeserializeOwned>(body: &[u8], max_bytes: usize) -> Result<T, Response> {
    if body.len() > max_bytes {
        return Err(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "request body is too large",
        ));
    }
    serde_json::from_slice(body).map_err(|_| {
        error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "request body must be a valid JSON object with only the documented fields",
        )
    })
}

pub fn validate_device_request(request: &DeviceRegisterRequest) -> Result<(), String> {
    crate::store::validate_device_fields(
        &request.platform,
        &request.device_id,
        &request.push_provider,
        request.push_token.as_deref(),
    )
}

async fn register_device(
    State(state): State<ServerState>,
    user: AuthUser,
    body: axum::body::Bytes,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "device registration requires a user session",
        );
    }
    let request: DeviceRegisterRequest = match parse_strict_body(&body, MAX_DEVICE_BODY_BYTES) {
        Ok(request) => request,
        Err(response) => return response,
    };
    if let Err(error) = validate_device_request(&request) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_input", &error);
    }
    match state
        .store
        .upsert_device(
            &user.session.user_id,
            &request.platform,
            &request.device_id,
            &request.push_provider,
            request.push_token.as_deref(),
        )
        .await
    {
        Ok(device) => json_no_store(json!(DeviceResponse { device })),
        Err(DeviceError::InvalidInput(error)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &error)
        }
        Err(DeviceError::Conflict) => error_response(
            StatusCode::CONFLICT,
            "device_conflict",
            "this device id is already registered to another account",
        ),
        Err(DeviceError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

async fn list_devices(State(state): State<ServerState>, user: AuthUser) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "device listing requires a user session",
        );
    }
    match state.store.list_devices(&user.session.user_id).await {
        Ok(devices) => json_no_store(json!(DeviceListResponse { devices })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

async fn delete_device(
    State(state): State<ServerState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "device removal requires a user session",
        );
    }
    if id.is_empty() || id.len() > 128 || id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "invalid device id",
        );
    }
    match state.store.delete_device(&user.session.user_id, &id).await {
        Ok(deleted) => json_no_store(json!(DeviceDeleteResponse { ok: true, deleted })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

// ------------------------------------------------------- harness notify

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NotifyRequest {
    pub kind: String,
    pub harness_id: String,
    pub event_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NotifyResponse {
    pub ok: bool,
    pub accepted: bool,
    pub duplicate: bool,
    pub recipients: usize,
    pub pushed: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyRequestError {
    Forbidden,
    InvalidInput(String),
}

/// Validate the closed notification envelope. The authenticated device
/// credential determines the harness; the body id must match exactly.
pub fn validate_notify_request(
    request: &NotifyRequest,
    authenticated_harness_id: &str,
) -> Result<NotifyKind, NotifyRequestError> {
    if request.harness_id != authenticated_harness_id {
        return Err(NotifyRequestError::Forbidden);
    }
    let kind = NotifyKind::parse(&request.kind).ok_or_else(|| {
        NotifyRequestError::InvalidInput(
            "kind must be chat_done, schedule_reminder, or approval_ask".into(),
        )
    })?;
    if request.event_id.is_empty()
        || request.event_id.len() > MAX_NOTIFY_EVENT_ID_LEN
        || !request
            .event_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        return Err(NotifyRequestError::InvalidInput("invalid event_id".into()));
    }
    Ok(kind)
}

async fn authenticate_harness_device(
    state: &ServerState,
    headers: &axum::http::HeaderMap,
) -> Result<HarnessRecord, Response> {
    let Some(token) = harness_bearer(headers) else {
        return Err(error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing harness device credential",
        ));
    };
    match state.store.authenticate_harness(&token).await {
        Ok(Some(harness)) => Ok(harness),
        Ok(None) => Err(error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "invalid harness device credential",
        )),
        Err(error) => Err(error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            &error,
        )),
    }
}

async fn deliver_harness_notify(
    state: &ServerState,
    harness_id: &str,
    kind: NotifyKind,
    event_id: &str,
) -> Result<NotifyResponse, String> {
    let recipients = state.store.harness_notify_recipients(harness_id).await?;
    let first_delivery = state
        .store
        .record_harness_notify(harness_id, kind.as_str(), event_id)
        .await?;
    if !first_delivery {
        return Ok(NotifyResponse {
            ok: true,
            accepted: false,
            duplicate: true,
            recipients: 0,
            pushed: 0,
            failed: 0,
        });
    }
    // Device-scoped switches are applied before any provider call; disabled
    // kinds neither count as recipients nor touch the network.
    let recipients: Vec<_> = recipients
        .into_iter()
        .filter(|recipient| recipient.prefs.allows(kind))
        .collect();
    let fanout_input: Vec<FanoutRecipient> = recipients
        .iter()
        .map(|recipient| FanoutRecipient {
            device_id: recipient.id.clone(),
            platform: recipient.platform.clone(),
            provider: recipient.provider.clone(),
            token: recipient.token.clone(),
        })
        .collect();
    let outcome = fanout_push(
        state.push.as_ref(),
        &fanout_input,
        kind,
        harness_id,
        event_id,
        PUSH_SEND_TIMEOUT,
    )
    .await;
    for invalid_id in &outcome.invalid_device_ids {
        if let Some(recipient) = recipients.iter().find(|item| &item.id == invalid_id) {
            if let Some(ciphertext) = recipient.token_ciphertext.as_deref() {
                if let Err(error) = state
                    .store
                    .remove_invalid_device_token(invalid_id, ciphertext)
                    .await
                {
                    tracing::warn!("remove invalid device token failed: {error}");
                }
            }
        }
    }
    Ok(NotifyResponse {
        ok: true,
        accepted: true,
        duplicate: false,
        recipients: outcome.recipients,
        pushed: outcome.pushed,
        failed: outcome.failed,
    })
}

async fn harness_notify(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let harness = match authenticate_harness_device(&state, &headers).await {
        Ok(harness) => harness,
        Err(response) => return response,
    };
    let request: NotifyRequest = match parse_strict_body(&body, MAX_NOTIFY_BODY_BYTES) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let kind = match validate_notify_request(&request, &harness.id) {
        Ok(kind) => kind,
        Err(NotifyRequestError::Forbidden) => {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden",
                "device credential does not belong to this harness id",
            )
        }
        Err(NotifyRequestError::InvalidInput(message)) => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
    };
    match deliver_harness_notify(&state, &harness.id, kind, &request.event_id).await {
        Ok(response) => json_no_store(json!(response)),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

// -------------------------------------------------------------------- keys

#[derive(Debug, Deserialize)]
struct ClaimRequest {
    api_key: String,
}

async fn claim_key(
    State(state): State<ServerState>,
    user: AuthUser,
    Json(request): Json<ClaimRequest>,
) -> Response {
    if !user.is_web_session() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "a read-only PAT cannot claim keys",
        );
    }
    let rate_key = format!("claim:{}", user.session.user_id);
    if !state.rate.allow(&rate_key, 60, Duration::from_secs(60)) {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many claim attempts; wait a minute and retry",
        );
    }
    let api_key = request.api_key.trim();
    if api_key.is_empty() || api_key.len() > 512 {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "api_key is required",
        );
    }
    match state.store.claim_key(&user.session.user_id, api_key).await {
        Ok(mut key) => {
            crate::relay::store::overlay_claimed_key(&state, &mut key);
            json_no_store(json!({ "key": key }))
        }
        Err(ClaimError::NotFound) => error_response(
            StatusCode::NOT_FOUND,
            "key_not_found",
            "no active node key matches this API key",
        ),
        Err(ClaimError::Conflict) => error_response(
            StatusCode::CONFLICT,
            "claim_conflict",
            "this API key is already claimed",
        ),
        Err(ClaimError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

async fn list_keys(State(state): State<ServerState>, user: AuthUser) -> Response {
    if !user.can_read_keys() {
        return error_response(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "this credential cannot read claimed keys",
        );
    }
    match state.store.list_user_keys(&user.session.user_id).await {
        Ok(mut keys) => {
            for key in keys.iter_mut() {
                crate::relay::store::overlay_claimed_key(&state, key);
            }
            json_no_store(json!({ "keys": keys }))
        }
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

// ------------------------------------------------------------------ admin

async fn admin_stats(State(state): State<ServerState>, _admin: AdminUser) -> Response {
    match state.store.admin_stats().await {
        Ok(stats) => json_no_store(json!(stats)),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

async fn admin_list_invites(State(state): State<ServerState>, _admin: AdminUser) -> Response {
    match state.store.list_invites().await {
        Ok(invites) => json_no_store(json!({ "invites": invites })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

#[derive(Debug, Deserialize)]
struct CreateInviteRequest {
    #[serde(default)]
    max_uses: Option<i64>,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

async fn admin_create_invite(
    State(state): State<ServerState>,
    admin: AdminUser,
    Json(request): Json<CreateInviteRequest>,
) -> Response {
    let max_uses = request.max_uses.unwrap_or(1);
    if !(1..=1000).contains(&max_uses) {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_max_uses",
            "max_uses must be between 1 and 1000",
        );
    }
    let expires_at = match request.expires_at.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => match chrono::DateTime::parse_from_rfc3339(raw) {
            Ok(parsed) => Some(
                parsed
                    .with_timezone(&chrono::Utc)
                    .format("%Y-%m-%dT%H:%M:%SZ")
                    .to_string(),
            ),
            Err(_) => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_expiry",
                    "expires_at must be an RFC 3339 timestamp",
                )
            }
        },
    };
    let note = request
        .note
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(note) = note {
        if note.chars().count() > 200 {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_note",
                "note must be at most 200 characters",
            );
        }
    }
    match state
        .store
        .create_invite(
            Some(&admin.0.session.user_id),
            max_uses,
            expires_at.as_deref(),
            note,
        )
        .await
    {
        Ok(invite) => json_no_store(json!({ "invite": invite })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

async fn admin_revoke_invite(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Response {
    match state.store.revoke_invite(&id).await {
        Ok(true) => json_no_store(json!({ "ok": true })),
        Ok(false) => error_response(
            StatusCode::NOT_FOUND,
            "invite_not_found",
            "invite code not found",
        ),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

#[derive(Debug, Deserialize)]
struct AdminUsersQuery {
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    page: Option<i64>,
    #[serde(default)]
    page_size: Option<i64>,
    #[serde(default)]
    status: Option<String>,
}

async fn admin_list_users(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<AdminUsersQuery>,
) -> Response {
    let search = query.search.unwrap_or_default();
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(20).clamp(1, 100);
    let status = query.status.as_deref();
    match state
        .store
        .list_admin_users(&search, page, page_size, status)
        .await
    {
        Ok((users, total)) => json_no_store(json!({ "users": users, "total": total })),
        Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error),
    }
}

#[derive(Debug, Deserialize)]
struct UpdateAdminUserRequest {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    disabled: Option<bool>,
}

async fn admin_update_user(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<UpdateAdminUserRequest>,
) -> Response {
    if request.role.is_none() && request.disabled.is_none() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "provide role and/or disabled",
        );
    }
    if let Some(role) = request.role.as_deref() {
        if role != "user" && role != "admin" {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_role",
                "role must be user or admin",
            );
        }
    }
    if admin.0.session.user_id == id
        && (request.disabled == Some(true) || request.role.as_deref() == Some("user"))
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "cannot_modify_self",
            "you cannot disable or demote your own admin account",
        );
    }
    match state
        .store
        .update_admin_user(&id, request.role.as_deref(), request.disabled)
        .await
    {
        Ok(user) => json_no_store(json!({ "user": user })),
        Err(AdminUserError::NotFound) => {
            error_response(StatusCode::NOT_FOUND, "user_not_found", "user not found")
        }
        Err(AdminUserError::InvalidRole) => error_response(
            StatusCode::BAD_REQUEST,
            "invalid_role",
            "role must be user or admin",
        ),
        Err(AdminUserError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

#[derive(Debug, Deserialize)]
struct CaddyAskQuery {
    #[serde(default)]
    domain: Option<String>,
}

async fn caddy_ask(
    State(state): State<ServerState>,
    Query(query): Query<CaddyAskQuery>,
) -> Response {
    if !state
        .rate
        .allow("relay-caddy-ask:global", 300, Duration::from_secs(60))
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }
    let Some(domain) = query.domain.as_deref().map(str::trim) else {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    };
    if domain.is_empty() || domain.len() > 253 || domain.ends_with('.') {
        return (
            StatusCode::BAD_REQUEST,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }
    if !state.rate.allow(
        &format!("relay-caddy-ask:{domain}"),
        30,
        Duration::from_secs(60),
    ) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }
    // Only the single shared node host is approved for certificate issuance
    // (whenever relay is enabled). Per-node routing and authorisation are
    // enforced on every request by the private ingress.
    let expected_host = state.relay.config.node_domain_suffix.trim_matches('.');
    if domain.eq_ignore_ascii_case(expected_host) && state.relay.is_enabled() {
        (StatusCode::OK, [(header::CACHE_CONTROL, "no-store")]).into_response()
    } else {
        (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response()
    }
}

// Keep axum Method import used if handlers grow method-specific behavior.
#[allow(dead_code)]
fn _method_placeholder() -> Method {
    Method::GET
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;

    fn header_map(name: &'static str, value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(name, HeaderValue::from_static(value));
        headers
    }

    #[test]
    fn android_and_ios_body_or_header_request_bearer_session_like_desktop() {
        let empty = HeaderMap::new();
        assert!(wants_desktop_client(Some("android"), &empty));
        assert!(wants_desktop_client(Some("ANDROID"), &empty));
        assert!(wants_desktop_client(Some("ios"), &empty));
        assert!(wants_desktop_client(Some("IOS"), &empty));
        assert!(!wants_desktop_client(None, &empty));
        assert!(wants_desktop_client(
            None,
            &header_map("x-xgrass-client", "android")
        ));
        assert!(wants_desktop_client(
            None,
            &header_map("x-xgrass-client", "ios")
        ));
        assert_eq!(
            client_kind_of(true, &empty, Some("ios")),
            "ios",
            "iOS login must not be labelled Android"
        );
        assert_eq!(client_kind_of(true, &empty, Some("ANDROID")), "android");
        assert_eq!(
            client_kind_of(true, &header_map("x-xgrass-client", "ios"), None),
            "ios"
        );
        assert_eq!(client_kind_of(true, &empty, Some("desktop")), "desktop");
        assert!(wants_desktop_client(
            Some("desktop"),
            &header_map("x-xgrass-client", "tauri")
        ));
        assert!(!wants_desktop_client(
            Some("web"),
            &header_map("x-xgrass-client", "web")
        ));
    }

    #[test]
    fn device_registration_validation_and_strict_fields() {
        let valid_fcm = r#"{"platform":"android","device_id":"android-123","push_provider":"fcm","push_token":"fcm-token-abc"}"#;
        let request: DeviceRegisterRequest =
            parse_strict_body(valid_fcm.as_bytes(), MAX_DEVICE_BODY_BYTES)
                .unwrap_or_else(|_| panic!("valid fcm request rejected"));
        assert!(validate_device_request(&request).is_ok());

        let valid_none =
            r#"{"platform":"android","device_id":"android-123","push_provider":"none"}"#;
        let request: DeviceRegisterRequest =
            parse_strict_body(valid_none.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(validate_device_request(&request).is_ok());

        let valid_ios = r#"{"platform":"ios","device_id":"ios-123","push_provider":"fcm","push_token":"apns-token-abc"}"#;
        let request: DeviceRegisterRequest =
            parse_strict_body(valid_ios.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(validate_device_request(&request).is_ok());
        let valid_ios_none = r#"{"platform":"ios","device_id":"ios-123","push_provider":"none"}"#;
        let request: DeviceRegisterRequest =
            parse_strict_body(valid_ios_none.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(validate_device_request(&request).is_ok());

        // Unknown fields, including arbitrary content, are rejected.
        for body in [
            r#"{"platform":"android","device_id":"d","push_provider":"none","extra":1}"#,
            r#"{"platform":"windows","device_id":"d","push_provider":"none"}"#,
            r#"{"platform":"ios","device_id":"d","push_provider":"apns"}"#,
            r#"{"platform":"android","device_id":"","push_provider":"none"}"#,
            r#"{"platform":"android","device_id":"has space","push_provider":"none"}"#,
            r#"{"platform":"android","device_id":"d","push_provider":"fcm"}"#,
            r#"{"platform":"android","device_id":"d","push_provider":"fcm","push_token":""}"#,
            r#"{"platform":"android","device_id":"d","push_provider":"none","push_token":"token"}"#,
            r#"{"platform":"android","device_id":"d","push_provider":"apns"}"#,
        ] {
            match parse_strict_body::<DeviceRegisterRequest>(body.as_bytes(), MAX_DEVICE_BODY_BYTES)
            {
                Ok(request) => assert!(
                    validate_device_request(&request).is_err(),
                    "expected validation failure for {body}"
                ),
                Err(_) => {}
            }
        }
        let too_long_id = format!(
            r#"{{"platform":"android","device_id":"{}","push_provider":"none"}}"#,
            "a".repeat(129)
        );
        let request: DeviceRegisterRequest =
            parse_strict_body(too_long_id.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(validate_device_request(&request).is_err());
        let too_long_token = format!(
            r#"{{"platform":"android","device_id":"d","push_provider":"fcm","push_token":"{}"}}"#,
            "t".repeat(4097)
        );
        let request: DeviceRegisterRequest =
            parse_strict_body(too_long_token.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(validate_device_request(&request).is_err());
        // Oversized body is rejected before parsing.
        let huge = vec![b'a'; MAX_DEVICE_BODY_BYTES + 1];
        assert!(parse_strict_body::<DeviceRegisterRequest>(&huge, MAX_DEVICE_BODY_BYTES).is_err());
    }

    #[test]
    fn device_metadata_serialization_never_contains_push_token() {
        let info = DeviceInfo {
            id: "dev_123".into(),
            platform: "android".into(),
            device_id: "android-123".into(),
            push_provider: "fcm".into(),
            last_seen: "2026-01-01T00:00:00Z".into(),
        };
        let text = serde_json::to_string(&DeviceResponse {
            device: info.clone(),
        })
        .unwrap();
        assert!(!text.contains("push_token"));
        assert!(!text.contains("token_ciphertext"));
        let list = serde_json::to_string(&DeviceListResponse {
            devices: vec![info],
        })
        .unwrap();
        assert!(!list.contains("push_token"));
        let delete = serde_json::to_value(DeviceDeleteResponse {
            ok: true,
            deleted: false,
        })
        .unwrap();
        assert_eq!(delete, json!({"ok": true, "deleted": false}));
    }

    #[test]
    fn notify_request_validation_rejects_mismatch_unknown_fields_and_bad_values() {
        let request = NotifyRequest {
            kind: "chat_done".into(),
            harness_id: "h_node_1".into(),
            event_id: "event-123".into(),
        };
        assert_eq!(
            validate_notify_request(&request, "h_node_1"),
            Ok(NotifyKind::ChatDone)
        );
        assert_eq!(
            validate_notify_request(&request, "h_other"),
            Err(NotifyRequestError::Forbidden)
        );
        for kind in ["schedule_reminder", "approval_ask"] {
            let request = NotifyRequest {
                kind: kind.into(),
                ..request.clone()
            };
            assert!(validate_notify_request(&request, "h_node_1").is_ok());
        }
        for kind in ["chat", "done", "", "CHAT_DONE"] {
            let request = NotifyRequest {
                kind: kind.into(),
                ..request.clone()
            };
            assert!(matches!(
                validate_notify_request(&request, "h_node_1"),
                Err(NotifyRequestError::InvalidInput(_))
            ));
        }
        for event_id in ["", "has space", "bad/slash", &"a".repeat(129)] {
            let request = NotifyRequest {
                event_id: event_id.into(),
                ..request.clone()
            };
            assert!(matches!(
                validate_notify_request(&request, "h_node_1"),
                Err(NotifyRequestError::InvalidInput(_))
            ));
        }
        // Unknown fields such as chat content are rejected by the parser.
        let with_text =
            r#"{"kind":"chat_done","harness_id":"h_node_1","event_id":"e1","text":"secret"}"#;
        assert!(
            parse_strict_body::<NotifyRequest>(with_text.as_bytes(), MAX_NOTIFY_BODY_BYTES)
                .is_err()
        );
        let with_title =
            r#"{"kind":"approval_ask","harness_id":"h_node_1","event_id":"e1","title":"rm"}"#;
        assert!(
            parse_strict_body::<NotifyRequest>(with_title.as_bytes(), MAX_NOTIFY_BODY_BYTES)
                .is_err()
        );
        let bad_shape = r#"["chat_done"]"#;
        assert!(
            parse_strict_body::<NotifyRequest>(bad_shape.as_bytes(), MAX_NOTIFY_BODY_BYTES)
                .is_err()
        );
        let missing = r#"{"kind":"chat_done","harness_id":"h_node_1"}"#;
        assert!(
            parse_strict_body::<NotifyRequest>(missing.as_bytes(), MAX_NOTIFY_BODY_BYTES).is_err()
        );
        let too_large = vec![b' '; MAX_NOTIFY_BODY_BYTES + 1];
        assert!(parse_strict_body::<NotifyRequest>(&too_large, MAX_NOTIFY_BODY_BYTES).is_err());
    }

    #[test]
    fn device_notification_preferences_default_enable_all_and_delivery_filters_by_kind() {
        use crate::push::NotifyKind;
        use crate::store::NotificationPrefs;
        let legacy = NotificationPrefs::parse_stored(None);
        assert_eq!(legacy, NotificationPrefs::default());
        assert!(legacy.chat_done && legacy.schedule_reminder && legacy.approval_ask);
        for kind in [
            NotifyKind::ChatDone,
            NotifyKind::ScheduleReminder,
            NotifyKind::ApprovalAsk,
        ] {
            assert!(legacy.allows(kind));
        }
        // Garbage or partial stored JSON keeps legacy all-enabled behaviour.
        assert_eq!(
            NotificationPrefs::parse_stored(Some("not-json")),
            NotificationPrefs::default()
        );
        assert_eq!(
            NotificationPrefs::parse_stored(Some(r#"{"chat_done":false}"#)),
            NotificationPrefs::default()
        );

        let request = r#"{"chat_done":false,"schedule_reminder":true,"approval_ask":false}"#;
        let prefs: NotificationPrefs =
            parse_strict_body(request.as_bytes(), MAX_DEVICE_BODY_BYTES).unwrap();
        assert!(!prefs.allows(NotifyKind::ChatDone));
        assert!(prefs.allows(NotifyKind::ScheduleReminder));
        assert!(!prefs.allows(NotifyKind::ApprovalAsk));
        let stored = prefs.encode_stored();
        assert_eq!(NotificationPrefs::parse_stored(Some(&stored)), prefs);
        let response =
            serde_json::to_value(DeviceNotificationsResponse { preferences: prefs }).unwrap();
        assert_eq!(
            response,
            json!({"preferences":{"chat_done":false,"schedule_reminder":true,"approval_ask":false}})
        );

        // Strict body: missing or unknown fields are rejected.
        for bad in [
            r#"{"chat_done":true,"schedule_reminder":true}"#,
            r#"{"chat_done":true,"schedule_reminder":true,"approval_ask":true,"extra":1}"#,
            r#"{"chat_done":"yes","schedule_reminder":true,"approval_ask":true}"#,
        ] {
            assert!(
                parse_strict_body::<NotificationPrefs>(bad.as_bytes(), MAX_DEVICE_BODY_BYTES)
                    .is_err(),
                "expected rejection for {bad}"
            );
        }
    }

    #[test]
    fn html_spa_responses_are_not_stored() {
        let response = Response::builder()
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = html_no_store(response);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
    }

    #[test]
    fn hashed_js_assets_keep_existing_cache_headers() {
        let response = Response::builder()
            .header(header::CONTENT_TYPE, "text/javascript")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = html_no_store(response);
        assert!(response.headers().get(header::CACHE_CONTROL).is_none());
    }

    fn cors_test_state() -> ServerState {
        let mut relay_config = crate::relay::RelayConfig::from_env();
        relay_config.web_origin = "https://chat.example.com".to_string();
        let mut state = ServerState::with_relay(
            std::sync::Arc::new(crate::store::ServerStore::test_lazy_store()),
            None,
            relay_config,
        );
        state.allowed_origins = std::sync::Arc::new(crate::auth::allowed_origins_from_env());
        state
    }

    #[tokio::test]
    async fn health_cors_allows_configured_origins_and_rejects_unknown_origins() {
        let app = build_router(cors_test_state());
        for origin in [
            "http://127.0.0.1:1420",
            "http://tauri.localhost",
            "https://chat.example.com",
        ] {
            let response = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .uri("/health")
                        .header(header::HOST, "chat-server.example.com")
                        .header(header::ORIGIN, origin)
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{origin}");
            assert_eq!(
                response
                    .headers()
                    .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                    .and_then(|value| value.to_str().ok()),
                Some(origin)
            );
            assert_eq!(
                response
                    .headers()
                    .get(header::VARY)
                    .and_then(|value| value.to_str().ok()),
                Some("Origin")
            );
        }

        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/health")
                    .header(header::HOST, "chat-server.example.com")
                    .header(header::ORIGIN, "https://evil.example")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
    }
}
