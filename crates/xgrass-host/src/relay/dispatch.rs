//! Host-side data request dispatch: connects one independent data WSS per
//! `open`, validates structured requests, streams HTTP/SSE/Range to the fixed
//! loopback tunnel listener, and bridges Apps WebSocket frames.

use std::sync::OnceLock;
use std::time::Duration;

use axum::body::Bytes;
use futures::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue as WsHeaderValue;
use tokio_tungstenite::tungstenite::Message as WsMessage;

use xgrass_relay_protocol::data::{valid_header_name, validate_path_and_query};
use xgrass_relay_protocol::{
    allows_host_access_header, is_allowed_api_request, is_allowed_app_request, validate_target,
    DataMessage, ErrorCode, HeaderPairs, RequestKind, WsFrame, DATA_PATH, HEADER_INTERNAL_TOKEN,
    HTTP_CHUNK_MAX, MAX_UPLOAD_BYTES, WS_MESSAGE_MAX,
};

use crate::relay::client::connect_ws;
use crate::state::HostState;

fn loopback_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(0)
            .build()
            .expect("build loopback relay client")
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn handle_open(
    state: &HostState,
    server_url: &str,
    listener_port: u16,
    internal_token: &str,
    request_id: &str,
    kind: RequestKind,
    grant: &str,
    deadline_ms: u64,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<(), ErrorCode> {
    let connect_deadline = Duration::from_millis(deadline_ms.clamp(1000, 30_000));
    let connect = tokio::time::timeout(
        connect_deadline,
        connect_ws(state, server_url, DATA_PATH, grant),
    );
    let (ws, _response) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(ErrorCode::Cancelled),
        result = connect => match result {
            Ok(Ok(pair)) => pair,
            Ok(Err(error)) => {
                tracing::warn!(request_id, error, "relay data websocket failed");
                return Err(ErrorCode::UpstreamFailed);
            }
            Err(_) => {
                tracing::warn!(request_id, "relay data websocket open timed out");
                return Err(ErrorCode::OpenTimeout);
            }
        }
    };
    let (mut sink, mut stream) = ws.split();
    match kind {
        RequestKind::Http => {
            run_http(
                &mut sink,
                &mut stream,
                request_id,
                listener_port,
                internal_token,
                cancel,
            )
            .await
        }
        RequestKind::AppWs => {
            run_app_ws(
                &mut sink,
                &mut stream,
                request_id,
                listener_port,
                internal_token,
                cancel,
            )
            .await
        }
        RequestKind::Check => Err(ErrorCode::BadRequest),
    }
}

async fn send_data(
    sink: &mut futures::stream::SplitSink<crate::relay::client::RelayWs, WsMessage>,
    message: &DataMessage,
) -> bool {
    match message.encode() {
        Ok(text) => sink.send(WsMessage::Text(text.into())).await.is_ok(),
        Err(_) => false,
    }
}

async fn next_data_text(
    stream: &mut futures::stream::SplitStream<crate::relay::client::RelayWs>,
    sink: &mut futures::stream::SplitSink<crate::relay::client::RelayWs, WsMessage>,
    timeout: Duration,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<DataMessage, ErrorCode> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(ErrorCode::Timeout);
        }
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ErrorCode::Cancelled),
            next = tokio::time::timeout(remaining, stream.next()) => next,
        };
        let message = match next {
            Ok(Some(Ok(message))) => message,
            _ => return Err(ErrorCode::UpstreamFailed),
        };
        match message {
            WsMessage::Text(text) => {
                if text.len() > xgrass_relay_protocol::HEAD_MAX_BYTES {
                    return Err(ErrorCode::TooLarge);
                }
                return DataMessage::decode(text.as_str()).map_err(|_| ErrorCode::BadRequest);
            }
            WsMessage::Binary(_) => return Err(ErrorCode::BadRequest),
            WsMessage::Ping(payload) => {
                let _ = sink.send(WsMessage::Pong(payload)).await;
            }
            WsMessage::Pong(_) | WsMessage::Frame(_) => {}
            WsMessage::Close(_) => return Err(ErrorCode::Cancelled),
        }
    }
}

