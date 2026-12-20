# Xgrass Web FRP（`frp_http_v1`）协议、部署与验收

> **当前状态（2026-12-21）**
> - 代码已按 `frp_http_v1` 冻结协议实现：Server 签发/探测/短租约/撤销、Host 专用隧道入口与 `frpc` 管理、桌面打包、Docker/Caddy 配置、Web 设备列表状态与可信地址检查。
> - 固定 **FRP v0.72.1** 的离线单元/合约测试与 `pnpm --dir ui test`、`pnpm --dir ui build` 已在工作树通过；本环境 Docker daemon 未运行，因此临时 MySQL ignored 测试、真实双端互通、Docker 镜像/Compose/Caddy 实际启动与预发布跨网验收 **尚未执行**，不能标记为生产可用。
> - 生产 DNS、安全组、共享 Caddy（含全局 `on_demand_tls` 评审）、发布和实际开通仍需单独批准。**默认关闭**：`XGRASS_FRP_ENABLED=0`、`--profile frp` 不启用。
> - 本方案中 Caddy 终止公网 HTTPS，云主机是受信任的数据路径，**不是浏览器到 Harness 的端到端 TLS**；请求体、Authorization、Cookie、完整查询串及隧道凭据不得记录到日志。

固定版本 **v0.72.1**（Apache-2.0），由 `scripts/fetch-frp.mjs` 按平台下载并校验 SHA-256；桌面打包输出到 `src-tauri/binaries/frpc-<triple>[.exe]`（`prepare-sidecar.mjs` 校验），Docker 构建阶段安装非 root 的 `/usr/local/bin/frpc`、`/usr/local/bin/frps`。

## 架构与端口

```text
浏览器 https://chat.example.com
   │ (Web/Admin/API 原三域继续由共享 Caddy 443 终止)
   │ 登录 Server -> /v1/keys 只返回已就绪节点的 https://<label>.nodes.example.com
   ▼
共享 Caddy 443 (*.nodes.example.com, on-demand TLS + forward_auth)
   │ 私网 ask/authorize -> 127.0.0.1:3100/internal/caddy/ask、/internal/edge/authorize
   │ 原始 Host / Authorization / Origin / WS / SSE 流式转发
   ▼ 127.0.0.1:18080 (仅回环) -> frps:8080 HTTP vhost
frps v0.72.1（公网只新增 TCP 7000；强制 TLS + 本机控制证书；HTTP 插件仅 Compose 内网）
   ▲ frpc 主动出站、验证控制 CA/serverName、TLS
节点 Harness 专用回环 HTTP listener 127.0.0.1:0（仅业务 /api/*、受保护 Apps、内部探测）
```

- 公网只新增 `frps.<domain>:7000`；节点 HTTPS 走现有 443。**不暴露** 18080、8080、3100、`/internal/*`、`/health`、插件、节点原 3443 端口或任意端口转发。
- `frpc` 强制 TLS（`transport.tls.enable = true`、`useSystemCa = false`、`trustedCaFile`、`serverName`），工作连接同样走加密控制会话；控制面证书与公网 Web/节点证书分开管理。
- 插件地址只用于 `server:3100` 的 Compose 内网；共享 Caddy 明确 404 屏蔽 `/internal*`、`/health*`，Docker 只把 3100 映射到 `127.0.0.1`。

## A. 冻结的 v0.72.1 协议与失败复现

### 已复现的旧版本失败（保留为回归说明）

2026-12-19 隔离实测确认：旧 Host 把每节点 `xfrp_` 当全局 `auth.token`，frps 在插件之后校验静态 token 报 `token in login doesn't match token from configuration`；旧 Server `Login` 返回顶层 `user` + `unchange:true`，v0.72.1 忽略顶层 `user`；旧 `NewProxy` 把 `content.user` 当字符串，真实 v0.72.1 发送 `UserInfo` 对象而全部拒绝。不能以 `frps verify`、容器启动或 `frpc: started` 代替互通验收。

### v0.72.1 源码核对结论（已固化）

