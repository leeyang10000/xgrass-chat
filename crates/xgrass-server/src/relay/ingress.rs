//! Private business ingress listener (Caddy -> Server). Validates trusted
//! source CIDR, edge-overwritten SNI/Host proof headers, exact assigned node
//! domain, strict route policy, double authentication and live access tickets,
//! then streams the single business request through a paired Host data link.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use futures::{SinkExt, StreamExt};
use serde_json::json;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::WsFrame;
use xgrass_relay_protocol::{
    allows_host_access_header, classify_target, is_allowed_api_request, is_allowed_app_request,
    launch_asset_for_path, validate_target, DataMessage, ErrorCode, HeaderPairs, LaunchAsset,
    RequestKind, RouteClass, TargetError, HEADER_PROOF_HOST, HEADER_PROOF_LABEL, HEADER_PROOF_SNI,
    LAUNCH_CACHE_CONTROL, LAUNCH_CONTENT_TYPE_OPTIONS, LAUNCH_EXCHANGE_PATH, RELAY_ACCESS_HEADER,
};

use crate::relay::access::{AccessContext, AccessError};
use crate::relay::config::{ip_in_cidrs, label_valid};
use crate::relay::registry::{DataEvent, DataLink, RelayRegistry};
use crate::relay::stream::{
    app_path_under_prefix, error_code_to_status, forward_http, parse_app_cookie, RelayHttpRequest,
    ResponseIntercept, UsageAccum,
};
use crate::store::{now_utc, token_digest, ServerStore};
use crate::ServerState;

pub fn build_ingress_router(state: ServerState) -> Router {
    let router: Router<ServerState> = Router::new().fallback(ingress_handler);
    router.with_state(state)
}

struct IngressAuth {
    harness_id: String,
    label: String,
    public_origin: String,
}

fn bearer_from_headers(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty() && token.len() <= 1024).then(|| token.to_string())
}

fn origin_of(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn referer_origin(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::REFERER)?.to_str().ok()?.trim();
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?;
    Some(match parsed.port() {
        Some(port) => format!("{}://{}:{port}", parsed.scheme(), host),
        None => format!("{}://{}", parsed.scheme(), host),
    })
}

fn api_origin_allowed(state: &ServerState, origin: &str) -> bool {
    origin == state.relay.config.web_origin
        || state.allowed_origins.iter().any(|item| item == origin)
}

fn browser_origin_of_base(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    let origin = parsed.origin().ascii_serialization();
    (origin != "null").then_some(origin)
}

fn app_origin_allowed(state: &ServerState, auth: &IngressAuth, origin: &str) -> bool {
    origin == state.relay.config.web_origin
        || browser_origin_of_base(&auth.public_origin).is_some_and(|value| value == origin)
        || state.allowed_origins.iter().any(|item| item == origin)
}

/// Pre-authentication CORS origin: only trusted browser origins receive
/// error CORS headers, and routing/authentication is never waived.
fn pre_auth_cors_origin(state: &ServerState, headers: &HeaderMap) -> Option<String> {
    let origin = origin_of(headers)?;
    let browser_origin =
        xgrass_relay_protocol::public_browser_origin(&state.relay.config.node_domain_suffix);
    if origin == state.relay.config.web_origin
        || origin == browser_origin
        || state.allowed_origins.iter().any(|item| *item == origin)
    {
        Some(origin)
    } else {
        None
    }
}

fn attach_cors_origin(response: &mut Response, origin: &str) {
    if response
        .headers()
        .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    {
        return;
    }
    if let Ok(value) = HeaderValue::from_str(origin) {
        response
            .headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
        response
            .headers_mut()
            .insert(header::VARY, HeaderValue::from_static("Origin"));
    }
}

fn is_websocket_request(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

fn launch_static_response(
    asset: LaunchAsset,
    method: &Method,
    allow_origin: Option<&str>,
) -> Response {
    let body = if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(asset.body())
    };
    let mut response = Response::new(body);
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
    if let Some(origin) = allow_origin {
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        }
    }
    response
}

fn error_response(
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
    let mut response = (status, axum::Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Some(origin) = allow_origin {
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            headers.insert(header::VARY, HeaderValue::from_static("Origin"));
            headers.insert(
                header::ACCESS_CONTROL_EXPOSE_HEADERS,
                HeaderValue::from_static(
                    "content-range, content-length, content-disposition, accept-ranges",
                ),
            );
        }
    }
    response
}

fn access_error_response(err: AccessError, allow_origin: Option<&str>) -> Response {
    let mut response = (err.status, axum::Json(err.body())).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if err.status == StatusCode::UNAUTHORIZED && err.code == "unauthorized" {
        headers.insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"xgrass-relay\""),
        );
    }
    if let Some(origin) = allow_origin {
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        }
    }
    response
}

fn error_code_response(code: ErrorCode, allow_origin: Option<&str>) -> Response {
    let (status, text) = error_code_to_status(code);
    error_response(status, text, "relay request failed", allow_origin, None)
}

async fn relay_row_by_label(
    store: &ServerStore,
    label: &str,
) -> Result<Option<RelayLabelRow>, String> {
    let row: Option<(
        String,
        Option<String>,
        i8,
        i8,
        i64,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT CONVERT(r.harness_id USING utf8mb4), CONVERT(h.owner_account_id USING utf8mb4), r.local_enabled, r.owner_revoked, r.policy_epoch, CONVERT(r.protocol USING utf8mb4), CONVERT(r.label USING utf8mb4) FROM harness_relay r JOIN harnesses h ON h.id = r.harness_id WHERE r.label = ?",
    )
    .bind(label)
    .fetch_optional(store.pool())
    .await
    .map_err(|_| "lookup relay label failed".to_string())?;
    Ok(row.map(
        |(
            harness_id,
            owner_account_id,
            local_enabled,
            owner_revoked,
            policy_epoch,
            protocol,
            label,
        )| {
            RelayLabelRow {
                harness_id,
                owner_account_id,
                local_enabled: local_enabled != 0,
                owner_revoked: owner_revoked != 0,
                policy_epoch: policy_epoch.max(0) as u64,
                protocol,
                label,
            }
        },
    ))
}

struct RelayLabelRow {
    harness_id: String,
    owner_account_id: Option<String>,
    local_enabled: bool,
    owner_revoked: bool,
    policy_epoch: u64,
    protocol: Option<String>,
    label: String,
}

async fn authenticate_ingress(
    state: &ServerState,
    headers: &HeaderMap,
    peer: SocketAddr,
) -> Result<IngressAuth, Response> {
    let config = &state.relay.config;
    if !state.relay.is_enabled() {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "relay is disabled",
            None,
            None,
        ));
    }
    if !ip_in_cidrs(peer.ip(), &config.trusted_ingress_cidrs) {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "untrusted ingress source",
            None,
            None,
        ));
    }
    let proof_host = headers
        .get(HEADER_PROOF_HOST)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().trim_end_matches('.').to_ascii_lowercase())
        .unwrap_or_default();
    let proof_sni = headers
        .get(HEADER_PROOF_SNI)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().trim_end_matches('.').to_ascii_lowercase())
        .unwrap_or_default();
    let host_header = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim())
        .unwrap_or("");
    let host_without_port = if host_header.starts_with('[') {
        host_header.to_string()
    } else {
        host_header.split(':').next().unwrap_or("").to_string()
    }
    .trim_end_matches('.')
    .to_ascii_lowercase();
    if proof_host.is_empty()
        || proof_sni.is_empty()
        || proof_host != proof_sni
        || proof_host != host_without_port
    {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "relay edge host proof mismatch",
            None,
            None,
        ));
    }
    if proof_host != config.node_domain_suffix {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown node domain",
            None,
            None,
        ));
    }
    // The label comes exclusively from the edge-overwritten path proof header.
    let proof_label = headers
        .get(HEADER_PROOF_LABEL)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim())
        .unwrap_or("");
    if !label_valid(proof_label) {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown node domain",
            None,
            None,
        ));
    }
    let label = proof_label;
    let row = match relay_row_by_label(&state.store, label).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return Err(error_response(
                StatusCode::NOT_FOUND,
                "not_found",
                "unknown node domain",
                None,
                None,
            ))
        }
        Err(_) => {
            return Err(error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "store_error",
                "relay authorisation unavailable",
                None,
                None,
            ))
        }
    };
    if row.label != label
        || !row.local_enabled
        || row.owner_revoked
        || row.protocol.as_deref() != Some(xgrass_relay_protocol::PROTOCOL)
        || !state.relay.pilot_allows(&row.harness_id)
    {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown or unauthorised node domain",
            None,
            None,
        ));
    }
    let Some(owner_id) = row.owner_account_id.clone() else {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown or unauthorised node domain",
            None,
            None,
        ));
    };
    // Owner bans/policy are enforced live on every request.
    if let Ok(Some(_)) = state
        .store
        .active_ban("harness", &row.harness_id, "remote")
        .await
    {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown or unauthorised node domain",
            None,
            None,
        ));
    }
    if let Ok(Some(_)) = state.store.active_ban("user", &owner_id, "remote").await {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown or unauthorised node domain",
            None,
            None,
        ));
    }
    let owner_policy = match state.store.effective_policy(&owner_id).await {
        Ok(policy) => policy,
        Err(_) => {
            return Err(error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "store_error",
                "relay authorisation unavailable",
                None,
                None,
            ))
        }
    };
    if owner_policy.source == "denied"
        || !owner_policy.permissions.allow_host_relay
        || !owner_policy.permissions.allow_remote_access
    {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown or unauthorised node domain",
            None,
            None,
        ));
    }
    let session = state.relay.current_session(&row.harness_id);
    match session {
        Some(session)
            if session.ready.load(std::sync::atomic::Ordering::SeqCst)
                && session.policy_epoch == row.policy_epoch
                && session.generation > 0 =>
        {
            let _ = row.policy_epoch;
        }
        _ => {
            return Err(error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "offline",
                "harness is offline",
                None,
                None,
            ))
        }
    }
    Ok(IngressAuth {
        public_origin: config.public_origin_for_label(label),
        harness_id: row.harness_id,
        label: label.to_string(),
    })
}

