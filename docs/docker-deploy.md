# Docker、手动 CI、发布与运维说明

本文件覆盖 `deploy/docker/` 下的控制面/节点镜像、Compose、Caddy 片段、手动 GitHub Actions 及生产迁移/回滚。原生应用层中继的协议、鉴权、权限/配额与开启步骤见 [`docs/deploy-relay.md`](deploy-relay.md)。

## 1. 镜像与组件

| 组件 | 文件/镜像 | 说明 |
|---|---|---|
| Server 构建 | `deploy/docker/Dockerfile.server` | Rust 1.89+ `--locked --release` 构建 `xgrass-server`；**不再构建或复制浏览器 SPA**；运行镜像非 root（`10001:10001`），无 MySQL 客户端运行库、无 frpc/frps |
| Server 镜像 | 本地 `xgrass-local/xgrass-server:test`；ACR `${IMAGE_PREFIX}/xgrass-chat-server:${IMAGE_TAG}` | 只提供控制面 `/v1/*`、`/health`、私网 `/internal/caddy/ask` 与可选私有中继业务入口 `3101`；不包含 `/app/ui`、`/app/admin`，默认不托管 SPA |
| 静态 Web/Admin 镜像 | `deploy/docker/Dockerfile.web` / `Dockerfile.admin`（本地 `xgrass-local/xgrass-chat-web:test` / `xgrass-local/xgrass-chat-admin:test`；ACR `${IMAGE_PREFIX}/xgrass-chat-web:${IMAGE_TAG}` / `xgrass-chat-admin:${IMAGE_TAG}`） | Node 22 + 固定 pnpm 构建对应 `dist`，运行层为非 root Caddy alpine `:80`，使用 `deploy/docker/Caddyfile.static`（仅 `root * /srv`、`try_files {path} /index.html`、`file_server`，`index.html` `Cache-Control: no-store`）；容器内不反代 `/v1` |
| 节点 Harness | `deploy/docker/Dockerfile.harness`（镜像 `xgrass-harness`） | 容器内仅运行 `xgrass-harness`；不包含桌面、CUA、VNC 或 frpc/frps，不发布宿主端口、不挂 Docker socket；运行时层预装 Debian 系统 Chromium（`/usr/bin/chromium`，含沙箱组件）、中文字体以及标准 Node.js/Python 3 运行时，供内置浏览器和已安装应用服务使用 |
| 控制面 Compose | `deploy/docker/compose.control.yaml` | 项目名 `xgrass-control`；MySQL 8.4 + Server + 静态 `web`/`admin`；数据目录 bind mount `data/server`→`/data`、`data/mysql`→`/var/lib/mysql`；`web`/`admin` 不 `depends_on` Server，可单独 `up`，只映射宿主回环 `127.0.0.1:8081` / `8082`；无共享 `proxy` 网络/内置 Caddy |
| 生产 ACR 覆盖 | `deploy/docker/compose.acr.yaml` | 必须与 `compose.control.yaml` 同时加载；固定 `xgrass-chat-server`（不可被 `SERVER_IMAGE_NAME` 覆盖）与 `${IMAGE_PREFIX}/mysql:8.4`（不跟随 Server tag）；**不得加载 `compose.ci.yaml`** |
| CI/冒烟覆盖 | `deploy/docker/compose.ci.yaml` | 仅 CI/本地测试：`ports: !override` 取消生产 3100/3101 宿主映射，改为仅 `127.0.0.1:${CI_RELAY_INGRESS_PORT:-13101}:3101`；web/admin 改映射 `18091`/`18092`；追加固定 digest 的 `caddy` 服务与仅 `127.0.0.1:${CI_CONTROL_HTTP_PORT:-18090}:80` 映射；Caddy 指向 `CHAT_UPSTREAM=server:3100`、`CHAT_WEB_UPSTREAM=web:80`、`CHAT_ADMIN_UPSTREAM=admin:80`、`CHAT_RELAY_UPSTREAM=server:3101` |
| 节点 Compose | `deploy/docker/compose.node.yaml` / `compose.node.lan.yaml` | 项目名 `xgrass-node`；命名卷 `harness_data`、只读 `./certs`、无端口、仅出站网络；LAN overlay 不改端口、保持 `--lan` TLS 语义 |
| Caddy 片段 | `deploy/docker/Caddyfile`（smoke）、`Caddyfile.site`（Web/Admin/API 三域）、`Caddyfile.nodes`（共享节点主机 `chat-nodes.example.com`，按 `/n/<label>/api\|apps/*` 路径分流） | Web/Admin 站点保持 `@blocked`、`/v1` 裸路径 404、`/v1/*` → `${CHAT_UPSTREAM:127.0.0.1:3100}`；`@read` GET/HEAD 在 Web 站改 → `${CHAT_WEB_UPSTREAM:127.0.0.1:8081}`、Admin 站改 → `${CHAT_ADMIN_UPSTREAM:127.0.0.1:8082}`，不再打到 3100；API 站点块不变；节点站点使用精确主机与普通证书，无 `on_demand` / 通配符，并剥离 `/n/<label>` 前缀、写入 `X-Xgrass-Relay-Label` |
| 环境模板 | `deploy/docker/env.control.example`、`env.node.example` | 复制为 `.env.control` / `.env.node`（gitignore，权限 `600`），不提交真实密码/密钥 |

