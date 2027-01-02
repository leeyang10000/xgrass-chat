# Xgrass Chat 技术指南

本文档由仓库根目录的历史 README 迁入，保留原有部署、打包、环境变量、工具、应用平台与数据目录说明。命令默认在仓库根目录运行。产品介绍、界面演示与快速开始见 [English](../README.md) / [简体中文](readme/README.zh-CN.md)。Crate 接入说明为英文，见各 `crates/*/README.md`。

> **勘误（容器 Harness 能力）**：下文个别段落写过「容器 Harness 不含浏览器引擎及 Python/Node 应用运行时」。当前 [`Dockerfile.harness`](../deploy/docker/Dockerfile.harness) 已预装 Debian Chromium、Node.js 与 Python 3，供内置浏览器与已安装应用使用。镜像仍不含桌面环境、CUA（电脑操作）或 VNC。以 [`docker-deploy.md`](docker-deploy.md) 为准。

---

# Xgrass Chat

一条对话、一个 agent、两个壳：

| 壳 / 服务 | 启动 | 传输 |
|---|---|---|
| Harness 数据面 `xgrass-harness` | `cargo run -p xgrass-host --bin xgrass-harness`（或 `pnpm dev`） | 鉴权 Bearer HTTP `/api/*` + fetch SSE `/api/events` |
| 兼容入口 `xgrass-web` | `cargo run -p xgrass-web`（`pnpm dev:web`） | 同一 `xgrass-host` 实现的薄入口，不再是无鉴权第二套服务 |
| Tauri 2 桌面 | `npm run tauri dev` | 自动拉起自有 `xgrass-harness` sidecar，经 HTTP/SSE 连接；本机窗口/托盘/截图/安全存储走 IPC |
| Android 原生客户端 `android/`（Kotlin + Jetpack Compose，主线） | `cd android && ./gradlew :app:assembleDebug` | 原生 Android 客户端（`com.xgrass.chat`），聊天卡片/代码块/任务加载对齐 Tauri/Web |
| iOS 原生客户端 `ios/`（Swift + SwiftUI，iPhone iOS 17+） | `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcodebuild -project ios/XgrassChat.xcodeproj -scheme XgrassChat -configuration Debug -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO` | 原生 iOS 客户端（`com.xgrass.chat.ios`），对齐 Android 主线：手填/局域网/中继、聊天与审批、设置、任务、预览、应用中心与 APNs |
| Server 控制面 `xgrass-server` | 需 MySQL 8.4 `XGRASS_SERVER_DATABASE_URL`，`cargo run -p xgrass-server -- serve` → <http://127.0.0.1:3100> | 邀请制账号、设备登记、认领、版本化同步、原生应用层中继与远程访问会话、黑名单/权限模板/四类配额、流量统计、管理 API `/v1/admin/*`；只提供 `/v1`、`/health`、内部与中继，不内置浏览器 SPA |
| 浏览器 Web / Admin 静态镜像 | `deploy/docker/Dockerfile.web` / `Dockerfile.admin`（`xgrass-chat-web` / `xgrass-chat-admin`） | 仅用 Caddy `:80` 提供构建后的 `ui/dist` / `admin/dist`，不反代 `/v1`；边缘在 `chat.example.com` / `chat-admin.example.com` 同域把 `/v1/*` 反代到 Server、GET/HEAD 反代到静态镜像 |
| 管理后台 `admin/` | `pnpm --dir admin dev`（代理 `/v1` → `127.0.0.1:3100`） | 管理员 Web 控制台（登录、总览、邀请码、用户、设备管理、远程会话、黑名单、权限模板、流量统计、审计日志），生产由独立静态镜像同源托管 |

三端共用 `ui/`（Vite + React 19），管理后台使用独立 `admin/`（React 19 + Vite + Tailwind 4 + Radix + TanStack Router/Query/Table + Zustand）。**桌面 Tauri 仍嵌入同一套 `ui/dist`（`frontendDist: ../ui/dist`）；浏览器 Web/Admin 由独立静态镜像提供，Server 不再托管 SPA。** 数据面与控制面分离：Harness 独立持有数据目录与 `ChatService`，无 Server 时本机与手填直连仍可用；Server 不启动 ChatService，也不同步供应商密钥、聊天或工作区。没有侧边栏、会话列表、任务管理页；提醒只在对话卡片里展开。架构与安全边界见 [`architecture-mapping.md`](architecture-mapping.md)、[`p0-baseline.md`](p0-baseline.md)、[`deploy-relay.md`](deploy-relay.md)、[`docker-deploy.md`](docker-deploy.md)、[`release-acceptance.md`](release-acceptance.md)。聊天拖入 / 预览大小上限见 [`attachment-limits.md`](attachment-limits.md)。

## Docker 快速入口（linux/amd64）

非 root 镜像 `xgrass-server`（本地测试名；生产 ACR 仓库为 `xgrass-chat-server`）、静态 `xgrass-chat-web` / `xgrass-chat-admin` 与节点镜像 `xgrass-harness` 及控制面 Compose 位于 `deploy/docker/`；`xgrass-frps` 等旧 FRP 镜像/入口已删除。节点 Harness 镜像由独立手动 `.github/workflows/publish-harness.yml` 发布到 ACR（`xgrass-harness` 的输入 tag 与 SHA7）并发布 GitHub Release `harness-<tag>`（compose + env 示例 + 各平台二进制），**不随 Server 构建/部署**。控制面数据库使用独立 `mysql:8.4` 服务（base 默认 `mysql:8.4`，生产 ACR overlay 为 `.../xgrass/mysql:8.4`，不跟随 Server tag），控制面数据目录为 `data/server`（主密钥）与 `data/mysql`（生产在 `/root/xgrass-chat/data/`）。完整端口/DNS/证书/备份/升级/首次切换/原生中继说明见 [`docker-deploy.md`](docker-deploy.md) 与 [`deploy-relay.md`](deploy-relay.md)。生产镜像使用仓库变量 `ACR_IMAGE_PREFIX`（`${ACR_IMAGE_PREFIX}/xgrass-chat-server:<tag>`、`${ACR_IMAGE_PREFIX}/xgrass-chat-web:<tag>`、`${ACR_IMAGE_PREFIX}/xgrass-chat-admin:<tag>`、`${ACR_IMAGE_PREFIX}/xgrass-harness:<tag>`；**不得使用或覆盖 mp 的 `xgrass-server` 仓库**）。GitHub Actions 均为手动触发：CI 只本地构建并冒烟、不推送；`publish-server.yml` 校验 tag 后只推送 Server 镜像（输入 tag 与提交 SHA7，去重），默认 `deploy=true`（部署 job 使用受保护 `production` environment，只更新 Server 容器与 Compose/env 模板，不重启 MySQL、不覆盖共享 Caddy、不重建 Web/Admin）；`publish-web.yml` 推送 Web/Admin 静态镜像并可只 `up` web/admin（不重建 Server、不改共享 Caddy）；`relay-edge.yml` 是独立审批的 `production-relay` 边缘启停/回滚流程；`publish-harness.yml` 只推送 `xgrass-harness` 并发布 Release，不 SSH、不部署。不再使用 GHCR 或 push/PR 自动发布。

要求 Docker Compose ≥ 2.24.4；默认只需单公网 IP 给共享边缘 Caddy（Web `https://chat.example.com`、管理后台 `https://chat-admin.example.com`、API `https://chat-server.example.com`，共享边缘配置在 `xgrass-mp` 仓库 `server/docker/caddy/shared-host/`）。`.env.control`/`.env.node` 从示例复制并填写 ACR 前缀、已发布 SHA7 `IMAGE_TAG`、两个分别随机生成的 `MYSQL_ROOT_PASSWORD`/`MYSQL_PASSWORD`（模板留空；直接拼 URL 时 `MYSQL_PASSWORD` 仅用 URL 安全字符）等真实值（已 gitignore，权限建议 `600`）；节点推荐在 `.env.node` 填 `XGRASS_SERVER_URL`、`XGRASS_LOGIN_EMAIL`、`XGRASS_LOGIN_PASSWORD`（密码只留本地 `600` env，不写进镜像/日志/Compose 默认值），首次启动自动邮箱密码入网并绑定账号。源码构建与本地验收（Windows 必须在 WSL 里用发行版自带的 Docker Engine / docker-ce，不要用 Docker Desktop；`scripts/docker-build.sh` 会拒绝 Desktop，并按镜像使用 `Dockerfile.*.dockerignore` 只上传该镜像需要的文件）：

```bash
set -euo pipefail
bash scripts/docker-build.sh server web admin
IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh
```

PowerShell 可直接 `.\scripts\docker-build.ps1 server web admin`（内部 `wsl` 进默认发行版再构建）。

最短流程（在 `deploy/docker` 本地示例；生产使用 `/root/xgrass-chat` 下的平铺文件、`.env.control` 与 `.env.release`，先 `cp env.control.example .env.control`、`cp env.node.example .env.node` 并填写、`chmod 600 .env.control .env.node`）：

```bash
control() { docker compose -p xgrass-control --env-file .env.control -f compose.control.yaml -f compose.acr.yaml "$@"; }
node_stack() { docker compose -p xgrass-node --env-file .env.node -f compose.node.yaml "$@"; }
control config -q
control pull mysql
control up -d --wait --wait-timeout 180 mysql
control up -d --no-deps --wait --wait-timeout 120 server
control exec -T server curl -fsS http://127.0.0.1:3100/health
node_stack config -q
# 在 .env.node 填好 XGRASS_SERVER_URL / XGRASS_LOGIN_EMAIL / XGRASS_LOGIN_PASSWORD 后直接启动：
node_stack up -d
```

节点首次 `up` 由 Harness 同进程用邮箱密码登录 Server、完成入网并立即同步默认 `xg_` key；该 key **自动归属该账号**并出现在账号 key 列表，无需手动粘贴 claim。成功后卷内保存加密的 `xgd_`，重启复用凭据、不再用密码请求登录。可选管理员 enroll-code 流程仍保留：先 `node_stack stop harness`，再由 `control exec -T server xgrass-server enroll-code` 签码并在节点本地交互输入 `node_stack run --rm --no-deps harness enroll --server-url https://chat-server.example.com --code "$CODE"`（`unset CODE` 后 `node_stack up -d`）；该节点不绑定账号，仍需登录后在 UI 粘贴 `xg_` key 认领。一次性码仅本地交互输入，不写入日志/镜像/env/历史。

共享边缘 Caddy 使用 `network_mode: host`，Chat `server` 把 `127.0.0.1:3100:3100` 映射给控制面，并只在宿主回环 `127.0.0.1:3101:3101` 暴露私有节点业务入口给 Caddy；不要对公网暴露 3100/3101。浏览器 Web/Admin 的静态镜像分别只映射宿主回环 `127.0.0.1:8081` / `8082`，共享 Caddy 在 `chat.example.com` / `chat-admin.example.com` 同域把 `/v1/*` 反代到 `127.0.0.1:3100`、把 GET/HEAD 反代到 `8081` / `8082`；静态容器内部不反代 `/v1`。桌面安装包仍嵌入 `ui/dist`，不加载 `chat.example.com`。Web 保持同源 `/v1`、Cookie/CSRF；桌面/节点使用 API 域名 `https://chat-server.example.com`，不承诺跨域共享会话。原生应用层中继默认开启（`XGRASS_RELAY_ENABLED=1`，空试点名单放行全部合格节点），不使用 FRP/frps；总开关与试点名单可在管理后台「设备管理」随时改，详见 [`deploy-relay.md`](deploy-relay.md)。容器 Harness 不含桌面 CUA、浏览器引擎及 Python/Node 应用运行时，详见 [`docker-deploy.md`](docker-deploy.md)。

