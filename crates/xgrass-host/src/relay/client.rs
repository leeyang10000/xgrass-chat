//! Outbound Host control WSS client. One control connection per enabled node;
//! business requests are dispatched on independent data WSS connections.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue as WsHeaderValue;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::Connector;

use xgrass_relay_protocol::{
    ControlMessage, ErrorCode, HelloCapabilities, RequestKind, CONTROL_PATH, DATA_PATH,
    HEADER_INTERNAL_TOKEN, PROTOCOL, WS_SUBPROTOCOL,
};

use crate::relay::manager::{validate_public_origin, RelayManager};
use crate::state::HostState;

pub struct ControlExit {
    pub reason_code: Option<String>,
}

pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

pub fn build_tls_connector(data_dir: &Path) -> Result<Option<Connector>, String> {
    install_crypto_provider();
    let mut roots = rustls::RootCertStore::empty();
    let native = webpki_roots::TLS_SERVER_ROOTS;
    roots.extend(native.iter().cloned());
    let ca_file = std::env::var("XGRASS_RELAY_CA_FILE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let local = data_dir.join("relay-ca.pem");
            local.is_file().then_some(local)
        });
    if let Some(ca) = ca_file {
        let pem = std::fs::read(&ca).map_err(|error| format!("read relay CA failed: {error}"))?;
        let mut reader = std::io::BufReader::new(pem.as_slice());
        let certs: Vec<_> = rustls_pemfile::certs(&mut reader)
            .filter_map(Result::ok)
            .collect();
        if certs.is_empty() {
            return Err("relay CA file contains no certificates".into());
        }
        for cert in certs {
            roots
                .add(cert)
                .map_err(|_| "invalid relay CA certificate".to_string())?;
        }
    }
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Some(Connector::Rustls(Arc::new(config))))
}

pub fn websocket_url(server_url: &str, path: &str) -> Result<url::Url, String> {
    let mut parsed = url::Url::parse(server_url).map_err(|_| "invalid server URL".to_string())?;
    let scheme = match parsed.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return Err("server URL must be https".into()),
    };
    parsed
        .set_scheme(scheme)
        .map_err(|_| "set ws scheme failed")?;
    parsed.set_path(path);
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok(parsed)
}

pub type RelayWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub async fn connect_ws(
    state: &HostState,
    server_url: &str,
    path: &str,
    bearer: &str,
) -> Result<
    (
        RelayWs,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    ),
    String,
> {
    let url = websocket_url(server_url, path)?;
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| "build websocket request failed".to_string())?;
    request.headers_mut().insert(
        "authorization",
        WsHeaderValue::from_str(&format!("Bearer {bearer}"))
            .map_err(|_| "invalid authorization header".to_string())?,
    );
    request.headers_mut().insert(
        "sec-websocket-protocol",
        WsHeaderValue::from_static(WS_SUBPROTOCOL),
    );
    request.headers_mut().remove("origin");
    let connector = if url.scheme() == "wss" {
        build_tls_connector(&state.data_dir)?
    } else {
        None
    };
    let config = Some(tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default());
    let (ws, response) =
        tokio_tungstenite::connect_async_tls_with_config(request, config, true, connector)
            .await
            .map_err(|error| format!("websocket connect failed: {error}"))?;
    let selected = response
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::trim);
    if selected != Some(WS_SUBPROTOCOL) {
        return Err("server did not negotiate xgrass-relay.v1".into());
    }
    Ok((ws, response))
}

async fn send_control(
    out_tx: &tokio::sync::mpsc::Sender<WsMessage>,
    message: &ControlMessage,
) -> Result<(), String> {
    let text = message
        .encode()
        .map_err(|error| error.as_str().to_string())?;
    out_tx
        .send(WsMessage::Text(text.into()))
        .await
        .map_err(|_| "control writer closed".to_string())
}

async fn next_control_message(
    stream: &mut futures::stream::SplitStream<RelayWs>,
    out_tx: &tokio::sync::mpsc::Sender<WsMessage>,
    timeout: Duration,
) -> Result<ControlMessage, String> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("handshake_timeout".into());
        }
        let message = match tokio::time::timeout(remaining, stream.next()).await {
            Ok(Some(Ok(message))) => message,
            _ => return Err("connection_closed".into()),
        };
        match message {
            WsMessage::Text(text) => {
                return ControlMessage::decode(text.as_str())
                    .map_err(|error| error.as_str().to_string());
            }
            WsMessage::Binary(_) => return Err("unsupported_binary_control".into()),
            WsMessage::Ping(payload) => {
                let _ = out_tx.try_send(WsMessage::Pong(payload));
            }
            WsMessage::Pong(_) => {}
            WsMessage::Close(_) => return Err("connection_closed".into()),
            WsMessage::Frame(_) => {}
        }
    }
}

