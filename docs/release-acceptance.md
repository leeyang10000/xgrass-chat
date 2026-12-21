# Release acceptance record (stage-by-stage)

## 2026-12-21 Xgrass Web FRP（`frp_http_v1`）实现与本地验证

本轮完成 A/B/C/D/E 代码、配置、工作流、fixtures 与文档，并执行可离线检查；
**隔离与预发布尚未通过，生产保持关闭**。详细契约与审批/回滚手册见 `docs/deploy-frp.md`。

| 项目 | 命令/检查 | 结果与边界 |
|---|---|---|
| 离线 Rust | `cargo test --locked -p xgrass-server -p xgrass-host --no-run` | 通过（含 ignored 用例编译） |
| 离线 Rust | `cargo test --locked -p xgrass-server -p xgrass-host` | 通过：host 17 unit + `frp_tunnel` 1 + `http` 1 + contract 6 + `app_proxy` 1；server 3 unit + api 2；MySQL `mysql_` 用例 16 个仍按约定 ignored（0 运行） |
| UI | `pnpm --dir ui test` / `pnpm --dir ui build` | 275 passed / build 通过（可信节点 origin、设备名/重名短尾、连接状态、轮询竞态保护） |
| 协议 fixtures | `contracts/v1/frp_*.json`、`sync_request.json`、`claim_response.json`、`meta.json` | 已冻结；v0.72.1 Login `unchange:false` + 完整 content、NewProxy `UserInfo` 对象、探测/刷新/边缘接口均有样例 |
| 真实互通 | `scripts/frp-integration.sh` | **未执行**：本环境 Docker daemon 不可用；禁止用 mock/`curl -k`/`frps verify` 代替 |
| 补充二进制 wire 检查 | Windows v0.72.1 `frpc verify` / `frps verify` + 本机真实 frps/frpc TLS 登录/NewProxy/NewWorkConn + 临时 Node 插件探针 | 通过：确认新 `frps.toml`/`frpc.toml`（含 `auth.additionalScopes`、强制 TLS + CA/serverName）配置被接受，Login `unchange:false` 完整 content、NewProxy `UserInfo` 对象、NewWorkConn 身份转发与 HTTP vhost 转发可用；**不替代**真实 Server/MySQL/Caddy/两节点 F 验收 |
| Caddy 配置 | 本机 Caddy v2.11.9 `caddy validate --config deploy/docker/Caddyfile --adapter caddyfile`（变量指向 staging 验证值） | 通过（Valid configuration，含 `Caddyfile.site` + `Caddyfile.nodes` 与全局 on-demand ask）；实际容器启动/证书签发仍未执行 |
| 临时 MySQL ignored | 两包 `mysql_` 测试（server 14 + host 2 = 16） | **未执行**：无可用 Docker daemon 启动临时 MySQL 8.4；`--no-run`/`--list` 已确认用例可编译 |
| Compose 渲染 | `docker compose ... config -q`（control / ACR / ACR+frp / node / node+lan / CI，临时 env） | 通过：FRP 仅 `FRP_IP:7000` + loopback `18080:8080`，CI 三条 loopback，节点无端口；无 443/8443。实际容器启动仍未执行 |
| Docker 镜像/冒烟 | `docker-smoke.sh`（已更新端口/证书/frps-entrypoint/Caddy nodes/边缘断言） | **未执行**：Docker daemon 不可用；不得声称通过 |
| 预发布跨网 | 真实可信证书、桌面包、独立 Docker 节点、双设备、SSE/审批/附件/Apps WSS、本机/LAN 回归 | **未执行**，外部环境与审批阻塞 |
| 生产 | DNS/安全组/共享 Caddy 全局选项/发布/开通 | **未批准、未执行**；默认 `XGRASS_FRP_ENABLED=0`、profile 不开 |

本轮新增/关键文件：`crates/xgrass-server/src/{frp,api,store,lib}.rs`、
`crates/xgrass-host/src/{frpc,sync,router,state,keys,lib}.rs`、
`ui/src/{connection,transport,serverClient,components/ConnectionPanel}.tsx`、
`deploy/docker/{frps.toml,compose.control.yaml,compose.frp.yaml,compose.ci.yaml,compose.node.yaml,Caddyfile.nodes,frps-entrypoint.sh}`、
`scripts/{prepare-sidecar.mjs,docker-smoke.sh}`、`src-tauri/{tauri.conf.json,src/sidecar.rs}`、
`.github/workflows/{publish-server.yml,deploy-frp.yml}`、`contracts/v1/*` 与 `docs/deploy-frp.md`。
历史段落中“FRP 协议未实现/互通失败”的记录保留为旧事实；当前代码状态以本节与 `docs/deploy-frp.md` 为准，真实互通结论仍待 F 阶段执行。

