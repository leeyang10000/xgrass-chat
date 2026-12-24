//! Streaming HTTP bridge between an ingress client and one paired Host data
//! connection. Business body chunks are forwarded raw with bounded backpressure
//! and counted exactly once when delivered.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use futures::StreamExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::{
    DataMessage, ErrorCode, HeaderPairs, HTTP_CHUNK_MAX, MAX_UPLOAD_BYTES,
};

use crate::relay::access::AccessContext;
use crate::relay::registry::{ActiveStream, DataEvent, DataLink, RelayRegistry};

pub struct RelayHttpRequest {
    pub access: AccessContext,
    pub request_id: String,
    pub harness_id: String,
    pub method: String,
    pub path_and_query: String,
    pub headers: HeaderPairs,
    pub long_stream: bool,
    pub body: Body,
}

pub enum ResponseIntercept {
    None,
    /// `/api/apps/open`: parse bounded JSON response and bind the one-time
    /// launch ticket to this relay access session.
    AppsOpen {
        path_prefix_fallback: String,
    },
    /// `/api/events`: bind launch tickets carried by streamed `app-open`
    /// Server-Sent Events as they pass through.
    AppsEvents,
    /// `/apps/__launch/exchange`: bind returned `xg_app_*` cookies to this
    /// access session and path prefix.
    AppsExchange {
        path_prefix: String,
    },
}

const APP_LAUNCH_TICKET_TTL: Duration = Duration::from_secs(60);
const MAX_SSE_LINE_BYTES: usize = 256 * 1024;
const MAX_SSE_EVENT_BYTES: usize = 512 * 1024;

pub struct UsageAccum {
    pub upload: AtomicU64,
    pub download: AtomicU64,
    pub requests: AtomicU64,
}

pub struct RelayHttpResult {
    pub response: axum::response::Response,
    pub usage: Arc<UsageAccum>,
}

pub fn error_code_to_status(code: ErrorCode) -> (StatusCode, &'static str) {
    match code {
        ErrorCode::Offline => (StatusCode::SERVICE_UNAVAILABLE, "offline"),
        ErrorCode::Revoked => (StatusCode::FORBIDDEN, "revoked"),
        ErrorCode::Busy => (StatusCode::TOO_MANY_REQUESTS, "busy"),
        ErrorCode::OpenTimeout => (StatusCode::GATEWAY_TIMEOUT, "open_timeout"),
        ErrorCode::UnsupportedProtocol => (StatusCode::BAD_REQUEST, "unsupported_protocol"),
        ErrorCode::UpstreamFailed => (StatusCode::BAD_GATEWAY, "upstream_failed"),
        ErrorCode::Cancelled => (StatusCode::BAD_GATEWAY, "cancelled"),
        ErrorCode::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
        ErrorCode::BadRequest => (StatusCode::BAD_REQUEST, "bad_request"),
        ErrorCode::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
        ErrorCode::Timeout => (StatusCode::GATEWAY_TIMEOUT, "timeout"),
        ErrorCode::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
        ErrorCode::Banned => (StatusCode::FORBIDDEN, "banned"),
        ErrorCode::RemoteDenied => (StatusCode::FORBIDDEN, "remote_denied"),
        ErrorCode::Internal => (StatusCode::BAD_GATEWAY, "internal"),
        ErrorCode::Rejected => (StatusCode::BAD_GATEWAY, "rejected"),
    }
}

pub fn status_for_code(code: &str) -> StatusCode {
    match code {
        "offline" | "harness_offline" => StatusCode::SERVICE_UNAVAILABLE,
        "busy" | "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
        "open_timeout" => StatusCode::GATEWAY_TIMEOUT,
        "unsupported_protocol" | "bad_request" | "forbidden_origin" => StatusCode::BAD_REQUEST,
        "revoked" | "remote_denied" | "user_banned" | "harness_banned" | "client_banned"
        | "banned" | "forbidden" | "unauthorized" => StatusCode::FORBIDDEN,
        "upstream_failed" | "cancelled" | "internal" | "rejected" => StatusCode::BAD_GATEWAY,
        "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        _ => StatusCode::BAD_GATEWAY,
    }
}