fn header_pair(name: &str, value: &HeaderValue) -> Option<(String, String)> {
    let value = value.to_str().ok()?;
    if name.is_empty() || value.is_empty() || value.len() > 16 * 1024 {
        return None;
    }
    Some((name.to_ascii_lowercase(), value.to_string()))
}

fn collect_allowed_headers(headers: &HeaderMap, allow: &[&str]) -> HeaderPairs {
    let mut pairs = Vec::new();
    for (name, value) in headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if allow.iter().any(|item| *item == lower) {
            if let Some(pair) = header_pair(&lower, value) {
                pairs.push(pair);
            }
        }
    }
    pairs
}

/// Headers forwarded for an authenticated app request. Host capability
/// headers (`x-{id}-access`) are added only after app session validation and
/// only on the matching capability tree; everything else keeps the existing
/// app header policy. New builtins do not need an ingress allow-list entry.
fn collect_app_request_headers(headers: &HeaderMap, method: &str, raw_target: &str) -> HeaderPairs {
    let mut pairs = collect_allowed_headers(
        headers,
        &[
            "accept",
            "content-type",
            "content-length",
            "range",
            "if-range",
            "if-none-match",
            "if-modified-since",
            "cache-control",
            "x-xgrass-client",
        ],
    );
    for (name, value) in headers.iter() {
        let lower = name.as_str();
        if allows_host_access_header(lower, method, raw_target) {
            if let Some(pair) = header_pair(lower, value) {
                pairs.push(pair);
            }
        }
    }
    pairs
}

fn parse_cookie_pairs(headers: &HeaderMap) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for value in headers.get_all(header::COOKIE).iter() {
        let Ok(raw) = value.to_str() else { continue };
        for piece in raw.split(';') {
            if let Some((name, value)) = piece.trim().split_once('=') {
                let name = name.trim();
                let value = value.trim();
                if !name.is_empty() && !value.is_empty() && name.len() <= 128 && value.len() <= 1024
                {
                    pairs.push((name.to_string(), value.to_string()));
                }
            }
        }
    }
    pairs
}

fn parse_protocols(headers: &HeaderMap) -> Vec<String> {
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|item| {
                    !item.is_empty()
                        && item.len() <= 128
                        && item.bytes().all(|b| b.is_ascii_graphic() && b != b',')
                })
                .take(16)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn preflight_response(origin: &str, api: bool) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        if api {
            HeaderValue::from_static(
                "authorization, content-type, accept, x-xgrass-relay-access, cache-control, last-event-id, range, if-range, if-none-match, if-modified-since",
            )
        } else {
            HeaderValue::from_static("content-type, accept, range, if-range")
        },
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    if !api {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn ingress_handler(State(state): State<ServerState>, request: Request) -> Response {
    let Some(peer) = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0)
    else {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            "untrusted ingress source",
            None,
            None,
        );
    };
    let cors_origin = pre_auth_cors_origin(&state, request.headers());
    let auth = match authenticate_ingress(&state, request.headers(), peer).await {
        Ok(auth) => auth,
        Err(mut response) => {
            if let Some(origin) = cors_origin.as_deref() {
                attach_cors_origin(&mut response, origin);
            }
            return response;
        }
    };
    let method = request.method().clone();
    let raw_target = request
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| request.uri().path().to_string());
    let origin = origin_of(request.headers());
    let headers_snapshot = request.headers().clone();
    let is_preflight = method == Method::OPTIONS
        && headers_snapshot.contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    // Browsers treat any non-2xx OPTIONS as a CORS failure. Classify the path
    // without the query so a Windows attachment path cannot fail preflight.
    if is_preflight {
        let path_only = raw_target
            .split_once('?')
            .map(|(path, _)| path)
            .unwrap_or(raw_target.as_str());
        let route = match classify_target(path_only) {
            Ok((route, _)) => route,
            Err(TargetError::Forbidden) => {
                let mut response = error_response(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "unknown route",
                    None,
                    None,
                );
                if let Some(origin) = cors_origin.as_deref() {
                    attach_cors_origin(&mut response, origin);
                }
                return response;
            }
            Err(TargetError::BadRequest) => {
                let mut response = error_response(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "invalid request target",
                    None,
                    None,
                );
                if let Some(origin) = cors_origin.as_deref() {
                    attach_cors_origin(&mut response, origin);
                }
                return response;
            }
        };
        let allow_origin = match route {
            RouteClass::Api => origin
                .as_deref()
                .filter(|origin| api_origin_allowed(&state, origin))
                .map(str::to_string),
            RouteClass::Apps => origin
                .as_deref()
                .filter(|origin| app_origin_allowed(&state, &auth, origin))
                .map(str::to_string),
        };
        let allowed = match route {
            RouteClass::Api => is_allowed_api_request("OPTIONS", path_only),
            RouteClass::Apps => is_allowed_app_request("OPTIONS", path_only),
        };
        return match allow_origin.as_deref() {
            Some(origin) if allowed => preflight_response(origin, route == RouteClass::Api),
            _ => error_response(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "preflight origin or route is not allowed",
                allow_origin.as_deref(),
                None,
            ),
        };
    }
    if validate_target(&raw_target).is_err() {
        let mut response = error_response(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "invalid request target",
            None,
            None,
        );
        if let Some(origin) = cors_origin.as_deref() {
            attach_cors_origin(&mut response, origin);
        }
        return response;
    }
    let route = match classify_target(&raw_target) {
        Ok((route, _)) => route,
        Err(TargetError::Forbidden) => {
            let mut response = error_response(
                StatusCode::NOT_FOUND,
                "not_found",
                "unknown route",
                None,
                None,
            );
            if let Some(origin) = cors_origin.as_deref() {
                attach_cors_origin(&mut response, origin);
            }
            return response;
        }
        Err(TargetError::BadRequest) => {
            let mut response = error_response(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "invalid request target",
                None,
                None,
            );
            if let Some(origin) = cors_origin.as_deref() {
                attach_cors_origin(&mut response, origin);
            }
            return response;
        }
    };
    let allow_origin = match route {
        RouteClass::Api => origin
            .as_deref()
            .filter(|origin| api_origin_allowed(&state, origin))
            .map(str::to_string),
        RouteClass::Apps => origin
            .as_deref()
            .filter(|origin| app_origin_allowed(&state, &auth, origin))
            .map(str::to_string),
    };
    if let Some(origin) = origin.as_deref() {
        let allowed = match route {
            RouteClass::Api => api_origin_allowed(&state, origin),
            RouteClass::Apps => app_origin_allowed(&state, &auth, origin),
        };
        if !allowed {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "request origin is not allowed",
                None,
                None,
            );
        }
    }
    match route {
        RouteClass::Api => {
            handle_api(
                &state,
                &auth,
                request,
                method,
                raw_target,
                origin,
                allow_origin,
            )
            .await
        }
        RouteClass::Apps => {
            handle_apps(
                &state,
                &auth,
                request,
                method,
                raw_target,
                origin,
                allow_origin,
            )
            .await
        }
    }
}