Environment: Windows x86_64 (Docker Desktop Linux containers; smoke run with WSL Debian Bash), Rust/Cargo 1.89.0 in image builder / 1.99.1 host, Node 24.14.0 host / 22.24.0 image, pnpm 11.9.0 host / 10.34.10 image, Docker 29.1.3, Docker Compose v2.40.3, Buildx v0.30.1.
All tests used isolated `XGRASS_HOME` / `XGRASS_DATA_DIR` / `XGRASS_WORKDIR`
or TemporaryDirectory data dirs; no real user database or credentials were used.
Docker acceptance used temporary project names, temporary volumes/env files and
local high ports only; no GHCR push, tag or release was performed.

> 历史记录说明：以下 2026-12-19 及更早的 Stage verification / Ordered release
> acceptance checklist / Known limitations 是旧版本（GHCR 自动发布、旧单域 Caddy
> 方案等）当时的历史验收事实，保留原文；它们**不能**作为 2026-12-20 手动 CI、
> ACR 镜像与共享 Caddy 版本的通过证据。本次变更的本地验证、未验证项和上线
> 前置条件见文末“2026-12-20 手动 CI、ACR 与共享 Caddy 变更”。

## Stage verification (commands actually run)

| Stage | Command | Result |
|---|---|---|
| P0 baseline | `pnpm --dir ui test` | 262 passed / 0 failed (incl. new P2/P0 contract tests) |
| P0 baseline | `pnpm run test:builtin-apps` | 20 passed / 0 failed |
| P0 baseline | `cargo test -p xgrass-web -p xgrass-app -p xgrass-core` | app 33+17, core 321 (+1 ignored), web 2 passed |
| P0 contract | `cargo test -p xgrass-host --test contract` | 6 passed (ready/meta/keys/claim/sync/errors/SSE/app-open fixtures) |
| P0 contract | `cargo test -p xgrass-server --test api contract_fixtures_match_server_wire_shapes` | passed |
| P0 contract | `ui/src/transport-contract.test.ts` | passed |
| P1 host | `cargo test -p xgrass-host` | 10 unit (keys/lock/migration/frpc/apps path) + 6 contract + 1 http + 1 sync + 1 app proxy passed |
| P1 host build | `node scripts/prepare-sidecar.mjs` | built dev sidecar into `target/debug` and `src-tauri/binaries` |
| P1 acceptance | `cargo test -p xgrass-host --test http` | ready/auth/CORS/keys/revoke/SSE close/already_running/revoke-all restart/bootstrap/recovery passed |
| P1 migration | `node_migration_preserves_existing_business_tables_across_two_upgrades` | existing settings/schedules/meta preserved, identity/revision stable across two opens |
| P2 transport | `pnpm --dir ui test` | URL/token headers, error envelopes, binary auth attachment blobs + revoke on switch, SSE UTF-8 split/CRLF/multiline/heartbeat, reconnect backoff, 401 no-retry, fast-switch abort/stale rejection, app RPC mapping passed |
| P2 build | `pnpm --dir ui build` | passed |
| P3 server | `cargo test -p xgrass-server` | 5 unit + 4 integration (incl. exact-origin CORS for Tauri/same-origin) passed |
| P3 acceptance | `cargo test -p xgrass-server --test api` | Argon2id register/login/rate limit, cookie HttpOnly/Secure/SameSite+CSRF, PAT read-only/revocable, one-time expiring enroll, no UUID overwrite, sync revisions/idempotency/conflict/tombstone/no-revive, two-account claim race, offline sync convergence, SPA vs API 404, FRP null when disabled passed |
| P3 host sync | `cargo test -p xgrass-host --test sync` | enroll via management API, initial upload/claim, new/revoked key propagation, Server offline CRUD + restart full convergence passed |
| P4 desktop | `node scripts/prepare-sidecar.mjs` | built `target/debug/xgrass-harness.exe` and wrote `src-tauri/binaries/xgrass-harness-x86_64-pc-windows-msvc.exe` |
| P4 desktop | `cargo check -p xgrass-chat` | passed (warnings only) |
| P4 dependency | `cargo tree -p xgrass-chat` | no `xgrass-core` dependency |
| P5 discovery | `cargo check -p xgrass-chat` + `pnpm --dir ui test` | Rust mDNS browse/verify-TLS commands compile; candidate planning/capability tests pass; no real second LAN host tested |
| P6 apps proxy | `cargo test -p xgrass-host --test app_proxy` | one-time ticket (origin-bound, single use), path-scoped HttpOnly cookie isolation, static UI + host settings + SSE streaming through proxy, PTY create/list + WebSocket proxy snapshot, cookie/WS invalidation on key revoke passed |
| P7 FRP | `cargo test -p xgrass-server frp` / `cargo test -p xgrass-host frpc` | per-node credential issuance/env null default, plugin Login/NewProxy owner binding + cross-node reject, frpc config escaping, expiry logic passed historically; **real v0.72.1 interop failed in F below** |
| A server | `cargo test --locked -p xgrass-server -p xgrass-host` (working tree, 2026-12-19) | host 10 unit + 6 contract + 1 http + 1 sync + 1 app proxy; server 6 unit (incl. bind CLI > valid env > default, invalid env names `XGRASS_SERVER_BIND`, explicit overrides invalid/valid env) + 5 integration (`/health` 200 `{"ok":true}` with/without UI, unknown API JSON 404, protected API 401). Server TLS path now installs aws-lc-rs default provider (same Host fix). |
| B1 downloader | `node --test scripts/fetch-frp.test.mjs` | 10/10 passed: CLI arg errors, default triple names, `--dest` plain names (+`.exe`), `--only`, cache, force, checksum failure no overwrite, retry, non-Windows executable bit |
| B/C images | `docker buildx build --platform linux/amd64 --load -f deploy/docker/Dockerfile.{server,frps,harness} -t xgrass-local/xgrass-{server,frps,harness}:test .` | all three built: Rust 1.89.0 `--locked` release builds, Node 22.24.0 + pnpm 10.34.10 UI build, FRP v0.72.1 downloader stages; base images pinned by digest |
| C config | `docker compose ... config -q` (control, `--profile frp`, node) + CI override | passed; project names `xgrass-control`/`xgrass-node`, no node ports, CI `!override` replaces ports with loopback 127.0.0.1 high ports and no production port residue; `caddy validate` and `frps verify` passed |
| D smoke | `IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh` (WSL, after rebuilding all three images 2026-12-19) | **passed**: non-root 10001, binary separation, `frps/frpc -v` 0.72.1, `/data` write, control+frps start/healthy, internal `/health` + probe DNS, public `/`, JS asset, favicon, SPA deep link, unknown API 404 JSON, anonymous 401 JSON, public `/internal*`/`/health` 404, internal invalid Login `reject:true`, Server recreate persistence via enroll code, SIGINT stop/restart, offline Harness `/api/meta` 401 JSON + no host ports + SIGINT stop/restart, enroll/status/start same loopback URL on same volume |
| E workflow | `docker run --rm -v "$PWD:/repo" -w /repo rhysd/actionlint:latest` | actionlint passed after `docker tag` before `docker push` in `docker-publish`; PR has no packages write / no GHCR login; `docker-publish` `if` requires push + `needs.docker.outputs.publish`; SHA tags then moving `main`/version tags, no `latest`. Actual remote CI run, GHCR push, pull and package visibility **not verified** |
| F FRP gate | pinned v0.72.1 isolated Docker network: real frps + Server plugin + Host TLS/enroll/sync/frpc + temp CA/cert | **FAILED/BLOCKED**: Host frpc login rejected by frps (`token in login doesn't match token from configuration`); actual NewProxy `UserInfo` object rejected `reject:true`; see `docs/deploy-frp.md`; no protocol change made; FRP remains default off |
| F side finding | Host/Server TLS start | rustls provider ambiguity panic fixed by installing aws-lc-rs default provider in `start_host` and the Server TLS path; real TLS `/api/meta` returned 401 during F repro; images rebuilt and D re-run passed |
| P8 UI | `pnpm --dir ui build` | connection gate/panel, login/claim/key management/launch-ticket AppPane compiled |
| Final | `cargo fmt --all -- --check` | passed |
| Final | `cargo check --workspace --all-targets` | passed on Windows host |
| Final | `cargo test --workspace` | passed (pre-create `target/session-tests` as CI does; otherwise the pre-existing harness session lease tests fail with no writable directory) |
| Final | `cargo test -p xgrass-web -p xgrass-app -p xgrass-core` | app 33+17, core 321 passed / 1 ignored, web 2 passed |
| Final | `cargo test -p xgrass-host -p xgrass-server` | host 10 unit + 6 contract + 1 http + 1 sync + 1 app proxy; server 5 unit + 4 api (incl. CORS) passed |
| Final | `cargo tree -p xgrass-chat` | no `xgrass-core` dependency |
| Final | `pnpm run tauri:build:win` | passed: `beforeBuildCommand` prepared release sidecar + UI, built `target/release/xgrass-chat.exe`, produced `target/release/bundle/nsis/xgrass-chat_0.1.0_x64-setup.exe` (24.26 MiB) |
| Final | `node scripts/fetch-frp.mjs` | script retries/timeout implemented; historical download attempt hit local network timeout (no FRP binaries verified locally) |

