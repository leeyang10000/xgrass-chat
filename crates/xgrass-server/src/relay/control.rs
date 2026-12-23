//! Device channel WebSocket endpoints on the API origin:
//! - `GET /v1/relay/control` (xgd_ device credential, one per node)
//! - `GET /v1/relay/data` (one-time grant capability, one per request)

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::{
    CloseCode, ControlMessage, ErrorCode, HelloCapabilities, RequestKind, CONTROL_PATH, DATA_PATH,
    WS_SUBPROTOCOL,
};
use xgrass_relay_protocol::{HEADER_PROOF_HOST, HEADER_PROOF_SNI};

use crate::auth::error_response;
use crate::relay::access::relay_harness_info;
use crate::relay::registry::{
    ControlSession, ControlWire, DataEvent, DataLink, DataWire, RelayRegistry,
};
use crate::store::{random_token, token_digest, ServerStore};
use crate::ServerState;

pub fn routes() -> axum::Router<ServerState> {
    axum::Router::new()
        .route(CONTROL_PATH, axum::routing::get(control_ws))
        .route(DATA_PATH, axum::routing::get(data_ws))
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn host_origin_rejected(headers: &HeaderMap) -> bool {
    headers.contains_key(header::ORIGIN)
}

fn subprotocol_offered(headers: &HeaderMap) -> bool {
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|raw| raw.split(',').any(|item| item.trim() == WS_SUBPROTOCOL))
}

fn upgrade_rejection(status: StatusCode, code: &str, message: &str) -> Response {
    error_response(status, code, message)
}

fn close_message(code: CloseCode, reason: &str) -> Message {
    Message::Close(Some(CloseFrame {
        code: code as u16,
        reason: reason.to_string().into(),
    }))
}

pub(crate) struct ControlAuth {
    harness_id: String,
    owner_account_id: String,
    label: String,
    public_origin: String,
    pub(crate) policy_epoch: u64,
}

pub(crate) fn control_auth_policy_epoch(auth: &ControlAuth) -> u64 {
    auth.policy_epoch
}

pub(crate) async fn authorize_control(
    state: &ServerState,
    harness_id: &str,
) -> Result<ControlAuth, (StatusCode, &'static str, String)> {
    let config = &state.relay.config;
    if !state.relay.is_enabled() {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "relay is disabled".into(),
        ));
    }
    if !state.relay.pilot_allows(harness_id) {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "harness is not in the relay pilot".into(),
        ));
    }
    if state
        .store
        .active_ban("harness", harness_id, "remote")
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "ban lookup failed".into(),
            )
        })?
        .is_some()
    {
        return Err((
            StatusCode::FORBIDDEN,
            "harness_banned",
            "harness is banned".into(),
        ));
    }
    let info = relay_harness_info(&state.store, harness_id)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "harness lookup failed".into(),
            )
        })?
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "not_found",
                "harness not found".into(),
            )
        })?;
    let Some(owner_id) = info.owner_account_id.clone() else {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "harness has no bound owner account".into(),
        ));
    };
    let Some(label) = info.label.clone() else {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "harness has no relay allocation".into(),
        ));
    };
    if !crate::relay::config::label_valid(&label) {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "relay label is invalid".into(),
        ));
    }
    if state
        .store
        .active_ban("user", &owner_id, "remote")
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "ban lookup failed".into(),
            )
        })?
        .is_some()
    {
        return Err((
            StatusCode::FORBIDDEN,
            "user_banned",
            "harness owner is banned".into(),
        ));
    }
    let owner_policy = state.store.effective_policy(&owner_id).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "policy lookup failed".into(),
        )
    })?;
    if owner_policy.source == "denied"
        || !owner_policy.permissions.allow_host_relay
        || !owner_policy.permissions.allow_remote_access
    {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "host relay is not allowed for the harness owner".into(),
        ));
    }
    if info.owner_revoked {
        return Err((
            StatusCode::FORBIDDEN,
            "revoked",
            "relay authorisation is owner-revoked".into(),
        ));
    }
    if info.protocol.as_deref() != Some(xgrass_relay_protocol::PROTOCOL) {
        return Err((
            StatusCode::FORBIDDEN,
            "unsupported_protocol",
            "harness protocol is not xgrass_relay_v1".into(),
        ));
    }
    if !info.local_enabled {
        return Err((
            StatusCode::FORBIDDEN,
            "remote_denied",
            "relay is not locally enabled on the harness".into(),
        ));
    }
    if let Some(limit) = owner_policy.permissions.max_online_harnesses {
        let used = state
            .relay
            .active_harness_count_for_owner(&owner_id, harness_id) as i64;
        if used >= limit {
            return Err((
                StatusCode::CONFLICT,
                "online_limit",
                "online harness quota exceeded".into(),
            ));
        }
    }
    Ok(ControlAuth {
        harness_id: harness_id.to_string(),
        owner_account_id: owner_id,
        label: label.clone(),
        public_origin: config.public_origin_for_label(&label),
        policy_epoch: info.policy_epoch,
    })
}

