//! Real Playwright MCP smoke test. Ignored by default because it needs a
//! downloaded `@playwright/mcp` package and Chromium build.
//!
//! Run on each platform once:
//! ```text
//! XGRASS_PW_MCP_CLI=<...>/node_modules/@playwright/mcp/cli.js \
//! XGRASS_PW_BROWSERS=<...>/browsers \
//!   cargo test -p xgrass-core --test real_browser -- --ignored --nocapture
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;
use xgrass_core::browser::TaskBrowser;
use xgrass_harness::mcp::{McpServerConfig, McpTransport};

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[tokio::test]
#[ignore = "needs a real @playwright/mcp install and Chromium"]
async fn real_playwright_mcp_lists_and_drives_a_page() {
    let Some(cli) = env("XGRASS_PW_MCP_CLI") else {
        eprintln!("XGRASS_PW_MCP_CLI is not set; skipping");
        return;
    };
    let Some(browsers) = env("XGRASS_PW_BROWSERS") else {
        eprintln!("XGRASS_PW_BROWSERS is not set; skipping");
        return;
    };
    let dir = std::env::temp_dir().join(format!("xgrass-real-browser-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut envs = BTreeMap::new();
    envs.insert("PLAYWRIGHT_BROWSERS_PATH".to_string(), browsers);
    let config = McpServerConfig {
        name: "playwright".into(),
        transport: McpTransport::Stdio {
            command: "node".into(),
            args: vec![
                cli,
                "--isolated".into(),
                "--headless".into(),
                "--output-dir".into(),
                dir.join("browser").to_string_lossy().into_owned(),
                "--block-service-workers".into(),
            ],
            env: envs,
            remove_env: BTreeSet::new(),
            cwd: Some(dir.clone()),
        },
    };
    let browser = TaskBrowser::new(config, 1);
    let names = browser.preload().await.expect("tools/list");
    for wanted in [
        "browser_navigate",
        "browser_snapshot",
        "browser_close",
        "browser_tabs",
    ] {
        assert!(
            names.iter().any(|name| name.ends_with(wanted)),
            "missing {wanted}: {names:?}"
        );
    }
    let manager = browser.manager();
    manager
        .call_tool(
            "playwright",
            "browser_navigate",
            json!({ "url": "data:text/html,<h1>hello-xgrass</h1>" }),
        )
        .await
        .expect("navigate");
    let snapshot = manager
        .call_tool("playwright", "browser_snapshot", json!({}))
        .await
        .expect("snapshot");
    assert!(snapshot.contains("hello-xgrass"), "{snapshot}");
    browser.close().await;
    browser.close().await; // idempotent
    let _ = std::fs::remove_dir_all(dir);
}