`pnpm run tauri:build:win` passed in this environment; installing the NSIS
installer and launching a real installed GUI (plus uninstall/process cleanup)
were **not** run locally. Workspace checks on Linux CI require desktop
WebKit/GTK packages for the Tauri crate; CI `ci.yml` checks non-Tauri workspace
crates and runs host/server tests, and `publish-desktop.yml` has the Tauri Linux
dependencies plus `libdbus-1-dev` for `keyring`.

## Ordered release acceptance checklist

| # | Scenario | Local automated / dev evidence | Real-environment acceptance |
|---|---|---|---|
| ① | Offline clean install & old DB upgrade | Host binary starts without Server; first-run default key + ready handshake; old DB copy migration test passed; Tauri sidecar spawn/ready/meta verification code compiled and tested via host binary; screenshot shortcut one-time seed from `/api/settings` implemented; Windows NSIS bundle built | Packaged install (NSIS/DMG/DEB) and GUI first-run **not run**; only bundle build verified on Windows |
| ② | Two Tauri clients on LAN visit same node | Host TLS bind + mDNS publication code (requires cert/key); client `lan_discover`/`lan_verify` + candidate-plan tests; no key sent to unverified candidates | **Blocked/unverified**: no second Tauri host + TLS certificate pair available |
| ③ | Two accounts claim + Server offline changes recover | Server two-account claim concurrency test; host offline create/rename/revoke then Server restart convergence test passed | Browser UI click-through with real Server session not run; automated account/key flow passed |
| ④ | Cross-network Web via FRP chat/approval/attachment/Apps PTY | FRP issuance/plugin/config/expiry unit tests; Host Apps proxy + SSE + PTY WS tests passed; no fake endpoint when FRP disabled; container smoke passed with FRP default off; local v0.72.1 interop **failed** (frps token mismatch + NewProxy UserInfo shape) | **Blocked/unverified**: compatibility gate failed; no public domain/real certificate/frps/frpc deployment; real HTTPS/WSS chat/approval/attachments/Apps PTY through FRP not run |
| ⑤ | LAN interruption fallback; node switch no history/draft/approval leakage | `planCandidates` order tests; generation abort/stale rejection, SSE cancel on switch, attachment URL revoke on switch; App resets state on connection change; reconnect reload + onReconnected hook | Real network drop between two hosts **not run**; browser/WebView manual fallback not observed |
| ⑥ | Active revoke invalidates HTTP/SSE/WS | Host HTTP test: revoked key gets 401, open SSE closes; Apps proxy test: app cookie rejected and open proxied WebSocket closed on revoke; Server PAT revoke test | Real browser/desktop session with live run not recorded |
| ⑦ | Exit/restart/uninstall leave no child processes | Host graceful shutdown via stdin `shutdown` stops cleanly; Tauri sidecar shutdown writes shutdown line, waits 5s, then bounded process-tree kill only for its own child; second instance rejected `already_running` | Packaged install/uninstall and OS process-list check **not run** (no NSIS artifact) |