fn allowed_loopback_headers(
    pairs: &HeaderPairs,
    method: &str,
    target: &str,
    internal_token: &str,
) -> reqwest::header::HeaderMap {
    let mut map = reqwest::header::HeaderMap::new();
    for (name, value) in pairs {
        if !valid_header_name(name) || value.len() > 16 * 1024 {
            continue;
        }
        let allowed = matches!(
            name.as_str(),
            "authorization"
                | "origin"
                | "accept"
                | "content-type"
                | "content-length"
                | "range"
                | "if-range"
                | "if-none-match"
                | "if-modified-since"
                | "cache-control"
                | "last-event-id"
                | "x-xgrass-client"
                | "cookie"
                | "referer"
        ) || allows_host_access_header(name, method, target);
        if !allowed {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            map.append(name, value);
        }
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(internal_token) {
        map.insert(
            reqwest::header::HeaderName::from_static(HEADER_INTERNAL_TOKEN),
            value,
        );
    }
    map
}

fn hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-encoding"
    )
}

async fn run_http(
    sink: &mut futures::stream::SplitSink<crate::relay::client::RelayWs, WsMessage>,
    stream: &mut futures::stream::SplitStream<crate::relay::client::RelayWs>,
    request_id: &str,
    listener_port: u16,
    internal_token: &str,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<(), ErrorCode> {
    let first = next_data_text(stream, sink, Duration::from_secs(10), &cancel).await?;
    let (method, target, headers) = match first {
        DataMessage::RequestHead {
            request_id: got,
            method,
            path_and_query,
            headers,
        } if got == request_id => (method, path_and_query, headers),
        _ => {
            let _ = send_data(
                sink,
                &DataMessage::Error {
                    request_id: Some(request_id.to_string()),
                    code: ErrorCode::BadRequest,
                },
            )
            .await;
            return Ok(());
        }
    };
    if validate_target(&target).is_err()
        || validate_path_and_query(&target).is_err()
        || !(is_allowed_api_request(&method, &target) || is_allowed_app_request(&method, &target))
    {
        let _ = send_data(
            sink,
            &DataMessage::Error {
                request_id: Some(request_id.to_string()),
                code: ErrorCode::BadRequest,
            },
        )
        .await;
        return Ok(());
    }
    let Ok(method_parsed) = reqwest::Method::from_bytes(method.as_bytes()) else {
        let _ = send_data(
            sink,
            &DataMessage::Error {
                request_id: Some(request_id.to_string()),
                code: ErrorCode::BadRequest,
            },
        )
        .await;
        return Ok(());
    };
    let url = format!("http://127.0.0.1:{listener_port}{target}");
    let Ok(url) = reqwest::Url::parse(&url) else {
        let _ = send_data(
            sink,
            &DataMessage::Error {
                request_id: Some(request_id.to_string()),
                code: ErrorCode::BadRequest,
            },
        )
        .await;
        return Ok(());
    };
    let (body_tx, body_rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let mut body_tx = Some(body_tx);
    let header_map = allowed_loopback_headers(&headers, &method, &target, internal_token);
    let mut builder = loopback_client()
        .request(method_parsed.clone(), url)
        .headers(header_map);
    if method_parsed != reqwest::Method::GET && method_parsed != reqwest::Method::HEAD {
        let body_stream = tokio_stream::wrappers::ReceiverStream::new(body_rx);
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    } else {
        // Drop the body channel for GET/HEAD; still accept empty request_end.
        body_tx = None;
    }
    let send = builder.send();
    tokio::pin!(send);
    let mut upload_done = false;
    let mut sent_bytes = 0u64;
    let mut response = None;
    let mut failure: Option<ErrorCode> = None;
    loop {
        if response.is_some() || failure.is_some() {
            break;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                failure = Some(ErrorCode::Cancelled);
                break;
            }
            result = &mut send => {
                match result {
                    Ok(resp) => response = Some(resp),
                    Err(_) => failure = Some(ErrorCode::UpstreamFailed),
                }
                break;
            }
            message = stream.next() => {
                let Some(message) = message else {
                    failure = Some(ErrorCode::Cancelled);
                    break;
                };
                let Ok(message) = message else { failure = Some(ErrorCode::UpstreamFailed); break; };
                match message {
                    WsMessage::Binary(bytes) => {
                        if upload_done {
                            failure = Some(ErrorCode::BadRequest);
                            break;
                        }
                        if bytes.len() > HTTP_CHUNK_MAX || sent_bytes.saturating_add(bytes.len() as u64) > MAX_UPLOAD_BYTES {
                            failure = Some(ErrorCode::TooLarge);
                            break;
                        }
                        sent_bytes = sent_bytes.saturating_add(bytes.len() as u64);
                        if let Some(tx) = &body_tx {
                            if tx.send(Ok(Bytes::from(bytes.to_vec()))).await.is_err() {
                                // Upstream stopped reading (early response); keep
                                // polling the response future and stop the body.
                                body_tx = None;
                            }
                        }
                    }
                    WsMessage::Text(text) => {
                        let parsed = match DataMessage::decode(text.as_str()) {
                            Ok(parsed) => parsed,
                            Err(_) => { failure = Some(ErrorCode::BadRequest); break; }
                        };
                        match parsed {
                            DataMessage::RequestEnd { request_id: got } if got == request_id => {
                                upload_done = true;
                                body_tx = None;
                            }
                            DataMessage::Cancel { request_id: got } if got == request_id => {
                                failure = Some(ErrorCode::Cancelled);
                                break;
                            }
                            _ => { failure = Some(ErrorCode::BadRequest); break; }
                        }
                    }
                    WsMessage::Ping(payload) => {
                        let _ = sink.send(WsMessage::Pong(payload)).await;
                    }
                    WsMessage::Pong(_) | WsMessage::Frame(_) => {}
                    WsMessage::Close(_) => { failure = Some(ErrorCode::Cancelled); break; }
                }
            }
        }
    }
    drop(body_tx);
    if let Some(code) = failure {
        let _ = send_data(
            sink,
            &DataMessage::Error {
                request_id: Some(request_id.to_string()),
                code,
            },
        )
        .await;
        return Ok(());
    }
    let response = match response {
        Some(response) => response,
        None => {
            let _ = send_data(
                sink,
                &DataMessage::Error {
                    request_id: Some(request_id.to_string()),
                    code: ErrorCode::UpstreamFailed,
                },
            )
            .await;
            return Ok(());
        }
    };
    let status = response.status().as_u16();
    let mut response_headers: HeaderPairs = Vec::new();
    for (name, value) in response.headers().iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if hop_by_hop(&lower)
            || lower.starts_with("x-xgrass-relay")
            || lower.starts_with("x-xgrass-internal")
        {
            continue;
        }
        if let Ok(text) = value.to_str() {
            if text.len() <= 16 * 1024 {
                response_headers.push((lower, text.to_string()));
            }
        }
    }
    if !send_data(
        sink,
        &DataMessage::ResponseHead {
            request_id: request_id.to_string(),
            status,
            headers: response_headers,
        },
    )
    .await
    {
        return Ok(());
    }
    let mut body_stream = Box::pin(response.bytes_stream());
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = send_data(
                    sink,
                    &DataMessage::Error {
                        request_id: Some(request_id.to_string()),
                        code: ErrorCode::Cancelled,
                    },
                ).await;
                return Ok(());
            }
            message = stream.next() => {
                match message {
                    Some(Ok(WsMessage::Text(text))) => {
                        if let Ok(DataMessage::Cancel { request_id: got }) = DataMessage::decode(text.as_str()) {
                            if got == request_id {
                                let _ = send_data(
                                    sink,
                                    &DataMessage::Error {
                                        request_id: Some(request_id.to_string()),
                                        code: ErrorCode::Cancelled,
                                    },
                                ).await;
                                return Ok(());
                            }
                        }
                    }
                    Some(Ok(WsMessage::Ping(payload))) => {
                        let _ = sink.send(WsMessage::Pong(payload)).await;
                    }
                    Some(Ok(WsMessage::Pong(_))) | Some(Ok(WsMessage::Frame(_))) => {}
                    Some(Ok(WsMessage::Binary(_))) => {}
                    Some(Ok(WsMessage::Close(_))) | None => {
                        return Ok(());
                    }
                    Some(Err(_)) => {
                        return Ok(());
                    }
                }
            }
            chunk = body_stream.next() => {
                match chunk {
                    Some(Ok(bytes)) => {
                        let mut offset = 0usize;
                        let raw = bytes.as_ref();
                        while offset < raw.len() {
                            let end = (offset + HTTP_CHUNK_MAX).min(raw.len());
                            let piece = raw[offset..end].to_vec();
                            let sent = tokio::select! {
                                biased;
                                _ = cancel.cancelled() => false,
                                sent = sink.send(WsMessage::Binary(piece.into())) => sent.is_ok(),
                            };
                            if !sent {
                                return Ok(());
                            }
                            offset = end;
                        }
                    }
                    Some(Err(_)) => {
                        let _ = send_data(
                            sink,
                            &DataMessage::Error {
                                request_id: Some(request_id.to_string()),
                                code: ErrorCode::UpstreamFailed,
                            },
                        ).await;
                        return Ok(());
                    }
                    None => {
                        let _ = send_data(
                            sink,
                            &DataMessage::ResponseEnd {
                                request_id: request_id.to_string(),
                            },
                        ).await;
                        return Ok(());
                    }
                }
            }
        }
    }
}

