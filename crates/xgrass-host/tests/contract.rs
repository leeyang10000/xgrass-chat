//! Executable checks for the shared `contracts/v1` fixtures.

use std::path::PathBuf;

use base64::Engine as _;
use serde_json::Value;
use xgrass_host::keys::NodeKeyMeta;
use xgrass_host::state::PROTOCOL_VERSION;
use xgrass_host::{apps_proxy, ReadyInfo};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/v1")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read fixture {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse fixture {name}: {error}"))
}

#[test]
fn contract_ready_and_meta_fixtures_match_protocol_v1() {
    let ready: ReadyInfo = serde_json::from_value(fixture("ready.json")).unwrap();
    assert_eq!(ready.protocol_version, PROTOCOL_VERSION);
    assert!(ready.harness_id.starts_with("h_"));
    assert!(ready.token.starts_with("xg_"));
    assert!(matches!(ready.token_kind.as_str(), "api" | "bootstrap"));

    let meta = fixture("meta.json");
    assert_eq!(meta["protocol_version"], 1);
    assert!(meta["harness_id"].is_string());
    assert!(meta["capabilities"].is_object());
    for capability in [
        "apps",
        "apps_remote",
        "attachments",
        "events",
        "node_keys",
        "server_sync",
        "workspace",
    ] {
        assert!(
            meta["capabilities"][capability].is_boolean(),
            "missing capability {capability}"
        );
    }
    // Legacy fields keep their existing shape.
    assert!(meta["provider"].is_string());
    assert!(meta["skills"].is_array());
    assert!(meta["mcp"].is_object());
}

#[test]
fn contract_key_list_and_create_fixtures_parse() {
    let list = fixture("node_keys_list.json");
    assert!(list["revision"].as_i64().unwrap() >= 1);
    let keys: Vec<NodeKeyMeta> = serde_json::from_value(list["keys"].clone()).unwrap();
    assert_eq!(keys.len(), 2);
    assert!(keys[0].is_default);
    assert!(keys[1].revoked_at.is_some());
    // No token or digest leaks into metadata fixtures.
    assert!(list["keys"][0].get("token").is_none());
    assert!(list["keys"][0].get("token_digest").is_none());

    let request: Value = fixture("node_key_create_request.json");
    assert!(request["name"].is_string());
    let response = fixture("node_key_create_response.json");
    assert!(response["token"].as_str().unwrap().starts_with("xg_"));
    assert_eq!(response["token_once"], true);

    let patch = fixture("node_key_patch_request.json");
    assert!(patch["name"].is_string());
    let renamed = fixture("node_key_response.json");
    assert_eq!(renamed["key"]["name"], patch["name"]);
}

#[test]
fn contract_claim_and_sync_fixtures_parse() {
    let claim = fixture("claim_request.json");
    assert!(claim["api_key"].as_str().unwrap().starts_with("xg_"));
    let claimed = fixture("claim_response.json");
    let key = &claimed["key"];
    for field in [
        "id",
        "name",
        "harness_id",
        "token",
        "frp_endpoint",
        "last_seen",
        "local",
    ] {
        assert!(key.get(field).is_some(), "claim key missing {field}");
    }
    assert!(key["frp_endpoint"].is_null());
    assert!(key["last_seen"].as_str().unwrap().ends_with('Z'));

    let conflict = fixture("claim_conflict.json");
    assert_eq!(conflict["code"], "claim_conflict");
    assert!(conflict["message"].is_string());

    let sync = fixture("sync_request.json");
    assert_eq!(sync["protocol_version"], Value::Null);
    assert!(sync["revision"].is_i64());
    let keys = sync["keys"].as_array().unwrap();
    let active = keys.iter().find(|k| k["revoked_at"].is_null()).unwrap();
    assert!(active["token"].as_str().unwrap().starts_with("xg_"));
    let revoked = keys.iter().find(|k| !k["revoked_at"].is_null()).unwrap();
    assert!(
        revoked.get("token").is_none(),
        "revoked tombstones never carry a token"
    );
    let response = fixture("sync_response.json");
    assert!(response["accepted_revision"].is_i64());
    assert!(response["frp"].is_null());
}