- HTTP 插件请求：`POST <addr><path>?version=..&op=..`，JSON `{version, op, content}`，响应必须保留 `{reject, reject_reason, unchange, content}`。
- `Login` 在 frps 校验 transport token 之前运行；修改身份必须 `unchange:false` 且 `content` 是完整 `LoginContent`。本实现设置 `content.user = <proxy_name>` 并生成新的 `run_id`，保留 hostname/os/arch/privilege_key/timestamp/metas 等原生字段。
- `NewProxy`/`NewWorkConn`/`CloseProxy`/`Ping` 的 `content.user` 是对象 `{user, metas, run_id}`。
- frps 代理的 `proxy_name` 自动前缀没有额外 `user` 前缀（本方案不设置 frpc `user`，配置 `metas` 传节点凭据）；`http` 类型 + `custom_domains` 走 8080 HTTP vhost。
- 有效代理在 frps `NewProxy` 成功后才注册；插件成功不等于就绪，本实现必须再通过认证挑战探测。
- 撤销后 frps 没有可调用的“关闭已有控制会话”插件操作；本实现通过 Server 立即拒绝边缘路由、Host 20 秒刷新的轻量接口收到 `frp:null` 后停止 `frpc`（关闭控制/工作连接与现有流）形成受控断连，控制面重启/租约到期同样停止发布。

### 脱敏 fixtures 与可重放检查

共享合约见 `contracts/v1/README.md`，新增：

- `frp_control.json`、`frp_status_response.json`、`frp_probe_response.json`
- `frp_plugin_login_request.json` / `frp_plugin_login_response.json`
- `frp_plugin_new_proxy_request.json`
- `sync_request.json` 的可选 `frp: {protocol, local_enabled}`
- `claim_response.json` 的可选 `harness_name` / `frp_status`

可重放离线命令：

```bash
cargo test --locked -p xgrass-server -p xgrass-host
pnpm --dir ui test
pnpm --dir ui build
```

真实 v0.72.1 双端互通脚本位于 `scripts/frp-integration.sh`（独立于 `docker-smoke.sh`，需要可运行的 Docker daemon、临时 CA、临时 MySQL 与加载的本地镜像）；本环境 Docker daemon 不可用，未执行。

## 授权与配置契约

### 四道门禁缺一不可

1. Server 总开关 `XGRASS_FRP_ENABLED=1`；
2. Server 试点白名单 `XGRASS_FRP_PILOT_NODES=h_a,h_b`（为空则校验失败，任何人都不签发）；
3. 节点本地明确授权（本机管理入口 POST `/api/node/frp {authorized:true}`，或 Docker/桌面显式环境 `XGRASS_FRP_ENABLED=1`）；既有登记不自动公开旧节点；
4. Server 通过认证同步协议协商 `frp_http_v1` 后为节点签发并维持有效连接。

### Server 环境变量（启用时 `validate()` 失败会阻止启动）

```text
XGRASS_FRP_ENABLED=0                         # 默认关闭
XGRASS_FRP_ADDR=frps.example.com:7000         # 必须 host:port，无 scheme/path
XGRASS_FRP_CONTROL_DOMAIN=frps.example.com    # 与 ADDR host 一致
XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com # 合法小写 DNS 后缀，不能与 control 重叠
XGRASS_FRP_PUBLIC_SCHEME=https               # 启用时只能是 https
XGRASS_FRP_PILOT_NODES=h_pilot_a,h_pilot_b   # 显式试点 harness id，空=不签发
XGRASS_FRP_PROBE_ADDR=http://frps:8080       # 固定内部 vhost，无凭据/路径/查询
XGRASS_FRP_LEASE_SECS=60                     # 就绪短租约
XGRASS_FRP_PROBE_INTERVAL_SECS=20            # 独立于 5 分钟全量同步
```