async fn local_path_self_check(port: u16, internal_token: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return false;
    };
    let Ok(response) = client
        .get(format!("http://127.0.0.1:{port}/api/meta"))
        .header(HEADER_INTERNAL_TOKEN, internal_token)
        .send()
        .await
    else {
        return false;
    };
    if response.status().as_u16() != 401 {
        return false;
    }
    response
        .json::<serde_json::Value>()
        .await
        .ok()
        .and_then(|value| {
            value
                .get("code")
                .and_then(|code| code.as_str())
                .map(str::to_string)
        })
        .is_some_and(|code| code == "unauthorized")
}

pub async fn run_control_session(
    state: &HostState,
    manager: &Arc<RelayManager>,
    server_url: &str,
    device_credential: &str,
    listener_port: u16,
    internal_token: &str,
    cancel: tokio_util::sync::CancellationToken,
) -> ControlExit {
    let result = control_session(
        state,
        manager,
        server_url,
        device_credential,
        listener_port,
        internal_token,
        cancel.clone(),
    )
    .await;
    let reason_code = match result {
        Ok(()) => None,
        Err(reason) => Some(normalize_reason(&reason)),
    };
    ControlExit { reason_code }
}

fn normalize_reason(raw: &str) -> String {
    match raw {
        "revoked" => "revoked".into(),
        "remote_denied" | "user_banned" | "harness_banned" | "client_banned" | "forbidden"
        | "unauthorized" => "remote_denied".into(),
        "unsupported_protocol" | "unsupported" => "unsupported_protocol".into(),
        "heartbeat_timeout" => "heartbeat_timeout".into(),
        "local_check_failed" => "local_check_failed".into(),
        "untrusted_origin" => "untrusted_origin".into(),
        _ => "offline".into(),
    }
}

fn map_close_code(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Revoked => "revoked",
        ErrorCode::Banned | ErrorCode::RemoteDenied | ErrorCode::Forbidden => "remote_denied",
        ErrorCode::UnsupportedProtocol => "unsupported_protocol",
        _ => "offline",
    }
}

async fn control_session(
    state: &HostState,
    manager: &Arc<RelayManager>,
    server_url: &str,
    device_credential: &str,
    listener_port: u16,
    internal_token: &str,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<(), String> {
    let (ws, _response) = connect_ws(state, server_url, CONTROL_PATH, device_credential)
        .await
        .map_err(|error| {
            if error.contains("connect failed") {
                "offline".to_string()
            } else {
                error
            }
        })?;
    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<WsMessage>(64);
    let writer_cancel = cancel.clone();
    let mut writer = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = writer_cancel.cancelled() => break,
                msg = out_rx.recv() => {
                    let Some(msg) = msg else { break };
                    if sink.send(msg).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });
    let result = control_handshake_and_loop(
        state,
        manager,
        server_url,
        &mut stream,
        &out_tx,
        listener_port,
        internal_token,
        cancel.clone(),
    )
    .await;
    cancel.cancel();
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), &mut writer).await;
    result
}

