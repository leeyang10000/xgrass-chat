# xgrass-harness

Provider-neutral agent runtime: LLM streaming, tool pipeline, JSONL sessions, turn/step loop, MCP, PTY, jobs, plan/todo, and compaction. Lifecycle is aligned with [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness). No Node runtime.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Depend on this repo with `path` or `git`.

## Name collision

This crate is a **library**. The `xgrass-harness` **binary** is produced by [`xgrass-host`](../xgrass-host/README.md). Depend on this crate to embed an agent loop. Run Host to start an HTTP node.

## When to use it

- Embed one agent loop in your product. You supply the LLM adapter, filesystem/shell, and event sink.
- Reuse the built-in tool pipeline (read/write/edit, glob/grep, bash, image read) and trim it with `BuiltinToolOptions`.
- If you need settings, knowledge base, built-in apps, and SQLite, use [`xgrass-core`](../xgrass-core/README.md) instead.

## Use from another project

```toml
[dependencies]
xgrass-harness = { path = "../xgrass-chat/crates/xgrass-harness" }
xgrass-sandbox = { path = "../xgrass-chat/crates/xgrass-sandbox" }
# or git = "<clone URL of this repo>"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

Create a session and the default tools, then implement `LlmAdapter` / `HostFs` / `HostShell` / `EventSink` and construct `AgentLoop`:

```rust
use xgrass_harness::{
    builtin_pipeline, BuiltinToolOptions, Session, SessionHeader, SessionStoreConfig,
};

fn open_session(root: &str) -> Result<Session, xgrass_harness::SessionError> {
    let config = SessionStoreConfig::new(root);
    let header = SessionHeader::new("demo", Some("/tmp/xgrass-demo".into()));
    Session::create(config, header)
}

fn tools() -> xgrass_harness::ToolPipeline {
    builtin_pipeline(BuiltinToolOptions::platform())
}
```

Success: `Session::create` writes `session.v4.jsonl.zstd` and `session.lock` under `sessions/`; `builtin_pipeline` lists tools such as `read`, `write`, and `bash`. A full turn also needs your `LlmRuntime`, `ProviderRoute`, `ModelProfile`, and `EventSink`. See how `xgrass-core::ChatService` wires those pieces.

Prompt and tool semantics: [`docs/agent-prompts-and-tools.md`](../../docs/agent-prompts-and-tools.md).

## Limits

- Depends on [`xgrass-sandbox`](../xgrass-sandbox/README.md). Trim `BuiltinToolOptions` if you do not want shell/fs by default.
- No HTTP, accounts, or UI. HTTP data plane is Host. Accounts and relay are [`xgrass-server`](../xgrass-server/README.md).
- No crate-level `tests/` directory. Coverage lives in unit tests here and integration tests in core.
