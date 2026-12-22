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
    /// `/apps/__launch/exchange`: bind returned `xg_app_*` cookies to this
    /// access session and path prefix.
    AppsExchange {
        path_prefix: String,
    },
}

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
    match &intercept {
        ResponseIntercept::AppsExchange { path_prefix } => {
            if status_code.is_success() {
                for (name, value) in &headers {
                    if name.eq_ignore_ascii_case("set-cookie") {
                        if let Some((cookie_name, cookie_value, cookie_path)) =
                            parse_app_cookie(value)
                        {
                            let prefix = cookie_path
                                .filter(|path| path.starts_with("/apps/"))
                                .unwrap_or_else(|| path_prefix.clone());
                            registry.access.bind_app_cookie(
                                &access.access_id,
                                &cookie_value,
                                &access.harness_id,
                                &prefix,
                            );
                            let _ = cookie_name;
                        }
                    }
                }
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

    let (body_tx, body_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let response_usage = usage.clone();
    let response_cancel = cancel.clone();
    let stream_cancel = active.cancel.clone();
    let response_registry = registry.clone();
    let response_access = access;
    let response_wire_id = wire_request_id.clone();
    let response_task = tokio::spawn(async move {
        loop {
            let next = tokio::select! {
                biased;
                _ = response_cancel.cancelled() => None,
                _ = stream_cancel.cancelled() => None,
                next = rx.recv() => next,
            };
            match next {
                Some(DataEvent::Binary(bytes)) => {
                    if bytes.len() > HTTP_CHUNK_MAX {
                        let _ = body_tx
                            .send(Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "relay chunk too large",
                            )))
                            .await;
                        break;
                    }
                    let len = bytes.len() as u64;
                    if body_tx.send(Ok(bytes)).await.is_err() {
                        break;
                    }
                    response_usage.download.fetch_add(len, Ordering::Relaxed);
                }
                Some(DataEvent::Text(message)) => match message {
                    DataMessage::ResponseEnd { request_id } => {
                        if request_id == response_wire_id {
                            break;
                        }
                        let _ = body_tx
                            .send(Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "mismatched relay response end",
                            )))
                            .await;
                        break;
                    }
                    DataMessage::Error { .. } | DataMessage::Cancel { .. } => {
                        // Headers were already delivered: abort the body
                        // stream directly instead of appending an error body.
                        let _ = body_tx
                            .send(Err(std::io::Error::new(
                                std::io::ErrorKind::BrokenPipe,
                                "relay stream aborted",
                            )))
                            .await;
                        break;
                    }
                    _ => break,
                },
                Some(DataEvent::Closed) | None => break,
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
            _ = active.cancel.cancelled() => return Err((StatusCode::BAD_GATEWAY, ErrorCode::Cancelled)),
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
                    registry.access.bind_app_ticket(
                        &access.access_id,
                        ticket,
                        &access.harness_id,
                        &prefix,
                        Duration::from_secs(60),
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

pub fn parse_app_cookie(raw: &str) -> Option<(String, String, Option<String>)> {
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
        if let Some((key, val)) = attr.split_once('=') {
            if key.trim().eq_ignore_ascii_case("path") {
                let val = val.trim();
                if val.starts_with("/apps/") && !val.contains("..") {
                    path = Some(val.to_string());
                }
            }
        }
    }
    Some((name, value, path))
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
