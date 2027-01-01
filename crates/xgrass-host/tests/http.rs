//! End-to-end checks against the real `xgrass-harness` binary with an isolated
//! data directory (no real user database is touched).

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use xgrass_host::ReadyInfo;

struct RunningChild {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl RunningChild {
    async fn stop(mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"shutdown\n").await;
            let _ = stdin.flush().await;
        }
        let status = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        assert!(status.is_ok(), "child did not shut down in time");
        let _ = self.child.start_kill();
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn apply_env(command: &mut Command, home: &std::path::Path) {
    let work = home.join("work");
    command
        .env("XGRASS_HOME", home)
        .env("XGRASS_DATA_DIR", home.join("data"))
        .env("XGRASS_WORKDIR", &work)
        .env(
            "XGRASS_BUILTIN_APPS",
            workspace_root().join("built-in-apps"),
        )
        .env(
            "XGRASS_BUILTIN_SKILLS",
            workspace_root().join("built-in-skills"),
        )
        .env("XGRASS_ALLOWED_ORIGINS", "http://localhost:5173")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env_remove("XGRASS_SERVER_URL")
        .env_remove("XGRASS_TLS_CERT")
        .env_remove("XGRASS_TLS_KEY")
        .env_remove("XGRASS_LAN_BIND")
        .env_remove("XGRASS_BIND")
        .env_remove("PORT")
        .env_remove("XGRASS_PORT")
        .env_remove("XGRASS_HARNESS_PORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let _ = work;
}

async fn spawn_harness(home: &std::path::Path, manage_token: &str) -> (RunningChild, ReadyInfo) {
    spawn_harness_with(home, manage_token, &[], &[]).await
}

async fn spawn_harness_with(
    home: &std::path::Path,
    manage_token: &str,
    extra_args: &[&str],
    extra_env: &[(&str, String)],
) -> (RunningChild, ReadyInfo) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .env("XGRASS_MANAGE_TOKEN", manage_token);
    apply_env(&mut command, home);
    for arg in extra_args {
        command.arg(arg);
    }
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn xgrass-harness");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    // Drain stderr so a chatty startup cannot block on a full pipe.
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr).lines();
        while let Ok(Some(_line)) = reader.next_line().await {}
    });
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .expect("ready line timed out")
        .expect("read ready line")
        .expect("ready line present");
    let ready: ReadyInfo = serde_json::from_str(&first).expect("parse ready json");
    let stdin = child.stdin.take();
    (RunningChild { child, stdin }, ready)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap()
}

