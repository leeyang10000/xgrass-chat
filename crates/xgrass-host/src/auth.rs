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

    let Some(token) = bearer(request.headers()) else {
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
    };

    let credential = if state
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
            Err(_) => None,
        }
    };

    let Some(credential) = credential else {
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
    };

    let path = request.uri().path().to_string();
    let is_management = path.starts_with("/api/node/") || path == "/api/node";
    let allowed = if is_management {
        credential.can_manage()
    } else {
        matches!(credential, Credential::Api { .. })
    };
    if !allowed {
        let message = if is_management {
            "this credential cannot manage node keys"
        } else {
            "this credential cannot be used for chat or node data"
        };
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
}