## OS build/package matrix

| Platform | Build/package tested | Notes |
|---|---|---|
| Windows (x86_64) | Unit/integration/UI tests, `cargo check -p xgrass-chat`, release sidecar build, and `pnpm run tauri:build:win` NSIS bundle passed (`target/release/bundle/nsis/xgrass-chat_0.1.0_x64-setup.exe`) | Installer install/launch/uninstall and installed-resource/orphan-process check **untested** in this environment |
| macOS (DMG) | Not run | No macOS host in this environment |
| Linux (DEB) | Not run | No Linux host in this environment; CI workflow updated for host/server tests |

## Known limitations / partial completion (not claimed as full delivery)

- Real cross-machine LAN discovery/verification, real FRP tunnel with DNS/TLS,
  and packaged Windows/macOS/Linux installers remain unverified and are tracked
  as external-environment blockers above.
- FRP server-side plugin protocol was implemented and unit-tested against an
  assumed payload shape, but a real pinned `frps`/`frpc` v0.72.1 isolated test
  now shows the Host `frpc` per-node credential does not match the static frps
  auth token and the Server plugin's `NewProxy` user parsing does not accept
  v0.72.1's `UserInfo` object; the compatibility gate is **blocked** and FRP
  remains default off/sample marked experimental (`docs/deploy-frp.md`). No
  public tunnel/DNS/real-certificate/cross-machine acceptance was performed.
