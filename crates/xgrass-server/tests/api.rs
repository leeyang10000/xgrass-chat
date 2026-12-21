//! End-to-end control-plane checks against the real server router.

mod support;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use support::{with_mysql_database, TestDatabase};
use tokio::process::Command;
use xgrass_server::frp::FrpServerConfig;
use xgrass_server::store::ServerStore;
use xgrass_server::{start_server_with_store, RunningServer, ServerOptions};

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
    frp: FrpServerConfig,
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
            frp: Some(frp),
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
            FrpServerConfig {
                enabled: true,
                frps_addr: Some("frps.example.com:7000".into()),
                node_domain_suffix: Some("nodes.example.com".into()),
                public_scheme: "https".into(),
                pilot_nodes: vec!["h_node_1".into()],
                control_domain: Some("frps.example.com".into()),
                probe_addr: Some("http://127.0.0.1:18080".into()),
                lease_secs: 60,
                probe_interval_secs: 20,
            },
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
                "frp": {"protocol": "frp_http_v1", "local_enabled": true}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let synced = body(response).await;
        assert_eq!(synced["accepted_revision"], 1);
        assert!(synced["frp"].is_object(), "FRP enabled must issue config");
        assert_eq!(synced["frp"]["protocol"], "frp_http_v1");
        assert!(synced["frp"]["frps_addr"]
            .as_str()
            .unwrap()
            .contains("frps.example.com"));
        assert!(synced["frp"]["credential"]
            .as_str()
            .unwrap()
            .starts_with("xfrp_"));
        let issued_domain = synced["frp"]["endpoint"]
            .as_str()
            .unwrap()
            .trim_start_matches("https://")
            .to_string();
        // NewProxy triggers a probe; readiness is only granted by a matching
        // authenticated probe challenge.
        let targets = server
            .state
            .store
            .frp_probe_targets(&server.state.frp)
            .await
            .unwrap();
        let target = targets
            .iter()
            .find(|target| target.harness_id == "h_node_1")
            .unwrap();
        assert_eq!(target.domain, issued_domain);
        server
            .state
            .store
            .frp_record_probe(
                &target.harness_id,
                &target.proxy_name,
                &target.domain,
                &target.probe_challenge,
                true,
                None,
                &server.state.frp,
            )
            .await
            .unwrap();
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
                "frp": {"protocol": "frp_http_v1", "local_enabled": true}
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
        assert!(claimed["key"]["frp_endpoint"]
            .as_str()
            .unwrap()
            .starts_with("https://"));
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
        assert!(listed_one["frp_endpoint"]
            .as_str()
            .unwrap()
            .starts_with("https://"));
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
                "frp": {"protocol": "frp_http_v1", "local_enabled": true}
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

        // FRP plugin route uses the exact v0.72.1 Login/NewProxy wire shapes.
        let frp_credential = synced["frp"]["credential"].as_str().unwrap().to_string();
        let proxy_name = synced["frp"]["proxy_name"].as_str().unwrap().to_string();
        let response = http
            .post(format!("{base}/internal/frp-plugin"))
            .json(&json!({
                "version": "0.1.0",
                "op": "Login",
                "content": {
                    "version": "0.72.1",
                    "hostname": "node",
                    "metas": {
                        "xgrass_proxy": proxy_name,
                        "xgrass_credential": frp_credential,
                        "xgrass_protocol": "frp_http_v1"
                    }
                }
            }))
            .send()
            .await
            .unwrap();
        let login = body(response).await;
        assert_eq!(login["reject"], false);
        assert_eq!(login["unchange"], false);
        assert_eq!(login["content"]["user"], proxy_name.as_str());
        let run_id = login["content"]["run_id"].as_str().unwrap().to_string();
        let own_proxy = http
            .post(format!("{base}/internal/frp-plugin"))
            .json(&json!({
                "version": "0.1.0",
                "op": "NewProxy",
                "content": {
                    "user": {
                        "user": proxy_name,
                        "metas": {
                            "xgrass_credential": frp_credential,
                            "xgrass_protocol": "frp_http_v1"
                        },
                        "run_id": run_id
                    },
                    "proxy_name": proxy_name,
                    "proxy_type": "http",
                    "custom_domains": [issued_domain]
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(body(own_proxy).await["reject"], false);
        let response = http
            .post(format!("{base}/internal/frp-plugin"))
            .json(&json!({
                "version": "0.1.0",
                "op": "NewProxy",
                "content": {
                    "user": {
                        "user": proxy_name,
                        "metas": {"xgrass_credential": frp_credential},
                        "run_id": run_id
                    },
                    "proxy_name": "someone-else",
                    "proxy_type": "http",
                    "custom_domains": [issued_domain]
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(body(response).await["reject"], true);
        // Edge approve endpoints: cert ask allows the assigned domain, edge
        // authorize requires SNI=Host and an active readiness lease.
        let ask = http
            .get(format!("{base}/internal/caddy/ask?domain={issued_domain}"))
            .send()
            .await
            .unwrap();
        assert_eq!(ask.status(), 200);
        let ask_unknown = http
            .get(format!("{base}/internal/caddy/ask?domain=evil.nodes.example.com"))
            .send()
            .await
            .unwrap();
        assert_eq!(ask_unknown.status(), 404);
        let authorized = http
            .get(format!("{base}/internal/edge/authorize"))
            .header("x-xgrass-host", &issued_domain)
            .header("x-xgrass-sni", &issued_domain)
            .header("x-xgrass-original-uri", "/api/meta")
            .send()
            .await
            .unwrap();
        assert_eq!(authorized.status(), 204);
        let blocked = http
            .get(format!("{base}/internal/edge/authorize"))
            .header("x-xgrass-host", &issued_domain)
            .header("x-xgrass-sni", &issued_domain)
            .header("x-xgrass-original-uri", "/api/node/keys")
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), 403);
        let mismatch = http
            .get(format!("{base}/internal/edge/authorize"))
            .header("x-xgrass-host", &issued_domain)
            .header("x-xgrass-sni", "other.nodes.example.com")
            .header("x-xgrass-original-uri", "/api/meta")
            .send()
            .await
            .unwrap();
        assert_eq!(mismatch.status(), 403);
        // Revocation immediately blocks the known domain at the edge.
        server.state.store.revoke_frp("h_node_1").await.unwrap();
        let revoked_edge = http
            .get(format!("{base}/internal/edge/authorize"))
            .header("x-xgrass-host", &issued_domain)
            .header("x-xgrass-sni", &issued_domain)
            .header("x-xgrass-original-uri", "/api/meta")
            .send()
            .await
            .unwrap();
        assert_eq!(revoked_edge.status(), 403);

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_disabled_or_unconfigured_frp_returns_null_and_local_cannot_be_claimed() {
    with_mysql_database(|db| async move {
        let temp = tempfile::tempdir().unwrap();
        let server = start_test_server(
            &db,
            &temp.path().join("server-data"),
            None,
            FrpServerConfig::default(),
        )
        .await;
        let base = format!("http://127.0.0.1:{}", server.port);
        let http = client();
        let response = http.get(format!("{base}/health")).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(body(response).await, json!({"ok": true}));
        let response = http.get(format!("{base}/v1/unknown")).send().await.unwrap();
        assert_eq!(response.status(), 404);
        assert_eq!(body(response).await["code"], "not_found");
        let response = http.get(format!("{base}/v1/auth/me")).send().await.unwrap();
        assert_eq!(response.status(), 401);
        let invite = server
            .state
            .store
            .create_invite(None, 1, None, None)
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/auth/register"))
            .json(&json!({"email": "frp@example.com", "password": "password-frp-123", "invite_code": invite.code, "client": "desktop"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let user_token = body(response).await["token"].as_str().unwrap().to_string();
        let (code, _) = server
            .state
            .store
            .issue_enroll_code(120)
            .await
            .unwrap();
        let response = http
            .post(format!("{base}/v1/harness/enroll"))
            .json(&json!({"harness_id": "h_frp_off", "name": "Node", "enroll_code": code}))
            .send()
            .await
            .unwrap();
        let credential = body(response).await["device_credential"]
            .as_str()
            .unwrap()
            .to_string();
        let key_token = "xg_local_key_token_abcdefghijkl";
        let response = http
            .post(format!("{base}/v1/harness/sync"))
            .bearer_auth(&credential)
            .json(&json!({
                "harness_id": "h_frp_off",
                "name": "Node",
                "revision": 1,
                "keys": [{"id": "key_1", "name": "Default", "token": key_token, "revoked_at": null}]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let sync_body = body(response).await;
        assert!(sync_body["frp"].is_null(), "no fake endpoint without FRP");
        let response = http
            .post(format!("{base}/v1/keys/claim"))
            .bearer_auth(&user_token)
            .json(&json!({"api_key": key_token}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let claimed = body(response).await;
        assert!(claimed["key"]["frp_endpoint"].is_null());
        let _ = claimed;
        server.stop().await;
    })
    .await;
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
            FrpServerConfig::default(),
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
                frp: Some(FrpServerConfig::default()),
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
            let state = ServerState::new(store, FrpServerConfig::default(), None);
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
                FrpServerConfig::default(),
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
    assert!(claim.frp_endpoint.is_none());
    assert!(!claim.local);
    let conflict = load("claim_conflict.json");
    assert_eq!(conflict["code"], "claim_conflict");
    assert!(conflict["message"].is_string());
    let ready = load("ready.json");
    assert_eq!(ready["protocol_version"], 1);
    let frp: xgrass_server::frp::FrpIssued =
        serde_json::from_value(load("frp_control.json")["frp"].clone()).unwrap();
    assert_eq!(frp.protocol, "frp_http_v1");
    assert!(frp.credential.starts_with("xfrp_"));
    assert!(frp.probe_challenge.is_some());
    let login_req = load("frp_plugin_login_request.json");
    assert_eq!(login_req["op"], "Login");
    assert_eq!(
        login_req["content"]["metas"]["xgrass_protocol"],
        "frp_http_v1"
    );
    let login_resp = load("frp_plugin_login_response.json");
    assert_eq!(login_resp["reject"], false);
    assert_eq!(login_resp["unchange"], false);
    assert!(login_resp["content"]["user"].is_string());
    assert!(login_resp["content"]["run_id"].is_string());
    assert!(login_resp["content"]["metas"].is_object());
    let new_proxy = load("frp_plugin_new_proxy_request.json");
    assert!(new_proxy["content"]["user"].is_object());
    assert_eq!(new_proxy["content"]["proxy_type"], "http");
    assert_eq!(
        new_proxy["content"]["custom_domains"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let work_conn = load("frp_plugin_new_work_conn_request.json");
    assert_eq!(work_conn["op"], "NewWorkConn");
    assert!(work_conn["content"]["user"].is_object());
    assert!(work_conn["content"]["run_id"].is_string());
    let close_proxy = load("frp_plugin_close_proxy_request.json");
    assert_eq!(close_proxy["op"], "CloseProxy");
    assert_eq!(close_proxy["content"]["proxy_name"], "xgrass-node1");
    let status = load("frp_status_response.json");
    assert_eq!(status["ready"], false);
    assert_eq!(status["status"], "connecting");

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
        .env_remove("XGRASS_FRP_ENABLED")
        .env_remove("XGRASS_FRP_ADDR")
        .env_remove("XGRASS_FRP_NODE_DOMAIN_SUFFIX")
        .env_remove("XGRASS_FRP_PUBLIC_SCHEME")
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
                frp: Some(FrpServerConfig::default()),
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
