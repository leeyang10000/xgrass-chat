# 发布验收与交接记录

更新时间：2026-12-21。范围：Xgrass Chat 原生应用层中继（`xgrass_relay_v1`），替代 FRP，包含 A/P/R/G/B/C/D/E/F 全阶段。本记录严格区分 **代码完成 / 隔离验证 / 预发布验证 / 生产启用**；本机未执行的检查不写成通过。

## 1. 状态总览

| 状态 | 内容 |
|---|---|
| 代码完成 | 共享协议/策略、Server 强制远程鉴权与四类配额/黑名单/权限模板、Host 原生控制/数据 WSS 与流式业务转发、Web/桌面/Android 客户端迁移、流量统计与管理后台、Caddy/Compose/工作流/文档清理 |
| 本地离线验证 | 通过：Rust workspace check、协议/Server/Host 离线单测、UI 测试、Android 单测/lint/assemble、Admin lint/build、Node 打包/配置回归、shell 语法 |
| 隔离验证（真实 MySQL 8.4 ignored 测试、Docker 构建/Compose/Caddy validate/smoke、真实双节点端到端与负载） | **未执行（环境阻塞）**：本机 Docker daemon 不可用、无本机 MySQL 3306、无隔离 CA/两节点网络；需在有 Docker 的隔离环境按第 5 节复跑 |
| 预发布验证（真实证书/共享 Caddy/Windows 安装包/跨网络 Web+Android） | **未执行**：无预发布环境与权限 |
| 生产启用 | **未启用**：默认 `XGRASS_RELAY_ENABLED=0`，未改动 DNS/共享 Caddy/生产账号/数据库/镜像仓库 |

## 2. 本地已执行结果（2026-12-21）

| 命令/检查 | 结果与证据 |
|---|---|
| `cargo test -p xgrass-relay-protocol` | 12 passed / 0 failed（控制/数据/策略/限额正反例、WS 帧、契约 fixtures；HTTP `response_head` 拒绝伪造 101） |
| `cargo test --workspace --all-targets`（`cargo check --workspace --all-targets`） | 编译检查通过（仅有未使用项/既有警告） |
| `cargo test -p xgrass-server --lib` | 12 passed / 0 failed / 7 ignored（含权限覆盖/配额校验单测；MySQL 8.4 用例按设计默认跳过） |
| `cargo test -p xgrass-server --test api`（默认） | 离线用例通过；`contract_fixtures_match_server_wire_shapes` 通过；MySQL ignored 用例见第 4 节未执行项 |
| `cargo test -p xgrass-host`（默认）/ `--test relay_tunnel` | 29 passed / 0 failed / 2 ignored（19 unit + 7 contract + 1 app_proxy + 1 http + 1 relay_tunnel；MySQL sync 2 例 ignored）；`relay_is_default_off_and_legacy_frp_files_are_never_executed` 通过（旧 FRP API 404、meta 仅声明原生中继、不执行伪造 frp-client/frpc） |
| `pnpm --dir ui test` | 276 passed / 0 failed |
| `pnpm --dir ui build` | 见最终复跑记录（通过） |
| `pnpm --dir admin lint` / `build` | lint 仅既有样式类 warning、0 error；`vite build && tsc -b` 通过 |
| `pnpm --dir admin test` | 新增纯逻辑关键交互测试：6 passed / 0 failed |
| `android/gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug`（Android Studio JBR） | BUILD SUCCESSFUL；53 个 unit tests / 0 failed；lint `0 errors, 47 warnings, 7 hints`；Debug APK 生成 |
| `node --test scripts/prepare-sidecar.test.mjs` | 断言无 FRP 下载/打包、Compose/Caddy 校验，并检查 `relay-edge.yml` 从当前提交传输片段且 enable/disable/rollback 分支分离 |
| `bash -n scripts/docker-smoke.sh scripts/relay-integration.sh scripts/test-relay-edge.sh` | 语法通过 |
| `bash scripts/test-relay-edge.sh` | 隔离 Caddy：enable/disable/rollback、缺件/摘要失败、validate/reload 失败恢复 |
| `cargo fmt --all -- --check` | 见最终复跑；若仓库既有未格式化文件导致失败，已对本次新增/修改文件单独校验并记录 |