- Docker delivery passed **working-tree** local build/Compose/smoke checks and
  workflow syntax (there is no committed target revision that contains the
  Docker/CI inputs yet; a clean checkout of HEAD would be missing
  `deploy/docker/*`, `scripts/docker-smoke.sh`, `scripts/fetch-frp.test.mjs`,
  and the CI docker jobs). Actual GitHub-hosted CI execution, GHCR login/push,
  artifact download and package visibility/pull remain unverified until an
  authorized push/tag event is run. Base image tags/digests are pinned in the
  Dockerfiles and Compose (Caddy/FRP versions recorded in `docs/docker-deploy.md`).
- App iframe session cookie depends on third-party cookie policy in the target
  WebView; automated same-site Web/proxy tests passed, but a packaged WebView2
  and WKWebView cross-site cookie test was not run. If a target WebView blocks
  the cookie, Apps on that platform must be treated as disabled per P6.
- PAT and Mobile are non-blocking; Mobile protocol is a thin notification
  fan-out only (`/v1/devices` + `/v1/harness/notify`, no chat content, Server
  still runs no `ChatService`). FCM is optional and disabled by default without
  runtime credentials.
- No final claim of "three-end delivery" is made; evidence above is the
  reproducible local automated baseline, with real-device/tunnel/packaged steps
  marked blocked/unverified.

## 2026-12-20 手动 CI、ACR 与共享 Caddy 变更（本地验证）

本轮仅完成代码/配置/工作流/测试脚本/文档与本地验证，未 commit/push、未触发
GitHub Actions、未登录 ACR 或 SSH、未切换生产共享边缘、未停止 notes、未重启
生产 Caddy。以下结果只证明本地仓库与隔离 Docker 环境中的行为。执行时 Chat
工作树已含 Docker/CI 改动（HEAD `479728e` 之后未提交），mp 仓仅有
`server/docker/caddy/shared-host/` 改动。

### 本地执行的命令与结果