> **勘误**：当前节点镜像已包含 Chromium、Node.js 与 Python 3；仍不含桌面 CUA。详见文首说明与 [`docker-deploy.md`](docker-deploy.md)。

### 首次连接（Harness / 桌面 / Server）

- **桌面**：安装/启动自动拉起 sidecar 并首连本机（`--ensure-key` 私有管道握手，校验协议与 `/api/meta`）。每个 Harness 保留一把不可撤销的**中继默认 Key**（远程访问用）；它**不会**锁住局域网。局域网在未添加其他用户密钥前可免密连接，添加后才开始校验。建议给手机等设备单独创建可撤销的 Key。
- **浏览器 / 手填直连**：`xgrass-harness` 默认只监听 `127.0.0.1`。局域网未添加用户密钥时可直接访问；中继始终需要有效节点 Bearer key（含默认中继 Key）。启动后可从本机受限管理复制 key：`xgrass-harness keys copy --id ID`（或 `xgrass-harness keys create --name NAME`）。兼容入口 `pnpm ui:dev`（Vite 1420）已代理 `/api` 与 `/v1`。
- **Server 账号**：注册为邀请制，先由管理员登录 `https://chat-admin.example.com` 生成邀请码（本地开发 `pnpm --dir admin dev`，代理 `/v1` → `127.0.0.1:3100`），或在页面填写邀请码注册；运维可用 `xgrass-server create-user --email ... --password ... [--admin]` 创建免邀请码账号（`--admin` 授予管理后台权限）。**推荐账号邮箱密码登录入网**：本机/CLI 运行 `xgrass-harness login server --url https://chat-server.example.com --email ... [--password ...]`（`--password` 可省略并读取 `XGRASS_LOGIN_PASSWORD`），或 Docker 节点在 `.env.node` 填 `XGRASS_SERVER_URL` + `XGRASS_LOGIN_EMAIL` + `XGRASS_LOGIN_PASSWORD` 后直接 `node_stack up -d`；登录后节点默认 `xg_` key **自动出现在该账号**，不必再粘贴 claim。可选管理员流程仍保留：`xgrass-server enroll-code --ttl-minutes 30` 签发一次性 `xe_` 码，再 `xgrass-harness enroll --server-url ... --code ...`（或桌面本机管理界面/管理后台），该路径节点不绑定账号，仍需登录后粘贴 `xg_` key 认领；桌面正式包 Server 地址由仓库变量 `VITE_XGRASS_SERVER_URL` 注入（源码占位 `https://chat-server.example.com`），dev 默认 `http://127.0.0.1:3100`。一账号可多 key，一 key 只属一个节点、最多一个账号。认领只决定谁能从 Server 取回 key；知晓有效 key 即可直连，**仅向可信人员分发，工具在节点机器执行**，不承诺不可信多租户隔离。
- **工具执行地点**：模型、MCP、Skills、Browser/CUA、Apps/PTY 等配置与执行始终在节点机器上；远端的节点路径不会交给本机 shell，Web 壳隐藏窗口/自启/截图热键/扫描/本机打开等桌面能力。

## 环境准备

- Rust 1.89+（含 Cargo）
- Node.js 20+、pnpm
- Windows 上运行 Tauri 需要 WebView2
- LLM、工具、JSONL session、subagent、jobs 与 PTY 由本仓库的 `crates/xgrass-harness` 提供（对齐 DeepSeek Harness 契约，不依赖 Node 运行时）

```bash
npm install              # 根目录的 @tauri-apps/cli
pnpm --dir ui install
pnpm --dir ui build      # 浏览器静态镜像/本地显式托管使用；Tauri build 也会自动执行
pnpm --dir admin install
pnpm --dir admin build   # 管理后台静态文件（admin/dist；静态镜像一并构建）
```

## 启动

```bash
# Harness 数据面（默认 127.0.0.1:3000，全部 /api 需要节点 Bearer）
cargo run -p xgrass-host --bin xgrass-harness
# 兼容入口，同一套鉴权实现
# cargo run -p xgrass-web

# 另一终端：本机复制默认节点 key（stdout 只有 token）
cargo run -p xgrass-host --bin xgrass-harness -- keys copy

# 前端热更新（Vite 1420；/api → 3000，/v1 → 3100）
pnpm --dir ui dev             # 连接页手填 http://127.0.0.1:3000 与 xg_… key

# Server 控制面（默认 127.0.0.1:3100，只提供 /v1、/health、内部与中继；需先预建 MySQL 库并设置 XGRASS_SERVER_DATABASE_URL）
export XGRASS_SERVER_DATABASE_URL='mysql://xgrass:<url-safe-password>@127.0.0.1:3306/xgrass_chat'
cargo run -p xgrass-server -- serve

# Tauri 2（自动拉起自有 sidecar、Vite；无需手填本机 key）
npm run tauri dev
```

桌面端带系统托盘：左键托盘图标显示/隐藏窗口，右键菜单可显示窗口或退出；关闭窗口时隐藏到托盘而不是退出。macOS 关窗口后 Dock 图标也去掉，只留菜单栏托盘，从托盘再次打开时 Dock 图标恢复。debug 与 release 都使用 Windows GUI subsystem，不显示控制台黑框。

## Android 原生客户端（主入口）

> **主线**：`android/`（`com.xgrass.chat`，Kotlin + Jetpack Compose）是 Android 主线。

`android/` 是独立的 Kotlin + Jetpack Compose 模块（`com.xgrass.chat`，minSdk 26 / targetSdk 35），支持独立局域网发现与可信设备记忆、手填直连、Server 账号与已认领节点（LAN 优先 / 原生中继回退，短周期远程访问票据仅内存保存）、单列聊天与审批/提问/计划、10 个远端设置分区、应用中心与单活动应用 WebView（查看/打开/刷新/关闭/启停节点应用，内置 Tasks 原生任务详情桥）、只读任务详情（摘要/大纲先行、按展开轮次加载过程）、应用内图片/音视频/PDF/Office/文本预览以及本地通知 / 可选前台服务 / 可选 FCM。手机只持有视图，应用运行时、工作区、PTY、Chrome/Edge 与 CUA 始终在节点。点发送受理后立即收起键盘；其他页面保持原生界面，只修正输入框回车、焦点、键盘避让与关闭行为。

```bash
cd android
./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug :app:assembleRelease
```

Debug APK 位于 `android/app/build/outputs/apk/debug/app-debug.apk`，Release APK 位于 `android/app/build/outputs/apk/release/app-release.apk`。Windows 下需先将 `JAVA_HOME` 指向 JDK 17+（如 Android Studio 自带 JBR）。Debug 默认连接 `http://127.0.0.1:3100`（配合 `adb reverse tcp:3100 tcp:3100`），Release 由仓库变量 `XGRASS_SERVER_URL` 注入（源码占位 `https://chat-server.example.com`）。手动发布：Actions → **Publish Android APK** → Run workflow，发布 tag `android-v<versionName>`、`xgrass-chat-android-<versionName>.apk` 与 `.sha256`；正式发版前核对历史版本号、签名和标签，避免覆盖旧版。完整说明、应用 WebView 范围/证书限制/中继 Web Origin 配置与验证环境见 [`android/README.md`](../android/README.md)，测试与未验证项见 [`android/ACCEPTANCE.md`](../android/ACCEPTANCE.md)，原生中继部署与 `XGRASS_RELAY_WEB_ORIGIN` 见 [`deploy-relay.md`](deploy-relay.md)。

## iOS 原生客户端

独立 SwiftUI iPhone 客户端（`ios/`，`com.xgrass.chat.ios`，iOS 17+），与 Android 原生主线共用同一套 Harness / Server 协议。手机只持有视图，不在本机运行 Harness、工具、PTY 或 Apps 运行时。Debug 默认 `http://127.0.0.1:3100`（仅回环明文），Release 由仓库变量 `XGRASS_SERVER_URL` 注入（源码占位 `https://chat-server.example.com`）。

```bash
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
xcodebuild -project ios/XgrassChat.xcodeproj -scheme XgrassChat -configuration Debug \
  -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO
```

完整说明见 [`ios/README.md`](../ios/README.md)，开通步骤见 [`ios/PROVISIONING.md`](../ios/PROVISIONING.md)，测试与未验证项见 [`ios/ACCEPTANCE.md`](../ios/ACCEPTANCE.md)。手动发布：Actions → **Publish iOS to TestFlight**（受保护 Environment `ios-release`），缺少签名或 Firebase 配置会失败，不以无签名包替代。

## 桌面安装包

本机打包前先安装依赖：

```bash
npm install
pnpm --dir ui install
```

```bash
npm run tauri:build          # Windows → NSIS
# npm run tauri:build:mac    # 仅 macOS
# npm run tauri:build:linux  # 仅 Linux
```

`beforeBuildCommand` 会先执行 `pnpm --dir ui build`，前端会打进安装包。产物在 workspace 的 `target/` 下：

- Windows：`target/release/bundle/nsis/xgrass-chat_0.1.0_x64-setup.exe`
- macOS：`target/release/bundle/dmg/*.dmg`
- Linux：`target/release/bundle/deb/*.deb`

Windows 安装包按 per-machine 安装：需要管理员权限，默认装到 `C:\Program Files\xgrass-chat`，开始菜单文件夹为 `Xgrass Chat`；安装向导里也可以改路径。不在本机交叉编译：Windows 只打 NSIS，macOS 和 Linux 脚本要在对应系统上运行。发新版本时先改 `src-tauri/tauri.conf.json` 的 `version`（可同步 Cargo workspace 的 `version`）。

图标由 `ui/scripts/gen-brand.py` 生成（桌面图标按 Apple 1024 画布 100pt 内缩，避免 Dock / Cmd+Tab 比系统应用大一圈；iOS 仍全出血由系统蒙版裁切）。`tray.ico` / `tray.png` 供托盘使用，不要删除。

### 电脑操作（CUA）运行时

“电脑操作”使用固定版本 [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness) `cua-mcp`（MIT，提交 `361c7c02f1cd`）的离线运行包，不再下载或打包旧桌面驱动。构建时准备：

```bash
node scripts/prepare-cua.mjs --verify   # 生成 cua-runtime/ 并验证三工具握手
node scripts/prepare-cua.mjs --force    # 强制重新安装锁定依赖并应用同意元数据补丁
```

脚本从 `vendor/deepseek-cua/package-lock.json` 安装锁定依赖，写入 `cua-runtime/manifest.json`（上游提交、入口、Node 要求、助手、许可证与 SHA-256），并应用 `adapter/patch-runtime.mjs` 的结构化同意元数据补丁。Tauri 将 `cua-runtime` 作为资源打包，通过 `XGRASS_CUA_RUNTIME` 传给 sidecar；开发态回退到工作区 `cua-runtime/`。Node 使用应用管理的运行时（`data_dir/runtime/node`）或 `XGRASS_CUA_NODE`。Linux 跳过运行包，不声明桌面 CUA 能力。