- 节点域名只由稳定 `harness_id` 派生：去 `h_`、仅 ASCII 字母数字/短横线、转小写、截断 24 字符后 `xgrass-<base>.<suffix>`；归一化碰撞自动追加 `harness_id` SHA-256 确定性后缀；旧数据中合法旧代理名保留并兼容域名后缀更新，非法/大写旧名迁移为合法小写。
- 同步响应 `frp` 字段（无协议/未授权/关闭时为 `null`）：`protocol:"frp_http_v1"`、`frps_addr`、`endpoint`、`proxy_name`、`credential`（每节点 `xfrp_`，用于插件授权）、`expires_at`（24h TTL）、`probe_challenge`、`renew_after`（到期前 6h）。
- **transport token 不进入同步响应、`/v1/keys` 或桌面包**：它是 frps 本地部署秘密，通过 Compose 环境/桌面受限本地配置（`XGRASS_FRP_TRANSPORT_TOKEN_FILE` 只读 secret，或本机私密 `frp-client.json`）单独配置。共享 transport token 单独无法通过插件授权。

### 就绪、离线、撤销与兼容

- 签发与实际可连接分离：`harness_frp` 保存内部候选域名/挑战/会话代次；`harnesses.frp_endpoint` 仅在 Server 探测成功并持有未过期租约时写入。`/v1/keys` 每次查询再校验租约/过期/域名，未就绪时 `frp_endpoint: null`，并以可选 `frp_status` 区分 `disabled`/`connecting`/`offline`/`ready`/`revoked`。
- 探测只向固定内部 vhost 发送 `Host: <已分配域名>` + `x-xgrass-frp-challenge`，不跟随跳转、不接受节点提供的 URL、不带任何用户 key；节点专用 listener 常量时间校验挑战并返回 `{ok:true,harness_id,probe}`。`NewProxy` 成功只触发一次探测唤醒，绝不直接标记就绪。
- 控制面重启会清空已发布 endpoint 和 ready/lease；每次探测周期清理撤销/过期/本地关闭/试点移除/租约过期的路由。Server 不可用超过租约后 `/v1/keys` 不再返回地址。
- 撤销（`revoke_frp`、本地关闭同步、试点移除、凭据轮换/过期）立即清除 endpoint、使旧 `xfrp_` 失效、边缘 `authorize` 拒绝该已知域名；Host 轻量刷新（默认 20s）收到 `frp:null` 后停止 `frpc` 清理已有流。节点重新授权会轮换新凭据/挑战并要求重新探测。
- MySQL 仅做兼容增量迁移（新增列/索引），保留旧表数据；启动时清空发布态而非删表。旧 Host（不发送 `frp` 对象）继续同步 key 但得到 `frp:null`，旧 Server 的 UI 仍将缺失字段视为“暂无可用地址”而非猜测开关。

### 边缘 Caddy 契约

- `deploy/docker/Caddyfile.nodes` 为独立可回滚站点片段；需要共享 Caddy 全局选项：
  `{ on_demand_tls { ask {$CHAT_FRP_ASK_URL:http://127.0.0.1:3100/internal/caddy/ask} } }`。该全局改动必须在 `xgrass-mp` 的 `server/docker/caddy/shared-host/` 单独评审提交，Chat 发布流程不得覆盖根 Caddyfile。若不能修改全局选项，改走 DNS-01 通配证书托管审批，不得无条件开放按需签发。
- `ask` 仅批准已分配、已授权、试点内且未撤销的精确单标签节点域名，并有限速；签发前不要求活动租约（TLS 先于 HTTP 到达），但 `authorize` 每次请求都要求 SNI==Host、路径仅 `/api/*` 或 `/apps/*`、排除 `/api/node*`/`/internal`/`/health`/`/v1`、活动就绪租约有效；非 2xx 即拒绝，Server 不可用失败关闭。
- 保留原始 Host、Authorization、Origin、WebSocket upgrade 与 SSE 流式响应（`flush_interval -1`）；剥离 `/api` 请求的 Cookie/`X-Csrf-Token` 转发头，Apps iframe 使用节点域名的路径作用域 HttpOnly cookie；禁止记录票据、Cookie、Authorization。

## C. Harness、桌面与 Docker

### Host 本地配置与诊断