| 项目 | 命令 | 结果 |
|---|---|---|
| 两仓工作区 | `git -C D:\Projects\xgrass-chat status --short` / `git -C D:\Projects\xgrass-mp status --short` | Chat：已修改 compose/Caddy/CI/docs，新增 `publish-server.yml`、`Caddyfile.site`、`compose.acr.yaml`、`compose.frp.yaml`。mp：修改 shared-host Caddyfile/compose/README，删除 `sites/notes.caddy`，新增 `sites/chat.caddy` |
| 差异检查 | 两仓 `git diff --check` | passed（无空白错误；Git 提示部分文件工作副本 LF 将按 `core.autocrlf` 处理） |
| Shell 语法 | WSL `bash -n scripts/docker-smoke.sh` | passed |
| FRP 下载器测试 | `node --test scripts/fetch-frp.test.mjs` | 10/10 passed |
| 工作流 lint | `docker run --rm -v D:\Projects\xgrass-chat:/repo:ro -w /repo rhysd/actionlint:latest .github/workflows/ci.yml .github/workflows/publish-server.yml` | passed（无输出，exit 0） |
| 工作流结构 | 只读检索 `publish-server.yml` | 仅 `workflow_dispatch`/`contents: read`；tag 校验在 ACR 登录前；`deploy` job `if` 要求 publish 成功且 `inputs.deploy == true`，`environment: production`；无 `ghcr.io`、无 `/xgrass-server:` 发布引用、无 `down -v`、无边缘 `compose up` 回退 |
| Tag 校验 | 本地 Bash 复现 validate 规则（不登录/不推送） | 空值、空白、换行、`bad/tag`、其他 7 位十六进制 SHA 均失败；`latest`、`v1.2.3`、`_ok`、与源提交相同的 SHA7 成功 |
| 三镜像 | 已加载的 `xgrass-local/xgrass-{server,frps,harness}:test` | 本轮 Dockerfile 未改，未重新 build；冒烟使用已 load 镜像，未推送 |
| Docker 冒烟 | WSL `IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh`（WSL 无 node，临时 wrapper 调宿主 Node；CI 用 Node 22） | **passed**：生产 ACR 默认/control+acr 无 `FRP_IP`、overlay 忽略 `SERVER_IMAGE_NAME`、control+acr+frp 仅两条 FRP_IP 映射、缺 IP/`IMAGE_TAG` 失败、node 无端口/无 docker.sock；CI 仅三条 loopback 高端口、server 仅 control、无外部 proxy；双域 Web/API 路由与 404/405/401 JSON；内网 `/health`、无效 Login `reject:true`；Server 重建持久化、SIGINT；离线 Harness 401；localhost 登记/status/启动一致 |
| B 仓 Compose | `D:\Projects\xgrass-mp\server\docker\caddy\shared-host` `docker compose config -q` | passed |
| B 仓边缘校验 | 临时容器只读挂载 B 仓 `Caddyfile`+`sites/`，`caddy validate` 与 `caddy adapt` | **passed**：Valid configuration；adapt 仅 `mp.example.com`、`admin.example.com`、`chat.example.com`、`chat-server.example.com`，无 `notes.example.com`/`localhost`/`NOTES_UPSTREAM` |
| 站点一致性 | A `deploy/docker/Caddyfile.site` 与 B `sites/chat.caddy` | 逐字节一致 LF SHA-256 `a68af969eca9e6589aaf5815a439ad7fb10221abe3cd007213e9d6b4dab72405` |
| 发布脏文件保护 | `.gitignore` / `.dockerignore` / `git ls-files` | `.env.control`、`.env.node`、`.env.release` 未入库；`publish-desktop.yml` 未修改 |

### 未验证项（外部环境/授权阻塞）

- GitHub-hosted `ci.yml` / `publish-server.yml` 实际运行、`production` environment
  审批、Secrets、受保护 ref 与分支保护配置未验证；workflow 需已进入默认分支才可在
  Actions 页面手动触发，本次未 commit/push。
- 阿里云 ACR 三仓（`xgrass-chat-server`、`xgrass-frps`、`xgrass-harness`）预建、
  权限、实际 `docker login`/push/pull/RepoDigest 匹配未验证（禁止本轮推送）。
- SSH/SCP 实际连接、`DEPLOY_FINGERPRINT`、预检真实边缘目录、远端 `caddy validate` /
  `caddy reload`、失败自动回滚和真实 `sites/chat.caddy` 原子替换未在真实服务器执行。
- 真实 HTTPS 证书签发、公网 DNS、共享边缘首次迁移/重建、mp/admin 真实基线与
  notes 手动停止/回报未执行。
- 共享边缘生产 `docker compose up -d --no-deps --force-recreate caddy` 与最终
  `sites/` 清点、旧 notes 发布入口停用/权限撤销由运维在窗口内完成。
- FRP 互通门禁仍失败（见上文 F 及 `docs/deploy-frp.md`），`compose.frp.yaml` +
  `--profile frp` 未做真实端到端隧道/证书验收；共享 Caddy 占 `*:443` 的同机冲突
  也未改变。
- 未在真实浏览器手工验证 Web 登录/CSRF 与节点登记 URL（仅本地 UI/断言与 HTTP 流程）。

## 2026-12-20 Server MySQL 8.4 存储切换（本地验证）

本轮仅将控制面 `xgrass-server` 切到 `sqlx 0.8` + MySQL 8.4，保留 `server-master.key` 文件主密钥与 Harness/Host/Core/App/inbox 的 SQLite WAL；未迁移旧 `server.db`，未 commit/push、未登录 ACR、未触发发布或操作线上库。以下结果仅证明本地隔离 Windows/Docker 环境。

### 实际执行的命令与结果