async fn harness_key_id(store: &ServerStore, harness_id: &str, token: &str) -> Option<String> {
    let digest = token_digest(token);
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT CONVERT(key_id USING utf8mb4) FROM api_keys WHERE harness_id = ? AND token_digest = ? AND revoked_at IS NULL",
    )
    .bind(harness_id)
    .bind(&digest)
    .fetch_optional(store.pool())
    .await
    .ok()?;
    row.map(|(key_id,)| key_id)
}

async fn handle_api(
    state: &ServerState,
    auth: &IngressAuth,
    request: Request,
    method: Method,
    raw_target: String,
    origin: Option<String>,
    allow_origin: Option<String>,
) -> Response {
    let method_str = method.as_str().to_uppercase();
    if !is_allowed_api_request(&method_str, &raw_target) {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown API route",
            allow_origin.as_deref(),
            None,
        );
    }
    if method_str == "OPTIONS" {
        return match allow_origin.as_deref() {
            Some(origin) => preflight_response(origin, true),
            None => error_response(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "origin is required for preflight",
                None,
                None,
            ),
        };
    }
    let headers = request.headers().clone();
    let Some(node_token) = bearer_from_headers(&headers) else {
        let mut response = error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid node API key",
            allow_origin.as_deref(),
            None,
        );
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"xgrass-harness\""),
        );
        return response;
    };
    let Some(key_id) = harness_key_id(&state.store, &auth.harness_id, &node_token).await else {
        let mut response = error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid node API key",
            allow_origin.as_deref(),
            None,
        );
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"xgrass-harness\""),
        );
        return response;
    };
    let Some(ticket) = headers
        .get(RELAY_ACCESS_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
    else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "relay access ticket is required",
            allow_origin.as_deref(),
            None,
        );
    };
    let access = match state
        .relay
        .access
        .validate_token(
            &state.relay,
            &state.store,
            &ticket,
            &auth.harness_id,
            Some(&key_id),
            origin.as_deref(),
        )
        .await
    {
        Ok(context) => context,
        Err(err) => return access_error_response(err, allow_origin.as_deref()),
    };
    let path = raw_target.split('?').next().unwrap_or(&raw_target);
    let long_stream = path == "/api/events";
    let intercept = if method_str == "POST" && path == "/api/apps/open" {
        ResponseIntercept::AppsOpen {
            path_prefix_fallback: String::new(),
        }
    } else if method_str == "GET" && path == "/api/events" {
        ResponseIntercept::AppsEvents
    } else {
        ResponseIntercept::None
    };
    let allowed = [
        "authorization",
        "origin",
        "accept",
        "content-type",
        "content-length",
        "range",
        "if-range",
        "if-none-match",
        "if-modified-since",
        "cache-control",
        "last-event-id",
        "x-xgrass-client",
    ];
    // Never forward the relay access ticket or cookies to Host.
    let forward_pairs = collect_allowed_headers(&headers, &allowed)
        .into_iter()
        .filter(|(name, value)| !(name == "origin" && !api_origin_allowed(state, value)))
        .collect::<HeaderPairs>();
    let Some(session) = state.relay.current_session(&auth.harness_id) else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "offline",
            "harness is offline",
            allow_origin.as_deref(),
            None,
        );
    };
    let pending = match state.relay.open_request(
        &session,
        RequestKind::Http,
        state.relay.config.open_timeout_ms,
        long_stream,
        access.cancel.clone(),
    ) {
        Ok(pending) => pending,
        Err(code) => {
            return error_response(
                if code == ErrorCode::Busy {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                },
                if code == ErrorCode::Busy {
                    "busy"
                } else {
                    code.as_str()
                },
                "relay stream limit reached or harness unavailable",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let request_id = pending.request_id.clone();
    let (link, active) = match pending.wait().await {
        Ok(pair) => pair,
        Err(code) => {
            return error_response(
                if code == ErrorCode::OpenTimeout {
                    StatusCode::GATEWAY_TIMEOUT
                } else if code == ErrorCode::Busy {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::BAD_GATEWAY
                },
                code.as_str(),
                "relay open failed",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let body = request.into_body();
    let relay_request = RelayHttpRequest {
        access: access.clone(),
        request_id,
        harness_id: auth.harness_id.clone(),
        method: method_str,
        path_and_query: raw_target.clone(),
        headers: forward_pairs,
        long_stream,
        body,
    };
    match forward_http(state.relay.clone(), link, active, relay_request, intercept).await {
        Ok(mut result) => {
            filter_headers_in_place(
                result.response.headers_mut(),
                ResponseMode::Api,
                allow_origin.as_deref(),
                None,
                &auth.label,
            );
            result.response
        }
        Err((status, code)) => error_response(
            status,
            error_code_to_status(code).1,
            "relay request failed",
            allow_origin.as_deref(),
            None,
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResponseMode {
    Api,
    Apps,
}

fn filter_headers_in_place(
    headers: &mut HeaderMap,
    mode: ResponseMode,
    origin: Option<&str>,
    app_prefix: Option<&str>,
    node_label: &str,
) {
    let keep: &[&str] = match mode {
        ResponseMode::Api => &[
            "content-type",
            "content-range",
            "accept-ranges",
            "content-disposition",
            "cache-control",
            "etag",
            "last-modified",
            "vary",
            "x-content-type-options",
            "www-authenticate",
            "location",
        ],
        ResponseMode::Apps => &[
            "content-type",
            "content-range",
            "accept-ranges",
            "content-disposition",
            "cache-control",
            "etag",
            "last-modified",
            "vary",
            "x-content-type-options",
            "content-security-policy",
            "content-security-policy-report-only",
            "x-frame-options",
            "cross-origin-resource-policy",
            "cross-origin-embedder-policy",
            "referrer-policy",
            "permissions-policy",
            "location",
        ],
    };
    let original = headers.clone();
    let mut filtered = HeaderMap::new();
    for (name, value) in original.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if keep.contains(&lower.as_str()) {
            if lower == "location" {
                if let Ok(raw) = value.to_str() {
                    let raw = raw.trim();
                    let node_prefix = format!("/n/{node_label}");
                    let rewritten = if raw.is_empty()
                        || raw.contains('\\')
                        || raw.chars().any(|c| c.is_control())
                        || raw.contains("..")
                    {
                        None
                    } else if raw.starts_with('/') {
                        if raw.starts_with("//") {
                            None
                        } else if raw.starts_with("/apps/") || raw.starts_with("/api/") {
                            Some(format!("{node_prefix}{raw}"))
                        } else if raw == node_prefix || raw.starts_with(&format!("{node_prefix}/"))
                        {
                            // Already prefixed once: never concatenate /n/<label> again.
                            Some(raw.to_string())
                        } else {
                            Some(raw.to_string())
                        }
                    } else if raw.contains("://") || raw.starts_with("//") {
                        // Never forward an absolute redirect from a Host app.
                        None
                    } else {
                        // Safe relative redirect (for example a service UI
                        // subtree redirect) stays relative to the iframe path.
                        Some(raw.to_string())
                    };
                    if let Some(rewritten) = rewritten {
                        if let Ok(rewritten) = HeaderValue::from_str(&rewritten) {
                            filtered.append(name.clone(), rewritten);
                        }
                    }
                }
                continue;
            }
            filtered.append(name.clone(), value.clone());
        } else if mode == ResponseMode::Apps && lower == "set-cookie" {
            if let Ok(raw) = value.to_str() {
                if let Some(sanitized) = sanitize_set_cookie(raw, app_prefix, node_label) {
                    if let Ok(value) = HeaderValue::from_str(&sanitized) {
                        filtered.append(header::SET_COOKIE, value);
                    }
                }
            }
        }
    }
    if let Some(origin) = origin {
        if let Ok(value) = HeaderValue::from_str(origin) {
            filtered.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
            filtered.insert(header::VARY, HeaderValue::from_static("Origin"));
            if mode == ResponseMode::Api {
                filtered.insert(
                    header::ACCESS_CONTROL_EXPOSE_HEADERS,
                    HeaderValue::from_static(
                        "content-range, content-length, content-disposition, accept-ranges",
                    ),
                );
            }
        }
    }
    *headers = filtered;
}

fn issued_app_set_cookie(headers: &HeaderMap) -> bool {
    headers.get_all(header::SET_COOKIE).iter().any(|value| {
        value
            .to_str()
            .ok()
            .map(|raw| {
                let first = raw.split(';').next().unwrap_or("").trim();
                first.starts_with("xg_app_") && first.contains('=')
            })
            .unwrap_or(false)
    })
}

fn sanitize_set_cookie(raw: &str, prefix: Option<&str>, node_label: &str) -> Option<String> {
    let (name, value, path) = parse_app_cookie(raw)?;
    if let Some(prefix) = prefix {
        if !app_path_under_prefix(&path, prefix) {
            return None;
        }
    }
    let mut same_site: Option<String> = None;
    let mut partitioned = false;
    let mut max_age: Option<String> = None;
    for attr in raw.split(';').skip(1) {
        let attr = attr.trim();
        let lower = attr.to_ascii_lowercase();
        if lower == "partitioned" {
            partitioned = true;
        } else if let Some((key, val)) = attr.split_once('=') {
            let key = key.trim().to_ascii_lowercase();
            let val = val.trim();
            match key.as_str() {
                "samesite" => {
                    if matches!(val.to_ascii_lowercase().as_str(), "none" | "lax" | "strict") {
                        same_site = Some(val.to_string());
                    }
                }
                "max-age" => {
                    if val.chars().all(|c| c.is_ascii_digit()) {
                        max_age = Some(val.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = format!("{name}={value}; Path=/n/{node_label}{path}; HttpOnly; Secure");
    if let Some(same_site) = same_site {
        out.push_str("; SameSite=");
        out.push_str(&same_site);
    } else {
        out.push_str("; SameSite=None");
    }
    if partitioned {
        out.push_str("; Partitioned");
    }
    if let Some(max_age) = max_age {
        out.push_str("; Max-Age=");
        out.push_str(&max_age);
    }
    if out.len() > 1024 {
        return None;
    }
    Some(out)
}

async fn handle_apps(
    state: &ServerState,
    auth: &IngressAuth,
    request: Request,
    method: Method,
    raw_target: String,
    origin: Option<String>,
    allow_origin: Option<String>,
) -> Response {
    let method_str = method.as_str().to_uppercase();
    if !is_allowed_app_request(&method_str, &raw_target) {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "unknown app route",
            allow_origin.as_deref(),
            None,
        );
    }
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(&raw_target)
        .to_string();
    if method_str == "OPTIONS" {
        return match allow_origin.as_deref() {
            Some(origin) => preflight_response(origin, false),
            None => error_response(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "origin is required for preflight",
                None,
                None,
            ),
        };
    }
    if method_str == "POST" && path == LAUNCH_EXCHANGE_PATH {
        return handle_apps_exchange(state, auth, request, raw_target, origin, allow_origin).await;
    }
    if matches!(method, Method::GET | Method::HEAD) && !is_websocket_request(request.headers()) {
        if let Some(asset) = launch_asset_for_path(&path) {
            if let Some(origin) = origin.as_deref() {
                if !app_origin_allowed(state, auth, origin) {
                    return error_response(
                        StatusCode::FORBIDDEN,
                        "forbidden_app_origin",
                        "app origin is not allowed",
                        None,
                        None,
                    );
                }
            }
            return launch_static_response(asset, &method, allow_origin.as_deref());
        }
    }
    // All other apps requests authenticate via a bound xg_app_* cookie.
    let cookies = parse_cookie_pairs(request.headers());
    let mut matched: Option<(AccessContext, Vec<String>)> = None;
    for (name, value) in &cookies {
        if !name.starts_with("xg_app_") {
            continue;
        }
        let Some(binding) = state.relay.access.lookup_app_cookie(value) else {
            continue;
        };
        if binding.harness_id != auth.harness_id {
            continue;
        }
        if !app_path_under_prefix(&path, &binding.path_prefix) {
            continue;
        }
        let context = match state
            .relay
            .access
            .validate_by_id(&state.relay, &state.store, &binding.access_id)
            .await
        {
            Ok(context) => context,
            Err(err) => return access_error_response(err, allow_origin.as_deref()),
        };
        if context.harness_id != auth.harness_id {
            continue;
        }
        // Collect every cookie bound to the same access session and prefix.
        let mut pairs = Vec::new();
        for (candidate_name, candidate_value) in &cookies {
            if !candidate_name.starts_with("xg_app_") {
                continue;
            }
            if let Some(candidate_binding) = state.relay.access.lookup_app_cookie(candidate_value) {
                if candidate_binding.access_id == context.access_id
                    && candidate_binding.harness_id == auth.harness_id
                    && app_path_under_prefix(&path, &candidate_binding.path_prefix)
                {
                    pairs.push(format!("{candidate_name}={candidate_value}"));
                }
            }
        }
        matched = Some((context, pairs));
        break;
    }
    let Some((access, cookie_pairs)) = matched else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "app_session_required",
            "open the app from the host to obtain an app session",
            allow_origin.as_deref(),
            None,
        );
    };
    let headers = request.headers().clone();
    if is_websocket_request(&headers) {
        return handle_app_ws(
            state,
            auth,
            request,
            raw_target,
            origin,
            allow_origin,
            access,
            cookie_pairs.join("; "),
        )
        .await;
    }
    let referer = referer_origin(&headers);
    if let Some(origin) = origin.as_deref() {
        if !app_origin_allowed(state, auth, origin) {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app origin is not allowed",
                None,
                None,
            );
        }
    } else if matches!(method_str.as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
        let ok = referer
            .as_deref()
            .is_some_and(|value| app_origin_allowed(state, auth, value));
        if !ok {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app request origin cannot be verified",
                allow_origin.as_deref(),
                None,
            );
        }
    } else if let Some(referer) = referer.as_deref() {
        if !app_origin_allowed(state, auth, referer) {
            return error_response(
                StatusCode::FORBIDDEN,
                "forbidden_app_origin",
                "app referer is not allowed",
                None,
                None,
            );
        }
    }
    let mut allowed_headers: HeaderPairs = Vec::new();
    allowed_headers.push(("cookie".into(), cookie_pairs.join("; ")));
    if let Some(origin) = origin.as_ref() {
        allowed_headers.push(("origin".into(), origin.clone()));
    }
    if let Some(referer) = referer.as_ref() {
        allowed_headers.push(("referer".into(), referer.clone()));
    }
    allowed_headers.extend(collect_app_request_headers(
        &headers,
        &method_str,
        &raw_target,
    ));
    let Some(session) = state.relay.current_session(&auth.harness_id) else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "offline",
            "harness is offline",
            allow_origin.as_deref(),
            None,
        );
    };
    let pending = match state.relay.open_request(
        &session,
        RequestKind::Http,
        state.relay.config.open_timeout_ms,
        false,
        access.cancel.clone(),
    ) {
        Ok(pending) => pending,
        Err(code) => {
            return error_response(
                if code == ErrorCode::Busy {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                },
                code.as_str(),
                "relay stream limit reached",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let request_id = pending.request_id.clone();
    let (link, active) = match pending.wait().await {
        Ok(pair) => pair,
        Err(code) => {
            return error_response(
                if code == ErrorCode::OpenTimeout {
                    StatusCode::GATEWAY_TIMEOUT
                } else {
                    StatusCode::BAD_GATEWAY
                },
                code.as_str(),
                "relay open failed",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let relay_request = RelayHttpRequest {
        access,
        request_id,
        harness_id: auth.harness_id.clone(),
        method: method_str,
        path_and_query: raw_target,
        headers: allowed_headers,
        long_stream: false,
        body: request.into_body(),
    };
    match forward_http(
        state.relay.clone(),
        link,
        active,
        relay_request,
        ResponseIntercept::None,
    )
    .await
    {
        Ok(mut result) => {
            filter_headers_in_place(
                result.response.headers_mut(),
                ResponseMode::Apps,
                allow_origin.as_deref(),
                None,
                &auth.label,
            );
            result.response
        }
        Err((status, code)) => error_response(
            status,
            error_code_to_status(code).1,
            "relay request failed",
            allow_origin.as_deref(),
            None,
        ),
    }
}

async fn handle_apps_exchange(
    state: &ServerState,
    auth: &IngressAuth,
    request: Request,
    raw_target: String,
    _origin: Option<String>,
    allow_origin: Option<String>,
) -> Response {
    let headers = request.headers().clone();
    let body = match axum::body::to_bytes(request.into_body(), 16 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_launch",
                "launch exchange body is too large or unreadable",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let parsed: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_launch",
                "launch exchange body is not valid JSON",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let Some(ticket) = parsed
        .get("ticket")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 256)
    else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_launch",
            "launch ticket is required",
            allow_origin.as_deref(),
            None,
        );
    };
    let parent_origin = parsed
        .get("parent_origin")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if parent_origin.is_empty() || !app_origin_allowed(state, auth, parent_origin) {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_launch_origin",
            "launch parent origin is not allowed",
            allow_origin.as_deref(),
            None,
        );
    }
    let Some(binding) = state.relay.access.consume_app_ticket(ticket) else {
        return error_response(
            StatusCode::UNAUTHORIZED,
            "invalid_launch_ticket",
            "launch ticket is invalid, expired, or already used",
            allow_origin.as_deref(),
            None,
        );
    };
    if binding.harness_id != auth.harness_id {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_launch_origin",
            "launch ticket belongs to another node",
            allow_origin.as_deref(),
            None,
        );
    }
    let access = match state
        .relay
        .access
        .validate_by_id(&state.relay, &state.store, &binding.access_id)
        .await
    {
        Ok(context) => context,
        Err(err) => return access_error_response(err, allow_origin.as_deref()),
    };
    if access.harness_id != auth.harness_id {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_launch_origin",
            "launch ticket access session belongs to another node",
            allow_origin.as_deref(),
            None,
        );
    }
    let Some(session) = state.relay.current_session(&auth.harness_id) else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "offline",
            "harness is offline",
            allow_origin.as_deref(),
            None,
        );
    };
    let pending = match state.relay.open_request(
        &session,
        RequestKind::Http,
        state.relay.config.open_timeout_ms,
        false,
        access.cancel.clone(),
    ) {
        Ok(pending) => pending,
        Err(code) => {
            return error_response(
                if code == ErrorCode::Busy {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                },
                code.as_str(),
                "relay stream limit reached",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let request_id = pending.request_id.clone();
    let (link, active) = match pending.wait().await {
        Ok(pair) => pair,
        Err(code) => {
            return error_response(
                if code == ErrorCode::OpenTimeout {
                    StatusCode::GATEWAY_TIMEOUT
                } else {
                    StatusCode::BAD_GATEWAY
                },
                code.as_str(),
                "relay open failed",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let mut allowed_headers: HeaderPairs = vec![
        ("content-type".into(), "application/json".into()),
        ("accept".into(), "application/json".into()),
    ];
    if let Some(origin) = origin_of(&headers) {
        allowed_headers.push(("origin".into(), origin));
    }
    allowed_headers.extend(collect_allowed_headers(
        &headers,
        &["referer", "x-xgrass-client"],
    ));
    let relay_request = RelayHttpRequest {
        access,
        request_id,
        harness_id: auth.harness_id.clone(),
        method: "POST".into(),
        path_and_query: raw_target,
        headers: allowed_headers,
        long_stream: false,
        body: Body::from(body),
    };
    match forward_http(
        state.relay.clone(),
        link,
        active,
        relay_request,
        ResponseIntercept::AppsExchange {
            path_prefix: binding.path_prefix.clone(),
        },
    )
    .await
    {
        Ok(mut result) => {
            filter_headers_in_place(
                result.response.headers_mut(),
                ResponseMode::Apps,
                allow_origin.as_deref(),
                Some(&binding.path_prefix),
                &auth.label,
            );
            if result.response.status().is_success()
                && !issued_app_set_cookie(result.response.headers())
            {
                return error_response(
                    StatusCode::BAD_GATEWAY,
                    "app_session_unavailable",
                    "app session cookie was not issued",
                    allow_origin.as_deref(),
                    None,
                );
            }
            result.response
        }
        Err((status, code)) => error_response(
            status,
            error_code_to_status(code).1,
            "relay request failed",
            allow_origin.as_deref(),
            None,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_app_ws(
    state: &ServerState,
    auth: &IngressAuth,
    request: Request,
    raw_target: String,
    origin: Option<String>,
    allow_origin: Option<String>,
    access: AccessContext,
    cookie_header: String,
) -> Response {
    let Some(origin) = origin else {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_app_origin",
            "app WebSocket requires an allowed Origin",
            None,
            None,
        );
    };
    if !app_origin_allowed(state, auth, &origin) {
        return error_response(
            StatusCode::FORBIDDEN,
            "forbidden_app_origin",
            "app WebSocket origin is not allowed",
            None,
            None,
        );
    }
    let protocols = parse_protocols(request.headers());
    let (mut parts, _body) = request.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, state).await {
        Ok(upgrade) => upgrade,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_websocket",
                "invalid WebSocket upgrade request",
                None,
                None,
            )
        }
    };
    let Some(session) = state.relay.current_session(&auth.harness_id) else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "offline",
            "harness is offline",
            allow_origin.as_deref(),
            None,
        );
    };
    let pending = match state.relay.open_request(
        &session,
        RequestKind::AppWs,
        state.relay.config.open_timeout_ms,
        true,
        access.cancel.clone(),
    ) {
        Ok(pending) => pending,
        Err(code) => {
            return error_response(
                if code == ErrorCode::Busy {
                    StatusCode::TOO_MANY_REQUESTS
                } else {
                    StatusCode::SERVICE_UNAVAILABLE
                },
                code.as_str(),
                "relay stream limit reached",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let request_id = pending.request_id.clone();
    let (mut link, active) = match pending.wait().await {
        Ok(pair) => pair,
        Err(code) => {
            return error_response(
                if code == ErrorCode::OpenTimeout {
                    StatusCode::GATEWAY_TIMEOUT
                } else {
                    StatusCode::BAD_GATEWAY
                },
                code.as_str(),
                "relay open failed",
                allow_origin.as_deref(),
                None,
            )
        }
    };
    let open = DataMessage::WsOpen {
        request_id: request_id.clone(),
        path_and_query: raw_target,
        origin: Some(origin),
        cookie: Some(cookie_header),
        protocols: protocols.clone(),
    };
    if let Err(code) = link.send_message(&open).await {
        return error_response(
            StatusCode::BAD_GATEWAY,
            code.as_str(),
            "app WebSocket open failed",
            allow_origin.as_deref(),
            None,
        );
    }
    let deadline = Duration::from_millis(state.relay.config.first_response_ms.max(1000));
    let accepted = tokio::select! {
        biased;
        _ = active.cancel.cancelled() => Err(ErrorCode::Cancelled),
        next = tokio::time::timeout(deadline, link.recv()) => match next {
            Ok(Some(DataEvent::Text(DataMessage::WsAccept { request_id: got, subprotocol }))) if got == request_id => {
                if let Some(selected) = &subprotocol {
                    if !protocols.iter().any(|item| item == selected) {
                        Err(ErrorCode::BadRequest)
                    } else {
                        Ok(Some(selected.clone()))
                    }
                } else {
                    Ok(None)
                }
            }
            Ok(Some(DataEvent::Text(DataMessage::WsReject { code, .. }))) => Err(code),
            Ok(Some(DataEvent::Text(DataMessage::Error { code, .. }))) => Err(code),
            Ok(Some(DataEvent::Text(DataMessage::Cancel { .. }))) => Err(ErrorCode::Cancelled),
            Ok(Some(DataEvent::Text(_))) => Err(ErrorCode::UpstreamFailed),
            Ok(Some(DataEvent::Binary(_))) | Ok(Some(DataEvent::Closed)) | Ok(None) => Err(ErrorCode::UpstreamFailed),
            Err(_) => Err(ErrorCode::Timeout),
        }
    };
    let selected = match accepted {
        Ok(selected) => selected,
        Err(code) => {
            link.cancel.cancel();
            return error_response(
                StatusCode::BAD_GATEWAY,
                code.as_str(),
                "app WebSocket upgrade rejected",
                allow_origin.as_deref(),
                None,
            );
        }
    };
    let registry = state.relay.clone();
    let access_for_task = access.clone();
    let upgrade = match selected {
        Some(protocol) => upgrade.protocols([protocol]),
        None => upgrade,
    };
    upgrade.on_upgrade(move |socket| async move {
        app_ws_bridge(socket, link, active, request_id, registry, access_for_task).await;
    })
}

async fn app_ws_bridge(
    socket: WebSocket,
    link: DataLink,
    active: crate::relay::registry::ActiveStream,
    request_id: String,
    registry: Arc<RelayRegistry>,
    access: AccessContext,
) {
    let _ = request_id;
    let (mut sink, mut stream) = socket.split();
    let (sink_tx, mut sink_rx) = mpsc::channel::<Message>(8);
    let cancel = CancellationToken::new();
    let writer_cancel = cancel.clone();
    let writer = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = writer_cancel.cancelled() => break,
                msg = sink_rx.recv() => {
                    let Some(msg) = msg else { break };
                    if sink.send(msg).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });
    let DataLink {
        tx,
        mut rx,
        cancel: data_cancel,
    } = link;
    let usage = Arc::new(UsageAccum {
        upload: std::sync::atomic::AtomicU64::new(0),
        download: std::sync::atomic::AtomicU64::new(0),
        requests: std::sync::atomic::AtomicU64::new(1),
    });
    let browser_to_host = {
        let tx = tx.clone();
        let sink_tx = sink_tx.clone();
        let cancel = cancel.clone();
        let data_cancel = data_cancel.clone();
        let usage = usage.clone();
        tokio::spawn(async move {
            loop {
                let msg = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    _ = data_cancel.cancelled() => break,
                    msg = stream.next() => msg,
                };
                let Some(Ok(msg)) = msg else { break };
                match msg {
                    Message::Text(text) => {
                        let payload = text.as_str().as_bytes().to_vec();
                        let len = payload.len() as u64;
                        let frame = match WsFrame::Text(text.as_str().to_string()).encode() {
                            Ok(frame) => frame,
                            Err(_) => break,
                        };
                        let sent = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => break,
                            result = tx.send(crate::relay::registry::DataWire::Binary(frame)) => result,
                        };
                        if sent.is_err() {
                            break;
                        }
                        usage
                            .upload
                            .fetch_add(len, std::sync::atomic::Ordering::Relaxed);
                    }
                    Message::Binary(bytes) => {
                        let payload = bytes.to_vec();
                        let len = payload.len() as u64;
                        let frame = match WsFrame::Binary(payload).encode() {
                            Ok(frame) => frame,
                            Err(_) => break,
                        };
                        let sent = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => break,
                            result = tx.send(crate::relay::registry::DataWire::Binary(frame)) => result,
                        };
                        if sent.is_err() {
                            break;
                        }
                        usage
                            .upload
                            .fetch_add(len, std::sync::atomic::Ordering::Relaxed);
                    }
                    Message::Ping(payload) => {
                        let _ = sink_tx.try_send(Message::Pong(payload));
                    }
                    Message::Pong(_) => {}
                    Message::Close(frame) => {
                        let (code, reason) = frame
                            .map(|f| (f.code, f.reason.to_string()))
                            .unwrap_or((1000, String::new()));
                        if let Ok(bytes) = (WsFrame::Close { code, reason }).encode() {
                            let _ = tx
                                .send(crate::relay::registry::DataWire::Binary(bytes))
                                .await;
                        }
                        break;
                    }
                }
            }
            cancel.cancel();
        })
    };
    let host_to_browser = {
        let cancel = cancel.clone();
        let data_cancel = data_cancel.clone();
        let usage = usage.clone();
        let sink_tx = sink_tx.clone();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    _ = data_cancel.cancelled() => break,
                    _ = active.cancel.cancelled() => break,
                    event = rx.recv() => event,
                };
                match event {
                    Some(DataEvent::Binary(bytes)) => {
                        let Ok(frame) = WsFrame::decode(&bytes) else {
                            break;
                        };
                        let (message, len) = match frame {
                            WsFrame::Text(text) => {
                                let len = text.len() as u64;
                                (Message::Text(text.into()), len)
                            }
                            WsFrame::Binary(payload) => {
                                let len = payload.len() as u64;
                                (Message::Binary(payload.into()), len)
                            }
                            WsFrame::Close { code, reason } => {
                                let _ = sink_tx
                                    .send(Message::Close(Some(CloseFrame {
                                        code,
                                        reason: reason.into(),
                                    })))
                                    .await;
                                break;
                            }
                        };
                        if sink_tx.send(message).await.is_err() {
                            break;
                        }
                        usage
                            .download
                            .fetch_add(len, std::sync::atomic::Ordering::Relaxed);
                    }
                    Some(DataEvent::Text(DataMessage::Error { .. }))
                    | Some(DataEvent::Text(DataMessage::Cancel { .. }))
                    | Some(DataEvent::Closed)
                    | None => break,
                    Some(DataEvent::Text(_)) => {}
                }
            }
            cancel.cancel();
        })
    };
    drop(sink_tx);
    drop(tx);
    let _ = browser_to_host.await;
    let _ = host_to_browser.await;
    cancel.cancel();
    data_cancel.cancel();
    let _ = writer.await;
    let upload = usage.upload.load(std::sync::atomic::Ordering::Relaxed);
    let download = usage.download.load(std::sync::atomic::Ordering::Relaxed);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_set_cookie_prefixes_node_path_and_rejects_domain() {
        assert_eq!(
            sanitize_set_cookie(
                "xg_app_s=as_abc; Path=/apps/release/demo; HttpOnly; Secure; SameSite=None",
                Some("/apps/release/demo"),
                "xgrass-abc",
            )
            .as_deref(),
            Some(
                "xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/demo; HttpOnly; Secure; SameSite=None"
            )
        );
        assert!(sanitize_set_cookie(
            "xg_app_s=as_abc; Path=/apps/release/demo; Domain=chat-nodes.example.com; Secure",
            None,
            "xgrass-abc",
        )
        .is_none());
        assert!(sanitize_set_cookie(
            "xg_app_s=as_abc; Path=/other/release/demo; Secure",
            None,
            "xgrass-abc",
        )
        .is_none());
        assert!(sanitize_set_cookie(
            "xg_app_s=as_abc; Path=/apps/release/demo; Secure",
            Some("/apps/release/other"),
            "xgrass-abc",
        )
        .is_none());
        assert_eq!(
            sanitize_set_cookie(
                "xg_app_s=as_abc; Path=/apps/release/terminal; HttpOnly; SameSite=None; Partitioned; Max-Age=7200; Secure",
                Some("/apps/release/terminal"),
                "xgrass-45d83380d",
            )
            .as_deref(),
            Some(
                "xg_app_s=as_abc; Path=/n/xgrass-45d83380d/apps/release/terminal; HttpOnly; Secure; SameSite=None; Partitioned; Max-Age=7200"
            )
        );
    }

    #[test]
    fn json_exchange_cookie_survives_filter_and_matches_first_ui_get() {
        use crate::relay::stream::path_prefix_from_app_url;

        let open_url = "/apps/release/terminal/ui/ui/index.html?ptyAccess=t#tasksAccess=x";
        let ticket_prefix = path_prefix_from_app_url(open_url).expect("open url prefix");
        assert_eq!(ticket_prefix, "/apps/release/terminal");

        let host_cookie = "xg_app_s=as_cookie_value; Path=/apps/release/terminal; HttpOnly; SameSite=None; Partitioned; Max-Age=7200; Secure";
        let (name, value, path) = parse_app_cookie(host_cookie).expect("bindable host cookie");
        assert_eq!(name, "xg_app_s");
        assert_eq!(value, "as_cookie_value");
        assert!(app_path_under_prefix(&path, &ticket_prefix));

        let sanitized = sanitize_set_cookie(host_cookie, Some(&ticket_prefix), "xgrass-45d83380d")
            .expect("filter must keep the cookie");
        assert!(sanitized.contains("Path=/n/xgrass-45d83380d/apps/release/terminal"));
        assert!(sanitized.contains("Partitioned"));
        assert!(sanitized.contains("SameSite=None"));
        assert!(!sanitized.contains("Domain="));
        assert!(!sanitized.contains("Path=/n/xgrass-45d83380d/n/"));

        let public_ui = "/n/xgrass-45d83380d/apps/release/terminal/ui/ui/index.html";
        let rewritten_ui = "/apps/release/terminal/ui/ui/index.html";
        let browser_path = sanitized
            .split(';')
            .find_map(|part| part.trim().strip_prefix("Path=").map(str::to_string))
            .expect("sanitized path");
        assert!(
            public_ui == browser_path || public_ui.starts_with(&format!("{browser_path}/")),
            "browser Path {browser_path} must cover {public_ui}"
        );
        assert!(app_path_under_prefix(rewritten_ui, &path));
        assert!(!app_path_under_prefix(
            "/apps/release/library/ui/index.html",
            &path
        ));
        assert!(!app_path_under_prefix(public_ui, &path));

        let mut headers = HeaderMap::new();
        headers.append(
            header::SET_COOKIE,
            HeaderValue::from_str(host_cookie).unwrap(),
        );
        filter_headers_in_place(
            &mut headers,
            ResponseMode::Apps,
            None,
            Some(&ticket_prefix),
            "xgrass-45d83380d",
        );
        assert!(issued_app_set_cookie(&headers));
        headers.remove(header::SET_COOKIE);
        headers.append(
            header::SET_COOKIE,
            HeaderValue::from_static("xg_app_s=as_abc; Path=/apps/release/other; HttpOnly; Secure"),
        );
        filter_headers_in_place(
            &mut headers,
            ResponseMode::Apps,
            None,
            Some(&ticket_prefix),
            "xgrass-45d83380d",
        );
        assert!(!issued_app_set_cookie(&headers));
    }

    #[test]
    fn filter_headers_prefixes_relative_locations_and_app_cookie_paths() {
        let mut headers = HeaderMap::new();
        headers.append(
            header::LOCATION,
            HeaderValue::from_static("/apps/release/demo/ui/index.html"),
        );
        headers.append(header::LOCATION, HeaderValue::from_static("/api/meta"));
        headers.append(
            header::LOCATION,
            HeaderValue::from_static("/n/xgrass-abc/apps/release/demo/service/"),
        );
        headers.append(header::LOCATION, HeaderValue::from_static("service/"));
        headers.append(
            header::LOCATION,
            HeaderValue::from_static("https://example.com/absolute"),
        );
        headers.append(
            header::SET_COOKIE,
            HeaderValue::from_static("xg_app_s=as_abc; Path=/apps/release/demo; HttpOnly; Secure"),
        );
        filter_headers_in_place(
            &mut headers,
            ResponseMode::Apps,
            None,
            Some("/apps/release/demo"),
            "xgrass-abc",
        );
        let locations: Vec<_> = headers
            .get_all(header::LOCATION)
            .iter()
            .map(|value| value.to_str().unwrap().to_string())
            .collect();
        assert_eq!(
            locations,
            vec![
                "/n/xgrass-abc/apps/release/demo/ui/index.html".to_string(),
                "/n/xgrass-abc/api/meta".to_string(),
                "/n/xgrass-abc/apps/release/demo/service/".to_string(),
                "service/".to_string(),
            ]
        );
        assert_eq!(
            headers
                .get(header::SET_COOKIE)
                .unwrap()
                .to_str()
                .unwrap(),
            "xg_app_s=as_abc; Path=/n/xgrass-abc/apps/release/demo; HttpOnly; Secure; SameSite=None"
        );
    }

    #[test]
    fn filter_headers_in_place_drops_response_content_length() {
        for mode in [ResponseMode::Api, ResponseMode::Apps] {
            let mut headers = HeaderMap::new();
            headers.append(header::CONTENT_LENGTH, HeaderValue::from_static("123"));
            headers.append(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            headers.append(
                header::CONTENT_RANGE,
                HeaderValue::from_static("bytes 0-1/2"),
            );
            filter_headers_in_place(&mut headers, mode, None, None, "xgrass-abc");
            assert!(headers.get(header::CONTENT_LENGTH).is_none());
            assert_eq!(
                headers.get(header::CONTENT_TYPE).unwrap(),
                "application/json"
            );
            assert_eq!(headers.get(header::CONTENT_RANGE).unwrap(), "bytes 0-1/2");
        }
    }

    #[test]
    fn app_origin_matches_shared_browser_origin_not_base_path() {
        assert_eq!(
            browser_origin_of_base("https://chat-nodes.example.com/n/xgrass-abc").as_deref(),
            Some("https://chat-nodes.example.com")
        );
        assert_eq!(browser_origin_of_base("not-a-url"), None);
    }

    fn cors_test_state() -> ServerState {
        let mut config = crate::relay::RelayConfig::from_env();
        config.web_origin = "https://chat.example.com".to_string();
        config.node_domain_suffix = "chat-nodes.example.com".to_string();
        let mut state =
            ServerState::with_relay(Arc::new(ServerStore::test_lazy_store()), None, config);
        state.allowed_origins = Arc::new(vec![
            "http://tauri.localhost".to_string(),
            "http://127.0.0.1:1420".to_string(),
        ]);
        state
    }

    #[tokio::test]
    async fn node_api_cors_allows_web_origin_and_rejects_random_origin() {
        let state = cors_test_state();
        assert!(api_origin_allowed(&state, "https://chat.example.com"));
        assert!(!api_origin_allowed(&state, "https://random.example"));

        let mut headers = HeaderMap::new();
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://chat.example.com"),
        );
        assert_eq!(
            pre_auth_cors_origin(&state, &headers).as_deref(),
            Some("https://chat.example.com")
        );
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://random.example"),
        );
        assert_eq!(pre_auth_cors_origin(&state, &headers), None);
    }

    fn apps_test_state() -> ServerState {
        let mut config = crate::relay::RelayConfig::from_env();
        config.enabled = true;
        config.web_origin = "https://chat.example.com".to_string();
        config.node_domain_suffix = "chat-nodes.example.com".to_string();
        let mut state =
            ServerState::with_relay(Arc::new(ServerStore::test_lazy_store()), None, config);
        state.allowed_origins = Arc::new(vec![
            "http://tauri.localhost".to_string(),
            "http://127.0.0.1:1420".to_string(),
        ]);
        state
    }

    fn apps_test_auth() -> IngressAuth {
        IngressAuth {
            harness_id: "h_test".to_string(),
            label: "xgrass-test".to_string(),
            public_origin: "https://chat-nodes.example.com/n/xgrass-test".to_string(),
        }
    }

    async fn call_apps_with_body(
        method: Method,
        target: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> Response {
        let state = apps_test_state();
        let auth = apps_test_auth();
        let mut builder = Request::builder().method(method.clone()).uri(target);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let request = builder.body(body).expect("test request");
        let origin = origin_of(request.headers());
        let allow_origin = origin
            .as_deref()
            .filter(|origin| app_origin_allowed(&state, &auth, origin))
            .map(str::to_string);
        handle_apps(
            &state,
            &auth,
            request,
            method,
            target.to_string(),
            origin,
            allow_origin,
        )
        .await
    }

    async fn call_apps(method: Method, target: &str, headers: &[(&str, &str)]) -> Response {
        call_apps_with_body(method, target, headers, Body::empty()).await
    }

    async fn response_body(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("read response body")
            .to_vec()
    }

    #[tokio::test]
    async fn launch_static_routes_serve_without_app_cookie() {
        use xgrass_relay_protocol::{
            launch_apps_prefix, LaunchAsset, LAUNCH_HTML, LAUNCH_HTML_CSP, LAUNCH_JS,
            LAUNCH_PAGE_PATH, LAUNCH_SCRIPT_PATH,
        };
        assert_eq!(
            launch_apps_prefix("/n/xgrass-test/apps/__launch"),
            "/n/xgrass-test"
        );
        assert!(LAUNCH_JS.contains("indexOf(\"/apps/\")"));
        let assets = [
            (LAUNCH_PAGE_PATH, LaunchAsset::Page, LAUNCH_HTML),
            (LAUNCH_SCRIPT_PATH, LaunchAsset::Script, LAUNCH_JS),
        ];
        for (path, asset, expected_body) in assets {
            let response = call_apps(Method::GET, path, &[]).await;
            assert_eq!(response.status(), StatusCode::OK, "GET {path}");
            let headers = response.headers();
            assert_eq!(
                headers
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some(asset.content_type()),
                "content-type for {path}"
            );
            assert_eq!(
                headers
                    .get(header::CACHE_CONTROL)
                    .and_then(|value| value.to_str().ok()),
                Some("no-store"),
                "cache-control for {path}"
            );
            assert_eq!(
                headers
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|value| value.to_str().ok()),
                Some("nosniff"),
                "nosniff for {path}"
            );
            assert_eq!(
                headers
                    .get(header::CONTENT_SECURITY_POLICY)
                    .and_then(|value| value.to_str().ok()),
                (asset == LaunchAsset::Page).then_some(LAUNCH_HTML_CSP),
                "CSP for {path}"
            );
            assert!(
                headers.get(header::SET_COOKIE).is_none(),
                "no cookie for {path}"
            );
            assert!(
                headers.get(header::LOCATION).is_none(),
                "no redirect for {path}"
            );
            assert_eq!(response_body(response).await, expected_body.as_bytes());
        }

        let response = call_apps(Method::GET, "/apps/__launch?ready=1", &[]).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response_body(response).await, LAUNCH_HTML.as_bytes());

        let response = call_apps(
            Method::GET,
            LAUNCH_PAGE_PATH,
            &[("origin", "https://chat-nodes.example.com")],
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|value| value.to_str().ok()),
            Some("https://chat-nodes.example.com")
        );
    }

    #[tokio::test]
    async fn launch_static_head_returns_headers_without_body() {
        use xgrass_relay_protocol::{LaunchAsset, LAUNCH_PAGE_PATH, LAUNCH_SCRIPT_PATH};
        for (path, asset) in [
            (LAUNCH_PAGE_PATH, LaunchAsset::Page),
            (LAUNCH_SCRIPT_PATH, LaunchAsset::Script),
        ] {
            let response = call_apps(Method::HEAD, path, &[]).await;
            assert_eq!(response.status(), StatusCode::OK, "HEAD {path}");
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok()),
                Some(asset.content_type()),
                "HEAD content-type for {path}"
            );
            assert_eq!(
                response
                    .headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|value| value.to_str().ok()),
                Some("no-store"),
                "HEAD cache-control for {path}"
            );
            assert_eq!(
                response
                    .headers()
                    .get(header::X_CONTENT_TYPE_OPTIONS)
                    .and_then(|value| value.to_str().ok()),
                Some("nosniff"),
                "HEAD nosniff for {path}"
            );
            assert!(response.headers().get(header::SET_COOKIE).is_none());
            assert!(
                response_body(response).await.is_empty(),
                "HEAD body for {path}"
            );
        }
    }

    #[tokio::test]
    async fn launch_static_rejects_wrong_methods_similar_paths_and_upgrade() {
        for (method, target) in [
            (Method::POST, "/apps/__launch"),
            (Method::PUT, "/apps/__launch"),
            (Method::POST, "/apps/__launch.js"),
            (Method::DELETE, "/apps/__launch.js"),
            (Method::GET, "/apps/__launch/"),
            (Method::GET, "/apps/__launch.js/"),
            (Method::GET, "/apps/__launch-extra"),
            (Method::GET, "/apps/__launch.js.map"),
            (Method::GET, "/apps/__launch/exchange"),
            (Method::GET, "/apps/%5f%5flaunch"),
            (Method::GET, "/apps/release/demo/../__launch"),
            (Method::GET, "/n/xgrass-test/apps/__launch"),
            (Method::GET, "/n/xgrass-test/apps/__launch.js"),
        ] {
            let response = call_apps(method.clone(), target, &[]).await;
            assert!(
                matches!(
                    response.status(),
                    StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST
                ),
                "{method} {target} returned {}",
                response.status()
            );
            assert!(
                !response_body(response)
                    .await
                    .starts_with(b"<!doctype html>"),
                "{method} {target} must not serve launch HTML"
            );
        }

        let response = call_apps(
            Method::GET,
            "/apps/__launch",
            &[("connection", "Upgrade"), ("upgrade", "websocket")],
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body: serde_json::Value =
            serde_json::from_slice(&response_body(response).await).expect("json error");
        assert_eq!(body["code"], "app_session_required");
    }

    #[tokio::test]
    async fn launch_static_rejects_disallowed_origin_and_allows_web_origin() {
        let response = call_apps(
            Method::GET,
            "/apps/__launch",
            &[("origin", "https://evil.example")],
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body: serde_json::Value =
            serde_json::from_slice(&response_body(response).await).expect("json error");
        assert_eq!(body["code"], "forbidden_app_origin");

        let response = call_apps(
            Method::GET,
            "/apps/__launch",
            &[("origin", "https://chat.example.com")],
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|value| value.to_str().ok()),
            Some("https://chat.example.com")
        );
    }

    #[tokio::test]
    async fn launch_exchange_and_real_apps_still_require_valid_auth() {
        let response = call_apps_with_body(
            Method::POST,
            "/apps/__launch/exchange",
            &[("content-type", "application/json")],
            Body::from(r#"{"ticket":"lt_invalid","parent_origin":"https://chat.example.com"}"#),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        let body: serde_json::Value =
            serde_json::from_slice(&response_body(response).await).expect("json error");
        assert_eq!(body["code"], "invalid_launch_ticket");

        let response = call_apps_with_body(
            Method::POST,
            "/apps/__launch/exchange",
            &[("content-type", "application/json")],
            Body::from(r#"{"ticket":"lt_invalid","parent_origin":"https://evil.example"}"#),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body: serde_json::Value =
            serde_json::from_slice(&response_body(response).await).expect("json error");
        assert_eq!(body["code"], "forbidden_launch_origin");

        for target in [
            "/apps/release/terminal/ui/index.html",
            "/apps/dev/7/demo/ui/index.html",
        ] {
            let response = call_apps(Method::GET, target, &[]).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "GET {target}");
            let body: serde_json::Value =
                serde_json::from_slice(&response_body(response).await).expect("json error");
            assert_eq!(body["code"], "app_session_required");
        }
    }

    fn headers_with_tasks_access(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-tasks-access", HeaderValue::from_str(value).unwrap());
        headers
    }

    #[test]
    fn app_request_headers_forward_tasks_access_only_on_exact_capability_routes() {
        let headers = headers_with_tasks_access("tasks-capability");
        for (method, target) in [
            ("GET", "/apps/release/tasks/tasks/board"),
            ("GET", "/apps/release/tasks/tasks/board?limit=50"),
            ("GET", "/apps/release/tasks/tasks/events"),
            ("GET", "/apps/release/tasks/tasks/events?since=1"),
            ("GET", "/apps/release/tasks/focus"),
            ("GET", "/apps/release/tasks/focus?after=4&wait=20000"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(
                forwarded
                    .iter()
                    .any(|(name, value)| name == "x-tasks-access" && value == "tasks-capability"),
                "{method} {target}"
            );
        }
        for (method, target) in [
            ("POST", "/apps/release/tasks/focus"),
            ("GET", "/apps/release/tasks/ui/ui/index.html"),
            ("GET", "/apps/release/other/tasks/board"),
            ("GET", "/apps/dev/7/tasks/tasks/board"),
            ("GET", "/apps/__launch"),
            ("POST", "/apps/__launch/exchange"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(
                !forwarded.iter().any(|(name, _)| name == "x-tasks-access"),
                "{method} {target}"
            );
        }
        // Header value bounds still come from the shared collection helper.
        let oversized = headers_with_tasks_access(&"a".repeat(16 * 1024 + 1));
        let forwarded =
            collect_app_request_headers(&oversized, "GET", "/apps/release/tasks/tasks/board");
        assert!(!forwarded.iter().any(|(name, _)| name == "x-tasks-access"));
    }

    fn headers_with_library_access(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-library-access", HeaderValue::from_str(value).unwrap());
        headers.insert(
            "x-tasks-access",
            HeaderValue::from_static("tasks-capability"),
        );
        headers
    }

    #[test]
    fn app_request_headers_forward_library_access_only_on_capability_routes() {
        let headers = headers_with_library_access("library-capability");
        for (method, target) in [
            ("GET", "/apps/release/library/library/documents"),
            ("POST", "/apps/release/library/library/search"),
            ("GET", "/apps/release/library/focus?after=4&wait=20000"),
            ("PUT", "/apps/release/library/library/schema"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(
                forwarded.iter().any(
                    |(name, value)| name == "x-library-access" && value == "library-capability"
                ),
                "{method} {target}"
            );
            assert!(
                !forwarded.iter().any(|(name, _)| name == "x-tasks-access"),
                "{method} {target}"
            );
        }
        for (method, target) in [
            ("GET", "/apps/release/library/ui/ui/index.html"),
            ("GET", "/apps/release/tasks/tasks/board"),
            ("POST", "/apps/release/library/focus"),
            ("GET", "/apps/dev/7/library/library/documents"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(
                !forwarded.iter().any(|(name, _)| name == "x-library-access"),
                "{method} {target}"
            );
        }
        let oversized = headers_with_library_access(&"a".repeat(16 * 1024 + 1));
        let forwarded = collect_app_request_headers(
            &oversized,
            "GET",
            "/apps/release/library/library/documents",
        );
        assert!(!forwarded.iter().any(|(name, _)| name == "x-library-access"));
    }

    #[test]
    fn app_request_headers_forward_future_capability_by_path_convention() {
        let mut headers = HeaderMap::new();
        headers.insert("x-notes-access", HeaderValue::from_static("notes-token"));
        headers.insert("x-pty-access", HeaderValue::from_static("pty-token"));
        let forwarded =
            collect_app_request_headers(&headers, "POST", "/apps/release/notes/notes/items");
        assert!(forwarded
            .iter()
            .any(|(name, value)| name == "x-notes-access" && value == "notes-token"));
        assert!(!forwarded.iter().any(|(name, _)| name == "x-pty-access"));
        let blocked =
            collect_app_request_headers(&headers, "GET", "/apps/release/notes/ui/index.html");
        assert!(!blocked.iter().any(|(name, _)| name == "x-notes-access"));
    }

    #[test]
    fn app_request_headers_forward_schedule_access_only_for_capability_routes() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-schedule-access",
            HeaderValue::from_static("schedule-token"),
        );
        headers.insert("x-tasks-access", HeaderValue::from_static("tasks-token"));
        for (method, target) in [
            ("GET", "/apps/release/schedule/schedule"),
            ("PATCH", "/apps/release/schedule/schedule/abc"),
            ("GET", "/apps/release/schedule/focus"),
            ("POST", "/apps/release/schedule/schedule/abc/run"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(forwarded
                .iter()
                .any(|(name, value)| name == "x-schedule-access" && value == "schedule-token"));
            assert!(!forwarded.iter().any(|(name, _)| name == "x-tasks-access"));
        }
        for (method, target) in [
            ("GET", "/apps/release/schedule/ui/index.html"),
            ("GET", "/apps/dev/7/schedule/schedule"),
            ("GET", "/apps/release/tasks/tasks/board"),
        ] {
            let forwarded = collect_app_request_headers(&headers, method, target);
            assert!(!forwarded
                .iter()
                .any(|(name, _)| name == "x-schedule-access"));
        }
    }
}