桌面 worker 只看到 `cua_get_api_reference`、`cua_run_code`、`cua_reset` 三个工具：每个任务独享 MCP 连接、隔离的 `DSH_HOME`/工作目录与独占租约，首个 `cua_run_code` 才建立连接；`cua_reset` 清空程序变量并释放按键但保留任务授权；任务结束、取消、撤权或关闭开关会终止程序、释放输入并关闭连接。应用与真实键鼠审批来自 MCP 表单的结构化元数据（应用 id、请求类型、决策标签），不解析脚本文本或显示文案。

三个平台的权限与限制：

- Windows：提权应用无法被非提权进程操作；锁屏时失败。
- macOS：需要 macOS 14+，并在“系统设置 → 隐私与安全性”给 Xgrass Chat 辅助功能与录屏权限（缺失项分别报告）。
- Linux：当前桌面构建不提供 CUA 运行时，设置页显示不可用原因，可连接支持 CUA 的远程节点。

浏览器组件不再下载或安装任何 Chromium/Playwright 包：内置 Browser 应用只使用本机已安装的 Microsoft Edge 或 Google Chrome（含 Beta/Dev 渠道），通过 loopback CDP 驱动。设置页只展示已探测的本机引擎、候选列表和实际路径，可手动覆盖或清空恢复自动探测；无效的显式路径报 `browser_not_installed` 且不会静默回退，路径/无头模式在标签打开时更改会提示重启应用或关闭 Browser，不会丢弃已打开标签。浏览器相关设置与验收：

1. 设置 → 浏览器：状态显示本机引擎就绪/未找到、当前引擎路径与来源、实际无头模式（无显示环境强制无头并标注原因）、运行中的实例/活动任务/用户与 Agent 标签计数。
2. 默认 `browser_enabled=false` 且不启动引擎；打开开关且引擎可用时按内置列表自动启动 Browser 应用，手动停用后工具不会偷偷重启。普通应用和 dev 应用永远不能声明 `host.browser` / `host.library` / `host.tasks` / `command: "host"`。
3. 登录持久化默认开启：所有 worker 任务共用同一个 Worker 专用原生浏览器资料（独立于用户私有标签资料，且不读取日常浏览器登录），任务结束/正常重启/切换无头后仍复用；并发任务共享站点账号和存储，一方退出会影响其他任务。关闭后不打开该资料、每个任务使用隔离临时 CDP context 并在结束时销毁，重新开启复用原资料。清除需二次确认且仅在无活动 worker 任务时允许，只清理 xgrass Worker 资料和旧回写残留，不影响用户资料。
4. 右侧 Browser 面板：用户新建只产生 user 标签；Agent 标签带任务标识、可切换/操作/关闭，输入内容可能被对应任务读取。地址栏只接受 http(s) 与宿主内部空白页，拒绝 file/javascript/data/浏览器内部/调试地址；画面完全来自 CDP screencast，支持 resize、高 DPI、滚轮、拖拽、组合键与中文 IME；失焦释放按键；切换标签丢弃迟到帧与旧订阅输入。
5. 验收记录：`cargo test -p xgrass-core --test real_browser -- --ignored --nocapture` 在本机 Edge 上覆盖真实 headless 与 headed 出帧、导航、点击、中文输入、resize 序号与关闭清理；无引擎环境仍运行结构化错误测试。

电脑操作：

1. 设置 → 浏览器与桌面 → 打开“电脑操作”；状态显示“就绪/受限/不可用 + 原因”。
2. 派一个计算器类任务：读无障碍树 → 点击/输入 → 读回结果；第一次操作应用时出现审批卡。
3. 拒绝审批，确认模型不再重试并报告被阻止。
4. 任务运行中任务卡显示“AI 正在控制你的电脑”，点“停止操作”能走中断流程。
5. 中断后确认没有按住的键/鼠标；应用退出后 CUA 运行时的 Node 进程消失。
6. 平台专项：Windows 提权应用/锁屏；macOS 撤销权限后的恢复；Linux X11 与 Wayland 的降级文案。

## GitHub Actions 手动 CI 与发布

- `.github/workflows/ci.yml`：仅 `workflow_dispatch`，`contents: read`；Rust 三平台矩阵（不编译/测试 `xgrass-harness` crate）、UI 与 admin lint/构建及 UI/admin 测试、内置应用测试、`scripts/prepare-sidecar.test.mjs` 无 FRP 打包断言、`scripts/test-relay-edge.sh` 隔离验证中继边缘启用/停用/回滚、Buildx 仅本地 `linux/amd64` load Server 镜像 + `scripts/docker-smoke.sh`、macOS 无签名 iOS 模拟器构建与测试；不登录、不推送、不 SSH、无 GHCR/packages 写权限。
- `.github/workflows/publish-server.yml`：仅 `workflow_dispatch`，`tag` 默认 `latest`、`deploy` 默认 `true`（仅发布/首次迁移可显式取消）；登录前校验 tag，只向 ACR 推送 `xgrass-chat-server` 的输入 tag 与提交 SHA7（去重），校验 digest；`deploy=true` 时在受保护的 `production` environment 审批后 SSH 上传无秘密模板并仅更新 Server 容器（不重启 MySQL、不覆盖共享 Caddy、不更新 Web/Admin 静态容器、不启动/启用中继；本 workflow 不构建/推送 `xgrass-harness`）。需要仓库 Variables `ACR_REGISTRY`、`ACR_IMAGE_PREFIX` 与 Secrets `ACR_USERNAME`、`ACR_PASSWORD`、`DEPLOY_HOST`、`DEPLOY_USER`、`DEPLOY_PASSWORD`、`DEPLOY_FINGERPRINT`；手动 CI 需先对同一 SHA 通过，发布不复用 CI 镜像。完整说明见 [`docker-deploy.md`](docker-deploy.md)。
- `.github/workflows/publish-web.yml`：仅 `workflow_dispatch`，推送 `xgrass-chat-web` / `xgrass-chat-admin` 的输入 tag 与提交 SHA7 并校验 digest；`deploy=true` 时在 `production` environment 审批后只 `up -d web admin` 并校验镜像 digest 与静态首页，不重建 Server、不修改 MySQL/共享 Caddy。浏览器首次切流要求「无 SPA 的 Server + 静态容器 + 共享 Caddy 片段」同批审批执行。
- `.github/workflows/relay-edge.yml`：仅 `workflow_dispatch`（需 `production-relay` environment 与必填原因）。打包前把 Caddy 占位主机替换为仓库变量 `XGRASS_SERVER_URL` / `XGRASS_RELAY_WEB_ORIGIN` / `XGRASS_NODE_DOMAIN_SUFFIX` / `XGRASS_ADMIN_HOST`；`enable` 安装两个片段，`disable` 只撤下节点站点，`rollback` 按已验证批次整批恢复。校验或重载失败时恢复同一批次快照。普通 Server/Harness 发布不改变中继授权范围。
- `.github/workflows/publish-harness.yml`：仅 `workflow_dispatch`，校验 tag 后向 ACR 推送 `xgrass-harness` 的输入 tag 与提交 SHA7（去重），并行构建 Windows/Linux/macOS 二进制，并发布 GitHub Release `harness-<tag>`（含 `compose.node.yaml`、`env.node.example` 等与三个二进制包）；**不 SSH、不部署主机、不改 Server/control 面**，只需仓库 Variables `ACR_REGISTRY`/`ACR_IMAGE_PREFIX`、现有 `ACR_USERNAME`/`ACR_PASSWORD` secrets 与内置 `GITHUB_TOKEN`。
- `.github/workflows/publish-desktop.yml` 只在 Actions 页面手动触发，不会在 push/tag 时自动运行。可选择 Windows / macOS / Linux，默认全选，产物追加到 `desktop-v<version>` Release，版本取自 `src-tauri/tauri.conf.json`。构建注入 `VITE_XGRASS_SERVER_URL` / `VITE_XGRASS_NODE_DOMAIN_SUFFIX`。
- `.github/workflows/publish-android.yml`：仅 `workflow_dispatch`，从 `android/` 运行 Gradle（`:app:testDebugUnitTest :app:lintDebug :app:assembleRelease`），把原生 release APK 发到 GitHub Release `android-v<versionName>`（版本取自 `android/app/build.gradle.kts`），产物为 `xgrass-chat-android-<versionName>.apk` 与 `.sha256`；已存在同 tag 时工作流拒绝覆盖。需要仓库变量 `XGRASS_SERVER_URL` / `XGRASS_RELAY_WEB_ORIGIN` / `XGRASS_NODE_DOMAIN_SUFFIX`。可选 Secrets `ANDROID_KEYSTORE_BASE64` / `ANDROID_KEYSTORE_PASSWORD` / `ANDROID_KEY_ALIAS` / `ANDROID_KEY_PASSWORD`；未配置时用 Android debug keystore 签名并明确标注为测试产物，**不 SSH、不部署、不推送 ACR/Play**。
- `.github/workflows/ci.yml` 的 `ios` job：macOS 上解析锁定的 Swift 包、无签名模拟器 Debug/Release 构建，以及 `XgrassChatTests` / `XgrassChatUITests`。
- `.github/workflows/publish-ios.yml`：仅 `workflow_dispatch`，绑定受保护 Environment `ios-release`。校验 Bundle ID `com.xgrass.chat.ios`、版本/递增构建号、Firebase 配置、分发签名、`aps-environment=production`、隐私清单后归档并上传 App Store Connect；缺少配置直接失败，不以无签名包替代。需要仓库变量 `XGRASS_SERVER_URL` / `XGRASS_RELAY_WEB_ORIGIN` / `XGRASS_NODE_DOMAIN_SUFFIX`。所需 Secrets 与步骤见 [`ios/README.md`](../ios/README.md) 与 [`ios/PROVISIONING.md`](../ios/PROVISIONING.md)。

| 平台 | 产物 | 说明 |
|---|---|---|
| Windows x64 | NSIS `xgrass-chat_<version>_x64-setup.exe` | 需管理员；默认 `C:\Program Files\xgrass-chat` |
| macOS | unsigned `.dmg` | 未签名/未公证，需右键打开 |
| Ubuntu x64 | `.deb` | 链接 Ubuntu 24.04 glibc |

桌面发布不需要额外 secrets，只用内置 `GITHUB_TOKEN`。发新版本先改 `src-tauri/tauri.conf.json` 的 `version`，再手动运行工作流。Android 原生发布同样只用 `GITHUB_TOKEN`；发新版本先改 `android/app/build.gradle.kts` 的 `versionName`/`versionCode` 并核对历史版本号、签名与标签，再运行 **Publish Android APK**（产物 tag `android-v<versionName>`，APK `xgrass-chat-android-<versionName>.apk` 与 `.sha256`，包名 `com.xgrass.chat`）；工作流会拒绝覆盖已存在的 tag。