async fn json_body(response: reqwest::Response) -> Value {
    response.json::<Value>().await.unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn harness_binary_enforces_auth_keys_revocation_and_restart() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_test_token_0123456789abcdef0123456789";
    let (mut running, ready) = spawn_harness(&home, manage_token).await;
    assert_eq!(ready.protocol_version, 1);
    assert!(ready.harness_id.starts_with("h_"));
    assert_eq!(ready.token_kind, "api");
    assert!(ready.token.starts_with("xg_"));
    assert!(ready.port > 0);

    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // Direct/LAN is open while only the protected relay default exists.
    let response = http.get(format!("{base}/api/meta")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_id"], ready.harness_id);
    let response = http.get(format!("{base}/api/events")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream")));
    drop(response);
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth("xg_wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Management still requires a real credential; the relay default cannot manage.
    let response = http
        .get(format!("{base}/api/node/keys"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(json_body(response).await["code"], "unauthorized");

    // Valid relay default key reaches meta with protocol additions.
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let meta = json_body(response).await;
    assert_eq!(meta["harness_id"], ready.harness_id);
    assert_eq!(meta["protocol_version"], 1);
    assert!(meta["capabilities"].is_object());

    // Unknown API path is JSON 404, not SPA.
    let response = http
        .get(format!("{base}/api/does-not-exist"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    assert_eq!(json_body(response).await["code"], "not_found");

    // Removed local-only endpoints are not exposed over HTTP.
    for (method, path) in [
        (reqwest::Method::POST, "/api/attachment/open"),
        (reqwest::Method::POST, "/api/attachment/reveal"),
        (reqwest::Method::POST, "/api/skills/open-dir"),
    ] {
        let response = http
            .request(method, format!("{base}{path}"))
            .bearer_auth(&ready.token)
            .json(&json!({"path": "x"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "{path}");
    }

    // CORS: exact allow-list, preflight exempt only for allowed origins.
    // SSE preflight may include Accept/Cache-Control from browser EventSource/fetch.
    let response = http
        .request(reqwest::Method::OPTIONS, format!("{base}/api/events"))
        .header("Origin", "http://tauri.localhost")
        .header("Access-Control-Request-Method", "GET")
        .header(
            "Access-Control-Request-Headers",
            "authorization, accept, cache-control",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("http://tauri.localhost")
    );
    let allow_headers = response
        .headers()
        .get("access-control-allow-headers")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    for header in [
        "authorization",
        "content-type",
        "accept",
        "cache-control",
        "last-event-id",
    ] {
        assert!(
            allow_headers.contains(header),
            "missing CORS allow header {header}: {allow_headers}"
        );
    }
    // The desktop WebView toggles the native relay with PUT + JSON, which
    // triggers a CORS preflight for PUT; WebKit reports a rejected preflight
    // as a bare "Load failed".
    let response = http
        .request(reqwest::Method::OPTIONS, format!("{base}/api/node/relay"))
        .header("Origin", "http://tauri.localhost")
        .header("Access-Control-Request-Method", "PUT")
        .header(
            "Access-Control-Request-Headers",
            "authorization, content-type",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("http://tauri.localhost")
    );
    let allow_methods = response
        .headers()
        .get("access-control-allow-methods")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_uppercase();
    assert!(
        allow_methods
            .split(',')
            .any(|method| method.trim() == "PUT"),
        "missing CORS allow method PUT: {allow_methods}"
    );
    let response = http
        .request(reqwest::Method::OPTIONS, format!("{base}/api/meta"))
        .header("Origin", "https://evil.example")
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let response = http
        .get(format!("{base}/api/meta"))
        .header("Origin", "https://evil.example")
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(json_body(response).await["code"], "forbidden_origin");
    let response = http
        .get(format!("{base}/api/meta"))
        .header("Origin", "http://localhost:5173")
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("http://localhost:5173")
    );

    // Business key cannot manage node keys; management token can.
    let response = http
        .get(format!("{base}/api/node/keys"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(json_body(response).await["code"], "forbidden");

    let response = http
        .get(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let keys_list = json_body(response).await;
    let base_revision = keys_list["revision"].as_i64().expect("key list revision");
    assert!(base_revision >= 1);
    assert_eq!(keys_list["keys"].as_array().unwrap().len(), 1);
    assert!(keys_list["keys"][0].get("token").is_none());
    assert_eq!(keys_list["keys"][0]["default"], true);
    let default_id = keys_list["keys"][0]["id"].as_str().unwrap().to_string();
    let default_name = keys_list["keys"][0]["name"].as_str().unwrap().to_string();

    // The default key cannot be renamed even to its current name; no write.
    for next_name in ["Renamed default", default_name.as_str()] {
        let response = http
            .patch(format!("{base}/api/node/keys/{default_id}"))
            .bearer_auth(manage_token)
            .json(&json!({"name": next_name}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 409);
        assert_eq!(json_body(response).await["code"], "default_key_protected");
    }
    let keys_after_rejected_rename = json_body(
        http.get(format!("{base}/api/node/keys"))
            .bearer_auth(manage_token)
            .send()
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(keys_after_rejected_rename["revision"], base_revision);
    assert_eq!(keys_after_rejected_rename["keys"][0]["name"], default_name);

    // Create returns raw token exactly once. The ordinary key is named
    // "Default" on purpose: protection follows is_default, never the name.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Default"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let created = json_body(response).await;
    assert_eq!(created["revision"], base_revision + 1);
    assert_eq!(created["token_once"], true);
    assert_eq!(created["key"]["default"], false);
    let laptop_token = created["token"].as_str().unwrap().to_string();
    let laptop_id = created["key"]["id"].as_str().unwrap().to_string();
    assert!(laptop_token.starts_with("xg_"));

    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&laptop_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    // An ordinary key locks LAN/loopback until every user key is revoked.
    let response = http.get(format!("{base}/api/meta")).send().await.unwrap();
    assert_eq!(response.status(), 401);

    // Rename and idempotent revoke.
    let response = http
        .patch(format!("{base}/api/node/keys/{laptop_id}"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Office desktop"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let renamed = json_body(response).await;
    assert_eq!(renamed["key"]["name"], "Office desktop");
    assert_eq!(renamed["revision"], base_revision + 2);

    let response = http
        .delete(format!("{base}/api/node/keys/{laptop_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let revoked = json_body(response).await;
    assert!(revoked["key"]["revoked_at"].is_string());
    assert_eq!(revoked["revision"], base_revision + 3);
    let response = http
        .delete(format!("{base}/api/node/keys/{laptop_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["revision"], base_revision + 3);

    // With only the relay default left, LAN is open again; a revoked token is ignored.
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&laptop_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Management create still defaults to a generated token when omitted.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Office"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let office = json_body(response).await;
    assert_eq!(office["token_once"], true);
    assert!(office["token"].as_str().unwrap().starts_with("xg_"));
    let office_id = office["key"]["id"].as_str().unwrap().to_string();
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&laptop_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    // Optional custom token: echoed once, stored, and usable for business APIs.
    let custom_token = format!("xg_{}OfficeKey_-", "Q".repeat(32));
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Custom", "token": custom_token}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let custom_created = json_body(response).await;
    assert_eq!(custom_created["token"], custom_token);
    assert_eq!(custom_created["token_once"], true);
    assert_eq!(custom_created["key"]["default"], false);
    let custom_id = custom_created["key"]["id"].as_str().unwrap().to_string();
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&custom_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Duplicate custom token is a conflict, not a 500.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Duplicate", "token": custom_token}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "token_conflict");

    // Short alphanumeric custom tokens are accepted (no xg_ prefix required).
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Short", "token": "Newline1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let short_created = json_body(response).await;
    assert_eq!(short_created["token"], "Newline1");
    let short_id = short_created["key"]["id"].as_str().unwrap().to_string();
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth("Newline1")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Invalid custom token is rejected without echoing the input.
    for invalid in [
        "has space",
        "abc@123",
        "xg_has space_012345678901234567890123456789",
    ] {
        let response = http
            .post(format!("{base}/api/node/keys"))
            .bearer_auth(manage_token)
            .json(&json!({"name": "Invalid", "token": invalid}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 400, "{invalid}");
        let body = json_body(response).await;
        assert_eq!(body["code"], "invalid_token");
        assert!(!body["message"].as_str().unwrap_or("").contains(invalid));
    }

    // Business keys can only create ordinary keys via POST /api/keys, never
    // through the management surface.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(&ready.token)
        .json(&json!({"name": "Forbidden"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    let response = http
        .post(format!("{base}/api/keys"))
        .bearer_auth(&ready.token)
        .json(&json!({"name": "Phone", "token": "   "}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let phone = json_body(response).await;
    assert_eq!(phone["token_once"], true);
    assert_eq!(phone["key"]["name"], "Phone");
    assert_eq!(phone["key"]["default"], false);
    let phone_id = phone["key"]["id"].as_str().unwrap().to_string();
    let phone_token = phone["token"].as_str().unwrap().to_string();
    assert!(phone_token.starts_with("xg_"));
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&phone_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let response = http
        .post(format!("{base}/api/keys"))
        .bearer_auth(&ready.token)
        .json(&json!({"name": "Bad", "token": "bad token!"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(json_body(response).await["code"], "invalid_token");

    let response = http
        .post(format!("{base}/api/keys"))
        .bearer_auth(&ready.token)
        .json(&json!({"name": "Dup", "token": custom_token}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "token_conflict");

    // Revoke the extra ordinary keys so later restart assertions see only the
    // default key active.
    for id in [office_id, custom_id, short_id, phone_id] {
        let response = http
            .delete(format!("{base}/api/node/keys/{id}"))
            .bearer_auth(manage_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
    }

    // SSE stream closes when its key is revoked.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Stream"}))
        .send()
        .await
        .unwrap();
    let stream_created = json_body(response).await;
    let stream_token = stream_created["token"].as_str().unwrap().to_string();
    let stream_id = stream_created["key"]["id"].as_str().unwrap().to_string();
    let sse_response = http
        .get(format!("{base}/api/events"))
        .bearer_auth(&stream_token)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_response.status(), 200);
    assert!(sse_response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream")));
    let mut sse_stream = sse_response.bytes_stream();
    let _ = http
        .delete(format!("{base}/api/node/keys/{stream_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(item) = sse_stream.next().await {
            if item.is_err() {
                break;
            }
        }
    })
    .await;
    assert!(closed.is_ok(), "SSE stream did not close after key revoke");

    // Second instance on the same data directory is rejected with already_running.
    let mut second = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    second.arg("--port").arg("0").arg("--ensure-key");
    second.env("XGRASS_MANAGE_TOKEN", manage_token);
    apply_env(&mut second, &home);
    let second = second.spawn().expect("spawn second");
    let output = tokio::time::timeout(Duration::from_secs(20), second.wait_with_output())
        .await
        .expect("second instance should exit")
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("already_running"),
        "unexpected second-instance stderr: {stderr}"
    );
    assert!(String::from_utf8_lossy(&output.stdout).trim().is_empty());

    let response = http
        .delete(format!("{base}/api/node/keys/{default_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "default_key_protected");
    // Relay default remains, but it does not lock LAN/loopback.
    let response = http.get(format!("{base}/api/meta")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    let revision_before_restart = json_body(
        http.get(format!("{base}/api/node/keys"))
            .bearer_auth(manage_token)
            .send()
            .await
            .unwrap(),
    )
    .await["revision"]
        .as_i64()
        .unwrap();
    running.stdin = None;
    running.stop().await;

    let (running2, ready2) = spawn_harness(&home, manage_token).await;
    assert_eq!(ready2.token_kind, "api");
    assert!(ready2.token == ready.token);
    let base2 = format!("http://127.0.0.1:{}", ready2.port);
    let response = http
        .get(format!("{base2}/api/meta"))
        .bearer_auth(&ready2.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base2}/api/node/keys"))
        .bearer_auth(&ready2.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    let response = http
        .get(format!("{base2}/api/node/keys"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let list2 = json_body(response).await;
    assert_eq!(list2["revision"], revision_before_restart);
    let active: Vec<_> = list2["keys"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|key| key["revoked_at"].is_null())
        .collect();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["id"], default_id);
    assert_eq!(active[0]["default"], true);

    let response = http
        .post(format!("{base2}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Recovered"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let recovered = json_body(response).await;
    let recovered_token = recovered["token"].as_str().unwrap().to_string();
    let response = http
        .get(format!("{base2}/api/meta"))
        .bearer_auth(&recovered_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base2}/api/node/keys"))
        .bearer_auth(&recovered_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    // Status endpoint works for management without leaking secrets.
    let response = http
        .get(format!("{base2}/api/node/status"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let status_text = response.text().await.unwrap();
    assert!(!status_text.contains(&recovered_token));
    assert!(!status_text.contains("device_credential"));

    // Machine name updates require management credentials and reject empty names.
    let response = http
        .patch(format!("{base2}/api/node/name"))
        .bearer_auth(&ready2.token)
        .json(&json!({"name": "Blocked"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(json_body(response).await["code"], "forbidden");
    let response = http
        .patch(format!("{base2}/api/node/name"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "   "}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(json_body(response).await["code"], "invalid_name");
    let response = http
        .patch(format!("{base2}/api/node/name"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "  Renamed Node  "}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_name"], "Renamed Node");
    let response = http
        .get(format!("{base2}/api/node/status"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_name"], "Renamed Node");

    // Account login enrollment rejects an empty desktop session token.
    let response = http
        .post(format!("{base2}/api/node/login-server"))
        .bearer_auth(manage_token)
        .json(&json!({
            "server_url": "http://127.0.0.1:3100",
            "session_token": "   ",
            "name": "Test Node",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let body = json_body(response).await;
    assert_eq!(body["code"], "login_failed");

    running2.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_archive_lists_zip_and_maps_unsupported_invalid_and_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_archive_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    let uploads = home.join("work").join(".xgrass-chat").join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();

    let zip_path = uploads.join("bundle.zip");
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("src/main.rs", options).unwrap();
        writer.write_all(b"fn main() {}").unwrap();
        writer.start_file("../evil.txt", options).unwrap();
        writer.write_all(b"x").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        std::fs::write(&zip_path, bytes).unwrap();
    }

    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", zip_path.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    let text = response.text().await.unwrap();
    assert!(!text.contains("PK\u{3}\u{4}"));
    assert!(!text.contains("fn main"));
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["format"], "zip");
    assert_eq!(body["truncated"], false);
    assert_eq!(body["encrypted"], false);
    assert_eq!(body["entries"][0]["name"], "src/main.rs");
    assert_eq!(body["entries"][0]["unsafe"], false);
    assert!(body["entries"][0].get("content").is_none());
    assert!(body["entries"][0].get("data").is_none());
    assert_eq!(body["entries"][1]["name"], "../evil.txt");
    assert_eq!(body["entries"][1]["unsafe"], true);

    let tar_path = uploads.join("notes.tar.gz");
    {
        use std::io::Write;
        let mut builder = tar::Builder::new(Vec::new());
        let data = b"hello";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "notes/readme.txt", &data[..])
            .unwrap();
        let tar = builder.into_inner().unwrap();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&tar).unwrap();
        std::fs::write(&tar_path, encoder.finish().unwrap()).unwrap();
    }
    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", tar_path.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let tar_body = json_body(response).await;
    assert_eq!(tar_body["format"], "tgz");
    assert_eq!(tar_body["entries"][0]["name"], "notes/readme.txt");
    assert_eq!(tar_body["entries"][0]["size"], 5);
    assert!(tar_body["entries"][0].get("content").is_none());

    let rar_path = uploads.join("bundle.rar");
    std::fs::write(&rar_path, b"Rar!").unwrap();
    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", rar_path.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 415);
    assert_eq!(json_body(response).await["code"], "unsupported_archive");

    let broken_path = uploads.join("broken.zip");
    std::fs::write(&broken_path, b"not a zip").unwrap();
    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", broken_path.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(json_body(response).await["code"], "invalid_archive");

    let outside = home.join("outside.zip");
    std::fs::write(&outside, b"PK").unwrap();
    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", outside.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);

    let missing = uploads.join("missing.zip");
    let response = http
        .get(format!("{base}/api/attachment/archive"))
        .bearer_auth(&ready.token)
        .query(&[("path", missing.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_hls_rejects_non_media_and_unknown_files() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_hls_token_0123456789abcdef0123456789ab";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    let uploads = home.join("work").join(".xgrass-chat").join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    let png_path = uploads.join("still.png");
    std::fs::write(&png_path, b"\x89PNG\r\n\x1a\nnot-a-real-png").unwrap();

    let response = http
        .get(format!("{base}/api/attachment/hls"))
        .bearer_auth(&ready.token)
        .query(&[("path", png_path.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 415);

    let missing = uploads.join("clip.mp4");
    let response = http
        .get(format!("{base}/api/attachment/hls"))
        .bearer_auth(&ready.token)
        .query(&[("path", missing.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);

    let response = http
        .get(format!("{base}/api/attachment/hls/seg"))
        .bearer_auth(&ready.token)
        .query(&[
            ("path", png_path.to_string_lossy().as_ref()),
            ("name", "evil.ts"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_cues_lists_sidecar_and_rejects_invalid_ids() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_cues_token_0123456789abcdef0123456789ab";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    let uploads = home.join("work").join(".xgrass-chat").join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    let song = uploads.join("song.mp3");
    std::fs::write(&song, b"not-a-real-mp3").unwrap();
    std::fs::write(uploads.join("song.lrc"), "[00:01.00]hello\n").unwrap();
    std::fs::write(uploads.join("song.txt"), "ignore").unwrap();

    let response = http
        .get(format!("{base}/api/attachment/cues"))
        .bearer_auth(&ready.token)
        .query(&[("path", song.to_string_lossy().as_ref())])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = json_body(response).await;
    let ids: Vec<&str> = body["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|track| track["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"sidecar:lrc"));
    assert!(!ids.iter().any(|id| id.contains("txt")));

    let response = http
        .get(format!("{base}/api/attachment/cues/file"))
        .bearer_auth(&ready.token)
        .query(&[
            ("path", song.to_string_lossy().as_ref()),
            ("id", "sidecar:lrc"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.text().await.unwrap().trim(), "[00:01.00]hello");

    let response = http
        .get(format!("{base}/api/attachment/cues/file"))
        .bearer_auth(&ready.token)
        .query(&[
            ("path", song.to_string_lossy().as_ref()),
            ("id", "sidecar:vtt/../../secret"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);

    running.stop().await;
}

fn write_test_tls(dir: &std::path::Path) -> (PathBuf, PathBuf) {
    let cert_path = dir.join("lan-cert.pem");
    let key_path = dir.join("lan-key.pem");
    let key = rcgen::KeyPair::generate().unwrap();
    let params =
        rcgen::CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .unwrap();
    let cert = params.self_signed(&key).unwrap();
    std::fs::write(&cert_path, cert.pem()).unwrap();
    std::fs::write(&key_path, key.serialize_pem()).unwrap();
    (cert_path, key_path)
}

async fn lan_status(http: &reqwest::Client, base: &str, manage_token: &str) -> Value {
    let response = http
        .get(format!("{base}/api/node/lan"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    json_body(response).await
}

async fn set_lan(
    http: &reqwest::Client,
    base: &str,
    manage_token: &str,
    enabled: bool,
) -> reqwest::Response {
    http.put(format!("{base}/api/node/lan"))
        .bearer_auth(manage_token)
        .json(&json!({ "enabled": enabled }))
        .send()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lan_api_requires_manage_token_and_missing_tls_is_409() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_lan_test_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // Management route requires a management credential.
    let response = http
        .get(format!("{base}/api/node/lan"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{base}/api/node/lan"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    let status = lan_status(&http, &base, manage_token).await;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["listening"], false);
    assert_eq!(status["port"], Value::Null);
    assert_eq!(status["managed_by_cli"], false);
    assert_eq!(status["tls_ready"], false);

    // No TLS: refuse without binding plaintext, keep main HTTP working.
    let response = set_lan(&http, &base, manage_token, true).await;
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "lan_requires_tls");
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let meta = json_body(response).await;
    assert_eq!(meta["capabilities"]["lan"], false);

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lan_toggle_starts_https_side_listener_persists_and_restores() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let cert_dir = tempfile::tempdir().unwrap();
    let (cert, key) = write_test_tls(cert_dir.path());
    let tls_env = [
        ("XGRASS_TLS_CERT", cert.to_string_lossy().to_string()),
        ("XGRASS_TLS_KEY", key.to_string_lossy().to_string()),
    ];
    let manage_token = "manage_lan_tls_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness_with(&home, manage_token, &[], &tls_env).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    let status = lan_status(&http, &base, manage_token).await;
    assert_eq!(status["tls_ready"], true);
    assert_eq!(status["enabled"], false);
    assert_eq!(status["listening"], false);
    assert_eq!(status["port"], Value::Null);

    let response = set_lan(&http, &base, manage_token, true).await;
    assert_eq!(response.status(), 200);
    let status = json_body(response).await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["listening"], true);
    let lan_port = status["port"].as_u64().expect("LAN port") as u16;
    assert!(lan_port > 0);
    assert_ne!(lan_port, ready.port);

    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["capabilities"]["lan"], true);

    // LAN HTTPS is open while only the relay default exists.
    let tls_http = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let lan_base = format!("https://127.0.0.1:{lan_port}");
    let response = tls_http
        .get(format!("{lan_base}/api/meta"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = tls_http
        .get(format!("{lan_base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_id"], ready.harness_id);

    // Disable: port stops accepting, persistence is 0, main HTTP stays up.
    let response = set_lan(&http, &base, manage_token, false).await;
    assert_eq!(response.status(), 200);
    let status = json_body(response).await;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["listening"], false);
    assert_eq!(status["port"], Value::Null);
    let failure = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap()
        .get(format!("{lan_base}/api/meta"))
        .send()
        .await;
    assert!(
        failure.is_err(),
        "LAN port must stop accepting after disable"
    );
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base}/api/node/status"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let node_status = json_body(response).await;
    assert_eq!(node_status["lan_enabled"], false);

    // Enable again, then restart: persisted 1 restores listening on boot.
    let response = set_lan(&http, &base, manage_token, true).await;
    assert_eq!(response.status(), 200);
    running.stop().await;

    let (running, ready) = spawn_harness_with(&home, manage_token, &[], &tls_env).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let status = lan_status(&http, &base, manage_token).await;
    assert_eq!(status["enabled"], true);
    assert_eq!(status["listening"], true);
    assert!(status["port"].as_u64().unwrap() > 0);
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["capabilities"]["lan"], true);
    let _ = set_lan(&http, &base, manage_token, false).await;

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cli_lan_flag_forces_managed_lan_side_port_on_loopback_http() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let cert_dir = tempfile::tempdir().unwrap();
    let (cert, key) = write_test_tls(cert_dir.path());
    let tls_env = [
        ("XGRASS_TLS_CERT", cert.to_string_lossy().to_string()),
        ("XGRASS_TLS_KEY", key.to_string_lossy().to_string()),
    ];
    let manage_token = "manage_lan_cli_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness_with(&home, manage_token, &["--lan"], &tls_env).await;
    // Main listener is still plain loopback HTTP for the desktop WebView.
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let status = lan_status(&http, &base, manage_token).await;
    assert_eq!(status["managed_by_cli"], true);
    assert_eq!(status["enabled"], true);
    assert_eq!(status["listening"], true);
    let lan_port = status["port"].as_u64().expect("LAN port") as u16;
    assert_ne!(lan_port, ready.port);

    let response = set_lan(&http, &base, manage_token, false).await;
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "managed_by_cli");

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cli_lan_flag_without_tls_fails_startup() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .arg("--lan")
        .env("XGRASS_MANAGE_TOKEN", "manage_lan_fail_token");
    apply_env(&mut command, &home);
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .expect("process exits")
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("lan_requires_tls"),
        "expected lan_requires_tls in stderr: {stderr}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn key_lookup_storage_failure_is_503_and_recovers_with_same_key() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_lookup_failure_0123456789abcdef012345";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // Valid key works before the fault.
    let response = http
        .get(format!("{base}/api/meta"))
        .header("Origin", "http://localhost:5173")
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|value| value.to_str().ok()),
        Some("http://localhost:5173")
    );

    // Simulate a storage/query failure in the isolated node database.
    let db_path = home.join("data").join("xgrass.db");
    let db = rusqlite::Connection::open(&db_path).unwrap();
    db.execute_batch("ALTER TABLE node_api_keys RENAME TO node_api_keys_unavailable;")
        .unwrap();

    // Lookup failure refuses access with 503 instead of a misleading 401, and
    // never reaches the business handler.
    for path in ["/api/meta", "/api/settings"] {
        let response = http
            .get(format!("{base}{path}"))
            .header("Origin", "http://localhost:5173")
            .bearer_auth(&ready.token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 503, "{path}");
        assert_eq!(
            response
                .headers()
                .get("access-control-allow-origin")
                .and_then(|value| value.to_str().ok()),
            Some("http://localhost:5173"),
            "{path} keeps CORS headers",
        );
        let body = json_body(response).await;
        assert_eq!(body["code"], "auth_unavailable");
        assert!(!body["message"]
            .as_str()
            .unwrap_or("")
            .contains("node_api_keys"));
    }
    // Missing credentials still consult key storage to decide LAN-open vs lock;
    // a lookup failure is 503, not a misleading 401.
    let response = http.get(format!("{base}/api/meta")).send().await.unwrap();
    assert_eq!(response.status(), 503);
    assert_eq!(json_body(response).await["code"], "auth_unavailable");
    // Unknown tokens during storage failure are also unverifiable -> 503.
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 503);

    // Restoring storage makes the exact same key work again (it was never blamed).
    db.execute_batch("ALTER TABLE node_api_keys_unavailable RENAME TO node_api_keys;")
        .unwrap();
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_id"], ready.harness_id);

    // Invalid tokens are ignored on open LAN (relay default does not lock it).
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth("xg_invalid_token_0123456789abcdefghijklmnopqrstuvwxyz")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Lock"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Revoked"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let revoked = json_body(response).await;
    let revoked_token = revoked["token"].as_str().unwrap().to_string();
    let revoked_id = revoked["key"]["id"].as_str().unwrap().to_string();
    let response = http
        .delete(format!("{base}/api/node/keys/{revoked_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&revoked_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth("xg_invalid_token_0123456789abcdefghijklmnopqrstuvwxyz")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    // Permission refusal remains 403.
    let response = http
        .get(format!("{base}/api/node/keys"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_lan_events_work_until_an_ordinary_key_exists() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_open_events_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    let response = http.get(format!("{base}/api/events")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream")));
    drop(response);

    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Lock"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let response = http.get(format!("{base}/api/events")).send().await.unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(json_body(response).await["code"], "unauthorized");

    running.stop().await;
}
