//! `/v1/*` control-plane HTTP API and static SPA hosting.

use std::time::Duration;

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
    append_set_cookie, clear_cookie_headers, csrf_cookie_header, error_response, hash_password,
    session_cookie_header, verify_password, AdminUser, AuthUser, ServerState,
};
use crate::frp::{handle_frp_plugin, is_valid_dns_label, FrpIssued};
use crate::push::{fanout_push, FanoutRecipient, NotifyKind, PUSH_SEND_TIMEOUT};
use crate::store::{
    random_token, AdminUserError, ClaimError, DeviceError, DeviceInfo, EnrollError, FrpSyncState,
    HarnessRecord, LoginHarnessError, RegisterError, SyncError, SyncKeyInput, User,
    SESSION_TTL_SECS,
};

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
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
        .route("/v1/harness/frp/refresh", post(refresh_harness_frp))
        .route("/v1/harness/notify", post(harness_notify))
        .route("/v1/devices", get(list_devices).post(register_device))
        .route("/v1/devices/{id}", delete(delete_device))
        .route("/v1/keys/claim", post(claim_key))
        .route("/v1/keys", get(list_keys))
        .route("/internal/frp-plugin", post(frp_plugin))
        .route("/internal/caddy/ask", get(caddy_ask))
        .route(
            "/internal/edge/authorize",
            axum::routing::any(edge_authorize),
        )
        .route("/v1/{*path}", axum::routing::any(unknown_api))
        .route("/api/{*path}", axum::routing::any(unknown_api))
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
            Ok(response) => response.into_response(),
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
        Ok(response) => response.into_response(),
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
}

#[derive(Debug, Deserialize)]
struct RegisterRequest {
    email: String,
    password: String,
    #[serde(default)]
    invite_code: Option<String>,
    #[serde(default)]
    client: Option<String>,
}

async fn issue_web_or_desktop_session(state: &ServerState, user: &User, desktop: bool) -> Response {
    let csrf = if desktop {
        None
    } else {
        Some(random_token("xcs_"))
    };
    let (token, session_id, expires_at) = match state
        .store
        .create_session(
            &user.id,
            "session",
            None,
            &[],
            SESSION_TTL_SECS,
            csrf.as_deref(),
        )
        .await
    {
        Ok(value) => value,
        Err(error) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    };
    if desktop {
        return json_no_store(json!({
            "user": user_json(user),
            "token": token,
            "session_id": session_id,
            "expires_at": expires_at,
            "token_kind": "session",
        }));
    }
    let mut response = json_no_store(json!({
        "user": user_json(user),
        "session_id": session_id,
        "expires_at": expires_at,
        "csrf_token": csrf.clone().unwrap_or_default(),
    }));
    append_set_cookie(
        &mut response,
        &session_cookie_header(state, &token, SESSION_TTL_SECS),
    );
    if let Some(csrf) = csrf {
        append_set_cookie(
            &mut response,
            &csrf_cookie_header(state, &csrf, SESSION_TTL_SECS),
        );
    }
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
    issue_web_or_desktop_session(&state, &user, desktop).await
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
    issue_web_or_desktop_session(&state, &user, desktop).await
}

async fn logout(State(state): State<ServerState>, user: AuthUser) -> Response {
    if let Err(error) = state
        .store
        .revoke_by_id_any_user(&user.session.session_id)
        .await
    {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error);
    }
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
    match state
        .store
        .login_harness(&user.session.user_id, &request.harness_id, &request.name)
        .await
    {
        Ok((harness, device_credential)) => json_no_store(json!({
            "harness_id": harness.id,
            "device_credential": device_credential,
            "protocol_version": 1,
        })),
        Err(LoginHarnessError::InvalidInput(message)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        Err(LoginHarnessError::AlreadyEnrolled) => error_response(
            StatusCode::CONFLICT,
            "harness_already_enrolled",
            "this harness id is already bound to another account or enrolled locally",
        ),
        Err(LoginHarnessError::Store(error)) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
        }
    }
}

