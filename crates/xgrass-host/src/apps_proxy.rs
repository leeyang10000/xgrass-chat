//! Isolated Apps proxy for the Harness outward port.
//!
//! The private AppGateway stays on `127.0.0.1:0`. The public listener only
//! proxies allow-listed `/apps/release/{id}/...` and `/apps/dev/{task}/{id}/...`
//! paths after a one-time launch ticket is exchanged for a path-scoped HttpOnly
//! session cookie bound to the node key that called `POST /api/apps/open`.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message as AxumMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use base64::Engine as _;
use futures::{SinkExt, Stream, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as UpstreamMessage;
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::{
    LaunchAsset, LAUNCH_CACHE_CONTROL, LAUNCH_CONTENT_TYPE_OPTIONS, LAUNCH_EXCHANGE_PATH,
    LAUNCH_PAGE_PATH, LAUNCH_SCRIPT_PATH,
};

use crate::keys::{constant_time_eq, random_bytes, token_digest};
use crate::state::HostState;

const TICKET_TTL: Duration = Duration::from_secs(60);
const SESSION_TTL: Duration = Duration::from_secs(2 * 60 * 60);
const MAX_TICKETS: usize = 2048;
const MAX_SESSIONS: usize = 4096;

/// Internal node-only marker injected by the Apps proxy when a request arrived
/// through the relay tunnel listener. Any inbound value with this name is
/// dropped before forwarding to the loopback gateway.
const APP_PROXY_RELAY_HEADER: &str = "x-xgrass-app-relay";
const RELAY_MEDIA_TARGET_BYTES_PER_SEC: f64 = 200_000.0;
const RELAY_MEDIA_BUCKET_CAPACITY: f64 = 250_000.0;
const RELAY_MEDIA_WINDOW: Duration = Duration::from_secs(5);
const RELAY_MEDIA_WINDOW_MAX_BYTES: usize = 1_250_000;

fn is_browser_stream_path(path: &str) -> bool {
    path.starts_with("/apps/") && path.ends_with("/browser/stream")
}

fn is_browser_frame_text(text: &str) -> bool {
    text.starts_with("{\"type\":\"frame\"")
}

/// Actual encoded relay media budget (target 200 KB/s, hard 5 s / 1.25 MB
/// window). Frames outside the available budget are dropped instead of
/// queuing in front of control messages; the host's own matching budget keeps
/// normal frames inside this ceiling.
#[derive(Debug)]
struct RelayMediaBudget {
    tokens: f64,
    last_refill: Instant,
    window: VecDeque<(Instant, usize)>,
    window_bytes: usize,
}

impl RelayMediaBudget {
    fn new(now: Instant) -> Self {
        Self {
            tokens: RELAY_MEDIA_BUCKET_CAPACITY,
            last_refill: now,
            window: VecDeque::new(),
            window_bytes: 0,
        }
    }

    fn allow(&mut self, bytes: usize, now: Instant) -> bool {
        while let Some((at, charged)) = self.window.front().copied() {
            if now.duration_since(at) >= RELAY_MEDIA_WINDOW {
                self.window.pop_front();
                self.window_bytes = self.window_bytes.saturating_sub(charged);
            } else {
                break;
            }
        }
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.last_refill = now;
        self.tokens = (self.tokens + elapsed.max(0.0) * RELAY_MEDIA_TARGET_BYTES_PER_SEC)
            .min(RELAY_MEDIA_BUCKET_CAPACITY);
        if bytes > RELAY_MEDIA_WINDOW_MAX_BYTES
            || bytes as f64 > RELAY_MEDIA_BUCKET_CAPACITY
            || self.window_bytes.saturating_add(bytes) > RELAY_MEDIA_WINDOW_MAX_BYTES
            || self.tokens < bytes as f64
        {
            return false;
        }
        self.tokens -= bytes as f64;
        self.window_bytes += bytes;
        self.window.push_back((now, bytes));
        true
    }
}

#[derive(Debug, Clone)]
struct LaunchTicket {
    key_id: String,
    app_key: String,
    path_prefix: String,
    redirect_url: String,
    parent_origin: Option<String>,
    /// For direct tickets issued without an Origin header: the normalized node
    /// origin derived from the signing request's Host authority, listener
    /// protocol and listener port. Never added to the global allow-list.
    candidate_origin: Option<String>,
    expires_at: Instant,
}

/// Result of inspecting the `Origin` request header. Missing and malformed
/// headers are kept distinct so callers can bind, derive a direct node
/// candidate, or reject without guessing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginHeader {
    Missing,
    Valid(String),
    Invalid,
}

/// How a launch ticket's parent origin should be established at issuance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketOrigin {
    Bound(String),
    NodeCandidate(String),
    Unbound,
    Invalid,
}

/// Exchange-side request facts used for direct node-origin candidate checks.
#[derive(Debug, Clone, Default)]
pub struct ExchangeRequestContext {
    pub relay: bool,
    pub node_origin: Option<String>,
}

fn single_header<'a>(
    headers: &'a HeaderMap,
    name: header::HeaderName,
) -> Result<Option<&'a str>, ()> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(());
    }
    let text = first.to_str().map_err(|_| ())?;
    Ok(Some(text))
}

/// Inspect `Origin`. Returns `Invalid` for repeated headers, non-UTF-8,
/// control characters, `null`, or values that are not a bare http(s) origin.
pub fn extract_origin_header(headers: &HeaderMap) -> OriginHeader {
    let value = match single_header(headers, header::ORIGIN) {
        Ok(None) => return OriginHeader::Missing,
        Ok(Some(value)) => value,
        Err(()) => return OriginHeader::Invalid,
    };
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("null")
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || trimmed.contains(',')
    {
        return OriginHeader::Invalid;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return OriginHeader::Invalid;
    };
    let scheme = parsed.scheme();
    let tauri_desktop =
        scheme == "tauri" && parsed.host_str() == Some("localhost") && parsed.port().is_none();
    if !matches!(scheme, "http" | "https") && !tauri_desktop {
        return OriginHeader::Invalid;
    }
    let valid_path = if tauri_desktop {
        matches!(parsed.path(), "" | "/")
    } else {
        parsed.path() == "/"
    };
    if parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !valid_path
    {
        return OriginHeader::Invalid;
    }
    // Bind the trimmed Origin text; browsers send a bare origin with no
    // surrounding whitespace, and exchange compares byte-for-byte.
    OriginHeader::Valid(trimmed.to_string())
}

