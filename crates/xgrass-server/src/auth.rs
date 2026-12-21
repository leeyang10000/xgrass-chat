//! Password hashing, session/cookie/PAT auth extraction, CSRF checks and
//! in-memory login/claim rate limiting for the control plane.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::header::{self, HeaderValue};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use cookie::Cookie;
use serde_json::json;

use crate::relay::{RelayConfig, RelayRegistry, UsageMeter};
use crate::store::{token_digest, AuthSession, ServerStore};

pub const SESSION_COOKIE: &str = "xg_session";
pub const CSRF_COOKIE: &str = "xg_csrf";
pub const CSRF_HEADER: &str = "x-csrf-token";
/// Long-lived host-only opaque installation identity (server stores digest).
pub const CLIENT_COOKIE: &str = "xg_client";
/// Header/body field used by desktop/Android clients to reuse an installation.
pub const CLIENT_INSTALL_HEADER: &str = "x-xgrass-client-install";

#[derive(Clone)]
pub struct ServerState {
    pub store: Arc<ServerStore>,
    pub rate: Arc<RateLimiter>,
    /// Single-instance in-memory relay registry (live sessions/grants/access).
    pub relay: Arc<RelayRegistry>,
    pub cookie_secure: bool,
    pub ui_dir: Option<PathBuf>,
    pub admin_dir: Option<PathBuf>,
    /// Host header values that serve the admin SPA instead of the chat UI.
    pub admin_hosts: Arc<Vec<String>>,
    /// Exact origins allowed to call `/v1/*` cross-origin (Tauri WebView and
    /// configured dev/browser origins). Same-origin browser requests are also
    /// accepted by matching the Host header.
    pub allowed_origins: Arc<Vec<String>>,
    /// Replaceable mobile push transport; disabled by default without runtime
    /// FCM environment credentials.
    pub push: Arc<dyn crate::push::PushSender>,
}

pub fn admin_hosts_from_env() -> Vec<String> {
    let mut hosts = Vec::new();
    if let Ok(value) = std::env::var("XGRASS_ADMIN_HOSTS") {
        for item in value.split(',') {
            let trimmed = item.trim().trim_end_matches('/').to_ascii_lowercase();
            if !trimmed.is_empty() && !hosts.contains(&trimmed) {
                hosts.push(trimmed);
            }
        }
    }
    if hosts.is_empty() {
        hosts.push("chat-admin.example.com".to_string());
    }
    hosts
}

pub fn allowed_origins_from_env() -> Vec<String> {
    let mut origins = vec![
        "http://tauri.localhost".to_string(),
        "https://tauri.localhost".to_string(),
        "tauri://localhost".to_string(),
        "http://127.0.0.1:1420".to_string(),
        "http://localhost:1420".to_string(),
    ];
    if let Ok(value) = std::env::var("XGRASS_ALLOWED_ORIGINS") {
        for item in value.split(',') {
            let trimmed = item.trim().trim_end_matches('/').to_string();
            if !trimmed.is_empty() && !origins.contains(&trimmed) {
                origins.push(trimmed);
            }
        }
    }
    origins
}

impl ServerState {
    pub fn new(store: Arc<ServerStore>, ui_dir: Option<PathBuf>) -> Self {
        Self::with_relay(store, ui_dir, RelayConfig::from_env())
    }

