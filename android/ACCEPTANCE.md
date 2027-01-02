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
- `HarnessApi.kt`：在保留节点 base 路径前缀（`/n/<label>`）的前提下对 `/n/<label>/api/*`（排除 `/api/node*`）与附件/SSE 请求附带 `X-Xgrass-Relay-Access`；不得发往非受信任 base 或附带在 LAN 连接。
- `ConnectionController.kt`：账号节点仅接受严格 `https://<RELAY_NODE_HOST>/n/<label>` 路径式 base（精确共享主机、单标签路径、无 query/fragment/userinfo），LAN 优先、原生中继回退；切换/断开释放旧 `RelayAccess`。
- `ConnectionScreen.kt`：界面文案/状态改为中继；本机/账号连接行为保留。

## 2026-12-21 Apps WebView 与内置应用移动适配

交付范围（A–F）：

- **A Host**：`apps_proxy.rs` 对直连且签发时无 `Origin` 的票据记录由单一合法 Host authority + `state.tls` + 实际监听端口推导的规范化节点 origin 候选；`router.rs` 的 `apps_open` 与 SSE `event_payload` 共用同一提取逻辑；交换仅在直连签发与交换规范化节点 origin 一致且 `parent_origin` 精确匹配时接受候选，中继/已绑定/未绑定旧路径语义不变；`tests/app_proxy.rs` 新增真实无 Origin open/exchange（非默认 Host）、错误 host/端口/协议、非法/重复头、绑定票据改用节点 origin、失败后重放、关闭撤销与候选不进入全局允许列表等用例；`lib.rs` 单测覆盖 Host 规范化、IPv6、默认端口、缺失/非法/中继区分与 HTTP/2 authority。
- **B Android 数据/传输**：新增 `AppsModels.kt`、`AppsRepository.kt`（DTO、URL 策略、Cookie 校验、直连/中继请求头与专用交换请求）；`HarnessApi.kt` 仅对同源 `/api/` 附 Bearer，`relayTicketFor` 取票失败抛错不静默降级，交换专用客户端无 Bearer/中继头/CookieJar/重定向/重试/日志；新增 `AppsModelsTest`、`AppsRepositoryTest` 覆盖虚构数据、IPv6、默认端口、路径绕出、缺票、fragment 保真、错误脱敏、中继票据创建/续期/失败/取消、无 3xx 跟随与无二次提交。
- **C Android UI/生命周期**：新增 `AppViewHost` 抽象、`AppsController.kt`（列表/打开/展示/失败/关闭状态，`(generation, openId)` 隔离，串行化打开/关闭，原 session 限时 `apps_close`，Cookie/站点数据等待清理，Worker 事件暂存，节点切换本地清理不跨 session close）、`AndroidAppViewHost.kt`、`AppsScreens.kt`、`TasksNativeBridge.kt`；`MainActivity.kt`/`ChatScreen.kt` 接入网格入口、层级（预览 → 任务详情 → 应用 → Launchpad → 聊天）、返回、通知、生命周期、旋转重开与 Tasks 活动同步；`AppContainer.kt` 单次订阅 Worker 事件并接入 reset。新增 `AppsControllerTest` 覆盖 A→B 快切、同 key 连点、刷新、交换中返回、旧 Cookie 写入晚到、清理期间新开、旧 close 超时、断开/换 Key、迟到列表响应、Worker 直连/中继/去重/后台暂存/关闭清空。
- **D Tasks 桥**：Android 使用 AndroidX WebKit `WebViewCompat.addWebMessageListener`（仅内置 `release:tasks`，加载前注册、严格 origin/主框架/文档路径/活动/代次校验、不可用提示）；Tasks `lib.js`/`app.js` 支持 Android 顶层 `xgrassTasksNative` ready/active/preview 与桌面/Web iframe 精确父 origin 握手、缓冲与去重；`lib.test.mjs` 新增对应协议与错误来源/字段测试。
- **E 内置应用**：Library 单列列表/详情与可见返回、滚动/筛选/选中保留、删除当前条目与空列表、工作区相对路径校验、响应式工具栏；Tasks 看板横滑/纵滑、脑图单指平移/双指缩放/范围限制/取消/不误触详情、44px 触控区；Terminal `fitAddon.fit()` + `visualViewport` resize/scroll 合并、隐藏/零尺寸跳过、销毁移除监听、移动触控标签；Browser canvas 轻点/单指滚动阈值、不提前发送 mousePressed、`mapCanvasDelta` 与 CDP wheel 合并、pointercancel 与桌面鼠标/滚轮保留。四份 `index.html` 原标签加 `viewport-fit=cover`，CSS 增加 `dvh` 回退、安全区、局部滚动与移动触控尺寸。
- **F 文档**：更新 `built-in-skills/app-development/SKILL.md` §6 `Mobile / WebView`、根 `README.md`、`android/README.md`、本文件与 Android 关于页（`android/.../ui/SettingsScreen.kt`）。

