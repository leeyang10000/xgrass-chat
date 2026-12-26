# Xgrass Chat Android 客户端（原生主线）

> **主入口**：本目录是恢复后的 Android 原生主线（Kotlin + Jetpack Compose，`com.xgrass.chat`）。`mobile/` 的 React Native Android/iOS 构建、测试与发布已暂停，仅保留源码、测试、历史产物与 `mobile-v*` 标签。两包（`com.xgrass.chat` 与 `top.xgrass.chat`）仍可共存，原生应用不读取或迁移 RN 数据。CI 与手动发布从 `android/` 运行 Gradle，产物发布到 `android-v<versionName>`（`xgrass-chat-android-<versionName>.apk` 与 `.sha256`），正式发版前需核对历史版本号、签名和标签，不覆盖旧版。

原生 Kotlin + Jetpack Compose（`com.xgrass.chat`），对齐 Xgrass 桌面端与 Web 端的连接、聊天、远端设置、任务详情与文件预览。Android 只是第三个远程壳：工具、浏览器、任务与文件都在节点机器上执行，不在手机运行 `xgrass-harness`、CUA、PTY 或 Apps 运行时。

## 环境与构建

- JDK：17+（本机验证使用 Android Studio 自带 JBR 25，`JAVA_HOME` 指向其安装目录）
- Android SDK：`compileSdk = 37`，`minSdk = 26`，`targetSdk = 35`；构建工具 36.0.0
- Gradle：9.6.0（仓库内 Wrapper，`android/gradlew` / `android/gradlew.bat`）
- Kotlin 2.2.10 + Compose Compiler Gradle Plugin；AGP 9.5.1
- 依赖：Compose Material3、OkHttp 4.12、Gson 2.11、AndroidX Security Crypto（Keystore + EncryptedSharedPreferences）、Markwon 4.6.2、Media3 ExoPlayer 1.4.1、PDFBox-Android 2.0.27.0、AndroidSVG 1.4

```powershell
# Windows 示例
$env:JAVA_HOME = 'C:\Program Files\Android\Android Studio\jbr'
cd android
.\gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug
# 有模拟器/真机时
.\gradlew.bat :app:connectedDebugAndroidTest
```

Debug APK：`android/app/build/outputs/apk/debug/app-debug.apk`。Release APK（生产 Server 地址，不可覆盖）：`android/app/build/outputs/apk/release/app-release.apk`。未设置 `ANDROID_KEYSTORE_FILE` 时 release 使用 debug keystore，便于本机/CI 侧载。

```powershell
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.xgrass.chat/.MainActivity
```

GitHub 手动发布：Actions → **Publish Android APK** → Run workflow。产物写入 Release `android-v<versionName>`（`xgrass-chat-android-<version>.apk` 与 `.sha256`）。已存在同 tag 时工作流拒绝覆盖，须先改 `app/build.gradle.kts` 的 `versionName`/`versionCode`。可选仓库 Secrets：`ANDROID_KEYSTORE_BASE64`（JKS/PKCS12 的 base64）、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`（缺省同 store 密码）；三者须同时配置，否则保持 debug 签名。

`local.properties` 中的 `sdk.dir` 是本机路径，不要提交到版本库。

## Server 地址与模拟器

- Release 固定 `https://chat-server.example.com`，Debug 默认 `http://127.0.0.1:3100`。
- Debug 可在「登录 Server」页面显式覆盖 Server 地址；明文 HTTP 仅允许 Debug 回环（`127.0.0.1` / `localhost` / 模拟器宿主别名 `10.0.2.2`，见 `src/debug/res/xml/network_security_config.xml`）。
- 模拟器连接本机 Server：`adb reverse tcp:3100 tcp:3100`，然后使用默认 Debug 地址；也可手填 `http://10.0.2.2:3100`。真实设备请用 HTTPS 或局域网证书受信任的节点。
- 账号登录/注册以 `client: "android"` 和 `X-Xgrass-Client: android` 获取可撤销 Bearer session，不使用浏览器 Cookie；账号凭据永不发送到节点。