## 环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `API_KEY` | — | 环境提供商的通用密钥（也接受 `DEEPSEEK_API_KEY` / `XGRASS_API_KEY`） |
| `BASE_URL` | — | 环境提供商的 OpenAI Completions 兼容地址 |
| `MODEL` | — | 环境提供商的模型名 |
| `THINKING` | `off` | `off` / `minimal` / `low` / `medium` / `high` / `xhigh` / `max` |
| `XGRASS_PROVIDER` | — | 请求里的 provider 名 |
| `XGRASS_WORKDIR` | `~/.xgrass-chat/workspace` | read/write/edit/bash 的工作区 |
| `XGRASS_HOME` | `~/.xgrass-chat` | 数据根目录；未设置时用系统 home |
| `XGRASS_DATA_DIR` | `$XGRASS_HOME` | `xgrass.db` 与默认 `workspace/` 所在目录 |
| `XGRASS_HARNESS_PORT` | — | Harness 监听端口（优先级：`--port` > 本变量 > `PORT`/`XGRASS_PORT` > `3000`） |
| `PORT` / `XGRASS_PORT` | `3000` | 旧端口变量（兼容优先级） |
| `XGRASS_BIND` | `127.0.0.1` | Harness 绑定地址；非 loopback 或 `--lan` 需要 TLS 证书/key |
| `XGRASS_LAN_BIND` | — | `--lan` 时的绑定接口地址 |
| `XGRASS_TLS_CERT` / `XGRASS_TLS_KEY` | — | 节点 HTTPS 证书/key（PEM）；LAN TLS 需要 |
| `XGRASS_TRUSTED_CA` | — | 桌面 LAN 探测额外信任的 CA（PEM），证书/主机名校验失败不会发送 key |
| `XGRASS_ALLOWED_ORIGINS` | Tauri + 本地 Vite 来源 | 精确 CORS 允许来源（逗号分隔），不信任整个局域网；生产含 `https://chat.example.com,https://chat-admin.example.com` |
| `XGRASS_MANAGE_TOKEN` | — | 本机父进程/管理员注入的受限管理凭据（仅管理 `/api/node/*`，不能聊天）；sidecar 由桌面父进程生成 |
| `XGRASS_HARNESS_MASTER_KEY_FILE` | `<data_dir>/harness-master.key` | 节点 key 可逆加密密钥文件（与数据库分离） |
| `XGRASS_SERVER_URL` | — | 显式启用节点向 Server 同步的地址（生产 `https://chat-server.example.com`）；未设置/未登记不外发 |
| `XGRASS_LOGIN_EMAIL` / `XGRASS_LOGIN_PASSWORD` | — | 节点账号登录入网：与 `XGRASS_SERVER_URL` 三件套齐全时，首次 `serve`/容器启动自动登录、入网并同步默认 key 归属该账号；密码只走环境变量/内存不落盘；只填登录项不全会启动失败 |
| `XGRASS_SERVER_PORT` | `3100` | Server 监听端口（`--port` 优先） |
| `XGRASS_SERVER_BIND` | `127.0.0.1` | Server 绑定地址；`--bind`/`ServerOptions.bind` 优先于环境变量，非空非法值启动失败（指明变量），Docker Compose 设为 `0.0.0.0` |
| `XGRASS_SERVER_DATABASE_URL` | —（必填） | 仅 Server 使用：`mysql://用户名:密码@主机:端口/库名`，要求 `mysql://`、主机和非空库名；库由运维预建，应用不创建/删除数据库。旧 `server.db` 不迁移也不读取 |
| `XGRASS_SERVER_DATA_DIR` | `$XGRASS_HOME/server` | Server 数据目录（`server-master.key` 与文件锁；不再保存 SQLite `server.db`） |
| `XGRASS_SERVER_MASTER_KEY_FILE` | `<data_dir>/server-master.key` | Server 文件主密钥路径；保持 32 字节 Base64、Unix `0600`，已有密文缺密钥时拒绝启动并提示恢复 |
| `XGRASS_SERVER_INSECURE_HTTP=1` | 未设置 | 仅本地 HTTP 开发时允许非 Secure Cookie；生产 HTTPS 保持 Secure |
| `XGRASS_TEST_MYSQL_ADMIN_URL` | 未设置 | **仅测试工具**读取：指向一次性临时 MySQL 8.4 的管理员 URL（需建删测试库权限），与生产 `XGRASS_SERVER_DATABASE_URL` 分开；禁止指向线上库或传给 Harness 子进程 |
| `XGRASS_RELAY_ENABLED` / `XGRASS_RELAY_PILOT_NODES` / `XGRASS_RELAY_NODE_DOMAIN_SUFFIX` / `XGRASS_RELAY_WEB_ORIGIN` | `1` / 空 / `chat-nodes.example.com` / `https://chat.example.com` | 原生应用层中继总开关，默认开启；首次启动写入数据库后由管理后台「设备管理」控制，启用仍需节点本机授权、所有者绑定与远程访问会话；节点公网 base 为 `https://chat-nodes.example.com/n/<label>`（精确主机，非通配符后缀）；`XGRASS_RELAY_PILOT_NODES` 是可选 allowlist（留空放行所有已授权合格节点）。详见 [`deploy-relay.md`](deploy-relay.md) |
| `XGRASS_RELAY_INGRESS_BIND` / `XGRASS_RELAY_INGRESS_TRUSTED_CIDRS` | `127.0.0.1:3101` / `127.0.0.1/32,::1/128,172.16.0.0/12` | 私有业务监听与可信 Caddy 来源 CIDR；Compose 内监听 `0.0.0.0:3101` 但只映射宿主回环 |
| `XGRASS_RELAY_MAX_*` / `XGRASS_RELAY_*_TIMEOUT_MS` / `XGRASS_RELAY_ACCESS_*` | 见 `deploy/docker/env.control.example` | 每节点/全局活跃流、长流、短操作预留、待配对、心跳/开流/首响应超时、访问票据 TTL/续期、策略 5 秒复核与流量批次保留期 |
| `XGRASS_RELAY_ENABLED` / `XGRASS_RELAY_WEB_ORIGIN` / `XGRASS_RELAY_NODE_DOMAIN_SUFFIX` / `XGRASS_RELAY_CA_FILE`（节点 Host） | `0` / `https://chat.example.com` / `chat-nodes.example.com` / — | 节点远程访问授权（Docker 环境变量为管理员显式授权，UI 只读显示 `managed_by_env`）、精确来源、精确节点主机（仅接受 `https://<主机>/n/<label>` base）与可选自托管 CA PEM；不读取旧 FRP 配置/路径 |
| `XGRASS_UI_DIR` | — | 仅显式设置时由 Server 托管聊天 Web 静态目录（本地/测试/兼容；不再自动探测 `ui/dist`，容器默认未设置）；生产浏览器由静态镜像提供 |
| `XGRASS_ADMIN_DIR` | — | 仅显式设置时由 Server 托管管理后台静态目录（本地/测试/兼容；容器默认未设置）；生产由静态镜像提供 |
| `XGRASS_ADMIN_HOSTS` | `chat-admin.example.com` | 显式托管 SPA 时用于按 Host 选择 admin/聊天目录；生产浏览器路由已由共享 Caddy 站点块区分，不再用于选取静态目录 |

### 启动与验证命令

```bash
# Harness（默认 127.0.0.1:3000，Bearer 鉴权）
cargo run -p xgrass-host --bin xgrass-harness
xgrass-harness keys list
xgrass-harness keys copy                  # 本机受限管理显式复制默认/首个有效 key
XGRASS_LOGIN_PASSWORD='<login-password>' xgrass-harness login server --url https://chat-server.example.com --email you@example.com
xgrass-harness enroll --server-url https://chat-server.example.com --code xe_...   # 可选：管理员 enroll-code 流程（仍需 UI claim）
# 浏览器 UI 开发：终端 1 运行 Harness，终端 2 运行 Vite（/api、/v1 代理）
pnpm --dir ui dev

# Server（MySQL 8.4；库与账号需先由运维/容器预建，只提供 /v1、/health、内部与中继）
# Linux / macOS（密码直接拼 URL 时只用 URL 安全字符，不要把百分号编码值当原密码）
# 示例主密钥仍保存在 XGRASS_SERVER_DATA_DIR/server-master.key
export XGRASS_SERVER_DATABASE_URL='mysql://xgrass:<url-safe-password>@127.0.0.1:3306/xgrass_chat'
cargo run -p xgrass-server -- serve
xgrass-server enroll-code --ttl-minutes 30
xgrass-server create-user --email admin@example.com --password 'strong-password' --admin

# 桌面
npm run tauri dev

# 共享契约与测试（真库测试默认 ignored，需另设一次性 MySQL 8.4 测试容器的管理员 URL）
cargo test --locked -p xgrass-host -p xgrass-server
XGRASS_TEST_MYSQL_ADMIN_URL='mysql://root:<test-admin-password>@127.0.0.1:<port>/mysql' \
  cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2
XGRASS_TEST_MYSQL_ADMIN_URL='mysql://root:<test-admin-password>@127.0.0.1:<port>/mysql' \
  cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --test-threads=1
pnpm --dir ui test
```

PowerShell 示例（配置和 CLI 共用同一进程环境变量）：

```powershell
$env:XGRASS_SERVER_DATABASE_URL = 'mysql://xgrass:<url-safe-password>@127.0.0.1:3306/xgrass_chat'
cargo run -p xgrass-server -- serve
# 另开终端并设置同样的 XGRASS_SERVER_DATABASE_URL 与主密钥路径后：
cargo run -p xgrass-server -- enroll-code --ttl-minutes 30
cargo run -p xgrass-server -- create-user --email admin@example.com --password 'strong-password'
```

Server 把账号/会话/登录客户端安装/设备登记/节点/认领/中继授权与域名/权限模板/黑名单/流量日汇总/审计日志存入 MySQL；`server-master.key` 仍是独立文件主密钥。首次启动空库会生成新主密钥，已存在密文但缺密钥会拒绝启动并提示恢复；空 MySQL 不含旧 `server.db` 的用户、节点或认领数据，旧 SQLite 文件不读、不删、不改。旧 `harness_frp` 表与旧列仅作历史兼容保留，不读作授权、不迁移旧 token。Docker 控制面数据放在 compose 旁的 `data/server` 与 `data/mysql`（生产为 `/root/xgrass-chat/data/`），Compose 配置与首次切换步骤见 [`docker-deploy.md`](docker-deploy.md)。

- 数据目录互斥：同一规范化数据目录只允许一个 Harness 实例；第二实例返回可识别的 `already_running`，不会接管已有独立实例（桌面可改用手填连接）。
- `--ensure-key` sidecar 握手在锁、迁移、服务与监听都成功后向 stdout 仅输出一行 `{protocol_version,harness_id,port,token,token_kind}`；日志走 stderr 且不输出 key。
| `XGRASS_BUILTIN_APPS` | — | 覆盖内置应用目录（默认依次查找安装目录旁 `resources/built-in-apps`、macOS `Contents/Resources/built-in-apps`、仓库 `built-in-apps/`）。存在仓库树时忽略 cargo `target/{debug,release}` 下未刷新的资源拷贝，以便本机 `$XGRASS_HOME/apps` 版本落后于当前安装包时启动即升级。 |
| `XGRASS_BUILTIN_SKILLS` | — | 覆盖宿主内置技能目录（默认依次查找安装目录旁 `resources/built-in-skills`、macOS `Contents/Resources/built-in-skills`、仓库 `built-in-skills/`）。存在仓库树时同样忽略 cargo `target/` 快照。 |

首次启动会创建：

```text
~/.xgrass-chat/
  xgrass.db
  workspace/                 # 默认工具 cwd

<workdir>/.xgrass-chat/
  skills/                    # SKILL.md
  mcp.json
  uploads/                   # 附件副本

<workdir>/tasks/{id}/        # 每个 task 的默认 cwd（新文件默认落在这里）
```

