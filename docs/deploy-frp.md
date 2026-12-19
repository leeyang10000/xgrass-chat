# P7 / Docker · FRP deployment checklist (per-node HTTPS subdomain)

> **当前状态（2026-12-19）：FRP 互通门禁未通过，默认保持关闭。**
> 固定版本 **FRP v0.72.1** 的本地隔离实测发现 Host `frpc`、Server 插件与认证协议存在不兼容；在专项修复并重新验收前，**不要把 `XGRASS_FRP_ENABLED=1` 或 `--profile frp` 用于生产，也不能声称公网隧道可用**。离线/局域网/Server 同步功能不受影响。Docker 镜像与 Compose 交付见 `docs/docker-deploy.md`。

Pinned FRP version: **v0.72.1** (Apache-2.0, binaries fetched/checked by
`scripts/fetch-frp.mjs`; offline preset path: `src-tauri/binaries/frpc-<triple>[.exe]`
and `frps-<triple>[.exe]`, or `XGRASS_FRPC_PATH`). Docker build stages call
`node scripts/fetch-frp.mjs --force --dest /out --only frpc|frps`, verify the
published SHA-256 and install non-root binaries into the harness/frps images.

## What the code currently does

- `xgrass-server` issues per-node FRP credentials during `POST /v1/harness/sync`
  only when `XGRASS_FRP_ENABLED=1` and both `XGRASS_FRP_ADDR` and
  `XGRASS_FRP_NODE_DOMAIN_SUFFIX` are configured. Otherwise `frp=null` (never a
  fake available endpoint) and existing `frp_endpoint` is cleared.
- Credentials are random (`xfrp_...`), stored encrypted + digested in
  `harness_frp`, expire after 24 hours and rotate on sync after expiry.
- `POST /internal/frp-plugin` implements an FRP HTTP server plugin attempt:
  - `Login` reads `metas.xgrass_proxy` + `metas.xgrass_credential` and checks
    them against the active per-node credential.
  - `NewProxy` attempts to require `proxy_name == user` and that the proxy is
    issued.
- `xgrass-host` receives `{frps_addr,endpoint,proxy_name,credential,expires_at}`,
  writes a private (0600) temp config under `<data_dir>/frp/`, starts `frpc`,
  restarts with backoff on crash, stops on credential expiry/shutdown and
  removes the temp config. `frpc`/`frps` output is discarded, so credentials
  never enter Host logs.
- Only the public Harness listener is forwarded; local management IPC, the
  private AppGateway and arbitrary local ports are never proxied.
- The above was written against an assumed plugin protocol and unit-tested with
  synthetic JSON; **it does not match the real v0.72.1 wire contract** (see
  “Compatibility gate result” below).

## Compatibility gate result (fixed v0.72.1, local isolated test)

Test setup: Docker isolated bridge network, pinned `frps` v0.72.1 from the image
with `deploy/docker/frps.toml`, `xgrass-server` with FRP enabled, real Harness
registration + sync, temporary CA and a node certificate for the issued
`xgrass-<id>.nodes.example.com` domain, Host started with TLS on
`127.0.0.1:3443` (it reached `/api/meta` → 401 without credentials), and the
Host-managed `frpc` v0.72.1 spawned after sync.

Observed results (secrets redacted):

1. **Per-node credential vs frps transport auth token mismatch.**
   Host renders `auth.token = <config.credential>` (the per-node `xfrp_...`
   credential) in its `frpc` config. `frps` v0.72.1 verifies `Login` against its
   single configured `auth.token` *after* the Login plugin runs. With a single
   configured frps token the real frps log shows:
   `client login info: ... version [0.72.1] ...` followed by
   `register control error: token in login doesn't match token from configuration`.
   The real Host did launch `frpc` (`frpc: started for proxy ...`) and frps saw
   repeated login attempts, but every login was rejected. Reconnects are not
   success.