/// Forward one HTTP request over an already paired data link and return a
/// streaming response. The returned `usage` must be finalized by the caller
/// once the response body completes.
pub async fn forward_http(
    registry: Arc<RelayRegistry>,
    link: DataLink,
    active: ActiveStream,
    request: RelayHttpRequest,
    intercept: ResponseIntercept,
) -> Result<RelayHttpResult, (StatusCode, ErrorCode)> {
    let RelayHttpRequest {
        access,
        request_id,
        harness_id: _harness_id,
        method,
        path_and_query,
        headers: request_headers,
        long_stream: _long_stream,
        body,
    } = request;
    let DataLink { tx, mut rx, cancel } = link;
    let wire_request_id = request_id;
    let head = DataMessage::RequestHead {
        request_id: wire_request_id.clone(),
        method: method.clone(),
        path_and_query: path_and_query.clone(),
        headers: request_headers.clone(),
    };
    if let Err(code) = tx
        .send(crate::relay::registry::DataWire::Text(
            match head.encode() {
                Ok(text) => text,
                Err(code) => return Err((error_code_to_status(code).0, code)),
            },
        ))
        .await
    {
        let _ = code;
        return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
    }

    let usage = Arc::new(UsageAccum {
        upload: AtomicU64::new(0),
        download: AtomicU64::new(0),
        requests: AtomicU64::new(1),
    });
    let upload_usage = usage.clone();
    let upload_wire_id = wire_request_id.clone();
    let upload_cancel = cancel.child_token();
    let upload_active_cancel = active.cancel.clone();
    let upload_tx = tx.clone();
    let upload_task = tokio::spawn(async move {
        let mut body_stream = body.into_data_stream();
        let mut sent = 0u64;
        let mut normal_end = true;
        loop {
            let next = tokio::select! {
                biased;
                _ = upload_cancel.cancelled() => {
                    normal_end = false;
                    break;
                }
                _ = upload_active_cancel.cancelled() => {
                    normal_end = false;
                    break;
                }
                next = body_stream.next() => next,
            };
            match next {
                None => break,
                Some(Err(_)) => {
                    normal_end = false;
                    if let Ok(text) = (DataMessage::Cancel {
                        request_id: upload_wire_id.clone(),
                    })
                    .encode()
                    {
                        let _ = upload_tx
                            .send(crate::relay::registry::DataWire::Text(text))
                            .await;
                    }
                    break;
                }
                Some(Ok(chunk)) => {
                    if sent.saturating_add(chunk.len() as u64) > MAX_UPLOAD_BYTES {
                        normal_end = false;
                        let _ = upload_tx
                            .send(crate::relay::registry::DataWire::Text(
                                (DataMessage::Error {
                                    request_id: Some(upload_wire_id.clone()),
                                    code: ErrorCode::TooLarge,
                                })
                                .encode()
                                .unwrap_or_default(),
                            ))
                            .await;
                        break;
                    }
                    let mut offset = 0usize;
                    let bytes = chunk.as_ref();
                    while offset < bytes.len() {
                        let end = (offset + HTTP_CHUNK_MAX).min(bytes.len());
                        let piece = bytes[offset..end].to_vec();
                        let result = tokio::select! {
                            biased;
                            _ = upload_cancel.cancelled() => Err(()),
                            _ = upload_active_cancel.cancelled() => Err(()),
                            result = upload_tx.send(crate::relay::registry::DataWire::Binary(piece)) => result.map_err(|_| ()),
                        };
                        if result.is_err() {
                            normal_end = false;
                            return finish_upload(upload_usage.clone(), &upload_wire_id, sent);
                        }
                        sent = sent.saturating_add((end - offset) as u64);
                        upload_usage.upload.store(sent, Ordering::Relaxed);
                        offset = end;
                    }
                }
            }
        }
        if normal_end {
            if let Ok(text) = (DataMessage::RequestEnd {
                request_id: upload_wire_id.clone(),
            })
            .encode()
            {
                let _ = upload_tx
                    .send(crate::relay::registry::DataWire::Text(text))
                    .await;
            }
        }
        finish_upload(upload_usage, &upload_wire_id, sent);
    });

    let first_deadline = Duration::from_millis(registry.config.first_response_ms);
    let head_message = tokio::select! {
        biased;
        _ = active.cancel.cancelled() => {
            return Err((StatusCode::BAD_GATEWAY, ErrorCode::Cancelled));
        }
        message = tokio::time::timeout(first_deadline, rx.recv()) => match message {
            Ok(Some(DataEvent::Text(message))) => message,
            Ok(Some(DataEvent::Binary(_))) => return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed)),
            Ok(Some(DataEvent::Closed)) | Ok(None) => return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed)),
            Err(_) => return Err((StatusCode::GATEWAY_TIMEOUT, ErrorCode::Timeout)),
        }
    };
    let (status, headers) = match head_message {
        DataMessage::ResponseHead {
            request_id,
            status,
            headers,
        } => {
            if request_id != wire_request_id {
                return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
            }
            if status == 101 {
                return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
            }
            (status, headers)
        }
        DataMessage::Error { code, .. } => {
            cancel.cancel();
            return Err((error_code_to_status(code).0, code));
        }
        DataMessage::Cancel { .. } => {
            cancel.cancel();
            return Err((StatusCode::BAD_GATEWAY, ErrorCode::Cancelled));
        }
        _ => return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed)),
    };
    let Ok(status_code) = StatusCode::from_u16(status) else {
        return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
    };

    // Bind launch ticket / app cookies at the boundary where headers arrive.
    // Use the same Path/Domain rules as the outbound filter so a 2xx JSON
    // body is never returned unless a bindable cookie will be issued.
    match &intercept {
        ResponseIntercept::AppsExchange { path_prefix } => {
            if status_code.is_success()
                && !bind_apps_exchange_cookies(&registry, &access, &headers, path_prefix)
            {
                cancel.cancel();
                return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
            }
        }
        _ => {}
    }

    if let ResponseIntercept::AppsOpen { .. } = &intercept {
        return collect_apps_open(
            registry,
            active,
            cancel,
            rx,
            wire_request_id,
            status_code,
            headers,
            access,
            usage,
            upload_task,
        )
        .await;
    }

    let mut response = axum::response::Response::new(Body::empty());
    *response.status_mut() = status_code;
    {
        let out_headers = response.headers_mut();
        for (name, value) in &headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_bytes(value.as_bytes()),
            ) {
                out_headers.append(name, value);
            }
        }
        strip_stream_framing_headers(out_headers);
    }

    let apps_events =
        matches!(intercept, ResponseIntercept::AppsEvents) && status_code.is_success();
    let (body_tx, body_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let response_usage = usage.clone();
    let response_cancel = cancel.clone();
    let stream_cancel = active.cancel.clone();
    let response_registry = registry.clone();
    let response_access = access;
    let response_wire_id = wire_request_id.clone();
    let response_task = tokio::spawn(async move {
        let mut sse_parser = apps_events.then(SseAppTicketParser::default);
        // Only a matching `ResponseEnd` completes the body normally. Anything
        // else after headers (including a bare upstream close, a cancel with
        // no queued end frame, or a mismatched end frame) terminates the body
        // with an error so the ingress client can never mistake a truncated
        // response for a complete body. Already-queued frames still drain
        // after cancel so a complete response is not lost.
        loop {
            match poll_body_event(&mut rx, &response_cancel, &stream_cancel).await {
                BodyPoll::Event(DataEvent::Binary(bytes)) => {
                    if bytes.len() > HTTP_CHUNK_MAX {
                        send_body_error(
                            &body_tx,
                            std::io::ErrorKind::InvalidData,
                            "relay chunk too large",
                        )
                        .await;
                        break;
                    }
                    if let Some(parser) = sse_parser.as_mut() {
                        for (ticket, url) in parser.feed(&bytes) {
                            bind_event_app_ticket(
                                &response_registry,
                                &response_access,
                                &ticket,
                                &url,
                            );
                        }
                    }
                    let len = bytes.len() as u64;
                    if body_tx.send(Ok(bytes)).await.is_err() {
                        break;
                    }
                    response_usage.download.fetch_add(len, Ordering::Relaxed);
                }
                BodyPoll::Event(DataEvent::Text(DataMessage::ResponseEnd { request_id }))
                    if request_id == response_wire_id =>
                {
                    break;
                }
                BodyPoll::Event(DataEvent::Text(DataMessage::ResponseEnd { .. })) => {
                    send_body_error(
                        &body_tx,
                        std::io::ErrorKind::InvalidData,
                        "mismatched relay response end",
                    )
                    .await;
                    break;
                }
                BodyPoll::Event(DataEvent::Text(DataMessage::Error { .. }))
                | BodyPoll::Event(DataEvent::Text(DataMessage::Cancel { .. })) => {
                    // Headers were already delivered: abort the body stream
                    // directly instead of appending an error body.
                    send_body_error(
                        &body_tx,
                        std::io::ErrorKind::BrokenPipe,
                        "relay stream aborted",
                    )
                    .await;
                    break;
                }
                BodyPoll::Event(DataEvent::Text(_)) => {
                    send_body_error(
                        &body_tx,
                        std::io::ErrorKind::InvalidData,
                        "unexpected relay response frame",
                    )
                    .await;
                    break;
                }
                BodyPoll::Event(DataEvent::Closed) | BodyPoll::Disconnected => {
                    send_body_error(
                        &body_tx,
                        std::io::ErrorKind::UnexpectedEof,
                        "relay stream closed before response end",
                    )
                    .await;
                    break;
                }
                BodyPoll::Cancelled => {
                    send_body_error(
                        &body_tx,
                        std::io::ErrorKind::Interrupted,
                        "relay stream cancelled before response end",
                    )
                    .await;
                    break;
                }
            }
        }
        response_cancel.cancel();
        drop(body_tx);
        let upload = response_usage.upload.load(Ordering::Relaxed);
        let download = response_usage.download.load(Ordering::Relaxed);
        let requests = response_usage.requests.load(Ordering::Relaxed);
        response_registry
            .usage
            .record(
                &response_access.user_id,
                &response_access.harness_id,
                Some(&response_access.client_id),
                upload,
                download,
                requests,
            )
            .await;
    });
    struct CancelOnDrop(CancellationToken);
    impl Drop for CancelOnDrop {
        fn drop(&mut self) {
            self.0.cancel();
        }
    }
    let guard = CancelOnDrop(cancel);
    let body_stream = futures::stream::unfold(
        (body_rx, response_task, upload_task, active, guard),
        |(mut rx, response_task, upload_task, active, guard)| async move {
            match rx.recv().await {
                Some(item) => Some((item, (rx, response_task, upload_task, active, guard))),
                None => {
                    // Explicitly hold the guard until the tasks are drained.
                    drop(guard);
                    let _ = active;
                    let _ = response_task.await;
                    let _ = upload_task.await;
                    None
                }
            }
        },
    );
    *response.body_mut() = Body::from_stream(body_stream);
    Ok(RelayHttpResult { response, usage })
}

