# xgrass-app

Standalone local Apps platform: manifest validation, release/dev catalogs, install/import/export, process runtime, loopback gateway, and SQLite inbox. It does not depend on `xgrass-core`, `xgrass-harness`, the sandbox, or either shell.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Depend on this repo with `path` or `git`.

## When to use it

- Embed a host that installs, starts, and stops local apps and serves their UI over loopback.
- Parse `app.json` and reject incompatible platform / arch / host versions before install.
- To **author** an Xgrass app, start with [`built-in-skills/app-development/SKILL.md`](../../built-in-skills/app-development/SKILL.md). This README is for embedding the platform.

## Use from another project

```toml
[dependencies]
xgrass-app = { path = "../xgrass-chat/crates/xgrass-app" }
# or: { git = "<clone URL of this repo>", package = "xgrass-app" }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Minimal host:

```rust
use xgrass_app::{AppConfig, AppManager};

#[tokio::main]
async fn main() -> Result<(), xgrass_app::AppError> {
    let config = AppConfig::new("/tmp/xgrass-apps", "/tmp/xgrass-workdir");
    let manager = AppManager::start_with_gateway(config).await?;
    let listed = manager.list();
    println!("apps={} diagnostics={}", listed.apps.len(), listed.diagnostics.len());
    Ok(())
}
```

Success: `start_with_gateway` returns `Ok`, `$release_root/.gateway-port` contains the loopback port, and `list()` sees installed `app/app.json` files.

Chat-host capabilities require implementing `AppHostApi`, `AppPtyHost`, `AppBrowserHost`, and friends, then `attach_*`. `command: "host"` and `host.pty` / `host.browser` / `host.library` / `host.tasks` are trusted built-ins only.

## Layout

```text
$release_root/{id}/app/app.json     # release, visible to every task
$release_root/{id}/data/            # runtime data, never packed
$workdir/tasks/{taskId}/apps/{id}/  # dev, visible only to that task
```

Stable keys are `release:{id}` or `dev:{taskId}:{id}`. Manifest samples and gateway routes: Apps chapter in [`docs/technical-guide.md`](../../docs/technical-guide.md). Contract: [`contracts/v1/README.md`](../../contracts/v1/README.md). Runnable example: [`examples/tasks-app`](../../examples/tasks-app).

## Limits

- Ordinary installs, ZIP import, and dev apps cannot declare `host.*`.
- Built-in apps cannot be uninstalled or exported.
- Inbound messages land in `$release_root/.inbox.db` until a lead drain consumes them.
- Integration tests live in `crates/xgrass-app/tests/platform.rs`.
