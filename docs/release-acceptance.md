# Release acceptance record (stage-by-stage)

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
- PAT and Mobile are non-blocking; Mobile protocol is reserved only (no project).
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