未执行的验证不可由上述离线结果替代。

## 3. 12 项必交映射与证据

| # | 需求 | 代码/配置位置 | 现有测试/校验 | 隔离/预发布仍需验证 |
|---|---|---|---|---|
| 1 | 移除 FRP 下载/运行/打包/发布 | 删除 `frpc.rs`/`frp.rs`/`frpc.rs` host、`fetch-frp.*`、`compose.frp.yaml`、`frps.toml`、`Dockerfile.frps`、`frps-entrypoint.sh`、`deploy-frp.yml`；`prepare-sidecar.mjs`/`tauri.conf.json`/`sidecar.rs`/`Dockerfile.harness` 去 FRP | `scripts/prepare-sidecar.test.mjs`、`relay_tunnel.rs`、`crates/xgrass-server/tests/api.rs` 旧路由 404/旧字段兼容断言、android `HarnessApiTest` 无 `frp_http_v1` | Docker 镜像/安装包实际文件清单、干净 Windows 机 Defender 环境安装/首启 |
| 2 | Rust 原生应用层中继 | `crates/xgrass-relay-protocol`（control/data/policy/limits）；Server `relay/{config,registry,access,control,ingress,stream,usage,store}.rs`；Host `relay/{manager,client,dispatch}.rs` | 协议 9 测试、Server `relay`/API 离线测试、Host `relay_tunnel`/`app_proxy`/`http`/`contract`、契约 fixtures | 真实 Caddy+Server+MySQL+两 Harness 的 WSS/HTTP/SSE/Apps WS 端到端 |
| 3 | Server 强制远程鉴权 | 设备控制/数据 WSS 握手鉴权；`/api/*` 双层 `Authorization: Bearer xg_` + `X-Xgrass-Relay-Access`；`/apps` launch ticket/App Cookie 会话绑定；`POST /v1/relay/sessions`、`renew`、`DELETE` | Server `relay/access` 单元与 API 离线部分；契约 `contracts/v1/relay/*`；UI `transport.test.ts`/`transport-contract.test.ts`；Android `ServerApiTest`/`HarnessApiTest`/`ConnectionStoreTest` | 真实双层拒绝矩阵、跨节点隔离、错误 Origin/SNI、浏览器预检/续期、Apps 真实 iframe/WS |
| 4 | 用户/设备黑名单 | `access_bans` 表与 API/管理后台；`subject_type=user|harness|client`、`scope=all|remote`、到期/原因/解除；登录/请求/中继/会话实时校验 | Server store/policy 离线单测；Admin 页面与纯逻辑测试；MySQL ignored 待跑 | 真库并发封禁/解封、旧凭据不复活、2 秒断流 |
| 5 | 四类配额 | `policy_templates`/`account_policies` + `policy.rs`；`max_bound_harnesses`、`max_online_harnesses`、`max_login_clients`、`max_remote_sessions` 原子预占/释放/降额 | policy 单元测试；Server 登录/绑定/中继准入调用；Admin 权限模板页面/测试 | 真库事务并发屏障 20 路准入、0/1/2/不限矩阵、换绑/重启/旧会话迁移 |
| 6 | 实时撤销与强制断开 | 反向索引与 `CancellationToken`；登出/禁用/封禁/解绑/key 撤销/策略收紧/后台强断；`cancel_harness`/`cancel_user`/`cancel_client`/`cancel_login_session`；策略 5 秒复核 | 代码路径与离线单测；Admin 撤销/断开接口；Host manager 生命周期 | 真实在途 HTTP/SSE/Apps WS 2 秒内断开、不误伤其他访问者、故障回滚 |
| 7 | 流量统计 | `relay/usage.rs` 内存增量（10 秒/阈值/停机 flush，幂等批次 `relay_usage_batches`）、`relay_usage_daily` 日汇总与按日/访问者/Harness/客户端查询 | `apply_usage_batch`/`admin_usage_summary` 代码与离线框架；Admin 流量页；MySQL 集成待跑 | 固定字节上传/下载/Range/SSE/WS 对账、UTC 跨日、批次重试/去重、异常退出缺口可见 |
| 8 | 管理后台基础管控 | `admin/src/routes/_app/{relay-devices,relay-sessions,bans,policies,usage,audit}.tsx`、`lib/api.ts`、`lib/types.ts`、`lib/nav.ts`、总览 | `admin build`、`admin lint`、`admin test`（纯逻辑）；现有用户/邀请码功能保留 | 真实浏览器与 Server 联调、CSRF/权限失败提示、操作后刷新关联查询 |
| 9 | 可配置权限/配额模型 | 内置默认模板 + 命名模板 + 账号分配/覆盖；权限项 `allow_login/allow_bind/allow_host_relay/allow_remote_access/allow_shared_access` 与四类上限；`preview` 影响范围 | policy 单元测试；Admin 模板/覆盖/预览接口与页面 | 真库模板并发修改/版本冲突、优先级与降额保留/关闭行为 |
| 10 | 认证/身份分离与隐私边界 | `xgd_` 设备凭据、账号会话、`xg_` 节点 key、`rls_`/`xra_` 远程访问票据、`gra_` 一次性 grant 分离；服务端只存票据摘要；日志/指标低基数 | 协议控制/数据校验、Server/Host 测试；`contracts/v1/relay` 负例 | 抓包/日志脱敏扫描、票据不落 URL/持久化、崩溃/重启不恢复旧票据 |
| 11 | Web/桌面/Android 客户端 | Web/桌面 `harnessClient.ts` 单飞票据/严格源校验/忽略旧 FRP 字段；Android `RelayAccess.kt`/`ServerApi`/`HarnessApi`/`ConnectionController`；本机开关与所有者撤销/批准 UI | UI 276 测试、Android 51 测试、契约测试 | 真机/跨网络点击设备、LAN 优先回退、关闭/撤销后已知 URL 不可用、Apps iframe |
| 12 | 部署/迁移/回滚与文档 | `deploy/docker/*` 重写、`publish-server.yml`/`relay-edge.yml`/`ci.yml` 等更新、`docs/deploy-relay.md`、`docs/docker-deploy.md`、本文件 | Node 配置回归、shell 语法、`git diff` 检查 | Docker build/compose/caddy validate/smoke、预发布审批与生产回滚演练 |

