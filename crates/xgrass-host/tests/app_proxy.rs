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

    // Opening an app on an open LAN does not require a node key; the relay
    // default does not lock it.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());

    let created: Value = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "App session"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let session_id = created["key"]["id"].as_str().unwrap();
    let session_token = created["token"].as_str().unwrap();

    // Launch page and script are served without a node key.
    let response = http
        .get(format!("{base}/apps/__launch"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let launch_html = response.text().await.unwrap();
    assert!(launch_html.contains("xgrass.launch.ticket"));
    assert!(launch_html.contains("<script>"));
    assert!(!launch_html.contains("src=\"__launch.js\""));
    assert!(!launch_html.contains("/apps/__launch.js"));
    let response = http
        .get(format!("{base}/apps/__launch.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let launch_script = response.text().await.unwrap();
    assert!(launch_script.contains("xgrass.launch.ticket"));
    assert!(launch_script.contains("credentials: \"same-origin\""));
    assert!(launch_script.contains("prefix + \"/apps/__launch/exchange\""));

    // After a user key exists, opening an app requires a node key.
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

    // Ticket exchange: wrong parent origin rejected without consuming the
    // ticket, so the correct origin can still redeem it once; replay is 401.
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "https://evil.example"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    // Use a revocable device key for the session under test.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(session_token)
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
    assert!(cookie_header.contains("SameSite=None"));
    assert!(cookie_header.contains("Partitioned"));
    assert!(cookie_header.contains("Secure"));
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
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .expect("ui etag")
        .to_string();
    let html = response.text().await.unwrap();
    assert!(html.contains("xterm") || html.contains("<html"));
    let not_modified = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_pair)
        .header("If-None-Match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(not_modified.status(), 304);
    let unauthenticated = http.get(format!("{base}{app_path}")).send().await.unwrap();
    assert_eq!(unauthenticated.status(), 401);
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

    // Per-app UI state: GET/PUT reach the gateway through the cookie-authenticated
    // proxy, stay per app, and are refused without the app session cookie.
    let state_url = format!("{base}/apps/release/terminal/host/state");
    let response = http
        .get(&state_url)
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let state_doc: Value = response.json().await.unwrap();
    assert_eq!(state_doc, json!({"revision": 0, "state": {}}));
    let response = http
        .put(&state_url)
        .header("Cookie", &cookie_pair)
        .json(&json!({"expectedRevision": 0, "set": {"terminal.fontSize": 14}}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let state_doc: Value = response.json().await.unwrap();
    assert_eq!(
        state_doc,
        json!({"revision": 1, "state": {"terminal.fontSize": 14}})
    );
    let response = http
        .put(&state_url)
        .header("Cookie", &cookie_pair)
        .json(&json!({"expectedRevision": 0, "set": {"terminal.fontSize": 16}}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
    let conflict: Value = response.json().await.unwrap();
    assert_eq!(conflict["code"], "conflict");
    assert_eq!(conflict["revision"], 1);
    assert_eq!(conflict["state"]["terminal.fontSize"], 14);
    let response = http.get(&state_url).send().await.unwrap();
    assert_eq!(response.status(), 401, "state needs the app session cookie");
    let response = http
        .put(&state_url)
        .json(&json!({"expectedRevision": 1, "set": {"x": 1}}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{base}/apps/release/library/host/state"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        401,
        "the terminal session cannot reach another app's state"
    );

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
        .delete(format!("{base}/api/node/keys/{session_id}"))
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_no_origin_ticket_is_bound_to_normalized_node_origin() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("harness");
    let manage_token = "manage_apps_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let port = ready.port;
    let http = client();
    let node_host = format!("192.168.77.10:{port}");
    let node_origin = format!("http://192.168.77.10:{port}");

    async fn open_with_host(
        http: &reqwest::Client,
        base: &str,
        token: &str,
        host: &str,
    ) -> reqwest::Response {
        http.post(format!("{base}/api/apps/open"))
            .bearer_auth(token)
            .header("Host", host)
            .json(&json!({"key": "release:terminal"}))
            .send()
            .await
            .unwrap()
    }

    async fn exchange(
        http: &reqwest::Client,
        base: &str,
        host: &str,
        ticket: &str,
        parent_origin: &str,
    ) -> reqwest::Response {
        http.post(format!("{base}/apps/__launch/exchange"))
            .header("Host", host)
            .json(&json!({"ticket": ticket, "parent_origin": parent_origin}))
            .send()
            .await
            .unwrap()
    }

    // 1. Real direct no-Origin open/exchange using a Host outside the default
    // allow-list, then close revokes the app session cookie.
    let response = open_with_host(&http, &base, &ready.token, &node_host).await;
    assert_eq!(response.status(), 200);
    let opened: Value = response.json().await.unwrap();
    let url = opened["url"].as_str().unwrap().to_string();
    let app_path = url.split('#').next().unwrap().to_string();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let response = exchange(&http, &base, &node_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
    let cookie_header = response
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    assert!(cookie_header.contains("HttpOnly"));
    assert!(cookie_header.contains("Path=/apps/release/terminal"));
    let cookie_pair = cookie_header.split(';').next().unwrap().to_string();
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_pair)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    // The candidate origin must not leak into the global allow-list.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", &node_origin)
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:terminal"}))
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

    // 2. Wrong parent origin host is rejected, but the ticket survives for the
    // correct origin; a second exchange of the consumed ticket is rejected.
    let opened: Value = open_with_host(&http, &base, &ready.token, &node_host)
        .await
        .json()
        .await
        .unwrap();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let wrong_origin = format!("http://192.168.77.11:{port}");
    let response = exchange(&http, &base, &node_host, &ticket, &wrong_origin).await;
    assert_eq!(response.status(), 403);
    let response = exchange(&http, &base, &node_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
    let response = exchange(&http, &base, &node_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 401);

    // 3. Exchange request Host must normalize to the same node origin; a wrong
    // Host also leaves the ticket redeemable on the right Host.
    let opened: Value = open_with_host(&http, &base, &ready.token, &node_host)
        .await
        .json()
        .await
        .unwrap();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let other_host = format!("192.168.77.11:{port}");
    let response = exchange(&http, &base, &other_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 403);
    let response = exchange(&http, &base, &node_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());

    // 4. Wrong port in parent_origin is rejected.
    let opened: Value = open_with_host(&http, &base, &ready.token, &node_host)
        .await
        .json()
        .await
        .unwrap();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let wrong_port = format!("http://192.168.77.10:{}", port.wrapping_add(1));
    let response = exchange(&http, &base, &node_host, &ticket, &wrong_port).await;
    assert_eq!(response.status(), 403);

    // 5. Wrong scheme in parent_origin is rejected (listener is HTTP).
    let opened: Value = open_with_host(&http, &base, &ready.token, &node_host)
        .await
        .json()
        .await
        .unwrap();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let wrong_scheme = format!("https://192.168.77.10:{port}");
    let response = exchange(&http, &base, &node_host, &ticket, &wrong_scheme).await;
    assert_eq!(response.status(), 403);

    // 6. Host port mismatch / malformed Host authority is rejected at issuance.
    let bad_port_host = format!("192.168.77.10:{}", port.wrapping_add(1));
    let response = open_with_host(&http, &base, &ready.token, &bad_port_host).await;
    assert_eq!(response.status(), 400);
    let response = open_with_host(
        &http,
        &base,
        &ready.token,
        &format!("evil.example@{node_host}"),
    )
    .await;
    assert_eq!(response.status(), 400);

    // 7. Repeated Origin headers are an invalid header, not a missing one.
    let mut headers = reqwest::header::HeaderMap::new();
    headers.append(
        "Origin",
        reqwest::header::HeaderValue::from_static("http://localhost:5173"),
    );
    headers.append(
        "Origin",
        reqwest::header::HeaderValue::from_static("http://localhost:5173"),
    );
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Host", &node_host)
        .headers(headers)
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);

    // 8. A ticket bound to an explicit Origin cannot switch to the node origin.
    let response = http
        .post(format!("{base}/api/apps/open"))
        .bearer_auth(&ready.token)
        .header("Origin", "http://localhost:5173")
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let opened: Value = response.json().await.unwrap();
    let ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let response = exchange(&http, &base, &node_host, &ticket, &node_origin).await;
    assert_eq!(response.status(), 403);
    let response = http
        .post(format!("{base}/apps/__launch/exchange"))
        .json(&json!({"ticket": ticket, "parent_origin": "http://localhost:5173"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());

    // 9. Launchpad RPC starts the app on the host and issues this client's
    // ticket. It must not broadcast `app-open` (other clients would open the
    // page). The iframe exchanges the RPC ticket.
    let sse_response = http
        .get(format!("{base}/api/events"))
        .bearer_auth(&ready.token)
        .header("Host", &node_host)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_response.status(), 200);
    let mut sse_stream = sse_response.bytes_stream();
    let opened: Value = open_with_host(&http, &base, &ready.token, &node_host)
        .await
        .json()
        .await
        .unwrap();
    let rpc_ticket = opened["launch_ticket"].as_str().unwrap().to_string();
    let saw_app_open = tokio::time::timeout(Duration::from_millis(400), async {
        let mut buf = String::new();
        while let Some(chunk) = sse_stream.next().await {
            buf.push_str(&String::from_utf8_lossy(&chunk.unwrap()));
            for block in buf.split("\n\n") {
                let Some(data) = block.lines().find_map(|line| line.strip_prefix("data: ")) else {
                    continue;
                };
                let Ok(event) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if event.get("type").and_then(Value::as_str) == Some("app-open") {
                    return true;
                }
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(!saw_app_open, "launchpad open must not broadcast app-open");
    let response = exchange(&http, &base, &node_host, &rpc_ticket, &node_origin).await;
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
    let replay = exchange(&http, &base, &node_host, &rpc_ticket, &node_origin).await;
    assert_eq!(replay.status(), 401, "{}", replay.text().await.unwrap());

    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_with_session_id_revokes_only_that_instance_and_keeps_streams_isolated() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("harness");
    let manage_token = "manage_apps_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let base = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    async fn open_and_exchange(
        http: &reqwest::Client,
        base: &str,
        token: &str,
    ) -> (String, String, String) {
        let response = http
            .post(format!("{base}/api/apps/open"))
            .bearer_auth(token)
            .header("Origin", "http://localhost:5173")
            .json(&json!({"key": "release:terminal"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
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
        assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());
        let cookie = response
            .headers()
            .get("set-cookie")
            .and_then(|value| value.to_str().ok())
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let body: Value = response.json().await.unwrap();
        let session_id = body["session_id"]
            .as_str()
            .expect("exchange returns non-credential session_id")
            .to_string();
        assert!(!session_id.is_empty());
        assert!(!cookie.contains(&session_id));
        (app_path, cookie, session_id)
    }

    let (app_path, cookie_one, session_one) = open_and_exchange(&http, &base, &ready.token).await;
    let (_, cookie_two, session_two) = open_and_exchange(&http, &base, &ready.token).await;

    // Both sessions can serve the app and hold an SSE stream.
    let first_stream = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_one)
        .send()
        .await
        .unwrap();
    assert_eq!(first_stream.status(), 200);
    let _ = first_stream.bytes().await.unwrap();
    let second_stream = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_two)
        .send()
        .await
        .unwrap();
    assert_eq!(second_stream.status(), 200);
    let _ = second_stream.bytes().await.unwrap();

    let sse_response = http
        .get(format!("{base}/apps/release/terminal/host/settings/events"))
        .header("Cookie", &cookie_one)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_response.status(), 200);
    let mut sse_stream = sse_response.bytes_stream();
    let first = tokio::time::timeout(Duration::from_secs(5), sse_stream.next())
        .await
        .expect("first SSE chunk");
    assert!(first.is_some());

    // Wrong key/app never revokes another key's or app's session.
    let created: Value = http
        .post(format!("{base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Other app key"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let other_token = created["token"].as_str().unwrap();
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(other_token)
        .json(&json!({"key": "release:terminal", "session_id": session_two}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["revoked"], false);
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:library", "session_id": session_two}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Closing one instance revokes only that session and its stream.
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:terminal", "session_id": session_one}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["revoked"], true);

    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_one)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_two)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let closed = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            match sse_stream.next().await {
                None => break true,
                Some(Err(_)) => break true,
                Some(Ok(chunk)) if chunk.is_empty() => break true,
                Some(Ok(_)) => continue,
            }
        }
    })
    .await;
    assert_eq!(
        closed.ok(),
        Some(true),
        "closing session must end its stream"
    );

    // Unknown or already-used ids are idempotent and never fall back to revoking all.
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:terminal", "session_id": session_one}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["revoked"], false);
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:terminal", "session_id": "asid_unknown"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_two)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Legacy close without session_id keeps its app-wide revoke semantics.
    let response = http
        .post(format!("{base}/api/apps/close"))
        .bearer_auth(&ready.token)
        .json(&json!({"key": "release:terminal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let response = http
        .get(format!("{base}{app_path}"))
        .header("Cookie", &cookie_two)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);

    running.stop().await;
}
