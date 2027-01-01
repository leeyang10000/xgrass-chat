# xgrass-host

Harness **data-plane host**: owns one data directory's `ChatService`, serves authenticated HTTP/SSE, and manages node API keys. The binary name is `xgrass-harness`.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Binaries ship on GitHub Release `harness-<tag>` and as the `xgrass-harness` Docker image.

## Name collision

| Name | What it is |
|---|---|
| crate `xgrass-harness` | Agent runtime library |
| command / image `xgrass-harness` | Node process built from **this** crate |
| crate `xgrass-host` | This library plus that binary |

## When to use it

- Run Xgrass as a node: desktop sidecar, local dev, or a long-lived Docker node.
- External clients (Web / iOS / Android / a custom shell) attach with Bearer + `/api/*` + `GET /api/events`.
- Embed the same host in Rust via `start_host`.

A node **can run alone**. Same-host Server, MySQL, and admin UI are not required. Account login and remote relay are optional.

## CLI

```bash
# Default 127.0.0.1:3000. Every business /api route needs a node Bearer token.
cargo run -p xgrass-host --bin xgrass-harness

# Copy the default node key (stdout is the token only).
cargo run -p xgrass-host --bin xgrass-harness -- keys copy

# Optional account join. Omit --password to read XGRASS_LOGIN_PASSWORD.
XGRASS_LOGIN_PASSWORD='…' cargo run -p xgrass-host --bin xgrass-harness -- \
  login server --url https://chat-server.example.com --email you@example.com
```

Other subcommands: `keys list|create|rename|revoke`, `enroll`, `status`, `licenses`. `serve` flags: `--port`, `--bind`, `--lan`, `--tls-cert`/`--tls-key`, `--ui-dir`, `--ensure-key`. Non-loopback or `--lan` requires TLS. The default listener is loopback only.

## HTTP

Shared contract: [`contracts/v1/README.md`](../../contracts/v1/README.md).

```bash
TOKEN="$(cargo run -p xgrass-host --bin xgrass-harness -- keys copy)"
curl -fsS -H "Authorization: Bearer $TOKEN" http://127.0.0.1:3000/api/meta
# SSE: GET /api/events with the same Bearer. Last-Event-ID is supported.
```

Success: `/api/meta` returns `protocol_version: 1` and `capabilities.events === true`. Missing Bearer is `401`. The desktop sidecar uses `--ensure-key` and prints one [`ready.json`](../../contracts/v1/ready.json) line on stdout. Logs go to stderr.

## Embed from another Rust project

```toml
[dependencies]
xgrass-host = { path = "../xgrass-chat/crates/xgrass-host" }
# or: { git = "<clone URL of this repo>", package = "xgrass-host" }
tokio = { version = "1", features = ["rt-multi-thread", "macros", "signal"] }
```

```rust
use xgrass_host::{start_host, HostOptions};

#[tokio::main]
async fn main() -> Result<(), String> {
    let host = start_host(HostOptions {
        port: Some(3000),
        ..HostOptions::default()
    })
    .await?;
    println!("listening on port {}", host.port);
    tokio::signal::ctrl_c().await.ok();
    host.shutdown().await;
    Ok(())
}
```

One process per data directory. A second instance returns `already_running`.

## Docker node

The linux/amd64 image can be deployed on its own. Shortest steps are in the root [README](../../README.md) Docker section ([简体中文](../../docs/readme/README.zh-CN.md)). Full ops notes: [`docs/docker-deploy.md`](../../docs/docker-deploy.md). Default Compose **does not publish host ports**. A healthy container is not the same as a reachable client. Remote access also needs Server policy and node `XGRASS_RELAY_ENABLED=1`; see [`docs/deploy-relay.md`](../../docs/deploy-relay.md).

The image includes Chromium, Node.js, and Python 3. It does not include a desktop session or CUA.

## Limits

- Does not run the control plane. Does not sync provider keys to Server.
- CORS trusts only exact origins in `XGRASS_ALLOWED_ORIGINS`.
- [`xgrass-web`](../xgrass-web/README.md) is the same CLI under another package name, not a second unauthenticated service.