## 4. 未验项与阻塞原因

1. **MySQL 8.4 真库测试**：所有 `mysql_*` ignored 用例（Server store/api、Host sync、新增 usage/admin 相关）需 `XGRASS_TEST_MYSQL_ADMIN_URL` 指向一次性临时 MySQL 8.4；本机无 Docker daemon、无 3306 服务，均未执行。
2. **Docker 镜像/Compose/smoke**：`docker buildx`、`docker compose config`、Caddy 容器内 `caddy validate`、`scripts/docker-smoke.sh` 未执行；当前环境 `docker info` 不可用。脚本已做静态检查并通过 `bash -n`。
3. **真实双节点隔离验收**：需要真实 Caddy + Server + MySQL + 两台 Harness（其中一台 `--lan` TLS）与临时 CA；尚未在具备 Docker 的隔离环境运行。`scripts/relay-integration.sh` 目前是安全脚手架：默认只验证关闭状态，启用完整矩阵需按第 5 节补充或由运维环境执行；**不得把脚手架退出 0 当作完整双节点验收**。
4. **负载/资源基准**：并发上限、慢消费者、连接风暴、早退/半途断开、RSS/FD/任务回收与延迟 p50/p95 未测。
5. **预发布/生产**：真实证书/DNS、共享 Caddy 全局 `on_demand_tls`、Windows NSIS 实际安装包内容与干净机首启、生产 ACR 推送、SSH 部署与回滚演练均未批准/未执行。
6. **Android 真机**：模拟器/真机上的 NSD 发现、LAN 私有 CA、跨网络原生中继、FCM 送达与媒体编码组合未验证；本机仅运行 JVM 单测、lint 与 debug 打包。
7. **本地遗留文件**：工作区 `src-tauri/binaries/` 中仍可见旧的 `frpc-x86_64-pc-windows-msvc.exe`、`frps-x86_64-pc-windows-msvc.exe` 本地文件（不在 `externalBin`、不参与打包/运行，且按约束未擅自删除用户文件）；`scripts/prepare-sidecar.mjs` 与测试不引用它们，干净安装包/镜像文件清单仍需在隔离构建环境复核。

