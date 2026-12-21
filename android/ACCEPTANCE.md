# Android 客户端验收与交接记录

日期：2026-12-21。验收基于本仓库当前工作树；未推送、未部署、未使用生产凭据。

## 构建与自动化测试

环境：

- Windows 11，JDK：Android Studio 自带 JBR（`JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`）
- Android SDK 已配置（`compileSdk 37`、`minSdk 26`、`targetSdk 35`）
- Gradle 9.6.0 Wrapper、AGP 9.5.1、Kotlin 2.2.10、Compose BOM 2025.10.00

| 命令 | 结果 |
|---|---|
| `cargo test -p xgrass-relay-protocol` | 通过：9 passed / 0 failed |
| `cargo check --workspace --all-targets` | 通过（既有非阻断 warning） |
| `cargo test --locked -p xgrass-server --lib` | 通过：11 passed / 7 ignored（MySQL 8.4 用例未运行） |
| `cargo test --locked -p xgrass-server --test api`（默认） | 离线用例与 contract fixtures 通过；MySQL ignored 未运行 |
| `cargo test --locked -p xgrass-host`（默认） | 29 passed / 0 failed / 2 ignored（MySQL sync）；含 `relay_tunnel` / contract / app_proxy / http |
| `pnpm --dir ui test` | 通过：276 tests，0 failed |
| `pnpm --dir ui build` | 通过 |
| `pnpm --dir admin lint` / `build` / `test` | 通过（lint 仅既有 warning；含新增 relay 管理页面与纯逻辑交互测试） |
| `node --test scripts/prepare-sidecar.test.mjs` | 通过：3 passed（无 FRP 下载/打包、Compose/Caddy 校验） |
| `cd android && .\gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` | 通过：53 个单元测试，0 failed；lint `0 errors, 47 warnings, 7 hints`；Debug APK 已生成 |
| `cargo fmt --all -- --check` | 仓库既有未格式化文件仍可能失败；本次新增/修改 Rust 文件另行校验并记录 |
| 真实 MySQL 8.4 ignored / Docker build/compose/caddy/smoke / 双节点端到端与负载 | **未执行（环境阻塞）**：无 Docker daemon、无本机 MySQL 3306；不得声称通过 |
| 真机/模拟器上的 NSD 发现、LAN 私有 CA、原生中继、真实 FCM、媒体编码 | **未执行（环境不具备）** |

## 本轮 Android 变更核对

- `Models.kt`：`ClaimedKey` 改为 `relay_status` / `relay_endpoint` / `relay_policy_epoch`；新增 `RelaySessionCreated`/`RelaySessionRenewed`；移除旧 FRP 字段读取（`frp_endpoint`/`frp_status` 不再作为候选）。
- `ServerApi.kt`：解析中继授权状态与地址，新增 `createRelaySession`/`renewRelaySession`/`endRelaySession`（仅交互登录 Bearer 会话，不落盘票据）。
- `RelayAccess.kt`：短期票据内存单飞创建/续期/释放；401/403/409 清空后重建；`disconnect()` 尽力结束逻辑会话，不阻塞断开。
- `HarnessApi.kt`：对 `/api/*`（排除 `/api/node*`）与附件/SSE 请求附带 `X-Xgrass-Relay-Access`；不得发往非受信任 Origin 或附带在 LAN 连接。
- `ConnectionController.kt`：账号节点仅接受严格 `https://<label>.nodes.example.com` 单标签 Origin，LAN 优先、原生中继回退；切换/断开释放旧 `RelayAccess`。
- `ConnectionScreen.kt`：界面文案/状态改为中继；本机/账号连接行为保留。

## 未验项与阻塞

- 本机未配置 Google/Firebase 私有配置，真实 FCM 送达与 GMS 设备未验证。
- 未搭建真实局域网 Wi-Fi mDNS 与隔离证书环境；JVM 测试仅覆盖严格 Origin 校验、契约解析与本地逻辑。
- 真实跨网络 Android → 原生中继 → Host 的聊天/SSE/附件/Apps 与撤销断流需在具备两台节点与隔离 CA 的环境按 `docs/release-acceptance.md` 第 5 节执行；当前客户端已实现 Access 票据链路但未做真机端到端验收。
- 未收集/打印任何真实账号密码、节点 key、会话票据或 Cookie；测试样例全部为虚构值。