fn authority_from_request(headers: &HeaderMap, uri: &Uri) -> Result<String, String> {
    if let Ok(Some(host)) = single_header(headers, header::HOST) {
        let trimmed = host.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    if headers.contains_key(header::HOST) {
        return Err("invalid Host header".into());
    }
    uri.authority()
        .map(|authority| authority.as_str().to_string())
        .ok_or_else(|| "missing Host authority".into())
}

/// Derive and normalize the node origin from a single legal Host authority,
/// the actual listener protocol and the actual listening port. Userinfo,
/// paths, queries, fragments, multiple values, malformed authorities and
/// mismatched ports are rejected. IPv6 authorities stay bracketed; default
/// ports are omitted.
pub fn node_origin_from_host(raw: &str, tls: bool, listen_port: u16) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 255 {
        return Err("invalid Host authority".into());
    }
    if raw.bytes().any(|b| {
        b <= 0x20
            || b == 0x7f
            || matches!(b, b'/' | b'\\' | b'?' | b'#' | b'@' | b',' | b';' | b'%')
    }) {
        return Err("invalid Host authority".into());
    }
    let (host_part, port_part) = if let Some(rest) = raw.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err("invalid IPv6 Host authority".into());
        };
        let host = &raw[..=end + 1];
        let after = &raw[end + 2..];
        let port = if after.is_empty() {
            None
        } else if let Some(port) = after.strip_prefix(':') {
            Some(port)
        } else {
            return Err("invalid Host authority".into());
        };
        (host, port)
    } else {
        let colon_count = raw.bytes().filter(|b| *b == b':').count();
        if colon_count > 1 {
            return Err("IPv6 Host authority must be bracketed".into());
        }
        if colon_count == 1 {
            let (host, port) = raw.split_once(':').ok_or("invalid Host authority")?;
            (host, Some(port))
        } else {
            (raw, None)
        }
    };
    if host_part.is_empty() {
        return Err("missing Host name".into());
    }
    let scheme = if tls { "https" } else { "http" };
    let default_port = if tls { 443 } else { 80 };
    let effective_port = match port_part {
        Some(port) => {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid Host port".into());
            }
            let parsed: u32 = port.parse().map_err(|_| "invalid Host port".to_string())?;
            if !(1..=65535).contains(&parsed) {
                return Err("invalid Host port".into());
            }
            parsed as u16
        }
        None => default_port,
    };
    if effective_port != listen_port {
        return Err("Host port does not match the listening port".into());
    }
    let parsed_host = url::Host::parse(host_part).map_err(|_| "invalid Host name".to_string())?;
    let normalized_host = match parsed_host {
        url::Host::Domain(domain) => {
            if domain.is_empty() {
                return Err("missing Host name".into());
            }
            domain.to_ascii_lowercase()
        }
        url::Host::Ipv4(ip) => ip.to_string(),
        url::Host::Ipv6(ip) => format!("[{ip}]"),
    };
    if effective_port == default_port {
        Ok(format!("{scheme}://{normalized_host}"))
    } else {
        Ok(format!("{scheme}://{normalized_host}:{effective_port}"))
    }
}

pub fn node_origin_for_request(
    headers: &HeaderMap,
    uri: &Uri,
    tls: bool,
    listen_port: Option<u16>,
) -> Result<String, String> {
    let port = listen_port.ok_or_else(|| "listener port is not available".to_string())?;
    let authority = authority_from_request(headers, uri)?;
    node_origin_from_host(&authority, tls, port)
}

/// Active public listeners that may have received this request: the main bind
/// plus a distinct dedicated LAN HTTPS port. Desktop typically serves the
/// WebView on loopback HTTP while phones hit a separate TLS port; Host matching
/// must try both rather than only `state.port`.
pub fn ticket_listener_slots(state: &HostState) -> Vec<(bool, Option<u16>)> {
    let main_port = state.port.lock().ok().and_then(|port| *port);
    let mut slots = vec![(state.tls, main_port)];
    let lan = state.lan.status_view();
    if lan.listening {
        if let Some(port) = lan.port {
            if !(state.tls && main_port == Some(port)) {
                slots.push((true, Some(port)));
            }
        }
    }
    slots
}

/// Resolve how the current request should bind a newly issued ticket. Direct
/// requests with no Origin header record a normalized node-origin candidate;
/// requests with a valid Origin keep exact binding; relay requests without an
/// Origin stay on the legacy unbound path.
pub fn resolve_ticket_origin(
    headers: &HeaderMap,
    uri: &Uri,
    tls: bool,
    listen_port: Option<u16>,
    relay: bool,
) -> TicketOrigin {
    resolve_ticket_origin_across(headers, uri, relay, std::iter::once((tls, listen_port)))
}

/// Same as [`resolve_ticket_origin`], trying each listener until Host matches.
/// Invalid Origin is not rescued by a later listener.
pub fn resolve_ticket_origin_across(
    headers: &HeaderMap,
    uri: &Uri,
    relay: bool,
    slots: impl IntoIterator<Item = (bool, Option<u16>)>,
) -> TicketOrigin {
    match extract_origin_header(headers) {
        OriginHeader::Invalid => TicketOrigin::Invalid,
        OriginHeader::Valid(origin) => TicketOrigin::Bound(origin),
        OriginHeader::Missing => {
            if relay {
                TicketOrigin::Unbound
            } else {
                for (tls, port) in slots {
                    if let Ok(origin) = node_origin_for_request(headers, uri, tls, port) {
                        return TicketOrigin::NodeCandidate(origin);
                    }
                }
                TicketOrigin::Invalid
            }
        }
    }
}

pub fn resolve_ticket_origin_for_state(
    state: &HostState,
    headers: &HeaderMap,
    uri: &Uri,
    relay: bool,
) -> TicketOrigin {
    resolve_ticket_origin_across(headers, uri, relay, ticket_listener_slots(state))
}

/// Direct exchange Host must normalize against the listener that actually
/// received the request (main or dedicated LAN HTTPS). Relay leaves this unset.
pub fn node_origin_for_state(
    state: &HostState,
    headers: &HeaderMap,
    uri: &Uri,
    relay: bool,
) -> Option<String> {
    if relay {
        return None;
    }
    for (tls, port) in ticket_listener_slots(state) {
        if let Ok(origin) = node_origin_for_request(headers, uri, tls, port) {
            return Some(origin);
        }
    }
    None
}

/// Shared by RPC `apps_open` and SSE `app-open` rewrite. `Invalid` is `None`
/// so both paths reject instead of issuing a ticket.
pub fn ticket_origin_bindings(origin: &TicketOrigin) -> Option<(Option<String>, Option<String>)> {
    match origin {
        TicketOrigin::Bound(origin) => Some((Some(origin.clone()), None)),
        TicketOrigin::NodeCandidate(origin) => Some((None, Some(origin.clone()))),
        TicketOrigin::Unbound => Some((None, None)),
        TicketOrigin::Invalid => None,
    }
}

/// Whether a consumed ticket may be exchanged against this request. Direct
/// node-origin candidates are rejected when either side is relayed.
///
/// A ticket already bound at issuance is redeemed by matching parent origin
/// only. Issuance already passed CORS; requiring the (narrower) node
/// allow-list here rejected the production Web origin
/// (`XGRASS_RELAY_WEB_ORIGIN`) even when the strings matched.
pub fn ticket_exchange_origin_ok(
    bound_parent: Option<&str>,
    candidate_origin: Option<&str>,
    parent_origin: &str,
    configured_origin_allowed: bool,
    exchange: &ExchangeRequestContext,
) -> bool {
    if let Some(bound) = bound_parent {
        constant_time_eq(bound, parent_origin)
    } else if let Some(candidate) = candidate_origin {
        !exchange.relay
            && exchange
                .node_origin
                .as_deref()
                .is_some_and(|node| constant_time_eq(candidate, node))
            && constant_time_eq(candidate, parent_origin)
    } else {
        configured_origin_allowed
    }
}

#[derive(Debug, Clone)]
struct AppSession {
    id: String,
    key_id: String,
    app_key: String,
    path_prefix: String,
    cookie_name: String,
    expires_at: Instant,
    cancel: CancellationToken,
}

struct SessionState {
    tickets: HashMap<String, LaunchTicket>,
    sessions: HashMap<String, AppSession>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            tickets: HashMap::new(),
            sessions: HashMap::new(),
        }
    }
}

#[derive(Default)]
pub struct AppSessions {
    inner: Mutex<SessionState>,
}