本轮实际命令与结果：

| 命令 | 结果 |
|---|---|
| `cargo test -p xgrass-host --test app_proxy` | 通过：2 passed / 0 failed（含直连无 Origin、错误 Host/端口/协议、非法头、绑定票据、失败重放、关闭撤销、SSE `app-open` 独立票据交换） |
| `cargo test -p xgrass-host --lib` | 通过：23 passed / 0 failed（含 RPC/SSE 共用 `ticket_origin_bindings`、直连候选与中继交叉拒绝） |
| `npm run test:builtin-apps` | 通过：33 passed / 0 failed（Browser/Library/Tasks 的 `lib.test.mjs`；不含 Terminal、DOM、WebView） |
| `cd android && .\gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` | 通过：88 个单元测试，0 failed；lint `0 errors, 49 warnings, 7 hints`；Debug APK 已生成 |

未执行 / 未验证项（不得以 JVM、MockWebServer、静态断言或编译通过替代端到端结论）：

- **无 Android 真机/模拟器（`adb` 不在 PATH）**：未记录 Android API、System WebView 版本；未执行 C0 的真实系统信任 HTTPS → 交换 → Cookie 写入 → 首页/静态资源 → `/host/settings` → Terminal WSS 收发链路，也未验证 `Partitioned`/`Secure`/`SameSite=None` Cookie、WSS 是否携带 Cookie、`removeAllCookies` 回调时机、IME、旋转、后台恢复与 WebView 真正销毁。
- **LAN 私有 CA 证书限制**：未在设备上验证仅由会话 `trustedCertPem` 信任的私有 CA 被 WebView 拒绝并显示限制；实现已默认取消 SSL 错误且不调用 `proceed()`，保留为已知限制，需要系统受信证书方案后再验收。
- **隔离原生中继**：未搭建 Server 总开关/试点/授权/认领的隔离中继环境，未验证中继下 Apps open/exchange/WSS 与跨票据续期点的持续使用、撤销/重开以及远程访问会话失效与应用 Cookie 失效的区分。
- **内置应用端到端**：未在 320/360/390/640 CSS px、横屏和桌面宽度实机逐项验证四应用核心操作、Tasks 详情再打开文件预览并逐层返回、Library 删除确认取消、Browser 地址输入/返回/截图、Terminal 中文输入/回车/输出滚动/断线提示；现有 JS 测试只覆盖 Browser/Library/Tasks 的纯逻辑，不覆盖 Terminal、DOM 或 WebView。
- **Worker 真事件、FCM、MySQL/Docker、媒体编码、设备端 `connectedDebugAndroidTest`**：未执行（无设备/无环境）。
- 未收集或打印任何真实账号密码、节点 key、会话票据、Cookie 或能力 fragment；测试数据全部为虚构值。

## 未验项与阻塞

- 本机未配置 Google/Firebase 私有配置，真实 FCM 送达与 GMS 设备未验证。
- 未搭建真实局域网 Wi-Fi mDNS 与隔离证书环境；JVM 测试仅覆盖严格 Origin 校验、契约解析与本地逻辑。
- 真实跨网络 Android → 原生中继 → Host 的聊天/SSE/附件/Apps 与撤销断流需在具备两台节点与隔离 CA 的环境按 `docs/release-acceptance.md` 第 5 节执行；当前客户端已实现 Access 票据链路但未做真机端到端验收。
- 未收集/打印任何真实账号密码、节点 key、会话票据或 Cookie；测试样例全部为虚构值。