`cargo fmt --all -- --check` 的失败全部来自改动前即存在的未格式化文件（`xgrass-app/gateway.rs`、`xgrass-core/{browser_host,chat,cua,events,history}.rs`、`xgrass-harness/src/{llm/openai_completions,tools/fs}.rs`、`xgrass-host/src/{apps_proxy,cli,router}.rs`、`xgrass-host/tests/{http,sync}.rs`、`xgrass-server/src/{api,store}.rs`、`xgrass-server/tests/api.rs`、`src-tauri/src/lan.rs`）；本次新增/重写的协议、relay 模块、`admin.rs`、`policy.rs` 与 `relay_tunnel.rs` 已用 `rustfmt --edition 2021` 验证通过。

## 4.1 FRP 残留扫描说明（按计划 E5）

全仓 `frp|frpc|frps|7000|18080|CHAT_FRP|XGRASS_FRP|deploy-frp|fetch-frp|frp-integration` 扫描后，所有命中均属于以下允许类别，未发现运行时/构建/发布依赖：

- **旧字段兼容与负例契约**：`contracts/v1/claim_response.json`（`frp_endpoint:null`、`frp_status:"disabled"`）、`sync_response.json`/`meta.json`/`README.md` 中的旧字段说明、`contracts/v1/relay/control_negative_old_protocol.json`（`frp_http_v1` 被拒绝）、UI `serverClient.ts`/`connection.ts`/`transport-contract.test.ts` 忽略旧字段、Android `HarnessApiTest` 断言无 `frp_http_v1`、协议 `control.rs`/`policy.rs` 负例及 `relay_tunnel.rs`/`api.rs` 断言旧接口 404 与伪造旧文件不执行。
- **历史迁移/兼容**：`crates/xgrass-server/src/store.rs` 保留旧 `harness_frp` 表与 `frp_*` 列、清理旧 `frp_endpoint` 值，但不将其读取为授权、不迁移旧 token；`relay/store.rs` 把旧字段强制置空/`disabled`；`xgrass-host/src/keys.rs` 仅提供清除旧开关的兼容入口；Server API 测试中的旧用例/环境变量清理。
- **脚本/文档负向检查**：`scripts/prepare-sidecar.test.mjs`（断言无 FRP 下载/打包及旧端口/Compose 服务，并检查 `relay-edge.yml` 从当前提交传输片段）、`scripts/test-relay-edge.sh`（隔离 Caddy 启用/停用/回滚与失败恢复）、`scripts/docker-smoke.sh`（断言无 frps/旧端口/旧路由）、`scripts/relay-integration.sh` 与 `docs/`（说明已删除/禁止恢复）。CI 冒烟 Caddy 映射端口使用 `18090`，旧 `18080` 不再作为配置端口；`7000` 仅在无关测试时间值等位置出现。
- **本地未跟踪遗留二进制**：`src-tauri/binaries/frpc*`/`frps*` 为本地忽略文件，未清理、未列入 `externalBin` 或任何脚本；请在受控环境确认后自行处置，不应继续分发。

## 5. 隔离环境复跑清单（需真实资源）

前置：Docker Compose ≥ 2.24.4、本地已加载 `xgrass-local/xgrass-server:test`、可拉取/加载 `mysql:8.4` 与固定 digest 的 `caddy`、临时 CA（不使用 `curl -k`）、独立 Compose 项目。

1. 真库测试：
   ```bash
   cargo test --locked -p xgrass-server mysql_ -- --list
   XGRASS_TEST_MYSQL_ADMIN_URL='mysql://root:<test-admin-password>@127.0.0.1:<port>/mysql' \
     cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2
   XGRASS_TEST_MYSQL_ADMIN_URL='mysql://root:<test-admin-password>@127.0.0.1:<port>/mysql' \
     cargo test --locked -p xgrass-host --test sync mysql_ -- --ignored --test-threads=1
   ```
   覆盖空库/历史 FRP 表升级、重复迁移、同步/认领、策略/封禁/配额、usage 批次去重与跨日汇总、Admin API 权限/CSRF。
