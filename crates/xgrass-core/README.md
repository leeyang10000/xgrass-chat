# xgrass-core

Shared business core for the Tauri desktop shell and the Axum host: one harness conversation, the scheduler, settings/SQLite, and the glue from Apps / Browser / CUA / knowledge base into the harness. Transport stays in the shell.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Depend on this repo with `path` or `git`.

## When to use it

- Build a host that matches the official product: `ChatService`, settings, tasks, built-in apps, event bus.
- If you only need an agent loop or only the Apps platform, **do not** default to this crate. Use [`xgrass-harness`](../xgrass-harness/README.md) or [`xgrass-app`](../xgrass-app/README.md).

## Use from another project

```toml
[dependencies]
xgrass-core = { path = "../xgrass-chat/crates/xgrass-core" }
# or: { git = "<clone URL of this repo>", package = "xgrass-core" }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Minimal host:

```rust
use xgrass_core::{ChatService, Config};

#[tokio::main]
async fn main() -> Result<(), String> {
    std::env::set_var("XGRASS_HOME", "/tmp/xgrass-core-demo");
    let config = Config::from_env()?;
    let service = ChatService::new(config).await?;
    service.start();
    let mut events = service.subscribe();
    // Configure a provider (settings API or UI) before send_user_text.
    let _ = events.recv().await;
    Ok(())
}
```

Success: `xgrass.db` and a default `workspace/` appear under `XGRASS_HOME`; `subscribe()` yields `ChatEvent`. Sending fails until a provider is configured.

Data dirs come from `XGRASS_HOME` / `XGRASS_DATA_DIR` / `XGRASS_WORKDIR`. See [`docs/technical-guide.md`](../../docs/technical-guide.md). Sandboxed execution is `sandbox_host::SandboxedEnv` (`HostFs` / `HostShell` for the harness).

## Features

| Feature | Meaning |
|---|---|
| default | Browser frames use JPEG screencast |
| `browser-webrtc` | Linux image only: GStreamer VP8 WebRTC. Desktop builds leave this off. |
| `kb-synonyms-generator` | Only for `examples/build_kb_synonyms.rs` |

Real browser tests: `cargo test -p xgrass-core --test real_browser -- --ignored` (needs local Edge/Chrome).

## Limits

- Depends on `xgrass-app`, `xgrass-harness`, and `xgrass-sandbox`. Heaviest crate in the workspace.
- No HTTP surface. Embed this crate in-process; expose HTTP with [`xgrass-host`](../xgrass-host/README.md).
- Desktop CUA pins the DeepSeek Harness `cua-mcp` runtime in `vendor/deepseek-cua/`; rebuild it with `scripts/prepare-cua.mjs`.