## 2026-12-22 Android 局域网发现修复

工作树实现：统一 NSD 启动入口、按 `Network` 身份识别切网、解析队列 4s 超时 + 1 次 500ms 重试、服务类型兼容前导点、Debug `XgrassLan` 分阶段日志、模拟器本机探测结果经 `mergeLanDiscoveryRows` 保留、连接页 8s 后按证据提示且不停止监听。未改 Host 发布端（本机无正在运行的 `xgrass-harness`，未证实 mDNS 地址错误）。

### 构建

环境：Windows，`JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`。

| 命令 | 结果 |
|---|---|
| `cd android && .\gradlew.bat :app:testDebugUnitTest :app:assembleDebug :app:lintDebug` | 通过：149 个单元测试，0 failed；lint `0 errors, 53 warnings, 8 hints`；Debug APK `app/build/outputs/apk/debug/app-debug.apk` |
| 局域网发现纯逻辑 | `LanDiscoveryCoreTest` 14 passed（启动门闩、切网身份、解析超时/去重/丢失/会话作废、8s 提示、模拟器行合并）；`LanDiscoveryTypeTest` 含前导点；`EmulatorHostProbeTest` 含映射/服务/响应分类；`LanRegistryTest` 含 5s 宽限与冲突 |

### 设备与场景

adb 可见：真机 `R87HPB6PEUHIMJDU`（Redmi 22041211AC，Android 14 / API 34）；模拟器 `emulator-5554`（sdk_gphone64_x86_64）。两台均已安装 `com.xgrass.chat`。本机 **无** `xgrass-harness` 进程，模拟器 **无** `adb reverse` 映射。

| 场景 | 结果 |
|---|---|
| JVM：类型匹配、解析队列、切网、空状态、模拟器探测分类 | 通过 |
| 真机：同一局域网发现并连接已发布的 LAN+TLS 节点（冷启动/刷新/退后台） | **未验证**：节点未在本机发布 |
| 真机：拒权、断网恢复、Wi-Fi A→B、迟到节点、关闭节点宽限 | **未验证** |
| 模拟器：无映射 / 有效映射 / 桌面重启后重新映射 / NSD 与本机探测顺序 | **未验证**：无 Harness、无 reverse |
| Debug `XgrassLan` 首个失败阶段对照 | **未采集**（未安装本轮 APK 到前台扫描） |
| Host mDNS 实际通告地址 | **未验证**；仍依赖 `enable_addr_auto`，通配绑定时传入 `127.0.0.1` |

### 最小复测步骤

1. 桌面端以 LAN + TLS 启动节点，确认日志无 `mDNS publication skipped`。
2. 安装本轮 Debug APK。真机与节点同一 Wi-Fi，授予「附近设备」，打开「其他连接方式 → 局域网」；`adb -s <真机> logcat -s XgrassLan` 应出现 `discovery_started`，随后 `resolve_accepted` 且列表可连接。
3. 连续刷新、退后台再返回、切换 Wi-Fi 后旧节点不得复活。
4. 关闭节点后约 5s 宽限，页面不得永久显示「正在扫描」；无节点时 8s 后应说明未收到广播或解析失败。
5. 模拟器：`npm run android:reverse` 后刷新应出现「本机 Harness（模拟器）」；去掉映射后提示运行 reverse。Release 包不得走明文本机探测。

## 2026-12-24 Android UI 对齐交接实现记录

范围：仅修改 `android/app/src/main/java/com/xgrass/chat/` UI 与必要根界面接线、`android/app/src/test/` 及 `android/` 文档；未改 Web、Rust、协议、数据库、节点配置、控制器/SSE 归并、网络、通知服务或 WebView 桥接。

