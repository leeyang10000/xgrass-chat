# Xgrass 原生应用层中继（`xgrass_relay_v1`）部署与运维手册

本手册替代旧 `docs/deploy-frp.md`。`frpc`/`frps`、7000/18080 端口、共享 transport token 与 FRP 插件已从构建、运行和发布链路移除。旧 `harness_frp` 表与旧列仅作为历史兼容保留，不再被读取为授权、不迁移旧 token，`frp_endpoint` 固定为 `null`。

## 1. 架构与边界

- **共享边缘**：同一云主机、同一公网 IP，由共享 Caddy 独占 HTTPS/WSS 443。`chat.example.com`（SPA+账号 API）、`chat-admin.example.com`（管理站）保持不变；API 域 `chat-server.example.com` 同时承载设备通道：
  - `wss://chat-server.example.com/v1/relay/control`（每个启用节点 1 条控制 WSS）
  - `wss://chat-server.example.com/v1/relay/data`（每个活跃请求/SSE/Apps WS 按需 1 条独立数据 WSS，使用一次性 grant）
- **节点域**：`https://chat-nodes.example.com/n/<label>`。所有节点共用同一主机与一张普通证书（无需通配符 DNS 或 on-demand TLS），由 Caddy 按 `/n/<label>` 路径前缀分流并剥离前缀；`label` 由 Server 随机/确定性分配为单个小写 DNS label，唯一且删除后不可复用。不继承旧 `frp_endpoint`，旧子域名形式一律拒绝。
- **私网业务入口**：`xgrass-server` 额外监听私网业务端口（Compose 中容器 `0.0.0.0:3101`，宿主仅映射 `127.0.0.1:3101:3101`；宿主网络模式 Caddy 直接访问 `127.0.0.1:3101`）。业务入口不挂 SPA、`/v1`、管理、诊断或签证接口。仅信任配置的私网来源 CIDR，要求 Caddy 覆盖写入 `X-Xgrass-Relay-Host` / `X-Xgrass-Relay-Sni` / `X-Xgrass-Relay-Label`，前两者与 Host 三者精确等于配置节点主机，label 只取自证明头。
- **单实例**：首版只支持一个 `xgrass-server` 实例；在线连接、待配对 grant、访问会话和流量增量都在进程内，不写 MySQL 在线状态，不做多副本/Redis。Server 重启不恢复旧连接/凭证/grant。
- **隐私边界**：Caddy 与 Server 是受信任的数据处理方，可见请求内容与节点 API Key；**不是端到端加密**。中继不持久化请求体、对话、附件或 Apps 内容，不记录密钥、Cookie、完整 URL/查询串或原始消息。指标只包含低基数计数。业务数据仍由 Harness 本机工作区和数据库持有。

## 2. 授权、身份与配额

### 2.1 远程访问授权（Server 强制）

启用中继需要同时满足：

1. Server 总开关：默认开启（`XGRASS_RELAY_ENABLED=1` 作为首次种子）。之后以管理后台「设备管理 → 中继总开关」为准，写入 `relay_runtime_settings`，无需改环境变量或重启。`XGRASS_RELAY_PILOT_NODES` / 后台试点名单可选，留空放行所有已授权合格节点，非空时仅放行名单内的精确 `harness_id`。
2. 节点本机明确授权：桌面/本机管理 API `PUT /api/node/relay {enabled:true}`（默认关，永不沿用旧 FRP 开关），或 Docker `XGRASS_RELAY_ENABLED=1`（管理员显式授权，UI 只读显示 `managed_by_env:true`）。
3. 节点已被所有者账号绑定（`harnesses.owner_account_id`，通过 `/v1/harness/login` 或管理员分配）。旧登记码创建的无主节点仅保留本机/LAN，不分配公网 label。
4. 协议兼容（`xgrass_relay_v1`），所有者未被封禁且模板允许 `allow_host_relay` / `allow_remote_access`。
5. 所有者未在设备面板或管理后台撤销远程访问（`owner_revoked=0`）。撤销立即断开控制/数据流；需要所有者显式重新批准，且**重新批准不代替本机同意**。
6. 访问者每次发起远程访问还必须具备：有效交互登录会话（非 PAT/节点 key）、已登记的可信客户端安装、`allow_remote_access` 权限、未被封禁、目标 key 已由该访问者认领（跨账号共享还需所有者与访问者 `allow_shared_access`）、`POST /v1/relay/sessions {harness_id,key_id}` 签发的短期访问票据（默认 5 分钟 TTL，4 分钟可续期，服务端仅存摘要并轮换）。