旧 `compose.frp.yaml`、`frps.toml`、`Dockerfile.frps`、`frps-entrypoint.sh`、`frps` profile/镜像/端口已删除，不得恢复。生产边缘只使用共享 Caddy 占用的 443（及站点所需 80/443 UDP），不暴露 3100/3101 到公网。

## 2. 控制面网络与端口

- `mysql`：仅 `control` bridge 网络，不发布宿主端口；默认 `mysql:8.4`（ACR overlay 为 `${IMAGE_PREFIX}/mysql:8.4`），InnoDB/utf8mb4，应用账号健康检查 `SELECT 1`。
- `server`：容器内 `0.0.0.0:3100` 给控制面/API/内部 `ask`，`0.0.0.0:3101` 仅作为私有中继业务入口（`XGRASS_RELAY_INGRESS_BIND`）。宿主只映射 `127.0.0.1:3100:3100` 与 `127.0.0.1:3101:3101`，供 host 网络模式的共享 Caddy 访问；不要把任一端口绑定到 `0.0.0.0` / 公网。Server 不再包含浏览器 SPA：`XGRASS_UI_DIR` / `XGRASS_ADMIN_DIR` 只作为显式环境变量供本地/测试托管，不再自动探测 `ui/dist` / `admin/dist`。
- `web` / `admin`：静态 Caddy 容器，只在 `control` 网络暴露 `:80`，宿主只映射 `127.0.0.1:8081` / `127.0.0.1:8082` 给共享边缘 Caddy；不依赖 Server、不反代 `/v1`。共享 Caddy 在 `chat.example.com` / `chat-admin.example.com` 同域把 `/v1/*` 发到 `127.0.0.1:3100`，GET/HEAD 发到 `8081` / `8082`。
- `server` 依赖 `mysql` healthy；只注入指向 `xgrass_chat` 的 `XGRASS_SERVER_DATABASE_URL`，不注入 root 密码。主密钥位于 `/data/server-master.key`。
- 健康检查：`docker exec <server-cid> curl -fsS http://127.0.0.1:3100/health` 应为 `{"ok":true}`。
- 中继默认 `XGRASS_RELAY_ENABLED=1`，正式总开关在管理后台「设备管理」；即使打开总开关，还必须提供精确 Web Origin、合法精确节点主机，并满足节点授权/所有者绑定/访问会话等条件；`XGRASS_RELAY_PILOT_NODES` 留空放行所有已授权合格节点，非空则作为 allowlist。业务入口仅信任配置的 Caddy 来源 CIDR，并要求覆盖写入的 `X-Xgrass-Relay-Host` / `X-Xgrass-Relay-Sni` / `X-Xgrass-Relay-Label` 证明头。