pub(crate) fn strip_stream_framing_headers(headers: &mut HeaderMap) {
    for name in [
        "content-length",
        "transfer-encoding",
        "connection",
        "keep-alive",
        "upgrade",
        "proxy-connection",
        "te",
        "trailer",
    ] {
        headers.remove(name);
    }
}

fn finish_upload(usage: Arc<UsageAccum>, _id: &str, sent: u64) {
    usage.upload.store(sent, Ordering::Relaxed);
}

enum BodyPoll {
    Event(DataEvent),
    Cancelled,
    Disconnected,
}

fn try_queued_or_cancel(rx: &mut mpsc::Receiver<DataEvent>) -> BodyPoll {
    match rx.try_recv() {
        Ok(event) => BodyPoll::Event(event),
        Err(mpsc::error::TryRecvError::Empty) => BodyPoll::Cancelled,
        Err(mpsc::error::TryRecvError::Disconnected) => BodyPoll::Disconnected,
    }
}

/// Prefer already-queued frames over cancel so a complete response is not
/// dropped when the upstream closes. Cancel with an empty queue stops
/// promptly instead of waiting for a future frame.
async fn poll_body_event(
    rx: &mut mpsc::Receiver<DataEvent>,
    cancel_a: &CancellationToken,
    cancel_b: &CancellationToken,
) -> BodyPoll {
    tokio::select! {
        biased;
        _ = cancel_a.cancelled() => try_queued_or_cancel(rx),
        _ = cancel_b.cancelled() => try_queued_or_cancel(rx),
        event = rx.recv() => match event {
            Some(event) => BodyPoll::Event(event),
            None => BodyPoll::Disconnected,
        },
    }
}

async fn send_body_error(
    body_tx: &mpsc::Sender<Result<Bytes, std::io::Error>>,
    kind: std::io::ErrorKind,
    message: &'static str,
) {
    let _ = body_tx.send(Err(std::io::Error::new(kind, message))).await;
}

async fn collect_apps_open(
    registry: Arc<RelayRegistry>,
    active: ActiveStream,
    cancel: tokio_util::sync::CancellationToken,
    mut rx: mpsc::Receiver<DataEvent>,
    wire_request_id: String,
    status: StatusCode,
    headers: HeaderPairs,
    access: AccessContext,
    usage: Arc<UsageAccum>,
    upload_task: tokio::task::JoinHandle<()>,
) -> Result<RelayHttpResult, (StatusCode, ErrorCode)> {
    const MAX_INTERCEPT: usize = 64 * 1024;
    let mut body = Vec::new();
    loop {
        let next = tokio::select! {
            biased;
            _ = active.cancel.cancelled() => match try_queued_or_cancel(&mut rx) {
                BodyPoll::Event(event) => Some(event),
                BodyPoll::Cancelled => return Err((StatusCode::BAD_GATEWAY, ErrorCode::Cancelled)),
                BodyPoll::Disconnected => {
                    return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed))
                }
            },
            next = tokio::time::timeout(Duration::from_secs(15), rx.recv()) => match next {
                Ok(next) => next,
                Err(_) => return Err((StatusCode::GATEWAY_TIMEOUT, ErrorCode::Timeout)),
            }
        };
        match next {
            Some(DataEvent::Binary(bytes)) => {
                if body.len().saturating_add(bytes.len()) > MAX_INTERCEPT {
                    cancel.cancel();
                    return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
                }
                body.extend_from_slice(&bytes);
                usage
                    .download
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Some(DataEvent::Text(DataMessage::ResponseEnd { request_id }))
                if request_id == wire_request_id =>
            {
                break;
            }
            Some(DataEvent::Text(DataMessage::Error { code, .. })) => {
                cancel.cancel();
                return Err((error_code_to_status(code).0, code));
            }
            Some(DataEvent::Text(DataMessage::ResponseHead { .. })) => {
                cancel.cancel();
                return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
            }
            _ => {
                cancel.cancel();
                return Err((StatusCode::BAD_GATEWAY, ErrorCode::UpstreamFailed));
            }
        }
    }
    cancel.cancel();
    let _ = upload_task.await;
    if status.is_success() {
        if let Ok(parsed) = serde_json::from_slice::<Value>(&body) {
            if let (Some(ticket), Some(url)) = (
                parsed.get("launch_ticket").and_then(Value::as_str),
                parsed.get("url").and_then(Value::as_str),
            ) {
                if let Some(prefix) = path_prefix_from_app_url(url) {
                    if let Err(error) = registry.access.bind_app_ticket(
                        &access.access_id,
                        ticket,
                        &access.harness_id,
                        &prefix,
                        APP_LAUNCH_TICKET_TTL,
                    ) {
                        tracing::warn!(
                            harness_id = %access.harness_id,
                            error,
                            "relay failed to bind apps/open launch ticket"
                        );
                    }
                } else {
                    tracing::warn!(
                        harness_id = %access.harness_id,
                        "relay ignored apps/open launch ticket for an unbindable app URL"
                    );
                }
            }
        }
    }
    let upload = usage.upload.load(Ordering::Relaxed);
    let download = usage.download.load(Ordering::Relaxed);
    registry
        .usage
        .record(
            &access.user_id,
            &access.harness_id,
            Some(&access.client_id),
            upload,
            download,
            1,
        )
        .await;
    let mut response = axum::response::Response::new(Body::from(body));
    *response.status_mut() = status;
    {
        let out_headers = response.headers_mut();
        for (name, value) in &headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_bytes(value.as_bytes()),
            ) {
                out_headers.append(name, value);
            }
        }
    }
    Ok(RelayHttpResult { response, usage })
}