    pub fn with_relay(
        store: Arc<ServerStore>,
        ui_dir: Option<PathBuf>,
        relay_config: RelayConfig,
    ) -> Self {
        let insecure_http = std::env::var("XGRASS_SERVER_INSECURE_HTTP")
            .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let relay = RelayRegistry::new(relay_config, Arc::new(UsageMeter::new()));
        Self {
            store,
            rate: Arc::new(RateLimiter::default()),
            relay,
            cookie_secure: !insecure_http,
            ui_dir,
            admin_dir: crate::default_admin_dir(),
            admin_hosts: Arc::new(admin_hosts_from_env()),
            allowed_origins: Arc::new(allowed_origins_from_env()),
            push: crate::push::sender_from_env(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AuthUser {
    pub session: AuthSession,
    pub via_cookie: bool,
}

/// Admin API guard: a live web cookie session (with CSRF on writes) whose
/// account role is `admin`. Non-web credentials (PATs/Bearer) are rejected.
#[derive(Clone, Debug)]
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<ServerState> for AdminUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &ServerState,
    ) -> Result<Self, Self::Rejection> {
        let user = match AuthUser::from_request_parts(parts, state).await {
            Ok(user) => user,
            Err(response) => {
                // Keep CSRF-specific 403 codes from the cookie guard; map
                // missing/invalid credentials to the admin guard's 403.
                if response.status() == StatusCode::FORBIDDEN {
                    return Err(response);
                }
                return Err(error_response(
                    StatusCode::FORBIDDEN,
                    "admin_required",
                    "administrator web session required",
                ));
            }
        };
        if !user.via_cookie || !user.is_web_session() || user.session.role != "admin" {
            return Err(error_response(
                StatusCode::FORBIDDEN,
                "admin_required",
                "administrator web session required",
            ));
        }
        Ok(AdminUser(user))
    }
}

impl AuthUser {
    pub fn is_web_session(&self) -> bool {
        self.session.kind == "session"
    }

    pub fn can_read_keys(&self) -> bool {
        self.session.kind == "session"
            || (self.session.kind == "pat" && self.session.has_scope("keys:read"))
    }
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.len() < 8 {
        return Err("invalid_password: password must be at least 8 characters".into());
    }
    if password.len() > 256 {
        return Err("invalid_password: password is too long".into());
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, String> {
    validate_password(password)?;
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("hash password: {error}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

#[derive(Default)]
pub struct RateLimiter {
    inner: Mutex<HashMap<String, (u32, Instant)>>,
}

impl RateLimiter {
    /// Returns false when the limit is exceeded; otherwise records one hit.
    pub fn allow(&self, key: &str, max: u32, window: Duration) -> bool {
        let mut guard = match self.inner.lock() {
            Ok(guard) => guard,
            Err(_) => return false,
        };
        let now = Instant::now();
        let entry = guard.entry(key.to_string()).or_insert((0, now));
        if now.duration_since(entry.1) >= window {
            entry.0 = 0;
            entry.1 = now;
        }
        if entry.0 >= max {
            return false;
        }
        entry.0 += 1;
        if guard.len() > 4096 {
            guard.retain(|_, (_, started)| now.duration_since(*started) < window);
        }
        true
    }

    pub fn reset(&self, key: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.remove(key);
        }
    }
}

pub fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    let mut response = (
        status,
        axum::Json(json!({ "code": code, "message": message })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

use axum::response::IntoResponse;

fn bearer_token(parts: &Parts) -> Option<String> {
    let raw = parts
        .headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .trim();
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

fn cookie_token(parts: &Parts, name: &str) -> Option<String> {
    for value in parts.headers.get_all(header::COOKIE).iter() {
        let Ok(text) = value.to_str() else { continue };
        for piece in text.split(';') {
            let piece = piece.trim();
            if let Ok(cookie) = Cookie::parse(piece.to_string()) {
                if cookie.name() == name {
                    return Some(cookie.value().to_string());
                }
            }
        }
    }
    None
}

impl FromRequestParts<ServerState> for AuthUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &ServerState,
    ) -> Result<Self, Self::Rejection> {
        // Bearer tokens (Tauri sessions and PATs) take precedence.
        if let Some(token) = bearer_token(parts) {
            let session = state
                .store
                .find_session(&token)
                .await
                .map_err(|error| {
                    error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
                })?
                .ok_or_else(|| {
                    error_response(
                        StatusCode::UNAUTHORIZED,
                        "unauthorized",
                        "missing, expired, or revoked credential",
                    )
                })?;
            return Ok(AuthUser {
                session,
                via_cookie: false,
            });
        }
        let token = cookie_token(parts, SESSION_COOKIE).ok_or_else(|| {
            error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing, expired, or revoked credential",
            )
        })?;
        let session = state
            .store
            .find_session(&token)
            .await
            .map_err(|error| {
                error_response(StatusCode::INTERNAL_SERVER_ERROR, "store_error", &error)
            })?
            .ok_or_else(|| {
                error_response(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "missing, expired, or revoked credential",
                )
            })?;
        if session.kind != "session" {
            return Err(error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid web session",
            ));
        }
        let mutating = !matches!(parts.method, Method::GET | Method::HEAD | Method::OPTIONS);
        if mutating {
            let provided = parts
                .headers
                .get(CSRF_HEADER)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    error_response(
                        StatusCode::FORBIDDEN,
                        "csrf_required",
                        "cookie-authenticated writes require the X-CSRF-Token header",
                    )
                })?;
            let expected = session.csrf_digest.as_deref().unwrap_or("");
            if expected.is_empty() || token_digest(provided) != expected {
                return Err(error_response(
                    StatusCode::FORBIDDEN,
                    "csrf_invalid",
                    "invalid CSRF token",
                ));
            }
        }
        Ok(AuthUser {
            session,
            via_cookie: true,
        })
    }
}

pub fn session_cookie_header(state: &ServerState, token: &str, ttl_secs: i64) -> String {
    let secure = if state.cookie_secure { "; Secure" } else { "" };
    // Host-only cookie: no Domain attribute.
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={ttl_secs}{secure}")
}

pub fn client_cookie_header(state: &ServerState, credential: &str) -> String {
    let secure = if state.cookie_secure { "; Secure" } else { "" };
    // Host-only, HttpOnly installation identity: never readable by scripts.
    format!(
        "{CLIENT_COOKIE}={credential}; Path=/; HttpOnly; SameSite=Lax; Max-Age=31536000{secure}"
    )
}

pub fn csrf_cookie_header(state: &ServerState, csrf: &str, ttl_secs: i64) -> String {
    let secure = if state.cookie_secure { "; Secure" } else { "" };
    format!("{CSRF_COOKIE}={csrf}; Path=/; SameSite=Lax; Max-Age={ttl_secs}{secure}")
}

pub fn clear_cookie_headers(state: &ServerState) -> [String; 2] {
    let secure = if state.cookie_secure { "; Secure" } else { "" };
    [
        format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"),
        format!("{CSRF_COOKIE}=; Path=/; SameSite=Lax; Max-Age=0{secure}"),
    ]
}

pub fn append_set_cookie(response: &mut Response, value: &str) {
    if let Ok(header_value) = HeaderValue::from_str(value) {
        response
            .headers_mut()
            .append(header::SET_COOKIE, header_value);
    }
}