### 模拟器连接本机 Harness

Android 模拟器 NAT **不转发 mDNS**，局域网 NSD 扫描看不到电脑上的 `xgrass-harness`。模拟器里的 `127.0.0.1` 是模拟器自己，不是宿主机。

Debug 模拟器会在连接页额外探测（不发送 API Key）：

1. `http://127.0.0.1:3000` — 通过 `adb reverse` 转发到桌面端实际监听端口。
2. `http://10.0.2.2:3000` — 模拟器访问宿主机回环的别名（Host 默认绑 `127.0.0.1` 即可，不必开 LAN/TLS）

命中后局域网列表出现「本机 Harness（模拟器）」。点连接后输入本机 `xg_` Key（`xgrass-harness keys copy`）。手填直连同样可用上述地址。

`npm run tauri dev` 使用 `--port 0`，重启后端口可能变化。Windows 在桌面节点和模拟器启动后，于仓库根目录执行 `npm run android:reverse`，再刷新列表。该命令只更新指定模拟器的 `tcp:3000` 映射；多个模拟器时使用 `npm run android:reverse -- -Serial emulator-5554`。节点或模拟器重启后重新执行。

也可从桌面日志 `listening on http://127.0.0.1:<端口>` 读取端口，再执行 `adb reverse tcp:3000 tcp:<端口>`，或手填 `http://10.0.2.2:<端口>`。只有独立 Harness 监听 3000 时才使用 `adb reverse tcp:3000 tcp:3000`。账号服务如需转发另执行 `adb reverse tcp:3100 tcp:3100`。Release APK 不含此探测，也不允许明文 `10.0.2.2`。

## 连接

### 独立「局域网」分组（仅 Android）

- 进入连接面板即启动 Android NSD / mDNS 持续发现 Host 广播的 `_xgrass-harness._tcp.local.`；Android NSD 只能浏览 `_xgrass-harness._tcp.`（不能带 `.local.`，系统会补 `.local`），回调里的 `._xgrass-harness._tcp.` / `_xgrass-harness._tcp.local.` 等大小写、前导点、末尾点、可选 `.local` 变体由类型归一化匹配；监听发现/解析/丢失，按设备增量更新，不清空整表。系统确认启动前界面显示「正在启动」；约 8 秒仍无在线节点时改为说明未收到广播、类型不匹配或解析失败，并继续监听。
- Android 13+ 需要「附近设备」权限（`NEARBY_WIFI_DEVICES`，声明 `usesPermissionFlags="neverForLocation"`，不用于位置）：打开连接面板先请求权限，授权后才启动 NSD；拒绝显示 `permissionDenied` 提示且不启动 NSD、不按错误 0 空转重试。点刷新时若未授权则重新请求权限，仅在已授权后重启 browse。
- 停止旧 discovery 后等待其 `onDiscoveryStopped` / `onStartDiscoveryFailed` 再开始下一轮；`FAILURE_ALREADY_ACTIVE`（3）会停掉旧会话后短延迟重试，不当作致命错误。
- 节点丢失后保留 5 秒宽限；期间重新发现会取消移除。已记住设备在 5 秒后显示「未发现 · 已记住」但不删除 Key；当前已连接节点以实际通信状态为准。
- 监听默认网络变化：切换 Wi-Fi / 断网会立即作废旧网络候选与迟到回调（generation 失效），恢复网络、返回前台或授权后自动重新发现。可恢复错误按 1/2/4/8/… 退避（上限 30 秒）；关闭面板或退后台释放 NSD 回调、重试任务与 MulticastLock。
- 扫描只接收广播线索，不发送 API Key，不自动连接或切换节点。同名设备/伪造相同 `harness_id` 的不同主机会被标记「身份异常」并禁止连接或发送密钥。
- 首次点击：先无凭据校验 TLS（不跳过证书与主机名校验，支持用户逐 origin 信任私有 CA 证书），再输入掩码 `xg_` API Key；仅当 `/api/meta` 鉴权、`protocol_version == 1` 且 `harness_id` 匹配后才切换连接。失败或取消保留原连接；取消清空输入；目标消失时暂停提交，不把输入转交其他设备。
- 默认勾选「记住此设备」：绑定保存 `harness_id + HTTPS host + port + 证书信任`，Key 经 Android Keystore 加密保存；再次点击同一可信目标直接验证并连接。主机、端口或信任关系变化时必须重新确认并输入 Key，禁止自动把旧 Key 发往新目标。未勾选只用于当前连接。
- 401：仅清除该绑定的失效 Key，行标记「需重新输入」并弹出空白重填框；若当前连接因此失效则停止旧流并回到连接面板。403 显示权限不足并允许更换。超时/离线/证书/身份/协议失败不清除原凭据，不静默尝试其他来源。
- 更多菜单：更换 API Key（验证成功前保留原有效记录）、忘记此设备（确认后仅删除本机 LAN 绑定与密钥；若正在使用则断开；不撤销节点 Key，不影响手填与 Server 记录）。