async fn control_ws(
    State(state): State<ServerState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if host_origin_rejected(&headers) {
        return upgrade_rejection(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "browser origins are not allowed on relay device channels",
        );
    }
    if !subprotocol_offered(&headers) {
        return upgrade_rejection(
            StatusCode::BAD_REQUEST,
            "unsupported_protocol",
            "Sec-WebSocket-Protocol xgrass-relay.v1 is required",
        );
    }
    let Some(token) = bearer(&headers) else {
        return upgrade_rejection(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing harness device credential",
        );
    };
    // Handshake rate limiting before any database work.
    if !state
        .rate
        .allow("relay-control:global", 240, Duration::from_secs(60))
    {
        return upgrade_rejection(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay control handshake attempts",
        );
    }
    let token_rate_key = format!("relay-control:tok:{}", &token_digest(&token)[..24]);
    if !state
        .rate
        .allow(&token_rate_key, 12, Duration::from_secs(60))
    {
        return upgrade_rejection(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay control handshake attempts for this device",
        );
    }
    let harness = match state.store.authenticate_harness(&token).await {
        Ok(Some(harness)) => harness,
        Ok(None) => {
            state
                .relay
                .metrics
                .rejected_control_connections
                .fetch_add(1, Ordering::Relaxed);
            return upgrade_rejection(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "invalid or revoked harness device credential",
            );
        }
        Err(_) => {
            return upgrade_rejection(
                StatusCode::SERVICE_UNAVAILABLE,
                "store_error",
                "harness authentication unavailable",
            );
        }
    };
    let auth = match authorize_control(&state, &harness.id).await {
        Ok(auth) => auth,
        Err((status, code, message)) => {
            state
                .relay
                .metrics
                .rejected_control_connections
                .fetch_add(1, Ordering::Relaxed);
            return upgrade_rejection(status, code, &message);
        }
    };
    state
        .relay
        .metrics
        .total_control_connections
        .fetch_add(1, Ordering::Relaxed);
    state.relay.mark_connecting(&harness.id);
    let state_for_task = Arc::new(state);
    ws.protocols([WS_SUBPROTOCOL])
        .on_upgrade(move |socket| async move {
            control_connection(state_for_task, socket, auth).await;
        })
}

