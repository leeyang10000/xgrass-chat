//! Shared wire protocol, routing policy and resource budgets for the Xgrass
//! native application-layer relay (`xgrass_relay_v1`).
//!
//! This crate is deliberately free of database, UI, server or host
//! dependencies so both ends of every wire boundary consume the same types and
//! route policy.

pub mod control;
pub mod data;
pub mod limits;
pub mod policy;

pub use control::{
    CloseCode, ControlMessage, ErrorCode, HelloCapabilities, RequestKind, CONTROL_MAX_BYTES,
};
pub use data::{DataMessage, HeaderPairs, WsFrame, WsFrameKind, RESPONSE_STATUS_MAX, STATUS_MIN};
pub use limits::*;
pub use policy::{
    classify_target, is_allowed_api_request, is_allowed_app_request, path_allows_head,
    path_allows_options, validate_target, RouteClass, TargetError,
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
/// Internal host-to-listener per-process random credential header.
pub const HEADER_INTERNAL_TOKEN: &str = "x-xgrass-relay-internal";
/// Short-lived visitor access ticket header for `/api/*` data-plane requests.
pub const HEADER_RELAY_ACCESS: &str = "x-xgrass-relay-access";

/// Request header carrying a visitor relay access ticket.
pub const RELAY_ACCESS_HEADER: &str = "x-xgrass-relay-access";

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