### 手填直连与 Server 已认领节点

- 手填直连：名称、HTTPS 节点地址、Key；仅连接信任节点，成功后保存到加密存储，支持删除（不影响 LAN/Server）。
- 账号认领：`GET /v1/keys`、`POST /v1/keys/claim`；点击已认领节点自动选址：先共享同一发现会话等待局域网候选并先用无凭据 TLS 校验，再发送账号节点 Key 校验 `/api/meta`；局域网不可达时回退到 `/v1/keys` 返回的 `relay_endpoint`（仅接受 `https://chat-nodes.example.com/n/<label>` 路径式 HTTPS base，Host 必须精确为 `chat-nodes.example.com`、默认 443、单标签路径且无 query/fragment/userinfo，无需手机运行任何隧道程序）。访问前通过 `POST /v1/relay/sessions` 获取短期内存票据并随节点请求附带 `X-Xgrass-Relay-Access`（单飞续期、仅发往已验证 base、不写日志/URL/持久化）；证书、身份、协议或鉴权失败立即停止，不会静默尝试其他来源。界面显示「扫描中」「正在通过中继连接」「重新连接中」「无可用地址」等原因。
- 中继前提：Server 已为该节点发布有效 `relay_endpoint`（默认关闭，且需 Server 总开关/试点名单、节点本机或环境授权、所有者绑定、权限/配额与有效访问会话）；节点需开启 LAN + TLS 才会通过 mDNS 广播。
- 退出账号：注销当前会话并尽力解绑本设备通知；正在使用的账号节点连接会断开，独立 LAN 与手填连接不受影响。Server 会话 401 同样清理账号状态。

## 聊天

