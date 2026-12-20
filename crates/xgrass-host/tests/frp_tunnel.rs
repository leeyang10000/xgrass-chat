//! Dedicated FRP tunnel listener checks: separate loopback auth/origin rules,
//! management path exclusion and probe inactivity without a sync challenge.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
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
        let _ = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        let _ = self.child.start_kill();
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

async fn spawn_harness(home: &std::path::Path, manage_token: &str) -> (RunningChild, ReadyInfo, u16) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgrass-harness"));
    command
        .arg("--port")
        .arg("0")
        .arg("--ensure-key")
        .env("XGRASS_MANAGE_TOKEN", manage_token)
        .env("XGRASS_HOME", home)
        .env("XGRASS_DATA_DIR", home.join("data"))
        .env("XGRASS_WORKDIR", home.join("work"))
        .env("XGRASS_BUILTIN_APPS", workspace_root().join("built-in-apps"))
        .env(
            "XGRASS_BUILTIN_SKILLS",
            workspace_root().join("built-in-skills"),
        )
        .env("XGRASS_ALLOWED_ORIGINS", "http://localhost:5173")
        .env("XGRASS_FRP_WEB_ORIGIN", "https://chat.example.com")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env_remove("XGRASS_SERVER_URL")
        .env_remove("XGRASS_FRP_ENABLED")
        .env_remove("PORT")
        .env_remove("XGRASS_PORT")
        .env_remove("XGRASS_HARNESS_PORT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawn xgrass-harness");
    let stdout = child.stdout.take().expect("stdout");
    let stderr = child.stderr.take().expect("stderr");
    let (tunnel_tx, tunnel_rx) = tokio::sync::oneshot::channel::<u16>();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr).lines();
        let mut tx = Some(tunnel_tx);
        while let Ok(Some(line)) = reader.next_line().await {
            if let Some(index) = line.find("dedicated FRP tunnel listener on http://127.0.0.1:") {
                if let Some(tx) = tx.take() {
                    let rest = &line[index + "dedicated FRP tunnel listener on http://127.0.0.1:".len()..];
                    let port = rest
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .and_then(|value| value.parse::<u16>().ok());
                    if let Some(port) = port {
                        let _ = tx.send(port);
                    }
                }
            }
        }
    });
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .expect("ready timeout")
        .unwrap()
        .unwrap();
    let ready: ReadyInfo = serde_json::from_str(&first).unwrap();
    let tunnel_port = tokio::time::timeout(Duration::from_secs(10), tunnel_rx)
        .await
        .expect("tunnel port log timeout")
        .expect("tunnel port not logged");
    let stdin = child.stdin.take();
    (RunningChild { child, stdin }, ready, tunnel_port)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn json_body(response: reqwest::Response) -> Value {
    response.json::<Value>().await.unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dedicated_tunnel_listener_enforces_business_auth_and_exact_origin() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let manage_token = "manage_tunnel_token_0123456789abcdef0123456789";
    let (running, ready, tunnel_port) = spawn_harness(&home, manage_token).await;
    let tunnel = format!("http://127.0.0.1:{tunnel_port}");
    let http = client();

    // No key / wrong key / management or bootstrap credential never authenticate
    // on the dedicated tunnel listener (loopback is not trusted).
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .header("Origin", "https://chat.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(json_body(response).await["code"], "unauthorized");
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .header("Origin", "https://chat.example.com")
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(json_body(response).await["code"], "forbidden_origin");
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .header("Origin", "https://chat.example.com")
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(json_body(response).await["harness_id"], ready.harness_id);

    // Management routes and bootstrap endpoints are excluded from the tunnel.
    for path in [
        "/api/node",
        "/api/node/keys",
        "/api/node/status",
        "/api/node/frp",
    ] {
        let response = http
            .get(format!("{tunnel}{path}"))
            .header("Origin", "https://chat.example.com")
            .bearer_auth(&ready.token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "{path}");
        assert_eq!(json_body(response).await["code"], "not_found");
    }

    // Exact Web Origin is allowed; other origins and wildcard preflight reject.
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .header("Origin", "https://chat.example.com")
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
        Some("https://chat.example.com")
    );
    let response = http
        .get(format!("{tunnel}/api/meta"))
        .header("Origin", "https://evil.example.com")
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert!(response.headers().get("access-control-allow-origin").is_none());
    let response = http
        .request(reqwest::Method::OPTIONS, format!("{tunnel}/api/meta"))
        .header("Origin", "https://chat.example.com")
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|value| value.to_str().ok()),
        Some("https://chat.example.com")
    );
    let response = http
        .request(reqwest::Method::OPTIONS, format!("{tunnel}/api/meta"))
        .header("Origin", "https://evil.example.com")
        .header("Access-Control-Request-Method", "GET")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    // Probe route is inactive without a sync-delivered challenge; it is never
    // exposed on the main listener at all.
    let response = http
        .get(format!("{tunnel}/_xgrass/internal/frp-probe"))
        .header("x-xgrass-frp-challenge", "xfc_notactive")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    let main = format!("http://127.0.0.1:{}", ready.port);
    let response = http
        .get(format!("{main}/_xgrass/internal/frp-probe"))
        .send()
        .await
        .unwrap();
    let main_probe_status = response.status();
    let main_probe_ctype = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let main_probe_body = response.text().await.unwrap_or_default();
    assert!(
        !(main_probe_status == 200
            && main_probe_ctype.contains("application/json")
            && main_probe_body.contains("\"probe\"")),
        "main listener must never expose the internal FRP probe"
    );

    // Local management API still works on the main listener only.
    let response = http
        .get(format!("{main}/api/node/frp"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let status = json_body(response).await;
    assert_eq!(status["authorized"], false);
    assert_eq!(status["running"], false);

    running.stop().await;
}
