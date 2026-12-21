//! Native relay default-off, local status API and legacy-FRP non-execution
//! checks with isolated data directories.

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

async fn spawn_harness(home: &std::path::Path, manage_token: &str) -> (RunningChild, ReadyInfo) {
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
        .env("XGRASS_RELAY_WEB_ORIGIN", "https://chat.example.com")
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env_remove("XGRASS_SERVER_URL")
        .env_remove("XGRASS_RELAY_ENABLED")
        .env_remove("XGRASS_FRP_ENABLED")
        .env_remove("XGRASS_FRPC_PATH")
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
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr).lines();
        while let Ok(Some(_)) = reader.next_line().await {}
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
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn json_body(response: reqwest::Response) -> Value {
    response.json::<Value>().await.unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn relay_is_default_off_and_legacy_frp_files_are_never_executed() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().to_path_buf();
    let data = home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    // Forged legacy files and binary must be ignored completely.
    std::fs::write(
        data.join("frp-client.json"),
        r#"{"transport_token":"fake","ca_file":"fake","server_name":"fake"}"#,
    )
    .unwrap();
    std::fs::write(data.join("frpc.exe"), b"not-executable").unwrap();
    let marker = home.join("executed-marker");
    std::fs::write(
        home.join("fake-frpc.cmd"),
        format!("echo executed > \"{}\"", marker.display()),
    )
    .unwrap();

    let manage_token = "manage_relay_token_0123456789abcdef0123456789";
    let (running, ready) = spawn_harness(&home, manage_token).await;
    let main = format!("http://127.0.0.1:{}", ready.port);
    let http = client();

    // Native relay defaults off; status API is management-only.
    let response = http
        .get(format!("{main}/api/node/relay"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let status = json_body(response).await;
    assert_eq!(status["enabled"], false);
    assert_eq!(status["effective"], false);
    assert_eq!(status["status"], "disabled");
    assert_eq!(status["managed_by_env"], false);
    assert!(!status.to_string().contains("xgd_"));
    // Business keys cannot read local management API.
    let response = http
        .get(format!("{main}/api/node/relay"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);

    // Old FRP UI/API routes no longer exist.
    for path in ["/api/node/frp", "/api/node/frp/config"] {
        let response = http
            .get(format!("{main}{path}"))
            .bearer_auth(manage_token)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 404, "{path}");
    }

    // Meta advertises the native relay capability, never legacy FRP.
    let response = http
        .get(format!("{main}/api/meta"))
        .bearer_auth(&ready.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let meta = json_body(response).await;
    assert_eq!(meta["harness_id"], ready.harness_id);
    assert_eq!(meta["capabilities"]["xgrass_relay_v1"], true);
    assert_eq!(meta["capabilities"]["relay"], false);
    assert!(meta["capabilities"].get("frp_http_v1").is_none());
    assert!(meta["capabilities"].get("frp").is_none());

    // Enabling without Server enrollment is rejected with an honest reason.
    let response = http
        .put(format!("{main}/api/node/relay"))
        .bearer_auth(manage_token)
        .json(&serde_json::json!({ "enabled": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
    assert_eq!(json_body(response).await["code"], "enrollment_required");

    // No legacy process or forged binary ran.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!marker.exists());
    let stored = std::fs::read_to_string(data.join("frp-client.json")).unwrap();
    assert!(stored.contains("fake"));

    running.stop().await;
}
