//! Real Cua Driver smoke test. Ignored by default.
//!
//! ```text
//! XGRASS_CUA_DRIVER=<...>/cua-driver cargo test -p xgrass-core \
//!   --test real_cua -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;

use serde_json::json;
use xgrass_harness::mcp::{McpManager, McpServerConfig, McpTransport};

#[tokio::test]
#[ignore = "needs the pinned cua-driver binary and a desktop session"]
async fn real_cua_driver_lists_and_reads_apps() {
    let Some(binary) = std::env::var("XGRASS_CUA_DRIVER")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    else {
        eprintln!("XGRASS_CUA_DRIVER is not set; skipping");
        return;
    };
    let mut envs = BTreeMap::new();
    envs.insert(
        "CUA_DRIVER_PERMISSION_MODE".to_string(),
        "standard".to_string(),
    );
    let config = McpServerConfig {
        name: "cua-driver".into(),
        transport: McpTransport::Stdio {
            command: binary,
            args: vec!["mcp".into(), "--direct".into()],
            env: envs,
            remove_env: Default::default(),
            cwd: None,
        },
    };
    let manager = McpManager::new(vec![config], std::sync::Arc::new(|_| {}))
        .with_timeout(std::time::Duration::from_secs(60));
    let names = manager.load_tools("cua-driver").await.expect("tools/list");
    for wanted in [
        "list_apps",
        "list_windows",
        "get_window_state",
        "get_desktop_state",
    ] {
        assert!(
            names.iter().any(|name| name.ends_with(wanted)),
            "missing {wanted}: {names:?}"
        );
    }
    // The manager is ready even if permissions are not granted; an error here
    // must be a structured tool failure, not a protocol failure.
    match manager
        .call_tool("cua-driver", "list_apps", json!({}))
        .await
    {
        Ok(text) => eprintln!("list_apps ok: {}", &text[..text.len().min(200)]),
        Err(error) => eprintln!("list_apps failed (permissions?): {error}"),
    }
    let _ = manager
        .call_tool("cua-driver", "end_session", json!({}))
        .await;
    manager.shutdown().await;
}