实现：
- **A 基础**：`ui/Theme.kt` 由纯 Kotlin 解析 Web 12 组明暗色板；`ui/UiMetrics.kt` 冻结间距/圆角/字号/公共几何与纯函数；`ui/components/UiPrimitives.kt` 新增玻璃感表面、48dp 触区圆键/圆键按钮、分组卡、设置图标盘、状态标签、提示横幅与统一圆角 28 的 `XDialogShell`；原有 `XButton/XTextField/XSwitch/SettingsRow/ChoiceChips/ConfirmDialog/XDialog/AlertDialog` 调用切换到公共样式与矢量图标。
- **B 顶栏/抽屉**：`ChatChrome.kt` 实现 56dp 顶栏、44dp 菜单键、标题胶囊（Xgrass 标识/名称、节点名与真实状态点、点击原连接面板）；`ChatDrawer` 只展示真实当前节点/账号入口与既有连接面板入口，底栏为弹性节点胶囊 + 应用 + 最右设置（48dp 触区、44dp 视觉、8dp 视觉间隔）；`MainActivity` 根状态维护 `drawerOpen`，纳入 `focused`/覆盖层/应用可见/Tasks 活动判断，并在断开、节点 generation 切换、通知跳转时关闭；返回/遮罩先关抽屉。
- **C 时间线/轮末**：`domain/TurnActions.kt` 纯函数推导轮末唯一目标（`deriveTurnFooters`）与真实脚注；`ChatTimeline.kt` 实现居中阅读列（正文 ≤720dp、手机左右 16dp）、82% 气泡、20 圆角、行类型间距、过程行 24/8/32 几何、过程详情 280dp 内滚动、轮末操作挂载；`ReplyActions.kt` 实现复制（1.4s 对勾）、`ACTION_SEND` 分享、只读可选全文面板与右侧脚注；脚注与过程共享展开状态。`ChatScreen` 改为仅在用户位于底部时跟随流式，上翻不被拉回。
- **D 输入区**：`ChatComposer.kt` 独立组件，居中最大宽 696、左右 12、常态 28/聚焦页脚 20 圆角、内部 6；单排 56 附件托盘；15sp/1.45 输入与按可用高度 40% 推导 2–6 行；停止/语音/发送按原条件复用；计划/压缩页脚胶囊与忙态提示；上下文 15dp 环形指示 + 真实百分比。
- **E 内容框**：`Components.kt`/`MarkdownPreviewPlugin.kt` 主题化 Markwon 链接/代码/引用/表格/列表与代码块标题栏和背景，保留 Markwon 原插件链、`fenceKey`/`peekFenceLiteral`/展开状态；工具/清单/提醒/任务/报告/计划/文件/审批/提问/计划审核卡片统一切换圆角 14/20、hairline 边框、矢量图标与防重复提交；附件托盘与换行在 48dp 触区下保留省略/大小/删除/预览。
- **F 设置/连接**：`SettingsScreen.kt` 设置目录改为分组卡（顺序与权限条件不变）、外观页分组与真实气泡预览、字号步进矢量键、后台提醒分组、关于页分组；`ConnectionScreen.kt`/`AuthScreen.kt` 关闭/新增/显示隐藏密码/更多/信息/返回/勾选/链接箭头换为矢量图标，退出/证书信任/忘记设备/删除手填统一 `ConfirmDialog` 或 `XDialogShell`；`XDialogShell` 键盘避让、正文滚动、动作换行。
- **G 其余页面**：`AppsScreens.kt`/`TaskDetailScreen.kt`/`PreviewScreen.kt`/`PreviewOffice.kt` 刷新/更多图标、卡片/按钮/状态标签与圆角边框统一，任务详情复用卡片/气泡/过程组件，预览的图片缩放、PDF 页码/缩放、跳页弹窗改矢量与统一弹窗，代码高亮改用主题语义色；保留原沉浸视口与交互/安全路径。