- 单列对话：连接 `/api/events` 后缓冲 SSE，加载 `/api/history`，再归并 `live-snapshot` 与增量；`beforeSeq` 翻页加载更早消息。断线按 500ms→10s 上限退避重连，`onReconnected` 先重新加载历史校准；节点 401/403 停止重试并区分账号/节点错误。
- 发送 `POST /api/chat`（`{text, attachments:[{name,data:base64}], mentions, now, plan}`），处理 HTTP 200 的 `ok:false`；系统文件选择器读取 `content://` 附件（单个上限 20 MiB），只发送文件名与 base64，不发送手机路径。
- 忙时发送按节点设置「排队（本地队列，回复结束后自动发送）」或「立即插话（`/api/steer`）」；支持停止 `/api/abort`、压缩 `/api/compact`、计划模式 `/api/mode`、审批 `/api/approval`、提问 `/api/question`（含取消）、计划审核 `/api/plan-review`。写请求不自动重试。
- 顶栏：状态栏安全区下最小 56 高，左侧 44 视觉圆形菜单键打开已连接聊天的轻量左抽屉（当前节点/连接状态、账号与设备、连接与节点管理；底部身份栏为弹性节点胶囊 + 应用圆键 + 最右设置圆键，不新增会话列表）。标题胶囊保留 Xgrass 标识与名称、第二行当前节点与真实状态点，点击仍打开原连接面板；空间紧张时优先省略节点名。抽屉模态拦截触摸，系统返回/遮罩先关抽屉；节点切换/断开/通知跳转清理抽屉状态且不重建聊天或丢草稿。
- 时间线：水平居中阅读列，正文最大宽 720dp、手机左右 16dp；用户气泡右对齐最大宽 82%、四角 20、横 16 纵 8，附件在气泡上方间隔 8，纯附件不画空泡；按行类型控制轮间 24 / 同轮 8 / 连续过程 0 / 功能卡 12 / 轮末 4 间距。过程行前导槽 24 + 间距 8、最小高 32，长详情区可滚动。助手每轮最后一条有效正文下挂一次操作栏：仅「复制回复」（1.4 秒对勾）；纯错误/纯工具/纯卡片/任务报告不占用，生成中隐藏该轮。右侧为本轮用量芯片（数据库图标 + 精简 Token），点击打开与 Web 一致的单轮性能弹窗；过程展开只由过程标题控制。历史按服务端 id/seq 稳定分页，首屏后静默预取一页，距顶部不足两视口继续加载；向上滚动暂停跟随，离底约 140dp 显示回到底部按钮。
- 输入区下方不再显示上下文占用行。空态提供示例提示；麦克风仅在系统语音识别可用时显示。点发送受理后立即收起键盘，回车只换行。
- 任务卡、任务报告卡与输入框上方任务列表面板共用同一个只读任务详情（摘要/大纲先行，展开过程再拉 `view=turn`）；切换节点/退出会递增 generation、取消旧作用域与 HTTP/SSE、清理草稿、历史、弹窗、队列与预览缓存，并丢弃迟到响应。

## 视觉基础与输入区

- `ui/Theme.kt` 按 Web `ui/src/styles.css` 级联解析 `neutral / warm / forest / ocean / dusk / graphite` 各自浅/深共 12 组语义色（`bg / bgSoft / surface / surfaceStrong / text / secondary / tertiary / caption / border / borderStrong / hover / bubble / blue / blueStrong / blueSoft / blueBorder / green / amber / red / codeBg / overlay`），非默认色板未覆盖字段继承对应明暗基色；品牌标记保留 Xgrass 品牌绿（`#07C160`），常规图标/焦点/选中使用 Web 强调色。`ui/UiMetrics.kt` 集中定义间距 2/4/6/8/12/16/20/24/32、圆角 6/10/14/20/28、字号与行高、过程行/操作栏/输入区/设置行几何及纯函数（输入按钮状态、动态最大行数、时间线间距、抽屉宽度、阅读列宽）。
- `ui/components/UiPrimitives.kt` 提供玻璃感实色表面（圆角、hairline 描边、轻投影、无可选模糊依赖）、44 视觉/48 触区圆键、圆键胶囊、分组卡、设置图标盘、状态标签、提示横幅、统一圆角 28 且可滚动/动作可换行的 `XDialogShell`。线性图标使用已引入的 Material Icons Extended 矢量，不再用字符模拟齿轮/加号/关闭/麦克风/箭头。
- 输入区：仅聊天输入面板参考 RN。外层居中最大宽 696dp、左右 12dp、面板圆角 24、轻描边；附件行仅在有文件时单行横滑；整行多行编辑区在上、工具栏（添加 / 计划 / 压缩 + 主操作）固定在下；忙时主按钮显示「加入队列」或「立即插话」。`BasicTextField` 15sp/1.45，按扣除键盘后的可用高度 40% 推导最大行数并限制 2–6；审批/提问/计划审核继续替代普通输入并防重复提交。
- Markdown：Markwon 表格/任务列表/删除线/图片/预览插件链保留；主题色更新代码/链接/表格/引用/列表与代码块标题栏（语言、预览、折叠/展开）和 Web `codeBg` 块背景；展开状态跨主题重绘保留；行高按实际字体度量设置。代码块预览仍只打开完整正文，`fenceKey` / `peekFenceLiteral` 4 行 160 字规则与默认折叠设置不变。
- 设置目录与子页：分组卡圆角 20、左右 16、组距 24；行最小 52/双行 64、图标盘 32/线性图标 20、标题 15/1.4、说明 12/1.5、分隔线对齐标题；外观页六色板、主题/语言/12–20 字号与真实气泡预览同步。连接/登录/鉴权/预览/任务/应用页复用的弹窗、按钮、输入框、卡片与工具栏已切换为同一组件层。