2. 构建/渲染/验证：`bash scripts/docker-build.sh server web admin`（WSL docker-ce + 每镜像 dockerignore allowlist）、`docker compose ... config -q`（control+acr、control+ci+acr 负例、node、node+lan）、在 Caddy 容器执行 `caddy validate`、`IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh`；检查 Server 镜像无 `/app/ui`、`/app/admin` 与 frpc/frps，Web/Admin 镜像含 `/srv/index.html` 且非 root，Caddy 片段 HTML→静态上游、`/v1`→`3100`。
3. 双节点矩阵（脚本或人工按 `docs/deploy-relay.md` 第 6 节）：
   - 关闭/仅一端授权不发布 endpoint，本机与 LAN 正常；开启且名单为空时，已授权且会话 ready 的合格节点才发布；非空 allowlist 漏列仍不发布。
   - 仅有效访问票据 + 对应节点 key 可访问 `/api/meta`（返回目标 `harness_id`）；无 key/错 key/错会话/PAT/跨节点/未知域/错误 SNI 全部拒绝；验证 Web OPTIONS、Android 无 Origin、错误 Origin、管理/健康路径。
   - 真实聊天、SSE 首末帧与长心跳、停止/审批/问题/历史；大附件摘要与 Range 206/416；并发下载时停止事件仍达。
   - Apps ticket 一次兑换、跨节点 Cookie 隔离、iframe 与文本/二进制 WS 双向及关闭；确认账号 Cookie/CSRF/内部头未到 Host。
   - 登出/封禁 owner/Harness/客户端/访问者、撤销/重新批准、超时、Server 重启：新流立即拒绝，已建流目标 2 秒内断开；另一访问者流不受影响；解封不复活旧凭据。
   - 固定字节对账流量总量/分组/今日/月；核对日志无 key/ticket/Cookie/请求体/完整 query。
   - 负载：并发上限、慢消费者、连接风暴、早退与半途断开，记录 p50/p95、RSS/FD/活跃任务与回收；同时做同环境直连基线对比。

## 6. 预发布、上线与回滚（待审批）

1. **预发布**：在受控隔离域部署真实证书与共享 Caddy 兼容片段，运行 Windows 安装版与独立 Docker 节点；另一网络 Web 与 Android 分别点击两台设备，验证聊天/SSE/附件/审批/Apps，确认局域网优先、关闭后恢复本机。未获权限时本项保持“未验证”。
2. **生产前盘点**：确认旧 FRP 是否仍部署、旧端口/服务归属、现有站点与共享 Caddy 全局 `on_demand_tls` 策略；备份镜像摘要、配置、MySQL、主密钥；通知停用窗口。不得全栈 `down -v` 或重置卷。
3. **发布顺序**：先兼容迁移并部署关闭中继的 Server；再部署无 FRP 的 Host/Web/Android，验证本机/LAN；经单独批准（`relay-edge.yml`）应用 Caddy 片段/DNS/私网入口；`XGRASS_RELAY_PILOT_NODES` 为可选 allowlist（可留空放行所有合格节点），逐节点取得本机/环境授权后打开 `XGRASS_RELAY_ENABLED=1`，外网复验后再扩大。
4. **回滚**：先撤销节点授权、关闭 Server relay，确认列表无地址、已知 URL 与已建流不可用；再还原已验证的 Caddy 片段与无 FRP 安全镜像/安装包；保留 MySQL 兼容表、账号、登记、key、数据卷与 LAN 设置；复验三个原站点及其他共享站点。若没有旧无 FRP 包，则保持本版关闭远程，绝不恢复 FRP 下载/执行。

## 7. 增量：代码块默认折叠与浏览器 SPA 独立部署（2026-12-23）

本增量不改变上一节的中继验收边界。

