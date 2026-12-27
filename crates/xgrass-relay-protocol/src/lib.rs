//! Shared wire protocol, routing policy and resource budgets for the Xgrass
//! native application-layer relay (`xgrass_relay_v1`).
//!
//! This crate is deliberately free of database, UI, server or host
//! dependencies so both ends of every wire boundary consume the same types and
//! route policy.

pub mod control;
pub mod data;
pub mod launch;
pub mod limits;
pub mod policy;

pub use control::{
    CloseCode, ControlMessage, ErrorCode, HelloCapabilities, RequestKind, CONTROL_MAX_BYTES,
};
pub use data::{DataMessage, HeaderPairs, WsFrame, WsFrameKind, RESPONSE_STATUS_MAX, STATUS_MIN};
pub use launch::{
    launch_apps_prefix, launch_asset_for_path, LaunchAsset, LAUNCH_CACHE_CONTROL,
    LAUNCH_CONTENT_TYPE_OPTIONS, LAUNCH_EXCHANGE_PATH, LAUNCH_HTML, LAUNCH_HTML_CONTENT_TYPE,
    LAUNCH_HTML_CSP, LAUNCH_JS, LAUNCH_PAGE_PATH, LAUNCH_SCRIPT_CONTENT_TYPE, LAUNCH_SCRIPT_PATH,
};
pub use limits::*;
pub use policy::{
    allows_browser_access_header, allows_host_access_header, allows_knowledge_access_header,
    allows_library_access_header, allows_tasks_access_header, classify_target,
    host_access_capability, is_allowed_api_request, is_allowed_app_request, parse_logo_query,
    path_allows_head, path_allows_options, validate_target, LogoQuery, RouteClass, TargetError,
    LOGO_QUERY_KEY_MAX_BYTES, LOGO_QUERY_REV_MAX_BYTES,
};

/// Advertised protocol identifier (control `hello`, sync `relay`, keys meta).
pub const PROTOCOL: &str = "xgrass_relay_v1";
/// WebSocket subprotocol negotiated on both control and data WSS upgrades.
pub const WS_SUBPROTOCOL: &str = "xgrass-relay.v1";
/// Control-plane WSS path (API origin).
pub const CONTROL_PATH: &str = "/v1/relay/control";
/// Data-plane WSS path (API origin), authenticated only by a one-time grant.
pub const DATA_PATH: &str = "/v1/relay/data";
/// Internal node header proofs set (overwritten) by the Caddy edge.
pub const HEADER_PROOF_SNI: &str = "x-xgrass-relay-sni";
pub const HEADER_PROOF_HOST: &str = "x-xgrass-relay-host";
/// Single node label extracted from the path prefix and set by the edge.
pub const HEADER_PROOF_LABEL: &str = "x-xgrass-relay-label";
/// Internal host-to-listener per-process random credential header.
pub const HEADER_INTERNAL_TOKEN: &str = "x-xgrass-relay-internal";
/// Short-lived visitor access ticket header for `/api/*` data-plane requests.
pub const HEADER_RELAY_ACCESS: &str = "x-xgrass-relay-access";

/// Request header carrying a visitor relay access ticket.
pub const RELAY_ACCESS_HEADER: &str = "x-xgrass-relay-access";

/// Valid single lowercase DNS label (the node label path segment).
pub fn node_label_valid(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    bytes.iter().all(|b| allowed(*b)) && bytes[0] != b'-' && bytes[bytes.len() - 1] != b'-'
}

/// Public node base URL: `https://{host}/n/{label}` (no trailing slash).
pub fn public_node_base(host: &str, label: &str) -> String {
    format!("https://{host}/n/{label}")
}

/// Browser-facing origin shared by all nodes: `https://{host}`.
pub fn public_browser_origin(host: &str) -> String {
    format!("https://{host}")
}