## 设置（10 个远端分区 + 本机后台提醒）

设置目录顶部显示当前节点；二级页标注「正在配置：<节点>」并提示远端设置影响使用同一节点的其他客户端。每个分区独立加载、报错、重试；只提交改动字段；切换节点立即丢弃旧页与迟到响应；表单有未保存更改时返回会确认放弃；密钥只显示是否已配置，留空不覆盖，清除/删除/扩大权限需确认。

1. **外观**：主题、六套配色、中英文、字号；连接后以节点 `/api/appearance` 为准并乐观预览，失败回滚；未连接仅写本机偏好，不自动写回新节点。
2. **模型**：`/api/providers` 列表与自定义提供商增改删、API Key 更新、模型增删/获取（`/api/models/list`）、上下文窗口、当前模型（`/api/providers/select`）、推理等级（`/api/settings`）、子任务模型（`/api/providers/worker-models`）、节点工作目录（`/api/settings`）；环境变量检测（`/api/env-status`）。
3. **搜索**：提供商（关闭/博查/Brave/DeepSeek/DuckDuckGo）、模式、密钥保存与明确清除（`/api/settings`）。
4. **通用**：忙时发送、派发后行为、串并行、异常恢复、中断策略、图片处理、过程详略/折叠时机/回复范围走 `/api/appearance`；权限（放宽需确认）与上下文上限走 `/api/settings`。隐藏桌面自启与截图快捷键。
5. **浏览器 / 桌面**：展示节点状态、受限原因；启用/审批策略/无头/引擎路径/登录持久化走 `/api/settings`，清理资料 `/api/browser-profile/clear`，CUA 检查与撤销授权 `/api/cua/check`、`/api/cua/revoke`；系统输入等更高权限操作二次确认。
6. **代理**：校验并保存节点 `httpProxy`，明确清空恢复直连；不修改手机网络。
7. **技能 / MCP**：通过 `/api/meta` 读取 `/api/skills`、`/api/skills/toggle` 创建/切换工作区技能；内置与应用来源只读；MCP 支持 stdio/HTTP/SSE 表单、参数、环境变量、请求头、增改、启停、删除（`/api/mcp`、`/api/mcp/toggle`、`DELETE /api/mcp/{name}`）；应用来源只读；不打开节点远端目录。
8. **后台提醒**：本机开关、权限请求、渠道说明、系统通知设置入口；不写节点设置。
9. **关于**：实际 APK 版本/包名/构建类型、Server 地址、节点协议与模型信息。

## 任务详情

- 入口：聊天中的任务卡（`TaskCard`）、任务报告卡（`TaskReportCard`）、输入区上方可折叠任务列表；均打开同一个 `TaskDetailScreen(taskId)`。
- 打开时已有任务摘要先显示，请求 `GET /api/tasks/{taskId}/preview?view=outline`；没有摘要才并行 `view=meta`。过程行展开且缺正文时再请求 `view=turn&seq=`；不展示或保存 class 系统提示与技能原文。清单取最近一次有效非空 `todo_write` 结果（不假设 `latestTodos` 字段）。
- 只读；不提供删除/重跑/中断。实时事件复用主聊天唯一 SSE：按 generation 与 `agent.taskId`（报告按 `task_id`）过滤 `subagent`/`subagent-settled`/`subagent-summary`/`subagent-report`，处理文本/推理/tool/retry/等待回答/工作区变更/结束；初次加载期间缓冲增量，结束/重连/回前台重新拉取校准；关闭只取消详情订阅，不影响主聊天流。
- 加载、空记录、失败重试、404 已删除、403 权限不足、未知状态均有明确文案；同一 `taskId` 在不同节点/代次不复用状态。返回聊天保留滚动位置、草稿与附件。