/// True when `path` is exactly `prefix` or a nested path under it.
pub fn app_path_under_prefix(path: &str, prefix: &str) -> bool {
    !prefix.is_empty() && (path == prefix || path.starts_with(&format!("{prefix}/")))
}

fn bind_apps_exchange_cookies(
    registry: &RelayRegistry,
    access: &AccessContext,
    headers: &HeaderPairs,
    path_prefix: &str,
) -> bool {
    let mut bound = false;
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let Some((_cookie_name, cookie_value, cookie_path)) = parse_app_cookie(value) else {
            continue;
        };
        if !app_path_under_prefix(&cookie_path, path_prefix) {
            continue;
        }
        if registry.access.bind_app_cookie(
            &access.access_id,
            &cookie_value,
            &access.harness_id,
            &cookie_path,
        ) {
            bound = true;
        }
    }
    bound
}

/// Parse a Host `Set-Cookie` for an app session. Path must be the internal
/// `/apps/...` prefix (never the public `/n/{label}` form). Cookies with a
/// Domain attribute are rejected so bind and the outbound filter stay aligned.
pub fn parse_app_cookie(raw: &str) -> Option<(String, String, String)> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let name = name.trim().to_string();
    let value = value.trim().to_string();
    if !name.starts_with("xg_app_") || value.is_empty() || value.len() > 256 {
        return None;
    }
    let mut path = None;
    for attr in parts {
        let attr = attr.trim();
        let Some((key, val)) = attr.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if key.eq_ignore_ascii_case("domain") {
            return None;
        }
        if key.eq_ignore_ascii_case("path") {
            if val.starts_with("/apps/") && !val.contains("..") && !val.contains('\\') {
                path = Some(val.to_string());
            } else {
                return None;
            }
        }
    }
    Some((name, value, path?))
}

pub fn path_prefix_from_app_url(url: &str) -> Option<String> {
    let path = url.split('?').next().unwrap_or(url);
    if !path.starts_with("/apps/") || path.contains("..") || path.contains('\\') {
        return None;
    }
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.first() != Some(&"apps") {
        return None;
    }
    match segments.get(1).copied()? {
        "release" => {
            let id = segments.get(2)?;
            if id.is_empty() || segments.len() <= 3 {
                return None;
            }
            Some(format!("/apps/release/{id}"))
        }
        "dev" => {
            let task = segments.get(2)?;
            let id = segments.get(3)?;
            if task.is_empty() || id.is_empty() || segments.len() <= 4 {
                return None;
            }
            Some(format!("/apps/dev/{task}/{id}"))
        }
        _ => None,
    }
}

/// Incremental Server-Sent Events parser for `app-open` launch tickets. It
/// only extracts `launch_ticket`/`url` pairs from complete events and bounds
/// buffering per line/event; malformed frames are skipped without affecting
/// the forwarded byte stream.
#[derive(Default)]
struct SseAppTicketParser {
    line: Vec<u8>,
    line_overflow: bool,
    data: Vec<u8>,
    event_has_data: bool,
    data_overflow: bool,
    skip_lf: bool,
}

impl SseAppTicketParser {
    fn feed(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for &byte in chunk {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\r' => {
                    self.finish_line(&mut found);
                    self.skip_lf = true;
                }
                b'\n' => self.finish_line(&mut found),
                _ => {
                    if !self.line_overflow {
                        if self.line.len() < MAX_SSE_LINE_BYTES {
                            self.line.push(byte);
                        } else {
                            self.line_overflow = true;
                        }
                    }
                }
            }
        }
        found
    }

    fn finish_line(&mut self, found: &mut Vec<(String, String)>) {
        let line = std::mem::take(&mut self.line);
        let overflow = self.line_overflow;
        self.line_overflow = false;
        if overflow {
            if line.starts_with(b"data:") {
                self.event_has_data = true;
                self.data_overflow = true;
                self.data.clear();
            }
            return;
        }
        if line.is_empty() {
            self.dispatch(found);
            return;
        }
        if line[0] == b':' {
            return;
        }
        let colon = line.iter().position(|byte| *byte == b':');
        let (field, value) = match colon {
            Some(index) => (&line[..index], &line[index + 1..]),
            None => (&line[..], &[][..]),
        };
        if field != b"data" {
            return;
        }
        let value = value.strip_prefix(b" ").unwrap_or(value);
        let separator = usize::from(self.event_has_data);
        self.event_has_data = true;
        if self.data_overflow {
            return;
        }
        if self
            .data
            .len()
            .saturating_add(separator)
            .saturating_add(value.len())
            > MAX_SSE_EVENT_BYTES
        {
            self.data.clear();
            self.data_overflow = true;
            return;
        }
        if separator == 1 {
            self.data.push(b'\n');
        }
        self.data.extend_from_slice(value);
    }

    fn dispatch(&mut self, found: &mut Vec<(String, String)>) {
        if self.event_has_data && !self.data_overflow {
            if let Some(pair) = app_open_ticket_from_event(&self.data) {
                found.push(pair);
            }
        }
        self.data.clear();
        self.event_has_data = false;
        self.data_overflow = false;
    }
}

