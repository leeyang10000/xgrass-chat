//! End-to-end Harness <-> Server enrollment and sync checks with isolated data
//! directories. Covers offline edits and restart convergence.

#[path = "../../xgrass-server/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use support::with_mysql_database;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use xgrass_host::ReadyInfo;
use xgrass_server::store::ServerStore;
use xgrass_server::{start_server_with_store, FrpServerConfig, ServerOptions};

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

async fn spawn_harness(
    home: &Path,
    manage_token: &str,
    server_url: &str,
) -> (RunningChild, ReadyInfo) {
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
        .env("XGRASS_SERVER_URL", server_url)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env_remove("PORT")
        .env_remove("XGRASS_PORT")
        .env_remove("XGRASS_HARNESS_PORT")
        .env_remove("XGRASS_TEST_MYSQL_ADMIN_URL")
        .env_remove("XGRASS_SERVER_DATABASE_URL")
        .env_remove("XGRASS_SERVER_MASTER_KEY_FILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawn harness");
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = line;
        }
    });
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(Duration::from_secs(90), lines.next_line())
        .await
        .expect("ready line timeout")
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
        .build()
        .unwrap()
}

async fn wait_for<F, Fut>(label: &str, timeout: Duration, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let started = std::time::Instant::now();
    loop {
        if check().await {
            return;
        }
        if started.elapsed() > timeout {
            panic!("timed out waiting for {label}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires isolated MySQL 8.4"]
async fn mysql_host_enrolls_syncs_claims_and_converges_after_offline_restart() {
    with_mysql_database(|db| async move {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("harness-home");
    let server_data = temp.path().join("server-data");
    let manage_token = "manage_sync_token_0123456789abcdef0123456789";

    let store = Arc::new(
        ServerStore::open_url(db.url(), &server_data)
            .await
            .unwrap(),
    );
    let server = start_server_with_store(
        ServerOptions {
            port: Some(0),
            data_dir: Some(server_data.clone()),
            ui_dir: None,
            frp: Some(FrpServerConfig::default()),
            ..Default::default()
        },
        store,
    )
    .await
    .unwrap();
    let server_port = server.port;
    let server_base = format!("http://127.0.0.1:{server_port}");
    let http = client();

    // Account for claiming.
    let response = http
        .post(format!("{server_base}/v1/auth/register"))
        .json(&json!({"email": "sync@example.com", "password": "password-sync-123", "client": "desktop"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let user_token = response.json::<Value>().await.unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let (running, ready) = spawn_harness(&home, manage_token, &server_base).await;
    let harness_base = format!("http://127.0.0.1:{}", ready.port);
    let (code, _) = server.state.store.issue_enroll_code(120).await.unwrap();
    let response = http
        .post(format!("{harness_base}/api/node/enroll"))
        .bearer_auth(manage_token)
        .json(&json!({"server_url": server_base, "code": code, "name": "Sync Test Node"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200, "{}", response.text().await.unwrap());

    // Initial sync uploads all business keys, including unclaimed ones.
    wait_for("initial sync key", Duration::from_secs(10), || async {
        let response = http
            .post(format!("{server_base}/v1/keys/claim"))
            .bearer_auth(&user_token)
            .json(&json!({"api_key": ready.token}))
            .send()
            .await
            .unwrap();
        response.status() == 200
    })
    .await;
    let response = http
        .get(format!("{server_base}/v1/keys"))
        .bearer_auth(&user_token)
        .send()
        .await
        .unwrap();
    let listed = response.json::<Value>().await.unwrap();
    assert_eq!(listed["keys"].as_array().unwrap().len(), 1);
    assert_eq!(listed["keys"][0]["token"], ready.token);

    // Create a second key locally: sync uploads it, then it can be claimed.
    let response = http
        .post(format!("{harness_base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Second"}))
        .send()
        .await
        .unwrap();
    let created = response.json::<Value>().await.unwrap();
    let second_token = created["token"].as_str().unwrap().to_string();
    let second_id = created["key"]["id"].as_str().unwrap().to_string();
    wait_for("second key synced", Duration::from_secs(10), || async {
        let response = http
            .post(format!("{server_base}/v1/keys/claim"))
            .bearer_auth(&user_token)
            .json(&json!({"api_key": second_token}))
            .send()
            .await
            .unwrap();
        response.status() == 200
    })
    .await;

    // Revoke it locally: sync propagates the tombstone.
    let response = http
        .delete(format!("{harness_base}/api/node/keys/{second_id}"))
        .bearer_auth(manage_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    wait_for(
        "revoked key removed from server list",
        Duration::from_secs(10),
        || async {
            let response = http
                .get(format!("{server_base}/v1/keys"))
                .bearer_auth(&user_token)
                .send()
                .await
                .unwrap();
            let body = response.json::<Value>().await.unwrap();
            body["keys"]
                .as_array()
                .unwrap()
                .iter()
                .all(|key| key["id"] != second_id.as_str())
        },
    )
    .await;

    // Server goes offline: local CRUD still works, changes queue by revision.
    server.stop().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let response = http
        .post(format!("{harness_base}/api/node/keys"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Offline"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let offline = response.json::<Value>().await.unwrap();
    let offline_token = offline["token"].as_str().unwrap().to_string();
    let offline_id = offline["key"]["id"].as_str().unwrap().to_string();
    let response = http
        .patch(format!("{harness_base}/api/node/keys/{offline_id}"))
        .bearer_auth(manage_token)
        .json(&json!({"name": "Offline Renamed"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Restart server on the same database and master key directory, reopening
    // a fresh connection pool; harness retries and converges.
    let store = Arc::new(ServerStore::open_url(db.url(), &server_data).await.unwrap());
    let server = start_server_with_store(
        ServerOptions {
            port: Some(server_port),
            data_dir: Some(server_data),
            ui_dir: None,
            frp: Some(FrpServerConfig::default()),
            ..Default::default()
        },
        store,
    )
    .await
    .unwrap();
    let server_base = format!("http://127.0.0.1:{}", server.port);
    wait_for(
        "offline key synced after restart",
        Duration::from_secs(15),
        || async {
            let response = http
                .post(format!("{server_base}/v1/keys/claim"))
                .bearer_auth(&user_token)
                .json(&json!({"api_key": offline_token}))
                .send()
                .await
                .unwrap();
            response.status() == 200
        },
    )
    .await;
    // A pending pre-restart request may carry the earlier offline snapshot;
    // wait for the renamed revision to converge before asserting the final row.
    wait_for(
        "offline key renamed and converged after restart",
        Duration::from_secs(15),
        || async {
            let response = http
                .get(format!("{server_base}/v1/keys"))
                .bearer_auth(&user_token)
                .send()
                .await
                .unwrap();
            if response.status() != 200 {
                return false;
            }
            let body = response.json::<Value>().await.unwrap();
            body["keys"]
                .as_array()
                .unwrap()
                .iter()
                .any(|key| {
                    key["id"] == offline_id.as_str()
                        && key["name"] == "Offline Renamed"
                        && key["token"] == offline_token.as_str()
                })
        },
    )
    .await;
    // Node still has local history/settings database tables after restart.
    assert!(home.join("data/xgrass.db").exists());
    running.stop().await;
    server.stop().await;
    })
    .await;
}