- 本地授权存于节点 SQLite（`node_sync_state.frp_authorized`，兼容增量迁移）；环境 `XGRASS_FRP_ENABLED=1` 可作为显式 opt-in 并锁定 UI 开关。
- 受限本地管理接口（仍需本机 `manage`/`bootstrap` 管理凭据，绝不暴露到隧道/业务 key）：
  - `GET /api/node/frp`：授权、最后同步/错误、进程/就绪状态、Server 状态、缺二进制/缺配置原因、过期时间；不含任何密钥。
  - `POST /api/node/frp {authorized}`：切换本地授权并立即触发同步/应用；关闭时停止 `frpc` 并通知 Server 撤销。
  - `GET/POST /api/node/frp/config`：本地受限配置入口（transport token、CA 文件/CA PEM、serverName），写入 0600 的 `frp-client.json`/`frp-ca.pem`，不回显 token。
- 本地 transport 解析优先级：环境变量（`XGRASS_FRP_TRANSPORT_TOKEN` / `XGRASS_FRP_TRANSPORT_TOKEN_FILE`、`XGRASS_FRP_CA_FILE`/`XGRASS_FRPC_CA_FILE`/`XGRASS_FRP_TRUSTED_CA_FILE`、`XGRASS_FRP_SERVER_NAME`）→ 本机私有 `frp-client.json` → 默认 `<data_dir>/frp-ca.pem`；缺失只报告 `missing`，不影响本机聊天。
- `FrpcManager`：仅配置变化才重启、停止旧进程、崩溃指数退避（上限 60s）、过期/撤销/退出/冲突停止、临时 TOML 0600 + 目录 0700 并清理；`frpc` 输出丢弃不落日志。状态区分 `disabled`/`starting`/`waiting_ready`/`online`/`expired`/`missing_config`/`backoff`/`error`；进程运行不等于上线（需 Server 探测就绪）。
- 同步循环不再依赖 `XGRASS_SERVER_URL` 环境变量：已登记节点默认使用已保存 Server URL；环境与登记冲突则停止隧道并报错。登记、登录、启动、授权切换、配置变更与 5 分钟全量循环都会调用 `FrpcManager.apply`；本地启用后额外 20 秒刷新 `/v1/harness/frp/refresh` 做提前续期/撤销/就绪态更新，未启用时不新增后台外联。
- 专用隧道 HTTP listener 仅监听 `127.0.0.1:0`（回环 HTTP），只挂业务 `/api/*`（排除 `/api/node*`）、受保护 `/apps/*` 与 `/_xgrass/internal/frp-probe`；业务 key 以外（bootstrap/manage）全部拒绝，不信任来源 IP。`/api/*` 精确只允许 `XGRASS_FRP_WEB_ORIGIN`（默认 `https://chat.example.com`）Origin 与预检，无通配 CORS；Apps iframe/WSS 独立校验实际 Origin/Referer 必须为 Web Origin 或当前 Server 分配节点 Origin。
- `render_frpc_config`：`type="http"`、精确单域名、`localPort=<专用回环端口>`、`transport.tls.enable=true`、`trustedCaFile`、`useSystemCa=false`、`serverName`、`auth.token=<transport token>`、`metadatas.xgrass_credential=<每节点凭据>`、`xgrass_proxy`、`xgrass_protocol="frp_http_v1"`；拒绝非 `frp_http_v1`、非 https 端点、域名不是分配代理名的精确子域、缺少 probe_challenge/CA/serverName/token。

### 桌面

- `scripts/prepare-sidecar.mjs` 在构建 sidecar 后获取并校验固定 v0.72.1 `frpc`，写入 Tauri `externalBin` 命名 `src-tauri/binaries/frpc-<triple>[.exe]`；跨平台构建缺少匹配二进制时明确失败。
- `src-tauri/tauri.conf.json` `externalBin` 增加 `binaries/frpc`；`src-tauri/src/sidecar.rs` 按资源目录/开发目录/目标 triple 解析可信绝对路径并通过 `XGRASS_FRPC_PATH` 传给 sidecar；缺二进制仅禁用远程模式，本机正常启动。
- 本机连接面板「管理本机 key」中显示 FRP 授权开关、最后同步、隧道状态、错误/缺失项（`GET/POST /api/node/frp`）。敏感 transport token/CA 可通过受限本地管理配置/安全存储入口写入节点私有配置，不进入 Server 同步或普通偏好。