async fn control_connection(state: Arc<ServerState>, socket: WebSocket, initial: ControlAuth) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<ControlWire>(64);
    let writer_cancel = CancellationToken::new();
    let writer_cancel_task = writer_cancel.clone();
    let mut writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = writer_cancel_task.cancelled() => break,
                wire = out_rx.recv() => {
                    let Some(wire) = wire else { break };
                    let message = match wire {
                        ControlWire::Message(msg) => match msg.encode() {
                            Ok(text) => Message::Text(text.into()),
                            Err(_) => break,
                        },
                        ControlWire::Ping(payload) => Message::Ping(payload.into()),
                        ControlWire::Pong(payload) => Message::Pong(payload.into()),
                        ControlWire::Close(code, reason) => {
                            let _ = sink.send(Message::Close(Some(CloseFrame {
                                code,
                                reason: reason.into(),
                            }))).await;
                            break;
                        }
                    };
                    if sink.send(message).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });

    let result =
        run_control_handshake_and_loop(&state, &initial, &mut stream, &out_tx, &mut writer_task)
            .await;
    if let Err((code, reason)) = result {
        tracing::debug!(harness_id = %initial.harness_id, close_code = code as u16, reason = %reason, "relay control connection closed");
    }
    let _ = out_tx
        .send(ControlWire::Close(
            CloseCode::Normal as u16,
            "connection closed".to_string(),
        ))
        .await;
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), &mut writer_task).await;
    writer_cancel.cancel();
    state.relay.clear_connecting(&initial.harness_id);
}

async fn next_control(
    stream: &mut futures::stream::SplitStream<WebSocket>,
    out_tx: &mpsc::Sender<ControlWire>,
    timeout: Duration,
) -> Result<ControlMessage, (CloseCode, String)> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err((CloseCode::Timeout, "handshake timeout".into()));
        }
        let message = match tokio::time::timeout(remaining, stream.next()).await {
            Ok(Some(Ok(message))) => message,
            Ok(Some(Err(_))) | Ok(None) => {
                return Err((CloseCode::GoingAway, "connection closed".into()))
            }
            Err(_) => return Err((CloseCode::Timeout, "handshake timeout".into())),
        };
        match message {
            Message::Text(text) => {
                if text.len() > xgrass_relay_protocol::CONTROL_MAX_BYTES {
                    return Err((
                        CloseCode::ControlTooLarge,
                        "control message too large".into(),
                    ));
                }
                let parsed = ControlMessage::decode(text.as_str()).map_err(|error| {
                    (
                        ControlMessage::close_code_for(error),
                        error.as_str().to_string(),
                    )
                })?;
                return Ok(parsed);
            }
            Message::Binary(_) => {
                return Err((CloseCode::UnsupportedData, "binary control frame".into()))
            }
            Message::Ping(payload) => {
                let _ = out_tx.try_send(ControlWire::Pong(payload.to_vec()));
            }
            Message::Pong(_) => {}
            Message::Close(_) => return Err((CloseCode::GoingAway, "peer closed".into())),
        }
    }
}