#[derive(Debug, Deserialize)]
struct SyncFrpRequest {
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
    frp: Option<SyncFrpRequest>,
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
    let frp_state = match request.frp.as_ref() {
        Some(frp) => FrpSyncState {
            protocol: frp.protocol.clone(),
            local_enabled: frp.local_enabled,
        },
        None => FrpSyncState::default(),
    };
    let outcome = match state
        .store
        .sync_harness_with_frp(
            &harness,
            &request.harness_id,
            &request.name,
            request.revision,
            &request.keys,
            &frp_state,
        )
        .await
    {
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
    let frp: Option<FrpIssued> = match state.store.issue_frp(&harness.id, &state.frp).await {
        Ok(issued) => issued,
        Err(error) => {
            tracing::warn!("issue FRP config for {}: {error}", harness.id);
            None
        }
    };
    json_no_store(json!({
        "accepted_revision": outcome.accepted_revision,
        "frp": frp,
    }))
}

#[derive(Debug, Deserialize)]
struct RefreshFrpRequest {
    #[serde(default)]
    harness_id: Option<String>,
}

async fn refresh_harness_frp(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<RefreshFrpRequest>,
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
    if request
        .harness_id
        .as_deref()
        .is_some_and(|id| id.trim() != harness.id)
    {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "device credential does not belong to this harness id",
        );
    }
    let frp: Option<FrpIssued> = match state.store.issue_frp(&harness.id, &state.frp).await {
        Ok(issued) => issued,
        Err(error) => {
            tracing::warn!("refresh FRP config for {}: {error}", harness.id);
            None
        }
    };
    let status = match state
        .store
        .frp_status_for_harness(&harness.id, &state.frp)
        .await
    {
        Ok(status) => status.unwrap_or_else(|| "disabled".to_string()),
        Err(_) => "offline".to_string(),
    };
    json_no_store(json!({
        "frp": frp,
        "ready": status == "ready",
        "status": status,
    }))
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
    let fanout_input: Vec<FanoutRecipient> = recipients
        .iter()
        .map(|recipient| FanoutRecipient {
            device_id: recipient.id.clone(),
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
        Ok(key) => json_no_store(json!({ "key": key })),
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
        Ok(keys) => json_no_store(json!({ "keys": keys })),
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

async fn frp_plugin(State(state): State<ServerState>, body: axum::body::Bytes) -> Response {
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return json_no_store(json!({
                "reject": true,
                "reject_reason": "malformed plugin request",
                "unchange": true,
            }))
        }
    };
    let response = handle_frp_plugin(&state.store, &state.frp, &request).await;
    if response.get("reject").and_then(Value::as_bool) == Some(false)
        && request.get("op").and_then(Value::as_str) == Some("NewProxy")
    {
        // NewProxy only triggers a readiness check; it never marks ready.
        state.frp_probe_wake.notify_one();
    }
    json_no_store(response)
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
        .allow("frp-caddy-ask:global", 300, Duration::from_secs(60))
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
        &format!("frp-caddy-ask:{domain}"),
        30,
        Duration::from_secs(60),
    ) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }
    match state.store.frp_cert_allowed(domain, &state.frp).await {
        Ok(Some(_)) => (StatusCode::OK, [(header::CACHE_CONTROL, "no-store")]).into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response(),
    }
}

fn edge_original_path(headers: &axum::http::HeaderMap, request_path: &str) -> String {
    ["x-xgrass-original-uri", "x-forwarded-uri"]
        .into_iter()
        .find_map(|name| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| request_path.to_string())
}

fn edge_path_allowed(raw: &str) -> bool {
    let path = raw.split('?').next().unwrap_or(raw);
    let path = path.split('#').next().unwrap_or(path);
    if !path.starts_with('/') || path.contains("..") || path.contains('\\') || path.contains("//") {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return false;
    }
    if lower == "/api/node" || lower.starts_with("/api/node/") {
        return false;
    }
    if lower.starts_with("/api/") || lower.starts_with("/apps/") {
        return true;
    }
    false
}

async fn edge_authorize(State(state): State<ServerState>, request: Request) -> Response {
    let headers = request.headers();
    let host = headers
        .get("x-xgrass-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let sni = headers
        .get("x-xgrass-sni")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() || sni.is_empty() || host != sni {
        return error_response(
            StatusCode::FORBIDDEN,
            "edge_host_mismatch",
            "TLS SNI and Host must match the assigned node domain",
        );
    }
    if !is_valid_dns_label(host.split('.').next().unwrap_or(""))
        || !host.split('.').next().unwrap_or("").starts_with("xgrass-")
    {
        return error_response(
            StatusCode::FORBIDDEN,
            "edge_domain_invalid",
            "node domain is not an assigned xgrass node domain",
        );
    }
    let original = edge_original_path(headers, request.uri().path());
    if !edge_path_allowed(&original) {
        return error_response(
            StatusCode::FORBIDDEN,
            "edge_path_forbidden",
            "path is not allowed through the node tunnel",
        );
    }
    match state.store.frp_route_active(&host, &state.frp).await {
        Ok(Some(_)) => Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::CACHE_CONTROL, "no-store")
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Ok(None) => error_response(
            StatusCode::FORBIDDEN,
            "edge_route_inactive",
            "node tunnel route is not active or ready",
        ),
        Err(_) => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "edge_unavailable",
            "edge authorisation unavailable",
        ),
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
    fn android_body_or_header_requests_bearer_session_like_desktop() {
        let empty = HeaderMap::new();
        assert!(wants_desktop_client(Some("android"), &empty));
        assert!(wants_desktop_client(Some("ANDROID"), &empty));
        assert!(!wants_desktop_client(Some("ios"), &empty));
        assert!(!wants_desktop_client(None, &empty));
        assert!(wants_desktop_client(
            None,
            &header_map("x-xgrass-client", "android")
        ));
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

        // Unknown fields, including arbitrary content, are rejected.
        for body in [
            r#"{"platform":"android","device_id":"d","push_provider":"none","extra":1}"#,
            r#"{"platform":"ios","device_id":"d","push_provider":"none"}"#,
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
}