/// Authorized app-session context attached to one proxied request.
#[derive(Clone)]
pub struct AppSessionAuth {
    pub key_id: String,
    pub app_key: String,
    pub path_prefix: String,
    pub cancel: CancellationToken,
    pub cookie_name: String,
    pub session_key: String,
}

fn random_secret(prefix: &str) -> String {
    let bytes = random_bytes(32);
    format!(
        "{prefix}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

fn release_prefix(id: &str) -> String {
    format!("/apps/release/{id}")
}

fn dev_prefix(task_id: i64, id: &str) -> String {
    format!("/apps/dev/{task_id}/{id}")
}

/// Derive the session path prefix from an app key and validate that a
/// controlled relative URL belongs to that same app.
pub fn app_path_prefix(app_key: &str, relative_url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(&format!("http://node.invalid{relative_url}"))
        .map_err(|_| "invalid app URL".to_string())?;
    if parsed.host_str() != Some("node.invalid") {
        return Err("app URL must be a controlled relative path".into());
    }
    let path = parsed.path();
    if path.contains("..") || path.contains('\\') || !path.starts_with("/apps/") {
        return Err("app URL escapes the controlled apps prefix".into());
    }
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let expected = if let Some(id) = app_key.strip_prefix("release:") {
        if id.is_empty() {
            return Err("invalid release app key".into());
        }
        release_prefix(id)
    } else if let Some(rest) = app_key.strip_prefix("dev:") {
        let Some((task, id)) = rest.split_once(':') else {
            return Err("invalid dev app key".into());
        };
        let task_id: i64 = task
            .parse()
            .map_err(|_| "invalid dev task id".to_string())?;
        if task_id <= 0 || id.is_empty() {
            return Err("invalid dev app key".into());
        }
        dev_prefix(task_id, id)
    } else {
        return Err("invalid app key".into());
    };
    let expected_segments: Vec<&str> = expected.split('/').filter(|p| !p.is_empty()).collect();
    if segments.len() < expected_segments.len()
        || segments[..expected_segments.len()] != expected_segments[..]
    {
        return Err("app URL does not belong to the requested app".into());
    }
    if segments.len() == expected_segments.len() {
        return Err("app URL is missing its gateway route".into());
    }
    Ok(expected)
}

/// Rewrite an absolute loopback gateway URL from core `AppOpenRecord` into a
/// controlled relative path, preserving query (for example `ptyAccess`) and
/// fragment (per-run host access tokens). Absolute non-loopback URLs are
/// rejected.
pub fn relative_gateway_url(raw: &str) -> Result<String, String> {
    if raw.starts_with('/') {
        let parsed = url::Url::parse(&format!("http://node.invalid{raw}"))
            .map_err(|_| "invalid app URL".to_string())?;
        let mut out = parsed.path().to_string();
        if let Some(query) = parsed.query() {
            out.push('?');
            out.push_str(query);
        }
        if let Some(fragment) = parsed.fragment() {
            out.push('#');
            out.push_str(fragment);
        }
        return Ok(out);
    }
    let parsed = url::Url::parse(raw).map_err(|_| "invalid app URL".to_string())?;
    let host = parsed.host_str().unwrap_or("");
    if parsed.scheme() != "http" || (host != "127.0.0.1" && host != "localhost") {
        return Err("app gateway URL must point at the loopback gateway".into());
    }
    let mut out = parsed.path().to_string();
    if !out.starts_with("/apps/") {
        return Err("app gateway URL escapes the apps prefix".into());
    }
    if let Some(query) = parsed.query() {
        out.push('?');
        out.push_str(query);
    }
    if let Some(fragment) = parsed.fragment() {
        out.push('#');
        out.push_str(fragment);
    }
    Ok(out)
}

impl AppSessions {
    pub fn new() -> Self {
        Self::default()
    }

    fn cleanup(state: &mut SessionState) {
        let now = Instant::now();
        state.tickets.retain(|_, ticket| ticket.expires_at > now);
        let expired: Vec<String> = state
            .sessions
            .iter()
            .filter(|(_, session)| session.expires_at <= now)
            .map(|(digest, _)| digest.clone())
            .collect();
        for digest in expired {
            if let Some(session) = state.sessions.remove(&digest) {
                session.cancel.cancel();
            }
        }
    }

    pub fn issue_ticket(
        &self,
        key_id: &str,
        app_key: &str,
        relative_url: &str,
        parent_origin: Option<String>,
        candidate_origin: Option<String>,
    ) -> Result<(String, String), String> {
        let path_prefix = app_path_prefix(app_key, relative_url)?;
        let ticket = random_secret("lt_");
        let expires_at = Instant::now() + TICKET_TTL;
        let expires_rfc = (chrono::Utc::now()
            + chrono::Duration::seconds(TICKET_TTL.as_secs() as i64))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "app session lock poisoned".to_string())?;
        Self::cleanup(&mut guard);
        if guard.tickets.len() >= MAX_TICKETS {
            return Err("too many pending app launch tickets".into());
        }
        guard.tickets.insert(
            token_digest(&ticket),
            LaunchTicket {
                key_id: key_id.to_string(),
                app_key: app_key.to_string(),
                path_prefix,
                redirect_url: relative_url.to_string(),
                parent_origin,
                candidate_origin,
                expires_at,
            },
        );
        Ok((ticket, expires_rfc))
    }

    /// Exchange one one-time ticket for a path-scoped session cookie.
    /// Returns `(cookie_header_value, redirect_url, cookie_name)`.
    pub fn exchange_ticket(
        &self,
        state: &HostState,
        ticket: &str,
        parent_origin: &str,
    ) -> Result<(String, String, String, String), (StatusCode, &'static str, String)> {
        self.exchange_ticket_secure(
            state,
            ticket,
            parent_origin,
            state.tls,
            &ExchangeRequestContext::default(),
        )
    }

    pub fn exchange_ticket_secure(
        &self,
        state: &HostState,
        ticket: &str,
        parent_origin: &str,
        secure_transport: bool,
        exchange: &ExchangeRequestContext,
    ) -> Result<(String, String, String, String), (StatusCode, &'static str, String)> {
        let parent_origin = parent_origin.trim();
        if ticket.is_empty() || ticket.len() > 256 || parent_origin.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                "invalid_launch",
                "launch ticket and parent origin are required".into(),
            ));
        }
        let digest = token_digest(ticket);
        let mut guard = self.inner.lock().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "app session lock poisoned".into(),
            )
        })?;
        Self::cleanup(&mut guard);
        // Validate origin before consuming so a rejected parent cannot burn
        // the one-time ticket. It is only removed once redeemable.
        let Some(entry) = guard.tickets.get(&digest).cloned() else {
            return Err((
                StatusCode::UNAUTHORIZED,
                "invalid_launch_ticket",
                "launch ticket is invalid, expired, or already used".into(),
            ));
        };
        if entry.expires_at <= Instant::now() {
            guard.tickets.remove(&digest);
            return Err((
                StatusCode::UNAUTHORIZED,
                "invalid_launch_ticket",
                "launch ticket is invalid, expired, or already used".into(),
            ));
        }
        let origin_ok = ticket_exchange_origin_ok(
            entry.parent_origin.as_deref(),
            entry.candidate_origin.as_deref(),
            parent_origin,
            state.origin_allowed(parent_origin),
            exchange,
        );
        if !origin_ok {
            return Err((
                StatusCode::FORBIDDEN,
                "forbidden_launch_origin",
                "launch ticket is not bound to this parent origin".into(),
            ));
        }
        guard.tickets.remove(&digest);
        if guard.sessions.len() >= MAX_SESSIONS {
            let oldest = guard
                .sessions
                .iter()
                .min_by_key(|(_, session)| session.expires_at)
                .map(|(digest, _)| digest.clone());
            if let Some(oldest) = oldest {
                if let Some(session) = guard.sessions.remove(&oldest) {
                    session.cancel.cancel();
                }
            }
        }
        let cookie_name = format!("xg_app_{}", &random_secret("")[..12]);
        let value = random_secret("as_");
        let session_id = random_secret("asid_");
        let session = AppSession {
            id: session_id.clone(),
            key_id: entry.key_id.clone(),
            app_key: entry.app_key.clone(),
            path_prefix: entry.path_prefix.clone(),
            cookie_name: cookie_name.clone(),
            expires_at: Instant::now() + SESSION_TTL,
            cancel: CancellationToken::new(),
        };
        guard.sessions.insert(token_digest(&value), session);
        drop(guard);
        let same_site = if secure_transport { "None" } else { "Lax" };
        // Partitioned keeps the session cookie usable inside third-party remote
        // node iframes while the Secure/None pair satisfies the partitioned
        // cookie requirements on TLS deployments.
        let partitioned = if secure_transport {
            "; Partitioned"
        } else {
            ""
        };
        let secure = if secure_transport { "; Secure" } else { "" };
        let cookie = format!(
            "{cookie_name}={value}; Path={}; HttpOnly; SameSite={same_site}{partitioned}; Max-Age={}{secure}",
            entry.path_prefix,
            SESSION_TTL.as_secs()
        );
        Ok((cookie, entry.redirect_url, cookie_name, session_id))
    }

    /// Authorize one proxied request using any of its `xg_app_*` cookies.
    pub fn authorize(
        &self,
        state: &HostState,
        cookie_headers: &[&str],
        path: &str,
    ) -> Option<AppSessionAuth> {
        if path.contains("..") || path.contains('\\') || !path.starts_with("/apps/") {
            return None;
        }
        let mut candidates = Vec::new();
        for header in cookie_headers {
            for part in header.split(';') {
                let part = part.trim();
                let Some((name, value)) = part.split_once('=') else {
                    continue;
                };
                if name.starts_with("xg_app_") && !value.is_empty() {
                    candidates.push((name.to_string(), value.to_string()));
                }
            }
        }
        if candidates.is_empty() {
            return None;
        }
        let mut guard = self.inner.lock().ok()?;
        Self::cleanup(&mut guard);
        for (name, value) in candidates {
            let digest = token_digest(&value);
            let Some(session) = guard.sessions.get(&digest).cloned() else {
                continue;
            };
            if session.cookie_name != name {
                continue;
            }
            let prefix_match = path == session.path_prefix
                || path
                    .strip_prefix(&session.path_prefix)
                    .is_some_and(|rest| rest.starts_with('/'));
            if !prefix_match {
                continue;
            }
            let key_still_valid = if session.key_id == crate::state::OPEN_LAN_KEY_ID {
                matches!(state.store.ordinary_key_exists(), Ok(false))
            } else {
                state.store.key_is_active(&session.key_id)
            };
            if !key_still_valid {
                if let Some(removed) = guard.sessions.remove(&digest) {
                    removed.cancel.cancel();
                }
                continue;
            }
            return Some(AppSessionAuth {
                key_id: session.key_id,
                app_key: session.app_key,
                path_prefix: session.path_prefix,
                cancel: session.cancel,
                cookie_name: session.cookie_name,
                session_key: digest,
            });
        }
        None
    }

    pub fn revoke_key(&self, key_id: &str) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        let drop: Vec<String> = guard
            .sessions
            .iter()
            .filter(|(_, session)| session.key_id == key_id)
            .map(|(digest, _)| digest.clone())
            .collect();
        for digest in &drop {
            if let Some(session) = guard.sessions.remove(digest) {
                session.cancel.cancel();
            }
        }
        guard.tickets.retain(|_, ticket| ticket.key_id != key_id);
        drop.len()
    }

    pub fn revoke_key_app(&self, key_id: &str, app_key: &str) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        let drop: Vec<String> = guard
            .sessions
            .iter()
            .filter(|(_, session)| session.key_id == key_id && session.app_key == app_key)
            .map(|(digest, _)| digest.clone())
            .collect();
        for digest in &drop {
            if let Some(session) = guard.sessions.remove(digest) {
                session.cancel.cancel();
            }
        }
        drop.len()
    }

    /// Revoke only the session with this non-credential id, provided it
    /// still belongs to the same key and app. Unknown/expired ids are a
    /// no-op so old clients can never widen a single close into a full revoke.
    pub fn revoke_session_for(&self, key_id: &str, app_key: &str, session_id: &str) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let target = guard
            .sessions
            .iter()
            .find(|(_, session)| {
                session.id == session_id && session.key_id == key_id && session.app_key == app_key
            })
            .map(|(digest, _)| digest.clone());
        if let Some(digest) = target {
            if let Some(session) = guard.sessions.remove(&digest) {
                session.cancel.cancel();
                return true;
            }
        }
        false
    }

    pub fn revoke_app(&self, app_key: &str) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        let drop: Vec<String> = guard
            .sessions
            .iter()
            .filter(|(_, session)| session.app_key == app_key)
            .map(|(digest, _)| digest.clone())
            .collect();
        for digest in &drop {
            if let Some(session) = guard.sessions.remove(digest) {
                session.cancel.cancel();
            }
        }
        guard.tickets.retain(|_, ticket| ticket.app_key != app_key);
        drop.len()
    }

    pub fn revoke_session(&self, session_key: &str) {
        let Ok(mut guard) = self.inner.lock() else {
            return;
        };
        if let Some(session) = guard.sessions.remove(session_key) {
            session.cancel.cancel();
        }
    }

    pub fn session_count(&self) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        Self::cleanup(&mut guard);
        guard.sessions.len()
    }
}