## 3. 环境模板要点

`.env.control`（同时传给 `compose.control.yaml` 与 `compose.acr.yaml`）：

- 镜像/数据库：`IMAGE_PREFIX`（无尾斜杠 ACR 前缀）、固定 7 位已发布 `IMAGE_TAG`（生产禁用 `latest` 等浮动 tag）、`MYSQL_ROOT_PASSWORD`、`MYSQL_PASSWORD`（`MYSQL_PASSWORD` 直接拼入 URL，仅使用 URL 安全字符；两项分别在模板留空并随机生成）。
- 站点：`XGRASS_ALLOWED_ORIGINS`（精确逗号分隔 Web/Admin 来源，如 `https://chat.example.com,https://chat-admin.example.com`）、`XGRASS_ADMIN_HOSTS=chat-admin.example.com`。
- 中继：`XGRASS_RELAY_ENABLED`、`XGRASS_RELAY_PILOT_NODES`（可选，逗号分隔精确 `harness_id` allowlist；留空放行全部合格节点）、`XGRASS_RELAY_NODE_DOMAIN_SUFFIX=chat-nodes.example.com`、`XGRASS_RELAY_WEB_ORIGIN=https://chat.example.com`、`XGRASS_RELAY_INGRESS_TRUSTED_CIDRS`、资源/超时/票据/保留期参数（默认值见 `env.control.example` 与 `docs/deploy-relay.md`）。

`.env.node`：

- `XGRASS_DEFAULT_API_KEY`（可选）：首次设置时给新节点或已有节点额外添加一把**中继**访问密钥（`Configured Default`），不是模型提供商密钥。系统仍会随机生成不可删除的 `Default` 中继密钥。这两把都不锁局域网：局域网在未添加其他用户密钥前可免密连接；中继始终需要有效节点密钥。`--ensure-key` 和不带 `--id` 的 `keys copy` 始终使用系统生成的中继密钥。用 `printf 'xg_%s\n' "$(openssl rand -hex 32)"` 生成，格式为 1–128 个字母、数字、`_` 或 `-`（系统生成的密钥仍带 `xg_` 前缀）。留空不添加第二把密钥，首次添加时格式错误会导致启动失败。只放在权限为 `600` 的 `.env.node`，不要写进镜像。Docker 容器配置中可见环境变量，初始化后应移除此项并保留原数据卷重建容器；已有节点不会因变量变化而重置密钥。
- `IMAGE_PREFIX`、`IMAGE_TAG`（对应 `publish-harness.yml` 发布版本）；推荐填写 `XGRASS_SERVER_URL=https://chat-server.example.com`、`XGRASS_LOGIN_EMAIL`、`XGRASS_LOGIN_PASSWORD` 让首次 `up` 自动登录入网并绑定账号（密码只在本地 `600` 环境文件，后续复用卷内加密 `xgd_`）。三项必须同时提供或有/无一致，否则启动报错。
- `XGRASS_ALLOWED_ORIGINS=https://chat.example.com`；LAN TLS 使用只读挂载的 `XGRASS_TLS_CERT` / `XGRASS_TLS_KEY`（文件对 UID/GID 10001 可读）。
- 远程访问：`XGRASS_RELAY_ENABLED=0` 默认关闭；Docker 中设为 `1` 表示管理员显式授权，UI 只读显示 `managed_by_env`，不能在本机 UI 关闭；还需 Server 总开关、所有者策略/配额、绑定与访问会话全部允许，可选试点 allowlist 非空时须包含该节点。`XGRASS_RELAY_WEB_ORIGIN`、`XGRASS_RELAY_NODE_DOMAIN_SUFFIX` 用于本地信任校验，自托管自定义 CA 使用 `XGRASS_RELAY_CA_FILE`。

Compose 只把显式列出的变量传入服务，不把宿主全部环境注入容器。不要把 `.env.control`/`.env.node`、私钥、真实密码提交仓库或放入镜像。

## 4. 本地构建与冒烟