async fn run_app_ws(
    sink: &mut futures::stream::SplitSink<crate::relay::client::RelayWs, WsMessage>,
    stream: &mut futures::stream::SplitStream<crate::relay::client::RelayWs>,
    request_id: &str,
    listener_port: u16,
    internal_token: &str,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<(), ErrorCode> {
    let first = match next_data_text(stream, sink, Duration::from_secs(10), &cancel).await {
        Ok(message) => message,
        Err(_) => return Ok(()),
    };
    let (target, origin, cookie, protocols) = match first {
        DataMessage::WsOpen {
            request_id: got,
            path_and_query,
            origin,
            cookie,
            protocols,
        } if got == request_id => (path_and_query, origin, cookie, protocols),
        _ => {
            let _ = send_data(
                sink,
                &DataMessage::WsReject {
                    request_id: request_id.to_string(),
                    code: ErrorCode::BadRequest,
                },
            )
            .await;
            return Ok(());
        }
    };
    if validate_target(&target).is_err()
        || validate_path_and_query(&target).is_err()
        || !is_allowed_app_request("GET", &target)
    {
        let _ = send_data(
            sink,
            &DataMessage::WsReject {
                request_id: request_id.to_string(),
                code: ErrorCode::BadRequest,
            },
        )
        .await;
        return Ok(());
    }
    // Only xg_app_* cookies are ever forwarded to the loopback listener.
    let cookie_header = cookie.as_deref().map(|raw| {
        raw.split(';')
            .filter_map(|piece| {
                let (name, value) = piece.trim().split_once('=')?;
                if name.starts_with("xg_app_")
                    && !name.is_empty()
                    && value.len() <= 1024
                    && name.len() <= 128
                {
                    Some(format!("{}={}", name.trim(), value.trim()))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    });
    let url = format!("ws://127.0.0.1:{listener_port}{target}");
    let mut request = match url.as_str().into_client_request() {
        Ok(request) => request,
        Err(_) => {
            let _ = send_data(
                sink,
                &DataMessage::WsReject {
                    request_id: request_id.to_string(),
                    code: ErrorCode::BadRequest,
                },
            )
            .await;
            return Ok(());
        }
    };
    if let Ok(value) = WsHeaderValue::from_str(internal_token) {
        request.headers_mut().insert(HEADER_INTERNAL_TOKEN, value);
    }
    if let Some(origin) = origin {
        if let Ok(value) = WsHeaderValue::from_str(&origin) {
            request.headers_mut().insert("origin", value);
        }
    }
    if let Some(cookie_header) = cookie_header {
        if !cookie_header.is_empty() {
            if let Ok(value) = WsHeaderValue::from_str(&cookie_header) {
                request.headers_mut().insert("cookie", value);
            }
        }
    }
    if !protocols.is_empty() {
        if let Ok(value) = WsHeaderValue::from_str(&protocols.join(", ")) {
            request
                .headers_mut()
                .insert("sec-websocket-protocol", value);
        }
    }
    let upstream = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Ok(()),
        result = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::connect_async(request)) => result,
    };
    let (upstream_ws, response) = match upstream {
        Ok(Ok(pair)) => pair,
        _ => {
            let _ = send_data(
                sink,
                &DataMessage::WsReject {
                    request_id: request_id.to_string(),
                    code: ErrorCode::UpstreamFailed,
                },
            )
            .await;
            return Ok(());
        }
    };
    if response.status() != tokio_tungstenite::tungstenite::http::StatusCode::SWITCHING_PROTOCOLS {
        let _ = send_data(
            sink,
            &DataMessage::WsReject {
                request_id: request_id.to_string(),
                code: ErrorCode::UpstreamFailed,
            },
        )
        .await;
        return Ok(());
    }
    let selected = response
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    if let Some(selected) = &selected {
        if !protocols.iter().any(|item| item == selected) {
            let _ = send_data(
                sink,
                &DataMessage::WsReject {
                    request_id: request_id.to_string(),
                    code: ErrorCode::BadRequest,
                },
            )
            .await;
            return Ok(());
        }
    }
    if !send_data(
        sink,
        &DataMessage::WsAccept {
            request_id: request_id.to_string(),
            subprotocol: selected,
        },
    )
    .await
    {
        return Ok(());
    }
    let (mut upstream_sink, mut upstream_stream) = upstream_ws.split();
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            message = stream.next() => {
                let Some(Ok(message)) = message else { break; };
                match message {
                    WsMessage::Binary(bytes) => {
                        if bytes.len() > WS_MESSAGE_MAX + 1 {
                            let _ = upstream_sink.send(WsMessage::Close(None)).await;
                            break;
                        }
                        let Ok(frame) = WsFrame::decode(bytes.as_ref()) else { break; };
                        match frame {
                            WsFrame::Text(text) => {
                                if upstream_sink.send(WsMessage::Text(text.into())).await.is_err() { break; }
                            }
                            WsFrame::Binary(payload) => {
                                if upstream_sink.send(WsMessage::Binary(payload.into())).await.is_err() { break; }
                            }
                            WsFrame::Close { code, reason } => {
                                let _ = upstream_sink.send(WsMessage::Close(Some(
                                    tokio_tungstenite::tungstenite::protocol::CloseFrame {
                                        code: code.into(),
                                        reason: reason.into(),
                                    },
                                ))).await;
                                break;
                            }
                        }
                    }
                    WsMessage::Text(_) => break,
                    WsMessage::Ping(payload) => {
                        let _ = sink.send(WsMessage::Pong(payload)).await;
                    }
                    WsMessage::Pong(_) | WsMessage::Frame(_) => {}
                    WsMessage::Close(_) => {
                        let _ = upstream_sink.send(WsMessage::Close(None)).await;
                        break;
                    }
                }
            }
            message = upstream_stream.next() => {
                let Some(Ok(message)) = message else {
                    let _ = send_data(sink, &DataMessage::Error {
                        request_id: Some(request_id.to_string()),
                        code: ErrorCode::UpstreamFailed,
                    }).await;
                    break;
                };
                let frame = match message {
                    WsMessage::Text(text) => WsFrame::Text(text.to_string()),
                    WsMessage::Binary(bytes) => WsFrame::Binary(bytes.to_vec()),
                    WsMessage::Close(frame) => {
                        let (code, reason) = frame
                            .map(|f| (u16::from(f.code), f.reason.to_string()))
                            .unwrap_or((1000, String::new()));
                        WsFrame::Close { code, reason }
                    }
                    WsMessage::Ping(payload) => {
                        let _ = upstream_sink.send(WsMessage::Pong(payload)).await;
                        continue;
                    }
                    WsMessage::Pong(_) | WsMessage::Frame(_) => continue,
                };
                let Ok(bytes) = frame.encode() else { continue; };
                let is_close = matches!(frame, WsFrame::Close { .. });
                if sink.send(WsMessage::Binary(bytes.into())).await.is_err() {
                    break;
                }
                if is_close {
                    break;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::allowed_loopback_headers;

    fn pairs(value: &str) -> xgrass_relay_protocol::HeaderPairs {
        vec![
            ("x-tasks-access".to_string(), value.to_string()),
            ("x-unlisted".to_string(), "nope".to_string()),
        ]
    }

    #[test]
    fn loopback_headers_allow_tasks_access_only_for_exact_capability_routes() {
        for target in [
            "/apps/release/tasks/tasks/board",
            "/apps/release/tasks/tasks/board?limit=20",
            "/apps/release/tasks/tasks/events",
            "/apps/release/tasks/tasks/events?since=3",
            "/apps/release/tasks/focus",
            "/apps/release/tasks/focus?after=8&wait=20000",
        ] {
            let map = allowed_loopback_headers(&pairs("capability"), "GET", target, "internal");
            assert_eq!(
                map.get("x-tasks-access")
                    .and_then(|value| value.to_str().ok()),
                Some("capability"),
                "{target}"
            );
            assert!(map.get("x-unlisted").is_none(), "{target}");
            assert!(map.get("x-xgrass-relay-internal").is_some(), "{target}");
        }
        for (method, target) in [
            ("POST", "/apps/release/tasks/focus"),
            ("GET", "/apps/release/tasks/focus/extra"),
            ("GET", "/apps/release/tasks/tasks/board/"),
            ("GET", "/apps/release/tasks/ui/ui/index.html"),
            ("GET", "/apps/release/other/tasks/board"),
            ("GET", "/apps/dev/7/tasks/tasks/board"),
            ("GET", "/apps/__launch"),
            ("POST", "/apps/__launch/exchange"),
        ] {
            let map = allowed_loopback_headers(&pairs("capability"), method, target, "internal");
            assert!(map.get("x-tasks-access").is_none(), "{method} {target}");
            assert!(map.get("x-unlisted").is_none(), "{method} {target}");
        }
        let oversized = pairs(&"a".repeat(16 * 1024 + 1));
        let map = allowed_loopback_headers(
            &oversized,
            "GET",
            "/apps/release/tasks/tasks/board",
            "internal",
        );
        assert!(map.get("x-tasks-access").is_none());
        let invalid_value = pairs("bad\r\nvalue");
        let map = allowed_loopback_headers(
            &invalid_value,
            "GET",
            "/apps/release/tasks/tasks/board",
            "internal",
        );
        assert!(map.get("x-tasks-access").is_none());
    }

    fn library_pairs(value: &str) -> xgrass_relay_protocol::HeaderPairs {
        vec![
            ("x-library-access".to_string(), value.to_string()),
            ("x-tasks-access".to_string(), value.to_string()),
            ("x-unlisted".to_string(), "nope".to_string()),
        ]
    }

    #[test]
    fn loopback_headers_allow_library_access_only_for_capability_routes() {
        for (method, target) in [
            ("GET", "/apps/release/library/library/documents"),
            ("POST", "/apps/release/library/library/search"),
            ("GET", "/apps/release/library/focus?after=1"),
            ("PUT", "/apps/release/library/library/schema"),
        ] {
            let map =
                allowed_loopback_headers(&library_pairs("capability"), method, target, "internal");
            assert_eq!(
                map.get("x-library-access")
                    .and_then(|value| value.to_str().ok()),
                Some("capability"),
                "{method} {target}"
            );
            assert!(map.get("x-tasks-access").is_none(), "{method} {target}");
            assert!(map.get("x-unlisted").is_none(), "{method} {target}");
        }
        for (method, target) in [
            ("GET", "/apps/release/library/ui/ui/index.html"),
            ("GET", "/apps/release/tasks/tasks/board"),
            ("POST", "/apps/release/library/focus"),
            ("GET", "/apps/dev/7/library/library/documents"),
        ] {
            let map =
                allowed_loopback_headers(&library_pairs("capability"), method, target, "internal");
            assert!(map.get("x-library-access").is_none(), "{method} {target}");
        }
    }

    #[test]
    fn loopback_headers_forward_future_capability_by_path_convention() {
        let pairs = vec![
            ("x-notes-access".to_string(), "token".to_string()),
            ("x-pty-access".to_string(), "pty".to_string()),
        ];
        let map = allowed_loopback_headers(
            &pairs,
            "POST",
            "/apps/release/notes/notes/items",
            "internal",
        );
        assert_eq!(
            map.get("x-notes-access")
                .and_then(|value| value.to_str().ok()),
            Some("token")
        );
        assert!(map.get("x-pty-access").is_none());
        let blocked = allowed_loopback_headers(
            &pairs,
            "GET",
            "/apps/release/notes/ui/index.html",
            "internal",
        );
        assert!(blocked.get("x-notes-access").is_none());
    }

    #[test]
    fn loopback_headers_forward_schedule_access_only_for_capability_routes() {
        let pairs = vec![
            (
                "x-schedule-access".to_string(),
                "schedule-token".to_string(),
            ),
            ("x-tasks-access".to_string(), "tasks-token".to_string()),
        ];
        for (method, target) in [
            ("GET", "/apps/release/schedule/schedule"),
            ("PATCH", "/apps/release/schedule/schedule/abc"),
            ("GET", "/apps/release/schedule/focus"),
            ("POST", "/apps/release/schedule/schedule/abc/run"),
        ] {
            let map = allowed_loopback_headers(&pairs, method, target, "internal");
            assert_eq!(
                map.get("x-schedule-access")
                    .and_then(|value| value.to_str().ok()),
                Some("schedule-token"),
                "{method} {target}"
            );
            assert!(map.get("x-tasks-access").is_none(), "{method} {target}");
        }
        for (method, target) in [
            ("GET", "/apps/release/schedule/ui/index.html"),
            ("GET", "/apps/dev/7/schedule/schedule"),
            ("GET", "/apps/release/tasks/tasks/board"),
        ] {
            let map = allowed_loopback_headers(&pairs, method, target, "internal");
            assert!(map.get("x-schedule-access").is_none(), "{method} {target}");
        }
    }
}