/// Listen for key revocations and cancel that key's app sessions/streams.
pub fn spawn_revocation_listener(state: HostState) {
    let mut receiver = state.revoked_tx.subscribe();
    tokio::spawn(async move {
        loop {
            match receiver.recv().await {
                Ok(key_id) => {
                    state.apps.revoke_key(&key_id);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if let Ok(mut guard) = state.apps.inner.lock() {
                        for (_, session) in guard.sessions.drain() {
                            session.cancel.cancel();
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

pub fn app_router() -> Router<HostState> {
    Router::new()
        .route(LAUNCH_PAGE_PATH, get(launch_page))
        .route(LAUNCH_SCRIPT_PATH, get(launch_script))
        .route(LAUNCH_EXCHANGE_PATH, post(launch_exchange))
        .route("/apps/{*path}", any(app_proxy))
}

fn launch_static_response(asset: LaunchAsset) -> Response {
    let mut response = Response::new(Body::from(asset.body()));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.content_type()),
    );
    if let Some(csp) = asset.content_security_policy() {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(csp),
        );
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(LAUNCH_CACHE_CONTROL),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static(LAUNCH_CONTENT_TYPE_OPTIONS),
    );
    response
}

async fn launch_page() -> Response {
    launch_static_response(LaunchAsset::Page)
}

async fn launch_script() -> Response {
    launch_static_response(LaunchAsset::Script)
}

#[derive(Debug, Deserialize)]
struct ExchangeRequest {
    ticket: String,
    #[serde(default)]
    parent_origin: String,
}

async fn launch_exchange(
    State(state): State<HostState>,
    relay_ctx: Option<axum::Extension<crate::state::RelayRequestContext>>,
    headers: HeaderMap,
    uri: Uri,
    Json(request): Json<ExchangeRequest>,
) -> Response {
    let relay = relay_ctx.is_some();
    let node_origin = node_origin_for_state(&state, &headers, &uri, relay);
    let secure = cookie_secure_transport(state.tls, relay, node_origin.as_deref());
    let exchange = ExchangeRequestContext { relay, node_origin };
    match state.apps.exchange_ticket_secure(
        &state,
        &request.ticket,
        &request.parent_origin,
        secure,
        &exchange,
    ) {
        Ok((cookie, redirect_url, _, session_id)) => {
            let Ok(cookie_header) = HeaderValue::from_str(&cookie) else {
                let mut response = crate::auth::json_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "app session cookie could not be issued",
                );
                let headers = response.headers_mut();
                headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                headers.insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                );
                return response;
            };
            let mut response = (
                StatusCode::OK,
                Json(json!({ "redirect_url": redirect_url, "session_id": session_id })),
            )
                .into_response();
            let headers = response.headers_mut();
            headers.insert(header::SET_COOKIE, cookie_header);
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err((status, code, message)) => {
            let mut response = crate::auth::json_error(status, code, &message);
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
    }
}

fn is_websocket(request: &Request) -> bool {
    request
        .headers()
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

fn cookie_values(headers: &axum::http::HeaderMap) -> Vec<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect()
}

fn gateway_port(state: &HostState) -> Option<u16> {
    if let Some(port) = state.service.app_gateway_port() {
        return Some(port);
    }
    let home = std::env::var("XGRASS_HOME").ok()?;
    let text =
        std::fs::read_to_string(std::path::Path::new(&home).join("apps/.gateway-port")).ok()?;
    text.trim().parse().ok()
}

/// Chromium treats loopback HTTP as a potentially trustworthy origin, so
/// `Secure` / `SameSite=None` / `Partitioned` cookies can be stored there.
/// Packaged Tauri serves the shell from `http://tauri.localhost` and the app
/// iframe from `http://127.0.0.1`; that pair is cross-site and drops Lax
/// cookies as third-party.
fn origin_allows_secure_cookie(origin: &str) -> bool {
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    if url.scheme() == "https" {
        return true;
    }
    if url.scheme() != "http" {
        return false;
    }
    matches!(
        url.host_str(),
        Some("127.0.0.1") | Some("localhost") | Some("::1")
    )
}

/// Cookie flags for an app session `Set-Cookie`. Relay and TLS always use
/// CHIPS (`SameSite=None; Secure; Partitioned`). Loopback HTTP does too so a
/// packaged desktop iframe can keep the session.
fn cookie_secure_transport(tls: bool, relay: bool, node_origin: Option<&str>) -> bool {
    if tls || relay {
        return true;
    }
    match node_origin {
        Some(origin) => origin_allows_secure_cookie(origin),
        None => true,
    }
}

fn is_loopback_host_header(raw: &str) -> bool {
    let host = raw.trim();
    let host = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else if let Some((name, port)) = host.rsplit_once(':') {
        if port.bytes().all(|byte| byte.is_ascii_digit()) {
            name
        } else {
            host
        }
    } else {
        host
    };
    matches!(
        host.trim_end_matches('.').to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

async fn app_proxy(
    State(state): State<HostState>,
    relay_ctx: Option<axum::Extension<crate::state::RelayRequestContext>>,
    request: Request,
) -> Response {
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or("").to_string();
    let cookies = cookie_values(request.headers());
    let Some(session) = state.apps.authorize(&state, &cookies, &path) else {
        let mut response = crate::auth::json_error(
            StatusCode::UNAUTHORIZED,
            "app_session_required",
            "open the app from the host to obtain an app session",
        );
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    };
    let Some(port) = gateway_port(&state) else {
        return crate::auth::json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "gateway_unavailable",
            "app gateway is not running",
        );
    };

    if is_websocket(&request) {
        let (mut parts, _body) = request.into_parts();
        let ws = match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
            Ok(ws) => ws,
            Err(_) => {
                return crate::auth::json_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_websocket",
                    "invalid WebSocket upgrade request",
                )
            }
        };
        let mut upstream = format!("ws://127.0.0.1:{port}{path}");
        if !query.is_empty() {
            upstream.push('?');
            upstream.push_str(&query);
        }
        let headers = parts.headers.clone();
        let cancel = session.cancel.clone();
        let relay = relay_ctx.is_some();
        let (upstream_stream, selected) =
            match connect_upstream_websocket(&upstream, &headers, port, relay).await {
                Ok(value) => value,
                Err(_) => {
                    return crate::auth::json_error(
                        StatusCode::BAD_GATEWAY,
                        "gateway_unreachable",
                        "app gateway WebSocket is unreachable",
                    )
                }
            };
        let ws = match selected {
            Some(protocol) => ws.protocols([protocol]),
            None => ws,
        };
        let media_budget = (relay && is_browser_stream_path(&path))
            .then(|| Arc::new(Mutex::new(RelayMediaBudget::new(Instant::now()))));
        return ws.on_upgrade(move |socket| {
            bridge_websocket(socket, upstream_stream, cancel, media_budget)
        });
    }

    let client = state.gateway_http.clone();
    let mut upstream = format!("http://127.0.0.1:{port}{path}");
    if !query.is_empty() {
        upstream.push('?');
        upstream.push_str(&query);
    }
    let method = request.method().clone();
    let host_header = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let remote_client = relay_ctx.is_some() || !is_loopback_host_header(host_header);
    let upstream_headers = forward_http_headers(request.headers(), port, remote_client);
    let body = request.into_body();
    let body_stream = body
        .into_data_stream()
        .map(|item| item.map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error)));
    let mut builder = client
        .request(method.clone(), &upstream)
        .headers(upstream_headers);
    if method != Method::GET && method != Method::HEAD {
        builder = builder.body(reqwest::Body::wrap_stream(body_stream));
    }
    let upstream_response = match builder.send().await {
        Ok(response) => response,
        Err(error) => {
            return crate::auth::json_error(
                StatusCode::BAD_GATEWAY,
                "gateway_unreachable",
                &format!("app gateway request failed: {error}"),
            )
        }
    };
    let status = upstream_response.status();
    let headers = upstream_response.headers().clone();
    let cancel = session.cancel.clone();
    let source = upstream_response.bytes_stream();
    let cancelled = Box::pin(cancel.clone().cancelled_owned());
    let guarded = CancellableStream {
        inner: Box::pin(source),
        cancel,
        cancelled,
    };
    let body =
        Body::from_stream(guarded.map(|item| {
            item.map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))
        }));
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let out_headers = response.headers_mut();
    for (name, value) in headers.iter() {
        if is_hop_by_hop(name.as_str()) {
            continue;
        }
        out_headers.append(name.clone(), value.clone());
    }
    out_headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn forward_http_headers(
    headers: &axum::http::HeaderMap,
    port: u16,
    remote_client: bool,
) -> reqwest::header::HeaderMap {
    let mut out = reqwest::header::HeaderMap::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower)
            || lower == "host"
            || lower == "cookie"
            || lower == "content-length"
            || lower == "origin"
            || lower == "referer"
            || lower == "x-xgrass-app-proxy"
            || lower == APP_PROXY_RELAY_HEADER
        {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_str().as_bytes()),
            reqwest::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            out.append(name, value);
        }
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("127.0.0.1:{port}")) {
        out.insert(reqwest::header::HOST, value);
    }
    if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("http://127.0.0.1:{port}")) {
        out.insert(reqwest::header::ORIGIN, value);
    }
    if remote_client {
        out.insert(
            reqwest::header::HeaderName::from_static("x-xgrass-app-proxy"),
            reqwest::header::HeaderValue::from_static("1"),
        );
    }
    out
}