Windows 开发机在 WSL 发行版内安装 docker-ce，用该发行版的 Docker Engine 构建，不要用 Docker Desktop（Desktop 会把整个仓库上下文从 NTFS 拷进虚拟机，`COPY Cargo.toml` 那种小步骤也会卡在传几百 MB 的无关文件）。每个 Dockerfile 旁有对应 `Dockerfile.*.dockerignore` allowlist：Server 只收 Cargo 工作区、`.cargo/config.toml` 与 `src-tauri` 清单，不收 `android/`、UI、docs。Rust 构建走 USTC crates.io sparse 源，并用 mold 链接、BuildKit 缓存 `registry`/`git`/`target`；依赖先 `cargo fetch --locked` 再 `--offline` 编译。

```bash
bash scripts/docker-build.sh server web admin
IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh
```

PowerShell：`.\scripts\docker-build.ps1 server web admin`。可选 `XGRASS_WSL_DISTRO` 指定发行版。仓库若在 `/mnt/d/...` 仍可用，克隆到 WSL 家目录（ext4）更快。若 `/usr/bin/docker` 指向 `/mnt/wsl/docker-desktop/...`，说明还在用 Desktop：在该发行版安装 docker-ce，Docker Desktop 设置里关掉对该发行版的 WSL integration，然后 `sudo service docker start`。

`scripts/docker-smoke.sh` 使用独立 Compose 项目与临时目录：验证渲染结果无 `frps` 服务、无 7000/18080 端口、Server 不收到 `XGRASS_UI_DIR`/`XGRASS_ADMIN_DIR`、Caddy 的 `CHAT_WEB_UPSTREAM=web:80`、`CHAT_ADMIN_UPSTREAM=admin:80`、`CHAT_UPSTREAM=server:3100`、`CHAT_RELAY_UPSTREAM=server:3101`、`web`/`admin` 不依赖 Server；校验 Server 镜像不含 frpc/frps 且不含 `/app/ui`、`/app/admin`，并保留 `/app/THIRD_PARTY_NOTICES.md`；校验静态 Web/Admin 镜像含 `/srv/index.html` 且非 root；启动隔离 MySQL + Server + Web + Admin + Caddy，检查 `/health`、旧 `/internal/frp-plugin` 不存在、Server 对非 API 路由返回 404 `ui_not_found`、静态容器 `/v1` 不反代，以及边缘 Caddy 把 HTML 路由交给静态 SPA、把 `/v1/*` 交给 Server、`index.html` 带 `no-store`；`XGRASS_RELAY_ENABLED=0` 默认不启用；退出时只清理本次项目资源。桌面 Tauri 仍嵌入 `ui/dist`，不走浏览器静态镜像/Caddy。

隔离真实中继验证见 `scripts/relay-integration.sh`（需 Docker Compose、本地已加载 Server 镜像、可访问的 `mysql:8.4`/`caddy` 镜像与临时 CA；脚本失败即非零退出并只清理本次资源），完整双节点矩阵步骤与验收项见 `docs/release-acceptance.md`。当前仓库开发环境无 Docker daemon，脚本本身已通过 `bash -n`，但真实构建/Compose/Caddy/端到端运行需在有 Docker 的隔离环境复跑。

## 5. GitHub Actions（全部手动触发）