async fn control_handshake_and_loop(
    state: &HostState,
    manager: &Arc<RelayManager>,
    server_url: &str,
    stream: &mut futures::stream::SplitStream<RelayWs>,
    out_tx: &tokio::sync::mpsc::Sender<WsMessage>,
    listener_port: u16,
    internal_token: &str,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<(), String> {
    let policy_epoch = manager
        .server_info()
        .map(|info| info.policy_epoch)
        .unwrap_or(0);
    send_control(
        out_tx,
        &ControlMessage::Hello {
            protocol: PROTOCOL.to_string(),
            policy_epoch,
            capabilities: HelloCapabilities {
                http: true,
                sse: true,
                apps: true,
                apps_ws: true,
                attachments: true,
            },
        },
    )
    .await?;
    let welcome = next_control_message(stream, out_tx, Duration::from_secs(10)).await?;
    let (public_origin, heartbeat_ms, timeout_ms) = match welcome {
        ControlMessage::Welcome {
            public_origin,
            heartbeat_ms,
            timeout_ms,
            ..
        } => (public_origin, heartbeat_ms, timeout_ms),
        _ => return Err("protocol_error".into()),
    };
    if !validate_public_origin(&public_origin) {
        return Err("untrusted_origin".into());
    }
    state.set_relay_public_origin(Some(public_origin.clone()));
    send_control(out_tx, &ControlMessage::Ready {}).await?;
    let check = next_control_message(stream, out_tx, Duration::from_secs(10)).await?;
    let nonce = match check {
        ControlMessage::Check { nonce } => nonce,
        _ => return Err("protocol_error".into()),
    };
    if !local_path_self_check(listener_port, internal_token).await {
        return Err("local_check_failed".into());
    }
    send_control(out_tx, &ControlMessage::Checked { nonce }).await?;
    match next_control_message(stream, out_tx, Duration::from_secs(10)).await? {
        ControlMessage::Active {} => {}
        ControlMessage::Close { code } => return Err(map_close_code(code).into()),
        _ => return Err("protocol_error".into()),
    }
    manager.mark_connected(Some(public_origin.clone()));
    tracing::info!(origin = %public_origin, "relay control session ready");
    let heartbeat = Duration::from_millis(heartbeat_ms.max(1000));
    let timeout = Duration::from_millis(timeout_ms.max(3000));
    let mut ticker = tokio::time::interval(heartbeat);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    let mut last_activity = Instant::now();
    let session_cancel = tokio_util::sync::CancellationToken::new();
    let mut tasks = tokio::task::JoinSet::new();
    let pending_tokens: Arc<Mutex<HashMap<String, tokio_util::sync::CancellationToken>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let exit: Result<(), String> = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Ok(()),
            _ = session_cancel.cancelled() => break Ok(()),
            _ = ticker.tick() => {
                if last_activity.elapsed() >= timeout {
                    break Err("heartbeat_timeout".into());
                }
                let payload = crate::keys::random_bytes(8);
                let _ = out_tx.try_send(WsMessage::Ping(payload.into()));
            }
            joined = tasks.join_next(), if !tasks.is_empty() => {
                let _ = joined;
            }
            message = stream.next() => {
                let Some(message) = message else { break Err("connection_closed".into()); };
                let Ok(message) = message else { break Err("connection_closed".into()); };
                last_activity = Instant::now();
                match message {
                    WsMessage::Text(text) => {
                        let parsed = match ControlMessage::decode(text.as_str()) {
                            Ok(parsed) => parsed,
                            Err(error) => break Err(error.as_str().to_string()),
                        };
                        match parsed {
                            ControlMessage::Open { request_id, kind, grant, deadline_ms } => {
                                if !matches!(kind, RequestKind::Http | RequestKind::AppWs) {
                                    let _ = send_control(out_tx, &ControlMessage::Reject {
                                        request_id,
                                        code: ErrorCode::BadRequest,
                                    }).await;
                                    continue;
                                }
                                if pending_tokens.lock().map(|map| map.contains_key(&request_id)).unwrap_or(false) {
                                    let _ = send_control(out_tx, &ControlMessage::Reject {
                                        request_id,
                                        code: ErrorCode::BadRequest,
                                    }).await;
                                    continue;
                                }
                                let request_cancel = session_cancel.child_token();
                                if let Ok(mut map) = pending_tokens.lock() {
                                    map.insert(request_id.clone(), request_cancel.clone());
                                }
                                let dispatch_state = state.clone();
                                let dispatch_out = out_tx.clone();
                                let dispatch_server = server_url.to_string();
                                let pending_map = pending_tokens.clone();
                                let request_id_task = request_id.clone();
                                let internal = internal_token.to_string();
                                tasks.spawn(async move {
                                    let result = crate::relay::dispatch::handle_open(
                                        &dispatch_state,
                                        &dispatch_server,
                                        listener_port,
                                        &internal,
                                        &request_id_task,
                                        kind,
                                        &grant,
                                        deadline_ms,
                                        request_cancel,
                                    ).await;
                                    if let Err(code) = result {
                                        tracing::warn!(
                                            request_id = %request_id_task,
                                            code = code.as_str(),
                                            "relay data open rejected"
                                        );
                                        let _ = send_control(
                                            &dispatch_out,
                                            &ControlMessage::Reject {
                                                request_id: request_id_task.clone(),
                                                code,
                                            },
                                        ).await;
                                    }
                                    if let Ok(mut map) = pending_map.lock() {
                                        map.remove(&request_id_task);
                                    }
                                });
                            }
                            ControlMessage::Cancel { request_id } => {
                                if let Ok(mut map) = pending_tokens.lock() {
                                    if let Some(token) = map.remove(&request_id) {
                                        token.cancel();
                                    }
                                }
                            }
                            ControlMessage::Close { code } => {
                                break Err(map_close_code(code).to_string());
                            }
                            _ => break Err("protocol_error".into()),
                        }
                    }
                    WsMessage::Binary(_) => break Err("protocol_error".into()),
                    WsMessage::Ping(payload) => {
                        let _ = out_tx.try_send(WsMessage::Pong(payload));
                    }
                    WsMessage::Pong(_) => {}
                    WsMessage::Close(_) => break Ok(()),
                    WsMessage::Frame(_) => {}
                }
            }
        }
    };
    session_cancel.cancel();
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    exit
}

/// Helper used by tests/diagnostics to render safe status (no secrets).
pub fn redacted_status(state: &HostState) -> serde_json::Value {
    json!({
        "relay": state.relay.status_view(),
        "listener_present": state.tunnel_port.lock().ok().and_then(|slot| *slot).is_some(),
        "protocol": PROTOCOL,
        "data_path": DATA_PATH,
    })
}