async fn run_control_handshake_and_loop(
    state: &Arc<ServerState>,
    initial: &ControlAuth,
    stream: &mut futures::stream::SplitStream<WebSocket>,
    out_tx: &mpsc::Sender<ControlWire>,
    writer_task: &mut tokio::task::JoinHandle<()>,
) -> Result<(), (CloseCode, String)> {
    let config = state.relay.config.clone();
    // 1. hello
    let hello = next_control(stream, out_tx, Duration::from_secs(10)).await?;
    match hello {
        ControlMessage::Hello {
            protocol,
            capabilities,
            ..
        } => {
            if protocol != xgrass_relay_protocol::PROTOCOL {
                return Err((
                    CloseCode::UnsupportedProtocol,
                    "unsupported protocol".into(),
                ));
            }
            if !capabilities.http {
                return Err((
                    CloseCode::UnsupportedProtocol,
                    "http capability required".into(),
                ));
            }
        }
        _ => return Err((CloseCode::OutOfOrder, "expected hello".into())),
    }
    // Re-check authorization after hello.
    let auth = authorize_control(state, &initial.harness_id)
        .await
        .map_err(|(_, code, message)| (CloseCode::PolicyViolation, format!("{code}: {message}")))?;
    // 2. welcome
    let session_id = format!("rs_{}", crate::store::random_id(""));
    let generation = state.relay.next_generation();
    let welcome = ControlMessage::Welcome {
        session_id: session_id.clone(),
        generation,
        policy_epoch: auth.policy_epoch,
        public_origin: auth.public_origin.clone(),
        heartbeat_ms: config.heartbeat_ms,
        timeout_ms: config.heartbeat_timeout_ms,
    };
    let _ = out_tx
        .send(ControlWire::Message(welcome))
        .await
        .map_err(|_| (CloseCode::GoingAway, "writer closed".into()))?;
    // 3. ready
    match next_control(stream, out_tx, Duration::from_secs(10)).await? {
        ControlMessage::Ready {} => {}
        _ => return Err((CloseCode::OutOfOrder, "expected ready".into())),
    }
    // 4. local business-path check
    let nonce = random_token("chk_");
    let _ = out_tx
        .send(ControlWire::Message(ControlMessage::Check {
            nonce: nonce.clone(),
        }))
        .await
        .map_err(|_| (CloseCode::GoingAway, "writer closed".into()))?;
    match next_control(stream, out_tx, Duration::from_secs(10)).await? {
        ControlMessage::Checked { nonce: got } if got == nonce => {}
        _ => return Err((CloseCode::OutOfOrder, "expected checked nonce".into())),
    }
    // 5. Final policy and online quota check, then atomically install.
    let auth = authorize_control(state, &initial.harness_id)
        .await
        .map_err(|(_, code, message)| (CloseCode::PolicyViolation, format!("{code}: {message}")))?;
    let cancel = CancellationToken::new();
    let session = Arc::new(ControlSession {
        session_id: session_id.clone(),
        harness_id: auth.harness_id.clone(),
        label: auth.label.clone(),
        public_origin: auth.public_origin.clone(),
        generation,
        policy_epoch: auth.policy_epoch,
        owner_account_id: Some(auth.owner_account_id.clone()),
        tx: out_tx.clone(),
        cancel: cancel.clone(),
        last_activity_ms: std::sync::atomic::AtomicU64::new(crate::relay::registry::unix_millis()),
        ready: std::sync::atomic::AtomicBool::new(false),
        limits: std::sync::Mutex::new(crate::relay::registry::default_session_limits()),
        active_requests: std::sync::Mutex::new(std::collections::HashMap::new()),
    });
    // Online quota check with lock-free active count excluding ourselves.
    if let Some(limit) = state
        .store
        .effective_policy(&auth.owner_account_id)
        .await
        .ok()
        .and_then(|policy| policy.permissions.max_online_harnesses)
    {
        let used = state
            .relay
            .active_harness_count_for_owner(&auth.owner_account_id, &auth.harness_id)
            as i64;
        if used >= limit {
            return Err((CloseCode::Timeout, "online harness quota exceeded".into()));
        }
    }
    let previous = state.relay.install_session(session.clone()).map_err(|_| {
        (
            CloseCode::PolicyViolation,
            "session registration failed".into(),
        )
    })?;
    if previous.is_some() {
        state
            .relay
            .metrics
            .reconnects
            .fetch_add(1, Ordering::Relaxed);
    }
    session.ready.store(true, Ordering::SeqCst);
    state.relay.clear_connecting(&auth.harness_id);
    state
        .relay
        .metrics
        .pending_grants
        .store(0, Ordering::Relaxed);
    let _ = out_tx
        .send(ControlWire::Message(ControlMessage::Active {}))
        .await
        .map_err(|_| (CloseCode::GoingAway, "writer closed".into()))?;
    let _ = sqlx::query("UPDATE harness_relay SET last_status_at = ? WHERE harness_id = ?")
        .bind(crate::store::now_utc())
        .bind(&auth.harness_id)
        .execute(state.store.pool())
        .await;

    // 6. Main loop with heartbeat and bounded writer queue.
    let heartbeat = Duration::from_millis(config.heartbeat_ms);
    let timeout = Duration::from_millis(config.heartbeat_timeout_ms);
    let mut ticker = tokio::time::interval(heartbeat);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    let close_reason: Result<(), (CloseCode, String)> = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Ok(()),
            _ = ticker.tick() => {
                if session.last_activity().elapsed() >= timeout {
                    state.relay.metrics.heartbeat_timeouts.fetch_add(1, Ordering::Relaxed);
                    break Err((CloseCode::Timeout, "heartbeat timeout".into()));
                }
                let payload = crate::store::random_bytes(8);
                let _ = out_tx.try_send(ControlWire::Ping(payload));
            }
            message = stream.next() => {
                let message = match message {
                    Some(Ok(message)) => message,
                    _ => break Err((CloseCode::GoingAway, "peer closed".into())),
                };
                match message {
                    Message::Text(text) => {
                        if text.len() > xgrass_relay_protocol::CONTROL_MAX_BYTES {
                            break Err((CloseCode::ControlTooLarge, "control message too large".into()));
                        }
                        session.touch();
                        let parsed = match ControlMessage::decode(text.as_str()) {
                            Ok(parsed) => parsed,
                            Err(error) => break Err((ControlMessage::close_code_for(error), error.as_str().to_string())),
                        };
                        match parsed {
                            ControlMessage::Reject { request_id, code } => {
                                state.relay.on_host_reject(&session.session_id, &request_id, code);
                            }
                            ControlMessage::Cancel { request_id } => {
                                state.relay.cancel_pending_request(&auth.harness_id, &request_id);
                                if let Ok(active) = session.active_requests.lock() {
                                    if let Some(token) = active.get(&request_id) {
                                        token.cancel();
                                    }
                                }
                            }
                            ControlMessage::Close { code } => {
                                break Ok(());
                            }
                            _ => break Err((CloseCode::OutOfOrder, "unexpected control message".into())),
                        }
                    }
                    Message::Binary(_) => break Err((CloseCode::UnsupportedData, "binary control frame".into())),
                    Message::Ping(payload) => {
                        session.touch();
                        let _ = out_tx.try_send(ControlWire::Pong(payload.to_vec()));
                    }
                    Message::Pong(_) => session.touch(),
                    Message::Close(_) => break Ok(()),
                }
            }
        }
    };
    session.ready.store(false, Ordering::SeqCst);
    session.cancel.cancel();
    let removed = state.relay.remove_session_if_current(&session);
    if removed {
        state
            .relay
            .access
            .cancel_harness(&state.store, &auth.harness_id)
            .await;
    }
    let _ = sqlx::query("UPDATE harness_relay SET last_status_at = ? WHERE harness_id = ?")
        .bind(crate::store::now_utc())
        .bind(&auth.harness_id)
        .execute(state.store.pool())
        .await;
    if let Err((code, reason)) = close_reason {
        let _ = out_tx
            .send(ControlWire::Close(
                code as u16,
                reason.chars().take(100).collect(),
            ))
            .await;
    }
    Ok(())
}