验证（本机 Windows，JDK Android Studio JBR 25，Gradle Wrapper 9.6.0，AGP 9.5.1）：
- 改前基线：`./gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` 通过（既有测试，0 失败）。
- 改后最终：`./gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` 通过；JVM 单元测试 202 个 0 失败（新增 `ThemePaletteTest`、`TurnActionsTest`、`UiMetricsTest` 与 `MarkdownPreviewPluginTest` 扩展）；lint `0 errors, 66 warnings, 8 hints`；Debug APK：`android/app/build/outputs/apk/debug/app-debug.apk`（约 34.8 MB）。
- 未执行（环境阻塞）：本机 `adb` 不在 PATH、无可用模拟器/真机/节点服务，未重新留存设备改前后截图，未做 320/360/412/800 宽度、明暗、六色板真机像素量测、系统字号/缩放、手势/三键导航、键盘升降、旋转、断网重连、通知跳转、真实点击复制/系统分享/选择文字与 TalkBack 实测；这些项需在具备设备的环境按计划第 11 节补测，不以 JVM/lint/编译替代真机验收。
- 明确未实现/差异：未引入 JetBrains Mono 字体资源（工程无字体文件/授权来源，代码沿用系统等宽并关闭连字），未引入背景模糊（按计划优先稳定 Compose 实色+细描边+轻投影实现）；代码块/表格在原生 Markwon TextView 中以 Span/主题绘制近似，未做独立 Compose 代码卡分块渲染；其余应用/任务/预览页面仅做组件与样式收口，未新增任何计划外业务能力。

## 2026-12-27 原生 Android 回归与界面优化

按《原生 Android 回归与界面优化》计划恢复 `android/` 为 Android 主线，暂停 `mobile/` RN（保留源码、测试、历史产物与 `mobile-v*` 标签，根 `package.json` 移除 `mobile:*`，保留 `android:reverse`），CI 与 `publish-android.yml` 改为在 `android/` 运行 Gradle，原生发布到 `android-v<versionName>` 并拒绝覆盖已存在 tag。未触发任何发布。

实现摘要：
- **聊天输入 / C1–C2**：聊天输入面板参考 RN 重排为整行编辑区 + 下方固定工具栏且仅在有附件时显示单行横滑附件行；删除底部上下文指示行；点发送受理即清焦并请求收起键盘，拒绝/空白/重复提交不改焦点与内容；多行编辑与回车只换行。
- **输入框 / D1–D2**：`XTextField` 单行默认 Done（无业务回调时清焦收起）、多行固定换行且不触发保存，支持显式聚焦请求与 BringIntoView；`KeyboardBackPolicy` 让首次系统/手势返回先收键盘，弹窗同理。登录/注册校验通过后清焦收起（失败定位首个无效字段并保持可编辑）、Debug Server、手填直连、局域网 Key“前往”、鉴权新增 Key 与认领 Key 完成只收起、模型供应商与动态模型（增删保持顺序）、工作目录、设置/能力配置、技能创建、MCP 按传输方式单行切换（多行参数/环境变量/请求头保留换行）、应用搜索（Search 收起保留查询）、PDF 跳页（自动聚焦一次、共用 1..shownPages 校验，合法关闭并跳转一次，非法保留输入）与提问单行切换/计划审核多行反馈逐字段接入。聊天空白处点按收键盘并保留草稿。
- **历史与滚动 / B1–B2**：历史消息优先用服务端 id/seq、缺失时用分页边界+角色+页内序号生成稳定键，重复页不重复插入，游标停滞停止翻页；首屏后静默预取一页、距顶部不足两视口按 beforeSeq 继续预取，慢网/触边失败保留游标可重试；`LazyColumn` 保持稳定 key/contentType 与 `LazyLayoutCacheWindow` 前后各一屏缓存，Compose 键锚定历史前插；向上拖动暂停跟随、离底约 140dp 显示悬浮回底键，点按对齐末条末尾，距底约 4dp 恢复跟随；移除旧 lastKey 循环，流式更新按帧合并。Markdownowner 改为后台解析 + 字节上限 LRU 渲染缓存，切节点/退出清理；聊天代码块流式只重算尾部并复用缓存。
- **卡片与代码块 / B3**：任务/报告/计划/交付文件/提醒/工作区变更/工作摘要/应用消息按 Tauri 风格对齐文件卡行、图标、状态与操作；代码块新增语言、换行切换、预览、复制（约 1 秒反馈）、折叠/展开，默认折叠读取现有设置、四行截断第三行起渐隐，复制与预览使用完整源码；折叠/换行选择按消息块稳定键保存。
- **轮末与用量 / B4**：轮末左侧只保留复制回复与反馈，右侧为数据库图标 + 本轮精简 Token 数并打开用量弹窗（供应商/模型、缓存命中率、未缓存输入、缓存读取、输出、计费输入、总 Token、总耗时、首 Token 时间、解码耗时、生成速率）；历史 `usage`、实时 `context` 与兜底 `done` 用 `TurnMetrics` 按轮归并，避免重复计数。
- **任务详情 / B5**：从任务卡/报告提示先显示摘要并请求 `view=outline`，无提示才并行 `view=meta` 且迟到/失败元数据不覆盖大纲；过程行展开且缺正文时按 `processSeqs` 请求 `view=turn&seq=`，合并同一请求、当前版本内复用、失败仅影响该行并可重试；未再默认全量拉取工具正文，切换/关闭取消旧请求并忽略迟到结果。

