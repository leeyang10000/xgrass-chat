# Docker 与 CI 部署 / 运维说明

本文件覆盖 `deploy/docker/` 下的 Server、frps、Harness 三张 `linux/amd64` 镜像、两份独立 Compose（控制面 `xgrass-control` 与节点 `xgrass-node`）以及 CI 的构建、冒烟、发布流程。裸机/桌面运行方式仍然有效，见根 `README.md` 与 `docs/deploy-frp.md`。

> **重要状态**
> - 容器镜像、Compose、自动冒烟和 GHCR CI 流程可用；本地验收证据见 `docs/release-acceptance.md`。
> - **FRP 默认关闭，当前固定 v0.72.1 的 Host `frpc` 与 Server 插件/认证协议尚未互通**，详见 `docs/deploy-frp.md` 与下文「FRP 状态」。不要在公开环境启用 `frp` profile 或声称隧道可用。
> - 公网 DNS、真实 ACME 证书、跨机聊天/SSE/Apps WSS 与 GHCR 远端发布**未验证**，需要按 `docs/release-acceptance.md` 第④项在真实环境另行验收。

## 依赖与固定版本

| 组件 | 版本 / 固定方式 |
|---|---|
| Docker Engine + Buildx | 支持 `linux/amd64` 多阶段构建；`docker compose` **≥ 2.24.4**（CI override 使用 `!override`） |
| Rust builder | `rust:1.89.0-bookworm`，已用 `cargo build --locked --release` 验证 Server/Harness 可用（workspace `rust-version = 1.89`） |
| UI builder | Node `22.24.0`（`node:22-bookworm-slim`）+ 固定 pnpm `10.34.10` |
| 运行时基础镜像 | `debian:bookworm-slim`，Dockerfile 中以镜像 digest 固定 |
| Caddy | `caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0`（Caddy v2.11.9） |
| FRP | `v0.72.1`（`scripts/fetch-frp.mjs` 固定版本与 SHA-256，在构建阶段按目标平台下载） |

镜像名：

- `ghcr.io/<owner>/<repo>/xgrass-server:<tag>`
- `ghcr.io/<owner>/<repo>/xgrass-frps:<tag>`
- `ghcr.io/<owner>/<repo>/xgrass-harness:<tag>`

基础镜像固定 digest（均已在本地拉取/构建验证内容）：

- `node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e`（Node v22.24.0）
- `rust:1.89.0-bookworm@sha256:948f9b08a66e7fe01b03a98ef1c7568292e07ec2e4fe90d88c07bb14563c84ff`（rustc 1.89.0）
- `debian:bookworm-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc`（Debian 12.15）
- Caddy 见下表 `caddy:2-alpine@sha256:003a...`（v2.11.9）

`IMAGE_PREFIX` 必须是小写 `ghcr.io/<owner>/<repo>` 且**不能带末尾斜杠**；`IMAGE_TAG` 使用固定版本标签。CI 本地冒烟使用 `IMAGE_PREFIX=xgrass-local`、`IMAGE_TAG=test`。

## 镜像契约

- 三张镜像均以固定 UID/GID `10001:10001` 非 root 运行，预建可写 `HOME` 与 `/data`；Server/Harness 设置 `STOPSIGNAL SIGINT` 并验证限时正常停止。
- `xgrass-server`：`/usr/local/bin/xgrass-server`，UI 在 `/app/ui`，`XGRASS_SERVER_DATA_DIR=/data`、`XGRASS_UI_DIR=/app/ui`，默认 `CMD ["serve"]`；`/data/server.db`、`/data/server-master.key` 与 CLI 子命令共用。不包含 `frpc`/`frps`。
- `xgrass-frps`：仅含 `/usr/local/bin/frps`，默认 `CMD ["-c", "/etc/frp/frps.toml"]`，配置只读挂载；容器内控制口 `7000`、HTTPS 虚拟主机口 `8443`。不包含 `frpc`。
- `xgrass-harness`：仅含 `/usr/local/bin/xgrass-harness` 与 `/usr/local/bin/frpc`；`XGRASS_FRPC_PATH=/usr/local/bin/frpc`、`XGRASS_HOME=/data`、`XGRASS_BUILTIN_APPS=/app/built-in-apps`、`XGRASS_BUILTIN_SKILLS=/app/built-in-skills`；默认 `serve --bind 127.0.0.1 --port 3443`。不包含 `frps`，不发布 Host 端口，不挂 Docker socket。
- 仅复制运行所需产物与 `THIRD_PARTY_NOTICES.md`；`.dockerignore` 排除 `.git`、所有 `target`、`node_modules`、`ui/dist`、`src-tauri/binaries`、安装包、本地缓存、真实 env、证书/私钥、数据库和运行目录。