worker 可读写整个 `<workdir>`：所有任务的产物、uploads 和用户文件都共享，可就地修改，不另存副本；写入范围仍受沙箱限制，`<workdir>` 之外一律拒绝，只读模式下不能写。相对路径和未指定 `workdir` 的 `bash`/`pwsh` 默认解析到自己的 `tasks/{id}/`，新文件默认落在这里；`glob`/`grep` 也默认在那里，传工作区绝对路径即可搜索整棵树。

设置弹窗（顶栏齿轮）的「外观」页保存亮色、暗色或跟随系统、配色（默认 Orca 中性，另有暖纸、森绿、海青、暮色、石墨）、语言和字号（默认 13px，保留已选字号）。宿主和内置应用使用同一套 Orca 明暗主题与配色覆盖；模型页是提供商列表：从目录添加的提供商（包括 DeepSeek）都可编辑、可删除，另有自定义 OpenAI Completions 兼容 API；保存提供商或切换模型会立即重建 provider / model / tools / system prompt。工作目录可在模型页底部设置，也可点输入框工具栏左侧的目录 chip 快速修改；模型与推理等级改在输入框发送按钮左侧的两级菜单里选择。API Key 按提供商保存在 `xgrass.db`，读接口只返回 `hasApiKey`。没有提供商时发送会提示先在设置中添加；旧版数据库里的内置 DeepSeek 行会在启动时降为可删除的目录条目，已有密钥、地址和模型保持不变。

## 输入与附件

输入胶囊左下角的 `+` 可一次选择多个文件，选中后可逐个移除。发送时文件复制到 `<workdir>/.xgrass-chat/uploads/<id>-<name>`，用户气泡显示文件名；模型收到 `[attachments]` 列表中的工作区路径，图片还会以图片块直接发给模型。附件随用户消息存入 transcript，重启后仍显示在气泡上。

## 前端结构

- `ui/src/App.tsx`：唯一对话列、事件归并、发送/停止
- `ui/src/transport.ts`：Tauri `invoke`/`listen` 或浏览器 fetch/EventSource；附件转 base64
- `ui/src/lib/theme.tsx`、`lib/palettes.ts`：明暗主题、配色（`data-palette`）与圆形 View Transition
- `ui/src/components/SettingsDialog.tsx`：双栏设置弹窗（外观 + 模型）
- `ui/src/components/ModelsSection.tsx`：提供商列表、行内编辑器与添加卡片
- `ui/src/components/`：过程时间线、助手回复、提醒卡、胶囊输入
- `ui/src/history.ts`：历史 transcript → 渲染条目
- Markdown：`react-markdown` + `remark-gfm`

## Skills

使用标准 `SKILL.md` 格式（YAML frontmatter + Markdown 正文）。启动时按项目优先顺序加载：

1. `XGRASS_SKILLS_DIR`（可用 `;` 分隔多个目录）
2. `<workdir>/.xgrass-chat/skills`
3. `<workdir>/.agents/skills`
4. `~/.agents/skills`

同名 skill 项目目录优先。列表以 `<available_skills>` 写入 system prompt；模型调用 `skill` 工具按名字加载完整内容，不再用 `read` 猜路径。输入 `/name` 只对用户消息生效，未知或不可模型调用的名字保持普通文本。

```text
workspace/
  .xgrass-chat/skills/review/SKILL.md
```

保存设置或技能开关会立即重建运行时，不需要重启。

宿主还随安装包提供只读内置技能（随 Tauri resources 打包，不写入 `.xgrass-chat/skills`、不能隐藏或删除，设置页显示「内置」只读标签；每个 worker turn 都会从磁盘重新读取并并入 skill 目录，同名时 class skill 优先，`toggle_skill` 会拒绝修改内置技能）：