实际构建与测试（Windows，`JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`，OpenJDK 25.0.4）：
- `cd android && ./gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug :app:assembleRelease :app:compileDebugAndroidTestKotlin`：**通过**（BUILD SUCCESSFUL）；JVM 单元测试 **266 个，0 失败 / 0 error / 0 skipped**（39 个测试类）；lint **0 errors, 67 warnings, 8 hints**；Debug APK `android/app/build/outputs/apk/debug/app-debug.apk`（35,306,965 bytes）；Release APK `android/app/build/outputs/apk/release/app-release.apk`（25,317,175 bytes）。`aapt2 dump badging`：`package: name='com.xgrass.chat' versionCode='1' versionName='0.1.0'`，minSdk 26 / targetSdk 35 / compileSdk 37。未设置 `ANDROID_KEYSTORE_FILE`，Release 为 debug keystore 测试签名。已增加 Compose UI 测试依赖与 `KeyboardRulesUiTest`（单行 Done 业务回调一次、无回调清焦、多行不提交、Next 切到下一字段），但未连接设备运行 `connectedDebugAndroidTest`。
- 新增自动化覆盖：`TurnMetricsTest`（计费/总量/缓存命中/格式化/context 累计与首页 TTFT/解码累计/done 兜底不重复计数）、`ChatDomainRegressionTest`（跨页稳定 ID、重复页、游标停滞、历史 usage 归并、多次 context 后 done、outline processSeqs）、`TaskRepositoryTest`（outline/meta/turn 路径与返回解析）、`TaskPreviewLoadingTest`、`MarkdownRenderCacheTest`（LRU 上限/清理、围栏拆分、块选择状态）、`UiMetricsTest` 冻结 `composerPanelRadius = 24`。

未执行 / 未验证项（不得以构建或 JVM 测试代替）：
- **改前基线未采集**：本机无 Android 真机/模拟器（`adb` 不可用），未能在同一设备记录改前原生聊天、抽屉、队列、审批、任务列表/详情、输入框、登录与设置页截图及滚动基线；也未完成改后 320dp/常规/横屏/浅深色/大字号/中文字号、软键盘与实体键盘、中文候选选词、手势返回、首次返回只收键盘、未保存保护、通知跳转、审批替换恢复、语音取消等设备端逐项走查。
- **性能实测未执行**：未用 Perfetto/dumpsys gfxinfo 对 100 轮固定长对话测冷启动、快速往返、边生成边读历史、跨页回底帧耗时 P95/卡顿率/内存峰值；无三屏缓存命中与锚点漂移实测数据。
- **界面像素级对照未完成**：未在设备上逐类对照 Tauri 卡片/代码块与 RN 输入面板截图；超长单条消息仍未拆成外层 Lazy 行，代码块工具条未实现滚动吸顶；审批/提问/计划审核卡片仅保留原语义并统一输入行为，未做完整桌面样式还原；系统键盘实际可见性、中文候选选词、实体 Enter、手势返回优先级不以模拟 IME 事件代替，需在设备上补测。
- 未触发 GitHub Actions 手动 CI 或 Android 发布工作流；工作流 YAML 仅静态修改，未在 runner 验证。
## 2027-01-02 Android 实时看屏与语音代填：P1 契约/后端拆分与 P2 Live 门禁基础

