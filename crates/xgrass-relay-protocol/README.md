# xgrass-relay-protocol

Shared wire types, routing policy, and budgets for the native application-layer relay (`xgrass_relay_v1`). No database, UI, server, or host implementation. Both ends of every wire boundary should consume these types.

- **License:** Apache-2.0
- **Rust:** 1.89+
- **Publish:** not on crates.io. Depend on this repo with `path` or `git`.

## When to use it

- Encode and decode control / data messages in a custom relay client or edge proxy.
- Reuse `is_allowed_api_request` instead of writing a second allow-list.
- This crate is **not** a relay service. The control plane is [`xgrass-server`](../xgrass-server/README.md). Node attach is [`xgrass-host`](../xgrass-host/README.md).

## Constants

| Constant | Value | Role |
|---|---|---|
| `PROTOCOL` | `xgrass_relay_v1` | Control `hello`, node sync, capability ads |
| `WS_SUBPROTOCOL` | `xgrass-relay.v1` | WSS subprotocol on control and data |
| `CONTROL_PATH` | `/v1/relay/control` | Control WebSocket |
| `DATA_PATH` | `/v1/relay/data` | Data WebSocket (one-time grant) |
| `HEADER_RELAY_ACCESS` | `x-xgrass-relay-access` | Short-lived visitor ticket |

Fixtures: [`contracts/v1/relay/README.md`](../../contracts/v1/relay/README.md). Deploy and auth: [`docs/deploy-relay.md`](../../docs/deploy-relay.md). Unrelated to FRP.

## Use from another project

```toml
[dependencies]
xgrass-relay-protocol = { path = "../xgrass-chat/crates/xgrass-relay-protocol" }
# or: { git = "<clone URL of this repo>", package = "xgrass-relay-protocol" }
serde_json = "1"
```

Round-trip a control message:

```rust
use xgrass_relay_protocol::{ControlMessage, HelloCapabilities, PROTOCOL};

fn main() -> Result<(), serde_json::Error> {
    let hello = ControlMessage::Hello {
        protocol: PROTOCOL.to_string(),
        policy_epoch: 1,
        capabilities: HelloCapabilities::default(),
    };
    let json = serde_json::to_string(&hello)?;
    let parsed: ControlMessage = serde_json::from_str(&json)?;
    assert_eq!(hello, parsed);
    println!("{json}");
    Ok(())
}
```

Success: `hello` / `welcome` / `reject` round-trip and match `contracts/v1/relay/*.json`. Use `is_allowed_api_request`, `is_allowed_app_request`, and `classify_target`. Do not re-allow a path the policy rejects.

## Limits

- Dependencies are only `serde`, `serde_json`, and `url`. TLS, ticket minting, quotas, and storage are out of scope.
- A third-party relay must use verified TLS, negotiate `xgrass-relay.v1`, and follow the contract reject rules.
- `fixture_tests` read `contracts/v1/relay` from this monorepo. If you vendor the crate, ship those fixtures or skip the tests.
