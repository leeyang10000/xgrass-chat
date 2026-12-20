# Docker 与手动 CI / 发布运维说明

> **2026-12-21 更新（Xgrass Web FRP `frp_http_v1`）**：本文以下早期段落保留为历史背景；当前 FRP 约定以 `docs/deploy-frp.md` 为准，以下要点已变更/需注意：
> - `frps` 改为 `vhostHTTPPort = 8080`、强制 TLS（`/etc/frp/tls/server.crt|key` 只读挂载）与 `frps-entrypoint.sh`（缺失 token/证书/私钥拒绝启动）；不再使用 8443/宿主 443。
> - `compose.frp.yaml` 仅映射 `${FRP_IP}:7000:7000` 与 `127.0.0.1:${FRP_VHOST_HTTP_PORT:-18080}:8080`，并要求 `FRP_IP`、`XGRASS_FRPS_AUTH_TOKEN`；默认 profile 仍关闭且基础配置不要求 FRPS 秘密。
> - Server 增加 `XGRASS_FRP_PILOT_NODES`/`CONTROL_DOMAIN`/`PROBE_ADDR`/`LEASE_SECS`/`PROBE_INTERVAL_SECS`；启用前四道门禁（总开关、试点名单、节点本地授权、协议签发）缺一不可，`/v1/keys` 仅在探测成功短租约内返回 `frp_endpoint`。
> - 共享 Caddy 新增独立可回滚 `Caddyfile.nodes` 片段（`*.nodes.example.com` 按需 HTTPS + `ask` + 每请求 `forward_auth`），需要共享全局 `on_demand_tls` 选项，按计划在 `xgrass-mp/server/docker/caddy/shared-host/` 单独评审；Chat 普通发布不覆盖根 Caddyfile 或节点片段。CI 冒烟 Caddy 同时挂载 `Caddyfile.nodes`。
> - 节点 `compose.node.yaml` 保留数据卷/LAN TLS，新增显式 `XGRASS_FRP_ENABLED`（默认 0）、Web Origin、控制 CA/serverName；可选 `./certs/frps-token` 缺失时仍可启动。LAN overlay 为 `compose.node.lan.yaml`。transport token 不属于同步响应。
> - 普通发布白名单/备份已纳入 `Caddyfile.nodes`、`compose.node.yaml`、`env.node.example`；FRP 边缘激活/回滚使用独立审批工作流 `deploy-frp.yml`（`production-frp`，固定摘要），不重建 MySQL、不 `down -v`。
> - 验证状态：离线 Rust/UI 测试通过；本环境 Docker daemon 不可用，临时 MySQL ignored、Compose 实测、镜像构建、`docker-smoke.sh`、真实 v0.72.1 互通与预发布均**未执行**，生产保持关闭。详见 `docs/deploy-frp.md` 与 `docs/release-acceptance.md` 2026-12-21 节。

本文件覆盖 `deploy/docker/` 下的 Server、frps、节点 Harness 发布镜像、控制面/节点 Compose、手动 CI 与手动发布工作流，以及与 `xgrass-mp` 共享边缘 Caddy 的部署约束。节点 Harness 镜像由**独立的手动** `publish-harness.yml` 构建并推送到 ACR、同时发布 GitHub Release（compose + env 示例 + 各平台二进制），**不随 Server 发布/部署**；日常 `ci.yml` 仍不构建 Harness 镜像。裸机/桌面运行方式仍然有效，见根 `README.md` 与 `docs/deploy-frp.md`。

> **重要状态**
> - 当前交付为**手动触发**的 CI（`.github/workflows/ci.yml`）、手动 Server 发布/受控部署（`.github/workflows/publish-server.yml`）与独立手动 Harness 发布（`.github/workflows/publish-harness.yml`，只推镜像/发 Release，不 SSH、不部署主机）；不再在 push/PR 自动发布，也不使用 GHCR。发布目标为阿里云个人版 ACR：`registry.example.com/xgrass`。
> - 发布镜像仓库：`xgrass-chat-server`、`xgrass-frps`（随 Server 部署）与 `xgrass-harness`（独立发布、不部署）。**严禁向 mp 使用的 `xgrass-server` 仓库推送任何 Chat 标签。**
> - **FRP 默认关闭**（`frp_http_v1` 代码已落地，真实双端互通与预发布未执行），详见 `docs/deploy-frp.md`；生产默认只需要单公网 IP 给共享 Caddy。不要在公开环境启用 `frp` profile 或声称隧道可用。
> - 本次仓库变更只完成代码、配置、本地验证和运维文档；真实 ACR 推送、GitHub Actions 执行、SSH 部署、共享边缘首次切换、真实 HTTPS 证书与 FRP 互通均需运维按第 6 节另行执行和验收。

## 依赖与固定版本

| 组件 | 版本 / 固定方式 |
|---|---|
| Docker Engine + Buildx | 支持 `linux/amd64` 多阶段构建；`docker compose` **≥ 2.24.4**（CI override 使用 `!override`） |
| Rust builder | `rust:1.89.0-bookworm`，已用 `cargo build --locked --release` 验证 Server/Harness 可用（workspace `rust-version = 1.89`；日常 CI 冒烟仍只构建 Server/frps，Harness 由 `publish-harness.yml` 独立构建） |
| UI builder | Node `22.24.0`（`node:22-bookworm-slim`）+ 固定 pnpm `10.34.10` |
| 运行时基础镜像 | `debian:bookworm-slim`，Dockerfile 中以镜像 digest 固定 |
| Caddy | `caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0`（Caddy v2.11.9） |
| FRP | `v0.72.1`（`scripts/fetch-frp.mjs` 固定版本与 SHA-256，在构建阶段按目标平台下载） |

基础镜像固定 digest（已在本地拉取/构建验证内容）：

- `node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e`（Node v22.24.0）
- `rust:1.89.0-bookworm@sha256:948f9b08a66e7fe01b03a98ef1c7568292e07ec2e4fe90d88c07bb14563c84ff`（rustc 1.89.0）
- `debian:bookworm-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc`（Debian 12.15）
- Caddy 见上表（v2.11.9）

## 镜像命名与契约

`IMAGE_PREFIX` 必须是**不带末尾斜杠**的 ACR 命名空间前缀；生产固定为：

```text
IMAGE_PREFIX=registry.example.com/xgrass
```

| 组件 | 本地测试标签（CI/冒烟） | 远端 ACR 镜像 | 发布标签 |
|---|---|---|---|
| Server | `xgrass-local/xgrass-server:test` | `${IMAGE_PREFIX}/xgrass-chat-server:${IMAGE_TAG}` | 手动输入的 `tag` + 本次 `${GITHUB_SHA::7}`（相同则去重） |
| frps | `xgrass-local/xgrass-frps:test` | `${IMAGE_PREFIX}/xgrass-frps:${IMAGE_TAG}` | 同上 |
| Harness（节点） | `xgrass-local/xgrass-harness:test`（仅 `SMOKE_INCLUDE_HARNESS=1` 本地可选构建） | `${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}` | 独立 `publish-harness.yml`：手动输入 `tag` + 本次 `${GITHUB_SHA::7}`（相同则去重），并发布 GitHub Release `harness-<tag>` |