- `ci.yml`：`workflow_dispatch`、`contents: read`；Rust 三平台矩阵（含 `xgrass-relay-protocol`、默认测试与 MySQL ignored 分组校验/执行）、UI/admin lint/构建与测试、内置应用测试、`node --test scripts/prepare-sidecar.test.mjs`、`bash scripts/test-relay-edge.sh`（隔离 Caddy 验证 enable/disable/rollback 与失败恢复）、Buildx 本地 load Server/Web/Admin 三个镜像并运行 `docker-smoke.sh`；不登录、不推送、不 SSH。
- `publish-server.yml`：`workflow_dispatch`（`tag` 默认 `latest`、`deploy` 默认 `true`）；登录前校验 tag，本地 load 后用 `docker push` 推送 `${IMAGE_PREFIX}/xgrass-chat-server:<tag>` 与 `:sha-<7>`（去重）并确认 digest（不经 Buildx 直推 ACR，避免 Docker Desktop 解析 `dockerauth.cn-hangzhou.aliyuncs.com` 失败）；`deploy=true` 时在受保护 `production` environment 经 SSH 上传非秘密模板（`compose.control.yaml`、`compose.acr.yaml`、`env.control.example`、`env.node.example`、`compose.node.yaml`、`compose.node.lan.yaml`），把主机 `.env.release` 的 `IMAGE_TAG` 写成刚发布的 `sha-<7>`，按 digest `pull`/`tag` 后 `up -d --no-deps --force-recreate --wait server`，检查容器内 `/health` 与运行 digest。不重启 MySQL、不覆盖共享 Caddy、不重建 Web/Admin 静态容器、不改变中继授权、不构建/推送 `xgrass-harness`。所需仓库 Variables：`ACR_REGISTRY`、`ACR_IMAGE_PREFIX`。所需 Secrets：`ACR_USERNAME`、`ACR_PASSWORD`、`DEPLOY_HOST`、`DEPLOY_USER`、`DEPLOY_PASSWORD`、`DEPLOY_FINGERPRINT`。
- `publish-web.yml`：`workflow_dispatch`（`tag` 默认 `latest`、`deploy` 默认 `true`）；本地 load 后 `docker push` `${IMAGE_PREFIX}/xgrass-chat-web:<tag>` / `:sha-<7>` 与 `xgrass-chat-admin` 对应 tag 并校验 digest；`deploy=true` 时在 `production` environment 仅 `up -d --no-deps --force-recreate --wait web admin`，按 digest `pull`/`tag` 并校验静态首页与 digest，**不重建 Server**、不重启 MySQL、不修改共享 Caddy。浏览器首次切流必须把无 SPA Server、静态 Web/Admin 容器和共享 Caddy 片段放在同一批审批执行。
- `relay-edge.yml`：独立手动审批工作流（`production-relay` environment，必填原因）。从当前提交传输 `Caddyfile.site` / `Caddyfile.nodes` 到每次运行独立的临时目录并校验摘要后，才快照共享 Caddy 的 `chat.caddy` / `nodes.caddy`（记录原文件不存在状态）。`enable` 安装两个片段；`disable` 只撤下 `nodes.caddy`，保留 Web/Admin/API；`rollback` 仅选择已标记 `verified` 且未回滚过的变更批次，整批恢复两个片段。修改后先 `caddy validate` 再 reload，失败时恢复同一批次快照；恢复失败输出 `CRITICAL`。普通发布不修改该片段，也不负责开启 `XGRASS_RELAY_*`。隔离验证见 `scripts/test-relay-edge.sh`。
- `publish-harness.yml`：`workflow_dispatch`；校验 tag 后推送 `xgrass-harness` 临时 tag 与 SHA7，并行构建 Windows/Linux/macOS 二进制并发布 GitHub Release `harness-<tag>`（compose/env 示例与二进制包），不 SSH、不部署、不改 Server。
- `publish-desktop.yml`：手动选择平台构建桌面安装包并追加到 `desktop-v<version>` Release；不需要额外 secrets。

发布前准备：先对目标 SHA 手动运行 CI 并等待通过；在仓库 Settings → Variables 填写 `ACR_REGISTRY`、`ACR_IMAGE_PREFIX`，以及生产域名 `XGRASS_SERVER_URL`、`XGRASS_RELAY_WEB_ORIGIN`、`XGRASS_NODE_DOMAIN_SUFFIX`、`XGRASS_ADMIN_HOST`（源码只保留 `*.example.com` 占位）；确认 ACR 仓库 `xgrass/xgrass-chat-server` 与 `xgrass/xgrass-harness` 归属与权限；确认 `${IMAGE_PREFIX}/mysql:8.4` 已存在于 ACR（渲染成功不代表已拉取）；工作流文件需在默认分支才能出现在 Actions 页面。若分支保护仍依赖旧自动检查，由管理员调整。