### Docker 节点

- `deploy/docker/compose.node.yaml` 保留 `harness_data` 卷、LAN TLS 证书挂载和现有默认行为；显式传入 `XGRASS_FRP_ENABLED`（默认 0）、`XGRASS_FRP_WEB_ORIGIN`、控制 CA 路径 `XGRASS_FRP_CA_FILE`/`XGRASS_FRP_SERVER_NAME`。transport token 从只读 `./certs` 下的可选文件 `/etc/xgrass/certs/frps-token` 读取（缺失时容器仍可启动，Host 报告缺配置）。LAN 验证使用 overlay `compose.node.lan.yaml`（`--lan`，仍不发布 3443）。
- 镜像已含 `/usr/local/bin/frpc`，不发布任何宿主端口；默认容器与 `--lan` 模式分别验证，不用公网映射节点 3443。

## D. frps、Compose 与发布

### Compose/配置变更

- `deploy/docker/frps.toml`：`vhostHTTPPort=8080`、`vhostHTTPTimeout=86400`（避免 SSE 被默认 60s 掐断）、`vhostHTTPSPort` 移除、`transport.tls.force=true`（证书/私钥由 `/etc/frp/tls/server.crt|key` 只读挂载），插件 ops 为 `Login,NewProxy,NewWorkConn,CloseProxy`，控制 token 经环境模板注入；`Dockerfile.frps` 暴露 7000/8080 并增加 `frps-entrypoint.sh`，缺失 token/控制证书/私钥时拒绝启动。
- `compose.control.yaml`：Server 增加 `XGRASS_FRP_PILOT_NODES/CONTROL_DOMAIN/PROBE_ADDR/LEASE/PROBE_INTERVAL`；frps 保持 `profiles:["frp"]`，挂载 `frps.toml` 与 `${XGRASS_FRP_TLS_DIR:-./certs/frps}:/etc/frp/tls:ro`，只在内部 `control` 网络；默认 profile 仍不开 FRP。
- `compose.frp.yaml`：移除宿主机 443:8443，改为 `FRP_IP:7000:7000` + `127.0.0.1:${FRP_VHOST_HTTP_PORT:-18080}:8080`，并要求 `XGRASS_FRPS_AUTH_TOKEN` 与 `FRP_IP`。
- `compose.ci.yaml`：CI Caddy 挂载 `Caddyfile.nodes` 并设置 `CHAT_FRP_ASK_URL`/`CHAT_FRP_VHOST_UPSTREAM`；frps 使用临时控制证书与 8080 vhost 回环端口。
- `env.control.example` / `env.node.example` 已列出新变量与只读 secret/CA 约定，示例不含真实密钥。

### 发布与回滚

- 普通 `publish-server.yml` 只更新原定 Server 服务，不开启 FRP、不重建 MySQL、不覆盖共享节点片段；白名单/备份/恢复列表已纳入 `Caddyfile.nodes`、节点模板与新 env 示例，且清理 FRP 环境覆盖变量避免误开。
- FRP 边缘变更使用独立手动审批工作流 `.github/workflows/deploy-frp.yml`（`environment: production-frp`，固定 `image_tag`、`server_digest`、`frps_digest`）：先部署兼容 Server（开关关），再经审批安装可回滚 `sites/chat-nodes.caddy` 并只 `up -d --no-deps frps`；失败自动恢复旧片段/停止 frps。禁止全栈 `up`/`down -v`。
- Harness 发布仍由 `publish-harness.yml` 独立进行，不自动开启 FRP；Release 附带更新后的 `compose.node.yaml`/`env.node.example`。

## F. 验收命令与结果、生产审批/回滚手册

### 已执行（2026-12-21，工作树）