| 项目 | 代码/配置 | 验证与边界 |
|---|---|---|
| 代码块默认折叠 | 节点 `appearance.codeBlockCollapsed`（缺省 `true`，SQLite `"1"`/`"0"`，不进 CUA/host-settings 快照）；Web/Tauri `CodeBlock` 单块 `useState` 开关；Android Markwon `expandedKeys` 单块展开 | 核心设置 merge/DB round-trip、UI `presentation`/locale 测试、`ui build`；Android JVM 单测与构建（本环境结果见交付说明）。单块按钮不改节点设置；设置变更只影响新挂载的块 |
| 折叠渲染契约 | 工具栏顺序换行/预览/复制/折叠；`aria-expanded`；根 `data-code-collapsed`；折叠仅隐藏 `.content`，`pre` 留在 DOM 供复制/预览读取完整 fence；banner 折叠态补底部圆角并去底边 | 需浏览器人工确认默认折叠、通用开关、单块切换、复制/预览与圆角（本地无浏览器自动化） |
| 浏览器 SPA 独立部署 | Server 不再构建/复制/默认托管 SPA；`default_ui_dir`/`default_admin_dir` 只认 `XGRASS_UI_DIR` / `XGRASS_ADMIN_DIR`（`--ui-dir` / 迁移测试显式目录仍可用）；新增 `Dockerfile.web` / `Dockerfile.admin`（非 root Caddy `:80`，不反代 `/v1`）和 `Caddyfile.static`；`compose.control.yaml` 新增仅绑定宿主回环 `8081`/`8082` 的 `web`/`admin`；`Caddyfile.site` GET/HEAD→静态上游、`/v1/*`→`3100`；Admin 保持 `VITE_API_BASE` 空 + `same-origin` | `xgrass-core`、`xgrass-server` 离线测试与 UI/admin 构建；Docker 构建、Compose 渲染、`caddy validate` 与 `scripts/docker-smoke.sh`（Server 无 `/app/ui` `/app/admin`、静态镜像有 `index.html`、边缘 HTML→静态、`/v1`→Server）需在有 Docker 的隔离环境复跑 |
| 发布与桌面 | 新增 `publish-web.yml` 推送 `xgrass-chat-web` / `xgrass-chat-admin` 并可只 `up` web/admin、不重建 Server、不改共享 Caddy；`publish-server.yml` 移除镜像 SPA 校验；Tauri `frontendDist` 仍为 `../ui/dist`，桌面仍嵌入同一套 `ui/`，不加载 `chat.example.com` | 仅仓库模板；生产首次切流必须将无 SPA Server、静态容器和共享 Caddy 片段同批审批，本地 smoke 不代替线上切流；预发布/生产未执行 |

本增量本地结果（2026-12-23）：`pnpm --dir ui test` 378 passed / 0 failed，`pnpm --dir ui build` 通过；`pnpm --dir admin build`、`lint`（既有 warning、0 error）、`test`（6 passed）通过；`cargo test -p xgrass-core code_block_collapsed` 2 passed，`cargo test -p xgrass-server` 50 单测 + 2 集成 passed（MySQL ignored 未跑），`cargo check -p xgrass-host --all-targets` 通过；Android `:app:testDebugUnitTest :app:lintDebug :app:assembleDebug` 全量 BUILD SUCCESSFUL（含新增插件展开/设置默认值测试）。`cargo test -p xgrass-core` 全量运行仍有既有无关失败 `skills::tests::bundled_app_development_skill_is_english`（本增量未改该技能文件）。Docker 构建 `Dockerfile.server` / `Dockerfile.web` / `Dockerfile.admin` 成功；Compose 渲染与 `scripts/docker-smoke.sh` 通过（验证 Server 镜像无 `/app/ui`、`/app/admin` 与 frpc/frps，静态镜像非 root 且含 `/srv/index.html`，Caddy 实际加载片段后 HTML→静态上游、`/v1/*`→Server、`index.html` `no-store`、静态容器不反代 `/v1`）。无头 Chrome 对折叠组件的独立渲染验证通过：默认折叠、按钮顺序换行/预览/复制/折叠、折叠时内容 `display:none` 且 `pre` 仍在 DOM、复制读取完整正文、banner 底部圆角/去底边，展开后恢复 `display:contents` 与边框；完整应用的通用开关持久化与单块按钮不写回设置由代码路径与构建校验，未做真实节点连接下的人工全流程走查。生产首次切流仍未执行。

## 8. 增量：原生 iOS 内测（2026-12-27）

范围：按计划新增独立 SwiftUI iPhone 客户端 `ios/`（iOS 17+，`com.xgrass.chat.ios`），以 Android 原生主线与 `contracts/v1/` 为基线；同时修正 Server iOS 推送格式、支持 FCM OAuth 令牌文件轮换、增加按账号/设备通知偏好与投递过滤，并新增 iOS CI / TestFlight 手动发布工作流。本节严格区分**代码完成 / 模拟器通过 / 真机通过 / TestFlight 通过**；未执行项与账号阻塞不记为通过。