- **必须避开 mp 同名镜像**：`xgrass-mp` 的 `server/docker-compose.acr.yml` 已使用 `.../xgrass/xgrass-server:latest`。Chat 发布工作流、ACR overlay 与生产配置都固定使用 `xgrass-chat-server`，不能只改网络别名；如 ACR 中已有非 Chat 归属的同名仓库，停止发布并由 ACR 管理员确认。
- 本地基础 Compose 的 Server 镜像名为 `${SERVER_IMAGE_NAME:-xgrass-chat-server}`；CI 临时 env 显式设置 `SERVER_IMAGE_NAME=xgrass-server` 以运行已加载的本地镜像。`compose.acr.yaml` 固定 Server 仓库为 `xgrass-chat-server`，不读取、不接受 `SERVER_IMAGE_NAME` 覆盖。
- 两张发布镜像均以固定 UID/GID `10001:10001` 非 root 运行，预建可写 `HOME` 与 `/data`；Server 设置 `STOPSIGNAL SIGINT` 并验证限时正常停止。
- `xgrass-chat-server`：`/usr/local/bin/xgrass-server`，聊天 UI 在 `/app/ui`，管理后台 SPA 在 `/app/admin`，`XGRASS_SERVER_DATA_DIR=/data`、`XGRASS_UI_DIR=/app/ui`、`XGRASS_ADMIN_DIR=/app/admin`，默认 `CMD ["serve"]`；按 Host（默认 `chat-admin.example.com`，`XGRASS_ADMIN_HOSTS`）提供 `admin/dist`，其余 Host 仍提供聊天 UI；`/data/server-master.key` 与 CLI 子命令共用，数据库连接只由 `XGRASS_SERVER_DATABASE_URL` 指向 MySQL 8.4（应用不创建/删除数据库，也不读取旧 `/data/server.db`）。运行镜像不包含 MySQL 客户端运行库或 `frpc`/`frps`。
- `xgrass-frps`：仅含 `/usr/local/bin/frps`，默认 `CMD ["-c", "/etc/frp/frps.toml"]`，配置只读挂载；容器内控制口 `7000`、HTTP 虚拟主机口 `8080`（仅回环/内网，由共享 Caddy 反代）。不包含 `frpc`。
- 节点 Harness 由独立的 `publish-harness.yml` 发布到 ACR 并挂 GitHub Release，不随 Server 发布/部署：`Dockerfile.harness` 用于构建 `xgrass-harness`；容器 Harness 不含 `frps`、不发布 Host 端口、不挂 Docker socket。
- 仅复制运行所需产物与 `THIRD_PARTY_NOTICES.md`；`.dockerignore` 排除 `.git`、所有 `target`、`node_modules`、`ui/dist`、`src-tauri/binaries`、安装包、本地缓存、真实 env、证书/私钥、数据库和运行目录。

## Compose 文件契约

| 文件 | 用途 | 关键约束 |
|---|---|---|
| `deploy/docker/compose.control.yaml` | 控制面基础文件 | 项目名固定 `xgrass-control`；把 `./data/server`（或 `${XGRASS_CONTROL_DATA_DIR}/server`）绑定到 `/data`，把 `./data/mysql` 绑定到 `/var/lib/mysql`；新增 `mysql:8.4` 服务（`restart: unless-stopped`、InnoDB/utf8mb4、默认时区 `+08:00`（应用时间仍 UTC）、仅 `control` 网络、不发布宿主端口、应用账号 TCP `127.0.0.1` 对 `xgrass_chat` 执行 `SELECT 1` 的健康检查）。`server` 通过 `depends_on.mysql.condition: service_healthy` 等待 MySQL，只注入 `XGRASS_SERVER_DATABASE_URL=mysql://xgrass:${MYSQL_PASSWORD}@mysql:3306/xgrass_chat`，不传 root 密码；保留健康检查、`XGRASS_SERVER_BIND=0.0.0.0`、`/app/ui`、`/app/admin`（`XGRASS_ADMIN_DIR`）、`XGRASS_ADMIN_HOSTS`（默认 `chat-admin.example.com`）、`/data/server-master.key`。**已删除生产 Caddy 服务及 `caddy_data`/`caddy_config` 卷定义和 `CONTROL_IP`/`XGRASS_SITE_ADDRESS`**（不删除宿主机已有旧卷）。`server` 仅接入 `control` 网络，并把 `127.0.0.1:3100:3100` 映射给 host 网络的共享 Caddy（`CHAT_UPSTREAM=127.0.0.1:3100`）；不要对公网暴露 3100，也不再使用共享 `proxy` 网络。基础 `frps` 不带宿主端口映射。 |
| `deploy/docker/compose.acr.yaml` | 生产 ACR 覆盖层 | **有实际作用**：固定 `server` 镜像为 `${IMAGE_PREFIX}/xgrass-chat-server:${IMAGE_TAG}`、`frps` 为 `${IMAGE_PREFIX}/xgrass-frps:${IMAGE_TAG}`、`mysql` 为 `${IMAGE_PREFIX}/mysql:8.4`（不跟随 Server 发布 tag）；两文件都要求 env 提供 `IMAGE_PREFIX` 和 `IMAGE_TAG`（Compose 逐文件插值后才合并，前缀来自 env 文件而非只在 overlay 默认值）。目标 ACR 的 `xgrass/mysql:8.4` 镜像存在性由运维切换前确认，渲染成功不代表已拉取。生产 pull/up 必须同时带 `compose.control.yaml` + `compose.acr.yaml`，**不带 `compose.ci.yaml`**；不引入 build。 |
| `deploy/docker/compose.frp.yaml` | 实验性 FRP 端口覆盖 | 仅添加 `frps` 的 `${FRP_IP:?...}:7000:7000` 和 `127.0.0.1:${FRP_VHOST_HTTP_PORT:-18080}:8080`。默认部署不需要 `FRP_IP`；实验启用还必须加 `--profile frp`，并提供 `XGRASS_FRPS_AUTH_TOKEN`、控制 TLS 目录；缺 `FRP_IP` 或 token 在解析/启动阶段失败。**不再映射宿主 443**（由共享 Caddy 独占）。生产默认不开 FRP，也不宣称 FRP 端到端可用。 |
| `deploy/docker/compose.node.yaml` | 节点栈 | 项目名 `xgrass-node`，只运行 Harness；无端口、无 Docker socket；镜像 `${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}`（由 `publish-harness.yml` 独立发布，不随 Server 构建/部署）；透传 `XGRASS_LOGIN_EMAIL`/`XGRASS_LOGIN_PASSWORD`（默认空，不内置密码）。LAN overlay 为 `compose.node.lan.yaml`（`--lan`，仍不发布 3443）。 |
| `deploy/docker/compose.ci.yaml` | **仅 CI/本地冒烟**覆盖 | 完整临时 `caddy` 服务（固定 digest，仅接 `control`，挂载 `Caddyfile` + `Caddyfile.site` + `Caddyfile.nodes`，`CHAT_UPSTREAM=server:3100`，站点变量 `http://chat.example.com`/`http://chat-server.example.com`，并注入 `CHAT_FRP_ASK_URL`/`CHAT_FRP_VHOST_UPSTREAM`）；仅映射 `127.0.0.1:${CI_CONTROL_HTTP_PORT}:80`；`frps` 两条 loopback 高端口（7000 控制、8080 HTTP vhost）；`server.ports` 用 `!override []` 取消生产 loopback 3100。不得用于生产。 |

## 环境变量契约

`.env.control`、`.env.node`、`.env.release`、`deploy/docker/certs/` 均已加入 `.gitignore` 和 `.dockerignore`；示例文件 `*.example` 保留、不含真实密钥。

- 生产控制面文件位于 `/root/xgrass-chat/.env.control`（由运维创建，已有不覆盖，权限 `600`）；本地仓库可复制到 `deploy/docker/.env.control`。`XGRASS_ALLOWED_ORIGINS` 应包含 `https://chat.example.com,https://chat-admin.example.com`（同源管理后台由 `https://chat-admin.example.com` 提供）。
- 生产节点文件位于节点部署目录的 `.env.node`（权限 `600`），模板见 `deploy/docker/env.node.example`。推荐首次 `up` 前填写 `XGRASS_SERVER_URL`、`XGRASS_LOGIN_EMAIL`、`XGRASS_LOGIN_PASSWORD`，Harness 在首次启动时用账号邮箱密码入网并把加密的 `xgd_` 设备凭据保存到 `harness_data` 卷；之后重启复用卷内 `xgd_`，不会再次用密码请求 `/v1/auth/login`。**密码只允许存在本地 `600` 的 `.env.node`/运行时环境变量，禁止写入镜像、日志、Compose 默认值或 Git。**
- `.env.release` **只包含** `IMAGE_PREFIX` 与 `IMAGE_TAG`（固定为已发布 7 位提交 SHA），不含密码；生产部署以第二个 `--env-file` 加载，shell 继承的同名变量会覆盖 env-file，因此命令中必须清理 `IMAGE_PREFIX`、`IMAGE_TAG`、`SERVER_IMAGE_NAME`、`COMPOSE_PROFILES` 以及 `MYSQL_ROOT_PASSWORD`、`MYSQL_PASSWORD`、`XGRASS_SERVER_DATABASE_URL` 等 MySQL/URL 覆盖变量。
- `XGRASS_SERVER_DATABASE_URL` 只由 Compose 从 `MYSQL_PASSWORD` 派生并注入 `server`，不要把 root 密码放进该 URL 或传给 `server` 容器。`XGRASS_TEST_MYSQL_ADMIN_URL` 与它完全不同，仅 Rust 隔离测试工具读取，绝不指向生产库。

