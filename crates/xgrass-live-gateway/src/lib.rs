//! Signaling and session management for the self-hosted Live gateway.
//!
//! Default builds only issue short-lived session tickets and exchange WebRTC
//! signaling. Linux GStreamer media is an optional `media` feature and is not
//! compiled into desktop, Windows CI, or Android targets.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;
const SESSION_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
pub struct GatewayState {
    inner: Arc<Mutex<Inner>>,
    admin_token_hash: [u8; 32],
}

struct Inner {
    sessions: HashMap<String, LiveSession>,
}

struct LiveSession {
    ticket_hash: [u8; 32],
    #[allow(dead_code)]
    model: String,
    #[allow(dead_code)]
    live_epoch: u64,
    created: Instant,
    used_ticket: bool,
    closed: bool,
    signal: broadcast::Sender<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateSessionRequest {
    pub model: String,
    #[serde(rename = "liveEpoch", default)]
    pub live_epoch: u64,
}

#[derive(Debug, Serialize)]
pub struct CreateSessionResponse {
    pub id: String,
    pub ticket: String,
    pub protocol_version: u32,
    pub expires_in_s: u64,
}

#[derive(Clone, Debug)]
pub struct GatewayConfig {
    pub admin_token: String,
}

impl GatewayState {
    pub fn new(config: GatewayConfig) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                sessions: HashMap::new(),
            })),
            admin_token_hash: hash_token(&config.admin_token),
        }
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let token = provided.strip_prefix("Bearer ").unwrap_or(provided).trim();
        if token.is_empty() {
            return false;
        }
        hash_token(token).ct_eq(&self.admin_token_hash).into()
    }
}

pub fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/live/sessions", post(create_session))
        .route("/v1/live/sessions/{id}", delete(delete_session))
        .route("/v1/live/sessions/{id}/signal", get(signal))
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    (StatusCode::NO_CONTENT, ())
}

async fn create_session(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    Json(body): Json<CreateSessionRequest>,
) -> impl IntoResponse {
    if !state.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok": false, "code": "AUTH_FAILED"})),
        )
            .into_response();
    }
    if body.model.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "code": "INVALID_MODEL"})),
        )
            .into_response();
    }
    let id = Uuid::new_v4().to_string();
    let ticket = random_ticket();
    let (tx, _rx) = broadcast::channel(32);
    {
        let mut inner = state.inner.lock().await;
        inner.sessions.insert(
            id.clone(),
            LiveSession {
                ticket_hash: hash_token(&ticket),
                model: body.model.trim().to_string(),
                live_epoch: body.live_epoch,
                created: Instant::now(),
                used_ticket: false,
                closed: false,
                signal: tx,
            },
        );
    }
    Json(CreateSessionResponse {
        id,
        ticket,
        protocol_version: PROTOCOL_VERSION,
        expires_in_s: SESSION_TTL.as_secs(),
    })
    .into_response()
}

async fn delete_session(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if !state.authorized(&headers) {
        return StatusCode::UNAUTHORIZED;
    }
    let mut inner = state.inner.lock().await;
    if let Some(session) = inner.sessions.get_mut(&id) {
        session.closed = true;
        let _ = session
            .signal
            .send(json!({"type":"closed","reason":"revoked"}).to_string());
    }
    inner.sessions.remove(&id);
    StatusCode::NO_CONTENT
}

async fn signal(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let ticket = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .strip_prefix("Bearer ")
        .unwrap_or("")
        .trim()
        .to_string();
    let allowed = {
        let mut inner = state.inner.lock().await;
        match inner.sessions.get_mut(&id) {
            Some(session)
                if !session.closed
                    && session.created.elapsed() < SESSION_TTL
                    && !session.used_ticket
                    && hash_token(&ticket).ct_eq(&session.ticket_hash).into() =>
            {
                session.used_ticket = true;
                true
            }
            _ => false,
        }
    };
    if !allowed {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(state, id, socket))
        .into_response()
}

async fn handle_socket(state: GatewayState, id: String, mut socket: WebSocket) {
    let rx = {
        let inner = state.inner.lock().await;
        inner
            .sessions
            .get(&id)
            .map(|session| session.signal.subscribe())
    };
    let Some(mut rx) = rx else {
        return;
    };
    loop {
        tokio::select! {
            inbound = socket.recv() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            let kind = value.get("type").and_then(Value::as_str).unwrap_or_default();
                            if matches!(kind, "offer" | "answer" | "ice" | "cancel" | "closed") {
                                let inner = state.inner.lock().await;
                                if let Some(session) = inner.sessions.get(&id) {
                                    let _ = session.signal.send(text.to_string());
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            outbound = rx.recv() => {
                match outbound {
                    Ok(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

fn hash_token(token: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hasher.finalize().into()
}

fn random_ticket() -> String {
    use base64::Engine;
    let raw = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn app() -> Router {
        router(GatewayState::new(GatewayConfig {
            admin_token: "gw-secret".into(),
        }))
    }

    #[tokio::test]
    async fn health_has_no_content() {
        let response = app()
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert!(bytes.is_empty());
    }

    #[tokio::test]
    async fn create_requires_admin_token_and_delete_is_idempotent() {
        let router = app();
        let denied = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/live/sessions")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"model":"vision-default"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

        let created = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/live/sessions")
                    .header("content-type", "application/json")
                    .header("authorization", "Bearer gw-secret")
                    .body(Body::from(r#"{"model":"vision-default","liveEpoch":9}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(created.status(), StatusCode::OK);
        let body = created.into_body().collect().await.unwrap().to_bytes();
        let json: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["protocol_version"], 1);
        let id = json["id"].as_str().unwrap();
        assert!(!json["ticket"].as_str().unwrap().is_empty());

        for _ in 0..2 {
            let deleted = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method("DELETE")
                        .uri(format!("/v1/live/sessions/{id}"))
                        .header("authorization", "Bearer gw-secret")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
        }
    }
}
