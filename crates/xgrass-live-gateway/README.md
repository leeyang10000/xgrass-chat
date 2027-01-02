# xgrass-live-gateway

Self-hosted signaling gateway for Android Live assist (V2). Default builds are
signaling-only: session tickets, authenticated WSS offer/answer/ICE, and
idempotent revoke. Linux GStreamer media is the optional `media` feature and
is **not** linked from desktop, Windows CI, or Android.

The gateway decrypts media. Do not describe a deployment as end-to-end
encrypted toward the gateway operator.

## Run

```bash
export XGRASS_LIVE_GATEWAY_TOKEN='a-long-random-admin-token'
export XGRASS_LIVE_GATEWAY_BIND='127.0.0.1:8787'
cargo run --locked -p xgrass-live-gateway
```

Place TLS, STUN, TURN, UDP port range, and firewall rules in front of the
process. See `deploy/config.example.toml` and `deploy/docker-compose.yml`.
Contract: [`contracts/live-gateway/v1/README.md`](../../contracts/live-gateway/v1/README.md).

Health check: `GET /health` returns empty 204.