`env.control.example` 关键值（两个密码在模板中**留空**，由运维分别随机生成，例如各 32 字节 hex；直接拼 URL 时 `MYSQL_PASSWORD` 只用 URL 安全字符 `A-Z a-z 0-9 - _ . ~`，不要把百分号编码值当作 MySQL 原密码）：

```text
IMAGE_PREFIX=registry.example.com/xgrass
IMAGE_TAG=replace-with-published-sha7      # 替换为 publish-server 已发布的 7 位 SHA tag
MYSQL_ROOT_PASSWORD=
MYSQL_PASSWORD=
XGRASS_ALLOWED_ORIGINS=https://chat.example.com,https://chat-admin.example.com
XGRASS_FRP_ENABLED=0
```

已有 `/root/xgrass-chat/data/mysql` 目录时只改 `.env.control` 里的两个密码**不会**修改 MySQL 库内已有账号密码；需先在 MySQL 内同步轮换应用/root 密码，再更新 `.env.control` 并重建相关容器。

`env.node.example` 关键值：

```text
IMAGE_PREFIX=registry.example.com/xgrass
IMAGE_TAG=replace-with-published-sha7
XGRASS_SERVER_URL=https://chat-server.example.com
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_LOGIN_EMAIL=
XGRASS_LOGIN_PASSWORD=
XGRASS_TLS_CERT=/etc/xgrass/certs/node.crt
XGRASS_TLS_KEY=/etc/xgrass/certs/node.key
```

`IMAGE_TAG` 使用 `publish-harness.yml` 发布的 7 位提交 SHA（`xgrass-harness` 独立 tag）。`XGRASS_LOGIN_EMAIL`/`XGRASS_LOGIN_PASSWORD` 默认留空；两者与 `XGRASS_SERVER_URL` 三件套齐全才在容器首次启动时自动登录入网，只填登录项而不齐会启动失败，不降级成未入网常驻。登录成功后卷内已有 `xgd_`，之后重启会跳过 HTTP 登录，env 仍可保留（或留空）。

`XGRASS_ALLOWED_ORIGINS` 说明：Web 与 Admin 均为同源 `/v1` 请求，管理后台控制面应配置为 `https://chat.example.com,https://chat-admin.example.com`；上面节点示例仅保留 `https://chat.example.com` 是节点转发兼容示例，若节点侧需要接受管理来源则一并加入。

FRP 实验变量默认关闭；`XGRASS_FRPS_AUTH_TOKEN`、`FRP_IP` 仅在实验启用时配置，示例中默认注释。Compose 只把所需变量通过 `environment:` 显式传入服务，不把整份 env 注入每个容器。

## 源码构建与本地冒烟

要求本机 `docker`、`curl`、`node`（CI 使用 Node 22）与 Docker Compose ≥ 2.24.4。**Windows 上请用 WSL/Linux Bash 执行 Docker 冒烟**，避免 Git Bash 路径转换；本脚本只使用已加载的 `xgrass-local` 测试标签，不构建、不拉取候选镜像、不推送、不访问真实 DNS/ACME。

```bash
set -euo pipefail
for component in server frps; do
  docker buildx build --platform linux/amd64 --load --provenance=false --sbom=false \
    -f "deploy/docker/Dockerfile.$component" -t "xgrass-local/xgrass-$component:test" .
done
IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh
```

`scripts/docker-smoke.sh` 验证：

1. **配置矩阵（Node 断言 `config --format json`）**：生产 ACR 示例值下 base、`control+acr`、忽略 `SERVER_IMAGE_NAME` 的 ACR override、`control+acr+frp` 与 CI 分别断言预期 MySQL/Server/frps/本地镜像：base 用 `mysql:8.4`，ACR/override/FRP 用 `${IMAGE_PREFIX}/mysql:8.4`（不跟随标签），CI 用 `mysql:8.4` 且不引用 ACR。断言控制面数据为 bind mount（`data/server`→`/data`、`data/mysql`→`/var/lib/mysql`）而非命名卷、MySQL 仅 `control` 网络且无宿主端口、Server 依赖 MySQL healthy、Server 只得到指向 `xgrass_chat` 的应用 URL 且无 root 密码变量、健康检查使用容器内应用账号从 `127.0.0.1` 执行 `SELECT 1`；同时保留项目名、无 `caddy` 服务/卷、无 `proxy` 网络、生产 Server 仅 `127.0.0.1:3100:3100`、FRP 仅 `FRP_IP:7000:7000` 与 `127.0.0.1:18080:8080`（从不映射 443/8443）、Node 无端口/无 Docker socket、CI 取消 Server 3100 且仅三条 loopback 端口和本地镜像等断言；缺 `FRP_IP`、`IMAGE_PREFIX`、`IMAGE_TAG`、`MYSQL_ROOT_PASSWORD`、`MYSQL_PASSWORD` 的负例分别只缺目标变量并必须失败。
2. 镜像非 root `10001:10001`、`STOPSIGNAL SIGINT`、二进制不混装、版本 v0.72.1、`frps verify`、挂载 `Caddyfile` + `Caddyfile.site` 并注入 HTTP 变量（含 `CHAT_ADMIN_SITE`）后的 `caddy validate`、`/app/ui/index.html` 与 `/app/admin/index.html` 存在、可写 `/data`。默认只检查 Server 与 frps 两张镜像；`SMOKE_INCLUDE_HARNESS=1` 时才额外检查本地已加载的 `xgrass-harness:test` 镜像与节点容器。
3. 隔离控制栈（含 MySQL、`frps` 与临时 `caddy`）：等待 MySQL 健康并核对无宿主端口、全新卷无 `server.db`；内网 `/health` 200 `{"ok":true}`，Web `chat.example.com` 的 `/`、真实 JS、favicon、SPA 深链、HEAD `/`，POST 非 API 405；Admin `chat-admin.example.com` 的 `/`（`<div id="root">`）、深链、`/v1/auth/me` 匿名 401 JSON、`/health` 边缘 404；两域 `/v1/unknown-smoke-route` JSON 404 `not_found`、`/v1/auth/me` 匿名 JSON 401；裸 `/v1`、`/v1/` 与 `/internal*`、`/health*` 三域边缘 404（POST `/internal/frp-plugin` 不返回插件 JSON）；API 域 `/`、静态资源、深链、`/v10/test` 均 404 且无 SPA；内网无效 Login 仍返回 `reject:true`。
4. Server 重建（`--force-recreate --no-deps ... server`）断言 Server CID 变化、MySQL CID 不变、主密钥内容仅比较不打印且一致、无 `server.db`，CLI 签码在重建后登记成功；MySQL 保卷重建另在独立临时项目验证重建 MySQL 容器但卷不变、重建并重连 Server 后原账号可登录取回数据。默认跳过节点 Harness enroll/status/start 容器检查（需 `SMOKE_INCLUDE_HARNESS=1` 且加载本地 harness 镜像时按旧流程验证无端口/401/SIGINT）。
5. 失败时打印脱敏诊断（扩展脱敏完整 MySQL URL 与密码环境变量），不回显密码/完整 URL/渲染配置；EXIT 清理只删除本轮临时项目/卷/容器，不做全局 prune。

### 本地配置、专用测试 MySQL 实例与 CLI

以下仅用于本地/隔离验证，不展示真实凭据；如 `docker ps`/`compose config` 输出包含本地测试密码，不要粘贴到工单或日志。节点仍使用 SQLite WAL，测试管理员 URL 仅用于一次性测试实例，与生产 `XGRASS_SERVER_DATABASE_URL` 隔离。

Linux / macOS：

