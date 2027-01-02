//! Real DeepSeek CUA runtime smoke test. Ignored by default.
//!
//! ```text
//! XGRASS_CUA_RUNTIME=<...>/cua-runtime XGRASS_CUA_NODE=<...>/node \
//!   cargo test -p xgrass-core --test real_cua -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use xgrass_harness::cua_mcp::{
    validate_cua_tools, CuaClient, CuaConsentHandler, CuaConsentOutcome,
};

fn runtime_dir() -> Option<PathBuf> {
    let from_env = std::env::var_os("XGRASS_CUA_RUNTIME").map(PathBuf::from);
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("cua-runtime");
    let candidates = from_env.into_iter().chain([workspace]);
    candidates
        .into_iter()
        .find(|dir| dir.join("manifest.json").is_file() && dir.join("launch.mjs").is_file())
}

#[tokio::test]
#[ignore = "needs the prepared cua-runtime and a host Node binary"]
async fn real_cua_runtime_exposes_three_tools_and_resets() {
    let Some(runtime) = runtime_dir() else {
        eprintln!("cua-runtime is not prepared; skipping");
        return;
    };
    let node = std::env::var("XGRASS_CUA_NODE").unwrap_or_else(|_| "node".to_string());
    let root = std::env::temp_dir().join(format!(
        "xgrass-real-cua-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    ));
    let home = root.join("home");
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    let deny: CuaConsentHandler = Arc::new(|_| Box::pin(async { CuaConsentOutcome::Cancel }));
    let client = CuaClient::connect(
        &node,
        &runtime.join("launch.mjs"),
        &home,
        &workspace,
        true,
        false,
        "zh",
        deny,
    )
    .await
    .expect("connect CUA runtime");
    let tools =
        validate_cua_tools(&client.list_tools().await.expect("tools/list")).expect("three tools");
    let mut names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec!["cua_get_api_reference", "cua_reset", "cua_run_code"]
    );
    let reference = client.api_reference().await.expect("api reference");
    assert!(
        reference.contains("cua.getApp"),
        "{}",
        &reference[..reference.len().min(200)]
    );
    let _set = client
        .call_tool(
            "cua_run_code",
            json!({
                "description": "store a variable without calling cua.getApp",
                "code": "globalThis.__realCua = 41; inspect('set')"
            }),
        )
        .await
        .expect("first program");
    let read = client
        .call_tool(
            "cua_run_code",
            json!({
                "description": "read persisted variable",
                "code": "inspect(globalThis.__realCua + 1)"
            }),
        )
        .await
        .expect("second program");
    let text = read
        .iter()
        .filter_map(|block| match block {
            xgrass_harness::llm::ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("42"), "{text}");
    client.reset().await.expect("reset");
    let after = client
        .call_tool(
            "cua_run_code",
            json!({
                "description": "verify reset",
                "code": "inspect(typeof globalThis.__realCua)"
            }),
        )
        .await
        .expect("after reset");
    let after_text = after
        .iter()
        .filter_map(|block| match block {
            xgrass_harness::llm::ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(after_text.contains("undefined"), "{after_text}");
    client
        .shutdown(Duration::from_secs(5))
        .await
        .expect("shutdown");
    let _ = std::fs::remove_dir_all(&root);

    // Keep the server config type in the dependency graph for MCP regression
    // tests without referencing the retired driver server name.
    let _ = BTreeMap::<String, String>::new();
    let _ = Value::Null;
}
