use axum::extract::{Request, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

use crate::keys::constant_time_eq;
use crate::state::{Credential, HostState};

pub fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({
            "code": code,
            "message": message,
        })),
    )
        .into_response()
}

fn bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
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

fn apply_cors(response: &mut Response, origin: Option<&str>) {
    if let Some(origin) = origin {
        if let Ok(value) = HeaderValue::from_str(origin) {
            let headers = response.headers_mut();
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
}

fn preflight_response(origin: &str) -> Response {
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(origin) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "authorization, content-type, accept, cache-control, last-event-id, x-csrf-token",
        ),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    response
}

/// Unified API guard: exact-origin CORS preflight, then Bearer authentication,
/// then a coarse permission check (business keys cannot manage node keys and
/// bootstrap/manage credentials cannot chat).
///
/// Direct listeners (loopback and LAN) stay open while only the protected
/// relay default key exists. Relay always requires a valid node API key.
pub async fn api_middleware(
    State(state): State<HostState>,
    request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);

    if let Some(origin_value) = origin.as_deref() {
        if !state.origin_allowed(origin_value) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "request origin is not allowed by this node",
            );
        }
    }

    let request_id = request_id(request.headers()).to_string();
    let path_tmpl = path_template(request.uri().path());

    let is_preflight = method == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if is_preflight {
        let Some(origin_value) = origin.as_deref() else {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "CORS preflight requires a configured Origin",
            );
        };
        if !state.origin_allowed(origin_value) {
            return json_error(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "request origin is not allowed by this node",
            );
        }
        return preflight_response(origin_value);
    }

    let path = request.uri().path().to_string();
    let is_management = path.starts_with("/api/node/") || path == "/api/node";
    let lan_open = match state.store.ordinary_key_exists() {
        Ok(exists) => !exists,
        Err(error) => {
            tracing::error!(
                request_id = %request_id,
                outcome = "lookup_failed",
                error = %error,
                path = %path_tmpl,
                "node key authentication lookup failed"
            );
            let mut response = json_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "auth_unavailable",
                "node authentication is temporarily unavailable",
            );
            apply_cors(&mut response, origin.as_deref());
            return response;
        }
    };

    let matched = if let Some(token) = bearer(request.headers()) {
        if state
            .bootstrap_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq(expected, &token))
        {
            Some(Credential::Bootstrap)
        } else if state
            .manage_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq(expected, &token))
        {
            Some(Credential::Manage)
        } else {
            match state.store.authenticate_api_token(&token) {
                Ok(Some((key_id, _default))) => {
                    state.store.touch_key(&key_id);
                    Some(Credential::Api { key_id })
                }
                Ok(None) => None,
                Err(error) => {
                    tracing::error!(
                        request_id = %request_id,
                        outcome = "lookup_failed",
                        error = %error,
                        path = %path_tmpl,
                        "node key authentication lookup failed"
                    );
                    let mut response = json_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "auth_unavailable",
                        "node authentication is temporarily unavailable",
                    );
                    apply_cors(&mut response, origin.as_deref());
                    return response;
                }
            }
        }
    } else {
        None
    };

    let credential = match matched {
        Some(credential) => credential,
        None if lan_open && !is_management && !state.require_bearer => Credential::Open,
        None => {
            tracing::info!(
                request_id = %request_id,
                outcome = if bearer(request.headers()).is_some() {
                    "unmatched_or_revoked"
                } else {
                    "missing_credential"
                },
                status = 401,
                path = %path_tmpl,
                "node auth"
            );
            let mut response = json_error(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or invalid node API key",
            );
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static("Bearer realm=\"xgrass-harness\""),
            );
            apply_cors(&mut response, origin.as_deref());
            return response;
        }
    };

    let allowed = if is_management {
        credential.can_manage()
    } else {
        matches!(credential, Credential::Api { .. } | Credential::Open)
    };
    if !allowed {
        let message = if is_management {
            "this credential cannot manage node keys"
        } else {
            "this credential cannot be used for chat or node data"
        };
        tracing::info!(
            request_id = %request_id,
            outcome = "forbidden",
            status = 403,
            path = %path_tmpl,
            "node auth"
        );
        let mut response = json_error(StatusCode::FORBIDDEN, "forbidden", message);
        apply_cors(&mut response, origin.as_deref());
        return response;
    }

    let mut request = request;
    request.extensions_mut().insert(credential);
    let mut response = next.run(request).await;
    apply_cors(&mut response, origin.as_deref());
    response
}

fn request_id(headers: &axum::http::HeaderMap) -> &str {
    headers
        .get("x-xgrass-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("-")
}

fn path_template(path: &str) -> String {
    let no_query = path.split('?').next().unwrap_or("/");
    let parts: Vec<&str> = no_query
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return "/".to_string();
    }
    let keep = if parts[0] != "api" {
        1
    } else if parts.len() <= 2 {
        parts.len()
    } else if parts[1] == "node" {
        parts.len().min(3)
    } else {
        2
    };
    let extra = parts.len() > keep;
    let mut out = String::from("/");
    out.push_str(&parts[..keep].join("/"));
    if extra {
        out.push_str("/*");
    }
    out
}

pub fn no_store_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("pragma"),
        HeaderValue::from_static("no-cache"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_allows_sse_cache_control_and_accept() {
        let response = preflight_response("http://127.0.0.1:1420");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let allow = response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        for name in [
            "authorization",
            "content-type",
            "accept",
            "cache-control",
            "last-event-id",
        ] {
            assert!(
                allow.contains(name),
                "missing CORS allow header {name}: {allow}"
            );
        }
    }

    #[test]
    fn preflight_allows_put_for_relay_toggle() {
        let response = preflight_response("http://tauri.localhost");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let methods = response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_METHODS)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_uppercase();
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
            assert!(
                methods.split(',').any(|item| item.trim() == method),
                "missing CORS allow method {method}: {methods}"
            );
        }
    }

    #[test]
    fn path_template_keeps_api_route_and_redacts_ids() {
        assert_eq!(path_template("/api/meta"), "/api/meta");
        assert_eq!(path_template("/api/history?beforeSeq=1"), "/api/history");
        assert_eq!(path_template("/api/node/keys/abc"), "/api/node/keys/*");
        assert_eq!(path_template("/api/files/secret"), "/api/files/*");
        assert_eq!(path_template("/"), "/");
    }
}
