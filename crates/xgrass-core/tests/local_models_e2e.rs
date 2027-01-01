//! End-to-end Local Models app test through the real ChatService AppManager,
//! gateway, Host API approval bridge and the Python service.
//!
//! Skips cleanly when no Python 3 interpreter is available.

use std::time::Duration;

use serde_json::{json, Value};
use xgrass_core::chat::ChatService;
use xgrass_core::config::{Config, ThinkingLevel};
use xgrass_core::events::ChatEvent;
use xgrass_sandbox::SandboxMode;

fn python_available() -> bool {
    for name in ["python", "python3"] {
        if std::process::Command::new(name)
            .args(["-c", "import sys; assert sys.version_info >= (3, 10)"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

fn config_for(root: &std::path::Path) -> Config {
    let workdir = root.join("work");
    let data = root.join("data");
    std::fs::create_dir_all(&workdir).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    Config {
        provider: "test".into(),
        api_key: None,
        base_url: String::new(),
        model: "test".into(),
        thinking: ThinkingLevel::Off,
        thinking_explicit: false,
        reasoning_efforts: None,
        context_window: None,
        detected_context_window: None,
        permission: SandboxMode::WorkspaceWrite,
        workdir,
        data_dir: data,
        apps_root: Some(root.join("apps")),
        port: 0,
        web_search_provider: String::new(),
        web_search_mode: String::new(),
        web_search_api_key: None,
        browser_enabled: false,
        browser_headless: true,
        browser_executable_path: None,
        cua_enabled: false,
        cua_allow_system_input: false,
        context_size_k: 262,
        http_proxy: None,
        retry_mode: None,
        embedded_root: None,
    }
}

fn write_ready_model(apps_root: &std::path::Path, id: &str) {
    let model_dir = apps_root.join("local-models/data/models").join(id);
    std::fs::create_dir_all(model_dir.join("files")).unwrap();
    std::fs::write(model_dir.join("files/model.gguf"), b"abc").unwrap();
    std::fs::write(
        model_dir.join("manifest.json"),
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "kind": "model",
            "id": id,
            "name": "E2E Model",
            "engine": "llama.cpp",
            "mode": "chat",
            "source": "huggingface",
            "repo": "org/repo",
            "revision": "r1",
            "identity_hash": "a".repeat(64),
            "total_bytes": 3,
            "files": [{
                "role": "main",
                "path": "model.gguf",
                "size": 3,
                "sha256": "b".repeat(64),
                "verification": "sha256",
                "source": "huggingface",
                "repo": "org/repo",
                "revision": "r1",
                "remote_path": "model.gguf"
            }],
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
}

async fn rpc_action(
    http: &reqwest::Client,
    base: &str,
    action: &str,
    body: Value,
) -> (reqwest::StatusCode, Value) {
    let response = http
        .post(format!(
            "{base}/apps/release/local-models/local-models/v1/actions/{action}"
        ))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let value = response.json::<Value>().await.unwrap_or(Value::Null);
    (status, value)
}

async fn wait_for_operation(
    http: &reqwest::Client,
    base: &str,
    operation_id: &str,
    want: &[&str],
) -> Value {
    for _ in 0..150 {
        let (status, payload) = rpc_action(
            http,
            base,
            "operation_status",
            json!({ "operation_id": operation_id }),
        )
        .await;
        if status == reqwest::StatusCode::OK {
            let state = payload["status"].as_str().unwrap_or("");
            if want.contains(&state) {
                return payload;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("operation {operation_id} did not reach {want:?}");
}

async fn next_approval(
    rx: &mut tokio::sync::broadcast::Receiver<ChatEvent>,
) -> (String, String, bool, String) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Ok(ChatEvent::ApprovalAsk {
                request_id,
                tool_name,
                justification,
                rememberable,
                command,
                ..
            })) => {
                assert!(command.is_none());
                assert!(tool_name.contains("Local Models"), "{tool_name}");
                return (request_id, tool_name, rememberable, justification);
            }
            Ok(Ok(_)) => continue,
            Ok(Err(_)) => panic!("event channel closed"),
            Err(_) => panic!("timed out waiting for approval card"),
        }
    }
}

#[test]
fn local_models_app_real_gateway_approval_and_lifecycle() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(local_models_e2e_inner());
    }));
    // The app runtime may keep a blocking process waiter alive after the test
    // body; bound it so failures surface instead of hanging the test runner.
    runtime.shutdown_timeout(Duration::from_millis(500));
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

async fn local_models_e2e_inner() {
    if !python_available() {
        eprintln!("skipping local models e2e test: python is not available");
        return;
    }
    let root = std::env::current_dir()
        .unwrap()
        .join("../../target/test-tmp")
        .join(format!(
            "local-models-e2e-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let service = ChatService::new(config_for(&root)).await.unwrap();
    let mut events = service.subscribe();
    let apps_root = root.join("apps");

    // Seeded built-in app is present, not autostarted, and has static UI.
    let listed = service.apps_list();
    let seeded = listed
        .apps
        .iter()
        .find(|app| app.key == "release:local-models")
        .expect("built-in local-models seeded");
    assert!(seeded.builtin);
    assert_ne!(
        service.apps_get("release:local-models").unwrap().status,
        xgrass_app::AppStatus::Running,
        "autostart: false must not start local-models on host startup"
    );
    let port = service
        .app_gateway_port()
        .expect("gateway port after start");
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap();

    service.apps_start("release:local-models").await.unwrap();

    // Static UI and theme assets are served through the gateway.
    let ui = http
        .get(format!("{base}/apps/release/local-models/ui/ui/index.html"))
        .send()
        .await
        .unwrap();
    assert_eq!(ui.status(), reqwest::StatusCode::OK);
    let html = ui.text().await.unwrap();
    assert!(html.contains("theme.js"));
    assert!(html.contains("app.js"));
    let js = http
        .get(format!("{base}/apps/release/local-models/ui/ui/app.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(js.status(), reqwest::StatusCode::OK);

    // Empty state via real gateway + host identity; no external network needed.
    let state_response = http
        .get(format!(
            "{base}/apps/release/local-models/local-models/v1/state"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(state_response.status(), reqwest::StatusCode::OK);
    let state: Value = state_response.json().await.unwrap();
    let generation1 = state["generation"].as_u64().expect("generation");
    assert!(generation1 > 0);
    assert_eq!(state["models"], json!([]));
    assert_eq!(state["runtimes"], json!([]));
    assert!(!state
        .to_string()
        .contains(&root.to_string_lossy().to_string()));

    // Read-only action via UI proxy.
    let (status, list) = rpc_action(&http, &base, "model_list", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(list["models"], json!([]));

    // Invalid write preflight fails directly with no popup/side effect.
    let (status, error) = rpc_action(&http, &base, "model_download", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(error["code"], "INVALID_ARGUMENTS");

    // MCP route is blocked through UI/service proxies.
    for blocked in [
        format!("{base}/apps/release/local-models/local-models/mcp"),
        format!("{base}/apps/release/local-models/service/mcp"),
        format!("{base}/service/release/local-models/main/mcp"),
    ] {
        let response = http.get(&blocked).send().await.unwrap();
        assert_eq!(
            response.status(),
            reqwest::StatusCode::NOT_FOUND,
            "{blocked}"
        );
    }

    // Real approval flow. Delete waits > 10 seconds to prove the generic
    // approval.request capability has its bounded longer timeout.
    let model1 = "e2e-model-1111111111";
    write_ready_model(&apps_root, model1);
    let started = std::time::Instant::now();
    let (status, accepted) = rpc_action(
        &http,
        &base,
        "model_delete",
        json!({ "model_id": model1, "request_id": "e2e-del-1" }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{accepted}");
    assert!(
        accepted["pending_approval"].as_bool().unwrap(),
        "{accepted}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "business API must return immediately while approval is pending"
    );
    let operation_id = accepted["operation_id"].as_str().unwrap().to_string();
    let (ask_id, tool_name, rememberable, justification) = next_approval(&mut events).await;
    assert!(tool_name.contains("model_delete"), "{tool_name}");
    assert!(!rememberable);
    assert!(justification.contains("E2E Model") || justification.contains("delete"));
    assert!(apps_root
        .join("local-models/data/models")
        .join(model1)
        .is_dir());
    // Deliberately wait longer than the default 10 s gateway Host API timeout.
    tokio::time::sleep(Duration::from_secs(11)).await;
    service.answer_approval(&ask_id, true, false).unwrap();
    let completed = wait_for_operation(
        &http,
        &base,
        &operation_id,
        &["completed", "failed", "denied"],
    )
    .await;
    assert_eq!(completed["status"], "completed", "{completed}");
    assert!(!apps_root
        .join("local-models/data/models")
        .join(model1)
        .is_dir());

    // Denied approval has zero side effects and stable error.
    let model2 = "e2e-model-2222222222";
    write_ready_model(&apps_root, model2);
    let (status, accepted) = rpc_action(
        &http,
        &base,
        "model_delete",
        json!({ "model_id": model2, "request_id": "e2e-del-deny" }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let deny_op = accepted["operation_id"].as_str().unwrap().to_string();
    let (ask_id, _, _, _) = next_approval(&mut events).await;
    service.answer_approval(&ask_id, false, false).unwrap();
    let denied =
        wait_for_operation(&http, &base, &deny_op, &["denied", "failed", "completed"]).await;
    assert_eq!(denied["status"], "denied", "{denied}");
    assert_eq!(denied["error"]["code"], "APPROVAL_DENIED");
    assert!(apps_root
        .join("local-models/data/models")
        .join(model2)
        .is_dir());

    // Same request_id/content while pending shares one card; different
    // content is rejected; repeated completed request is idempotent.
    let (status, accepted) = rpc_action(
        &http,
        &base,
        "model_delete",
        json!({ "model_id": model2, "request_id": "e2e-del-dup" }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    let dup_op = accepted["operation_id"].as_str().unwrap().to_string();
    let (ask_id, _, _, _) = next_approval(&mut events).await;
    let (status, duplicate) = rpc_action(
        &http,
        &base,
        "model_delete",
        json!({ "model_id": model2, "request_id": "e2e-del-dup" }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(duplicate["operation_id"], dup_op);
    // No second card within a short window.
    match tokio::time::timeout(Duration::from_millis(500), events.recv()).await {
        Ok(Ok(ChatEvent::ApprovalAsk { .. })) => {
            panic!("duplicate request opened a second approval card")
        }
        _ => {}
    }
    let (status, conflict) = rpc_action(
        &http,
        &base,
        "model_delete",
        json!({ "model_id": model2, "request_id": "e2e-del-dup", "extra": true }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(conflict["code"], "INVALID_ARGUMENTS");
    service.answer_approval(&ask_id, true, false).unwrap();
    let done = wait_for_operation(&http, &base, &dup_op, &["completed", "failed", "denied"]).await;
    assert_eq!(done["status"], "completed", "{done}");
    assert!(!apps_root
        .join("local-models/data/models")
        .join(model2)
        .is_dir());

    // UI status action reflects shared state after approvals.
    let (status, state_after) = rpc_action(&http, &base, "state", json!({})).await;
    assert_eq!(status, reqwest::StatusCode::OK);
    assert_eq!(state_after["models"], json!([]));

    // Stop removes service and credentials; UI API is no longer reachable.
    service.apps_stop("release:local-models").await.unwrap();
    let stopped = http
        .get(format!(
            "{base}/apps/release/local-models/local-models/v1/state"
        ))
        .send()
        .await
        .unwrap();
    assert_ne!(stopped.status(), reqwest::StatusCode::OK);
    let stopped_probe = http
        .get(format!("{base}/service/release/local-models/main/health"))
        .send()
        .await
        .unwrap();
    assert_ne!(stopped_probe.status(), reqwest::StatusCode::OK);

    // Restart gets a fresh generation; data persisted across stop/start and
    // old operation ids are not readable in the new app generation.
    let model3 = "e2e-model-3333333333";
    write_ready_model(&apps_root, model3);
    service.apps_start("release:local-models").await.unwrap();
    let restarted: Value = http
        .get(format!(
            "{base}/apps/release/local-models/local-models/v1/state"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let generation2 = restarted["generation"].as_u64().expect("generation 2");
    assert!(generation2 > generation1);
    assert_eq!(restarted["models"].as_array().unwrap().len(), 1);
    assert_eq!(restarted["models"][0]["id"], json!(model3));
    let (status, old_op) = rpc_action(
        &http,
        &base,
        "operation_status",
        json!({ "operation_id": dup_op }),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND, "{old_op}");
    assert_eq!(old_op["code"], "NOT_FOUND");

    service.apps_stop("release:local-models").await.unwrap();
    eprintln!("E2E: stopped2");
    service.shutdown_capabilities().await;
    drop(http);
    drop(events);
    drop(service);
    let _ = std::fs::remove_dir_all(&root);
}
