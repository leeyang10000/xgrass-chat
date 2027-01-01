# xgrass-sandbox

OS-level file fence and process confinement. The three permission modes match DeepSeek Harness so `xgrass-harness` and custom hosts can share the same rules. This crate is not an HTTP server and does not depend on the chat core.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Depend on this repo with `path` or `git`.

## When to use it

- Limit where a model-driven runtime may write on disk.
- On Unix, wrap shell argv with `sandbox-exec` / `bwrap` / `landlock-run`.
- Do not treat this crate as the Xgrass Chat product. Chat, models, and UI live elsewhere.

## Modes

| Mode | Effect |
|---|---|
| `read-only` | Deny every write. Confined commands stay inside the fence. |
| `workspace-write` (default) | Allow the workspace and a private temp dir. Paths outside are denied. |
| `danger-full-access` | Disable both the file fence and process confinement. The caller spawns the command.

A confined mode never silently falls back to an unrestricted run. A missing runner returns `SANDBOX_UNAVAILABLE`.

## Use from another project

```toml
[dependencies]
xgrass-sandbox = { path = "../xgrass-chat/crates/xgrass-sandbox" }
# or: { git = "<clone URL of this repo>", package = "xgrass-sandbox" }
```

Path check:

```rust
use std::path::Path;
use xgrass_sandbox::{Sandbox, SandboxMode};

fn main() -> Result<(), String> {
    let workspace = Path::new("/tmp/xgrass-demo-workspace");
    std::fs::create_dir_all(workspace).map_err(|error| error.to_string())?;
    let sandbox = Sandbox::new(SandboxMode::WorkspaceWrite, workspace)?;

    sandbox.check_write(&workspace.join("notes.md"))?;
    let denied = sandbox.check_write(Path::new("/etc/passwd"));
    assert!(denied.is_err());
    println!("mode={}", sandbox.mode());
    Ok(())
}
```

Success: workspace paths return `Ok(())`; paths outside return an error that contains `file access denied`.

On Unix, wrap argv with `Sandbox::confine` or run a command with `Sandbox::exec`. Windows has no argv wrapper: confined `confine` fails closed instead of spawning an unconfined process.

## Limits

- `XGRASS_SANDBOX_TEMP` overrides the private temp directory.
- This crate only constrains files and processes. It does not audit network, model calls, or secrets.
- For a full agent loop use [`xgrass-harness`](../xgrass-harness/README.md). For chat product types use [`xgrass-core`](../xgrass-core/README.md).