/// Loopback client used by the Apps proxy to reach the private AppGateway.
/// Built once per process (`HostState.gateway_http`) so keep-alive is reused.
pub fn loopback_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())
}

struct CancellableStream {
    inner: Pin<Box<dyn Stream<Item = Result<Bytes, reqwest::Error>> + Send>>,
    cancel: CancellationToken,
    cancelled: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl Stream for CancellableStream {
    type Item = Result<Bytes, reqwest::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.cancel.is_cancelled() {
            return Poll::Ready(None);
        }
        if this.cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        this.inner.as_mut().poll_next(cx)
    }
}

async fn connect_upstream_websocket(
    upstream_url: &str,
    headers: &axum::http::HeaderMap,
    port: u16,
    relay: bool,
) -> Result<
    (
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        Option<String>,
    ),
    String,
> {
    let mut client_request = upstream_url
        .into_client_request()
        .map_err(|_| "invalid upstream websocket URL".to_string())?;
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower)
            || lower == "host"
            || lower == "cookie"
            || lower == "origin"
            || lower == APP_PROXY_RELAY_HEADER
            || lower.starts_with("sec-websocket-")
        {
            continue;
        }
        if let Ok(name) =
            tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_str().as_bytes())
        {
            if let Ok(value) =
                tokio_tungstenite::tungstenite::http::HeaderValue::from_bytes(value.as_bytes())
            {
                client_request.headers_mut().insert(name, value);
            }
        }
    }
    if relay {
        client_request.headers_mut().insert(
            tokio_tungstenite::tungstenite::http::HeaderName::from_static(APP_PROXY_RELAY_HEADER),
            tokio_tungstenite::tungstenite::http::HeaderValue::from_static("1"),
        );
    }
    let offered = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(offered) = offered {
        if let Ok(value) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(offered) {
            client_request
                .headers_mut()
                .insert(header::SEC_WEBSOCKET_PROTOCOL, value);
        }
    }
    if let Ok(origin) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!(
        "http://127.0.0.1:{port}"
    )) {
        client_request
            .headers_mut()
            .insert(tokio_tungstenite::tungstenite::http::header::ORIGIN, origin);
    }
    let (upstream, response) = tokio_tungstenite::connect_async(client_request)
        .await
        .map_err(|error| error.to_string())?;
    let selected = response
        .headers()
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .filter(|selected| {
            offered.is_some_and(|offered| {
                offered
                    .split(',')
                    .any(|item| item.trim() == selected.as_str())
            })
        });
    Ok((upstream, selected))
}