### 8.1 状态总览

| 状态 | 内容 |
|---|---|
| 代码完成 | 独立 Xcode 工程/共享 Scheme/Debug+Release/单元与 UI 测试 Target；Keychain 会话与按来源隔离凭据、无重定向 HTTP/TLS 探测与逐地址证书 PIN、SSE 解析、历史归并/流式 reducer/用量、手填直连、账号登录注册与设备/认领节点、Bonjour 发现（5s 宽限、冲突、切网、8s 提示）、中继票据单飞续期、聊天输入/计划/审批/提问/计划审核/上下文压缩/语音回填/文件附件、任务详情、12 个设置页、图片/PDF/音视频会计/文本/Markdown/源码切换/HTML/SVG 无脚本预览、受限 DOCX/XLSX/PPTX 解析、应用中心与单非持久 WKWebView + Tasks/Library/Knowledge 桥、Firebase Messaging 接入与 `none` 降级、三类通知开关与点击路由；Server iOS `aps.alert` 本地化字段、FCM token 文件每次发送重读、`GET/PUT /v1/devices/{id}/notifications` 存储隔离与投递过滤；CI 新增 macOS iOS job，手动 `publish-ios.yml` |
| 模拟器通过 | `xcodebuild build` Debug 与 Release（`generic/platform=iOS Simulator`、`CODE_SIGNING_ALLOWED=NO`，Swift Package Firebase 13.3.0 解析并锁定）；`xcodebuild test`：35 个单元测试通过、0 失败；1 个 UI 启动冒烟通过 |
| 本地离线服务端验证 | `cargo test --locked -p xgrass-server --lib`：66 passed / 0 failed / 7 ignored；`cargo test --locked -p xgrass-server --test api contract_fixtures_match_server_wire_shapes`：1 passed；`cargo test --locked -p xgrass-server --test api`：2 passed / 8 ignored |
| 真机通过 | **未执行（阻塞）**：无 Apple Developer 账号/设备签名、无真机 Xcode 连接、无 APNs/Firebase 真机凭据、无隔离局域网 CA 双节点环境 |
| TestFlight 通过 | **未执行（阻塞）**：工作流仅代码完成，未在受保护 Environment 运行、未上传构建、未邀请内部测试者、未验证生产 APNs |
| GitHub CI 实际运行 | **未执行**：本机未运行 GitHub Actions；`ci.yml` 的 `ios` job 为新工作流代码，仅本地等价命令已执行 |

### 8.2 本地已执行结果

| 命令/检查 | 结果与证据 |
|---|---|
| `xcodebuild -resolvePackageDependencies -project ios/XgrassChat.xcodeproj -scheme XgrassChat` | 解析 Firebase iOS SDK 13.3.0 及传递依赖；`Package.resolved` 已入库锁定 |
| `xcodebuild build ... -configuration Debug -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO` | `** BUILD SUCCEEDED **` |
| `xcodebuild build ... -configuration Release -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO` | `** BUILD SUCCEEDED **` |
| `xcodebuild test ... -only-testing:XgrassChatTests`（iPhone 17 Pro 模拟器 iOS 26.5） | 35 tests / 0 failures：SSE `contracts/v1/sse.json` 分块/UTF-8 跨块/CRLF/多行、历史归并/翻页稳定 ID/重放、流式 delta/工具/审批/完成、live-snapshot 校准、乐观用户事件去重、压缩与提醒、用量累计/回退/格式化、每轮单一复制栏、12 组配色令牌、布局纯函数、Relay origin 严格校验、Server/Node 基础 URL 规则、`meta.json` 校验、LAN 绑定 Key 复用规则、内存存储账号隔离、通知偏好契约、应用键/URL 穿越/Cookie/启动票据/原生桥校验、预览分类与限额、HTML/SVG 清理与 CSP、受限 ZIP/DOCX/XLSX/PPTX 解析、不安全 XML/ZIP 拒绝 |
| `xcodebuild test ... -only-testing:XgrassChatUITests` | 1 test / 0 failures：冷启动连接页可见且不崩溃 |
| `cargo test --locked -p xgrass-server --lib` | 66 passed / 0 failed / 7 ignored（含新增 iOS `aps.alert` 断言、FCM token 文件轮换发送测试、通知偏好默认/过滤严格体测试） |
| `cargo test --locked -p xgrass-server --test api` | 2 passed / 8 ignored（contract fixture 测试覆盖 `devices_notifications_request.json` / `devices_notifications_response.json`） |
| MySQL ignored 用例（含扩展的 `mysql_devices_upsert_rotation_isolation_notify_and_cleanup` 偏好隔离断言） | **未执行（环境阻塞）**：本机无 MySQL 8.4 / Docker daemon；不得视为通过 |
| `publish-ios.yml` 实际归档上传 | **未执行（阻塞）**：无证书/描述文件/App Store Connect API Key/Firebase 配置；仅在本地做了静态检查 |

