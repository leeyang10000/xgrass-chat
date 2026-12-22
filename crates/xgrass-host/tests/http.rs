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
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .env("XGRASS_MANAGE_TOKEN", manage_token);
    apply_env(&mut command, home);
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

    // Unauthenticated and wrong credentials are 401 JSON, never network errors.
    let response = http.get(format!("{base}/api/meta")).send().await.unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(json_body(response).await["code"], "unauthorized");
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth("xg_wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    // Valid key reaches meta with protocol additions.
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
    assert_eq!(keys_list["revision"], 1);
    assert_eq!(keys_list["keys"].as_array().unwrap().len(), 1);
    assert!(keys_list["keys"][0].get("token").is_none());
    let default_id = keys_list["keys"][0]["id"].as_str().unwrap().to_string();

    // Create returns raw token exactly once.
    let response = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Laptop"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let created = json_body(response).await;
    assert_eq!(created["revision"], 2);
    assert_eq!(created["token_once"], true);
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
    assert_eq!(renamed["revision"], 3);

    let response = http
        .delete(format!("{base}/api/node/keys/{laptop_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let revoked = json_body(response).await;
    assert!(revoked["key"]["revoked_at"].is_string());
    assert_eq!(revoked["revision"], 4);
    let response = http
        .delete(format!("{base}/api/node/keys/{laptop_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["revision"], 4);

    // Revoked key is rejected immediately for new requests.
    let response = http
        .get(format!("{base}/api/meta"))
        .bearer_auth(&laptop_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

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