- `built-in-skills/app-development/SKILL.md`（`name: app-development`）：应用开发手册。
- `built-in-skills/ui-ux-pro-max/`（`name: ui-ux-pro-max`）：UI/UX 设计技能（vendored from [ui-ux-pro-max-skill](https://github.com/nextlevelbuilder/ui-ux-pro-max-skill)）。做应用界面时先读该目录的 `xgrass.md`，宿主 token 覆盖目录里的调色板/字体推荐。
- `built-in-skills/logo-design/`（`name: logo-design`）：Logo / 品牌标识设计技能（vendored from [logo-design-skill](https://github.com/kaankiziltug/logo-design-skill)，MIT；采用上游 lite 版：不含 `assets/library/svg/` 下 1,400+ 个品牌 logo SVG 与 `gallery.html`，仅保留 `catalog.json` 等目录元数据；商标说明见该目录 `TRADEMARKS.md`）。应用需要设计 logo、应用图标或 favicon 时由 `app-development` 指向它；产出放进应用自己的 `app/` 目录，不要写进技能目录，也不要把参考库随应用导出。

## MCP

MCP 使用 `rmcp` 的持久 stdio / Streamable HTTP 连接。每个服务初始只暴露 `mcp__{server}__load_tools`；模型调用后才把该服务的工具加入 schema。另有：

- `list_mcp_resources` / `list_mcp_resource_templates` / `read_mcp_resource`

配置查找顺序：

1. `XGRASS_MCP_CONFIG`
2. `<workdir>/.xgrass-chat/mcp.json`
3. `<workdir>/.mcp.json`
4. `~/.xgrass/mcp.json`

示例 `.xgrass-chat/mcp.json`：

```json
{
  "mcpServers": {
    "docs": {
      "command": "node",
      "args": ["D:/mcp/docs-server.js"],
      "timeout": 60
    },
    "remote": {
      "url": "https://example.com/mcp",
      "headers": {
        "Authorization": "Bearer <token>"
      }
    }
  }
}
```

`rmcp` 负责握手、协议版本与连接复用。配置修改会重建运行时，下一次工具调用生效。

## 提醒（完整 RRULE 子集）

模型通过 `schedule_create` / `schedule_list` / `schedule_view` / `schedule_edit` 管理提醒。`rrule` 必须是两行：

```text
DTSTART:20261208T090000Z
RRULE:FREQ=DAILY;COUNT=1
```

或带显式时区：

```text
DTSTART;TZID=Asia/Shanghai:20261208T090000
RRULE:FREQ=DAILY;COUNT=1
```

支持 `MINUTELY` / `HOURLY` / `DAILY` / `WEEKLY` / `MONTHLY` / `YEARLY`，`INTERVAL`、`COUNT`（≤ 1000）、UTC `UNTIL`，以及 `WKST`、`BYSECOND`（单值）、`BYMINUTE`、`BYHOUR`、`BYDAY`、`BYMONTHDAY`、`BYYEARDAY`、`BYWEEKNO`、`BYMONTH`、`BYSETPOS`。非法组合（例如 `SECONDLY`、`MINUTELY` 配 BY 列表、序数 `BYDAY` 用于 `DAILY`）会被拒绝。

到期时：空闲则作为新的 `prompt_message`，忙则进入 `follow_up`；停机期间漏掉的多次只投递最近一次。投递消息以 `[SCHEDULE REMINDER]` 开头，带 `schedule_id` / `occurrence_at` / `reminder_prompt`。

## Plan、todo、jobs 与终端

- **Plan 模式**：composer 的 `Agent` / `Plan` chip 切换。Plan 只允许只读工具；模型用 `exit_plan_mode` 提交计划，用户可批准、继续规划或关闭计划卡。`todo_write` 使用 `id` / `merge` / `cancelled` 协议。
- **Jobs**：`bash` / `pwsh` / `terminal_send` 可后台运行；`job_list` / `job_output` / `job_kill` 管理。完成通知按 wakeup 语义投递（空闲开新 turn，忙则注入下一步）。
- **终端**：内置 Terminal app 有私有**用户标签页**（`owner=user`，未沙箱、cwd 为当前工作区，Windows 优先 PowerShell，Unix 用 `$SHELL`）和共享 **Agent 标签页**（`owner=worker`，由 worker MCP 创建，UI 标明共享，用户可查看/输入/关闭，输入与输出对 worker 可见）；用户标签页对 worker 始终隐藏并拒绝。Worker 只通过 Terminal app 的 MCP 工具 `mcp__app-terminal-pty__create/list/read/write/close` 操作自己的 Agent 会话；成功 `create`/`write` 会请求宿主聚焦 Terminal 中对应 Agent 标签页，`read` 支持 `fromLine`/`toLine`（1 起闭区间）或 `offset`/`count`（从最新行倒数），`list` 返回 `alive`/`totalLines`/`cwd`/`exitCode: null` 等可证明状态（`alive` 只代表 shell 存活，不代表命令完成，退出码未知）。UI 用 `GET …/pty/sessions?view=all` 获取带 `owner` 的会话列表，用显式 `?owner=user|worker&session=…` 连接/关闭，关闭统一移除注册项；读完不抢焦点，写入/提交、存活/退出、读取行范围与截断显示在状态条。旧 `terminal_*` 工具已从默认 worker 工具列表和默认 class 刷新中移除，仅自定义 class 显式勾选时可用，并同样拒绝用户会话。
- **Subagent**：`subagent` / `subagent_fork` / `list_agents` / `send_message` / `wait_agent` / `interrupt_agent` 提供树状委派与完成通知。

## Apps 平台

Apps 是可安装、可运行、可被 worker 管理并通过回环网关向 lead 发消息的本地应用。`crates/xgrass-app` 是独立库（不依赖 core / harness / 壳），负责 manifest 校验、双 channel 目录、安装/导入/导出、进程运行时、回环网关与消息队列。

### 目录布局

```text
$XGRASS_HOME/apps/{id}/app/app.json       # release 应用（所有任务可见）
$XGRASS_HOME/apps/{id}/data/              # release 运行数据（不打包）
<workdir>/tasks/{taskId}/apps/{id}/app/   # dev 应用（仅所属任务可见）
<workdir>/tasks/{taskId}/apps/{id}/data/  # dev 运行数据
```

稳定 key 为 `release:{id}` 或 `dev:{taskId}:{id}`；UI 不自行拼接路径。release 只允许写 `$XGRASS_HOME/apps/{id}`，dev 只允许写当前 task 下的 `apps/{id}`。manifest 的 `channel` 与目标不一致会被拒绝。

### Manifest 最小样例

```json
{
  "id": "hello-app",
  "name": "Hello App",
  "version": "0.1.0",
  "description": "A small local app",
  "channel": "dev",
  "category": "tools",
  "xgrassChatVersionRequirement": ">=0.1.0",
  "platforms": ["windows", "macos", "linux"],
  "hardware": {
    "arch": ["x86_64", "aarch64"],
    "minMemoryMb": 512,
    "description": "可选说明，例如需要摄像头"
  },
  "ui": { "type": "static", "entry": "ui/index.html" },
  "services": [
    {
      "id": "web",
      "runtime": "python",
      "script": "server.py",
      "args": [],
      "port": 8765,
      "waitFor": { "type": "http", "path": "/health", "timeoutMs": 10000 },
      "dependsOn": []
    }
  ],
  "mcp": [
    { "name": "tools", "command": "node", "args": ["mcp/server.js"], "env": {} }
  ],
  "skills": ["skills/example/SKILL.md"],
  "scripts": { "install": "scripts/install.js", "init": "scripts/init.js" }
}
```

- `id` 必须匹配 `[a-z0-9][a-z0-9_-]{0,63}`；`channel` 为 `dev` 或 `release`（旧包按目录兼容推断时会写诊断）。未知字段会被拒绝。`version` 是**应用自身版本**（内置应用 seed 升级用它比较新旧版本）；`xgrassChatVersionRequirement` 是**宿主最低版本**（semver `VersionReq`，省略表示不限制，非法字符串报 `invalid_manifest`）。
- `platforms` 可选小写枚举 `windows` / `macos` / `linux`，空或省略表示全平台；`hardware.arch` 对照宿主 `std::env::consts::ARCH`（空或省略不限制），`hardware.minMemoryMb` / `hardware.description` 只展示不拦截。安装、ZIP 导入和 `replace` 时校验宿主版本、当前系统与架构，不满足返回 `invalid_manifest`（带原因）；已安装应用的目录扫描不重验，避免升级宿主后旧应用从目录消失。这些声明会写入 `AppSummary`（`list`/`get` 可见）。
- `multiInstance` 缺省 `true`：每次从 Launchpad 打开应用都会新开一个宿主应用实例 tab；设为 `false` 时（内置 Terminal、Library、Tasks 即为 `false`，终端自己的会话 tab 在 iframe 内）Launchpad 只聚焦已打开的那一个应用 tab，不再新开实例。
- `description`, `icon`, `category` 可选，`icon` 建议用短 emoji/字形。`category` 是宿主分类 key（界面按 `apps.category.{key}` 翻译已知分类如 `system`；未知 key 原样显示）。
- `i18n` 按 locale 提供 **Launchpad** 显示名称与介绍：`{ "zh": { "name": "…", "description": "…" } }`。顶层 `name`/`description` 仍是默认英文并提供回退；Launchpad/AppPane 使用 `i18n[locale]`，缺字段回退顶层；搜索同时匹配两套名称与介绍。内置应用必须附带 `zh`。iframe 内全部用户可见文案另需 zh/en 词典，并通过 `GET .../host/settings` + SSE 在宿主切换语言时即时重绘（见 `app-development`「Follow the host locale」）。
- `ui.type` 为 `static` 时 `entry` 是 app 根内的相对路径；为 `url` 时只接受 manifest 声明的服务 URL 或明确的 `http://127.0.0.1` 回环地址。
- `services[].runtime` 为 `python` / `node` / `command`；`python`/`node` 优先使用托管 venv 与 Node LTS，其次环境变量 `XGRASS_PYTHON` / `XGRASS_NODE`，最后才查 PATH。依赖按 `dependsOn` 拓扑启动，同层按数组顺序；禁止依赖环、重复 service id 和端口冲突。`init` 只在 `data/.initialized` 不存在时运行一次成功后写标记。
- `mcp` 支持运行中应用的 stdio server，以及内置应用专用的 `command: "host"` 宿主内 MCP：`host.pty` / `host.browser` / `host.library` / `host.tasks` 仅限随包内置应用，`command: "host"` 的 server `name` 必须与已声明能力同名（`pty` / `browser` / `library` / `tasks`）。普通目录安装、ZIP 导入、dev 应用和 `replace` 都拒绝 `host.*` / `command: "host"`；运行时还核验可信内置列表、release key、`.builtin` 标记和声明，同名普通应用只产生 diagnostic。`managed` 默认 true，false 会被拒绝；service/MCP/消息网关各自使用独立 token，不进入事件、日志或 transcript。
- 内置应用从安装包 `built-in-apps/` 同步到 release 目录并写入 `.builtin` 标记：本机 `$XGRASS_HOME/apps/{id}` 的 `version` 低于当前安装包内置应用时，启动即只替换 `app/` 并保留 `data/`；已存在但无 `.builtin` 的同名应用不会被覆盖（记录 diagnostic）。内置应用不可卸载、不可导出、也不能被目录安装或 ZIP 替换；`AppManager::export` / `export_bytes` 与 worker `app` 工具 `export` 返回 `builtin_app`，`AppSummary.builtin` 供 UI 隐藏导出和卸载入口。
- 宿主内置技能随安装包打包（`resources`），解析路径为 `XGRASS_BUILTIN_SKILLS` → 安装目录 `resources/built-in-skills` → macOS `Resources` → 仓库 `built-in-skills/`。`meta()` 以 `source: "builtin"` 排在最前，设置页「内置」只读；worker 每个 turn 重新读取并并入技能目录（class 同名优先），不写入 `.xgrass-chat/skills` 或 SQLite。`app-development` 覆盖平台 key、工程结构、manifest 全字段、通信/UI/持久化/生命周期与最小示例，并要求每个应用 UI 提供 zh/en 文案且跟随宿主语言即时切换、视觉 UI 工作同时加载 `ui-ux-pro-max`；`ui-ux-pro-max` 是 vendored 的 UI/UX 设计技能，`xgrass.md` 规定宿主 token / 无 CDN / 与画布一致的半径、发丝描边与空状态。`scaffold` 生成的 README 指向这两个技能名。

### 开发生命周期

worker 通过 `app` 工具（默认加入 worker 工具白名单，可在 class 中开关）而不是 shell 文件写入来管理应用：

- `scaffold`: 在当前任务 `tasks/{taskId}/apps/{id}` 生成 dev 静态应用骨架，并在安装根执行 `git init`（忽略 `data/`）。新安装的 dev 应用同样会初始化 git 仓库；已有 `.git` 的替换安装会保留原仓库。
- `install`: 从当前任务工作区内含 `app/app.json` 的目录按 manifest `channel` 安装；已存在的 app 默认拒绝，只有显式 `replace` 才停止旧进程并原子替换。
- `list` / `get`: 只返回当前任务可见的应用（release + 同 task 的 dev）。
- `start` / `open` / `stop`: `start` 只启动服务不打开界面；`open` 与 ChatService `apps_open` 共用 `AppRuntime::open_app`（需要时启动、生成 `open_record`、最后发 `AppOpen { source: "worker" }`），失败不发打开事件，worker 结果只确认已启动并请求展示、不声称已渲染；`open`/`start` 对已停止应用不会改变当前 `worker_injection` 快照，新出现的 MCP 只在下一 worker turn 可用，lead 可通过同 task 续跑一次并明确未完成操作，单纯打开不续跑。`stop` 停服务与进程树；`export`: 把 `app/` 打成 zip 写到工作区内目标（拒绝写进应用自身目录）；`uninstall`: 默认保留 `data/`，只有显式 `purgeData=true` 才永久删除 `data/`。
- 已运行应用的 MCP/skills 只注入**下一次** worker turn（当前 turn 不刷新）；`stop` 后下一 turn 不再见到；启动/停止/打开不会强杀当前 turn 正在进行的调用。`command: "host"` 的 MCP 由 core 注入为进程内 `DynamicTools`（不 spawn stdio 进程），名称仍走 `app-{id}-{server}` 前缀（Terminal 为 `app-terminal-pty`，Library 为 `app-library-library` 且仅有 `focus`，Tasks 为 `app-tasks-tasks` 且仅有 `focus`，Schedules 为 `app-schedule-schedule` 且仅有 `focus`，Local Models TTS 为 `app-local-models-tts`（`voices`/`ensure`/`speak`/`focus`），Browser 为 `app-browser-browser`）：Browser 工具调用逐个检查 `browser_enabled`、class `browser` 伪工具、当前 Browser 应用运行代次与任务归属，按 origin 做 `always/ask` 授权；关闭设置即时失效并释放 worker 标签，任务结束只关闭该任务的标签/订阅并释放并发槽（最多 2 个），保留持久 Worker 资料；任何情况下都不允许普通应用调用 host 能力。Tasks 的 `mcp__app-tasks-tasks__focus({taskId?: integer})` 无参数时只前置 Tasks；指定正整数任务 id 时必须存在（否则 `NOT_FOUND`，参数非法 `INVALID_ARGUMENTS`），先走 worker 打开路径（`app-open {source:"worker"}`）再发布 `task` 意图定位宿主 TaskPreview，只返回请求是否被接受，不返回任务正文、清单、历史、token 或 URL。
- Worker 的 `app` 工具、`worker_system_prompt` 与 `worker_delivery_rules` 统一英文规则：开发/修改/打包先加载 `app-development`；界面改动同时加载 `ui-ux-pro-max` 并遵循 `xgrass.md`；操作应用先确认 key、`app open`，再用当前 turn 真实可用工具（stdio 先 `load_tools`，Terminal host 工具直接可用）；区分只要求打开与要求操作，不把仅打开变成自动执行命令；只报告工具确认的结果。旧版未改默认 `worker` prompt 会按精确旧模板迁移，带 journal 的自定义 prompt 与工具/权限保持不变，重复启动幂等。
- 内置 Terminal（`release:terminal`）随仓库 `built-in-apps/terminal/` 打包并随启动自动 start；它没有 services，manifest 声明 `host.pty`、`mcp: [{ name: "pty", command: "host" }]` 和 `skills/terminal/SKILL.md`，因此设置页和下一轮 worker 无需先打开 Launchpad 就能看到它。
- `GET /api/tasks/{id}/preview`（含 `view=meta` / `view=outline`）返回 `deliveryCount`，即当前工作区交付目录中该任务的文件数；交付目录不可用时省略。core 在发出 `subagent-settled` 之前写入交付记录。宿主 `TaskPreview` 仅在该数大于 0 时显示“查看交付文件”，任务成功结束后刷新计数；旧节点缺少该字段时按对话中声明的交付文件计数。点击后在右侧打开按该任务筛选的 Library，左侧保持当前任务。
- 内置 Tasks（`release:tasks`，`multiInstance:false`，`category:system`）随仓库 `built-in-apps/tasks/` 打包，manifest 声明 `host.tasks`、`mcp: [{ name: "tasks", command: "host" }]` 与 `skills/tasks/SKILL.md`，与 Browser 开关无关地随 terminal → library → tasks → knowledge → schedule → browser 顺序自启；手动停止后不会后台反复拉起。它是只读跨会话任务视图：core 的 `TasksHost` 用同一 SQLite 与事件源投影所有任务的 `classes` / `subAgents` / `tasks`（仅被任务引用、按 id 去重排序、任务按 id 升序），对齐 `TaskPreview::latestTodos` 按需读取并缓存每份 child session 最近有效非空 `todo_write` 清单（文件路径/长度/mtime 验证，配置切换失效，不持 SQLite 锁做文件 I/O），不修改任务表、不做任务 CRUD、不返回 prompt/路由/历史原文/token。Tasks UI 提供默认六列看板（`working`/`retrying` 归 running 并保留真实状态，未知/sleeping 进按需出现的“其他”列）、SVG 思维导图（class → sub-agent → task → todo，平移/缩放/适应/重置）、搜索与 todo 进度；用 `fetch` + `ReadableStream` 解析 `ready`/`changed` SSE（不用原生 EventSource），约 300ms 防抖合并且最多一个在途请求，断线有上限退避，重新激活立即校准、激活期间每 30s 兜底校准；鉴权失效停止重试并提示重新打开。
- 内置 Local Models（`release:local-models`，`multiInstance:false`，`category:system`）随仓库 `built-in-apps/local-models/` 打包，**不** autostart（Python 推理服务按需启动）。manifest 声明 `host.tts`、Host API `onnx.load`/`onnx.unload` 与 `tts.load`/`tts.unload`（仅本应用）、`mcp: [{ name: "tts", command: "host" }]` 与 `skills/local-models/SKILL.md`。端侧 mili-tts 与 SenseVoice 一样在模型中心下载并 `engine_start`（内置运行时 `host-mili-tts`）。合成在宿主进程内走 [mili-tts](https://github.com/kevinzhow/mili-tts)（zh/en GGUF trunk + `mili-yomi-zh` + FiLM 音色，权重在 Local Models 模型目录）。`GET/POST /api/tts`、`/ensure`、`/speak`、`/voice`、`GET /api/tts/clips/{id}` 供聊天朗读按钮与移动端使用；`/api/tts` 仅在 mili-tts 已加载后 ready。iframe 走 `#ttsAccess` / `x-tts-access` 与 `/apps/release/local-models/tts/...`（默认 `{id}/{id}` 仍是 Python `/v1` 代理，不要求 TTS token）。host MCP 仅在应用运行后注入 `mcp__app-local-models-tts__voices` / `ensure` / `speak` / `focus`：`speak` 在宿主播放并返回 `id`/`voice`/`durationMs`（不返回 WAV），`play:true` 发 `ChatEvent::TtsPlay`。音色 `suqing`/`linxi`/`luchuan` 写入设置 `ttsVoice`，与聊天 Speak 共用。宿主另链 ONNX Runtime（`crates/xgrass-onnx`，CPU，sidecar 旁 `libonnxruntime`）：不下载模型。Local Models 引擎 `onnxruntime` 是合成内置运行时 `host-onnxruntime`（始终 ready，全桌面含 Apple Silicon），从 ModelScope `iic/SenseVoiceSmall-onnx` 下载 FunASR Small ONNX 后 `engine_start` 调 Host API `onnx.load`（路径必须落在该应用 data dir）。引擎 `mili-tts` 是合成内置运行时 `host-mili-tts`（始终 ready），从 Hugging Face `kevinzhow/mili-tts` 下载 GGUF trunk/yomi/音色后 `engine_start` 调 Host API `tts.load`（同样必须落在该应用 data dir）。`GET /api/asr` 返回 `{ready,loaded,modelId,family}`（有 SenseVoice 会话才 `ready`）；`POST /api/asr/transcribe` 接受 `wavBase64` 或 `pcmBase64+sampleRate`。桌面端麦克风由 GUI 进程用系统 API 采集 PCM，再 POST `/api/asr/transcribe`（离线片段，无 live partials）；网页不回退 Web Speech。MCP 仍只做管理、不转写。llama.cpp / audio.cpp / stable-diffusion.cpp 官方包仍仅 Windows x64。
- 内置 Schedules（`release:schedule`，`multiInstance:false`，`category:system`）随仓库 `built-in-apps/schedule/` 打包，manifest 声明 `host.schedule`、`mcp: [{ name: "schedule", command: "host" }]` 与 `skills/schedule/SKILL.md`，按上述 autostart 顺序启动。`ScheduleHost` 通过 `GET/POST /apps/release/schedule/schedule`、`PATCH/DELETE …/{id}`、`POST …/{id}/run`、`GET …/{id}/deliveries`、`POST …/clear-ended`、`POST …/ask` 管理同一 `schedules` 表（`PATCH {paused}` 暂停/恢复，`run` 同 ticker 提醒载荷，投递记录保留最近 50 条且 30 天内，`source` 为 `scheduled`/`run_now`；旧记录缺 `paused` 默认 `false`），`GET …/schedule/events` 只发失效 SSE（`ready`/`changed`，`data: {}`），`GET /apps/release/schedule/focus` 复用长轮询（`kind:"schedule"` 定位）。每运行代次签发 `#scheduleAccess` fragment 与 `x-schedule-access` 请求头，仅 release 路由；静态 iframe 通过 `POST …/ask` 把文案填入主对话输入框（不自动发送、不碰 inbox token）。host MCP `mcp__app-schedule-schedule__focus({scheduleId?: string})` 只前置/定位，不返回或修改内容，写入仍走 `schedule_create/list/view/edit`。
- 设置页 `meta()` 自动合并运行中应用的 MCP servers（`source: "app"`、`appKey`、`appName`）和 skills（`source: "app"`，`path` 为 `app://{key}/{name}`）；工作区/配置来源分别标记 `source: "workspace" | "config"`。应用来源的 MCP/skills 在设置中只读：禁用编辑、删除、启停和技能切换，core 的对应接口也会拒绝修改。

服务进程环境变量：`XGRASS_APP_ID`、`XGRASS_APP_KEY`、`XGRASS_APP_DIR`、`XGRASS_APP_DATA`、`XGRASS_APP_CHANNEL`、`XGRASS_APP_TOKEN`、`XGRASS_APP_MESSAGE_TOKEN`、`XGRASS_APP_MCP_TOKEN`、`XGRASS_AGENT_URL`。每个服务在独立进程组/Job Object 中运行，stop、启动失败回滚和应用退出都会清理整棵进程树。

AppGateway 是独立的 `127.0.0.1:0` listener，实际端口写在 `$XGRASS_HOME/apps/.gateway-port`（退出时清理）。路由：

- `GET /apps/release/{id}/ui/...`、`GET /apps/dev/{taskId}/{id}/ui/...`：静态 UI 文件或 `url` UI 的经校验 302 跳转；应用停止时拒绝。
- `GET /apps/release/{id}/pty?session={sessionId}`、`GET /apps/dev/{taskId}/{id}/pty?session={sessionId}`（WebSocket，仅 loopback、应用 Running 且 `host.pty == true`）：旧行为不传 `owner` 时按 `(appKey, sessionId)` 获取/创建 `owner=user` 用户会话；新 UI 显式传 `owner=user|worker`，仅查找已存在且归属匹配的该 app 会话（`worker` 必须是本 app MCP 会话），不会为缺失 id 或已关闭会话误建用户 PTY，未知 owner 拒绝。连接后先推 `{type:"raw_snapshot", data, truncated}`，再推送 raw 字节 `{type:"data", data}` 和 `{type:"exit"}`；客户端发送 `{type:"input", data}` / `{type:"resize", cols, rows}`。`GET …/pty/sessions` 保持旧字符串列表；`GET …/pty/sessions?view=all` 返回 `{sessions:[{id,owner,name,alive,totalLines}]}`（按创建顺序）；`POST …/pty/sessions` 仍只新建用户会话；`DELETE …/pty/sessions/{sessionId}?owner=user|worker` 只关闭归属匹配的会话并从注册表移除，刷新不复活。关闭 WebSocket/刷新 iframe 不会停止 PTY；关掉宿主应用实例 tab 不停 runtime；应用 stop 或退出会关闭该 app 下的全部用户与 worker 会话。worker MCP 仍只看见并操作 `owner=worker` 会话。新增敏感 PTY 接口（`view=all`、显式 `owner` 的 WS/DELETE）额外校验宿主随该运行代次签发并仅放进 Terminal 实例 UI URL 的 `ptyAccess` 能力值（不是进程 token，不进入摘要/日志/worker 结果，停止即轮换），不信任 loopback/Origin/appKey，也不把进程 token 交给 iframe。内置 Terminal UI 使用 vendor 进 `built-in-apps/terminal/app/ui/vendor/` 的 xterm.js + addon-fit，不进入主 `ui/package.json`。
- `GET /apps/release/{id}/host/activity/events`、`GET /apps/dev/{taskId}/{id}/host/activity/events`：只读 SSE（仅运行中可用），按完整 app key 与运行代次维护有界活动流。`event: snapshot` 首次发送进行中调用与最近完成记录（最多 64 条，条目带 `seq`，快照事件 id 为 `<gen>:<seq>`），随后 `event: activity` 增量（SSE id 为 `<gen>:<seq>`，JSON `{callId, source:"worker", server, tool, phase, ts, detail?}`，`phase` 为 `started|succeeded|failed|cancelled`）。同一调用同一 `callId` 且只有一个结束事件；重连 `Last-Event-ID` 在代次相同且未溢出时补齐缺失增量，溢出或代次变化重发快照，客户端按序号去重且重放不执行命令/不重复抢焦点。`detail` 仅白名单公开字段：普通 app 只操作元数据/稳定错误 `code`，Terminal 仅已验证 worker 会话的 `sessionId`、`submitted`、`alive`、`lineBegin/lineEnd/totalLines/truncated` 等；令牌、命令正文、输出、任意参数/结果、绝对路径和私有用户会话标识绝不进入活动流、历史或日志。停止/卸载清理活动流与订阅，旧代次调用不污染新代次。core 的 `AppRuntime::worker_injection` 按真实 `AppKey` 代理各分支 `DynamicTools`（host、stdio 新建/缓存复用/混合/重名，保留 `load_tools` 与原始 schema/权限/取消/ToolOutcome 且只执行一次），活动事件同时经 `ChatEvent::AppActivity` 转发给 UI 缓存；活动投递失败不影响工具结果。
- `GET /apps/release/{id}/host/settings`、`GET /apps/dev/{taskId}/{id}/host/settings`：所有 running app（不限内置）可读的公开宿主外观快照 `HostSettingsView`（`locale` / `theme` / `palette`（`neutral`/`warm`/`forest`/`ocean`/`dusk`/`graphite`） / `fontSize` / `workdir` / `colorScheme`）。仅 loopback + 运行中，同源 iframe 无需 token；对 settings/events 的 `POST`/`PUT`/`PATCH`/`DELETE` 一律返回 405。快照明确不包含 `apiKey`/`hasApiKey`、`baseUrl`、`webSearchApiKey`、`httpProxy`、CUA/browser 白名单或 permission/agent 策略，绝不复用完整 `settings()`。
- `GET …/host/settings/events`：SSE（`text/event-stream`），连上先推当前 `event: settings` 快照，之后每次宿主保存外观（`save_appearance` 或会改 `workdir`/`locale` 的保存路径）后通过 `AppManager::publish_host_settings()` 广播给所有已连接 app；设置权威在宿主，app 只能把推送当只读 overlay，不得用 inbox 要求改宿主设置。普通 URL 模式应用需要转发宿主 SSE 时，服务端按 `XGRASS_AGENT_URL` + 自身 `XGRASS_APP_KEY` 固定上游并传递 `Last-Event-ID`，不接受任意目标 URL、不开放通配 CORS；可运行示例见 `examples/tasks-app/app/server.js`。
- 内置 Tasks 只读 host 路由仅注册 release：`GET /apps/release/{id}/tasks/board` 返回不带 `data` 层的全量 `{classes, subAgents, tasks}` 投影（任务按 id 升序，todo 保持原顺序、缺 id 用任务 id+序号生成稳定字符串，未知状态不计完成）；`GET /apps/release/{id}/tasks/events` 为只发失效通知的 SSE（建立订阅后先 `event: ready`，之后 `event: changed`，每帧 `data: {}`；停止/撤销/断开立即结束并释放订阅，lag 也发 `changed`）；`GET /apps/release/{id}/focus` 复用现有长轮询（`kind:"task"` 的 `id` 为正整数十进制字符串，返回数据前复核运行期权限，停止时唤醒）。三者均只接受受信任、运行中的内置 `release:tasks`，使用每运行代次签发并放在 iframe URL fragment `#tasksAccess=...` 的 `x-tasks-access` 请求头（不放查询串、不进日志/错误/worker 返回/持久化）；响应 `Cache-Control: no-store`，错误使用 gateway `{code,message}`。复制/重启轮换 token、停止/重启清空 focus；普通应用、dev 路由或伪造声明均不可用。宿主 AppPane 在选中 Tasks 时发送 `xgrass.tasksActive {active}`（切换/加载重发），只接受当前选中且 `builtin === true`、`key === "release:tasks"`、来源为实际 iframe 窗口且 origin 等于记录 URL origin 的 `xgrass.openTaskPreview`（`taskId` 为正安全整数，定位另带正安全 `focusSeq`）；宿主按运行期 URL 记忆最高已接受 `focusSeq`，iframe 刷新不重放旧任务、停止/新运行重置，手动点击不经过序号去重，所有入口复用同一个宿主 `TaskPreview`。
- 内置 Terminal UI 启动时订阅活动 SSE 并拉取 `GET /pty/sessions?view=all`，按键增量合并（版本/请求序号防旧响应覆盖、处理关闭与首次列表并发、冷启动先收到 write、断线重连去重且不重复输出）；存在 Agent 标签页时显示本地化的 Agent 标题与共享输入提示，用户标签页保持私有；首次加载恢复最近操作的仍存在目标，新 `create`/`write` 选中目标 Agent 标签页，读/查不抢焦点；每个 tab 一个 xterm 与显式 `?owner=...&session=...` WebSocket，后台保活；关闭由任一方同步，最后一个 tab 消失时只补一个用户 tab；进程退出不误建用户会话。状态条显示写入/提交、会话存活或退出（退出码未知）、读取的实际行范围与截断、失败；不把 MCP 输入或 `read` 结果写进 xterm。主题/字号/zh-en 文案由内置应用共用的 `theme.css` + `theme.js` 同步：启动时 `GET /host/settings` 并订阅 SSE，实时应用 `html.dark`、`--app-font-size` 与语言，`theme=system` 时同时监听 `prefers-color-scheme`，xterm 配色从同一套令牌读取；`beforeunload` 释放 WS、EventSource、定时器和 xterm。版本升至 `0.2.3`（测量区内层拟合、状态栏回流、末行/末列不再被 14px 留白或悬浮状态卡裁切），已有安装升级替换 `app/` 并保留 `data/`。
- `POST /apps/release/{id}/messages`、`POST /apps/dev/{taskId}/{id}/messages`：需要 `Authorization: Bearer <XGRASS_APP_MESSAGE_TOKEN>`，JSON 体仅接受 `{ "text": "...", "markdown": "...", "metadata": {...} }`（`markdown`/`metadata` 可选，总大小上限 256 KiB，限流每 10 秒 20 条）。消息进入 `$XGRASS_HOME/apps/.inbox.db`（SQLite WAL）的待处理队列；lead 空闲时合并为一次 lead turn，并在 assistant 行挂 `appMessages`（UI 显示为 `AppMessageCard`，lead 摘要提示禁止逐字复述卡片正文）；lead 忙时留在队列等下一次空闲。尚未 drain 的入站消息在重启后仍会保留，直到被合入 lead turn。

UI 左侧栏“新建任务”上方的“应用中心”打开 Launchpad（侧栏收起时改用顶栏网格按钮）：纵向横排操作列表行（左侧 44px 圆角图标按钮与右侧“打开”主按钮两个入口，中间 14px 名称 + DEV/状态/分类徽标、13px 单行省略描述与独立红色错误行，右侧启停/导出/卸载图标按钮；窄屏按钮换行不遮挡，操作进行中禁用冲突操作；内置应用隐藏导出和卸载；普通应用卸载二次确认，`data/` 删除默认不勾选），保留搜索/分类、诊断、空态、刷新、导入 ZIP（dev 包 `task_required` 时选择任务）、取消导出与卸载确认。点击应用/App 消息卡打开右侧可拖拽 `AppPane`（25%–75%，比例持久化在设置 `appSplitRatio`）：顶栏是宿主应用实例标签页（名称、emoji 图标、DEV 徽标、每 tab 的 ×），每个打开项带前端生成的 `instanceId` 作为选中/关闭/React key；`multiInstance` 缺省 true，再次点击 Launchpad 会再开一个同应用的实例 tab，`multiInstance: false` 时只聚焦已打开的那一个应用 tab；worker 的 `app-open {source:"worker"}` 不消费 Launchpad RPC 的 `pendingAppOpensRef` 队列，优先保持当前同 key 实例，否则聚焦最近打开的匹配实例，不存在才新建，并保留已有 iframe/`instanceId`；RPC 与事件乱序不重复建 tab。每个实例各保留一个 keep-alive iframe（非当前 tab 隐藏但保持状态），每个 tab 有独立刷新/错误状态。AppPane 通过 `ChatEvent::AppActivity` 总线缓存最近公开活动，在目标应用宿主栏显示操作中/完成/失败及白名单详情，后台 tab 只显示状态标记，不因活动反复夺焦；活动只是通知，应用 UI 通过 SSE 重读自身权威状态（多实例按 key 共享数据，实例局部选择互不影响）。卸载应用会按 `app.key` 摘掉该应用的全部实例 tab；关 tab 只关 UI（仍对称调用 `apps_close`），不停止应用进程，关最后一个 tab 后右侧栏消失。普通 stdio 可运行示例见 `examples/tasks-app`（共享任务列表 + URL 模式同源 UI + 固定上游 SSE 转发）。

导入 ZIP 只打包 `app/`（永不包含 `data/`），压缩包内不能含 `..`、绝对路径、驱动器前缀、符号链接或 `app/` 之外的文件；zip 内路径不决定 channel，以 manifest 的 `channel` 为准。dev zip 无任务上下文时返回 `task_required`，由 UI 选择已有任务后重试。导出拒绝写进应用自己的 `app/` 或 `data/`；内置应用禁止导出（`builtin_app`）。

### 手机端（Android Apps WebView）

- Android 应用中心（顶栏网格入口）可搜索、分类筛选、查看应用/全局诊断、刷新、打开、启停节点应用；手机只保留一个活动应用视图，不运行本地 Apps 运行时，也不提供 ZIP 导入/导出/卸载或手机文件选择器。关闭应用只释放手机视图并撤销该应用会话（`apps_close`），不停止节点运行时；停止应用会停止节点运行时。
- 打开链路：`POST /api/apps/open` 签发一次性票据，原生不加载 `/apps/__launch` 引导页；通过专用无凭据请求 `POST /apps/__launch/exchange` 换取 `xg_app_*` 应用 Cookie 后写入 WebView，再加载校验过的节点应用 URL。Key、票据与 Cookie 不进入页面 URL/JS/持久化状态/日志；入口 fragment 能力值（如 `tasksAccess`、`libraryAccess`）与既有 query 参数（如 Terminal 的 `ptyAccess`/`session`）原样保留。
- 连接与凭据：已认领节点继续 LAN 优先、原生中继回退；只有当前受信 `relay` 会话复用内存 `RelayAccess` 并附 `X-Xgrass-Relay-Access`，中继 `/api/apps/open` 显式发送与 Server/Host 的 `XGRASS_RELAY_WEB_ORIGIN` 一致的可信 Web Origin（默认 `https://chat.example.com`，配置见 [`deploy-relay.md`](deploy-relay.md)），直连/手填/局域网连接不附加中继凭据。中继票据取票失败不会静默降级为无票请求。
- Worker 的 `app-open {source:"worker"}` 由应用级单一消费者处理：直连在票据有效时直接交换，缺票/过期最多补一次普通 open；中继只取合法 key 并调用一次 `/api/apps/open` 后再交换，不直接交换 SSE 内嵌票据。后台或其他模态占用时只保留同 generation 最近一个待处理 key，回前台可见后再处理。
- 证书限制：OkHttp 的会话信任证书不会传给 System WebView；仅由当前会话 `trustedCertPem` 信任的 LAN 私有 CA 无法安全支持 WebView HTTPS/WSS。WebView 遇到 SSL 错误始终取消并显示明确限制（不调用 `proceed()`、不信任所有用户 CA、不关闭主机名检查、不降级 HTTP），保留原生聊天。使用系统受信证书时可直接走系统信任路径；隔离原生中继默认关闭，仅在试点节点、节点授权与账号认领就绪时验证。
- 内置应用已做移动适配：Library ≤640px 单列列表/详情与返回、Tasks 看板横滑/脑图单指平移与双指缩放、Terminal 视口/键盘 resize 合并与触摸标签、Browser 轻点/单指滚动/合并滚轮。Tasks 在 Android 顶层通过受信 `xgrassTasksNative` 主框架桥（AndroidX WebKit `addWebMessageListener`，仅 `builtin=true && key=release:tasks`）打开原生任务详情，桌面/Web iframe 保留精确父 origin 握手。开发规范见 [`built-in-skills/app-development/SKILL.md`](../built-in-skills/app-development/SKILL.md) §6 `Mobile / WebView`。

常见错误码（管理 API 与工具结果均带可读消息）：`invalid_manifest`、`invalid_id`、`invalid_channel`、`path_escape`、`already_exists`、`task_required`、`invalid_zip`、`zip_slip`、`service_failed`、`wait_timeout`、`dependency_cycle`、`duplicate_service`、`port_conflict`、`unauthorized`、`rate_limited`、`payload_too_large`、`app_stopped`、`unknown_app`、`builtin_app`。

## 数据

`~/.xgrass-chat/xgrass.db`（SQLite，WAL）保存：

- `settings`：提供商列表（含各自的 API Key）、当前提供商/模型、工作目录、Thinking、theme、palette 与字号。
- `schedules`：提醒记录（含 `paused`）；重启后重装下一次触发。
- `schedule_deliveries`：每条定时任务的投递记录（`id`、`schedule_id`、`occurred_at`、`source`），每次写入后保留最近 50 条且 30 天内。
- `meta`：应用自己的标记。

尚未合入 lead turn 的 app 入站消息保存在 `$XGRASS_HOME/apps/.inbox.db`（同样是 SQLite WAL），与 `xgrass.db` 分开，重启后仍会 drain。

会话历史是 append-only JSONL：`$XGRASS_HOME/sessions/--<cwd>--/<session-id>/session.v4.jsonl.zstd`，旁边有 `session.lock` 租约。没有 `messages` 表，也没有旧 `transcript.json` 导入。上传的文件保留在 `<workdir>/.xgrass-chat/uploads/`。

## 开源协议

本仓库以 [Apache License 2.0](../LICENSE) 发布。版权声明见 [NOTICE](../NOTICE)。第三方组件与数据的许可见 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。

## 常用命令

```bash
cargo test -p xgrass-app -p xgrass-harness -p xgrass-core -p xgrass-sandbox
cargo test -p xgrass-host -p xgrass-server
cargo check --workspace --all-targets
pnpm --dir ui test
pnpm --dir ui build
pnpm run test:builtin-apps
node scripts/prepare-sidecar.mjs          # 桌面 dev/build 预处理带 triple 后缀的 Host
node --test scripts/prepare-sidecar.test.mjs  # 无 FRP 下载/打包与 Compose/Caddy 断言
pnpm --dir admin test
pnpm --dir admin lint
pnpm --dir admin build
cd android && ./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug
cd ..
IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh  # 已加载镜像的 Docker 冒烟
bash scripts/relay-integration.sh         # 隔离真实中继验收脚手架（需 Docker 与已加载镜像）
pnpm run tauri dev
pnpm run tauri:build:win
```