2. **Login response modification semantics.**
   v0.72.1's HTTP plugin `Response` contains `reject`, `reject_reason`,
   `unchange`, and `content`; the plugin response type for `Login` is the full
   `LoginContent` (not a top-level `user` field). The current Server returns
   `{"reject":false,"unchange":true,"user":"<proxy_name>"}` for a valid
   credential. The top-level `user` is ignored; `unchange:true` preserves the
   original `LoginMsg` (whose `User` is empty because Host `frpc` does not set
   it), so no authenticated user identity is propagated.
3. **NewProxy user shape.**
   v0.72.1 sends `NewProxyContent.user` as a `UserInfo` object
   (`{"user":"...","metas":{...},"run_id":"..."}`), not a string. Sending the
   actual object shape with a valid credential/proxy to the current plugin
   returns:
   `{"reject":true,"reject_reason":"proxy name is not owned by this authenticated node"}`.
   The current handler treats `content.user` as a string, so every real
   `NewProxy` is rejected.
4. **Other verified points from the v0.72.1 source contract:** plugin `Login`
   runs before server token verification; HTTP plugin requests are
   `POST <addr><path>?version=...&op=...` with JSON `{version,op,content}`;
   `Login`/`NewProxy` responses must keep the plugin `Response` envelope;
   HTTPS proxies use `proxy_type = "https"` and `custom_domains`, and the
   Server issues `https://<proxy_name>.<suffix>` with no port. The current
   proxy name format (`xgrass-<sanitized harness id>`) matches the issued
   domain, but this cannot be exercised end-to-end because Login/NewProxy fail
   first.

Minimal reproduction (local only; no repository secrets):
- Start isolated `frps` v0.72.1 with `deploy/docker/frps.toml` and a dummy
  `XGRASS_FRPS_AUTH_TOKEN`; start `xgrass-server` with
  `XGRASS_FRP_ENABLED=1`, `XGRASS_FRP_ADDR=frps_ip:7000`,
  `XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com`.
- Enroll/sync a node; start Host with TLS and observe frps log
  `token in login doesn't match token from configuration`.
- POST the real `NewProxy` `UserInfo` object shape to
  `http://server:3100/internal/frp-plugin`; observe `reject:true`.
- Internal invalid `Login` returns `reject:true` (covered by
  `scripts/docker-smoke.sh`), but that negative check does not prove interop.

Affected files / decision points (requires a dedicated follow-up; **no FRP
credential/auth/plugin protocol change was made here**):

- `crates/xgrass-host/src/frpc.rs`: frpc uses per-node `config.credential` as
  `auth.token`; needs a decision on transport token vs per-node credential (or
  server-side credential acceptance model).
- `crates/xgrass-server/src/frp.rs`: Login/NewProxy response and `UserInfo`
  parsing must match v0.72.1 plugin contract (`unchange:false` + full content
  when modifying Login; parse object `content.user.user`/metas), and proxy
  ownership/domain binding must be decided without weakening authentication.
- `crates/xgrass-server/src/store.rs`: current `frp_login_allowed` /
  `frp_proxy_owner` model depends on the chosen identity binding.
- `docs/deploy-frp.md` / `deploy/docker/frps.toml`: currently marked
  experimental/not interoperable; auth token must be per-deployment and never
  a committed real value.
- Decision needed: credential distribution + auth model (shared frps transport
  token vs dynamic per-node credentials) and plugin protocol fix scope; do not
  silently relax verification or disable authentication to make tests pass.

## Bare-metal deployment manifest (server host, retained; blocked for public use)

The following bare-metal steps remain for development/reference only. They do
**not** make the current Host/Server FRP implementation interoperable and must
not be presented as a working public deployment until the gate above passes.

1. DNS: `*.nodes.example.com` points at the frps host (or per-node CNAMEs
   `xgrass-<id>.nodes.example.com`). Web (`chat.example.com`) and API
   (`chat-server.example.com`) point at the shared HTTPS edge. Production defaults
   to a single public IP with FRP disabled; the shared edge Caddy owns `*:443`,
   so a second IP on the same host does not by itself resolve the 443 conflict.