## 应用中心（Apps WebView）

- 入口：聊天顶栏设置旁的网格按钮打开原生 Launchpad（搜索、分类、DEV/内置/运行状态、应用与全局诊断、刷新、重试、打开、启停；操作中防重复，停止当前应用先退出视图并说明会影响节点运行时）。手机只持有**一个**活动应用视图，不运行本地 Apps 运行时，不提供 ZIP 导入/导出/卸载与手机文件选择器。
- 打开链路：`GET /api/apps` 读取摘要；`POST /api/apps/{start,stop,open,close}` 均发送 `{"key":"..."}`；`open` 返回应用入口 `url`、引导页 `launch_url`（原生**不加载**）、一次性 `launch_ticket` 与 `ticket_expires_at`。原生用专用无凭据 OkHttp 请求 `POST /apps/__launch/exchange`（JSON `{ticket,parent_origin}`，禁止 Bearer、中继访问头、CookieJar 回送、重定向/重试与请求体日志），读取 `redirect_url` 与全部原始 `Set-Cookie`，核对 `xg_app_*` 名称与当前应用路径后逐条调用 `CookieManager.setCookie`（节点应用 URL 去掉 query/fragment），全部成功才 `loadUrl`。Key、票据、Cookie 不进入页面 URL、JS、持久化状态、日志或错误提示；入口 fragment 能力值与既有 query 参数原样保留。
- 连接与中继：已认领节点沿用 LAN 优先、原生中继回退；只有当前受信 `relay` 会话复用内存 `RelayAccess` 并在节点 `/api/` 请求附 `X-Xgrass-Relay-Access`（单飞续期；取票失败不静默降级为无票请求）。中继 `POST /api/apps/open` 显式发送与 Server/Host 的 `XGRASS_RELAY_WEB_ORIGIN` 一致的可信 Web Origin（默认 `https://chat.example.com`，构建常量 `RELAY_WEB_ORIGIN`，部署配置见 [`docs/deploy-relay.md`](../docs/deploy-relay.md)）；直连、手填与局域网连接不发送中继凭据或 HTTP Origin。交换请求仅中继发送该 HTTP Origin，直连 body 使用实际节点 origin。
- Worker 事件：应用级只订阅一次 `ChatController.events`，仅处理 `type=app-open && source=worker`；直连在票据有效时直接交换，缺票/过期最多补一次普通 `open`；中继只取合法 key 并调用一次 `POST /api/apps/open` 后再交换，不直接交换 SSE 内嵌票据，也不因 RPC 广播循环打开。后台或其他模态占用时只保留同 generation 最近一个待处理 key，回前台可见时再处理；用户关闭或切节点清空。
- 生命周期与清理：每次打开以 `(generation, openId)` 隔离，切应用/刷新/关闭/切节点/鉴权丢失/加载失败都使旧回调失效；先停载销毁 WebView，再用原 session 限时 `apps_close`（不跨 session 借用新 Key），等待 `removeAllCookies`/站点数据/缓存清理完成再写新 Cookie。`apps_close` 只撤销应用会话，不停止节点应用；超时只报告本地已关闭、远端未确认且不排队补发。旋转/重建只保留应用 key 与返回目标，重新申请票据。WebView 禁用 file/content、mixed content、第三方 Cookie、下载、弹窗、文件选择、权限请求与调试日志；`window.confirm` 使用受控原生对话框（可取消）。AndroidX WebKit 不可用时 Tasks 仅提示并禁用原生详情入口。
- 内置 Tasks 原生桥：仅 `builtin=true && key=release:tasks` 的独立视图在加载前用 `WebViewCompat.addWebMessageListener` 注册 `xgrassTasksNative`，允许规则只含当前规范化节点 origin；每条消息复核 `sourceOrigin`、主框架、当前 Tasks UI 文档路径、活动状态与 generation/openId。页面先安装 `onmessage` 再发 `{type:"xgrass.tasksReady"}`；原生回复 `{type:"xgrass.tasksActive",active}`；页面只发 `{type:"xgrass.openTaskPreview",taskId,focusSeq?}`（正整数、`taskId <= Int.MAX_VALUE`、`focusSeq` 为 JS 安全正整数）。原生任务详情覆盖在应用之上不销毁底层 Tasks；打开详情时 Tasks 置为非活动，返回后恢复活动、筛选与滚动。桌面/Web iframe 保留对象消息，握手后锁定非 opaque 精确父 origin，拒绝来源变化，禁用 `targetOrigin="*"`。
- 证书限制：OkHttp 的会话信任证书不传给 System WebView。系统受信 HTTPS 节点可正常使用；仅由当前会话 `trustedCertPem` 信任的 LAN 私有 CA 在 WebView 中会被拒绝并显示明确限制，不调用 `proceed()`、不信任所有用户 CA、不关闭主机名检查、不降级 HTTP，保留原生聊天。隔离原生中继默认关闭，仅在试点节点、节点授权与账号认领就绪时验证。
- 测试与验收：JVM 覆盖 `AppsModelsTest`、`AppsRepositoryTest`、`AppsControllerTest`（URL 策略、直连/中继请求头与交换 body、无重定向/重试、票据续期/失败/取消、状态机与 Worker 去重/后台暂存/超时/切节点等）；`npm run test:builtin-apps` 覆盖 Browser/Library/Tasks 的 `lib.test.mjs`（Terminal 无独立 `lib.test.mjs`）。真机验证记录与未验证项见 [`ACCEPTANCE.md`](ACCEPTANCE.md)；完整验收要求见 [`docs/release-acceptance.md`](../docs/release-acceptance.md) 与 [`android/README.md`](README.md)。