## 6. 首次部署/迁移

> 先备份，再部署关闭中继的版本。迁移只新增/兼容表，不删除旧表。

1. 备份当前镜像、Compose/env、MySQL 数据、`data/server`（主密钥）与旧 `/data/server.db`（如存在）/WAL/SHM；备份内容不含明文输出。
2. 拉起隔离临时 MySQL 8.4 恢复备份演练，确认 `server-master.key` 与时期匹配；确认无误后再用于生产。
3. 在 `/root/xgrass-chat` 保持现有 `.env.control`（不覆盖、不打印）、`.env.release` 及真实证书目录；将模板与 `compose.control.yaml`/`compose.acr.yaml` 平铺更新。
4. 首次迁移：可显式 `deploy=false` 仅发布镜像，再在主机手工执行 `docker compose --env-file .env.control --env-file .env.release -f compose.control.yaml -f compose.acr.yaml pull server` 与 `up -d --no-deps --wait --timeout 120 server`；核对运行镜像 digest 与发布输出一致、`/health` 为 `{"ok":true}`。不要执行 `down -v` 或重置数据卷。
   - **浏览器 SPA 单独部署与首次切流**：生产 Server 镜像不含 SPA，静态 `web`/`admin` 容器和共享 Caddy 片段（Web/Admin GET/HEAD 指向 `8081`/`8082`，`/v1/*` 仍指向 `3100`）必须与无 SPA Server 同批批准后上线；仓库只提供模板与 `publish-web.yml`，普通 Server 发布不改线上共享 Caddy。顺序上可先推送/启动静态容器（不影响仍由旧 Server 托管 SPA 的站点），但撤掉 Server SPA 前必须先确认共享 Caddy 已把 GET/HEAD 切到静态上游，否则浏览器 SPA 会 404；桌面 Tauri 始终使用嵌入的 `ui/dist`，不依赖这套浏览器静态部署。
5. 启动时 Server 自动执行幂等 MySQL 迁移：新增 `harness_relay`、`client_installations`、`sessions.client_id`、`policy_templates`（种子默认模板）、`account_policies`、`access_bans`、`relay_access_sessions`、`relay_usage_daily`、`relay_usage_batches`、`admin_audit_logs`；旧 `harness_frp`/旧 `frp_*` 列不删、不读作授权、不迁移旧 token，旧接口 `/internal/frp-plugin` 等已移除。启动时内存态不恢复旧连接/票据/grant，遗留 active 访问会话标记为 `interrupted`。
6. 节点更新到无 FRP 的 Harness 镜像后，核查本机/LAN 正常；远程访问保持关闭直到完成预发布/审批。
7. 回滚：先撤销/关闭 Server 中继并确认列表无地址、已知 URL 与数据流不可用；保留 MySQL 兼容表、账号、登记、key、数据卷与 LAN 设置；还原上一已验证镜像/模板（共享 Caddy 片段使用 `relay-edge.yml` rollback 或运维备份）后复验三个站点与其他共享站点。没有旧无 FRP 包时保持本版关闭远程，禁止恢复 FRP 下载/执行。

## 6.1 无头浏览器与远程应用兼容