2. Certificates: each node's Harness binds TLS with a certificate valid for its
   issued node subdomain (for example via certbot DNS-01) on loopback; prefer a
   separate certificate/key per node and restrict key permissions:
   ```bash
   XGRASS_TLS_CERT=/etc/xgrass/node.crt XGRASS_TLS_KEY=/etc/xgrass/node.key \
     xgrass-harness --bind 127.0.0.1 --port 3443
   ```
   Renewal requires a Harness restart. If the certificate/key paths are absent
   or unreadable, do not start with them; TLS is disabled only for explicit
   offline loopback development.
3. `frps.toml` reference (same structure as `deploy/docker/frps.toml`):
   ```toml
   bindAddr = "0.0.0.0"
   bindPort = 7000
   vhostHTTPSPort = 8443

   auth.method = "token"
   auth.token = "{{ .Envs.XGRASS_FRPS_AUTH_TOKEN }}"

   [[httpPlugins]]
   name = "xgrass-auth"
   addr = "127.0.0.1:3100"
   path = "/internal/frp-plugin"
   ops = ["Login", "NewProxy"]
   ```
   Supply `XGRASS_FRPS_AUTH_TOKEN` from a private environment (never commit a
   real value). A shared frps token alone is **not** node isolation; it is only
   transport admission, but the current incompatibility means even transport
   admission fails with per-node credentials.
   In Docker the plugin address is `server:3100` on the internal compose network;
   in bare metal keep 3100 on loopback/private network.
4. Server environment (experimental; keep disabled until gate passes). The
   Server control plane now requires MySQL 8.4 via `XGRASS_SERVER_DATABASE_URL`
   (pre-created database/account) and keeps `server-master.key` as a separate
   file key; see `docs/docker-deploy.md` for schema/backup details:
   ```text
   XGRASS_SERVER_DATABASE_URL=mysql://xgrass:<url-safe-password>@127.0.0.1:3306/xgrass_chat
   XGRASS_FRP_ENABLED=0   # default; set 1 only after the compatibility gate is fixed and re-tested
   XGRASS_FRP_ADDR=frps.example.com:7000
   XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
   XGRASS_FRP_PUBLIC_SCHEME=https
   ```
   `XGRASS_FRP_ADDR` must be the public/reachable address nodes dial, not an
   internal Compose DNS name. In Docker, experimental FRP host ports live only
   in `deploy/docker/compose.frp.yaml` and still require `--profile frp` plus
   `FRP_IP`; the default control stack needs no `FRP_IP` and exposes no host
   ports. The shared edge Caddy listens on `*:443`, so do not change shared
   port bindings or claim same-host two-IP coexistence; commands and rollback
   rules are in `docs/docker-deploy.md`.
5. Server TLS/reverse proxy uses separate Web (`chat.example.com`) and API
   (`chat-server.example.com`) origins provided by the shared edge Caddy. The
   Web site serves the bundled SPA and same-origin `/v1/*` (cookie/CSRF); the
   API site serves only `/v1/*` and never falls back to SPA. WSS for Apps goes
   through the node's HTTPS origin (long timeouts, buffering disabled for
   `/api/events` and `/apps/*`).

## Verification status

- Historical local container smoke (2026-12-19) passed for non-root images,
  binaries/versions, `frps verify`, `caddy validate`, independent compose
  config, edge rejections, invalid plugin Login rejection, volume persistence,
  offline Harness 401 and enroll/status/start. The updated smoke (2026-12-20)
  additionally checks the dual-domain `Caddyfile.site` through the smoke-only
  HTTP Caddy and its compose config matrix; see `docs/release-acceptance.md`.
  Container startup and invalid Login rejection do **not** prove plugin
  authentication or tunnel interop.
- Local fixed-version v0.72.1 isolated test above: **blocked/failed** at frps
  token verification and NewProxy `UserInfo` shape; public tunnel enablement is
  therefore **not recommended**.
- A real public-domain / real-certificate / cross-machine chat/SSE/Apps WSS
  acceptance (docs/release-acceptance.md item ④) has **not** been run and
  remains blocked. Missing FRP only disables remote reachability; local chat,
  LAN/loopback and Server offline/container flows are unaffected.
