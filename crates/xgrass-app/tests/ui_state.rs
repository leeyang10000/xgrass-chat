//! HTTP-level tests for `GET`/`PUT .../host/state`: the per-app UI state
//! document stored on the harness host under the app's `data/` directory.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::{json, Value};
use xgrass_app::{AppChannel, AppConfig, AppKey, AppManager, TaskContext};

struct Env {
    manager: Arc<AppManager>,
    root: PathBuf,
    port: u16,
    http: reqwest::Client,
}

fn temp_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgrass-ui-state-it-{}-{}-{}",
        label,
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_source(dir: &Path, id: &str, channel: &str) {
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("ui")).unwrap();
    let manifest = json!({
        "id": id,
        "name": format!("App {id}"),
        "version": "0.1.0",
        "description": "ui state test app",
        "icon": "🧪",
        "channel": channel,
        "ui": { "type": "static", "entry": "ui/index.html" }
    });
    std::fs::write(
        app.join("app.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(app.join("ui/index.html"), b"<h1>ui</h1>").unwrap();
}

/// Release apps `stateapp` and `other`, plus dev app `stateapp` of task 7,
/// all started behind one loopback gateway.
async fn env(label: &str) -> Env {
    let root = temp_root(label);
    let manager =
        AppManager::start_with_gateway(AppConfig::new(root.join("home/apps"), root.join("work")))
            .await
            .unwrap();
    for id in ["stateapp", "other"] {
        let source = root.join("src").join(id);
        write_source(&source, id, "release");
        manager
            .install(&source, AppChannel::Release, None)
            .await
            .unwrap();
        manager.start(&AppKey::release(id)).await.unwrap();
    }
    let dev_source = root.join("src/dev-stateapp");
    write_source(&dev_source, "stateapp", "dev");
    manager
        .install(&dev_source, AppChannel::Dev, Some(TaskContext::new(7)))
        .await
        .unwrap();
    manager.start(&AppKey::dev(7, "stateapp")).await.unwrap();
    let port = manager.gateway_port().unwrap();
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    Env {
        manager,
        root,
        port,
        http,
    }
}

impl Env {
    fn release(&self, id: &str) -> String {
        format!(
            "http://127.0.0.1:{}/apps/release/{id}/host/state",
            self.port
        )
    }

    fn dev(&self, task: i64, id: &str) -> String {
        format!(
            "http://127.0.0.1:{}/apps/dev/{task}/{id}/host/state",
            self.port
        )
    }

    fn release_data(&self, id: &str) -> PathBuf {
        self.root.join("home/apps").join(id).join("data")
    }

    fn dev_data(&self, task: i64, id: &str) -> PathBuf {
        self.root
            .join("work/tasks")
            .join(task.to_string())
            .join("apps")
            .join(id)
            .join("data")
    }

    async fn get(&self, url: &str) -> (StatusCode, Value) {
        let response = self.http.get(url).send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn put(&self, url: &str, body: Value) -> (StatusCode, Value) {
        let response = self.http.put(url).json(&body).send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn put_raw(
        &self,
        url: &str,
        body: Vec<u8>,
        content_type: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = self.http.put(url).body(body);
        if let Some(content_type) = content_type {
            request = request.header("content-type", content_type);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn finish(self) {
        self.manager.shutdown().await;
        let _ = std::fs::remove_dir_all(self.root);
    }
}

fn assert_no_leak(env: &Env, body: &Value) {
    let text = body.to_string();
    assert!(!text.contains(env.root.to_str().unwrap()), "{text}");
    assert!(!text.contains("ui-state.json"), "{text}");
}

#[tokio::test]
async fn get_is_empty_then_put_persists_and_survives_an_app_restart() {
    let env = env("basic").await;
    let url = env.release("stateapp");

    let response = env.http.get(&url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert!(response.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("application/json"));
    let body: Value = response.json().await.unwrap();
    assert_eq!(body, json!({ "revision": 0, "state": {} }));
    assert!(
        !env.release_data("stateapp").join("ui-state.json").exists(),
        "GET must not create the file"
    );

    let response = env
        .http
        .put(&url)
        .json(&json!({ "expectedRevision": 0, "set": { "library.viewMode": "grid", "terminal.fontSize": 14 } }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    let body: Value = response.json().await.unwrap();
    assert_eq!(
        body,
        json!({ "revision": 1, "state": { "library.viewMode": "grid", "terminal.fontSize": 14 } })
    );

    // The document lives on the host under the app's data directory.
    let on_disk: Value = serde_json::from_slice(
        &std::fs::read(env.release_data("stateapp").join("ui-state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(on_disk, body);
    let leftovers: Vec<String> = std::fs::read_dir(env.release_data("stateapp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    // Stop and start the app: the state is still there.
    let key = AppKey::release("stateapp");
    env.manager.stop(&key).await.unwrap();
    env.manager.start(&key).await.unwrap();
    let (status, again) = env.get(&url).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again, body);
    env.finish().await;
}

#[tokio::test]
async fn set_and_remove_merge_and_a_stale_revision_returns_the_current_state() {
    let env = env("merge").await;
    let url = env.release("stateapp");
    let (_, first) = env
        .put(
            &url,
            json!({ "expectedRevision": 0, "set": { "a": 1, "b": { "n": [1, 2] }, "c": "keep" } }),
        )
        .await;
    assert_eq!(first["revision"], 1);

    let (status, second) = env
        .put(&url, json!({ "expectedRevision": 1, "set": { "b": "two", "d": null }, "remove": ["a", "missing"] }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        second,
        json!({ "revision": 2, "state": { "b": "two", "c": "keep", "d": null } })
    );

    // `remove` alone and `set` alone are both valid.
    let (status, third) = env
        .put(&url, json!({ "expectedRevision": 2, "remove": ["c"] }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(third["revision"], 3);
    assert!(third["state"].get("c").is_none());

    // A stale revision conflicts and carries the whole current state.
    let (status, conflict) = env
        .put(
            &url,
            json!({ "expectedRevision": 1, "set": { "b": "lost" } }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["code"], "conflict");
    assert!(conflict["message"].is_string());
    assert_eq!(conflict["revision"], 3);
    assert_eq!(conflict["state"], third["state"]);
    // A revision from the future conflicts as well; nothing was written.
    let (status, _) = env
        .put(
            &url,
            json!({ "expectedRevision": 99, "set": { "b": "lost" } }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, current) = env.get(&url).await;
    assert_eq!(current, third);
    env.finish().await;
}

#[tokio::test]
async fn invalid_requests_are_400_and_oversized_ones_are_413_without_leaking_paths() {
    let env = env("validation").await;
    let url = env.release("stateapp");
    let good = json!({ "expectedRevision": 0, "set": { "a": 1 } }).to_string();

    // Content-Type must be application/json (parameters are fine).
    for content_type in [
        None,
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        Some("application/jsonp"),
    ] {
        let (status, body) = env
            .put_raw(&url, good.clone().into_bytes(), content_type)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{content_type:?}");
        assert_eq!(body["code"], "invalid_input");
        assert_no_leak(&env, &body);
    }

    // Malformed or ill-typed bodies.
    for raw in [
        "not json".to_string(),
        "[]".to_string(),
        "[0,{\"a\":1}]".to_string(),
        json!({ "set": { "a": 1 } }).to_string(),
        json!({ "expectedRevision": -1, "set": { "a": 1 } }).to_string(),
        json!({ "expectedRevision": "0", "set": { "a": 1 } }).to_string(),
        json!({ "expectedRevision": 0, "set": [1] }).to_string(),
        json!({ "expectedRevision": 0, "set": { "a": 1 }, "path": "../../x" }).to_string(),
        // nothing to do
        json!({ "expectedRevision": 0 }).to_string(),
        json!({ "expectedRevision": 0, "set": {}, "remove": [] }).to_string(),
        // ambiguous
        json!({ "expectedRevision": 0, "set": { "a": 1 }, "remove": ["a"] }).to_string(),
    ] {
        let (status, body) = env
            .put_raw(&url, raw.clone().into_bytes(), Some("application/json"))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{raw}");
        assert_eq!(body["code"], "invalid_input", "{raw}");
        assert_no_leak(&env, &body);
    }

    // Key shape: ^[A-Za-z0-9._-]{1,64}$ (for both set and remove).
    for bad in ["", "a b", "a/b", "..\\x", "a:b", "键", &"k".repeat(65)] {
        let (status, body) = env
            .put(&url, json!({ "expectedRevision": 0, "set": { bad: 1 } }))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "set {bad:?}");
        assert_eq!(body["code"], "invalid_input");
        let (status, body) = env
            .put(&url, json!({ "expectedRevision": 0, "remove": [bad] }))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "remove {bad:?}");
        assert_eq!(body["code"], "invalid_input");
    }
    let (status, _) = env
        .put(
            &url,
            json!({ "expectedRevision": 0, "set": { "k".repeat(64): 1, "A.b_c-9": 2 } }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "64-char and mixed-charset keys are valid"
    );
    let mut revision = 1u64;

    // Body over 64 KiB -> 413 (even though the JSON itself is well formed).
    let huge =
        json!({ "expectedRevision": revision, "set": { "a": "x".repeat(70_000) } }).to_string();
    let (status, body) = env
        .put_raw(&url, huge.into_bytes(), Some("application/json"))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "payload_too_large");
    assert_no_leak(&env, &body);

    // One value over 4 KiB serialized -> 413; exactly 4 KiB is fine.
    let (status, body) = env
        .put(
            &url,
            json!({ "expectedRevision": revision, "set": { "v": "x".repeat(4095) } }),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "payload_too_large");
    let (status, _) = env
        .put(
            &url,
            json!({ "expectedRevision": revision, "set": { "v": "x".repeat(4094) } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    revision += 1;

    // Whole state over 32 KiB -> 413.
    for index in 0..6 {
        let (status, _) = env
            .put(&url, json!({ "expectedRevision": revision, "set": { format!("big{index}"): "y".repeat(4094) } }))
            .await;
        assert_eq!(status, StatusCode::OK, "big{index}");
        revision += 1;
    }
    let (status, body) = env
        .put(
            &url,
            json!({ "expectedRevision": revision, "set": { "big6": "y".repeat(4094) } }),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "payload_too_large");
    let (_, current) = env.get(&url).await;
    assert_eq!(
        current["revision"], revision,
        "a rejected write changes nothing"
    );

    // More than 128 keys -> 413 (small values, so only the key cap triggers).
    let env2 = self::env("keycap").await;
    let url2 = env2.release("stateapp");
    let many: serde_json::Map<String, Value> =
        (0..129).map(|i| (format!("k{i}"), json!(i))).collect();
    let (status, body) = env2
        .put(&url2, json!({ "expectedRevision": 0, "set": many }))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "payload_too_large");
    let ok: serde_json::Map<String, Value> =
        (0..128).map(|i| (format!("k{i}"), json!(i))).collect();
    let (status, _) = env2
        .put(&url2, json!({ "expectedRevision": 0, "set": ok }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = env2
        .put(
            &url2,
            json!({ "expectedRevision": 1, "set": { "one-more": 1 } }),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    env2.finish().await;
    env.finish().await;
}

#[tokio::test]
async fn corrupt_state_file_reads_as_empty_and_is_replaced_by_the_next_write() {
    let env = env("corrupt").await;
    let url = env.release("stateapp");
    let file = env.release_data("stateapp").join("ui-state.json");
    for garbage in [&b"{broken"[..], b"[1]", b"", b"\xff\xfe"] {
        std::fs::write(&file, garbage).unwrap();
        let (status, body) = env.get(&url).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, json!({ "revision": 0, "state": {} }));
    }
    std::fs::write(&file, b"{broken").unwrap();
    let (status, body) = env
        .put(&url, json!({ "expectedRevision": 0, "set": { "a": 1 } }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "revision": 1, "state": { "a": 1 } }));
    let on_disk: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(on_disk, body);
    env.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_puts_at_the_same_revision_have_exactly_one_winner() {
    let env = env("race").await;
    let url = env.release("stateapp");
    let mut handles = Vec::new();
    for index in 0..8 {
        let http = env.http.clone();
        let url = url.clone();
        handles.push(tokio::spawn(async move {
            let response = http
                .put(&url)
                .json(&json!({ "expectedRevision": 0, "set": { "writer": index } }))
                .send()
                .await
                .unwrap();
            let status = response.status();
            (index, status, response.json::<Value>().await.unwrap())
        }));
    }
    let mut winners = Vec::new();
    let mut conflicts = 0;
    for handle in handles {
        let (index, status, body) = handle.await.unwrap();
        match status {
            StatusCode::OK => winners.push((index, body)),
            StatusCode::CONFLICT => {
                conflicts += 1;
                assert_eq!(body["revision"], 1);
            }
            other => panic!("unexpected status {other}: {body}"),
        }
    }
    assert_eq!(winners.len(), 1);
    assert_eq!(conflicts, 7);
    let (index, body) = &winners[0];
    assert_eq!(body["revision"], 1);
    let (_, current) = env.get(&url).await;
    assert_eq!(current["state"]["writer"], json!(index));
    env.finish().await;
}

#[tokio::test]
async fn release_dev_and_other_apps_have_isolated_documents() {
    let env = env("isolation").await;
    let release = env.release("stateapp");
    let dev = env.dev(7, "stateapp");
    let other = env.release("other");

    let (status, _) = env
        .put(
            &release,
            json!({ "expectedRevision": 0, "set": { "who": "release" } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(env.get(&dev).await.1, json!({ "revision": 0, "state": {} }));
    assert_eq!(
        env.get(&other).await.1,
        json!({ "revision": 0, "state": {} })
    );

    let (status, body) = env
        .put(
            &dev,
            json!({ "expectedRevision": 0, "set": { "who": "dev" } }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["revision"], 1);
    assert_eq!(env.get(&release).await.1["state"]["who"], "release");
    assert_eq!(env.get(&dev).await.1["state"]["who"], "dev");
    assert_eq!(
        env.get(&other).await.1,
        json!({ "revision": 0, "state": {} })
    );

    // Each document sits in its own install root; dev apps live under the task.
    assert!(env.release_data("stateapp").join("ui-state.json").is_file());
    assert!(env.dev_data(7, "stateapp").join("ui-state.json").is_file());
    assert!(!env.release_data("other").join("ui-state.json").exists());
    env.finish().await;
}

#[tokio::test]
async fn routes_follow_host_settings_for_unknown_stopped_apps_and_reject_foreign_origins() {
    let env = env("auth").await;
    let state_url = env.release("stateapp");
    let settings_url = state_url.replace("host/state", "host/settings");

    // Unknown app and stopped app: same status as `host/settings`.
    let unknown_state = env.release("nope");
    let unknown_settings = unknown_state.replace("host/state", "host/settings");
    let settings_status = env
        .http
        .get(&unknown_settings)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(settings_status, StatusCode::NOT_FOUND);
    let (status, body) = env.get(&unknown_state).await;
    assert_eq!(status, settings_status);
    assert_eq!(body["code"], "unknown_app");
    let (status, _) = env
        .put(
            &unknown_state,
            json!({ "expectedRevision": 0, "set": { "a": 1 } }),
        )
        .await;
    assert_eq!(status, settings_status);
    // An id that tries to leave its directory is just an unknown app.
    let traversal = format!(
        "http://127.0.0.1:{}/apps/release/..%2F..%2Fother/host/state",
        env.port
    );
    let (status, _) = env
        .put(
            &traversal,
            json!({ "expectedRevision": 0, "set": { "a": 1 } }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!env.release_data("other").join("ui-state.json").exists());

    env.manager
        .stop(&AppKey::release("stateapp"))
        .await
        .unwrap();
    let settings_status = env.http.get(&settings_url).send().await.unwrap().status();
    assert_eq!(settings_status, StatusCode::CONFLICT);
    let (status, body) = env.get(&state_url).await;
    assert_eq!(status, settings_status);
    assert_eq!(body["code"], "app_stopped");
    let (status, _) = env
        .put(
            &state_url,
            json!({ "expectedRevision": 0, "set": { "a": 1 } }),
        )
        .await;
    assert_eq!(status, settings_status);
    env.manager
        .start(&AppKey::release("stateapp"))
        .await
        .unwrap();

    // A non-loopback Origin or Host is refused with 401 (the same rule the
    // other host capability routes use), and nothing is written.
    for (header, value) in [("origin", "https://evil.example"), ("host", "evil.example")] {
        let response = env
            .http
            .get(&state_url)
            .header(header, value)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "GET {header}");
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");
        let response = env
            .http
            .put(&state_url)
            .header(header, value)
            .json(&json!({ "expectedRevision": 0, "set": { "a": 1 } }))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "PUT {header}");
    }
    assert_eq!(
        env.get(&state_url).await.1,
        json!({ "revision": 0, "state": {} })
    );
    // A loopback Origin (what the iframe and the host proxy send) is accepted.
    let response = env
        .http
        .put(&state_url)
        .header("origin", format!("http://127.0.0.1:{}", env.port))
        .json(&json!({ "expectedRevision": 0, "set": { "a": 1 } }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    env.finish().await;
}

#[tokio::test]
async fn only_get_and_put_are_routed() {
    let env = env("methods").await;
    let url = env.release("stateapp");
    for method in ["POST", "DELETE", "PATCH"] {
        let response = env
            .http
            .request(method.parse().unwrap(), &url)
            .json(&json!({ "expectedRevision": 0, "set": { "a": 1 } }))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{method}"
        );
    }
    assert_eq!(env.get(&url).await.1, json!({ "revision": 0, "state": {} }));
    env.finish().await;
}

#[tokio::test]
async fn export_zip_never_contains_the_ui_state_file() {
    let env = env("export").await;
    let url = env.release("stateapp");
    let (status, _) = env
        .put(&url, json!({ "expectedRevision": 0, "set": { "a": 1 } }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(env.release_data("stateapp").join("ui-state.json").is_file());

    let (_, bytes) = env
        .manager
        .export_bytes(&AppKey::release("stateapp"))
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        names.push(entry.name().unwrap().to_string());
        let mut content = Vec::new();
        entry.read_to_end(&mut content).ok();
        assert!(
            !String::from_utf8_lossy(&content).contains("\"revision\""),
            "{}",
            names.last().unwrap()
        );
    }
    assert!(names.iter().any(|name| name == "app/app.json"), "{names:?}");
    assert!(
        names.iter().all(|name| name.starts_with("app/")
            && !name.contains("data")
            && !name.contains("ui-state")),
        "{names:?}"
    );
    env.finish().await;
}

#[tokio::test]
async fn contract_fixture_matches_the_implemented_wire_shapes() {
    let env = env("fixture").await;
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v1/app_ui_state.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let url = env.release("stateapp");

    // Seed the host-side file with the fixture's GET response, then replay it.
    std::fs::write(
        env.release_data("stateapp").join("ui-state.json"),
        fixture["get_response"].to_string(),
    )
    .unwrap();
    assert_eq!(env.get(&url).await.1, fixture["get_response"]);
    let (status, body) = env.put(&url, fixture["put_request"].clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, fixture["put_response"]);
    let (status, body) = env.put(&url, fixture["put_request"].clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body, fixture["conflict_response"]);
    env.finish().await;
}