范围：本轮实现计划 P1 的桥接契约、三后端拆分与 Live 授权/会话基础，以及 P2 的 Rust Live 工具门禁和 Kotlin 表单策略；未实现 P0 真机探针、Shizuku/无线 ADB 真机辅助端、P3 连续帧源/前台服务、P4 OpenAI Realtime 传输、P5 实时协助 UI、P6 真机验收与 P7 网关。

改动路径：
- 契约与文档：`contracts/android-bridge/v1/README.md`、新增 `live_projection.json`、`live_write.json`、`backend_unavailable.json`；`android/README.md`
- Kotlin CUA：`cua/ControlSession.kt`（`backend/backendEpoch/ready/owner/capabilities`，按后端刷新就绪、非当前后端事件不扰动、`NeedsBackend`、`resume` 按就绪校验）、新增 `cua/ControlBackendRegistry.kt`、新增 `cua/PrivilegedControlPlatform.kt`（类型化 `PrivilegedControlTransport`、短期 `PrivilegedNodeHandle`、Shizuku/ADB 平台，生产传输显式不可用）、`cua/ControlExecutor.kt`（显式后端/所有者/代次校验与注册表解析，绝不跨后端回退）、`cua/ControlPreview.kt`、`AppContainer.kt`（注册表、平台绑定、统一失效/暂停/锁屏/节点停止/远端撤销/Binder 死亡联动 Live 停止）
- Kotlin Live：新增 `live/LiveGrant.kt`、`live/LiveSessionController.kt`、`live/LiveFormPolicy.kt`
- Rust：`crates/xgrass-core/src/mobile_control.rs`（新投影/请求字段、旧桥兼容、能力与错误码）、`mobile_cua.rs`（发送后端/所有者/代次、能力与 `ready` 校验）、新增 `live_cua.rs`（`begin_live/invoke_live/cancel_live_turn/end_live`、独占租约、正整数任务身份、工具子集、重复 `callId`、单写并发、回合取消与晚到结果丢弃）、`cua.rs`（租约/状态字段、全局撤销与关闭清理、`live_*` 测试）、`chat.rs`（内部 Live 入口，无公开 HTTP 路由）、`lib.rs`
- 测试：`cua/ControlExecutorTest.kt`、`cua/ControlSessionTest.kt`（后端字段/就绪/非当前后端事件/恢复校验）、新增 `live/LiveSessionTest.kt`、`live/LiveFormPolicyTest.kt`

契约变化（公开 `protocol_version=1` 不变）：
- 内部 Android bridge 投影新增 `backend`（`accessibility|shizuku|wireless_adb`）、`backendEpoch`、`ready`、`owner`（`worker|live`）、`capabilities`；请求新增 `backend/backendEpoch/owner`。缺省三字段的旧消息只按旧无障碍 worker 主屏语义解析，不获得特权后端或 Live 权限；拒绝码新增 `BACKEND_UNAVAILABLE/BACKEND_MISMATCH/OWNER_MISMATCH`。
- Rust 内部 Live 入口仅返回/接收 JSON 工具数据，不经过媒体、JNI 大对象、聊天附件、SSE 或 relay；JNI 适配与 Kotlin `NativeHostBridge` 异步桥接尚未接入。

实际命令结果（Windows 11，JDK Android Studio JBR 25，Android SDK compileSdk 37 / minSdk 26，cargo 1.99.1）：
- `cargo test --locked -p xgrass-core --lib mobile_control`：通过，7 passed / 0 failed。
- `cargo test --locked -p xgrass-core --lib cua::tests`：通过，31 passed / 0 failed（含 4 个新增 `live_*` 测试）。
- `cargo test --locked -p xgrass-android --lib`：通过，5 passed / 0 failed。
- `cd android && ./gradlew.bat :app:testDebugUnitTest :app:lintDebug`：通过，JVM 单元测试 530 tests / 0 failures（73 suites），lint 0 errors；包含新增 `LiveSessionTest`、`LiveFormPolicyTest` 与扩展的 `ControlExecutorTest` 契约样本测试。
- `cargo fmt --all -- --check`：仓库既有多个文件（`chat.rs`、`cua.rs` 非本轮段落、`cua_mcp.rs` 等）未格式化，基线失败；本轮新增/重写文件已用 rustfmt 格式化。
- `cargo check --locked --workspace --all-targets`：失败于 `tauri-build` 访问/写入时 `PermissionDenied`（桌面开发进程占用/权限），未使用额外 target 目录；不视为本轮代码编译失败，xgrass-core/xgrass-android 已独立编译测试通过。