- 节点镜像默认设置 `XGRASS_TRUSTED_SYSTEM_CHROMIUM=1`，只信任 Debian 固定的系统 Chromium 路径 `/usr/bin/chromium`（规范路径位于 `/usr/lib/chromium/`）。显式设置的应用浏览器路径仍优先，无效路径会直接报错；运行时下载目录、Playwright 缓存、任意路径的同名 `chromium` 仍被拒绝。镜像不内置 Chrome/Edge 下载逻辑，也不默认传入 `--no-sandbox`。
- 容器内没有 `DISPLAY`/`WAYLAND_DISPLAY` 时浏览器自动使用无头模式；`compose.node.yaml` 已配置 `init: true`、`shm_size: "1gb"`，以及 `security_opt: seccomp=unconfined` 与 `apparmor=unconfined`，让 Chromium 的 namespace 沙箱能 `clone`/`unshare`。这不是特权容器，也不传入 `--no-sandbox`。仍保持非 root（`10001:10001`）、`/data` 数据卷且不新增公网端口。调试端口只绑定容器回环 `127.0.0.1`。
- 内置 Browser 应用由用户手动打开时不会自动开启助手自动化权限；`browser_enabled` 仍默认关闭，需要按既有设置显式授权助手运行浏览器工具。
- 沙箱初始化失败会以 `BROWSER_SANDBOX_FAILED` 和明确的部署提示返回，进程异常退出与引擎缺失也有各自的错误码/原因。若宿主限制 Chromium 沙箱，请确认 compose 包含上述 `security_opt`、内核 `kernel.unprivileged_userns_clone=1`，并保留 Debian `chrome-sandbox` 的 setuid helper（`no-new-privileges`/`nosuid` 会阻止它）；不要改用 `--no-sandbox`、特权容器或放开调试端口作为兜底。默认 Docker seccomp/AppArmor 会表现为 `Failed to move to new namespace ... Operation not permitted` 或 zygote `SIGABRT`。回归测试只把带 sandbox/namespace 上下文的拒绝归类为沙箱失败，普通 zygote 崩溃仍报告 `BROWSER_EXITED`。
- Browser 串流在已鉴权 WebSocket 上协商 `binary-jpeg-v1`：控制消息保持 JSON，画面使用 `[version=1][u32 BE header_len][JSON 元数据][JPEG]` 二进制帧（含 `tabId`/`seq`/`frameId` 与逻辑视口），客户端校验长度后再解码并在绘制后回 `frameAck`。旧客户端/旧节点没有该能力时继续使用 Base64 JSON 帧；外链桌面代理和 Relay 原样透传二进制帧且不提高 1 MiB 单消息上限。中继链路在一个 5 秒窗口内按实际编码后字节限制画面（目标 1.6 Mbps，持续上限 2 Mbps，窗口上限 1.25 MB），聊天与输入控制不计入该媒体预算；自适应会把采集上限从 1280×720 逐档降到 960×540 / 640×360，稳定 5 秒后才逐档恢复。
- 隐藏面板（AppPane 不可见或 iframe 选中切换、页面 `visibilitychange`）通过同源校验的 `xgrass.app.visibility` 通知 Browser UI，再经 WebSocket `setVisible` 暂停采集；恢复时请求新帧而不关闭网页。
- 节点镜像用 `--features browser-webrtc` 链接 GStreamer `webrtcbin`/`vp8enc`/`jpegdec`。`XGRASS_BROWSER_WEBRTC=off|auto`（默认 `off`）与可选 `XGRASS_BROWSER_STUN_URL` 只从 compose/env 读取，网页不能指定 STUN/TURN。`auto` 且插件可用时 `auth_ok` 才宣告 `webrtc-v1`：客户端作为唯一发起方走已鉴权 `/browser/stream` 交换 SDP/ICE，节点只租用一路单向无音频 VP8；直连成功后不再经 Server 转发画面。ICE 失败、UDP 被拦、旧客户端或不支持 VP8 时自动回退限速 JPEG。不新增 SFU、TURN、媒体缓存或固定公网端口。STUN 只辅助发现地址，不能穿过所有 NAT。
- 公网 Server 的 512 MB 内存与 3 Mbps 总出口、跨 NAT 直连成功率、以及 30 分钟并发聊天资源验收尚未在本工作区实测（当前实现机无 Docker daemon）。上线前应在目标节点用 `XGRASS_BROWSER_STATS=1` 记录匿名汇总（帧数、字节、ACK/超时、RTC offer/presented，不含画面、输入、SDP、IP 或凭证），并对比 JPEG 基线。未完成真实跨网测试时不要宣称公网直连已可用。回滚：先把 `XGRASS_BROWSER_WEBRTC` 设为 `off` 重建 Harness，保留 `/data`；旧镜像不宣告 `webrtc-v1` 时新 UI 仍走 JPEG。
- Browser `0.2.2` 节点验收（本改动不自动部署）：升级 Harness 后核对 `/data/apps/browser/app/app.json` 的 `version` 为 `0.2.2`，且同目录 `data/` 未被替换。随后分别用 JPEG（`XGRASS_BROWSER_WEBRTC=off`）和 WebRTC（`auto` 且 `auth_ok` 含 `webrtc-v1`）验证：同页链接刷新画面且订阅序号不变；`target=_blank` / `rel=noopener` / `window.open` 只登记一次子页、父页 URL 不变、关闭子页回到来源；正常缩放、切画质、切页、输入中文不反复弹出 `STALE_SUBSCRIPTION` 红条。未完成项单列，不得宣称已上线。
- 应用清单 `ui.type=url` 的服务型界面可声明 `services[].port` 与 `ui.entry` 的 `http://127.0.0.1:<port>` 对应端口；经 Harness 应用代理访问时会跳到受控的 `/apps/.../service/...` 子树，未声明端口、服务退出或缺少解释器会返回具体原因。远程桌面右侧面板由原生桌面代理为每个实例建立独立的 `127.0.0.1` 临时端口与不可猜测会话路径，保存会话 Cookie，并转发 HTTP/SSE/WebSocket；静态应用继续使用现有 `/apps/.../ui/...`，服务型应用的根路径请求只映射到该实例授权的服务子树，不会落到 Harness 管理 API。
- 应用服务只使用镜像自带的标准 Node/Python 运行时，不会自动安装第三方项目依赖或执行未声明命令。自定义应用需声明 Linux 平台支持及运行依赖。运行层包含 `libatomic1`，因为数据卷里从 nodejs.org 安装的托管 Node LTS 依赖 `libatomic.so.1`，Debian slim 默认不带。
- 单实例关闭协议新增可选的非凭证 `session_id`：新节点在 `/apps/__launch/exchange` 返回它，`POST /api/apps/close` 接受 `{key, session_id}` 只撤销对应会话及其流；旧客户端只传 `{key}` 仍保留原有整应用撤销语义。桌面端在旧节点不返回 ID 时先释放本地代理实例，并只在同应用最后一个实例关闭且无待开请求时发送旧式关闭。