## 源码构建与自动冒烟

在仓库根执行（与 CI 本地冒烟使用同一套镜像标签）：

```bash
for component in server frps harness; do
  docker buildx build --platform linux/amd64 --load \
    -f "deploy/docker/Dockerfile.$component" \
    -t "xgrass-local/xgrass-$component:test" . || exit 1
done
IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh
```

`scripts/docker-smoke.sh` 只接受已加载镜像，不构建、不拉取候选镜像、不访问公网 DNS/ACME；它会在临时项目名和临时卷中验证配置、非 root、二进制不混装、版本、`frps verify`、`caddy validate`、控制面/探针/路由拒绝/插件拒绝响应、重建卷持久化、SIGINT 停机重启、离线 Harness 401 与一次性登记码 enroll/status/后续启动，并在退出时只清理本轮资源。失败时打印脱敏诊断，不使用 `set -x`，不做全局 prune。

## 私有 GHCR 登录与发布

GHCR 包可能是私有的；每台需要 `docker pull` 的主机先登录（使用有 `read:packages` 权限的 PAT，不要把令牌写入仓库或 shell 历史）：

```bash
printf '%s' "$GHCR_TOKEN" | docker login ghcr.io -u <github-user> --password-stdin
```

CI（`.github/workflows/ci.yml`）：

- `rust` 三系统矩阵与 `ui` 全部步骤保留；PR（含 fork）只验证，不登录、不推送、无 `packages: write`。
- `docker` job 用 Node 22 跑 `node --test scripts/fetch-frp.test.mjs`，构建三张 `xgrass-local/xgrass-*:test` 镜像并执行 `scripts/docker-smoke.sh`，构建时写入 OCI `source`/`revision` 标签。
- 仅 `main` push 和合法 `vMAJOR.MINOR.PATCH`（可带合法预发布后缀，不接受 `+build`）push 才把通过冒烟的三张镜像 `docker save` 为短期 artifact 并记录镜像 ID；非匹配 `v*` tag 明确跳过发布。
- 独立 `docker-publish` 需要 `[rust, ui, docker]` 全部成功，下载同一 artifact 后 `docker load` 并按记录的镜像 ID 核对，不重新构建；登录 `ghcr.io` 后把已测的 `xgrass-local/xgrass-*:test` **先 `docker tag` 到 GHCR 引用再 `docker push`**，顺序是三张 `sha-<提交前12位>`，然后 `main` 或去掉 `v` 的完整版本标签（不带 `latest`，版本 tag 不会覆盖 `main`）。任一失败会列出已成功推送的引用并失败退出；成功摘要包含三张 digest。
- **GHCR 包可见性与权限继承需在远端单独核实**，不能假定自动继承仓库可见性；远端 CI 运行与拉取验证也需要有权限的事件实际触发后完成。

## 配置示例

```bash
cp deploy/docker/env.control.example deploy/docker/.env.control
cp deploy/docker/env.node.example deploy/docker/.env.node
chmod 600 deploy/docker/.env.control deploy/docker/.env.node
# 编辑占位符：IMAGE_PREFIX、IMAGE_TAG、CONTROL_IP/FRP_IP、域名、Node 证书路径等
```

`.env.control`、`.env.node`、`deploy/docker/certs/` 已加入 `.gitignore` 和 `.dockerignore`；示例文件 `*.example` 保留。控制面与节点使用独立项目名、独立命名卷：

- `xgrass-control_server_data`：Server 数据库与主密钥
- `xgrass-control_caddy_data` / `xgrass-control_caddy_config`：Caddy 证书与配置
- `xgrass-node_harness_data`：节点数据目录

Compose 只把示例变量通过 `environment:` 显式传入所需服务，不把整份 env 注入每个容器。

## 两台主机：控制面

生产要求控制面宿主与 FRP 宿主具备**两个独立可绑定的 IP**（`CONTROL_IP`、`FRP_IP`）：

| 宿主机 IP | 端口映射 | 服务 |
|---|---|---|
| `CONTROL_IP` | `80:80`、`443:443` | Caddy（ACME、控制域名 HTTPS） |
| `FRP_IP` | `7000:7000`、`443:8443` | frps（控制口与 HTTPS 虚拟主机） |

禁止把两个栈都绑定到 `0.0.0.0:443`。DNS：