未执行 / 未验证（明确阻塞）：
- P0 四项真机探针（真实 Realtime 看图与工具调用、Shizuku/无线 ADB 独立中文输入与主屏观察、MediaProjection 单应用共享范围、浏览器表单语义）均未执行，缺少授权设备/供应商凭据；未据此冻结依赖版本。
- Shizuku/无线 ADB 的生产辅助端（UserService/本机 ADB agent）尚未实现，`AppContainer` 注入的是 `UnavailablePrivilegedTransport`，因而相关后端按要求返回 `BACKEND_UNAVAILABLE`，没有伪造 `accessibilityBound=true` 或回退无障碍。
- 三通道关闭另两种后端的真机验收、P3 前台服务/连续安全帧/背压/语音打断、P4 OpenAI Realtime 直连与表单代填、P5 实时协助界面入口/授权向导/通知/浮层、P6 三页 15 字段真机与隐私负例未执行。
- P7 `xgrass-live-gateway`、WebRTC 视频轨、网关契约、CI/发布检查与实际部署验收未实现。

## 2027-01-02 Android 实时看屏、语音指挥与三通道表单代填（P0–P7 代码落地）

本轮把计划中的 P0 可证伪规则、P1 三后端主屏通道、P2 JNI Live 门禁、P3 安全帧/前台服务、P4 Realtime 直连、P5 手机入口、P6 验收夹具与 P7 独立网关写入仓库。未连接真机或 OpenAI，因此 **V1 三通道发布门槛仍阻塞**。

改动路径：
- Kotlin Live：`live/LiveOrchestrator.kt`、`OpenAiRealtimeTransport.kt`、`GatewayTransport.kt`、`SafeFrameSource.kt`、`FrameScheduler.kt`、`LiveAssistService.kt`、`LiveCredentials.kt`、`LiveCuaClient.kt`、`AndroidRealtimePeer.kt`、`ui/LiveAssistScreen.kt`；`AppContainer.kt` 注入真实 `ShizukuPrivilegedTransport` / `AdbPrivilegedTransport` 与 Live 协调器。
- 控制后端：`cua/ShizukuPrivilegedTransport.kt`、`AdbPrivilegedTransport.kt`、`PrivilegedUiCore.kt`、`IPrivilegedControl.aidl`；`ControlExecutor.kt` 对 Live 所有者过滤提交类控件并忽略 `include_screenshot`。
- 入口：聊天 Composer「实时协助」、本机节点管理页、通知暂停/停止；Manifest 增加 `microphone|mediaProjection` 前台服务。
- Rust：嵌入节点 `live_command` JNI；新增 `crates/xgrass-live-gateway` 与 `contracts/live-gateway/v1/README.md`。
- 测试夹具：`live/LiveProofTest.kt`、`LiveOrchestratorTest.kt`、`SafeFrameSourceTest.kt`、`OpenAiRealtimeTransportTest.kt`、`cua/PrivilegedControlPlatformTest.kt`、androidTest `live_form_fixture.html`。

未执行 / 仍阻塞：
- 真实 OpenAI Realtime SDP/ICE、两幅测试图辨认与无副作用工具回合。
- 未 Root 真机上分别只开无障碍 / 只开 Shizuku / 只开本机无线 ADB 的中文输入与读回；后两项须记录 Xgrass 无障碍关闭。
- MediaProjection 单应用共享、分屏、锁屏、安全窗口与浏览器 HTTPS 长表单；夹具页未在设备打开。
- V1 性能 P50/P95、10/30 分钟耗电、六组（直连×3 + 网关×3）端到端、TURN/跨 NAT。
- 未自动发布、推送或打标签。