/// Parse a public node base URL, requiring exact host equality, HTTPS on the
/// default port, no userinfo/query/fragment and path `/n/<label>` (optional
/// trailing slash). Returns the node label.
pub fn parse_public_node_base(raw: &str, expected_host: &str) -> Option<String> {
    let expected = expected_host.trim().trim_matches('.').to_ascii_lowercase();
    if expected.is_empty() {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    if parsed.host_str()?.to_ascii_lowercase() != expected {
        return None;
    }
    let after_scheme = raw
        .trim()
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or("");
    let raw_path = after_scheme
        .find('/')
        .map(|index| &after_scheme[index..])
        .unwrap_or("");
    if raw_path.split('/').any(|segment| {
        segment == "."
            || segment == ".."
            || segment.eq_ignore_ascii_case("%2e")
            || segment.eq_ignore_ascii_case("%2e%2e")
    }) {
        return None;
    }
    let rest = parsed.path().strip_prefix("/n/")?;
    let label = rest.strip_suffix('/').unwrap_or(rest);
    if label.contains('/') || !node_label_valid(label) {
        return None;
    }
    Some(label.to_string())
}

#[cfg(test)]
mod fixture_tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn fixture_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v1/relay")
    }

    fn read(name: &str) -> String {
        fs::read_to_string(fixture_dir().join(name)).unwrap_or_else(|error| {
            panic!("missing fixture {name}: {error}");
        })
    }

    #[test]
    fn control_fixtures_decode_and_negative_cases_fail() {
        let hello: ControlMessage =
            serde_json::from_str(&read("control_hello_request.json")).unwrap();
        assert!(hello.validate().is_ok());
        let welcome: ControlMessage =
            serde_json::from_str(&read("control_welcome_response.json")).unwrap();
        assert!(welcome.validate().is_ok());
        let open: ControlMessage = serde_json::from_str(&read("control_open.json")).unwrap();
        assert!(open.validate().is_ok());
        let old: ControlMessage =
            serde_json::from_str(&read("control_negative_old_protocol.json")).unwrap();
        assert_eq!(old.validate().unwrap_err(), ErrorCode::UnsupportedProtocol);
        assert_eq!(
            ControlMessage::decode(&read("control_negative_unknown_type.json")).unwrap_err(),
            ErrorCode::UnsupportedProtocol
        );
    }

    #[test]
    fn data_fixtures_decode_and_management_paths_are_denied() {
        let head: DataMessage = serde_json::from_str(&read("data_request_head.json")).unwrap();
        assert!(head.validate().is_ok());
        match &head {
            DataMessage::RequestHead {
                method,
                path_and_query,
                ..
            } => assert!(is_allowed_api_request(method, path_and_query)),
            _ => panic!("expected request_head"),
        }
        let forbidden: DataMessage =
            serde_json::from_str(&read("data_negative_management_path.json")).unwrap();
        assert!(forbidden.validate().is_ok());
        match forbidden {
            DataMessage::RequestHead {
                method,
                path_and_query,
                ..
            } => assert!(!is_allowed_api_request(&method, &path_and_query)),
            _ => panic!("expected request_head"),
        }
        let response: DataMessage =
            serde_json::from_str(&read("data_response_head_duplicate_headers.json")).unwrap();
        assert!(response.validate().is_ok());
        match response {
            DataMessage::ResponseHead { headers, .. } => {
                assert_eq!(
                    headers
                        .iter()
                        .filter(|(name, _)| name == "set-cookie")
                        .count(),
                    2
                );
            }
            _ => panic!("expected response_head"),
        }
        let open: DataMessage = serde_json::from_str(&read("data_ws_open.json")).unwrap();
        assert!(open.validate().is_ok());
        let accept: DataMessage = serde_json::from_str(&read("data_ws_accept.json")).unwrap();
        assert!(accept.validate().is_ok());
    }

    #[test]
    fn access_and_admin_fixtures_are_valid_json_objects() {
        for name in [
            "access_session_create_request.json",
            "access_session_create_response.json",
            "access_session_renew_response.json",
            "admin_ban_create_request.json",
        ] {
            let value: serde_json::Value = serde_json::from_str(&read(name)).unwrap();
            assert!(value.is_object(), "{name}");
        }
        let create: serde_json::Value =
            serde_json::from_str(&read("access_session_create_response.json")).unwrap();
        assert!(create["access_token"].as_str().unwrap().starts_with("xra_"));
        assert!(create["endpoint"].as_str().unwrap().starts_with("https://"));
        let ban: serde_json::Value =
            serde_json::from_str(&read("admin_ban_create_request.json")).unwrap();
        assert_eq!(ban["subject_type"], "user");
        assert_eq!(ban["scope"], "remote");
    }
}

#[cfg(test)]
mod public_url_tests {
    use super::*;

    #[test]
    fn public_node_base_and_browser_origin_are_path_based() {
        assert_eq!(
            public_node_base("chat-nodes.example.com", "xgrass-abc"),
            "https://chat-nodes.example.com/n/xgrass-abc"
        );
        assert_eq!(
            public_browser_origin("chat-nodes.example.com"),
            "https://chat-nodes.example.com"
        );
    }

    #[test]
    fn parse_public_node_base_accepts_exact_host_and_label_path() {
        assert_eq!(
            parse_public_node_base(
                "https://chat-nodes.example.com/n/xgrass-abc",
                "chat-nodes.example.com"
            )
            .as_deref(),
            Some("xgrass-abc")
        );
        assert_eq!(
            parse_public_node_base(
                "https://chat-nodes.example.com/n/xgrass-abc/",
                "chat-nodes.example.com"
            )
            .as_deref(),
            Some("xgrass-abc")
        );
        assert_eq!(
            parse_public_node_base(
                "https://CHAT-NODES.example.com/n/a1",
                "chat-nodes.example.com"
            )
            .as_deref(),
            Some("a1")
        );
    }

    #[test]
    fn parse_public_node_base_rejects_legacy_and_malformed_urls() {
        for bad in [
            "https://xgrass-abc.chat-nodes.example.com",
            "https://nodes.example.com/n/xgrass-abc",
            "https://chat-nodes.example.com",
            "https://chat-nodes.example.com/",
            "https://chat-nodes.example.com/n/xgrass-abc/api",
            "https://chat-nodes.example.com/n/../x",
            "https://chat-nodes.example.com/n/x/../y",
            "https://chat-nodes.example.com/n/%2e%2e/y",
            "https://chat-nodes.example.com/n/xgrass-abc?x=1",
            "https://chat-nodes.example.com/n/xgrass-abc#frag",
            "http://chat-nodes.example.com/n/xgrass-abc",
            "https://chat-nodes.example.com:8443/n/xgrass-abc",
            "https://user:pass@chat-nodes.example.com/n/xgrass-abc",
            "https://chat-nodes.example.com.evil.com/n/xgrass-abc",
            "https://chat-nodes.example.com/n/a.b",
            "https://chat-nodes.example.com/n/-bad",
            "https://chat-nodes.example.com/n/Bad",
            "https://chat-nodes.example.com/n/",
            "not-a-url",
        ] {
            assert_eq!(
                parse_public_node_base(bad, "chat-nodes.example.com"),
                None,
                "{bad}"
            );
        }
    }
}