async fn bridge_websocket(
    socket: WebSocket,
    upstream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    cancel: CancellationToken,
    media_budget: Option<Arc<Mutex<RelayMediaBudget>>>,
) {
    let (mut client_tx, mut client_rx) = socket.split();
    let (mut upstream_tx, mut upstream_rx) = upstream.split();
    {
        let client_to_upstream = async {
            loop {
                let Some(message) = client_rx.next().await else {
                    break;
                };
                let Ok(message) = message else { break };
                let mapped = match message {
                    AxumMessage::Text(text) => Some(UpstreamMessage::Text(text.as_str().into())),
                    AxumMessage::Binary(bytes) => {
                        Some(UpstreamMessage::Binary(bytes.to_vec().into()))
                    }
                    AxumMessage::Ping(bytes) => Some(UpstreamMessage::Ping(bytes.to_vec().into())),
                    AxumMessage::Pong(bytes) => Some(UpstreamMessage::Pong(bytes.to_vec().into())),
                    AxumMessage::Close(_) => {
                        let _ = upstream_tx.send(UpstreamMessage::Close(None)).await;
                        break;
                    }
                };
                if let Some(mapped) = mapped {
                    if upstream_tx.send(mapped).await.is_err() {
                        break;
                    }
                }
            }
        };
        let upstream_to_client = async {
            loop {
                let Some(message) = upstream_rx.next().await else {
                    break;
                };
                let Ok(message) = message else { break };
                if let Some(budget) = &media_budget {
                    let now = Instant::now();
                    let charge = match &message {
                        UpstreamMessage::Binary(bytes) => Some(bytes.len()),
                        UpstreamMessage::Text(text) if is_browser_frame_text(text) => {
                            Some(text.len())
                        }
                        _ => None,
                    };
                    if let Some(bytes) = charge {
                        let allowed = budget
                            .lock()
                            .map(|mut budget| budget.allow(bytes, now))
                            .unwrap_or(false);
                        if !allowed {
                            continue;
                        }
                    }
                }
                let mapped = match message {
                    UpstreamMessage::Text(text) => {
                        Some(AxumMessage::Text(text.as_str().to_string().into()))
                    }
                    UpstreamMessage::Binary(bytes) => {
                        Some(AxumMessage::Binary(Bytes::from(bytes.to_vec())))
                    }
                    UpstreamMessage::Ping(bytes) => {
                        Some(AxumMessage::Ping(Bytes::from(bytes.to_vec())))
                    }
                    UpstreamMessage::Pong(bytes) => {
                        Some(AxumMessage::Pong(Bytes::from(bytes.to_vec())))
                    }
                    UpstreamMessage::Close(_) => {
                        let _ = client_tx.close().await;
                        break;
                    }
                    _ => None,
                };
                if let Some(mapped) = mapped {
                    if client_tx.send(mapped).await.is_err() {
                        break;
                    }
                }
            }
        };
        tokio::select! {
            _ = client_to_upstream => {}
            _ = upstream_to_client => {}
            _ = cancel.cancelled() => {}
        }
    }
    let _ = client_tx.close().await;
    let _ = upstream_tx.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgrass_relay_protocol::{launch_apps_prefix, LAUNCH_HTML, LAUNCH_JS};

    #[test]
    fn loopback_http_uses_partitioned_secure_cookies() {
        assert!(origin_allows_secure_cookie("http://127.0.0.1:18789"));
        assert!(origin_allows_secure_cookie("http://localhost:1420"));
        assert!(origin_allows_secure_cookie(
            "https://chat-nodes.example.com"
        ));
        assert!(!origin_allows_secure_cookie("http://192.168.1.9:3443"));
        assert!(!origin_allows_secure_cookie("http://tauri.localhost"));
        assert!(cookie_secure_transport(
            false,
            false,
            Some("http://127.0.0.1:9")
        ));
        assert!(cookie_secure_transport(false, false, None));
        assert!(cookie_secure_transport(
            true,
            false,
            Some("https://192.168.1.9:3443")
        ));
        assert!(cookie_secure_transport(false, true, None));
        assert!(!cookie_secure_transport(
            false,
            false,
            Some("http://192.168.1.9:3443")
        ));
    }

    #[test]
    fn app_path_prefix_enforces_app_boundary() {
        assert_eq!(
            app_path_prefix(
                "release:demo",
                "/apps/release/demo/ui/index.html?ptyAccess=abc#tasksAccess=x"
            )
            .unwrap(),
            "/apps/release/demo"
        );
        assert_eq!(
            app_path_prefix("dev:7:demo", "/apps/dev/7/demo/ui/index.html").unwrap(),
            "/apps/dev/7/demo"
        );
        assert!(app_path_prefix("release:demo", "/apps/release/other/ui/index.html").is_err());
        assert!(app_path_prefix("release:demo", "https://evil.example/apps/x").is_err());
        assert!(app_path_prefix("release:demo", "/apps/release/demo/../other/ui").is_err());
        assert!(app_path_prefix("dev:7:demo", "/apps/dev/8/demo/ui/index.html").is_err());
    }

    #[test]
    fn launch_script_keeps_cookies_when_exchanging_the_ticket() {
        assert!(LAUNCH_JS.contains("credentials: \"same-origin\""));
        assert!(!LAUNCH_JS.contains("credentials: \"omit\""));
        assert!(LAUNCH_JS.contains("prefix + \"/apps/__launch/exchange\""));
        assert!(LAUNCH_JS
            .contains("JSON.stringify({ ticket: data.ticket, parent_origin: event.origin })"));
        assert!(!LAUNCH_JS.contains("application/x-www-form-urlencoded"));
        assert!(!LAUNCH_JS.contains("form.method"));
        assert!(LAUNCH_JS.contains("window.location.replace(entry.href)"));
        assert!(LAUNCH_JS.contains("announceReady()"));
        assert!(LAUNCH_JS.contains("Date.now() - readyStarted < 20000"));
        assert!(LAUNCH_JS.contains("window.clearTimeout(readyTimer)"));
        assert!(LAUNCH_HTML.contains(LAUNCH_JS));
        assert!(!LAUNCH_HTML.contains("src=\"__launch.js\""));
        assert!(!LAUNCH_HTML.contains("/apps/__launch.js"));
    }

    #[test]
    fn launch_apps_prefix_matches_relay_and_direct_paths() {
        assert_eq!(launch_apps_prefix("/apps/__launch"), "");
        assert_eq!(launch_apps_prefix("/n/4060ti/apps/__launch"), "/n/4060ti");
        assert_eq!(launch_apps_prefix("/other/path"), "");
        assert_eq!(launch_apps_prefix("/n/label/apps/__launch/"), "/n/label");
        assert_eq!(launch_apps_prefix("/n/first/apps/x/apps/y"), "/n/first");
    }

    #[tokio::test]
    async fn launch_static_responses_match_shared_assets_and_headers() {
        for (asset, response) in [
            (LaunchAsset::Page, launch_page().await),
            (LaunchAsset::Script, launch_script().await),
        ] {
            assert_eq!(response.status(), StatusCode::OK);
            let headers = response.headers();
            assert_eq!(
                headers
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some(asset.content_type())
            );
            assert_eq!(
                headers
                    .get(header::CACHE_CONTROL)
                    .and_then(|value| value.to_str().ok()),
                Some(LAUNCH_CACHE_CONTROL)
            );
            assert_eq!(
                headers
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|value| value.to_str().ok()),
                Some(LAUNCH_CONTENT_TYPE_OPTIONS)
            );
            assert_eq!(
                headers
                    .get(header::CONTENT_SECURITY_POLICY)
                    .and_then(|value| value.to_str().ok()),
                asset.content_security_policy()
            );
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("read launch asset body");
            assert_eq!(body.as_ref(), asset.body().as_bytes());
        }
    }

    #[test]
    fn absolute_gateway_urls_are_rewritten_to_relative_paths() {
        assert_eq!(
            relative_gateway_url(
                "http://127.0.0.1:9123/apps/release/demo/ui/index.html?ptyAccess=t#tasksAccess=x"
            )
            .unwrap(),
            "/apps/release/demo/ui/index.html?ptyAccess=t#tasksAccess=x"
        );
        assert!(relative_gateway_url("https://evil.example/apps/x").is_err());
        assert!(relative_gateway_url("http://127.0.0.1:9123/other").is_err());
    }

    #[test]
    fn node_origin_from_host_normalizes_and_rejects_bad_authorities() {
        assert_eq!(
            node_origin_from_host("192.168.1.50:8443", true, 8443).unwrap(),
            "https://192.168.1.50:8443"
        );
        assert_eq!(
            node_origin_from_host("Example.COM:3000", false, 3000).unwrap(),
            "http://example.com:3000"
        );
        assert_eq!(
            node_origin_from_host("Example.COM:443", true, 443).unwrap(),
            "https://example.com"
        );
        assert_eq!(
            node_origin_from_host("[2001:DB8::1]:8443", true, 8443).unwrap(),
            "https://[2001:db8::1]:8443"
        );
        assert_eq!(
            node_origin_from_host("[2001:db8::1]:443", true, 443).unwrap(),
            "https://[2001:db8::1]"
        );
        for bad in [
            "",
            "example.com",
            "example.com:9999",
            "example.com:",
            "example.com:abc",
            "example.com:70000",
            "user@example.com:8443",
            "example.com:8443/path",
            "example.com:8443?q=1",
            "example.com:8443#frag",
            "example.com:8443,evil.com:8443",
            "example.com:8443\\evil",
            "2001:db8::1:8443",
            "[2001:db8::1",
        ] {
            assert!(
                node_origin_from_host(bad, true, 8443).is_err(),
                "expected reject: {bad}"
            );
        }
        // Scheme is taken from the listener, not from the Host header.
        assert!(node_origin_from_host("example.com:443", true, 8443).is_err());
    }

    #[test]
    fn ticket_origin_resolution_distinguishes_missing_invalid_and_relay() {
        let uri: Uri = "https://node.invalid/api/apps/open".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("192.168.1.50:8443"));
        assert_eq!(
            resolve_ticket_origin(&headers, &uri, true, Some(8443), false),
            TicketOrigin::NodeCandidate("https://192.168.1.50:8443".into())
        );
        assert_eq!(
            resolve_ticket_origin(&headers, &uri, true, Some(8443), true),
            TicketOrigin::Unbound
        );

        let mut bound = headers.clone();
        bound.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:5173"),
        );
        assert_eq!(
            resolve_ticket_origin(&bound, &uri, true, Some(8443), false),
            TicketOrigin::Bound("http://localhost:5173".into())
        );

        let mut invalid = headers.clone();
        invalid.append(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:5173"),
        );
        invalid.append(
            header::ORIGIN,
            HeaderValue::from_static("http://localhost:5173"),
        );
        assert_eq!(
            resolve_ticket_origin(&invalid, &uri, true, Some(8443), false),
            TicketOrigin::Invalid
        );

        let mut tauri_origin = headers.clone();
        tauri_origin.insert(
            header::ORIGIN,
            HeaderValue::from_static("tauri://localhost"),
        );
        assert_eq!(
            extract_origin_header(&tauri_origin),
            OriginHeader::Valid("tauri://localhost".into())
        );
        for desktop in [
            "http://tauri.localhost",
            "https://tauri.localhost",
            "http://127.0.0.1:1420",
            "http://localhost:1420",
        ] {
            let mut header = headers.clone();
            header.insert(header::ORIGIN, HeaderValue::from_str(desktop).unwrap());
            assert_eq!(
                extract_origin_header(&header),
                OriginHeader::Valid(desktop.into()),
                "{desktop}"
            );
        }
        let mut custom_origin = headers.clone();
        custom_origin.insert(
            header::ORIGIN,
            HeaderValue::from_static("myapp://localhost"),
        );
        assert_eq!(extract_origin_header(&custom_origin), OriginHeader::Invalid);

        let mut null_origin = headers.clone();
        null_origin.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(extract_origin_header(&null_origin), OriginHeader::Invalid);

        let mut malformed_host = headers.clone();
        malformed_host.insert(
            header::HOST,
            HeaderValue::from_static("evil.example@192.168.1.50:8443"),
        );
        assert_eq!(
            resolve_ticket_origin(&malformed_host, &uri, true, Some(8443), false),
            TicketOrigin::Invalid
        );

        // HTTP/2-style authority in the URI when Host is absent.
        let mut no_host = HeaderMap::new();
        let h2_uri: Uri = "https://node.example:8443/api/apps/open".parse().unwrap();
        no_host.remove(header::HOST);
        assert_eq!(
            resolve_ticket_origin(&no_host, &h2_uri, true, Some(8443), false),
            TicketOrigin::NodeCandidate("https://node.example:8443".into())
        );
    }

    #[test]
    fn ticket_origin_falls_back_to_lan_https_listener() {
        let uri: Uri = "https://192.168.1.50:8443/api/apps/open".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("192.168.1.50:8443"));
        // Desktop loopback HTTP plus dedicated LAN HTTPS — the phone path.
        assert_eq!(
            resolve_ticket_origin_across(
                &headers,
                &uri,
                false,
                [(false, Some(18789)), (true, Some(8443))],
            ),
            TicketOrigin::NodeCandidate("https://192.168.1.50:8443".into())
        );
        assert_eq!(
            resolve_ticket_origin_across(&headers, &uri, false, [(false, Some(18789))]),
            TicketOrigin::Invalid
        );
        let mut null_origin = headers.clone();
        null_origin.insert(header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(
            resolve_ticket_origin_across(
                &null_origin,
                &uri,
                false,
                [(false, Some(18789)), (true, Some(8443))],
            ),
            TicketOrigin::Invalid,
            "invalid Origin must not be rescued by LAN Host fallback"
        );
    }

    #[test]
    fn ticket_origin_bindings_are_shared_by_rpc_and_sse() {
        assert_eq!(
            ticket_origin_bindings(&TicketOrigin::Bound("https://chat.example.com".into())),
            Some((Some("https://chat.example.com".into()), None))
        );
        assert_eq!(
            ticket_origin_bindings(&TicketOrigin::NodeCandidate(
                "https://192.168.1.50:8443".into()
            )),
            Some((None, Some("https://192.168.1.50:8443".into())))
        );
        assert_eq!(
            ticket_origin_bindings(&TicketOrigin::Unbound),
            Some((None, None))
        );
        assert_eq!(ticket_origin_bindings(&TicketOrigin::Invalid), None);
    }

    #[test]
    fn ticket_exchange_rejects_direct_candidate_on_relay_and_vice_versa() {
        let candidate = "https://192.168.1.50:8443";
        let matching = ExchangeRequestContext {
            relay: false,
            node_origin: Some(candidate.into()),
        };
        assert!(ticket_exchange_origin_ok(
            None,
            Some(candidate),
            candidate,
            false,
            &matching
        ));

        let relay_exchange = ExchangeRequestContext {
            relay: true,
            node_origin: Some(candidate.into()),
        };
        assert!(
            !ticket_exchange_origin_ok(None, Some(candidate), candidate, true, &relay_exchange),
            "direct candidate tickets must not exchange on a relayed request"
        );

        let other_host = ExchangeRequestContext {
            relay: false,
            node_origin: Some("https://192.168.1.51:8443".into()),
        };
        assert!(!ticket_exchange_origin_ok(
            None,
            Some(candidate),
            candidate,
            true,
            &other_host
        ));

        let bound = "http://localhost:5173";
        assert!(ticket_exchange_origin_ok(
            Some(bound),
            None,
            bound,
            true,
            &relay_exchange
        ));
        assert!(
            ticket_exchange_origin_ok(Some(bound), None, bound, false, &relay_exchange),
            "a bound ticket redeems on origin match even when the node allow-list is empty"
        );
        assert!(!ticket_exchange_origin_ok(
            Some(bound),
            None,
            candidate,
            true,
            &matching
        ));

        // Unbound (relay issuance without Origin) stays on the configured allow-list.
        assert!(ticket_exchange_origin_ok(
            None,
            None,
            "http://localhost:5173",
            true,
            &matching
        ));
        assert!(!ticket_exchange_origin_ok(
            None, None, candidate, false, &matching
        ));
    }

    #[test]
    fn apps_proxy_keeps_forwarding_tasks_access_header_without_rewriting() {
        let mut headers = HeaderMap::new();
        headers.insert("x-tasks-access", HeaderValue::from_static("tasks-token"));
        headers.insert("cookie", HeaderValue::from_static("xg_app_s=secret"));
        headers.insert("origin", HeaderValue::from_static("https://evil.example"));
        let forwarded = forward_http_headers(&headers, 4100, false);
        assert!(forwarded.get("x-xgrass-app-proxy").is_none());
        let remote = forward_http_headers(&headers, 4100, true);
        assert_eq!(
            remote
                .get("x-xgrass-app-proxy")
                .and_then(|value| value.to_str().ok()),
            Some("1")
        );
        assert_eq!(
            forwarded
                .get("x-tasks-access")
                .and_then(|value| value.to_str().ok()),
            Some("tasks-token")
        );
        assert!(forwarded.get("cookie").is_none());
        assert_eq!(
            forwarded
                .get("origin")
                .and_then(|value| value.to_str().ok()),
            Some("http://127.0.0.1:4100")
        );
        assert_eq!(
            forwarded.get("host").and_then(|value| value.to_str().ok()),
            Some("127.0.0.1:4100")
        );
    }

    #[test]
    fn browser_relay_media_budget_accounts_encoded_bytes_and_detects_stream_paths() {
        assert!(is_browser_stream_path(
            "/apps/release/browser/browser/stream"
        ));
        assert!(!is_browser_stream_path(
            "/apps/release/browser/browser/tabs"
        ));
        assert!(!is_browser_stream_path("/browser/stream"));
        assert!(is_browser_frame_text("{\"type\":\"frame\",\"seq\":1}"));
        assert!(!is_browser_frame_text("{\"type\":\"tabs\",\"tabs\":[]}"));

        let t0 = Instant::now();
        let mut budget = RelayMediaBudget::new(t0);
        assert!(budget.allow(200_000, t0));
        assert!(budget.allow(50_000, t0));
        // The next frame waits (is dropped) instead of blocking control.
        assert!(!budget.allow(50_000, t0));
        assert!(!budget.allow(300_000, t0));
        assert!(budget.allow(100_000, t0 + Duration::from_millis(600)));
        // Five-second hard window ceiling.
        assert!(!budget.allow(RELAY_MEDIA_WINDOW_MAX_BYTES, t0 + Duration::from_secs(4)));
        // After the window passes, capacity is restored.
        assert!(budget.allow(200_000, t0 + Duration::from_secs(8)));
    }

    #[test]
    fn relay_header_is_stripped_from_client_requests() {
        let mut headers = HeaderMap::new();
        headers.insert(APP_PROXY_RELAY_HEADER, HeaderValue::from_static("1"));
        let forwarded = forward_http_headers(&headers, 4100, true);
        assert!(forwarded.get(APP_PROXY_RELAY_HEADER).is_none());
    }
}