| 项目 | 命令/范围 | 结果 |
|---|---|---|
| 编译检查 | `cargo check --locked -p xgrass-web -p xgrass-host -p xgrass-server --all-targets` | passed（仅原有 xgrass-core warnings） |
| 依赖树 | `cargo tree --locked -p xgrass-server -e normal` | 无 `rusqlite`/SQLite 驱动；仅 Server 使用 sqlx MySQL/rustls |
| 默认测试 | `cargo test --locked -p xgrass-server -p xgrass-host` | **21 passed / 0 failed / 12 ignored**（Server 11 ignored：store/frp 7 + api 4；Host sync 1 ignored）；CLI 无库负例与 help 离线运行通过 |
| 真库测试发现 | `cargo test --locked -p xgrass-server mysql_ -- --ignored --list` | Server 11 例（store 5、FRP 2、API 4）；`cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --list` Host 1 例；分组无漏跑 |
| 真库 Server | `cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2` | **11 passed / 0 failed**（空库重复打开、哨兵 server.db/WAL 未变、重开解密、缺/损坏密钥拒启、邮箱重音与 ID 大小写、过期/重放/同码同 ID 并发、认领竞争/重试、墓碑/owner、跨节点 token 冲突回滚、FRP 复用/碰撞/插件异常拒绝、PAT 重复撤销、HTTP 完整流程） |
| 真库 Host sync | `cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --test-threads=1` | **1 passed**（同库同密钥目录两次启动重开池，离线 CRUD 与重启收敛） |
| 格式/脚本/工作流 | touched Rust files `rustfmt --check`、`bash -n scripts/docker-smoke.sh`、`docker run ... actionlint ci.yml publish-server.yml`、`git diff --check` | passed |
| 镜像构建 | 从当前源码 `docker buildx build --platform linux/amd64 --load --provenance=false --sbom=false` 构建 `xgrass-local/xgrass-server:test`、`xgrass-frps:test`、`xgrass-harness:test` | 3 张成功；Dockerfile.server 使用 Rust 1.89.0 `--locked` 构建 Server；运行镜像非 root、无 MySQL 客户端运行库 |
| Docker Compose/冒烟 | WSL Bash `IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh`（MySQL 8.4 镜像本地） | **passed**：base/ACR/ACR+override/FRP/CI 预期镜像与双卷/挂载/网络/无 MySQL 宿主端口/依赖健康/应用库 URL/无 root 变量/健康检查断言；缺两种 MySQL 密码等负例；MySQL 健康、Server 重建 CID 变化且 MySQL CID 不变、主密钥哈希一致（不打印）、无 `server.db`、旧码登记成功；SIGINT、离线/在线 Harness、双域路由全部通过 |
| 保卷重建 MySQL | smoke 内独立临时项目重建 MySQL 容器并重建 Server 后登录 | **passed**：MySQL CID 变化、数据卷不变、原账号登录 200 可取回数据；退出清理仅删除随机临时项目/卷 |
| 隔离备份恢复演练 | 本地临时 MySQL 8.4 + 隔离 network/volume：`create-user` 后 `mysqldump --single-transaction --no-tablespaces --routines --events --triggers`（8299 bytes）→ 导入空目标库 + 同一 `server-master.key` 卷 → 新 Server 登录并 `GET /v1/keys` | **passed**：dump 非空，登录 200，keys 200；演练结束清理临时容器/卷/网络 |

### 未验证项（外部环境/授权阻塞）

- GitHub-hosted `ci.yml` 新独立 MySQL job、三平台矩阵、Docker job、`publish-server.yml` 实际运行未触发（未 commit/push）；workflow 已通过本地 actionlint 与结构检查。
- 阿里云 ACR `xgrass/mysql:8.4` 镜像存在性/归属、`docker pull mysql`/digest 校验与推送未验证（禁止本轮登录 ACR/推送）；`compose.acr.yaml` 只通过本地渲染断言。
- SSH/SCP 真实部署、`publish-server.yml` 的 `check-mysql` 成功/缺失失败真实回滚、真实共享边缘 `sites/chat.caddy` 更新未验证；未执行任何首次切换操作。
- 生产旧 SQLite 数据迁移不在范围内（空 MySQL 不含旧数据）；真实生产备份恢复、旧节点重新登记与账号重建需运维在维护窗口另行执行验收。
- Windows 主机外（macOS/Linux 本地 Rust、真实浏览器手工 UI）未在本轮验证；仅完成 Windows Rust 测试与 Linux/amd64 Docker 构建及 WSL Bash 冒烟。