fn app_open_ticket_from_event(data: &[u8]) -> Option<(String, String)> {
    if !data
        .windows(b"app-open".len())
        .any(|window| window == b"app-open")
    {
        return None;
    }
    let value: Value = serde_json::from_slice(data).ok()?;
    if value.get("type").and_then(Value::as_str) != Some("app-open") {
        return None;
    }
    let app = value.get("app")?;
    let ticket = app
        .get("launch_ticket")
        .or_else(|| value.get("launch_ticket"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|ticket| !ticket.is_empty())?;
    let url = app
        .get("url")
        .or_else(|| value.get("url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())?;
    Some((ticket.to_string(), url.to_string()))
}

fn bind_event_app_ticket(
    registry: &RelayRegistry,
    access: &AccessContext,
    ticket: &str,
    url: &str,
) {
    let Some(prefix) = path_prefix_from_app_url(url) else {
        tracing::warn!(
            harness_id = %access.harness_id,
            "relay ignored app-open event launch ticket for an unbindable app URL"
        );
        return;
    };
    if let Err(error) = registry.access.bind_app_ticket(
        &access.access_id,
        ticket,
        &access.harness_id,
        &prefix,
        APP_LAUNCH_TICKET_TTL,
    ) {
        tracing::warn!(
            harness_id = %access.harness_id,
            error,
            "relay failed to bind app-open event launch ticket"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::access::AccessContext;
    use crate::relay::config::RelayConfig;
    use crate::relay::registry::{DataEvent, DataLink, DataWire, RelayRegistry};
    use crate::relay::usage::UsageMeter;
    use tokio::sync::mpsc;

    fn test_config() -> RelayConfig {
        RelayConfig {
            enabled: true,
            pilot_nodes: Vec::new(),
            node_domain_suffix: "nodes.example.com".to_string(),
            web_origin: "https://chat.example.com".to_string(),
            ingress_bind: "127.0.0.1:0".parse().unwrap(),
            trusted_ingress_cidrs: vec!["127.0.0.1/32".into()],
            max_active_per_node: 32,
            max_long_per_node: 16,
            reserved_short_slots: 4,
            max_pending_per_node: 16,
            max_active_global: 256,
            max_pending_global: 128,
            open_timeout_ms: 1_000,
            first_response_ms: 30_000,
            heartbeat_ms: 15_000,
            heartbeat_timeout_ms: 45_000,
            policy_revalidate_secs: 5,
            access_ttl_secs: 300,
            access_renew_after_secs: 240,
            usage_flush_secs: 10,
            usage_retention_days: 400,
            audit_retention_days: 365,
        }
    }

    struct Rig {
        registry: Arc<RelayRegistry>,
        access: AccessContext,
        peer_rx: mpsc::Receiver<DataWire>,
        peer_tx: mpsc::Sender<DataEvent>,
        link_tx: mpsc::Sender<DataWire>,
        link_rx: mpsc::Receiver<DataEvent>,
        link_cancel: CancellationToken,
        active_cancel: CancellationToken,
        request_id: String,
    }

    fn rig(rx_capacity: usize) -> Rig {
        let registry = RelayRegistry::new(test_config(), Arc::new(UsageMeter::new()));
        let (link_tx, peer_rx) = mpsc::channel::<DataWire>(16);
        let (peer_tx, link_rx) = mpsc::channel::<DataEvent>(rx_capacity);
        let request_id = "req_stream_test".to_string();
        let access = AccessContext {
            access_id: "acc_test".to_string(),
            user_id: "user_test".to_string(),
            client_id: "client_test".to_string(),
            login_session_id: "login_test".to_string(),
            harness_id: "h_test".to_string(),
            key_id: "key_test".to_string(),
            owner_account_id: "owner_test".to_string(),
            origin: "https://nodes.example.com/n/xgrass-test".to_string(),
            cancel: CancellationToken::new(),
        };
        Rig {
            registry,
            access,
            peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel: CancellationToken::new(),
            active_cancel: CancellationToken::new(),
            request_id,
        }
    }

    fn head(id: &str) -> DataEvent {
        DataEvent::Text(DataMessage::ResponseHead {
            request_id: id.to_string(),
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
        })
    }

    fn end(id: &str) -> DataEvent {
        DataEvent::Text(DataMessage::ResponseEnd {
            request_id: id.to_string(),
        })
    }

    fn chunk(bytes: &[u8]) -> DataEvent {
        DataEvent::Binary(Bytes::copy_from_slice(bytes))
    }

    async fn forward_with(
        rig: Rig,
        events: Vec<DataEvent>,
        body: Body,
    ) -> Result<RelayHttpResult, (StatusCode, ErrorCode)> {
        let Rig {
            registry,
            access,
            peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig;
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel,
        };
        for event in events {
            peer_tx.send(event).await.expect("queue relay event");
        }
        drop(peer_tx);
        let request = RelayHttpRequest {
            access,
            request_id,
            harness_id: "h_test".to_string(),
            method: "GET".to_string(),
            path_and_query: "/api/meta".to_string(),
            headers: vec![("accept".into(), "application/json".into())],
            long_stream: false,
            body,
        };
        let result = forward_http(
            registry,
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::None,
        )
        .await;
        drop(peer_rx);
        result
    }

    #[tokio::test]
    async fn apps_exchange_binds_returned_cookie_for_first_app_request() {
        let Rig {
            registry,
            access,
            peer_rx: _peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig(16);
        let access_id = access.access_id.clone();
        let harness_id = access.harness_id.clone();
        peer_tx
            .send(DataEvent::Text(DataMessage::ResponseHead {
                request_id: request_id.clone(),
                status: 200,
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    (
                        "set-cookie".into(),
                        "xg_app_session=as_cookie_value; Path=/apps/release/terminal; HttpOnly; Secure; SameSite=None; Partitioned; Max-Age=7200".into(),
                    ),
                    (
                        "location".into(),
                        "/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x".into(),
                    ),
                ],
            }))
            .await
            .expect("queue exchange head");
        let payload =
            br#"{"redirect_url":"/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x"}"#;
        peer_tx
            .send(chunk(payload))
            .await
            .expect("queue exchange body");
        peer_tx
            .send(end(&request_id))
            .await
            .expect("queue exchange end");
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel,
        };
        let request = RelayHttpRequest {
            access,
            request_id: request_id.clone(),
            harness_id: "h_test".to_string(),
            method: "POST".to_string(),
            path_and_query: "/apps/__launch/exchange".to_string(),
            headers: vec![("content-type".into(), "application/json".into())],
            long_stream: false,
            body: Body::from("{}"),
        };
        let result = forward_http(
            registry.clone(),
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::AppsExchange {
                path_prefix: "/apps/release/terminal".to_string(),
            },
        )
        .await
        .expect("exchange response should arrive");
        assert_eq!(result.response.status(), StatusCode::OK);
        let binding = registry
            .access
            .lookup_app_cookie("as_cookie_value")
            .expect("exchange cookie must be bound before the first UI GET");
        assert_eq!(binding.access_id, access_id);
        assert_eq!(binding.harness_id, harness_id);
        assert_eq!(binding.path_prefix, "/apps/release/terminal");
        assert!(app_path_under_prefix(
            "/apps/release/terminal/ui/ui/index.html",
            &binding.path_prefix
        ));
        assert!(!app_path_under_prefix(
            "/apps/release/library/ui/index.html",
            &binding.path_prefix
        ));
        assert!(!app_path_under_prefix(
            "/n/xgrass-abc/apps/release/terminal/ui/ui/index.html",
            &binding.path_prefix
        ));
    }

    async fn exchange_with_cookie(
        set_cookie: Option<&str>,
    ) -> (
        Arc<RelayRegistry>,
        Result<RelayHttpResult, (StatusCode, ErrorCode)>,
    ) {
        let Rig {
            registry,
            access,
            peer_rx: _peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig(16);
        let mut headers = vec![("content-type".into(), "application/json".into())];
        if let Some(cookie) = set_cookie {
            headers.push(("set-cookie".into(), cookie.to_string()));
        }
        peer_tx
            .send(DataEvent::Text(DataMessage::ResponseHead {
                request_id: request_id.clone(),
                status: 200,
                headers,
            }))
            .await
            .expect("queue exchange head");
        peer_tx
            .send(chunk(
                br#"{"redirect_url":"/apps/release/terminal/ui/index.html"}"#,
            ))
            .await
            .expect("queue exchange body");
        peer_tx
            .send(end(&request_id))
            .await
            .expect("queue exchange end");
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel,
        };
        let request = RelayHttpRequest {
            access,
            request_id,
            harness_id: "h_test".to_string(),
            method: "POST".to_string(),
            path_and_query: "/apps/__launch/exchange".to_string(),
            headers: vec![("content-type".into(), "application/json".into())],
            long_stream: false,
            body: Body::from("{}"),
        };
        let result = forward_http(
            registry.clone(),
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::AppsExchange {
                path_prefix: "/apps/release/terminal".to_string(),
            },
        )
        .await;
        (registry, result)
    }

    #[tokio::test]
    async fn apps_exchange_rejects_success_without_bindable_cookie() {
        for cookie in [
            None,
            Some("xg_app_s=as_abc; Path=/apps/release/other; HttpOnly; Secure"),
            Some("xg_app_s=as_abc; Path=/apps/release/terminal; Domain=evil.example; Secure"),
            Some("xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/terminal; Secure"),
            Some("xg_app_s=as_abc; HttpOnly; Secure"),
        ] {
            let (registry, result) = exchange_with_cookie(cookie).await;
            match result {
                Err((status, code)) => {
                    assert_eq!(status, StatusCode::BAD_GATEWAY);
                    assert_eq!(code, ErrorCode::UpstreamFailed);
                }
                Ok(_) => panic!("2xx exchange without a bindable cookie must fail: {cookie:?}"),
            }
            assert!(registry.access.lookup_app_cookie("as_abc").is_none());
        }
    }

    #[test]
    fn parse_app_cookie_matches_filter_rules() {
        let host = "xg_app_s=as_abc; Path=/apps/release/terminal; HttpOnly; Secure; SameSite=None; Partitioned; Max-Age=7200";
        let (name, value, path) = parse_app_cookie(host).expect("host cookie");
        assert_eq!(name, "xg_app_s");
        assert_eq!(value, "as_abc");
        assert_eq!(path, "/apps/release/terminal");
        assert!(parse_app_cookie(
            "xg_app_s=as_abc; Path=/apps/release/terminal; Domain=chat-nodes.example.com; Secure"
        )
        .is_none());
        assert!(parse_app_cookie(
            "xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/terminal; Secure"
        )
        .is_none());
        assert!(parse_app_cookie("xg_app_s=as_abc; Secure").is_none());
        assert!(app_path_under_prefix(
            "/apps/dev/7/demo/ui/index.html",
            "/apps/dev/7/demo"
        ));
        assert!(!app_path_under_prefix(
            "/apps/dev/8/demo/ui/index.html",
            "/apps/dev/7/demo"
        ));
        assert!(!app_path_under_prefix(
            "/apps/release/terminal2/ui",
            "/apps/release/terminal"
        ));
    }

    #[tokio::test]
    async fn queued_body_and_end_drain_after_upstream_close_before_consumer_runs() {
        let rig = rig(16);
        let id = rig.request_id.clone();
        let events = vec![
            head(&id),
            chunk(b"first-"),
            chunk(b"second-"),
            chunk(b"third"),
            end(&id),
            DataEvent::Closed,
        ];
        let result = forward_with(rig, events, Body::empty())
            .await
            .expect("headers should arrive");
        assert_eq!(result.response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(result.response.into_body(), 1024)
            .await
            .expect("body should complete");
        assert_eq!(bytes.as_ref(), b"first-second-third");
        assert_eq!(result.usage.download.load(Ordering::Relaxed), 18);
    }

    #[tokio::test]
    async fn queued_body_and_end_drain_even_if_link_cancel_already_fired() {
        let Rig {
            registry,
            access,
            peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig(16);
        let id = request_id.clone();
        peer_tx.send(head(&id)).await.expect("queue head");
        peer_tx
            .send(chunk(b"abc"))
            .await
            .expect("queue first chunk");
        peer_tx
            .send(chunk(b"def"))
            .await
            .expect("queue second chunk");
        peer_tx.send(end(&id)).await.expect("queue end");
        link_cancel.cancel();
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel,
        };
        let request = RelayHttpRequest {
            access,
            request_id,
            harness_id: "h_test".to_string(),
            method: "GET".to_string(),
            path_and_query: "/api/meta".to_string(),
            headers: vec![("accept".into(), "application/json".into())],
            long_stream: false,
            body: Body::empty(),
        };
        let result = forward_http(
            registry,
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::None,
        )
        .await
        .expect("headers should arrive");
        let bytes = axum::body::to_bytes(result.response.into_body(), 1024)
            .await
            .expect("queued complete body must survive a pre-signalled cancel");
        assert_eq!(bytes.as_ref(), b"abcdef");
        drop(peer_rx);
        drop(peer_tx);
    }

    #[tokio::test]
    async fn link_cancel_after_headers_without_end_fails_the_body() {
        let Rig {
            registry,
            access,
            peer_rx: _peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig(8);
        let id = request_id.clone();
        peer_tx.send(head(&id)).await.expect("queue head");
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel.clone(),
        };
        let request = RelayHttpRequest {
            access,
            request_id,
            harness_id: "h_test".to_string(),
            method: "GET".to_string(),
            path_and_query: "/api/events".to_string(),
            headers: Vec::new(),
            long_stream: true,
            body: Body::empty(),
        };
        let result = forward_http(
            registry,
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::None,
        )
        .await
        .expect("headers should arrive");
        link_cancel.cancel();
        let body = tokio::time::timeout(
            Duration::from_secs(1),
            axum::body::to_bytes(result.response.into_body(), 1024),
        )
        .await
        .expect("cancel must stop the body promptly");
        assert!(
            body.is_err(),
            "cancel after headers without ResponseEnd must fail the body"
        );
        drop(peer_tx);
    }

    #[tokio::test]
    async fn missing_end_frame_after_headers_is_a_body_error_not_normal_eof() {
        let rig = rig(8);
        let id = rig.request_id.clone();
        let events = vec![head(&id), chunk(b"partial"), DataEvent::Closed];
        let result = forward_with(rig, events, Body::empty())
            .await
            .expect("headers were already delivered");
        let body = axum::body::to_bytes(result.response.into_body(), 1024).await;
        assert!(body.is_err(), "missing ResponseEnd must fail the body");
    }

    #[tokio::test]
    async fn mismatched_or_error_frames_fail_the_body_without_appending_json() {
        for events in [
            vec![
                head("req_stream_test"),
                chunk(b"abc"),
                end("req_someone_else"),
            ],
            vec![
                head("req_stream_test"),
                chunk(b"abc"),
                DataEvent::Text(DataMessage::Error {
                    request_id: Some("req_stream_test".to_string()),
                    code: ErrorCode::UpstreamFailed,
                }),
            ],
            vec![
                head("req_stream_test"),
                chunk(b"abc"),
                DataEvent::Text(DataMessage::Cancel {
                    request_id: "req_stream_test".to_string(),
                }),
            ],
        ] {
            let rig = rig(8);
            assert_eq!(rig.request_id, "req_stream_test");
            let result = forward_with(rig, events, Body::empty())
                .await
                .expect("headers were already delivered");
            let body = axum::body::to_bytes(result.response.into_body(), 1024).await;
            assert!(body.is_err(), "invalid end frame must fail the body");
        }
    }

    #[tokio::test]
    async fn upstream_close_before_headers_returns_gateway_error() {
        let rig = rig(4);
        let result = forward_with(rig, vec![DataEvent::Closed], Body::empty()).await;
        match result {
            Err((status, code)) => {
                assert_eq!(status, StatusCode::BAD_GATEWAY);
                assert_eq!(code, ErrorCode::UpstreamFailed);
            }
            Ok(_) => panic!("close before response head must not return a response"),
        }
    }

    #[tokio::test]
    async fn bounded_queue_backpressure_preserves_order_without_dropping_bytes() {
        let Rig {
            registry,
            access,
            peer_rx: _peer_rx,
            peer_tx,
            link_tx,
            link_rx,
            link_cancel,
            active_cancel,
            request_id,
        } = rig(2);
        peer_tx.send(head(&request_id)).await.expect("queue head");
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: link_cancel.clone(),
        };
        let request = RelayHttpRequest {
            access,
            request_id: request_id.clone(),
            harness_id: "h_test".to_string(),
            method: "GET".to_string(),
            path_and_query: "/api/events".to_string(),
            headers: Vec::new(),
            long_stream: true,
            body: Body::empty(),
        };
        let result = forward_http(
            registry,
            link,
            ActiveStream::for_test(active_cancel),
            request,
            ResponseIntercept::None,
        )
        .await
        .expect("headers should arrive");
        // Nothing polls the spawned response task yet on this single-threaded
        // runtime, so the bounded rx queue must now be observably full.
        let first = chunk(b"a");
        let second = chunk(b"b");
        peer_tx.try_send(first).expect("first slot");
        peer_tx.try_send(second).expect("second slot");
        let third = chunk(b"c");
        let full = peer_tx.try_send(third);
        let third = match full {
            Err(mpsc::error::TrySendError::Full(event)) => event,
            Err(mpsc::error::TrySendError::Closed(_)) => panic!("relay receive queue closed"),
            Ok(()) => panic!("bounded relay queue should be full"),
        };
        let end_event = end(&request_id);
        let producer = tokio::spawn(async move {
            peer_tx.send(third).await.expect("send third");
            peer_tx.send(chunk(b"d")).await.expect("send fourth");
            peer_tx.send(end_event).await.expect("send end");
            drop(peer_tx);
        });
        let body = axum::body::to_bytes(result.response.into_body(), 1024)
            .await
            .expect("all queued bytes should arrive");
        assert_eq!(body.as_ref(), b"abcd");
        producer.await.expect("producer task");
    }

    #[tokio::test]
    async fn dropping_downstream_body_cancels_active_stream_promptly() {
        let rig = rig(8);
        let id = rig.request_id.clone();
        let link_cancel = rig.link_cancel.clone();
        let head_event = head(&id);
        // Queue only headers so the response starts and the body remains open.
        rig.peer_tx.send(head_event).await.expect("queue head");
        let link = DataLink {
            tx: rig.link_tx,
            rx: rig.link_rx,
            cancel: rig.link_cancel,
        };
        let request = RelayHttpRequest {
            access: rig.access,
            request_id: id,
            harness_id: "h_test".to_string(),
            method: "GET".to_string(),
            path_and_query: "/api/events".to_string(),
            headers: Vec::new(),
            long_stream: true,
            body: Body::empty(),
        };
        let result = forward_http(
            rig.registry,
            link,
            ActiveStream::for_test(rig.active_cancel),
            request,
            ResponseIntercept::None,
        )
        .await
        .expect("headers should arrive");
        drop(result.response);
        assert!(link_cancel.is_cancelled());
    }

    #[tokio::test]
    async fn upload_task_stops_and_is_released_when_upstream_response_ends() {
        let rig = rig(8);
        let id = rig.request_id.clone();
        let events = vec![head(&id), end(&id)];
        let pending_body =
            Body::from_stream(futures::stream::pending::<Result<Bytes, std::io::Error>>());
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            forward_with(rig, events, pending_body),
        )
        .await
        .expect("forward_http should not wait for a never-ending upload")
        .expect("headers should arrive");
        let bytes = tokio::time::timeout(
            Duration::from_secs(2),
            axum::body::to_bytes(result.response.into_body(), 1024),
        )
        .await
        .expect("body completion should join the cancelled upload task")
        .expect("body should complete");
        assert!(bytes.is_empty());
        assert_eq!(result.usage.requests.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn strip_stream_framing_headers_drops_length_and_hop_by_hop() {
        let mut headers = HeaderMap::new();
        headers.insert("content-length", HeaderValue::from_static("123"));
        headers.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        headers.insert("connection", HeaderValue::from_static("keep-alive"));
        headers.insert("keep-alive", HeaderValue::from_static("timeout=5"));
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        headers.insert("content-range", HeaderValue::from_static("bytes 0-1/2"));
        headers.insert("cache-control", HeaderValue::from_static("no-store"));

        strip_stream_framing_headers(&mut headers);

        assert!(headers.get("content-length").is_none());
        assert!(headers.get("transfer-encoding").is_none());
        assert!(headers.get("connection").is_none());
        assert!(headers.get("keep-alive").is_none());
        assert_eq!(headers.get("content-type").unwrap(), "application/json");
        assert_eq!(headers.get("content-range").unwrap(), "bytes 0-1/2");
        assert_eq!(headers.get("cache-control").unwrap(), "no-store");
        assert!(
            !(headers.contains_key("content-length") && headers.contains_key("transfer-encoding"))
        );
    }

    #[test]
    fn strip_stream_framing_headers_is_case_insensitive() {
        let mut headers = HeaderMap::new();
        headers.insert("Content-Length", HeaderValue::from_static("123"));
        headers.insert("CONNECTION", HeaderValue::from_static("keep-alive"));

        strip_stream_framing_headers(&mut headers);

        assert!(headers.get("content-length").is_none());
        assert!(headers.get("connection").is_none());
    }

    async fn forward_intercepted(
        registry: Arc<RelayRegistry>,
        access: AccessContext,
        path_and_query: &str,
        intercept: ResponseIntercept,
        events: Vec<DataEvent>,
    ) -> Result<RelayHttpResult, (StatusCode, ErrorCode)> {
        let request_id = "req_stream_test".to_string();
        let (link_tx, _peer_rx) = mpsc::channel::<DataWire>(16);
        let (peer_tx, link_rx) = mpsc::channel::<DataEvent>(256);
        let link = DataLink {
            tx: link_tx,
            rx: link_rx,
            cancel: CancellationToken::new(),
        };
        for event in events {
            peer_tx.send(event).await.expect("queue relay event");
        }
        drop(peer_tx);
        let request = RelayHttpRequest {
            access,
            request_id: request_id.clone(),
            harness_id: "h_test".to_string(),
            method: if path_and_query == "/api/apps/open" {
                "POST"
            } else {
                "GET"
            }
            .to_string(),
            path_and_query: path_and_query.to_string(),
            headers: vec![("origin".into(), "https://chat.example.com".into())],
            long_stream: path_and_query == "/api/events",
            body: Body::empty(),
        };
        forward_http(
            registry,
            link,
            ActiveStream::for_test(CancellationToken::new()),
            request,
            intercept,
        )
        .await
    }

    #[tokio::test]
    async fn apps_open_and_sse_app_open_bind_one_time_tickets() {
        let Rig {
            registry,
            access,
            request_id,
            ..
        } = rig(16);
        assert_eq!(request_id, "req_stream_test");

        // 1. RPC open binds its returned launch ticket and URL prefix.
        let rpc_body = br#"{"url":"/apps/release/terminal/ui/index.html?ptyAccess=t#tasksAccess=x","launch_ticket":"lt_rpc_ticket"}"#;
        let rpc = forward_intercepted(
            registry.clone(),
            access.clone(),
            "/api/apps/open",
            ResponseIntercept::AppsOpen {
                path_prefix_fallback: String::new(),
            },
            vec![
                head("req_stream_test"),
                chunk(rpc_body),
                end("req_stream_test"),
            ],
        )
        .await
        .expect("apps open response");
        assert_eq!(rpc.response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(rpc.response.into_body(), 1024)
            .await
            .expect("read rpc body");
        assert_eq!(body.as_ref(), rpc_body);
        let binding = registry
            .access
            .consume_app_ticket("lt_rpc_ticket")
            .expect("RPC launch ticket must be bound");
        assert_eq!(binding.access_id, access.access_id);
        assert_eq!(binding.harness_id, "h_test");
        assert_eq!(binding.path_prefix, "/apps/release/terminal");
        assert!(
            registry
                .access
                .consume_app_ticket("lt_rpc_ticket")
                .is_none(),
            "replaying a consumed launch ticket must fail (401)"
        );

        // 2. GET /api/events streams SSE; worker app-open ticket T2 is bound
        // without disturbing the forwarded bytes. Malformed frames are skipped.
        let sse_text = concat!(
            ": heartbeat\n\n",
            "data: {\"type\":\"context\"}\n\n",
            "data: not-json\n\n",
            "data: {\"type\":\"app-open\",\"source\":\"worker\",\"app\":{\"launch_ticket\":\"lt_sse_ticket\",\"url\":\"/apps/release/terminal/ui/index.html\"}}\n\n",
            "data: {\"type\":\"app-open\",\"app\":{\"launch_ticket\":\"\",\"url\":\"/apps/release/terminal/ui/index.html\"}}\n\n",
        );
        let mut sse_events = vec![head("req_stream_test")];
        for piece in sse_text.as_bytes().chunks(17) {
            sse_events.push(chunk(piece));
        }
        sse_events.push(end("req_stream_test"));
        let sse = forward_intercepted(
            registry.clone(),
            access.clone(),
            "/api/events",
            ResponseIntercept::AppsEvents,
            sse_events,
        )
        .await
        .expect("events response");
        assert_eq!(sse.response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(sse.response.into_body(), usize::MAX)
            .await
            .expect("read sse body");
        assert_eq!(body.as_ref(), sse_text.as_bytes());
        let binding = registry
            .access
            .consume_app_ticket("lt_sse_ticket")
            .expect("SSE app-open launch ticket must be bound");
        assert_eq!(binding.access_id, access.access_id);
        assert_eq!(binding.harness_id, "h_test");
        assert_eq!(binding.path_prefix, "/apps/release/terminal");
        assert!(
            registry
                .access
                .consume_app_ticket("lt_sse_ticket")
                .is_none(),
            "SSE launch ticket is one-time"
        );
    }

    #[test]
    fn sse_ticket_parser_handles_crlf_split_chunks_and_oversized_frames() {
        let mut parser = SseAppTicketParser::default();
        let event = b"data: {\"type\":\"app-open\",\"app\":{\"launch_ticket\":\"lt_crlf\",\"url\":\"/apps/dev/7/demo/ui/index.html\"}}\r\n\r\n";
        let mut found = Vec::new();
        for piece in event.chunks(7) {
            found.extend(parser.feed(piece));
        }
        assert_eq!(
            found,
            vec![(
                "lt_crlf".to_string(),
                "/apps/dev/7/demo/ui/index.html".to_string()
            )]
        );

        let oversized = vec![b'x'; MAX_SSE_LINE_BYTES + 16];
        let _ = parser.feed(b"data: ");
        let _ = parser.feed(&oversized);
        let found = parser.feed(
            b"\n\ndata: {\"type\":\"app-open\",\"app\":{\"launch_ticket\":\"lt_after\",\"url\":\"/apps/release/demo/ui/index.html\"}}\n\n",
        );
        assert_eq!(
            found,
            vec![(
                "lt_after".to_string(),
                "/apps/release/demo/ui/index.html".to_string()
            )]
        );
    }
}