### 8.3 里程碑与验收边界

- **里程碑 A（代码完成，真机未验）**：手填直连与聊天主链路、审批/提问/计划审核、任务/报告/用量卡在模拟器通过单元与启动测试；**未连接真实节点**完成发送、工具审批、停止、断网恢复的真实端到端测试，列为阻塞。
- **里程碑 B（代码完成，真机未验）**：三种连接方式、12 个设置页、任务详情、预览、应用中心与内置桥均已实现并通过单元/构建；**未**在真实双节点、隔离局域网 CA、真实中继、真实设备上逐屏对照 Android/验证切网、Cookie 隔离、Terminal 键盘/Browser 触控、媒体拖动与低内存，列为阻塞。
- **里程碑 C（流程代码完成，TestFlight 未验）**：`ci.yml` 的 iOS job 与 `publish-ios.yml` 已按“锁定依赖、无签名模拟器构建、单元与关键 UI 测试、受保护环境手动归档上传、校验生产 entitlement/隐私清单/Firebase、保留 dSYM、清理临时签名材料”编写；**未**在 GitHub 执行、未上传 App Store Connect、未通过 TestFlight 内部测试者安装，列为阻塞。

### 8.4 iOS 阻塞项（需账号持有人/真机/外部环境）

- Apple Developer Program、显式 App ID `com.xgrass.chat.ios`、开发/分发证书、描述文件、APNs 认证密钥与 App Store Connect 内部测试组未提供；因此真机签名、APNs 与 TestFlight 全流程未验证。
- 真实 Firebase iOS 应用与 `GoogleService-Info.plist` 未提供（仅接入 SDK、代码与 CI 注入路径）；当前本地/模拟器无 Firebase 配置时按设计注册 `push_provider=none`，三类真实通知（回复完成、提醒到期、等待审批）的真机推送、锁屏/冷启动/令牌轮换/换账号/撤销认领均**未验证**。
- 真实局域网 Bonjour + 私有 CA 证书 + 双节点 Land/中继环境未搭建；Bonjour 本地网络授权拒绝/切网、真机证书确认弹窗、WS 票据过期/撤销、断网重连恢复与 WSS Cookie 流程仅由单元/策略测试覆盖，**未做真机端到端**。
- 真机上的语音识别/麦克风权限拒绝、动态字体极端字号、横屏输入、应用内 WKWebView Terminal 键盘与 Browser 触控、Office 文件低内存表现**未做人工验证**。
- 未收集或打印任何真实账号密码、节点 Key、会话票据、Cookie 或能力 URL；测试数据全部为虚构值。

### 8.5 隔离环境与发布顺序（待执行）

1. 先在隔离环境运行 `cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2`（含通知偏好与设备隔离），确认 Server 推送兼容变更；部署支持新 iOS 推送格式与令牌文件轮换的 Server。
2. 在 GitHub 手动运行 CI，确认 macOS runner 的 Xcode 版本、模拟器设备名与 Firebase SPM 解析通过。
3. 账号持有人配置受保护 Environment `ios-release` 的 Secrets，手动运行 `Publish iOS to TestFlight`，等待 Apple 处理并加入内部测试组。
4. 用非开发安装的 TestFlight 包完成登录、LAN/中继聊天、审批、任务、附件、Apps 与三类生产推送闭环（按 8.4 逐项记录）；失败则停止分发该构建，保留可用旧构建并递增构建号重发。