| 命令 | 结果 |
|---|---|
| `cargo test --locked -p xgrass-server -p xgrass-host` | 通过：host 17 unit + `frp_tunnel` 1 + `http` 1 + contract 6 + `app_proxy` 1；server 3 unit + api 2；MySQL `mysql_` 用例 16 个按约定 ignored（0 运行） |
| `cargo test --locked -p xgrass-server -p xgrass-host --no-run` | 通过（含 ignored 用例编译） |
| `pnpm --dir ui test` | 275 passed / 0 failed（含新的可信 origin/设备状态/轮询竞态相关测试） |
| `pnpm --dir ui build` | 通过 |
| `node --test scripts/fetch-frp.test.mjs` | 10/10 通过 |
| `cargo check --locked -p xgrass-chat` | 通过（本地先准备 `src-tauri/binaries/frpc-x86_64-pc-windows-msvc.exe`） |
| `docker compose ... config -q`（control / ACR / ACR+frp / node / node+lan / CI） | 通过（daemon 未运行仍可渲染）；FRP 端口为 `127.0.0.2:7000:7000` + `127.0.0.1:18080:8080`，CI 为 loopback 80/7000/8080，节点无宿主端口；断言无 443/8443 |
| 本机 Caddy v2.11.9 `caddy validate`（smoke Caddyfile + site + nodes） | 通过 |
| 本机真实 v0.72.1 `frpc verify`/`frps verify` 与 frps+frpc TLS 登录/vhost 转发（Node 插件探针） | 通过；仅作 wire 配置核对，不替代 F 全链路 |

### 未执行/阻塞（不得视为通过）

- Docker daemon 在本环境不可用：临时 MySQL 8.4 上的 `mysql_` ignored 测试（两包共 16 个，0 运行）未执行；镜像构建、`scripts/docker-smoke.sh` 与 `scripts/frp-integration.sh` 容器启动未执行。`docker compose ... config` 与本机 Caddy/`frps verify` 仅核对渲染与线格式，不代替冒烟或互通。
- 固定真实 v0.72.1 的 `scripts/frp-integration.sh`（两节点隔离、Caddy、Server、MySQL、临时 CA）未执行；禁止用 mock、`curl -k` 或仅 `frps verify` 替代。补充的 Windows 真实 v0.72.1 二进制检查仅证明 `frps.toml`/`frpc.toml` 可解析、强制 TLS 登录、Login/NewProxy/NewWorkConn 的真实线格式和 HTTP vhost 转发在 Node 探针下可用，不代表 Server/MySQL/Caddy 全链路通过。
- 预发布隔离域名的真实可信证书/控制 TLS、实际安装桌面包/独立 Docker 节点、另一网络浏览器登录/双设备选中/SSE 首末帧/停止生成/审批/附件/Apps WSS/重连、桌面本机与局域网回归均未执行。
- 生产 DNS `frps.*`/`*.nodes.*`、控制口安全组、证书续期、共享 Caddy 全局选项评审、实际开通/回滚审批未执行。

### 生产上线顺序（需另行批准）

1. 备份配置、镜像摘要、MySQL dump 与配套 `server-master.key`；核对 DNS、安全组只新增 7000、控制 TLS 证书和共享 Caddy 全局 `on_demand_tls` 评审结论（不可改全局则改 DNS-01 通配方案审批）。
2. 先部署关闭开关的兼容 Server，再部署受限边缘与独立 frps，更新两类节点（桌面/Docker/LAN TLS 保持可用），最后仅对试点名单节点本地开启并从外网复验。
3. 回滚顺序：先拒绝边缘节点路由并切断已有隧道（移除/恢复 `chat-nodes.caddy`），关闭 Server 签发与地址输出（`XGRASS_FRP_ENABLED=0` 或清空试点并重启/等待清理），停止独立 frps、收回 7000，恢复已验证的站点片段/镜像，确认原 chat/admin/api 三域与其他共享站点、桌面和 LAN 正常；保留账户、key、登记与数据卷，不执行 `down -v`。