- `control.example.com` → `CONTROL_IP`
- `frps.example.com`、`*.nodes.example.com` → `FRP_IP`

防火墙：仅开放 `CONTROL_IP` 的 TCP 80/443（Caddy 需要出站 80/443 完成 ACME），以及 `FRP_IP` 的 TCP 7000/443；**不要把 Server 的 3100 发布到公网**，它只在 Compose 内网由 Caddy/frps 通过服务 DNS `server:3100` 访问。Caddy 挂在专用 bridge 网络 `control` 上，具备 ACME 出网能力；Server 无宿主机端口。

单 IP 限制：若只有一个可绑定公网 IP，只能关闭 FRP，或在栈外使用支持 SNI 的四层透传分流；不能把 TLS 透传当 HTTP 反代。`store.rs` 签发节点 endpoint 默认不带端口，仅改公网端口不可行。

启动控制面（在 `deploy/docker`，已从 example 创建私有 env）：

```bash
control() { docker compose -p xgrass-control --env-file .env.control -f compose.control.yaml "$@"; }
node_stack() { docker compose -p xgrass-node --env-file .env.node -f compose.node.yaml "$@"; }

control up -d --wait
control exec -T server xgrass-server enroll-code
# 可选：本地创建控制面账号（避免在共享 shell 历史留密码）
# read -rs PW; control exec -T server xgrass-server create-user --email admin@example.com --password "$PW"; unset PW
```

健康检查使用镜像内 `curl -fsS http://127.0.0.1:3100/health`（超时/重试/启动宽限均在 Compose 中配置），依赖方等待 `service_healthy`。Caddy 只服务控制域名：显式优先拒绝 `/internal`、`/internal/*` 所有方法（404），不向公网代理 `/health`，仅转发 `/v1/*` 与 SPA/静态 GET/HEAD，其余拒绝。FRP 配置（默认不启动；当前不可用于生产）通过 `--profile frp` 启动 `frps`；启用需同时配置 profile、`XGRASS_FRPS_AUTH_TOKEN` 和 Server 的 `XGRASS_FRP_ENABLED=1` 并重建 Server。

## 两台主机：节点（先登记，再常驻）

节点只运行 `harness`：`/data` 命名卷、**无 `ports`**、允许出网、不挂 Docker socket。生产环境变量：

```text
XGRASS_SERVER_URL=https://control.example.com
XGRASS_ALLOWED_ORIGINS=https://control.example.com
XGRASS_TLS_CERT=/etc/xgrass/certs/node.crt
XGRASS_TLS_KEY=/etc/xgrass/certs/node.key
```

证书目录 `deploy/docker/certs` 以只读方式挂载到 `/etc/xgrass/certs`，必须允许 UID/GID `10001` 读取（例如目录 `0755`、证书 `0644`，或 `0640` 并让 GID 10001 可读）。证书必须匹配实际签发的节点域名（`xgrass-<id>.nodes.example.com`）；优先为每个节点签发独立证书。续期后需要重启 `harness`：

```bash
# 替换 deploy/docker/certs/node.crt 与 node.key 后
node_stack restart harness
```

无证书时容器可在 loopback 启动离线 HTTP，但不能当作生产 TLS 配置；不要设置空证书路径冒充有效证书（Compose 对空值不传 TLS 路径，生产 `env.node` 应填真实路径）。

`crates/xgrass-host/src/cli.rs::open_cli_store` 与 `lib.rs::start_host` 竞争 `DataDirLock`，**禁止对运行中的节点执行 `exec ... enroll/status/keys`**。登记顺序（在 `deploy/docker`，已从 example 创建私有 env）：

```bash
control() { docker compose -p xgrass-control --env-file .env.control -f compose.control.yaml "$@"; }
node_stack() { docker compose -p xgrass-node --env-file .env.node -f compose.node.yaml "$@"; }
control up -d --wait
control exec -T server xgrass-server enroll-code
# 在节点主机执行；重新登记时先 node_stack stop harness
read -rs CODE
node_stack run --rm --no-deps harness enroll --server-url https://control.example.com --code "$CODE"
unset CODE
node_stack run --rm --no-deps harness status
node_stack up -d
```

一次性码只在本地交互输入，不要写进日志、镜像、示例 env 或 shell 历史。节点首次登记前可用空证书目录，但启动 TLS 服务前必须备齐证书；重新登记前先 `node_stack stop harness`。

## 数据传输、备份、升级与回滚