设备凭据（`xgd_`）、账号登录会话、节点业务 key（`xg_`）、远程访问会话（`rls_`/`xra_`）和一次性数据 grant（`gra_`）是五种不同身份，不能互换。同步（`POST /v1/harness/sync`）只上报能力与本地意图，不覆盖更新后的关闭或所有者撤销；显式开关使用幂等 `PUT /v1/harness/relay {enabled, expected_epoch}`。所有者撤销/批准使用 `PUT /v1/harnesses/{id}/relay-policy {action:"revoke"|"approve", expected_epoch}`（仅所有者交互会话/管理后台）。

### 2.2 黑名单与配额（P）

- `access_bans`：主体类型 `user` / `harness` / `client`，范围 `all`（全账号禁用）或 `remote`（仅禁止远程），必须填写原因、可设到期时间；解除保留记录且不复活旧凭据。
- `policy_templates` + `account_policies`：权限项 `allow_login`、`allow_bind`、`allow_host_relay`、`allow_remote_access`、`allow_shared_access`；四类独立配额：`max_bound_harnesses`、`max_online_harnesses`、`max_login_clients`、`max_remote_sessions`。`0` 表示禁止，`null` 表示不限，负数拒绝。默认模板保留既有本机/LAN 能力；生产开通前管理员必须在后台确认四项实际值与超额影响。
- 登录客户端由 Server 首次成功登录登记并返回随机不透明安装凭据（Web 为 `xg_client` HttpOnly Host-only Cookie；桌面/Android 使用系统安全存储），Server 只存摘要；`devices` 通知注册不计入登录客户端名额。清数据/重装会成为新安装。

## 3. 配置变量

### Server（`compose.control.yaml` / `env.control.example`）

| 变量 | 默认 | 说明 |
|---|---|---|
| `XGRASS_RELAY_ENABLED` | `1` | 首次启动种子；为 0 时种子为关闭。正式开关在 Admin 设备管理，关闭后不分配/公开地址 |
| `XGRASS_RELAY_PILOT_NODES` | 空 | 逗号分隔的可选试点 `harness_id` allowlist；留空放行所有已授权合格节点，非空仅放行名单内节点 |
| `XGRASS_RELAY_NODE_DOMAIN_SUFFIX` | `chat-nodes.example.com` | 精确共享节点主机名（变量名保留历史；不再作域名后缀/通配符匹配）；节点 base 为 `https://<该主机>/n/<label>`，浏览器共用 Origin 为 `https://<该主机>` |
| `XGRASS_RELAY_WEB_ORIGIN` | `https://chat.example.com` | 精确 Web Origin（无路径/端口） |
| `XGRASS_RELAY_INGRESS_BIND` | `127.0.0.1:3101` | 私有业务监听；Compose 内为 `0.0.0.0:3101` 且只映射宿主 `127.0.0.1:3101` |
| `XGRASS_RELAY_INGRESS_TRUSTED_CIDRS` | `127.0.0.1/32,::1/128,172.16.0.0/12` | 私网 Caddy 来源白名单 |
| `XGRASS_RELAY_MAX_ACTIVE_PER_NODE` | `32` | 每节点活跃数据流 |
| `XGRASS_RELAY_MAX_LONG_PER_NODE` | `16` | 每节点长流（SSE/Apps WS）上限 |
| `XGRASS_RELAY_RESERVED_SHORT_SLOTS` | `4` | 留给停止/审批等短操作的名额，长流不能占用 |
| `XGRASS_RELAY_MAX_PENDING_PER_NODE` | `16` | 每节点待配对 grant |
| `XGRASS_RELAY_MAX_ACTIVE_GLOBAL` | `256` | 全局活跃流 |
| `XGRASS_RELAY_MAX_PENDING_GLOBAL` | `128` | 全局待配对 |
| `XGRASS_RELAY_OPEN_TIMEOUT_MS` / `FIRST_RESPONSE_MS` | `10000` / `30000` | 开流 / 首个响应头预算（SSE/WS 不设总超时，使用心跳与写阻塞） |
| `XGRASS_RELAY_HEARTBEAT_MS` / `HEARTBEAT_TIMEOUT_MS` | `15000` / `45000` | 控制 WSS 心跳与超时 |
| `XGRASS_RELAY_POLICY_REVALIDATE_SECS` | `5` | 数据库外部变更复核周期（查询失败按拒绝处理） |
| `XGRASS_RELAY_ACCESS_TTL_SECS` / `ACCESS_RENEW_AFTER_SECS` | `300` / `240` | 访问票据 TTL / 续期点 |
| `XGRASS_RELAY_USAGE_FLUSH_SECS` | `10` | 流量增量批量落库周期 |
| `XGRASS_RELAY_USAGE_RETENTION_DAYS` / `XGRASS_RELAY_AUDIT_RETENTION_DAYS` | `400` / `365` | 日流量汇总/审计日志保留天数 |