```bash
# 1) 启动一次性 MySQL 8.4（专用端口与独立临时卷；用完删除，不连接生产）
docker volume create xgrass-mysql-dev-data
docker run -d --name xgrass-mysql-dev \
  -e MYSQL_ROOT_PASSWORD='<local-test-root>' -e MYSQL_ROOT_HOST=% \
  -p 127.0.0.1:33306:3306 -v xgrass-mysql-dev-data:/var/lib/mysql \
  mysql:8.4 --character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci --default-time-zone=+08:00
# 等待就绪后预建应用库与账号（仅本地测试密码）
docker exec xgrass-mysql-dev mysql -uroot -p'<local-test-root>' -e "
CREATE DATABASE IF NOT EXISTS xgrass_chat CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin;
CREATE USER IF NOT EXISTS 'xgrass'@'%' IDENTIFIED BY '<local-app-password>';
GRANT ALL PRIVILEGES ON xgrass_chat.* TO 'xgrass'@'%';
FLUSH PRIVILEGES;"
# 2) 启动 Server 与 CLI（主密钥保存在数据目录，不在 MySQL）
export XGRASS_SERVER_DATABASE_URL='mysql://xgrass:<local-app-password>@127.0.0.1:33306/xgrass_chat'
cargo run -p xgrass-server -- serve
cargo run -p xgrass-server -- enroll-code --ttl-minutes 30
cargo run -p xgrass-server -- create-user --email admin@example.com --password '<local-admin-password>'
# 3) 真库隔离测试：管理员 URL 只指向这个一次性实例；测试会自动创建/删除 xgrass_t_<uuid> 库
export XGRASS_TEST_MYSQL_ADMIN_URL='mysql://root:<local-test-root>@127.0.0.1:33306/mysql'
cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2
cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --test-threads=1
unset XGRASS_TEST_MYSQL_ADMIN_URL XGRASS_SERVER_DATABASE_URL
# 4) 清理专用测试实例与临时卷
docker rm -f xgrass-mysql-dev
docker volume rm xgrass-mysql-dev-data
```

PowerShell：

```powershell
docker volume create xgrass-mysql-dev-data
docker run -d --name xgrass-mysql-dev `
  -e MYSQL_ROOT_PASSWORD='<local-test-root>' -e MYSQL_ROOT_HOST=% `
  -p 127.0.0.1:33306:3306 -v xgrass-mysql-dev-data:/var/lib/mysql `
  mysql:8.4 --character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci --default-time-zone=+08:00
