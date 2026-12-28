//! End-to-end control-plane checks against the real server router.

mod support;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use support::{with_mysql_database, TestDatabase};
use tokio::process::Command;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue as WsHeaderValue;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use xgrass_relay_protocol::{
    ControlMessage, DataMessage, ErrorCode, HelloCapabilities, RequestKind, CONTROL_PATH,
    DATA_PATH, HEADER_PROOF_HOST, HEADER_PROOF_LABEL, HEADER_PROOF_SNI, PROTOCOL,
    RELAY_ACCESS_HEADER, WS_SUBPROTOCOL,
};
use xgrass_server::relay::RelayConfig;
use xgrass_server::store::ServerStore;
use xgrass_server::{start_server_with_store, RunningServer, ServerOptions};

fn relay_config(enabled: bool, pilots: &[&str]) -> RelayConfig {
    RelayConfig {
        enabled,
        pilot_nodes: pilots.iter().map(|id| id.to_string()).collect(),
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
        open_timeout_ms: 10_000,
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

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn body(response: reqwest::Response) -> Value {
    response.json::<Value>().await.unwrap_or(Value::Null)
}

fn write_ui(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><div id=\"spa-marker\">spa index</div>",
    )
    .unwrap();
}

async fn start_test_server(
    db: &TestDatabase,
    data_dir: &Path,
    ui_dir: Option<PathBuf>,
    relay: RelayConfig,
) -> RunningServer {
    let store = Arc::new(
        ServerStore::open_url(db.url(), data_dir)
            .await
            .expect("open isolated MySQL store"),
    );
    start_server_with_store(
        ServerOptions {
            port: Some(0),
            ui_dir,
            relay: Some(relay),
            ..Default::default()
        },
        store,
    )
    .await
    .expect("start test server")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_accounts_sync_claim_pat_frp_and_spa_separation() {
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let ui_dir = temp.path().join("ui-dist");
        write_ui(&ui_dir);
        let server = start_test_server(
            &db,
            &temp.path().join("server-data"),
            Some(ui_dir),
            // Empty pilot list allows every eligible owner-authorised node.
            relay_config(true, &[]),
        )
        .await;
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();

        // Anonymous health endpoint reports only liveness.
        let response = http.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("application/json")));
        assert_eq!(body(response).await, json!({"ok": true}));

        let response = http
            .get(format!("{base}/health"))
            .header("Origin", "https://chat.example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("https://chat.example.com")
        );
        assert_eq!(body(response).await, json!({"ok": true}));

        // SPA refresh works, unknown APIs stay JSON 404.
        let response = http
            .get(format!("{base}/some/spa/route"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.text().await.unwrap().contains("spa-marker"));
        for path in ["/v1/unknown", "/v1/keys/unknown/deep", "/api/anything"] {
            let response = http.get(format!("{base}{path}")).send().await.unwrap();
            assert_eq!(response.status(), 404, "{path}");
            assert!(response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.contains("application/json")));
            assert_eq!(body(response).await["code"], "not_found");
        }

        // Registration is invite-only: missing/invalid/exhausted codes fail.
        let bulk_invite = server
            .state
            .store
            .create_invite(None, 10, None, Some("bulk"))
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "nopin@example.com", "password": "password-one-123", "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invite_required");
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "nopin2@example.com", "password": "password-one-123", "invite_code": "XG-NOPE0000", "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invite_invalid");
        let one_shot = server
            .state
            .store
            .create_invite(None, 1, None, Some("one-shot"))
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "oneshot@example.com", "password": "password-one-123", "invite_code": one_shot.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "oneshot2@example.com", "password": "password-one-123", "invite_code": one_shot.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invite_exhausted");
        let invites = server.state.store.list_invites().await.unwrap();
        let listed = invites
            .iter()
            .find(|invite| invite.code == one_shot.code)
            .expect("one-shot invite listed");
        assert_eq!(listed.used_count, 1);
        let listed_bulk = invites
            .iter()
            .find(|invite| invite.code == bulk_invite.code)
            .expect("bulk invite listed");
        assert_eq!(listed_bulk.used_count, 0);

        // Registration validation, desktop bearer session.
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "not-an-email", "password": "password-one", "invite_code": bulk_invite.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "a@example.com", "password": "short", "invite_code": bulk_invite.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(
                &json!({"email": "a@example.com", "password": "password-one-123", "invite_code": bulk_invite.code, "client": "desktop"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let reg_a = body(response).await;
        let token_a = reg_a["token"].as_str().unwrap().to_string();
        assert!(token_a.starts_with("xs_"));
        let user_a = reg_a["user"]["id"].as_str().unwrap().to_string();
        assert_eq!(reg_a["user"]["role"], "user");
        // Duplicate registration conflicts.
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(
                &json!({"email": "A@example.com", "password": "password-one-123", "invite_code": bulk_invite.code, "client": "desktop"}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "email_taken");

        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(
                &json!({"email": "b@example.com", "password": "password-two-123", "invite_code": bulk_invite.code, "client": "desktop"}),
            )
            .send()
            .await
            .unwrap();
        let token_b = body(response).await["token"].as_str().unwrap().to_string();

        let response = http
            .get(format!("{base}/v1/auth/me"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let me = body(response).await;
        assert_eq!(me["user"]["email"], "a@example.com");
        assert_eq!(me["user"]["role"], "user");
        assert_eq!(me["session"]["kind"], "session");

        // Login rate limit on a separate account.
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "limit@example.com", "password": "password-three-123", "invite_code": bulk_invite.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        for attempt in 0..8 {
            let response = http
                .post(format!("{base}/v1/auth/login"))
                .json(&json!({"email": "limit@example.com", "password": "wrong-password", "client": "desktop"}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 401, "attempt {attempt}");
        }
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": "limit@example.com", "password": "wrong-password", "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 429);
        assert_eq!(body(response).await["code"], "rate_limited");

        // Web cookie session: HttpOnly/Secure/SameSite and CSRF write protection.
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": "a@example.com", "password": "password-one-123"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let cookies: Vec<String> = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|value| value.to_str().unwrap().to_string())
            .collect();
        let session_cookie = cookies
            .iter()
            .find(|c| c.starts_with("xg_session="))
            .expect("session cookie");
        assert!(session_cookie.contains("HttpOnly"));
        assert!(session_cookie.contains("Secure"));
        assert!(session_cookie.contains("SameSite=Lax"));
        assert!(!session_cookie.contains("Domain="));
        let csrf_cookie = cookies
            .iter()
            .find(|c| c.starts_with("xg_csrf="))
            .expect("csrf cookie");
        let csrf_value = csrf_cookie
            .split(';')
            .next()
            .unwrap()
            .trim_start_matches("xg_csrf=")
            .to_string();
        let session_pair = session_cookie.split(';').next().unwrap().to_string();
        let response = http
            .get(format!("{base}/v1/auth/me"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        // Cookie write without CSRF is rejected before the handler runs.
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .header("Cookie", &session_pair)
            .json(&json!({"api_key": "xg_unknown"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "csrf_required");
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", "wrong")
            .json(&json!({"api_key": "xg_unknown"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "csrf_invalid");
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf_value)
            .json(&json!({"api_key": "xg_unknown"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(body(response).await["code"], "key_not_found");

        // Enrollment: one-time, expiring, no overwrite by UUID.
        let (expired_code, _) = server
            .state
            .store
            .issue_enroll_code(-60)
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_node_1", "name": "Office PC", "enroll_code": expired_code}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let (code, _) = server
            .state
            .store
            .issue_enroll_code(120)
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_node_1", "name": "Office PC", "enroll_code": "xe_wrong"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_node_1", "name": "Office PC", "enroll_code": code}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("no-store")));
        let enrolled = body(response).await;
        let device_credential = enrolled["device_credential"].as_str().unwrap().to_string();
        assert!(device_credential.starts_with("xgd_"));
        // Reusing the code fails.
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_node_2", "name": "Other", "enroll_code": code}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        // Re-enrolling the same harness id needs a fresh code but is still rejected.
        let (code2, _) = server
            .state
            .store
            .issue_enroll_code(120)
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_node_1", "name": "Hijack", "enroll_code": code2}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "harness_already_enrolled");

        // Account login enrollment: desktop session only, PATs are rejected.
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&token_a)
            .json(&json!({"name": "Login CI", "scopes": ["keys:read"], "expires_in_days": 7}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let login_pat_token = body(response).await["token"].as_str().unwrap().to_string();
        let harness_login_url = format!("{base}/v1/harness/login");
        let response = http
            .post(&harness_login_url)
            .json(&json!({"harness_id": "h_login_http", "name": "Login HTTP"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(&harness_login_url)
            .bearer_auth(&login_pat_token)
            .json(&json!({"harness_id": "h_login_http", "name": "Login HTTP"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "insufficient_scope");
        let response = http
            .post(&harness_login_url)
            .bearer_auth(&token_a)
            .json(&json!({"harness_id": "h_login_http", "name": "Login HTTP"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("no-store")));
        let login_enrolled = body(response).await;
        assert_eq!(login_enrolled["harness_id"], "h_login_http");
        assert_eq!(login_enrolled["protocol_version"], 1);
        assert!(login_enrolled["device_credential"]
            .as_str()
            .unwrap()
            .starts_with("xgd_"));
        let response = http
            .post(&harness_login_url)
            .bearer_auth(&token_b)
            .json(&json!({"harness_id": "h_login_http", "name": "Login HTTP"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "harness_already_enrolled");

        // Sync: credential binding, revisions, idempotency, conflict, tombstones.
        let sync_url = format!("{base}/v1/harness/sync");
        let response = http
            .post(&sync_url)
            .bearer_auth("xgd_wrong")
            .json(&json!({"harness_id": "h_node_1", "name": "Office PC", "revision": 1, "keys": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({"harness_id": "h_other", "name": "Office PC", "revision": 1, "keys": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);

        let token_one = "xg_node_key_one_abcdefghijklmnop";
        let token_two = "xg_node_key_two_abcdefghijklmnop";
        let token_three = "xg_node_key_three_abcdefghijklmnop";
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 1,
                "keys": [
                    {"id": "key_1", "name": "Default", "token": token_one, "revoked_at": null},
                    {"id": "key_2", "name": "Old", "token": token_two, "revoked_at": null}
                ],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let synced = body(response).await;
        assert_eq!(synced["accepted_revision"], 1);
        // Enroll-code legacy node has no owner account: relay stays disabled
        // without allocating any public origin.
        assert_eq!(synced["relay"]["status"], "disabled");
        assert!(synced["relay"]["public_origin"].is_null());
        assert!(synced.get("frp").is_none());
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 1,
                "keys": [
                    {"id": "key_1", "name": "Default", "token": token_one, "revoked_at": null},
                    {"id": "key_2", "name": "Old", "token": token_two, "revoked_at": null}
                ]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 1,
                "keys": [
                    {"id": "key_1", "name": "Changed", "token": token_one, "revoked_at": null}
                ]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "revision_conflict");

        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 2,
                "keys": [
                    {"id": "key_1", "name": "Default", "token": token_one, "revoked_at": null},
                    {"id": "key_2", "name": "Old", "revoked_at": "2026-01-01T00:00:00Z"},
                    {"id": "key_3", "name": "Laptop", "token": token_three, "revoked_at": null}
                ],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["accepted_revision"], 2);

        // Claim: A succeeds; B conflicts without learning the owner; A repeats idempotently.
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_a)
            .json(&json!({"api_key": token_one}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("no-store")));
        let claimed = body(response).await;
        assert_eq!(claimed["key"]["token"], token_one);
        assert_eq!(claimed["key"]["harness_id"], "h_node_1");
        assert_eq!(claimed["key"]["local"], false);
        assert!(claimed["key"]["frp_endpoint"].is_null());
        assert!(claimed["key"]["frp_status"].is_null() || claimed["key"]["frp_status"] == "disabled");
        assert_eq!(claimed["key"]["relay_status"], "disabled");
        assert!(claimed["key"]["relay_endpoint"].is_null());
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_b)
            .json(&json!({"api_key": token_one}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        let conflict_text = response.text().await.unwrap();
        assert!(!conflict_text.contains("a@example.com"));
        assert_eq!(
            serde_json::from_str::<Value>(&conflict_text).unwrap()["code"],
            "claim_conflict"
        );
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_a)
            .json(&json!({"api_key": token_one}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        // Revoked key cannot be claimed.
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_a)
            .json(&json!({"api_key": token_two}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);

        // Claim A's second key too, then list keys for A/B.
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_a)
            .json(&json!({"api_key": token_three}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("no-store")));
        let keys_a = body(response).await;
        assert_eq!(keys_a["keys"].as_array().unwrap().len(), 2);
        let listed_one = keys_a["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["id"] == "key_1")
            .unwrap()
            .clone();
        assert_eq!(listed_one["token"], token_one);
        assert!(listed_one["frp_endpoint"].is_null());
        assert_eq!(listed_one["relay_status"], "disabled");
        assert!(listed_one["relay_endpoint"].is_null());
        assert!(listed_one["last_seen"].is_string());
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&token_b)
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["keys"].as_array().unwrap().len(), 0);

        // PAT: read keys only, raw value returned once, revocable.
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&token_a)
            .json(&json!({"name": "CI", "scopes": ["keys:read"], "expires_in_days": 7}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let created_pat = body(response).await;
        let pat_token = created_pat["token"].as_str().unwrap().to_string();
        let pat_id = created_pat["token_meta"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(pat_token.starts_with("xp_"));
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&token_a)
            .json(&json!({"name": "Bad", "scopes": ["admin"]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let response = http
            .get(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        let pats = body(response).await;
        let pat_text = pats.to_string();
        assert!(pat_text.contains("CI"));
        assert!(!pat_text.contains(&pat_token), "list never returns raw PAT");
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&pat_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["keys"].as_array().unwrap().len(), 2);
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&pat_token)
            .json(&json!({"api_key": token_one}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "insufficient_scope");
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&pat_token)
            .json(&json!({"name": "nested"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        // B cannot revoke A's PAT.
        let response = http
            .delete(format!("{base}/v1/auth/tokens/{pat_id}"))
            .bearer_auth(&token_b)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&pat_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .delete(format!("{base}/v1/auth/tokens/{pat_id}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&pat_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);

        // Deleting the last key still syncs; tombstones cannot revive; old revisions fail.
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 3,
                "keys": [],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["accepted_revision"], 3);
        let response = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["keys"].as_array().unwrap().len(), 0);
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": "h_node_1",
                "name": "Office PC",
                "revision": 4,
                "keys": [{"id": "key_1", "name": "Default", "token": token_one, "revoked_at": null}]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "tombstone_revive");
        let response = http
            .post(&sync_url)
            .bearer_auth(&device_credential)
            .json(&json!({"harness_id": "h_node_1", "name": "Office PC", "revision": 2, "keys": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "stale_revision");

        // Native relay authorization uses the owner-bound login harness.
        let login_harness_id = login_enrolled["harness_id"].as_str().unwrap().to_string();
        let login_device_credential = login_enrolled["device_credential"]
            .as_str()
            .unwrap()
            .to_string();
        let login_sync = http
            .post(&sync_url)
            .bearer_auth(&login_device_credential)
            .json(&json!({
                "harness_id": login_harness_id,
                "name": "Login HTTP",
                "revision": 1,
                "keys": [],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(login_sync.status(), 200);
        let login_sync_body = body(login_sync).await;
        assert_eq!(login_sync_body["relay"]["protocol"], "xgrass_relay_v1");
        assert_eq!(login_sync_body["relay"]["status"], "offline");
        let origin = login_sync_body["relay"]["public_origin"]
            .as_str()
            .unwrap()
            .to_string();
        let node_prefix = "https://nodes.example.com/n/";
        let label = origin
            .strip_prefix(node_prefix)
            .expect("relay public_origin must be a path-based node base");
        assert!(label.starts_with("xgrass-"));
        assert!(!label.contains('.') && !label.contains('/'));
        // Caddy ask approves only the exact shared node host.
        let response = http
            .get(format!("{base}/internal/caddy/ask?domain=nodes.example.com"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .get(format!(
                "{base}/internal/caddy/ask?domain={label}.nodes.example.com"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        let response = http
            .get(format!("{base}/internal/caddy/ask?domain=evil.nodes.example.com"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);

        // Private ingress trusts only the exact node host + edge-set label.
        let ingress = format!(
            "http://127.0.0.1:{}",
            server.ingress_port.expect("ingress listener")
        );
        let ingress_request = |host: &str, label: Option<&str>| {
            let mut builder = http
                .get(format!("{ingress}/api/meta"))
                .header("host", host)
                .header("x-xgrass-relay-host", host)
                .header("x-xgrass-relay-sni", host)
                .header("origin", "https://chat.example.com");
            if let Some(label) = label {
                builder = builder.header("x-xgrass-relay-label", label);
            }
            builder.send()
        };
        // Missing label -> 404, with error CORS for the trusted Web origin.
        let response = ingress_request("nodes.example.com", None).await.unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("https://chat.example.com")
        );
        // Unknown/mismatched label -> 404.
        let response = ingress_request("nodes.example.com", Some("xgrass-unknown"))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        // Legacy subdomain host is rejected even with a valid label.
        let response = ingress_request(&format!("{label}.nodes.example.com"), Some(label))
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        // Valid node host + label, but no live harness session -> 503 with CORS.
        let response = ingress_request("nodes.example.com", Some(label))
            .await
            .unwrap();
        assert_eq!(response.status(), 503);
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("https://chat.example.com")
        );
        assert_eq!(body(response).await["code"], "offline");

        // Non-owner cannot revoke/re-approve.
        let response = http
            .put(format!("{base}/v1/harnesses/{login_harness_id}/relay-policy"))
            .bearer_auth(&token_b)
            .json(&json!({"action": "revoke", "expected_epoch": 1}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        // Owner revocation takes effect immediately; device sync cannot clear it.
        let response = http
            .put(format!("{base}/v1/harnesses/{login_harness_id}/relay-policy"))
            .bearer_auth(&token_a)
            .json(&json!({"action": "revoke", "expected_epoch": 1}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["relay"]["status"], "revoked");
        let response = http
            .get(format!(
                "{base}/internal/caddy/ask?domain={label}.nodes.example.com"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        let resync = http
            .post(&sync_url)
            .bearer_auth(&login_device_credential)
            .json(&json!({
                "harness_id": login_harness_id,
                "name": "Login HTTP",
                "revision": 1,
                "keys": [],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resync.status(), 200);
        let resync_body = body(resync).await;
        assert_eq!(resync_body["relay"]["status"], "revoked");
        assert_eq!(resync_body["relay"]["policy_epoch"], 2);
        // Explicit device toggle is idempotent and epoch-checked.
        let response = http
            .put(format!("{base}/v1/harness/relay"))
            .bearer_auth(&login_device_credential)
            .json(&json!({"enabled": true, "expected_epoch": 2}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .put(format!("{base}/v1/harness/relay"))
            .bearer_auth(&login_device_credential)
            .json(&json!({"enabled": true, "expected_epoch": 99}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        // Owner re-approval clears only owner revocation.
        let response = http
            .put(format!("{base}/v1/harnesses/{login_harness_id}/relay-policy"))
            .bearer_auth(&token_a)
            .json(&json!({"action": "approve", "expected_epoch": 2}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["relay"]["status"], "offline");
        // Old FRP plugin/edge endpoints are gone.
        let response = http
            .post(format!("{base}/internal/frp-plugin"))
            .json(&json!({"op": "Login", "content": {}}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404);
        let response = http
            .get(format!("{base}/v1/harness/frp/refresh"))
            .send()
            .await
            .unwrap();
        assert_ne!(response.status(), 200);
        // Logout revokes the session.
        let response = http
            .post(format!("{base}/v1/auth/logout"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .get(format!("{base}/v1/auth/me"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let _ = user_a;

        server.stop().await;
    })
    .await;
}

async fn relay_overlay_status_for(pilots: Vec<String>, expect_allowed: bool) {
    with_mysql_database(move |db| async move {
        let temp = tempfile::tempdir().unwrap();
        let mut relay = relay_config(true, &[]);
        relay.pilot_nodes = pilots;
        let server = start_test_server(&db, &temp.path().join("server-data"), None, relay).await;
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();

        let invite = server
            .state
            .store
            .create_invite(None, 1, None, Some("relay-overlay"))
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({
                "email": "relay@example.com",
                "password": "password-one-123",
                "invite_code": invite.code,
                "client": "desktop"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let registered = body(response).await;
        let token = registered["token"].as_str().unwrap().to_string();

        let harness_id = "h_relay_bound";
        let response = http
            .post(format!("{base}/v1/harness/login"))
            .bearer_auth(&token)
            .json(&json!({"harness_id": harness_id, "name": "Bound Node"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let login = body(response).await;
        let device_credential = login["device_credential"].as_str().unwrap().to_string();

        let node_key = "xg_relay_overlay_test_abcdefghijklmnop";
        let sync = http
            .post(format!("{base}/v1/harness/sync"))
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": harness_id,
                "name": "Bound Node",
                "revision": 1,
                "keys": [
                    {"id": "key_relay", "name": "Default", "token": node_key, "revoked_at": null}
                ],
                "relay": {"protocol": "xgrass_relay_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(sync.status(), 200);
        let sync_body = body(sync).await;
        if expect_allowed {
            assert_eq!(sync_body["relay"]["status"], "offline");
            let origin = sync_body["relay"]["public_origin"].as_str().unwrap();
            let label = origin
                .strip_prefix("https://nodes.example.com/n/")
                .expect("relay public_origin must be a path-based node base");
            assert!(label.starts_with("xgrass-"));
            assert!(!label.contains('.') && !label.contains('/'));
        } else {
            assert_eq!(sync_body["relay"]["status"], "disabled");
            assert_eq!(sync_body["relay"]["reason_code"], "remote_denied");
        }

        let claim = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token)
            .json(&json!({"api_key": node_key}))
            .send()
            .await
            .unwrap();
        assert_eq!(claim.status(), 200);

        let listed = http
            .get(format!("{base}/v1/keys"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(listed.status(), 200);
        let payload = body(listed).await;
        let key = payload["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "key_relay")
            .unwrap()
            .clone();
        if expect_allowed {
            let status = key["relay_status"].as_str().unwrap();
            assert_ne!(status, "disabled");
            assert!(
                matches!(status, "offline" | "connecting" | "ready"),
                "{status}"
            );
            if status == "ready" {
                let endpoint = key["relay_endpoint"].as_str().expect("ready key endpoint");
                let label = endpoint
                    .strip_prefix("https://nodes.example.com/n/")
                    .expect("relay endpoint must be a path-based node base");
                assert!(label.starts_with("xgrass-"));
                assert!(!label.contains('.') && !label.contains('/'));
            } else {
                assert!(key["relay_endpoint"].is_null());
            }
        } else {
            assert_eq!(key["relay_status"], "disabled");
            assert!(key["relay_endpoint"].is_null());
        }

        server.stop().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_relay_empty_pilot_allows_eligible_keys_while_allowlist_omission_disables() {
    relay_overlay_status_for(Vec::new(), true).await;
    relay_overlay_status_for(vec!["h_someone_else".to_string()], false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_admin_api_invites_stats_users_and_disable() {
    use xgrass_server::auth::hash_password;
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let server = start_test_server(
            &db,
            &temp.path().join("server-data"),
            None,
            relay_config(false, &[]),
        )
        .await;
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();

        let admin_hash = hash_password("admin-password-123").unwrap();
        let admin = server
            .state
            .store
            .create_user_with_role("admin@example.com", &admin_hash, "admin")
            .await
            .unwrap();
        assert_eq!(admin.role, "admin");

        // Admin web login issues the cookie session + CSRF token.
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": "admin@example.com", "password": "admin-password-123"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let cookies: Vec<String> = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|value| value.to_str().unwrap().to_string())
            .collect();
        let session_cookie = cookies
            .iter()
            .find(|c| c.starts_with("xg_session="))
            .expect("admin session cookie");
        let session_pair = session_cookie.split(';').next().unwrap().to_string();
        let csrf_cookie = cookies
            .iter()
            .find(|c| c.starts_with("xg_csrf="))
            .expect("admin csrf cookie");
        let csrf = csrf_cookie
            .split(';')
            .next()
            .unwrap()
            .trim_start_matches("xg_csrf=")
            .to_string();
        let login_body = body(response).await;
        assert_eq!(login_body["user"]["role"], "admin");
        assert_eq!(login_body["csrf_token"], csrf);

        // Unauthenticated and non-admin callers are refused.
        let response = http
            .get(format!("{base}/v1/admin/stats"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "admin_required");
        let response = http
            .get(format!("{base}/v1/admin/stats"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let stats_before = body(response).await;
        assert_eq!(stats_before["users_total"], 1);
        assert_eq!(stats_before["users_disabled"], 0);
        assert_eq!(stats_before["invites_issued"], 0);

        // Create a 2-use invite; CSRF is required for admin writes.
        let response = http
            .post(format!("{base}/v1/admin/invites"))
            .header("Cookie", &session_pair)
            .json(&json!({"max_uses": 2, "note": "friends"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "csrf_required");
        let response = http
            .post(format!("{base}/v1/admin/invites"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf)
            .json(&json!({"max_uses": 2, "note": "friends", "expires_at": "2099-01-01T00:00:00Z"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let created = body(response).await;
        let invite = created["invite"].clone();
        let invite_id = invite["id"].as_str().unwrap().to_string();
        let invite_code = invite["code"].as_str().unwrap().to_string();
        assert!(invite_code.starts_with("XG-"));
        assert_eq!(invite["max_uses"], 2);
        assert_eq!(invite["used_count"], 0);
        assert_eq!(invite["expires_at"], "2099-01-01T00:00:00Z");

        let response = http
            .get(format!("{base}/v1/admin/invites"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let list = body(response).await;
        assert_eq!(list["invites"].as_array().unwrap().len(), 1);
        assert_eq!(list["invites"][0]["code"], invite_code);

        // Register normal users with the invite; uses increment.
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "member@example.com", "password": "member-pass-123", "invite_code": invite_code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let member = body(response).await;
        let member_token = member["token"].as_str().unwrap().to_string();
        let member_id = member["user"]["id"].as_str().unwrap().to_string();
        let response = http
            .get(format!("{base}/v1/admin/invites"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["invites"][0]["used_count"], 1);

        // Normal users and PATs cannot reach admin APIs.
        let response = http
            .get(format!("{base}/v1/admin/stats"))
            .bearer_auth(&member_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "admin_required");
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&member_token)
            .json(&json!({"name": "admin attempt", "scopes": ["keys:read"]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let pat_token = body(response).await["token"].as_str().unwrap().to_string();
        let response = http
            .get(format!("{base}/v1/admin/stats"))
            .bearer_auth(&pat_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);

        // Stats reflect the new user and invite.
        let response = http
            .get(format!("{base}/v1/admin/stats"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        let stats = body(response).await;
        assert_eq!(stats["users_total"], 2);
        assert_eq!(stats["users_7d"], 2);
        assert_eq!(stats["invites_issued"], 1);
        assert_eq!(stats["invites_used"], 1);
        assert_eq!(stats["invites_remaining"], 1);
        assert_eq!(stats["sessions_active"], 2);

        // Users listing + search shows the invite used.
        let response = http
            .get(format!("{base}/v1/admin/users?search=member&page=1&page_size=20"))
            .header("Cookie", &session_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let users = body(response).await;
        assert_eq!(users["total"], 1);
        assert_eq!(users["users"][0]["email"], "member@example.com");
        assert_eq!(users["users"][0]["role"], "user");
        assert_eq!(users["users"][0]["invite_code"], invite_code);
        assert!(users["users"][0]["disabled_at"].is_null());

        // Disable revokes sessions and blocks login.
        let response = http
            .patch(format!("{base}/v1/admin/users/{member_id}"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf)
            .json(&json!({"disabled": true}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(body(response).await["user"]["disabled_at"].is_string());
        let response = http
            .get(format!("{base}/v1/auth/me"))
            .bearer_auth(&member_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": "member@example.com", "password": "member-pass-123"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "account_disabled");

        // Enable + promote to admin.
        let response = http
            .patch(format!("{base}/v1/admin/users/{member_id}"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf)
            .json(&json!({"disabled": false, "role": "admin"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let updated = body(response).await;
        assert_eq!(updated["user"]["role"], "admin");
        assert!(updated["user"]["disabled_at"].is_null());
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": "member@example.com", "password": "member-pass-123"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        // Self-disable/demote is rejected.
        let response = http
            .patch(format!("{base}/v1/admin/users/{}", admin.id))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf)
            .json(&json!({"disabled": true}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "cannot_modify_self");

        // Revoking an invite blocks future registrations.
        let response = http
            .delete(format!("{base}/v1/admin/invites/{invite_id}"))
            .header("Cookie", &session_pair)
            .header("X-CSRF-Token", &csrf)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "later@example.com", "password": "later-pass-123", "invite_code": invite_code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invite_revoked");

        server.stop().await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_admin_host_serves_admin_spa_and_chat_host_keeps_ui() {
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let ui_dir = temp.path().join("ui-dist");
        let admin_dir = temp.path().join("admin-dist");
        write_ui(&ui_dir);
        std::fs::create_dir_all(&admin_dir).unwrap();
        std::fs::write(
            admin_dir.join("index.html"),
            "<!doctype html><div id=\"admin-marker\">admin spa</div>",
        )
        .unwrap();
        let store = Arc::new(
            ServerStore::open_url(db.url(), &temp.path().join("server-data"))
                .await
                .expect("open isolated MySQL store"),
        );
        let server = start_server_with_store(
            ServerOptions {
                port: Some(0),
                ui_dir: Some(ui_dir),
                admin_dir: Some(admin_dir),
                admin_hosts: Some(vec!["chat-admin.example.com".into()]),
                ..Default::default()
            },
            store,
        )
        .await
        .expect("start server");
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();
        let response = http
            .get(format!("{base}/some/route"))
            .header("Host", "chat-admin.example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.text().await.unwrap().contains("admin-marker"));
        let response = http
            .get(format!("{base}/some/route"))
            .header("Host", "chat.example.com")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.text().await.unwrap().contains("spa-marker"));
        server.stop().await;
    })
    .await;
}

#[cfg(test)]
mod mysql_router_tests {
    use super::*;
    use xgrass_server::api::build_router;
    use xgrass_server::auth::ServerState;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_health_unknown_api_and_auth_work_without_ui() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = Arc::new(
                ServerStore::open_url(db.url(), &temp.path().join("data"))
                    .await
                    .unwrap(),
            );
            let state = ServerState::new(store, None);
            let router = build_router(state);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let _ = axum::serve(listener, router).await;
            });
            let http = reqwest::Client::builder().no_proxy().build().unwrap();
            let base = format!("http://{addr}");

            let response = http.get(format!("{base}/health")).send().await.unwrap();
            assert_eq!(response.status(), 200);
            let body: Value = response.json().await.unwrap();
            assert_eq!(body, json!({"ok": true}));

            let response = http
                .get(format!("{base}/health"))
                .header("Origin", "https://chat.example.com")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|value| value.to_str().ok()),
                Some("https://chat.example.com")
            );
            let cors_body: Value = response.json().await.unwrap();
            assert_eq!(cors_body, json!({"ok": true}));

            let response = http.get(format!("{base}/v1/unknown")).send().await.unwrap();
            assert_eq!(response.status(), 404);
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["code"], "not_found");

            let response = http
                .get(format!("{base}/some/spa/route"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 404);
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["code"], "ui_not_found");

            let response = http.get(format!("{base}/v1/auth/me")).send().await.unwrap();
            assert_eq!(response.status(), 401);

            server.abort();
            let _ = server.await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_cors_allows_tauri_and_same_origin_but_rejects_unknown_origins() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let server = start_test_server(
                &db,
                &temp.path().join("server-data"),
                None,
                relay_config(false, &[]),
            )
            .await;
            let base = format!("http://127.0.0.1:{}", server.port);
            let http = client();
            let response = http
                .request(reqwest::Method::OPTIONS, format!("{base}/v1/auth/login"))
                .header("Origin", "http://tauri.localhost")
                .header("Access-Control-Request-Method", "POST")
                .header("Access-Control-Request-Headers", "content-type")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 204);
            assert_eq!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|value| value.to_str().ok()),
                Some("http://tauri.localhost")
            );
            let response = http
                .post(format!("{base}/v1/auth/login"))
                .header("Origin", "http://tauri.localhost")
                .json(&json!({"email": "nobody@example.com", "password": "password-123", "client": "desktop"}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 401);
            assert_eq!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|value| value.to_str().ok()),
                Some("http://tauri.localhost")
            );
            let response = http
                .post(format!("{base}/v1/auth/login"))
                .header("Origin", "https://evil.example")
                .json(&json!({"email": "nobody@example.com", "password": "password-123"}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 403);
            assert_eq!(body(response).await["code"], "forbidden_origin");
            // Same-origin browser requests (Origin matches Host) are accepted.
            let response = http
                .get(format!("{base}/v1/auth/me"))
                .header("Origin", &base)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 401);
            assert_eq!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|value| value.to_str().ok()),
                Some(base.as_str())
            );
            server.stop().await;
        })
        .await;
    }
}

#[test]
fn contract_fixtures_match_server_wire_shapes() {
    use xgrass_server::store::SyncKeyInput;
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v1");
    let load = |name: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(base.join(name)).unwrap()).unwrap()
    };
    let keys: Vec<SyncKeyInput> =
        serde_json::from_value(load("sync_request.json")["keys"].clone()).unwrap();
    assert_eq!(keys.len(), 2);
    assert!(keys[0].token.is_some());
    assert!(keys[1].revoked_at.is_some());
    let claim: xgrass_server::store::ClaimedKey =
        serde_json::from_value(load("claim_response.json")["key"].clone()).unwrap();
    assert!(claim.token.starts_with("xg_"));
    assert!(claim.added_at.is_some());
    assert!(claim.frp_endpoint.is_none());
    assert!(claim.relay_status.is_some());
    assert!(claim.relay_endpoint.is_none());
    assert!(!claim.local);
    let conflict = load("claim_conflict.json");
    assert_eq!(conflict["code"], "claim_conflict");
    assert!(conflict["message"].is_string());
    let ready = load("ready.json");
    assert_eq!(ready["protocol_version"], 1);
    use xgrass_relay_protocol::{ControlMessage, DataMessage};
    let hello = load("relay/control_hello_request.json");
    let parsed_hello: ControlMessage = serde_json::from_value(hello.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&parsed_hello.encode().unwrap()).unwrap(),
        hello
    );
    let welcome = load("relay/control_welcome_response.json");
    let parsed_welcome: ControlMessage = serde_json::from_value(welcome).unwrap();
    assert!(parsed_welcome.validate().is_ok());
    let open = load("relay/control_open.json");
    let parsed_open: ControlMessage = serde_json::from_value(open.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&parsed_open.encode().unwrap()).unwrap(),
        open
    );
    let old_protocol = load("relay/control_negative_old_protocol.json");
    let old_rejected = match serde_json::from_value::<ControlMessage>(old_protocol) {
        Ok(message) => message.encode().is_err(),
        Err(_) => true,
    };
    assert!(old_rejected);
    assert!(serde_json::from_value::<ControlMessage>(load(
        "relay/control_negative_unknown_type.json"
    ))
    .is_err());
    let request_head = load("relay/data_request_head.json");
    let parsed_head: DataMessage = serde_json::from_value(request_head.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&parsed_head.encode().unwrap()).unwrap(),
        request_head
    );
    let response_head = load("relay/data_response_head_duplicate_headers.json");
    let parsed_response: DataMessage = serde_json::from_value(response_head).unwrap();
    match parsed_response {
        DataMessage::ResponseHead { headers, .. } => {
            assert_eq!(
                headers
                    .iter()
                    .filter(|(name, _)| name == "set-cookie")
                    .count(),
                2
            );
        }
        _ => panic!("expected response head"),
    }
    let management = load("relay/data_negative_management_path.json");
    let management_message: DataMessage = serde_json::from_value(management).unwrap();
    match management_message {
        DataMessage::RequestHead {
            method,
            path_and_query,
            ..
        } => {
            assert!(!xgrass_relay_protocol::is_allowed_api_request(
                &method,
                &path_and_query
            ));
        }
        _ => panic!("expected request head"),
    }
    for name in ["relay/data_ws_open.json", "relay/data_ws_accept.json"] {
        let message: DataMessage = serde_json::from_value(load(name)).unwrap();
        assert!(message.validate().is_ok(), "{name}");
    }

    // Mobile devices + harness notify contract fixtures.
    use xgrass_server::api::{
        validate_device_request, validate_notify_request, DeviceDeleteResponse, DeviceListResponse,
        DeviceRegisterRequest, DeviceResponse, NotifyRequest, NotifyResponse,
    };
    use xgrass_server::push::NotifyKind;
    let register: DeviceRegisterRequest =
        serde_json::from_value(load("devices_register_request.json")).unwrap();
    validate_device_request(&register).unwrap();
    assert_eq!(register.platform, "android");
    assert_eq!(register.push_provider, "fcm");
    assert!(register.push_token.is_some());
    let register_response_value = load("devices_register_response.json");
    let register_response: DeviceResponse =
        serde_json::from_value(register_response_value.clone()).unwrap();
    assert_eq!(register_response.device.platform, "android");
    assert_eq!(register_response.device.push_provider, "fcm");
    assert_eq!(
        serde_json::to_value(&register_response).unwrap(),
        register_response_value
    );
    let ios_register: DeviceRegisterRequest =
        serde_json::from_value(load("devices_register_ios_request.json")).unwrap();
    validate_device_request(&ios_register).unwrap();
    assert_eq!(ios_register.platform, "ios");
    assert_eq!(ios_register.push_provider, "fcm");
    assert!(ios_register.push_token.is_some());
    let ios_response_value = load("devices_register_ios_response.json");
    let ios_response: DeviceResponse = serde_json::from_value(ios_response_value.clone()).unwrap();
    assert_eq!(ios_response.device.platform, "ios");
    assert_eq!(
        serde_json::to_value(&ios_response).unwrap(),
        ios_response_value
    );
    let list_value = load("devices_list_response.json");
    let list: DeviceListResponse = serde_json::from_value(list_value.clone()).unwrap();
    assert_eq!(list.devices.len(), 2);
    assert!(list.devices.iter().any(|d| d.push_provider == "none"));
    assert_eq!(serde_json::to_value(&list).unwrap(), list_value);
    let list_text = list_value.to_string();
    assert!(!list_text.contains("push_token"));
    assert!(!list_text.contains("token_ciphertext"));
    let delete: DeviceDeleteResponse =
        serde_json::from_value(load("devices_delete_response.json")).unwrap();
    assert!(delete.ok && delete.deleted);
    use xgrass_server::api::DeviceNotificationsResponse;
    use xgrass_server::store::NotificationPrefs;
    let prefs_request: NotificationPrefs =
        serde_json::from_value(load("devices_notifications_request.json")).unwrap();
    assert!(
        prefs_request.chat_done && !prefs_request.schedule_reminder && prefs_request.approval_ask
    );
    let prefs_response_value = load("devices_notifications_response.json");
    let prefs_response: DeviceNotificationsResponse =
        serde_json::from_value(prefs_response_value.clone()).unwrap();
    assert_eq!(prefs_response.preferences, prefs_request);
    assert_eq!(
        serde_json::to_value(&prefs_response).unwrap(),
        prefs_response_value
    );
    assert_eq!(
        NotificationPrefs::default(),
        NotificationPrefs {
            chat_done: true,
            schedule_reminder: true,
            approval_ask: true,
        }
    );

    let notify_value = load("harness_notify_request.json");
    let notify: NotifyRequest = serde_json::from_value(notify_value.clone()).unwrap();
    assert_eq!(
        validate_notify_request(&notify, &notify.harness_id),
        Ok(NotifyKind::ChatDone)
    );
    assert_eq!(serde_json::to_value(&notify).unwrap(), notify_value);
    let notify_response_value = load("harness_notify_response.json");
    let notify_response: NotifyResponse =
        serde_json::from_value(notify_response_value.clone()).unwrap();
    assert!(notify_response.ok && notify_response.accepted && !notify_response.duplicate);
    assert_eq!(
        serde_json::to_value(&notify_response).unwrap(),
        notify_response_value
    );
    let duplicate_value = load("harness_notify_duplicate_response.json");
    let duplicate: NotifyResponse = serde_json::from_value(duplicate_value.clone()).unwrap();
    assert!(duplicate.ok && !duplicate.accepted && duplicate.duplicate);
    assert_eq!(serde_json::to_value(&duplicate).unwrap(), duplicate_value);
    for name in ["error_device_conflict.json", "error_invalid_input.json"] {
        let error = load(name);
        assert!(error["code"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
        assert!(error["message"]
            .as_str()
            .is_some_and(|value| !value.is_empty()));
    }
}

async fn run_cli(label: &str, args: Vec<String>, envs: Vec<(&str, &str)>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-server"));
    command
        .args(&args)
        .env_remove("XGRASS_SERVER_DATABASE_URL")
        .env_remove("XGRASS_SERVER_MASTER_KEY_FILE")
        .env_remove("XGRASS_SERVER_DATA_DIR")
        .env_remove("XGRASS_HOME")
        .env_remove("XGRASS_SERVER_PORT")
        .env_remove("XGRASS_SERVER_BIND")
        .env_remove("XGRASS_RELAY_ENABLED")
        .env_remove("XGRASS_RELAY_PILOT_NODES")
        .env_remove("XGRASS_RELAY_NODE_DOMAIN_SUFFIX")
        .env_remove("XGRASS_RELAY_WEB_ORIGIN")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in envs {
        command.env(key, value);
    }
    let child = command.spawn().expect("spawn xgrass-server subprocess");
    match tokio::time::timeout(Duration::from_secs(25), child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => panic!("{label}: wait failed: {error}"),
        Err(_) => panic!("{label}: timed out"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_missing_or_invalid_database_url_fails_without_creating_secrets() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = temp.path().join("cli-data");
    let dir_arg = data_dir.to_string_lossy().to_string();
    let password = "super-secret-test-password";

    let cases: Vec<(&str, Vec<String>, Vec<(&str, &str)>)> = vec![
        (
            "default missing URL",
            vec![
                "--port".into(),
                "0".into(),
                "--bind".into(),
                "127.0.0.1".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![],
        ),
        (
            "serve missing URL",
            vec![
                "serve".into(),
                "--port".into(),
                "0".into(),
                "--bind".into(),
                "127.0.0.1".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![],
        ),
        (
            "enroll-code missing URL",
            vec![
                "enroll-code".into(),
                "--ttl-minutes".into(),
                "5".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![],
        ),
        (
            "create-user missing URL",
            vec![
                "create-user".into(),
                "--email".into(),
                "cli@example.com".into(),
                "--password".into(),
                password.into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![],
        ),
        (
            "blank URL",
            vec![
                "serve".into(),
                "--port".into(),
                "0".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![("XGRASS_SERVER_DATABASE_URL", "   ")],
        ),
        (
            "wrong scheme",
            vec![
                "serve".into(),
                "--port".into(),
                "0".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![(
                "XGRASS_SERVER_DATABASE_URL",
                "postgres://tester:super-secret-test-password@127.0.0.1:3306/xgrass_chat",
            )],
        ),
        (
            "missing database name",
            vec![
                "serve".into(),
                "--port".into(),
                "0".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![(
                "XGRASS_SERVER_DATABASE_URL",
                "mysql://tester:super-secret-test-password@127.0.0.1:3306/",
            )],
        ),
        (
            "missing host",
            vec![
                "serve".into(),
                "--port".into(),
                "0".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![(
                "XGRASS_SERVER_DATABASE_URL",
                "mysql://tester:super-secret-test-password@/xgrass_chat",
            )],
        ),
        (
            "unreachable server",
            vec![
                "--port".into(),
                "0".into(),
                "--bind".into(),
                "127.0.0.1".into(),
                "--data-dir".into(),
                dir_arg.clone(),
            ],
            vec![(
                "XGRASS_SERVER_DATABASE_URL",
                "mysql://tester:super-secret-test-password@127.0.0.1:1/xgrass_chat",
            )],
        ),
    ];

    for (label, args, envs) in cases {
        let output = run_cli(label, args, envs).await;
        assert!(
            !output.status.success(),
            "{label}: expected non-zero exit, got {:?}",
            output.status
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("XGRASS_SERVER_DATABASE_URL"),
            "{label}: stderr must name the variable, got: {stderr}"
        );
        assert!(
            !stderr.contains(password),
            "{label}: stderr must not contain the password"
        );
        assert!(
            !data_dir.join("server-master.key").exists(),
            "{label}: invalid config must not create a key"
        );
        assert!(
            !data_dir.join("server.db").exists(),
            "{label}: invalid config must not create a sqlite database"
        );
    }

    for (label, args) in [
        ("help", vec!["--help".to_string()]),
        (
            "serve help",
            vec!["serve".to_string(), "--help".to_string()],
        ),
    ] {
        let output = run_cli(label, args, vec![]).await;
        assert!(
            output.status.success(),
            "{label}: expected help to exit successfully"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("xgrass-server"), "{label}: {stdout}");
    }
}

struct FailingTestPushSender;

impl xgrass_server::push::PushSender for FailingTestPushSender {
    fn enabled(&self) -> bool {
        true
    }

    fn send<'a>(
        &'a self,
        _platform: &'a str,
        _token: &'a str,
        _message: xgrass_server::push::PushMessage<'a>,
    ) -> xgrass_server::push::BoxFuture<'a, xgrass_server::push::PushResult> {
        Box::pin(async { xgrass_server::push::PushResult::Failed("mock push failure".into()) })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_android_session_devices_and_harness_notify_flow() {
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let store = Arc::new(
            ServerStore::open_url(db.url(), &temp.path().join("server-data"))
                .await
                .unwrap(),
        );
        let server = start_server_with_store(
            ServerOptions {
                port: Some(0),
                ui_dir: None,
                push_sender: Some(Arc::new(FailingTestPushSender)),
                ..Default::default()
            },
            store,
        )
        .await
        .unwrap();
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();
        let invite = server
            .state
            .store
            .create_invite(None, 4, None, Some("android"))
            .await
            .unwrap();

        // Android body client yields the desktop-style Bearer session, no cookies.
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({
                "email": "android-a@example.com",
                "password": "password-android-123",
                "invite_code": invite.code,
                "client": "android"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get_all("set-cookie").iter().count(), 0);
        let reg_a = body(response).await;
        assert_eq!(reg_a["token_kind"], "session");
        assert!(reg_a["token"].as_str().unwrap().starts_with("xs_"));
        assert!(reg_a["session_id"].is_string());
        assert!(reg_a["expires_at"].is_string());
        let token_a = reg_a["token"].as_str().unwrap().to_string();

        // Header X-Xgrass-Client: android behaves like desktop login too.
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .header("X-Xgrass-Client", "android")
            .json(&json!({
                "email": "android-a@example.com",
                "password": "password-android-123"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get_all("set-cookie").iter().count(), 0);
        assert_eq!(body(response).await["token_kind"], "session");

        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({
                "email": "android-b@example.com",
                "password": "password-android-456",
                "invite_code": invite.code,
                "client": "android"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let token_b = body(response).await["token"].as_str().unwrap().to_string();

        // Device registration/upsert/list/delete with strict fields.
        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_a)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-a",
                "push_provider": "fcm",
                "push_token": "fcm-token-1"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let device_text = response.text().await.unwrap();
        assert!(!device_text.contains("fcm-token-1"));
        assert!(!device_text.contains("push_token"));
        let device_a: Value = serde_json::from_str(&device_text).unwrap();
        let device_a_id = device_a["device"]["id"].as_str().unwrap().to_string();

        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_b)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-b",
                "push_provider": "none"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let device_b: Value = body(response).await;
        let device_b_id = device_b["device"]["id"].as_str().unwrap().to_string();

        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_b)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-a",
                "push_provider": "none"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(body(response).await["code"], "device_conflict");

        // Unknown fields and PAT callers are rejected.
        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_a)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-x",
                "push_provider": "none",
                "extra": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invalid_input");
        let response = http
            .post(format!("{base}/v1/auth/tokens"))
            .bearer_auth(&token_a)
            .json(&json!({"name": "android pat", "scopes": ["keys:read"]}))
            .send()
            .await
            .unwrap();
        let pat = body(response).await["token"].as_str().unwrap().to_string();
        let response = http
            .get(format!("{base}/v1/devices"))
            .bearer_auth(&pat)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(body(response).await["code"], "insufficient_scope");

        // Lists and deletes are account-isolated without leaking tokens.
        let response = http
            .get(format!("{base}/v1/devices"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let list_text = response.text().await.unwrap();
        assert!(!list_text.contains("fcm-token-1"));
        let list_a: Value = serde_json::from_str(&list_text).unwrap();
        assert_eq!(list_a["devices"].as_array().unwrap().len(), 1);
        assert_eq!(list_a["devices"][0]["id"], device_a_id.as_str());
        let response = http
            .delete(format!("{base}/v1/devices/{device_b_id}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["deleted"], false);
        let response = http
            .get(format!("{base}/v1/devices"))
            .bearer_auth(&token_b)
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["devices"].as_array().unwrap().len(), 1);

        // Token rotation updates the existing row id.
        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_a)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-a",
                "push_provider": "fcm",
                "push_token": "fcm-token-2"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["device"]["id"], device_a_id.as_str());
        let response = http
            .delete(format!("{base}/v1/devices/{device_a_id}"))
            .bearer_auth(&token_a)
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["deleted"], true);
        // Re-register for notify fan-out.
        let response = http
            .post(format!("{base}/v1/devices"))
            .bearer_auth(&token_a)
            .json(&json!({
                "platform": "android",
                "device_id": "android-device-a",
                "push_provider": "fcm",
                "push_token": "fcm-token-3"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        // Enroll harness through the account session and claim its key.
        let response = http
            .post(format!("{base}/v1/harness/login"))
            .bearer_auth(&token_a)
            .json(&json!({"harness_id": "h_notify_http", "name": "Notify HTTP"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let harness_credential = body(response).await["device_credential"]
            .as_str()
            .unwrap()
            .to_string();
        let key_token = "xg_notify_http_key_123456";
        let response = http
            .post(format!("{base}/v1/harness/sync"))
            .bearer_auth(&harness_credential)
            .json(&json!({
                "harness_id": "h_notify_http",
                "name": "Notify HTTP",
                "revision": 1,
                "keys": [{"id": "key_1", "name": "Default", "token": key_token, "revoked_at": null}]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&token_a)
            .json(&json!({"api_key": key_token}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);

        // Notify auth, strict envelope, mismatch and duplicate handling.
        let notify_url = format!("{base}/v1/harness/notify");
        let response = http
            .post(&notify_url)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(&notify_url)
            .bearer_auth(&token_a)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 401);
        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": "evt_1", "text": "secret"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        assert_eq!(body(response).await["code"], "invalid_input");
        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat", "harness_id": "h_notify_http", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat_done", "harness_id": "h_wrong", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": ""}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400);

        // Push failure is counted but never breaks the accepted response.
        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let first = body(response).await;
        assert_eq!(first["ok"], true);
        assert_eq!(first["accepted"], true);
        assert_eq!(first["duplicate"], false);
        assert_eq!(first["recipients"], 1);
        assert_eq!(first["pushed"], 0);
        assert_eq!(first["failed"], 1);

        let response = http
            .post(&notify_url)
            .bearer_auth(&harness_credential)
            .json(&json!({"kind": "chat_done", "harness_id": "h_notify_http", "event_id": "evt_1"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let duplicate = body(response).await;
        assert_eq!(duplicate["accepted"], false);
        assert_eq!(duplicate["duplicate"], true);
        assert_eq!(duplicate["recipients"], 0);

        server.stop().await;
    })
    .await;
}

type TestRelayWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SIM_HOST_NORMAL: u8 = 0;
const SIM_HOST_BUSY: u8 = 1;
const SIM_HOST_IGNORE: u8 = 2;

async fn relay_test_ws_connect(port: u16, path: &str, bearer: &str) -> TestRelayWs {
    let mut request = format!("ws://127.0.0.1:{port}{path}")
        .into_client_request()
        .expect("build websocket request");
    request.headers_mut().insert(
        "authorization",
        WsHeaderValue::from_str(&format!("Bearer {bearer}")).expect("authorization header"),
    );
    request.headers_mut().insert(
        "sec-websocket-protocol",
        WsHeaderValue::from_static(WS_SUBPROTOCOL),
    );
    request.headers_mut().remove("origin");
    let (ws, response) = tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::connect_async(request),
    )
    .await
    .expect("websocket connect timed out")
    .expect("websocket connect failed");
    assert_eq!(
        response
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|value| value.to_str().ok()),
        Some(WS_SUBPROTOCOL)
    );
    ws
}

async fn relay_test_ws_send(
    sink: &mut futures::stream::SplitSink<TestRelayWs, WsMessage>,
    message: &ControlMessage,
) {
    let text = message.encode().expect("encode control message");
    sink.send(WsMessage::Text(text.into()))
        .await
        .expect("send control message");
}

async fn relay_test_ws_next_control(
    sink: &mut futures::stream::SplitSink<TestRelayWs, WsMessage>,
    stream: &mut futures::stream::SplitStream<TestRelayWs>,
) -> ControlMessage {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("control message timed out")
            .expect("control stream closed")
            .expect("control stream error");
        match message {
            WsMessage::Text(text) => {
                return ControlMessage::decode(text.as_str()).expect("decode control message");
            }
            WsMessage::Ping(payload) => {
                let _ = sink.send(WsMessage::Pong(payload)).await;
            }
            WsMessage::Pong(_) | WsMessage::Frame(_) => {}
            WsMessage::Close(frame) => panic!("control stream closed: {frame:?}"),
            WsMessage::Binary(_) => panic!("unexpected binary control frame"),
        }
    }
}

async fn connect_ready_control(
    port: u16,
    device_credential: &str,
) -> (
    futures::stream::SplitSink<TestRelayWs, WsMessage>,
    futures::stream::SplitStream<TestRelayWs>,
) {
    let ws = relay_test_ws_connect(port, CONTROL_PATH, device_credential).await;
    let (mut sink, mut stream) = ws.split();
    relay_test_ws_send(
        &mut sink,
        &ControlMessage::Hello {
            protocol: PROTOCOL.to_string(),
            policy_epoch: 0,
            capabilities: HelloCapabilities {
                http: true,
                sse: true,
                apps: true,
                apps_ws: true,
                attachments: true,
            },
        },
    )
    .await;
    match relay_test_ws_next_control(&mut sink, &mut stream).await {
        ControlMessage::Welcome { .. } => {}
        other => panic!("expected Welcome, got {other:?}"),
    }
    relay_test_ws_send(&mut sink, &ControlMessage::Ready {}).await;
    let nonce = match relay_test_ws_next_control(&mut sink, &mut stream).await {
        ControlMessage::Check { nonce } => nonce,
        other => panic!("expected Check, got {other:?}"),
    };
    relay_test_ws_send(&mut sink, &ControlMessage::Checked { nonce }).await;
    match relay_test_ws_next_control(&mut sink, &mut stream).await {
        ControlMessage::Active {} => {}
        other => panic!("expected Active, got {other:?}"),
    }
    (sink, stream)
}

async fn serve_simulated_data_open(
    port: u16,
    request_id: String,
    grant: String,
    harness_id: String,
) {
    let ws = relay_test_ws_connect(port, DATA_PATH, &grant).await;
    let (mut sink, mut stream) = ws.split();
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("data message timed out")
            .expect("data stream closed")
            .expect("data stream error");
        let WsMessage::Text(text) = message else {
            panic!("expected text data message, got {message:?}");
        };
        let parsed = DataMessage::decode(text.as_str()).expect("decode data message");
        match parsed {
            DataMessage::RequestHead {
                request_id: got,
                method,
                path_and_query,
                headers,
            } => {
                assert_eq!(got, request_id);
                assert_eq!(method, "GET");
                assert_eq!(path_and_query, "/api/meta");
                assert!(
                    !headers
                        .iter()
                        .any(|(name, _)| name == RELAY_ACCESS_HEADER || name == "cookie"),
                    "relay access ticket and cookies must not reach Host"
                );
                let payload = json!({
                    "harness_id": harness_id,
                    "protocol_version": 1,
                    "capabilities": {"xgrass_relay_v1": true},
                });
                let payload = serde_json::to_vec(&payload).unwrap();
                let head = DataMessage::ResponseHead {
                    request_id: request_id.clone(),
                    status: 200,
                    headers: vec![
                        ("content-type".to_string(), "application/json".to_string()),
                        ("content-length".to_string(), payload.len().to_string()),
                        ("connection".to_string(), "keep-alive".to_string()),
                        ("cache-control".to_string(), "no-store".to_string()),
                    ],
                };
                sink.send(WsMessage::Text(head.encode().unwrap().into()))
                    .await
                    .expect("send response head");
                sink.send(WsMessage::Binary(payload.into()))
                    .await
                    .expect("send response body");
                let end = DataMessage::ResponseEnd {
                    request_id: request_id.clone(),
                };
                sink.send(WsMessage::Text(end.encode().unwrap().into()))
                    .await
                    .expect("send response end");
                break;
            }
            DataMessage::RequestEnd { .. } => {}
            other => panic!("unexpected data message before request head: {other:?}"),
        }
    }
    let _ = sink.close().await;
}

struct SimulatedRelayHost {
    mode: Arc<std::sync::atomic::AtomicU8>,
    cancel: tokio_util::sync::CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl SimulatedRelayHost {
    fn set_mode(&self, mode: u8) {
        self.mode.store(mode, std::sync::atomic::Ordering::SeqCst);
    }

    async fn disconnect(self) {
        self.cancel.cancel();
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn start_simulated_relay_host(
    port: u16,
    device_credential: &str,
    harness_id: &str,
) -> SimulatedRelayHost {
    let (mut sink, mut stream) = connect_ready_control(port, device_credential).await;
    let mode = Arc::new(std::sync::atomic::AtomicU8::new(SIM_HOST_NORMAL));
    let cancel = tokio_util::sync::CancellationToken::new();
    let task_mode = mode.clone();
    let task_cancel = cancel.clone();
    let task_harness = harness_id.to_string();
    let task = tokio::spawn(async move {
        let mut opens = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = task_cancel.cancelled() => break,
                message = stream.next() => {
                    let Some(Ok(message)) = message else { break };
                    match message {
                        WsMessage::Text(text) => {
                            let Ok(parsed) = ControlMessage::decode(text.as_str()) else {
                                break;
                            };
                            if let ControlMessage::Open {
                                request_id,
                                kind,
                                grant,
                                ..
                            } = parsed
                            {
                                match task_mode.load(std::sync::atomic::Ordering::SeqCst) {
                                    SIM_HOST_BUSY => {
                                        relay_test_ws_send(
                                            &mut sink,
                                            &ControlMessage::Reject {
                                                request_id,
                                                code: ErrorCode::Busy,
                                            },
                                        )
                                        .await;
                                    }
                                    SIM_HOST_IGNORE => {}
                                    _ => {
                                        assert_eq!(kind, RequestKind::Http);
                                        let harness = task_harness.clone();
                                        opens.spawn(serve_simulated_data_open(
                                            port, request_id, grant, harness,
                                        ));
                                    }
                                }
                            }
                        }
                        WsMessage::Ping(payload) => {
                            let _ = sink.send(WsMessage::Pong(payload)).await;
                        }
                        WsMessage::Pong(_) | WsMessage::Frame(_) => {}
                        WsMessage::Close(_) | WsMessage::Binary(_) => break,
                    }
                }
            }
        }
        opens.abort_all();
        while opens.join_next().await.is_some() {}
    });
    SimulatedRelayHost { mode, cancel, task }
}

async fn issue_relay_access(
    http: &reqwest::Client,
    base: &str,
    user_token: &str,
    harness_id: &str,
    key_id: &str,
) -> String {
    let response = http
        .post(format!("{base}/v1/relay/sessions"))
        .bearer_auth(user_token)
        .header("origin", "https://chat.example.com")
        .json(&json!({"harness_id": harness_id, "key_id": key_id}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200, "issue relay session failed");
    body(response).await["access_token"]
        .as_str()
        .expect("relay access token")
        .to_string()
}

async fn ingress_meta_request(
    http: &reqwest::Client,
    ingress: &str,
    label: &str,
    node_token: &str,
    access_token: &str,
) -> reqwest::Response {
    http.get(format!("{ingress}/api/meta"))
        .header("host", "nodes.example.com")
        .header(HEADER_PROOF_HOST, "nodes.example.com")
        .header(HEADER_PROOF_SNI, "nodes.example.com")
        .header(HEADER_PROOF_LABEL, label)
        .header("origin", "https://chat.example.com")
        .bearer_auth(node_token)
        .header(RELAY_ACCESS_HEADER, access_token)
        .send()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_relay_online_meta() {
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let mut relay = relay_config(true, &[]);
        relay.open_timeout_ms = 1_000;
        let server =
            start_test_server(&db, &temp.path().join("server-data"), None, relay).await;
        let base = format!("http://127.0.0.1:{}", server.port);
        let ingress = format!(
            "http://127.0.0.1:{}",
            server.ingress_port.expect("ingress listener")
        );
        let http = client();
        let email = "relay-online@example.com";
        let password = "password-relay-123";
        server
            .state
            .store
            .create_user(email, &xgrass_server::auth::hash_password(password).unwrap())
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/auth/login"))
            .json(&json!({"email": email, "password": password, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let login = body(response).await;
        let user_token = login["token"].as_str().unwrap().to_string();
        let harness_id = "h_relay_online";
        let response = http
            .post(format!("{base}/v1/harness/login"))
            .bearer_auth(&user_token)
            .json(&json!({"harness_id": harness_id, "name": "Relay Online"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let device_credential = body(response).await["device_credential"]
            .as_str()
            .unwrap()
            .to_string();
        let node_token = "xg_node_key_relay_online_abcdefghijklmnop";
        let response = http
            .post(format!("{base}/v1/harness/sync"))
            .bearer_auth(&device_credential)
            .json(&json!({
                "harness_id": harness_id,
                "name": "Relay Online",
                "revision": 1,
                "keys": [{"id": "key_online", "name": "Default", "token": node_token, "revoked_at": null}],
                "relay": {"protocol": PROTOCOL, "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let synced = body(response).await;
        let origin = synced["relay"]["public_origin"]
            .as_str()
            .expect("relay public origin")
            .to_string();
        let label = origin
            .strip_prefix("https://nodes.example.com/n/")
            .expect("path-based node base")
            .to_string();
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&user_token)
            .json(&json!({"api_key": node_token}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let key_id = body(response).await["key"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let host = start_simulated_relay_host(server.port, &device_credential, harness_id).await;
        let access_token = issue_relay_access(&http, &base, &user_token, harness_id, &key_id).await;

        for attempt in 0..10 {
            let response =
                ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
            assert_eq!(response.status(), 200, "request {attempt} failed");
            if attempt == 0 {
                assert!(
                    response.headers().get("content-length").is_none(),
                    "ingress must not forward Host content-length"
                );
                assert!(
                    response.headers().get("connection").is_none(),
                    "ingress must not forward Host connection"
                );
                assert!(
                    response.headers().get("transfer-encoding").is_none(),
                    "ingress must not forward Host transfer-encoding"
                );
            }
            let meta = body(response).await;
            assert_eq!(meta["harness_id"], harness_id, "request {attempt}");
            assert_eq!(meta["capabilities"]["xgrass_relay_v1"], true);
        }

        host.set_mode(SIM_HOST_BUSY);
        let response =
            ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
        assert_eq!(response.status(), 429);
        assert_eq!(body(response).await["code"], "busy");
        host.set_mode(SIM_HOST_NORMAL);

        host.set_mode(SIM_HOST_IGNORE);
        let response =
            ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
        assert_eq!(response.status(), 504);
        assert_eq!(body(response).await["code"], "open_timeout");
        host.set_mode(SIM_HOST_NORMAL);

        let response =
            ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["harness_id"], harness_id);

        host.disconnect().await;
        let wait_started = std::time::Instant::now();
        while server.state.relay.current_session(harness_id).is_some() {
            assert!(
                wait_started.elapsed() < Duration::from_secs(5),
                "control session did not disconnect"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let response =
            ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
        assert_eq!(response.status(), 503);
        assert_eq!(body(response).await["code"], "offline");

        let host = start_simulated_relay_host(server.port, &device_credential, harness_id).await;
        let access_token = issue_relay_access(&http, &base, &user_token, harness_id, &key_id).await;
        let response =
            ingress_meta_request(&http, &ingress, &label, node_token, &access_token).await;
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await["harness_id"], harness_id);

        host.disconnect().await;
        server.stop().await;
    })
    .await;
}