async fn finish_data_reader(
    active_cancel: &CancellationToken,
    writer_stop: &CancellationToken,
    in_tx: &mpsc::Sender<DataEvent>,
) {
    writer_stop.cancel();
    tokio::select! {
        biased;
        _ = active_cancel.cancelled() => {}
        _ = in_tx.send(DataEvent::Closed) => {}
    }
}

async fn data_ws(
    State(state): State<ServerState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if host_origin_rejected(&headers) {
        return upgrade_rejection(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "browser origins are not allowed on relay device channels",
        );
    }
    if !subprotocol_offered(&headers) {
        return upgrade_rejection(
            StatusCode::BAD_REQUEST,
            "unsupported_protocol",
            "Sec-WebSocket-Protocol xgrass-relay.v1 is required",
        );
    }
    let Some(grant) = bearer(&headers) else {
        return upgrade_rejection(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing relay data grant",
        );
    };
    if !state
        .rate
        .allow("relay-data:global", 600, Duration::from_secs(60))
    {
        state
            .relay
            .metrics
            .rejected_data_connections
            .fetch_add(1, Ordering::Relaxed);
        return upgrade_rejection(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay data handshakes",
        );
    }
    let grant_key = format!("relay-data:grant:{}", &token_digest(&grant)[..24]);
    if !state.rate.allow(&grant_key, 6, Duration::from_secs(60)) {
        state
            .relay
            .metrics
            .rejected_data_connections
            .fetch_add(1, Ordering::Relaxed);
        return upgrade_rejection(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "too many relay data handshake attempts",
        );
    }
    let entry = match state.relay.consume_grant(&grant) {
        Ok(entry) => entry,
        Err(error) => {
            state
                .relay
                .metrics
                .rejected_data_connections
                .fetch_add(1, Ordering::Relaxed);
            let status = if error == ErrorCode::Revoked {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::UNAUTHORIZED
            };
            return upgrade_rejection(
                status,
                error.as_str(),
                "invalid, expired or already used relay grant",
            );
        }
    };
    state
        .relay
        .metrics
        .total_data_connections
        .fetch_add(1, Ordering::Relaxed);
    let request_id = entry.request_id.clone();
    let kind = entry.kind;
    ws.protocols([WS_SUBPROTOCOL])
        .on_upgrade(move |socket| async move {
            let (mut sink, mut stream) = socket.split();
            let (out_tx, mut out_rx) = mpsc::channel::<DataWire>(4);
            let (in_tx, in_rx) = mpsc::channel::<DataEvent>(4);
            // `cancel` is the active-stream cancellation token. Upstream EOF is
            // a normal `DataEvent::Closed` marker so already-received frames can
            // drain in order before the stream ends. The writer has its own stop
            // signal because it must still close when the peer goes away.
            let cancel = CancellationToken::new();
            let writer_stop = CancellationToken::new();
            let writer_cancel = cancel.clone();
            let writer_stop_guard = writer_stop.clone();
            let reader_out = out_tx.clone();
            let writer_task = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = writer_stop_guard.cancelled() => break,
                        _ = writer_cancel.cancelled() => break,
                        wire = out_rx.recv() => {
                            let Some(wire) = wire else { break };
                            let message = match wire {
                                DataWire::Text(text) => Message::Text(text.into()),
                                DataWire::Binary(bytes) => Message::Binary(bytes.into()),
                                DataWire::Pong(payload) => Message::Pong(payload.into()),
                                DataWire::Close(code, reason) => {
                                    let _ = sink.send(Message::Close(Some(CloseFrame {
                                        code,
                                        reason: reason.into(),
                                    }))).await;
                                    break;
                                }
                            };
                            if sink.send(message).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
            let reader_cancel = cancel.clone();
            let reader_writer_stop = writer_stop.clone();
            let reader_task = tokio::spawn(async move {
                loop {
                    let message = tokio::select! {
                        biased;
                        _ = reader_cancel.cancelled() => break,
                        message = stream.next() => message,
                    };
                    let Some(message) = message else { break };
                    let Ok(message) = message else { break };
                    match message {
                        Message::Text(text) => {
                            if text.len() > xgrass_relay_protocol::HEAD_MAX_BYTES {
                                break;
                            }
                            match xgrass_relay_protocol::DataMessage::decode(text.as_str()) {
                                Ok(parsed) => {
                                    if in_tx.send(DataEvent::Text(parsed)).await.is_err() {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        Message::Binary(bytes) => {
                            if bytes.len() > xgrass_relay_protocol::WS_MESSAGE_MAX + 1 {
                                break;
                            }
                            if in_tx.send(DataEvent::Binary(bytes)).await.is_err() {
                                break;
                            }
                        }
                        Message::Ping(payload) => {
                            let _ = reader_out.try_send(DataWire::Pong(payload.to_vec()));
                        }
                        Message::Pong(_) => {}
                        Message::Close(_) => break,
                    }
                }
                // Stop the write half only. The data link's active-cancel token
                // stays untouched so the HTTP forwarder can consume every frame
                // received before this close. On active cancellation, do not
                // block if the bounded queue is full and nobody is draining it.
                finish_data_reader(&reader_cancel, &reader_writer_stop, &in_tx).await;
            });
            let link = DataLink {
                tx: out_tx,
                rx: in_rx,
                cancel: cancel.clone(),
            };
            let _ = (request_id, kind);
            if !RelayRegistry::pair_grant(entry, link) {
                cancel.cancel();
            }
            let _ = tokio::join!(writer_task, reader_task);
        })
}

/// Placeholder helper used by ingress error pages for SSE-safe no-store.
pub fn no_store_json(status: StatusCode, value: serde_json::Value) -> Response {
    let mut response = (status, axum::Json(value)).into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

// Keep unused helper imports referenced when compiled in non-test builds.
#[allow(dead_code)]
fn _unused(_: RequestKind, _: HelloCapabilities, _: &ServerStore, _: &RelayRegistry) {}

pub fn json_error_with_cors(
    status: StatusCode,
    code: &str,
    message: &str,
    allow_origin: Option<&str>,
    extra: Option<serde_json::Value>,
) -> Response {
    let mut body = json!({ "code": code, "message": message });
    if let Some(extra) = extra {
        if let (Some(map), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                map.insert(key.clone(), (*value).clone());
            }
        }
    }
    let mut response = no_store_json(status, body);
    if let Some(origin) = allow_origin {
        if let Ok(value) = header::HeaderValue::from_str(origin) {
            let headers = response.headers_mut();
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            headers.insert(header::VARY, header::HeaderValue::from_static("Origin"));
        }
    }
    let _ = (HEADER_PROOF_HOST, HEADER_PROOF_SNI);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgrass_relay_protocol::DataMessage;

    #[tokio::test]
    async fn natural_data_reader_close_keeps_queued_frames_and_does_not_cancel_link() {
        let active_cancel = CancellationToken::new();
        let writer_stop = CancellationToken::new();
        let (in_tx, mut in_rx) = mpsc::channel::<DataEvent>(4);
        let queued = DataEvent::Text(DataMessage::ResponseEnd {
            request_id: "req_test".to_string(),
        });
        in_tx.send(queued).await.expect("queue response end");
        finish_data_reader(&active_cancel, &writer_stop, &in_tx).await;
        assert!(!active_cancel.is_cancelled());
        assert!(writer_stop.is_cancelled());
        assert!(matches!(
            in_rx.recv().await,
            Some(DataEvent::Text(DataMessage::ResponseEnd { .. }))
        ));
        assert!(matches!(in_rx.recv().await, Some(DataEvent::Closed)));
    }

    #[tokio::test]
    async fn active_cancel_does_not_block_finishing_a_full_data_queue() {
        let active_cancel = CancellationToken::new();
        let writer_stop = CancellationToken::new();
        let (in_tx, mut in_rx) = mpsc::channel::<DataEvent>(1);
        in_tx
            .send(DataEvent::Binary(axum::body::Bytes::from_static(&[
                1, 2, 3,
            ])))
            .await
            .expect("fill queue");
        active_cancel.cancel();
        tokio::time::timeout(
            Duration::from_secs(1),
            finish_data_reader(&active_cancel, &writer_stop, &in_tx),
        )
        .await
        .expect("cancelled reader finish must not wait for a full queue");
        assert!(writer_stop.is_cancelled());
        assert!(matches!(in_rx.recv().await, Some(DataEvent::Binary(_))));
    }
}