## 文件预览

统一 `PreviewSource`（本地 `content://`、当前节点受控路径、内嵌文本、外部 HTTPS 图片）与全屏 `FilePreviewScreen`，覆盖待发送附件、历史附件、助手交付文件、计划与审核卡、任务详情/报告文件。

- **图片**：PNG/JPEG/GIF/WebP/BMP/SVG/AVIF/ICO；ImageDecoder 按需降采样（低内存设备更低）、EXIF 方向、GIF/WebP 动图、双指缩放/平移/双击/复位；SVG 用 AndroidSVG 本地渲染，不执行脚本、不加载外部资源。
- **音视频**：Media3 ExoPlayer + `ProgressiveMediaSource`（不解析 HLS 等跨地址播放列表），节点文件经 OkHttp 流式请求支持 `Range/206`，仅向当前节点 origin 附加 Bearer，拒绝重定向；音频不显示画面区；播放/暂停/进度/时长/全屏；不支持编码明确提示；退出或切节点释放播放器。
- **PDF**：`PdfRenderer` 连续滚动、页码跳转、缩放、缩略图与目录导航/无目录提示；前 300 页按需渲染，正文单页 ≤16MP、缩略图 ≤2MP，低内存设备更低；加密/损坏/空文档分别提示；目录由 PDFBox-Android 读取。
- **Word `.docx`**：本地安全 OOXML 解析（标题层级、段落、列表、表格、内嵌图片；流式 LazyColumn）。
- **Excel `.xlsx`**：本地解析（多工作表切换、行列号、双向滚动、共享字符串、数值/日期格式、公式缓存值；每表最多 200 行 × 80 列并提示截断；不执行公式/外部连接）。
- **PowerPoint `.pptx`**：本地解析（演示顺序、页码、文字、嵌入图片、空页提示；最多 300 页、每页 8 张图片）。
- **文本与代码**：等宽、选择复制、轻量语法高亮、长行滚动；Markdown（Markwon GFM 子集）与 HTML（清洗脚本/表单/远程引用后的静态排版）支持预览/源码双模式；超过 40,000 字符明确截断提示，另存保留原文件。
- **不支持类型**（ZIP、旧版 `.doc/.xls/.ppt`、未知二进制等）：显示文件名/格式/大小，不渲染乱码；仅在用户明确操作后通过系统文件选择器「另存为」，或经 FileProvider 临时只读 URI「用其他应用打开」，不自动打开/安装/执行。
- **安全与限制**：`GET /api/attachment?path=<编码路径>` 只附加到当前节点 Bearer，不跟随跳转；下载写入按账号/节点/代次/文件 hash 隔离的应用私有缓存；文档与文本 64 MiB 限制（先检查已知大小、未知大小边读边计数），媒体不受该限制；切节点/退出清理缓存；预览待发送附件不上传；外部图片不带任何节点/账号凭据。

