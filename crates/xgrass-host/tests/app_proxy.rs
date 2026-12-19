//! Apps outward proxy: one-time launch ticket, path-scoped cookie session,
//! streaming proxy and revocation. Uses isolated data directories.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use futures::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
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
        let _ = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        let _ = self.child.start_kill();
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

async fn spawn_harness(home: &Path, manage_token: &str) -> (RunningChild, ReadyInfo) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .env("XGRASS_MANAGE_TOKEN", manage_token)
        .env("XGRASS_HOME", home)
        .env("XGRASS_DATA_DIR", home.join("data"))
        .env("XGRASS_WORKDIR", home.join("work"))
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
        .env_remove("PORT")
        .env_remove("XGRASS_PORT")
        .env_remove("XGRASS_HARNESS_PORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawn harness");
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(_)) = lines.next_line().await {}
    });
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .expect("ready timeout")
        .unwrap()
        .unwrap();
    let ready: ReadyInfo = serde_json::from_str(&first).unwrap();
    let stdin = child.stdin.take();
    (RunningChild { child, stdin }, ready)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn app_open_ticket_cookie_isolation_streaming_and_revocation() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("harness");
    let manage_token = "manage_apps_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // Launch page and script are served without a node key.
    let response = http
        .get(format!("{base}/apps/__launch"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.text().await.unwrap().contains("/apps/__launch.js"));
    let response = http
        .get(format!("{base}/apps/__launch.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .text()
        .await
        .unwrap()
        .contains("xgrass.launch.ticket"));

    // Opening an app requires a node key and rejects disallowed parents.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", "https://evil.example")
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", "http://localhost:5173")
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", "http://localhost:5173")
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    let opened: Value = response.json().await.unwrap();
    let url = opened["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("/apps/release/terminal/"), "url={url}");
    assert!(!url.contains("://"));
    assert_eq!(opened["launch_url"], "/apps/__launch");
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    assert!(ticket.starts_with("lt_"));
    assert!(opened["ticket_expires_at"].as_str().unwrap().ends_with('Z'));
    assert!(opened["app"]["key"] == "release:terminal");

    // The app cannot be fetched without a session cookie.
    let app_path = url.split('#').next().unwrap().to_string();
    let response = http.get(format!("{base}{app_path}")).send().await.unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(
        response.json::<Value>().await.unwrap()["code"],
        "app_session_required"
    );

    // Ticket exchange: wrong parent origin rejected, wrong ticket rejected.
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "https://evil.example"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    // The failed exchange already consumed the one-time ticket.
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    // Open a fresh app instance and exchange it correctly.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", "http://localhost:5173")
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    let opened: Value = response.json().await.unwrap();
    let url = opened["url"].as_str().unwrap().to_string();
    let app_path = url.split('#').next().unwrap().to_string();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let cookie_header = response
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    assert!(cookie_header.contains("HttpOnly"));
    assert!(cookie_header.contains("Path=/apps/release/terminal"));
    assert!(cookie_header.contains("SameSite=Lax"));
    let cookie_pair = cookie_header.split(';').next().unwrap().to_string();
    let exchange_body: Value = response.json().await.unwrap();
    assert_eq!(exchange_body["redirect_url"], url);

    // One-time ticket cannot be redeemed twice.
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    // Session cookie serves this app only, never another app path or API.
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let html = response.text().await.unwrap();
    assert!(html.contains("xterm") || html.contains("<html"));
    let response = http
        .get(format!("{base}/apps/release/library/ui/index.html"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{base}/apps/release/terminal/host/settings"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let settings: Value = response.json().await.unwrap();
    assert!(settings.get("theme").is_some());
    assert!(settings.get("apiKey").is_none());

    // Gateway SSE streams through the proxy unbuffered.
    let response = http
        .get(format!("{base}/apps/release/terminal/host/settings/events"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream")));
    let mut stream = response.bytes_stream();
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("first SSE chunk");
    let chunk = first.expect("stream item").unwrap();
    let text = String::from_utf8_lossy(&chunk);
    assert!(text.contains("event: settings") || text.contains("data:"));

    // WebSocket Upgrade proxying: create a terminal PTY session through the
    // proxied gateway and connect its WebSocket with the app session cookie.
    let pty_access = url
        .split("ptyAccess=")
        .nth(1)
        .and_then(|rest| rest.split(['&', '#']).next())
        .unwrap_or("")
        .to_string();
    assert!(
        !pty_access.is_empty(),
        "terminal open URL carried ptyAccess"
    );
    let response = http
        .post(format!(
            "{base}/apps/release/terminal/pty/sessions?ptyAccess={pty_access}"
        ))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let created_session: Value = response.json().await.unwrap();
    let user_session = created_session["sessionId"]
        .as_str()
        .expect("sessionId in create response")
        .to_string();
    let session = http
        .get(format!(
            "{base}/apps/release/terminal/pty/sessions?view=all&ptyAccess={pty_access}"
        ))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(session.status(), 200);
    let session_json: Value = session.json().await.unwrap();
    assert!(session_json["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["owner"] == "user"));
    let ws_url = format!(
        "ws://127.0.0.1:{}/apps/release/terminal/pty?owner=user&session={user_session}&ptyAccess={pty_access}",
        ready.port
    );
    let mut ws_request = ws_url.as_str().into_client_request().expect("ws request");
    ws_request
        .headers_mut()
        .insert("cookie", format!("{cookie_pair}").parse().unwrap());
    let (mut ws, ws_response) = tokio::time::timeout(
        Duration::from_secs(5),
        tokio_tungstenite::connect_async(ws_request),
    )
    .await
    .expect("ws connect timeout")
    .expect("ws connect through proxy");
    assert_eq!(ws_response.status().as_u16(), 101);
    let first = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("pty snapshot timeout")
        .expect("pty frame")
        .expect("pty message");
    let text = match first {
        tokio_tungstenite::tungstenite::Message::Text(text) => text.to_string(),
        other => panic!("unexpected pty ws message: {other:?}"),
    };
    let first_json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(first_json["type"], "raw_snapshot", "first message: {text}");

    // Revoking the key immediately invalidates existing app sessions.
    let response = http
        .get(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    let keys: Value = response.json().await.unwrap();
    let default_id = keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|key| key["default"] == true)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let response = http
        .delete(format!("{base}/api/node/keys/{default_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    // The already-open proxied WebSocket is closed on key revocation.
    let closed = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            match ws.next().await {
                None => break true,
                Some(Err(_)) => break true,
                Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) => break true,
                Some(Ok(_)) => continue,
            }
        }
    })
    .await;
    assert_eq!(
        closed.ok(),
        Some(true),
        "proxied WebSocket stayed open after revoke"
    );
    let _ = ws.close(None).await;

    running.stop().await;
}
