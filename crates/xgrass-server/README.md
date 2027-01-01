# xgrass-server

Self-hosted **control plane**: invite-only accounts, device registration, node join/claim, versioned sync, native relay and remote-access sessions, bans/policy templates/quotas, traffic stats, and admin APIs. **Never runs `ChatService`**. Production browser SPAs are not hosted here.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Required:** MySQL 8.4 via `XGRASS_SERVER_DATABASE_URL`

## When to use it

- Issue accounts, claim nodes, and offer remote access to several clients.
- Do not execute chat, tools, browser, or workspace work here. That always runs on a node ([`xgrass-host`](../xgrass-host/README.md)).

## CLI

Create the database and login role first. When the password is inlined in the URL, use URL-safe characters only.

```bash
export XGRASS_SERVER_DATABASE_URL='mysql://xgrass:<url-safe-password>@127.0.0.1:3306/xgrass_chat'
cargo run -p xgrass-server -- serve          # default 127.0.0.1:3100
cargo run -p xgrass-server -- create-user --email admin@example.com --password 'strong-password' --admin
cargo run -p xgrass-server -- enroll-code --ttl-minutes 30
```

Success:

```bash
curl -fsS http://127.0.0.1:3100/health
# {"ok":true}
```

Routes are `/v1`, `/health`, internal `ask`, and an optional relay ingress. Production browsers come from separate static images; see [`docs/docker-deploy.md`](../../docs/docker-deploy.md).

## HTTP

Contract: [`contracts/v1/README.md`](../../contracts/v1/README.md). The admin web UI uses same-origin cookies and CSRF ([`admin/README.md`](../../admin/README.md)). Native clients call `POST /v1/auth/login` for a revocable Bearer.

```bash
curl -fsS -X POST http://127.0.0.1:3100/v1/auth/login \
  -H 'content-type: application/json' \
  -d '{"email":"you@example.com","password":"<password>","client":"cli"}'
```

Preferred node join is email/password: `xgrass-harness login server --url … --email …`, or Docker `.env.node` fields `XGRASS_SERVER_URL` + `XGRASS_LOGIN_EMAIL` + `XGRASS_LOGIN_PASSWORD`. After login the default `xg_` key is owned by that account. The optional `enroll-code` path does not bind an account; the UI must still claim the key.

## Embed from another Rust project

```toml
[dependencies]
xgrass-server = { path = "../xgrass-chat/crates/xgrass-server" }
# or: { git = "<clone URL of this repo>", package = "xgrass-server" }
```

```rust
use xgrass_server::{start_server, ServerOptions};

#[tokio::main]
async fn main() -> Result<(), String> {
    let server = start_server(ServerOptions {
        port: Some(3100),
        ..ServerOptions::default()
    })
    .await?;
    tokio::signal::ctrl_c().await.ok();
    let _ = server;
    Ok(())
}
```

Startup fails if `XGRASS_SERVER_DATABASE_URL` is missing or not `mysql://`. An empty database creates `server-master.key`. Existing ciphertext without that key refuses to start.

## Limits

- Does not sync provider keys, chat history, or workspaces.
- Relay policy and node consent: [`docs/deploy-relay.md`](../../docs/deploy-relay.md).
- `XGRASS_TEST_MYSQL_ADMIN_URL` is for disposable test databases only. Never point it at production.