## 通知

- 本地三层渠道：回复完成、提醒到期、等待审批，可独立开关；Android 13+ 在后台提醒页请求 `POST_NOTIFICATIONS`，拒绝权限不阻塞聊天与连接。
- 聊天已聚焦（前台且未被全屏浮层覆盖）时抑制本地通知；同一节点同一事件 ID 去重（SSE 与推送共用内存表）。点击通知先检查当前账号与节点：同节点回到对话；跨节点/未连接仅打开连接面板并要求先验证连接，绝不直接批准任何操作。
- 可选前台服务（用户主动开启「后台保持通知连接」）：`dataSync` 类型，遵守 Android 15 超时；仅保持当前进程 SSE，仅连接期间接收提醒，不承诺用户强行停止应用后的送达。
- 远端推送：无 Google 服务/未配置 FCM 时注册 `push_provider: "none"` 并降级为本地 SSE/前台服务；Server 支持可替换 FCM HTTP v1 发送器，凭据仅来自运行环境，不写入数据库；本客户端构建不包含 Google 私有配置。
- 测试入口/说明：Debug Server `/v1/devices` 可查看本设备注册；真实 FCM 需要测试项目、已登记且启用通知的节点与支持 GMS 的设备，本仓库测试替身通过不等于真实送达。

## 测试与已知限制

- 单元测试（JVM，无需设备/Google 配置）：`SseParserTest`（直接复用 `contracts/v1/sse.json`）、`ServerApiTest`、`HarnessApiTest`、`SettingsRepositoryTest`、`SettingsIsolationTest`、`ChatReducerTest`、`TaskPreviewTest`、`PreviewKindTest`、`LanRegistryTest`、`LanDiscoveryTypeTest`、`EmulatorHostProbeTest`、`ConnectionStoreTest`、`OfficeParsersTest`、`RelayAccessTest`、`AppsModelsTest`、`AppsRepositoryTest`、`AppsControllerTest`、`TasksNativeBridgeTest`，以及本轮新增的 `ThemePaletteTest`（12 组色板、Neutral/Warm 校准、继承与旧字段别名）、`TurnActionsTest`（相邻轮、流式隐藏、历史回放、同轮多段、纯卡片/工具/错误、中止、任务报告/提醒/压缩不抢占、分页半轮、真实脚注）、`UiMetricsTest`（输入按钮状态、动态行数、阅读列、抽屉宽度、时间线间距分类、公共尺寸）；`MarkdownPreviewPluginTest` 补主题重绘状态保留与长围栏用例（202 个，0 失败）。
- `./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` 全部通过（lint `0 errors, 66 warnings, 8 hints`；Debug APK `android/app/build/outputs/apk/debug/app-debug.apk`）。
- 真机/模拟器上的 NSD 发现、局域网私有 CA、跨网络原生中继、真实 FCM 送达与媒体编码组合需在具备对应环境的设备上补充实测；应用 WebView 的真实 TLS/Cookie/WSS、IME/旋转与内置应用移动操作同样需真机验收（见 [`ACCEPTANCE.md`](ACCEPTANCE.md)）；未配置环境时仅在交接报告中标注未验证，不视为通过。
- 远端设置与任务均作用于节点；请只使用隔离测试节点验收设置写操作。