升级前先停写并做**一致备份**，备份权限限制为仅管理员可读（例如 `umask 077`）：

- 控制面：停止 `server` 后备份 Server 命名卷中的 `server.db` 与 `server-master.key`；Caddy 数据卷（证书/账户）单独备份或一并备份。使用 SQLite 在线备份时也必须保证主密钥与数据库成对一致。
- 节点：停止 `harness` 后备份 `xgrass-node_harness_data`（含节点数据库与 `harness-master.key`、应用/工作区数据）。

升级步骤：修改 `.env.control` / `.env.node` 中的固定 `IMAGE_TAG` → `control pull && control up -d --wait` → `node_stack pull && node_stack up -d --wait` → 检查健康/日志。回滚：把标签改回旧固定版本后 `pull` + `up -d --wait`；若数据库 schema 不兼容，需要同时恢复升级前的备份。正常停机使用 `control down` / `node_stack down`，**不要使用 `down -v`**（除非明确要删除命名卷和数据）。

## 容器内 Harness 的受限功能

- 内置应用（Terminal / Library / Tasks / Browser）为宿主侧静态 UI + host MCP：Terminal/Library/Tasks 随镜像提供；Browser 需要本机 Edge/Chrome，镜像内没有浏览器引擎，不能使用 Browser 应用。
- 不包含桌面 CUA sidecar、桌面窗口/托盘/截图/安全存储等桌面能力，也不提供桌面 GUI。
- 镜像不含 Python/Node 运行时用于任意应用的 `services`、文档抽取脚本等外部依赖；需要这些能力的自定义应用应在自定义镜像中补齐运行时。Terminal 使用 Debian 自带 shell（`bash`/`sh`）。
- Host 默认只监听 `127.0.0.1:3443`，同容器 `frpc` 由 Host 管理；不发布 Host 端口。
- FRP 隧道当前未通过互通门禁（见下），远程访问不可用；本地/离线功能不受影响。

## FRP 状态（当前阻塞）

`frps.toml` 模板固定 `bindPort=7000`、`vhostHTTPSPort=8443`、`[[httpPlugins]]` 指向 `server:3100` 的 `/internal/frp-plugin`（`ops=["Login","NewProxy"]`），认证 token 通过环境变量 `XGRASS_FRPS_AUTH_TOKEN` 注入，不提交真实值。Compose 中 `frps` 在 `frp` profile 下，`XGRASS_FRP_ENABLED` 默认 `0`；冒烟只验证配置/启动与内网无效 Login 被拒绝，**不证明插件认证或隧道互通成功**。

固定版本 v0.72.1 实测（本地隔离网络、真实 Server 插件、真实 frps/frpc 与 Host 拉起的 frpc）失败，详见 `docs/deploy-frp.md` 与 `docs/release-acceptance.md`。在认证/插件协议另行修复前：

- 保持 `XGRASS_FRP_ENABLED=0`，不要使用 `--profile frp` 对外提供隧道；
- 不要把容器启动、`frps verify` 或 `reject:true` 负例当作隧道验收通过；
- 公网 DNS、真实证书、跨机聊天/SSE/Apps WSS 仍未验收。

## 故障排查

- `docker compose -p ... --env-file ... -f ... config -q` 校验插值；`caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile` 与 `frps verify -c /etc/frp/frps.toml` 应使用与运行相同的固定版本镜像。
- 控制面不健康：查看 `control ps`、`control logs server`；确认 `curl http://127.0.0.1:3100/health` 在容器内返回 `{"ok":true}`，且没有宿主机 3100 端口。
- Caddy 证书/路由：确认 `control.example.com` 指向 `CONTROL_IP`、80/443 可达、域名解析生效；检查 `/internal` 与 `/health` 公网应为 404，SPA 深链与 `/v1/*` 正常。
- 节点启动失败：检查 `/data` 卷权限（UID/GID 10001）与 `/etc/xgrass/certs` 只读文件权限；检查 `XGRASS_TLS_CERT`/`KEY` 成对且文件存在；检查日志中是否有 `lan_requires_tls` 或证书加载错误。
- 登记失败：确认一次性码未过期/未使用、`XGRASS_SERVER_URL` 与登记时一致、HTTPS 证书受信任；重新登记先 `node_stack stop harness`，不要对运行中节点执行 `exec ... status/enroll/keys`。
- 数据升级/回滚：固定标签不可变；回滚后若数据库不兼容，停服务并用升级前备份恢复对应卷（Server 数据库 + 主密钥、节点 `/data`、Caddy 数据需配套一致）。