docker exec xgrass-mysql-dev mysql -uroot -p'<local-test-root>' -e "CREATE DATABASE IF NOT EXISTS xgrass_chat CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin; CREATE USER IF NOT EXISTS 'xgrass'@'%' IDENTIFIED BY '<local-app-password>'; GRANT ALL PRIVILEGES ON xgrass_chat.* TO 'xgrass'@'%'; FLUSH PRIVILEGES;"
$env:XGRASS_SERVER_DATABASE_URL = 'mysql://xgrass:<local-app-password>@127.0.0.1:33306/xgrass_chat'
cargo run -p xgrass-server -- serve
cargo run -p xgrass-server -- enroll-code --ttl-minutes 30
cargo run -p xgrass-server -- create-user --email admin@example.com --password '<local-admin-password>'
$env:XGRASS_TEST_MYSQL_ADMIN_URL = 'mysql://root:<local-test-root>@127.0.0.1:33306/mysql'
cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2
cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --test-threads=1
Remove-Item Env:XGRASS_TEST_MYSQL_ADMIN_URL, Env:XGRASS_SERVER_DATABASE_URL
docker rm -f xgrass-mysql-dev
docker volume rm xgrass-mysql-dev-data
```

Docker 控制面数据目录（生产在 `/root/xgrass-chat/data/`）：`server` 保存 `/data/server-master.key`（与原主密钥配套备份），`mysql` 保存 MySQL 8.4 数据目录；MySQL 数据由 MySQL 自身一致性 dump 备份，不能只备份 `data/server`。

## 手动 CI（`.github/workflows/ci.yml`）

- 只有 `workflow_dispatch`，顶层 `permissions: contents: read`；**不登录任何 registry、不推送、不 SSH、不生成发布 artifact**，也移除了旧的 publish outputs、资格判断、`docker-publish` job、GHCR 登录与 `packages: write`。
- 保留 Rust 三平台矩阵（`xgrass-app`/`xgrass-core`/`xgrass-host`/`xgrass-server` 默认测试与 `--all-targets` check；Server/Host 使用 `--locked`；**CI 不再编译/测试 `xgrass-harness` crate，也不再构建 Harness sidecar 二进制或镜像**）、UI 与 admin 构建及 UI 测试、内置应用测试、Node 22 的 FRP 下载器测试、Buildx 仅构建 Server 与 frps 两张 `linux/amd64` 本地 load 镜像并执行 `scripts/docker-smoke.sh`（Docker job 自带独立 Compose MySQL，不依赖 Rust job 服务）。
- 新增独立 `ubuntu-latest` MySQL job（不挂到跨平台矩阵）：`services.mysql` 使用官方 `mysql:8.4`，随机宿主端口并通过 `job.services.mysql.ports[3306]` 取端口；仅该临时服务使用临时管理员（可建删临时库），等待 runner 能通过 TCP 登录后才测试，`XGRASS_TEST_MYSQL_ADMIN_URL` 只注入相应测试步骤。先执行 `-- --ignored --list` 校验 Server store、FRP、API 与 Host sync 各至少一个预期用例，缺组直接失败；随后按第 E 节命令运行（Server `--test-threads=2`、Host sync `--test-threads=1`），不使用 `continue-on-error`。
- 手动 CI 与发布工作流相互独立；发布前必须人工确认同一提交 SHA 的手动 CI 已通过，发布工作流会重新构建镜像，**不声称复用 CI 镜像**。

## 手动发布与受控部署（`.github/workflows/publish-server.yml`）

### 触发、权限与前置

- 仅 `workflow_dispatch`，`contents: read`；固定并发组 `publish-server` 且 `cancel-in-progress: false`，设置 job 超时。
- 输入：
  - `tag`：必填字符串，默认 `latest`；登录前按 Docker tag 规则 `^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$` 校验，拒绝空值、换行/空白以及冒充其他 7 位十六进制 SHA 的输入；同时总是推送 `${GITHUB_SHA::7}`（无 `sha-` 前缀），重复则去重。
  - `deploy`：必填 boolean，默认 **true**（Run workflow 默认会部署）；**首次迁移或仅发布必须显式取消勾选**。
- 发布前准备：手动 CI 对同一 SHA 通过；ACR 管理员预建并确认 `xgrass/xgrass-chat-server`、`xgrass/xgrass-frps` 两仓归属与权限（如存在非 Chat 同名仓库必须停止；本 workflow 不构建/推送 `xgrass-harness`，后者由独立 `publish-harness.yml` 发布），并确认 ACR 中存在 `xgrass/mysql:8.4` 镜像供首次切换预置（`compose.acr.yaml` 的 `${IMAGE_PREFIX}/mysql:8.4`，不跟随 Server tag；渲染配置成功不代表已拉取）；workflow 文件必须已在默认分支以便 Actions 页面可手动运行；若分支保护依赖旧的自动 CI 检查，需由管理员调整检查规则（本工作流不会在 push/PR 自动触发）。
- 受保护的 `production` environment 仅用于 deploy job；维护者需在仓库设置中为其配置受信部署分支/tag 与 required reviewers 审批。

### Secrets

| Secret | 使用 job | 说明 |
|---|---|---|
| `ACR_USERNAME` / `ACR_PASSWORD` | publish、deploy | 阿里云 ACR 登录；deploy 远端 `docker login --password-stdin` |
| `DEPLOY_HOST` / `DEPLOY_USER` / `DEPLOY_PASSWORD` / `DEPLOY_FINGERPRINT` | deploy（仅 `deploy=true`） | SSH/SCP 主机、用户、密码与主机 SHA256 指纹（SSH 与 SCP 均校验指纹） |

凭据只经 env 传给步骤/远端脚本；不把用户输入拼进 shell；禁用命令跟踪；不打印 env/config、token 或密钥。`deploy=false` 时 deploy job 被跳过，不读取部署凭据、不连接服务器。

### 发布 job

1. checkout 不保留凭据；登录前校验 tag 并生成两张镜像（`xgrass-chat-server`、`xgrass-frps`）的完整引用（每张两个标签；与 SHA7 相同时去重）。
2. 使用 `docker/login-action` 登录 ACR，`docker/setup-buildx-action` 创建 builder；两份 Dockerfile 分别构建 `linux/amd64`、`push: true`、`provenance: false`、`sbom: false`，缓存 scope 独立（`publish-xgrass-chat-server` / `publish-xgrass-frps`），写入 OCI source/revision 标签；本 workflow 不构建或推送 `xgrass-harness`（独立 `publish-harness.yml` 只推该镜像并发布 Release，不部署）。
3. 两个构建步骤 `continue-on-error: true`，随后 `if: always()` 记录每张镜像的完整引用、digest、源提交 SHA、推送结果（部分失败明确标出）；最后“Require all images pushed” gate 要求两张都成功且 digest 合法，否则 job 失败，deploy 依赖失败不会执行。

### 部署 job（仅 `needs.publish.result == 'success' && inputs.deploy == true`）

同一 commit checkout；使用 `appleboy/ssh-action` / `appleboy/scp-action`，均校验 `DEPLOY_FINGERPRINT`；远端脚本使用 Bash 严格模式（`set -Eeuo pipefail` / `set -euo pipefail`），无命令跟踪。

1. **预检**：确认 `/root/xgrass-chat/.env.control` 已由运维创建、共享边缘 Caddy 已按第 5 节迁移且正在运行（`network_mode: host`）。只认 `/root/caddy`、`/opt/caddy` 中与运行容器挂载源（`/etc/caddy/Caddyfile`、目录 `/etc/caddy/sites`）、Compose 项目/配置文件标签、容器内 `sites/chat.caddy` 与 `import /etc/caddy/sites/*.caddy` 唯一对应的目录；缺失、含 `notes.caddy` 或有歧义直接失败并提示第 6 节，**绝不回退覆盖根 Caddyfile**。预检通过后创建本次 run 独立暂存目录 `/root/xgrass-chat/.deploy/staging/<run_id>-<run_attempt>`。
2. **SCP 白名单**：仅上传 `deploy/docker/` 下 `compose.control.yaml`、`compose.acr.yaml`、`compose.frp.yaml`、`env.control.example`、`frps.toml`、`Caddyfile.site`（`strip_components: 2` 平铺到暂存目录）。禁止上传真实 `.env*`、证书、整个目录，也不覆盖 `/root/xgrass-chat/.env.control`。
3. **备份与更新本地配置**：远端核对暂存目录只含六个预期文件，创建 `/root/xgrass-chat/.deploy/backups/<UTC时间>-<pid>/`，保存旧白名单文件、旧 `.env.release`、旧边缘 `sites/chat.caddy` 和旧 Server 容器 image ID/RepoDigest/配置引用到 `metadata.txt`；随后用暂存文件更新 `/root/xgrass-chat` 下正式白名单文件。备份放在边缘导入 glob 之外。
4. **释放文件**：写入仅含 `IMAGE_PREFIX`（固定 ACR 前缀）与 `IMAGE_TAG`（本次 SHA7，不接受旧 `.env.control`/`latest`）的临时 `.env.release.tmp.<pid>`，用 `--env-file .env.control --env-file <tmp>` 和 `-f compose.control.yaml -f compose.acr.yaml` 执行 `config -q` 验收通过后再同目录原子 `mv` 为 `.env.release`；所有正常/回滚 Compose 调用都在子 shell 中清理 `IMAGE_PREFIX`/`IMAGE_TAG`/`SERVER_IMAGE_NAME`/`COMPOSE_PROFILES` 以及 `MYSQL_ROOT_PASSWORD`/`MYSQL_PASSWORD`/`XGRASS_SERVER_DATABASE_URL` 等继承覆盖变量，只使用 `.env.control`/`.env.release`。
5. **MySQL 前置检查（安装新配置且 `config -q` 后、设置 `SERVER_CHANGED=1` 前）**：仅检查同项目 `ctl ps -q mysql` 容器存在、running 且 health=`healthy`。缺失或不健康立即失败，给出首次预置指引（运维在独立暂存目录用新 control+acr 文件预置并 `up -d --wait mysql`），走现有配置/释放文件回滚，**不触碰旧 Server**。日常发布不创建、不升级、不删除、不重建 MySQL；若需首次预置，见“首次切换操作手册”。
6. **拉取与部署 Server**：`docker login --password-stdin` 后仅执行 `pull server`；核对本地 `RepoDigests` 精确包含发布输出 `.../xgrass-chat-server@sha256:...`；再 `up -d --no-deps --wait --wait-timeout 120 server`，核对运行容器镜像 ID 与拉取镜像一致，并执行容器内 `curl -fsS http://127.0.0.1:3100/health` 确认 `{"ok":true}`。禁止 `--build`、`--remove-orphans`、操作 MySQL/frps 或 mp/notes 服务。
7. **更新共享边缘站点（仅 Server 健康后）**：只在边缘 `sites/chat.caddy` 所在目录创建不以 `.caddy` 结尾的临时文件，经目录挂载在容器内 `cat + cmp` 核对内容后同目录原子替换；容器内核对新内容，执行完整 `caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile` 后 `caddy reload`（**失败也不得改跑 `compose up` 或重建边缘**）。随后用新 Server 镜像内的 curl 共享边缘容器网络命名空间，以 `--resolve` 指向 `127.0.0.1:443` 验证三域（Web `/` 200 SPA、Admin `/` 200 管理 SPA、Web/Admin/API `/v1/auth/me` 401 JSON、Web/Admin `/health` 404、API `/` 404）以及 `mp.example.com/healthz`、`admin.example.com/` 200；证书首次签发期间有限重试。
8. **失败回滚与非零退出**：任何阶段失败由 EXIT trap 记录失败阶段；若已替换边缘站点，先恢复旧 `sites/chat.caddy` 并重新 `caddy validate` + `caddy reload`；恢复旧 Compose/release 配置与旧 `.env.release`；若 Server 已变更且记录了旧镜像 ID，用临时 Compose override 固定旧镜像（`pull_policy: never`）重启 Server 并检查健康，旧镜像缺失/健康失败则停止 Server 并标记需人工处理，**不自动还原、不删除或清空数据卷**。MySQL 检查失败时旧 Server 未被触碰。镜像回滚不回滚数据库。首次部署无旧版本时明确报告首次部署失败。所有失败都非零退出，summary 只作记录、不掩盖失败。
9. **成功记录**：在备份 `metadata.txt` 追加本次已部署 ref/digest/image ID/源 SHA/边缘目录，写 `.deploy/backups/latest.txt`，清理本次暂存目录并输出 `DEPLOY_RESULT=success`；部署步骤日志与 job summary 记录实际结果。

## 域名、Caddy 路由与同源约束

采用 Web/Admin/API 三域、共享 `xgrass-mp` 边缘 Caddy：

- Web：`https://chat.example.com`（`Chat Web site`），镜像内已含 UI，SPA 与 `/v1/*` 同源；Web 保持空 baseUrl、同源 `/v1`、Cookie/CSRF。
- Admin：`https://chat-admin.example.com`（`Chat Admin site`），镜像内已含管理后台 SPA（`/app/admin`），按 Host 路由同源提供管理 UI 与 `/v1/*`；管理员 Web Cookie/CSRF 同源。
- API：`https://chat-server.example.com`（`Chat API site`），桌面端与节点登记/同步使用此地址（`XGRASS_SERVER_URL=https://chat-server.example.com`）。
- 不承诺跨域共享会话；`XGRASS_ALLOWED_ORIGINS` 建议配置 `https://chat.example.com,https://chat-admin.example.com`。

唯一站点源文件为 `deploy/docker/Caddyfile.site`（只有站点块，无全局选项；站点变量 `{$CHAT_WEB_SITE:chat.example.com}`、`{$CHAT_ADMIN_SITE:chat-admin.example.com}`、`{$CHAT_API_SITE:chat-server.example.com}`，上游 `{$CHAT_UPSTREAM:127.0.0.1:3100}`），从 `xgrass-mp` 原样复制为 `sites/chat.caddy`，后续必须同步两仓：

1. 三域先用有序 `route` 拦截 `/internal`、`/internal/*`、`/health`、`/health/*` 所有方法，边缘 404，不返回 Server JSON、健康或 SPA。
2. 三域仅将 `/v1/*` 反代 API；裸 `/v1`、`/v1/` 显式边缘 404；不用 `/v1*` 匹配 `/v10`；不使用 `handle_path` 剥前缀，保留路径、查询、方法和代理头。
3. Web 与 Admin 域其余 GET/HEAD 反代 Server（分别由 Host 提供聊天 SPA / 管理后台 SPA，深链可用），其它方法 405；API 域其余全部 404，绝不回 SPA。
4. `deploy/docker/Caddyfile` **仅供冒烟**：相对 `import Caddyfile.site`，另设仅测试的 `http://localhost` 入口代理 `/v1/*`，其余 404，供 Harness 以 `--network container:<caddy>` + `http://localhost` 登记/同步；生产只复制 `Caddyfile.site` 到共享边缘 `sites/`，不复制带 `localhost` 的入口。

共享边缘 Caddy 使用 `network_mode: host`，不能解析 Docker DNS。Chat `server` 只把 `127.0.0.1:3100` 映射到容器 3100，由 Caddy `CHAT_UPSTREAM=127.0.0.1:3100` 反代；不要把 3100 绑到 `0.0.0.0`。`control` 网络仅用于控制面内部（Server/MySQL/frps）。

默认生产只需要共享边缘占用的 TCP 80/443（及 443/UDP）；单公网 IP、FRP 关闭。FRP 实验启用方式与端口冲突见 `docs/deploy-frp.md`。

## 配置示例与本地启动

```bash
cp deploy/docker/env.control.example deploy/docker/.env.control
cp deploy/docker/env.node.example deploy/docker/.env.node
chmod 600 deploy/docker/.env.control deploy/docker/.env.node
# 编辑占位符：ACR 前缀、已发布 SHA7 IMAGE_TAG、两个分别随机的 MySQL 密码、域名、Node 证书路径等
```

本地控制面可像下面这样操作（生产目录为 `/root/xgrass-chat`，并额外加载 `.env.release`；不要带 `compose.ci.yaml`）：

```bash
# 本地仓库示例（已填 deploy/docker/.env.control，含 MYSQL_ROOT_PASSWORD / MYSQL_PASSWORD）
control() { docker compose -p xgrass-control --env-file deploy/docker/.env.control -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml "$@"; }
node_stack() { docker compose -p xgrass-node --env-file deploy/docker/.env.node -f deploy/docker/compose.node.yaml "$@"; }
control config -q                       # 失败时可读错误，但不要直接粘贴/打印完整 config
control pull mysql                      # 首次或镜像更新前；目标 ACR 镜像存在性由运维确认
control up -d --wait --wait-timeout 180 mysql
control ps -q mysql
control up -d --no-deps --wait --wait-timeout 120 server
control exec -T server curl -fsS http://127.0.0.1:3100/health
control exec -T server xgrass-server enroll-code
control exec -T mysql sh -c 'MYSQL_PWD="$MYSQL_PASSWORD" mysql --protocol=TCP -h 127.0.0.1 -uxgrass -D xgrass_chat -e "SELECT 1"' >/dev/null
node_stack config -q
```

本地仅验证时也可以直接用 base `compose.control.yaml` + 官方 `mysql:8.4`（不加载 `compose.acr.yaml`），仍需在独立 env 中提供 `MYSQL_ROOT_PASSWORD` 与 `MYSQL_PASSWORD`；生产/ACR 必须按上文使用 `compose.control.yaml` + `compose.acr.yaml`。生产数据目录 `/root/xgrass-chat/data/server`（主密钥）与 `/root/xgrass-chat/data/mysql`（MySQL 数据）都要保留。

生产共享边缘目录由 `xgrass-mp` 仓库 `server/docker/caddy/shared-host/` 管理；Chat 只发布 `sites/chat.caddy`，不要在本仓库启动生产 Caddy。

## 节点（推荐邮箱登录，直接常驻）

节点只运行 `harness`：`/data` 命名卷、**无 `ports`**、允许出网、不挂 Docker socket。生产环境变量：

```text
XGRASS_SERVER_URL=https://chat-server.example.com
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_LOGIN_EMAIL=you@example.com
XGRASS_LOGIN_PASSWORD=<local-only-password>
XGRASS_TLS_CERT=/etc/xgrass/certs/node.crt
XGRASS_TLS_KEY=/etc/xgrass/certs/node.key
```

**推荐流程**：复制并填写 `env.node.example` 为 `.env.node`（`chmod 600`），填好 `XGRASS_SERVER_URL`、`XGRASS_LOGIN_EMAIL`、`XGRASS_LOGIN_PASSWORD`、`XGRASS_ALLOWED_ORIGINS` 及证书路径后直接：

```bash
node_stack up -d
```

Harness 首次启动会在同一进程内用邮箱密码登录 Server、完成本节点入网并立即同步默认 `xg_` key；该 key 自动归属该账号并出现在 `GET /v1/keys`，**不再需要手动粘贴 claim**。登录会话只用于本次入网且会尽力 logout，密码不落盘；卷内仅保存已有的加密 `xgd_`，重启后复用 `xgd_` 跳过登录。密码不得写进镜像、日志、compose 默认值、示例 env 或 shell 历史。

证书目录 `deploy/docker/certs` 以只读方式挂载到 `/etc/xgrass/certs`，必须允许 UID/GID `10001` 读取（例如目录 `0755`、证书 `0644`，或 `0640` 并让 GID 10001 可读）。证书必须匹配实际签发的节点域名（`xgrass-<id>.nodes.example.com`）；优先为每个节点签发独立证书。续期后需要重启 `harness`：

```bash
# 替换 deploy/docker/certs/node.crt 与 node.key 后
node_stack restart harness
```

无证书时容器可在 loopback 启动离线 HTTP，但不能当作生产 TLS 配置；不要设置空证书路径冒充有效证书（Compose 对空值不传 TLS 路径，生产 `env.node` 应填真实路径）。

`crates/xgrass-host/src/cli.rs::open_cli_store` 与 `lib.rs::start_host` 竞争 `DataDirLock`，**禁止对运行中的节点执行 `exec ... enroll/status/keys/login`**。

### 可选：enroll-code 管理员流程（仍需手动 claim）

仍保留一次性 `xe_` 登记码路径，适合管理员登记或离线环境。**必须先 `node_stack stop harness`**，再运行一次性登记容器：

```bash
control() { docker compose -p xgrass-control --env-file deploy/docker/.env.control -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml "$@"; }
node_stack() { docker compose -p xgrass-node --env-file deploy/docker/.env.node -f deploy/docker/compose.node.yaml "$@"; }
node_stack stop harness
control exec -T server xgrass-server enroll-code
read -rs CODE
node_stack run --rm --no-deps harness enroll --server-url https://chat-server.example.com --code "$CODE"
unset CODE
node_stack run --rm --no-deps harness status
node_stack up -d
```

enroll-code 节点不绑定账号 owner，同步后的 `xg_` key 仍需登录账号后在 UI/API 手动 `POST /v1/keys/claim` 认领；账号邮箱登录也不能抢占该 `harness_id`。一次性码只在本地交互输入，不要写进日志、镜像、示例 env 或 shell 历史。节点首次登记前可用空证书目录，但启动 TLS 服务前必须备齐证书；重新登记前先 `node_stack stop harness`。

## 首次迁移、日常发布与回滚

> 本节步骤只写入运维文档，本轮未执行；必须在维护窗口、另获授权后由运维操作。生产严禁 `docker compose down -v`、卷清理或整机 prune。

### 0. 首次切换操作手册（Server SQLite -> MySQL 8.4，必须另行授权）

> 这不是无损升级：新 Server 只使用空 MySQL，不读取、不删除、不修改旧 `/data/server.db` 及 WAL/SHM，也不导入旧用户、会话、节点、认领或 FRP 记录。未获明确确认不要执行切换。

1. **维护窗口与备份**：停写并停止旧 `server`；备份旧 SQLite 的一致快照（`server.db` 及 `-wal`/`-shm`，停服或用 SQLite 备份方式）、旧 `server-master.key`、旧 `/root/xgrass-chat` 配置/`.env.control`/`.env.release`、旧 Compose 回滚基线与旧 Server 镜像 ID/digest。确认接受空库，或暂停切换等待另行迁移（本期没有自动导入）。
2. **独立暂存目录预置 MySQL**：在新版本 control+acr 文件所在独立暂存目录（不覆盖 `/root/xgrass-chat` 线上旧 Compose 回滚基线）使用**相同项目名** `xgrass-control`、**相同** `.env.control`（补齐 `MYSQL_ROOT_PASSWORD`/`MYSQL_PASSWORD`）与有效 release 变量（`IMAGE_PREFIX`、`IMAGE_TAG`），清理 shell 继承的 MySQL/镜像覆盖变量。执行 `ctl pull mysql`（确认目标 ACR `xgrass/mysql:8.4` 镜像 digest）与 `ctl up -d --wait --wait-timeout 180 mysql`；**不带 `--remove-orphans`**，不启动/重建 Server，不操作旧 Server 容器或现有卷。
3. **验证 MySQL 预置**：确认同项目 `ctl ps -q mysql` 唯一、running 且 health=`healthy`，容器内应用账号经 `127.0.0.1` TCP 对 `xgrass_chat` 执行 `SELECT 1` 成功，`/root/xgrass-chat/data/server` 与 `/root/xgrass-chat/data/mysql` 存在；记录新建的 MySQL 容器/卷与旧 Server 回滚基线。若 `data/server` 中已有密文则必须配对原主密钥；全新库首次启动会生成新主密钥，需立即纳入受保护备份。
4. **验证通过后才发布 Server**：执行手动发布工作流或受控 `ctl pull server` + `ctl up -d --no-deps --wait --wait-timeout 120 server`（不要带 `--remove-orphans`）。`publish-server.yml` 在安装新配置并 `config -q` 后会检查 `ctl ps -q mysql` 存在且健康，失败会回滚新配置/释放文件且不触碰旧 Server。
5. **切换影响与回退边界**：旧节点需重新登记（重新签发 device credential），原账号/会话/PAT 需重建，节点 key 需重新认领与同步，FRP 凭据重新签发；旧 `server.db`/WAL/SHM 与旧主密钥原样保留供人工核对。镜像回滚不回滚 MySQL；跨 SQLite/MySQL 版本回退必须先停写、人工核对数据分叉，不能承诺自动回灌或自动迁移。

### 1. 首次迁移前核对

确认两仓版本、受保护 `production` environment、Secrets（ACR + 部署四项）、ACR 三仓/`xgrass/mysql:8.4` 归属、DNS A/AAAA 指向 `chat.example.com`/`chat-server.example.com`（以及既有 mp/admin）、80/443 可达及 Caddy 邮箱。记录 mp `/healthz`、admin `/` 基线、现有容器项目/挂载、卷、镜像 digest；备份边缘配置、站点、Chat 配置及旧 SQLite 一致快照与旧主密钥。确认是否有旧 Chat 独立 Caddy 占用 80/443，若有由运维在窗口内仅停移旧 Chat caddy，保留其卷。确认 notes 下线授权和回退办法，冻结其发布任务。

### 2. 同 SHA 手动 CI、仅发布、准备共享边缘与 Chat 控制面

1. 在 Actions 手动执行同提交 SHA 的 `CI` 并等待通过，再运行 `Publish server images` 且 **deploy=false**；确认两张镜像（Server、frps）摘要。
2. 确认共享边缘 Caddy 为 `network_mode: host`，且 `CHAT_UPSTREAM=127.0.0.1:3100`（mp `shared-host` compose 已注入）。不要再创建或依赖 Docker 网络 `proxy`。
3. 将白名单六文件平铺到 `/root/xgrass-chat`（可从发布工作流暂存或由运维同步）：`compose.control.yaml`、`compose.acr.yaml`、`compose.frp.yaml`、`env.control.example`、`frps.toml`、`Caddyfile.site`。从 `env.control.example` 创建并核对 `/root/xgrass-chat/.env.control`（已有不覆盖，权限 `600`），准备 `/root/xgrass-chat/.env.release`（仅 `IMAGE_PREFIX` 固定前缀和已发布 SHA7，权限 `600`，不含密码）。
4. 检查 Compose 项目名 `xgrass-control` 与 `/root/xgrass-chat/data/` 的对应关系，不能因目录变化意外挂到空数据目录。登录 ACR 后先按上文“0. 首次切换操作手册”在相同项目 `xgrass-control` 预置并验证 MySQL，再在该目录执行（注意清理 shell 继承变量）：

```bash
cd /root/xgrass-chat
unset IMAGE_PREFIX IMAGE_TAG SERVER_IMAGE_NAME COMPOSE_PROFILES \
  MYSQL_ROOT_PASSWORD MYSQL_PASSWORD XGRASS_SERVER_DATABASE_URL
ctl() { docker compose --env-file .env.control --env-file .env.release -f compose.control.yaml -f compose.acr.yaml "$@"; }
ctl config -q
ctl pull mysql
ctl up -d --wait --wait-timeout 180 mysql
ctl ps -q mysql
# 验证 MySQL healthy 与应用账号 TCP SELECT 1 后，再拉取/启动 Server。
ctl pull server
# 比对拉取的镜像 RepoDigests/digest 与发布摘要，一致才继续。
ctl up -d --no-deps --wait --wait-timeout 120 server
ctl exec -T server curl -fsS http://127.0.0.1:3100/health
```

### 3. 共享边缘切换（维护窗口，一次）

1. 检查宿主 `curl -fsS http://127.0.0.1:3100/health` 返回 `{"ok":true}`（仅 loopback，Caddy host 网络经此反代）。
2. 将 `xgrass-mp` 仓库新的 `server/docker/caddy/shared-host/` 配置在边缘目录外暂存，确认 `sites/` 目录内容并完整 `caddy validate`（见该目录 `README.md`）。
3. 确定实际边缘目录与 Compose 项目，保留 `.env`、`www/xgrass`、证书卷；只同步审核过的文件，将旧 `notes.caddy` 移到导入目录外。
4. 因挂载和环境变化，在维护窗口内于边缘目录执行一次：
   `docker compose up -d --no-deps --force-recreate caddy`（可能短暂中断 mp/admin，**不能仅 reload**；此操作不属于日常 workflow）。

### 4. 切换后验证与停旧 notes

验证唯一边缘监听、HTTPS 证书、第 3 节双域核心断言、mp `/healthz` 与 admin `/` 基线、notes 站点不再导入；人工验证 Web 登录/CSRF 与节点登记 URL。通过后按已核实的 notes 目录、项目名和原 compose 文件组合仅 `stop` notes 栈，保留数据、卷和恢复配置；DNS 清理由运维单独确认。后续日常 `deploy=true` 不再执行首次迁移步骤。

### 5. 日常发布与失败回滚

- 日常发布：Actions 手动触发 `Publish server images`（勾选默认 `deploy=true`，建议 `tag` 使用可追溯版本或默认 `latest`，实际部署始终固定本次 SHA7）；工作流按第 4 节流程预检 → 备份 → 拉取校验 → 仅重建 server → 更新共享边缘站点 → 验证/回滚。
- **首次切换失败回滚**：恢复旧边缘 compose、Caddyfile、站点和挂载，按原项目重建边缘，必要时按原配置恢复 notes，复验 mp/admin；Chat 数据卷不动。
- **日常失败回滚**：工作流自动恢复旧 `sites/chat.caddy` 并校验/重载边缘，恢复旧 Compose 与 release 文件，并按备份中记录的旧 Server 镜像 ID 尝试回退（必要时临时 image override）；启动旧镜像前需确认数据/schema 兼容。若旧镜像不兼容或健康失败，工作流会停止自动回退并停止 Server、标记人工处理，不自动还原或清空任何数据；由运维按升级前备份恢复。无旧版本时报告首次部署失败。
- 边缘/notes 相关回退细节见 `xgrass-mp/server/docker/caddy/shared-host/README.md`：旧 notes 发布任务如再次执行可能把 `notes.caddy` 写回导入目录，运维须停用其发布入口或撤销写权限。

## 数据传输、备份、升级与回滚（运维）

升级前先停写并做**一致备份**，备份权限限制为仅管理员可读（例如 `umask 077`），备份介质与生产分离；不得只备份 `data/server`、直接复制运行中的 MySQL 数据目录或用生产 `down -v` 代替备份：

- 控制面 MySQL：停止写流量/停止 `server` 后，通过应用账号在 `mysql` 容器内做一致性逻辑 dump（InnoDB `--single-transaction`，核对退出码/PIPESTATUS，失败不得当作成功备份）：

```bash
cd /root/xgrass-chat
umask 077
ctl() { docker compose --env-file .env.control --env-file .env.release -f compose.control.yaml -f compose.acr.yaml "$@"; }
ctl stop -t 10 server
set +e
ctl exec -T mysql sh -c 'MYSQL_PWD="$MYSQL_PASSWORD" mysqldump --single-transaction --no-tablespaces --routines --events --triggers -uxgrass xgrass_chat' \
  | gzip > "/var/backups/xgrass-db-$(date -u +%Y%m%dT%H%M%SZ).sql.gz"
dump_status=("${PIPESTATUS[@]}")
[ "${dump_status[0]}" -eq 0 ] && [ "${dump_status[1]}" -eq 0 ]
```

- 同一时期的主密钥与配置：从 `/root/xgrass-chat/data/server`（或外部 `XGRASS_SERVER_MASTER_KEY_FILE` 路径）备份 `server-master.key`，与 MySQL dump **配套保存**但分开保护；同时备份 `/root/xgrass-chat/.env.control`、`.env.release`、白名单配置及 `.deploy/backups/`（旧 release 与边缘站点备份）。不得只保存其中一份。
- 隔离恢复演练：在隔离临时项目/临时 MySQL 8.4 实例恢复该 dump 并放置**同一时期匹配的** `server-master.key`，启动隔离 Server，确认能登录并读取已认领 key、验证 FRP 密文解密；确认无误后才可用于生产恢复。禁止在生产直接 `down -v`、删除卷或覆盖当前密钥。
- 共享边缘：独立备份 `caddy` 项目的 `caddy_data`/`caddy_config` 卷、`.env`、`www/xgrass`、Caddyfile、docker-compose.yml、sites/。
- 节点：节点仍按 **SQLite WAL** 备份；停止 `harness` 后备份 `xgrass-node_harness_data`（含节点 SQLite 数据库与 WAL、`harness-master.key`、应用/工作区数据）。

手工升级步骤：优先使用 `publish-server.yml`；手工时更新 `.env.release` / `.env.node` 中的固定 SHA7 标签 → 确认同项目 MySQL 已由运维预置且健康 → `ctl pull server && ctl up -d --no-deps --wait server`（仅控制面 server，带 control+acr；不自动升级/重建 MySQL）→ `node_stack pull && node_stack up -d --wait` → 检查健康/日志。回滚：恢复旧 `.env.release` 与配置，固定旧镜像 digest/ID 后 `pull` + `up -d --no-deps --wait server`。**镜像回滚不回滚数据库**；若 MySQL schema/数据不兼容，需要停写并按升级前 MySQL 一致 dump 与匹配主密钥恢复；跨 SQLite/MySQL 版本回退必须停写并人工核对数据分叉，不能承诺自动回灌。正常停机使用 `control down` / `node_stack down`，**不要使用 `down -v`**（除非明确确认要删除命名卷和数据）；共享边缘 Caddy 不随 Chat 栈停机或重建。

## 容器内 Harness 的受限功能

- 内置应用（Terminal / Library / Tasks / Browser）为宿主侧静态 UI + host MCP：Terminal/Library/Tasks 随镜像提供；Browser 需要本机 Edge/Chrome，镜像内没有浏览器引擎，不能使用 Browser 应用。
- 不包含桌面 CUA sidecar、桌面窗口/托盘/截图/安全存储等桌面能力，也不提供桌面 GUI。
- 镜像不含 Python/Node 运行时用于任意应用的 `services`、文档抽取脚本等外部依赖；需要这些能力的自定义应用应在自定义镜像中补齐运行时。Terminal 使用 Debian 自带 shell（`bash`/`sh`）。
- Host 默认只监听 `127.0.0.1:3443`，同容器 `frpc` 由 Host 管理；不发布 Host 端口。LAN 验证使用 overlay `compose.node.lan.yaml`（`--lan`，仍不发布 3443）。
- FRP 隧道代码已按 `frp_http_v1` 实现，**默认关闭**；真实双端互通与预发布见 `docs/deploy-frp.md`，未通过前不得声称生产可用。

## FRP 状态（以 `docs/deploy-frp.md` 为准）

当前契约（不要再按 8443 / 仅 Login+NewProxy 的旧方案操作）：

- `frps.toml`：`bindPort=7000`、`vhostHTTPPort=8080`、`vhostHTTPTimeout=86400`、`transport.tls.force=true`、插件 `Login,NewProxy,NewWorkConn,CloseProxy`；控制证书与公网 Web 证书分开。`frps-entrypoint.sh` 在 token/证书缺失时拒绝启动。
- `compose.frp.yaml` 只映射 `${FRP_IP}:7000:7000` 与 `127.0.0.1:18080:8080`，**不再映射宿主 443**。启用还需 `FRP_IP`、`XGRASS_FRPS_AUTH_TOKEN`、控制 TLS 目录；默认 profile 仍关闭。
- Server 四道门禁：总开关、试点名单、节点本地授权、协议签发。`/v1/keys` 只在探测成功的短租约内返回 `frp_endpoint`。
- 共享 Caddy 独立片段 `Caddyfile.nodes`；全局 `on_demand_tls ask` 需 `xgrass-mp` 单独评审。普通 Chat 发布不覆盖根 Caddyfile。

生产保持 `XGRASS_FRP_ENABLED=0`，不要把 `frps verify`、容器启动或负例插件拒绝当作互通验收通过。公网 DNS、真实证书、跨机聊天/SSE/Apps WSS 仍待 F 阶段与单独批准。

## 故障排查

- `docker compose ... config -q` 校验插值（错误可读但要脱敏，不要直接打印/粘贴完整 `compose config`、渲染环境或密码）；`caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile` 与 `frps verify -c /etc/frp/frps.toml` 应使用与运行相同的固定版本镜像。排查 `IMAGE_PREFIX`/`IMAGE_TAG`/`MYSQL_*` 被 shell 环境变量抢占时，在子 shell 中先 `unset IMAGE_PREFIX IMAGE_TAG SERVER_IMAGE_NAME COMPOSE_PROFILES MYSQL_ROOT_PASSWORD MYSQL_PASSWORD XGRASS_SERVER_DATABASE_URL`。
- 控制面不健康：查看 `control ps`、`control logs server`（日志应脱敏，勿直接外发密码/URL）；确认容器内与宿主机 loopback `curl http://127.0.0.1:3100/health` 均返回 `{"ok":true}`，且 `docker port` 只显示 `127.0.0.1:3100`。确认共享 Caddy 为 host 网络且 `CHAT_UPSTREAM=127.0.0.1:3100`。
- MySQL/Server 启动失败：确认同项目 `control ps -q mysql` 存在且 `healthy`，容器内应用账号经 `127.0.0.1` TCP 对 `xgrass_chat` `SELECT 1` 成功，MySQL 无宿主端口；`server` 日志若提示 `XGRASS_SERVER_DATABASE_URL` 缺失/格式/连接/schema 阶段，先核对 `.env.control` 两个密码、仅 URL 安全字符及网络 `control`。MYSQL 密码变更不会自动更新已有 `data/mysql` 目录内账号。若提示已有密文但 `server-master.key` 缺失或损坏，停止写入并从配套备份恢复原密钥，不要让应用覆盖或生成新密钥。
- 测试环境：`XGRASS_TEST_MYSQL_ADMIN_URL` 只供 ignored 真库测试连接一次性 MySQL 8.4 测试实例，必须与 `XGRASS_SERVER_DATABASE_URL` 分开；缺失该变量或连接/建删库失败时测试直接失败，不应用生产库或未隔离实例。
- 共享边缘证书/路由：确认 `chat.example.com`、`chat-server.example.com`（及既有 mp/admin）DNS 指向边缘主机、80/443 可达；检查 `/internal*`、`/health*`、裸 `/v1` 公网应为 404，Web SPA 与 Web/API 的 `/v1/*` 正常。生产只使用共享边缘 `sites/chat.caddy`，不要运行 `deploy/docker/Caddyfile` 的 `localhost` 入口。
- 发布失败：查看 publish job summary 的每张镜像完整引用/digest/outcome 与“Require all images pushed”日志；查看 deploy job 日志中的 `DEPLOY_FAILED stage=...`、`ROLLBACK_*`、`backup_dir`。缺 `.env.control`、边缘未迁移/有歧义会预检直接失败；边缘校验失败不会重启或重建共享 Caddy。
- 节点启动失败：检查 `/data` 卷权限（UID/GID 10001）与 `/etc/xgrass/certs` 只读文件权限；检查 `XGRASS_TLS_CERT`/`KEY` 成对且文件存在；检查日志中是否有 `lan_requires_tls` 或证书加载错误。
- 登记失败：确认一次性码未过期/未使用、`XGRASS_SERVER_URL=https://chat-server.example.com` 与登记时一致、HTTPS 证书受信任；重新登记先 `node_stack stop harness`，不要对运行中节点执行 `exec ... status/enroll/keys`。