## 7. 排查

- Compose 插值校验：`docker compose --env-file .env.control --env-file .env.release -f compose.control.yaml -f compose.acr.yaml config -q`（错误输出可能含变量值，对外粘贴前先脱敏，不直接贴完整 `compose config`）。
- Caddy 校验：`caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile`（在共享边缘容器内执行，先确认 `chat.caddy` 与 `nodes.caddy` 站点片段已加载；节点站点使用精确主机普通证书，不依赖全局 `on_demand_tls`）。
- 若 shell 环境变量（如 `IMAGE_PREFIX`、`IMAGE_TAG`、`MYSQL_*`、`COMPOSE_PROFILES`）抢占 env 文件，在子 shell 中先 `unset` 这些变量再操作。
- 中继返回 404/503/429/502/504、撤销与审计、资源上限、日志脱敏说明见 `docs/deploy-relay.md`。
- 远程打开应用白屏时先看右侧状态：`请求启动 / 建立会话 / 加载页面 / 已加载 / 失败`，并据失败原因区分证书不受信、来源不匹配、会话失效、应用未启动、服务不可用和超时。节点侧 `POST /api/apps/open`、启动页与脚本、`/apps/__launch/exchange`、入口 HTML、首个 JS/CSS、数据请求和 SSE/WS 长连接应逐段检查；不要记录完整 URL、票据、Cookie、节点密钥或能力值。
- 浏览器应用报 `BROWSER_NOT_INSTALLED` 时确认镜像为包含 Chromium 的新版本；报 `BROWSER_SANDBOX_FAILED` 时按上节检查沙箱/部署限制，不要添加 `--no-sandbox`。