#[test]
fn contract_errors_are_code_and_message() {
    for name in [
        "error_unauthorized.json",
        "error_forbidden.json",
        "claim_conflict.json",
    ] {
        let value = fixture(name);
        assert!(
            value["code"].as_str().is_some_and(|v| !v.is_empty()),
            "{name}"
        );
        assert!(
            value["message"].as_str().is_some_and(|v| !v.is_empty()),
            "{name}"
        );
        assert!(value.get("error").is_none(), "{name} uses new envelope");
    }
}

#[test]
fn contract_sse_chunks_reassemble_to_expected_events() {
    let sse = fixture("sse.json");
    let mut bytes = Vec::new();
    for chunk in sse["chunks"].as_array().unwrap() {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(chunk.as_str().unwrap())
            .unwrap();
        bytes.extend_from_slice(&decoded);
    }
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains(": heartbeat"));
    assert!(text.contains("\r\n"));
    let mut events = Vec::new();
    for frame in text.split("\r\n\r\n") {
        let mut data_lines = Vec::new();
        for line in frame.split("\r\n") {
            if let Some(rest) = line.strip_prefix("data:") {
                data_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
            }
        }
        if data_lines.is_empty() {
            continue;
        }
        let joined = data_lines.join("\n");
        events.push(serde_json::from_str::<Value>(&joined).unwrap());
    }
    assert_eq!(
        Value::Array(events),
        sse["expected_events"],
        "SSE chunks must reassemble across UTF-8 split points"
    );
}

#[test]
fn contract_app_open_fixture_uses_relative_controlled_url() {
    let request = fixture("app_open_request.json");
    assert!(request["key"].is_string());
    let open = fixture("app_open.json");
    let relative = open["url"].as_str().unwrap();
    assert!(relative.starts_with("/apps/"));
    assert!(!relative.contains("://"));
    assert_eq!(open["launch_url"], "/apps/__launch");
    assert!(open["launch_ticket"].as_str().unwrap().starts_with("lt_"));
    assert!(open["ticket_expires_at"].as_str().unwrap().ends_with('Z'));
    let app_key = open["app"]["key"].as_str().unwrap();
    assert_eq!(
        apps_proxy::app_path_prefix(app_key, relative).unwrap(),
        "/apps/release/demo"
    );
    // Legacy camelCase AppSummary fields stay camelCase.
    assert!(open["app"].get("uiType").is_some());
    assert!(open["app"].get("multiInstance").is_some());
}

#[test]
fn contract_mobile_notify_fixtures_match_host_serialization() {
    let request = fixture("harness_notify_request.json");
    let payload: xgrass_host::notify::NotifyPayload =
        serde_json::from_value(request.clone()).unwrap();
    assert_eq!(payload.kind, "chat_done");
    assert_eq!(serde_json::to_value(&payload).unwrap(), request);
    assert_eq!(payload.harness_id, "h_node_1");
    assert!(payload.event_id.starts_with("evt_"));

    // Every closed notify kind round-trips as an FCM data-only kind string.
    for kind in ["chat_done", "schedule_reminder", "approval_ask"] {
        let payload = xgrass_host::notify::NotifyPayload {
            kind: kind.into(),
            harness_id: "h_node_1".into(),
            event_id: "evt_1".into(),
        };
        let value = serde_json::to_value(&payload).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 3);
        assert_eq!(value["kind"], kind);
    }

    let response = fixture("harness_notify_response.json");
    assert_eq!(response["ok"], true);
    assert_eq!(response["accepted"], true);
    assert_eq!(response["duplicate"], false);
    let duplicate = fixture("harness_notify_duplicate_response.json");
    assert_eq!(duplicate["accepted"], false);
    assert_eq!(duplicate["duplicate"], true);
}