### Host（`compose.node.yaml` / `env.node.example`）

| 变量 | 默认 | 说明 |
|---|---|---|
| `XGRASS_SERVER_URL` | 空 | 已登记/登录的可信 Server API Origin |
| `XGRASS_RELAY_ENABLED` | `0` | Docker 管理员显式授权；未设置/0 不改写本机设置；`1` 时 UI 只读并标记环境管理 |
| `XGRASS_RELAY_WEB_ORIGIN` | `https://chat.example.com` | 精确 Web Origin |
| `XGRASS_RELAY_NODE_DOMAIN_SUFFIX` | `chat-nodes.example.com` | 本地可信节点精确主机名；Server Welcome/访问票据/keys 返回的节点 base 必须严格匹配 `https://<该主机>/n/<单标签>`（无尾斜杠/查询/端口/用户信息），旧 `<label>.<主机>` 子域名一律拒绝 |
| `XGRASS_RELAY_CA_FILE` | 空 | 自托管自定义 CA PEM（默认使用 WebPKI 公共根，严格 TLS 链与主机名校验，不跟随 3xx） |

## 4. 数据面与协议要点

- 控制连接仅 `Authorization: Bearer <xgd_...>`，数据连接仅 `Authorization: Bearer <一次性 grant>`；双方强制 `Sec-WebSocket-Protocol: xgrass-relay.v1`，拒绝浏览器 `Origin`、重定向和 query token。
- 握手：`hello -> welcome -> ready -> check{nonce} -> checked{nonce} -> active`。`check` 由 Host 对自身受限回环 listener `/api/meta` 做无 key 自检（必须 401）通过后才登记在线；心跳不替代业务通路检查。
- 数据协议：文本 JSON `request_head -> 二进制正文块(<=64 KiB) -> request_end`，反向 `response_head -> 二进制块 -> response_end`；头为有序键值对数组保留重复 `Set-Cookie`，总量 <=32 KiB，URI <=8 KiB，每方向最多 4 个排队块，背压流式。错误只携带枚举。响应头发出后出错直接中止流，不拼接 JSON。
- Apps WS：先通过 `app_ws` 数据连接发送受限路径、Origin、允许的 `xg_app_*` Cookie 与子协议候选，Host 在固定回环路径完成真正上游鉴权与升级后返回 `ws_accept {subprotocol?}`/`ws_reject`，随后 Server 才向浏览器返回 101；数据相位以二进制首字节 `0=text/1=binary/2=close` 区分，单消息上限 1 MiB。
- 路由白名单（Server/Host 共用 `xgrass-relay-protocol::policy`）：仅 `router.rs` 的 `tunnel_api_routes` 方法与路径（chat/steer/abort/compact/approval/question/mode/plan-review、meta/events/history/attachment/workspace-entries/tasks/{id}/preview/kb/page/schedules/settings/providers/apps、POST tasks/new、sub-agents/{id}/interrupt、apps 操作）加受保护 `/apps/__launch*` 与 `/apps/release|dev/...`。拒绝 `/api/node*`、设置/提供商/Apps 安装写入、`/internal`、`/_xgrass`、`/v1`、`/health`、绝对 URI、反斜杠/控制字符、编码分隔符/遍历与重复解码。

