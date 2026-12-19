# P7 · FRP deployment checklist (per-node HTTPS subdomain)

Pinned FRP version: **v0.72.1** (Apache-2.0, binaries fetched/checked by
`scripts/fetch-frp.mjs`; offline preset path: `src-tauri/binaries/frpc-<triple>[.exe]`
and `frps-<triple>[.exe]`, or `XGRASS_FRPC_PATH`).

## What the code does

- `xgrass-server` issues per-node FRP credentials during `POST /v1/harness/sync`
  only when `XGRASS_FRP_ENABLED=1` and both `XGRASS_FRP_ADDR` and
  `XGRASS_FRP_NODE_DOMAIN_SUFFIX` are configured. Otherwise `frp=null` (never a
  fake available endpoint) and existing `frp_endpoint` is cleared.
- Credentials are random (`xfrp_...`), stored encrypted + digested in
  `harness_frp`, expire after 24 hours and rotate on sync after expiry.
- `POST /internal/frp-plugin` implements the FRP HTTP server plugin:
  - `Login` requires `metas.xgrass_proxy` + `metas.xgrass_credential` matching
    an active per-node credential and returns `user = proxy_name`; otherwise it
    rejects. A shared frps token alone is not sufficient isolation.
  - `NewProxy` requires `proxy_name == user` and that `user` is an issued proxy,
    so another authenticated node cannot claim a different node's subdomain.
- `xgrass-host` receives `{frps_addr,endpoint,proxy_name,credential,expires_at}`,
  writes a private (0600) temp config under `<data_dir>/frp/`, starts `frpc`,
  restarts with backoff on crash, stops on credential expiry/shutdown and
  removes the temp config. `frpc`/`frps` output is discarded, so credentials
  never enter logs.
- Only the public Harness listener is forwarded; local management IPC, the
  private AppGateway and arbitrary local ports are never proxied.

## Deployment manifest (server host)

1. DNS: `*.nodes.example.com` points at the frps host (or per-node CNAMEs
   `xgrass-<id>.nodes.example.com`).
2. Certificates: each node's Harness binds TLS with a certificate valid for its
   node subdomain (for example via certbot DNS-01) on loopback:
   ```bash
   XGRASS_TLS_CERT=/etc/xgrass/node.crt XGRASS_TLS_KEY=/etc/xgrass/node.key \
     xgrass-harness --bind 127.0.0.1 --port 3443
   ```
   (Listen on 3443 with TLS; frpc targets `localPort = 3443`.)
3. `frps.toml` on the Server host (example):
   ```toml
   bindAddr = "0.0.0.0"
   bindPort = 7000
   vhostHTTPSPort = 443
   auth.method = "token"
   auth.token = "<internal-frps-token>"

   [[httpPlugins]]
   name = "xgrass-auth"
   addr = "127.0.0.1:3100"
   path = "/internal/frp-plugin"
   ops = ["Login", "NewProxy"]
   ```
   The plugin endpoint lives on the control-plane listener; restrict port 3100
   to loopback/private network in production. The shared `auth.token` is only
   transport admission; the plugin enforces per-node credential + proxy name.
4. Server environment:
   ```text
   XGRASS_FRP_ENABLED=1
   XGRASS_FRP_ADDR=frps.example.com:7000
   XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
   XGRASS_FRP_PUBLIC_SCHEME=https
   ```
5. Server TLS/reverse proxy for `/v1/*` and the Web SPA uses a certificate for
   the control-plane origin; WSS for Apps goes through the node's HTTPS origin
   (long timeouts, buffering disabled for `/api/events` and `/apps/*`).

## Verification status

- Automated tests cover per-node credential issuance, plugin Login/NewProxy
  authorization and cross-node hijack rejection, frpc config escaping, host
  expiry/restart logic and sync `frp` payload shape.
- A real `frps` + `frpc` + domain/certificate round trip **has not been run in
  this environment** (no domain/certificate/second machine). Treat public
  tunnel enablement as blocked until the acceptance steps in
  `docs/release-acceptance.md` are executed with real binaries and
  certificates. Missing FRP only disables remote reachability; local chat,
  LAN/loopback and Server offline flows are unaffected.