## 5. 构建与发布门禁

- `prepare-sidecar.mjs`、`tauri.conf.json`、`src-tauri/src/sidecar.rs`、`Dockerfile.harness` 均不再下载/注入/打包 `frpc`/`frps`。离线回归见 `scripts/prepare-sidecar.test.mjs`。
- 普通 Server/Harness/Desktop 发布不改变中继授权范围、不重启 MySQL、不覆盖共享 Caddy、不启动旧服务。`relay-edge.yml` 是独立手动审批工作流（`production-relay`）：从当前提交传输 `Caddyfile.site` / `Caddyfile.nodes` 到每次运行独立的临时目录并校验摘要后，才快照共享 Caddy 的 `chat.caddy` / `nodes.caddy`（记录原文件不存在状态）和修改线上片段；修改后先 `caddy validate` 再 reload，校验或重载失败时恢复同一批次快照、重新校验并确认 Caddy 运行，恢复失败明确输出 `CRITICAL` 告警。`enable` 安装两个片段；`disable` 只撤下 `nodes.caddy`，保留 Web/Admin/API 片段且不改服务端中继授权；`rollback` 仅选择已标记 `verified` 且未回滚过的变更批次，整批恢复两个片段。隔离验证见 `scripts/test-relay-edge.sh`。
- 旧 `deploy-frp.yml`、`compose.frp.yaml`、`frps.toml`、`Dockerfile.frps`、`fetch-frp.*` 已删除；严禁恢复。

## 6. 验收与生产启用顺序

1. **兼容发布**：先部署关闭状态的 Server（迁移幂等新增表，不删旧表）、无 FRP Host/Web/Android，验证本机与 LAN 正常。
2. **隔离验证**：使用独立 Compose 项目、临时 CA、真实 Caddy + Server + MySQL + 两台登记 Harness（其中一台 `--lan` TLS），验证 `scripts/relay-integration.sh` 矩阵（未启用不发布地址、双端授权后 ready、跨节点隔离、SSE/停止/审批/问题/历史、Range 206/416、Apps ticket/WS、撤销 2 秒内断流、负载与日志脱敏）。本仓库当前环境 Docker/MySQL/Android SDK 条件见 `docs/release-acceptance.md`。
3. **预发布**：在受控隔离域验证真实证书、共享 Caddy 兼容、Windows 安装包与独立 Docker 节点，另一网络 Web 与 Android 点击两台设备；关闭后回退本机/LAN。
4. **生产前盘点**：确认旧 FRP 是否仍部署、旧端口/服务归属、共享 Caddy 全局 `on_demand_tls` 是否已有其他站点策略；备份镜像、配置、MySQL 与主密钥；通知停用窗口。不得全栈 `down -v`。
5. **逐级启用**：Server 总开关默认开启，可在管理后台随时关闭或收紧试点名单；再逐节点打开本机「允许远程访问」；外网复验后再扩大。
6. **回滚**：先撤销节点授权并关闭 Server relay，确认列表无地址、已知 URL 与数据流不可用；再还原已验证的 Caddy 片段与无 FRP 安全版本。若没有旧无 FRP 包，保持本版关闭远程；绝不自动恢复 FRP 下载/执行。保留 MySQL 兼容表、账号、登记、key、数据卷与 LAN 设置，复验三个原站点及其他共享站点。

## 7. 节点域名 TLS 握手失败

若 `chat.example.com` / `chat-server.example.com` 证书正常，而 `chat-nodes.example.com` 在握手阶段返回 `ERR_SSL_PROTOCOL_ERROR` 或 `tlsv1 alert internal error`（根路径也拿不到 HTTP 状态），说明共享边缘没有为该精确主机提供站点块或证书。Web 与 Android 公网中继都会失败；桌面端 `relay control session ready` 只证明控制通道，不证明节点站点可用。不要关闭证书校验。将修复后的 `relay-edge.yml` 合入默认分支后，在 `production-relay` 审批下执行 `enable`（原因写明本次故障），确认 `https://chat-nodes.example.com/` 返回 Caddy 404 后再复验 `/n/<label>/api/meta`。若只需撤下节点站点，用 `disable`，不要重跑会覆盖 `chat.caddy` 的旧脚本。
