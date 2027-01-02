# Xgrass Chat Android 客户端（原生主线）

> **主入口**：本目录是 Android 原生主线（Kotlin + Jetpack Compose，`com.xgrass.chat`）。CI 与手动发布从 `android/` 运行 Gradle，产物发布到 `android-v<versionName>`（`xgrass-chat-android-<versionName>.apk` 与 `.sha256`），正式发版前需核对历史版本号、签名和标签，不覆盖旧版。

原生 Kotlin + Jetpack Compose（`com.xgrass.chat`），对齐 Xgrass 桌面端与 Web 端的连接、聊天、远端设置、任务详情与文件预览。Android 同时是**远程客户端**和**可独立启动的本机节点**：同一 APK 内嵌真实 Rust `xgrass-host` / harness 核心（`libxgrass_android.so`），不依赖电脑、Root、ADB、Shizuku，也不使用模拟服务。远程客户端仍可连接桌面/Server 节点；本机节点可在手机上直接配置模型、聊天、接收 SSE、读取历史，并通过系统无障碍服务在手机持有人限时授权后跨应用执行任务。桌面/其他客户端可经本机、局域网 HTTPS 或现有 Server 中继连接同一个手机节点。

## 环境与构建

- JDK：17+（本机验证使用 Android Studio 自带 JBR 25，`JAVA_HOME` 指向其安装目录）
- Android SDK：`compileSdk = 37`，`minSdk = 26`，`targetSdk = 35`；构建工具 36.0.0
- Gradle：9.6.0（仓库内 Wrapper，`android/gradlew` / `android/gradlew.bat`）
- Kotlin 2.2.10 + Compose Compiler Gradle Plugin；AGP 9.5.1
- 依赖：Compose Material3、OkHttp 4.12、Gson 2.11、AndroidX Security Crypto（Keystore + EncryptedSharedPreferences）、Markwon 4.6.2、Media3 ExoPlayer 1.4.1、PDFBox-Android 2.0.27.0、AndroidSVG 1.4
- 内嵌节点工具链（Gradle 构建时自动调用）：Rust 1.89+（本机验证 1.99.1）+ targets `aarch64-linux-android`、`x86_64-linux-android`；Android NDK `28.2.13676358`（16 KB 页兼容，固定版本）；`cargo-ndk 3.5.4 --locked`。缺失时先在 SDK 安装 NDK `ndk;28.2.13676358`、`rustup target add aarch64-linux-android x86_64-linux-android`、`cargo install cargo-ndk --locked --version 3.5.4`。Gradle 只读取 `ANDROID_HOME`/`ANDROID_SDK_ROOT`/`local.properties`（不提交 `local.properties`），Cargo 继续使用默认 workspace `target/`，`.so` 输出到 `app/build/generated/xgrassJniLibs/<variant>/jniLibs/<abi>/` 并随 variant 合并，不提交二进制。

```powershell
# Windows 示例（本机 JDK 25；项目 source/target 为 Java 17）
$env:JAVA_HOME = 'C:\Program Files\Android\Android Studio\jbr'
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\28.2.13676358"
cd android
.\gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug :app:assembleRelease
# 有模拟器/真机时
.\gradlew.bat :app:connectedDebugAndroidTest
```

Debug APK：`android/app/build/outputs/apk/debug/app-debug.apk`。Release APK（生产 Server 地址，不可覆盖）：`android/app/build/outputs/apk/release/app-release.apk`。未设置 `ANDROID_KEYSTORE_FILE` 时 release 使用 debug keystore，便于本机/CI 侧载。默认 Debug/Release 都包含 `arm64-v8a` 与 `x86_64` 两个 ABI 的 `libxgrass_android.so`；若需给仅支持其他旧 ABI 的设备提供纯远程客户端包，可用 `.\gradlew.bat :app:assembleDebug -PxgrassNoNative=true`（不包含本机节点库，`Application` 初始化不会崩溃，本机节点行显示原生库不可用）。

```powershell
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.xgrass.chat/.MainActivity
```

GitHub 手动发布：Actions → **Publish Android APK** → Run workflow。产物写入 Release `android-v<versionName>`（`xgrass-chat-android-<version>.apk` 与 `.sha256`）。已存在同 tag 时工作流拒绝覆盖，须先改 `app/build.gradle.kts` 的 `versionName`/`versionCode`。可选仓库 Secrets：`ANDROID_KEYSTORE_BASE64`（JKS/PKCS12 的 base64）、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`（缺省同 store 密码）；三者须同时配置，否则保持 debug 签名。

`local.properties` 中的 `sdk.dir` 是本机路径，不要提交到版本库。

## Server 地址与模拟器

- Release 由仓库变量 `XGRASS_SERVER_URL` 注入（源码占位 `https://chat-server.example.com`），Debug 默认 `http://127.0.0.1:3100`。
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

## 本机节点与手机自动化

### 本机节点（无需登录 Server）

- 连接面板「本机节点」行：启动 / 连接 / 管理 / 停止 / 失败重试。用户主动启动 `NodeHostService`（不可导出，`specialUse` 前台服务，通知常驻并带显式不可变 PendingIntent 的「停止控制」「停止节点」动作）；不使用 `dataSync`，不自动启动，不承诺强杀后恢复。
- 节点使用 `noBackupFilesDir/xgrass-node` 私有目录：`data/`（SQLite 与密钥）、`workspace/`（文件工具唯一可读写根）、`apps/`、`tmp/`、`local-tls/`（本机 `https://127.0.0.1:<动态端口>` 独立证书）与 `lan-tls/`（局域网独立证书）。不依赖 HOME、当前目录或共享存储；文件工具拒绝越界路径、`..` 逃逸、符号链接逃逸和切换到节点私有目录；无 bash/PTY/后台任务、无外部 MCP、无桌面浏览器/可执行 Apps，沙箱升级在移动端无效。
- 节点启动串行化，返回给 Kotlin 的 `Ready` 仅包含 `hostEpoch, protocolVersion, harnessId, origin, trustedCertPem, businessToken`；随机管理凭据只存在于内存的私有 JNI 配置与本地管理客户端，不进入 `Ready`、聊天、日志或持久化。`stop(hostEpoch)` 幂等，只停止匹配实例；旧回调按 `hostEpoch` 丢弃；启动中被停止会释放已创建资源。
- 本机认证强制 Bearer（不启用 `Open` 匿名 LAN 分支）；业务 Key 不能访问 `/api/node/*`，管理凭据不能访问聊天数据；Android 上业务 `POST /api/keys` 被禁用，外部 Key 只能经本机管理入口创建。`/api/node/*` 在 LAN 与中继路由上被排除。
- 连接通过 `ConnectionController.connectEmbedded()`：校验 JNI Ready 的本地 origin、协议版本与 `harness_id`，并以 `source = "embedded"` 经 `NodeSessionManager.switchToIfCurrent` 提交；切换远程节点后本机节点继续运行，停止本机只断开 `embedded` 会话，不影响当前远程会话。未授予无障碍权限也可完整聊天、接收 SSE 与读取历史；本机/局域网/中继三条通道互相独立。
- 管理页（连接面板 → 本机节点 → 管理）：节点状态、外部访问 Key（列表只展示元数据，新建外部 Key 一次性展示，可撤销；不展示默认业务 Key、管理凭据、设备凭据）、局域网开关与地址/端口/证书 SHA-256 指纹、Server 中继（先明确点击「绑定到当前账号」，复用现有同源 Server 会话与本机 `/api/node/login-server`，不保存账号 token 到第二套存储；中继使用 `RelayManager` 私有回环监听与现有策略）、「手机控制」入口。

### 局域网 HTTPS 与发现

- 默认关闭；开启时仅绑定 `ConnectivityManager` 提供的 Wi-Fi/以太网 IPv4 地址（不绑定 `0.0.0.0`/公网接口），网络变化时撤销旧监听、重新签发含新地址 SAN 的 `lan-tls` 证书并更新监听；本机监听使用独立 `local-tls` 证书，LAN 证书轮换不影响本机 SSE。网络丢失时关闭旧监听并提示原因，可手填 HTTPS 地址。
- `NsdManager` 发布唯一 `_xgrass-harness._tcp.` 服务（TXT `id/name/ver`），Rust 在嵌入模式不再重复发布；发现失败显示原因并允许手填地址；发现列表过滤本机自身节点。首次连接仍需逐 origin 确认证书信任并输入外部 Key；证书变化后必须重新信任。

### 手机控制（仅手机持有人可授权）

- 入口：本机节点管理 →「手机控制」（与「设置 → 桌面 → 桌面控制」的远程 `DesktopPage` 明确区分；远程设置、`cuaEnabled`、`cuaAutoApprove`、`cuaAlwaysAllowApps` 都不能生成或扩大手机授权）。系统无障碍设置必须由用户手动开启；返回应用后重新检查真实绑定状态。
- 授权：默认「系统控制」覆盖全部可操作应用（含系统设置/系统界面/权限与安装页）；也可改选「指定应用」白名单。Xgrass 自身永远不可控。时长 5/10/30 分钟（默认 10）、是否允许窗口截图（默认关，仅 Android 14+），并显示模型/远程客户端可见的数据说明。通知权限不可用或通知被关闭时不进入控制状态。授权不写数据库、`SavedStateHandle`、偏好或云同步；使用 `SystemClock.elapsedRealtime()` 单调截止时间。手动停止、超时、锁屏、无障碍解绑、节点停止、进程重建或远端 `/api/cua/revoke` 立即失效并清空快照/请求/任务租约；不恢复、不可被旧任务借用。通知「停止控制」与界面停止按钮作用一致。
- 无障碍执行器（`XgrassAccessibilityService`）只在有效授权后读取获准应用的窗口，无授权时不读取/缓存树；`list_apps` 只返回授权启动目标；`launch_app` 只用标准启动入口；`get_window_state` 输出受限的 `package/windowId/snapshotId/elements/truncated`，最多 250 个元素、12 层、截断文本与字节预算，密码控件不返回文本与动作；`click`/`type_text`/`scroll`/`swipe`/`back` 仅操作令牌绑定当前授权/任务/窗口/快照的元素，窗口变化、滚动、旋转、写操作后快照作废；密码框、Xgrass 自身、系统弹窗、未授权应用与过期令牌均拒绝。不读写剪贴板，不提供脚本、任意 Intent/URI/组件、原始坐标、剪贴板或未校验批处理。
- 窗口截图：仅用户开启、模型支持、任务显式 `include_screenshot` 且 API 34+ 时使用 `takeScreenshotOfWindow`；限制尺寸与字节、及时关闭 HardwareBuffer、不落盘、不写日志、不回退全屏；密码/敏感窗口或失败只返回安全控件信息或明确状态。二进制图像经独立 JNI 参数返回，不作为调试文本保存。
- Rust 侧通过 `MobileControlBackend` 注入真实 JNI 工具（保留 `mcp__cua-driver__` 前缀与 `cua` 能力/worker 类权限，主协调器不获得动作工具），固定工具 schema，可信运行时填入 `hostEpoch/grantEpoch/taskId/requestId`。`CuaConsentGate` 在桌面免审/永久许可/自动批准之前校验手机授权与单任务租约；执行端 Kotlin 再次校验。结构化错误码：`CONTROL_NOT_GRANTED/CONTROL_EXPIRED/ACCESSIBILITY_UNAVAILABLE/APP_NOT_ALLOWED/WINDOW_CHANGED/STALE_ELEMENT/SENSITIVE_UI/USER_ACTION_REQUIRED/CONTROL_BUSY/ACTION_TIMEOUT/CANCELLED`；写操作超时先报告结果未知，不盲目重试；取消/超时/迟到结果只结算一次。任务结束只释放该任务租约与快照，不结束手机限时授权。
- 执行后端已与目标屏/任务所有权拆分：`backend = accessibility | shizuku | wireless_adb`、`route = main | background`、`owner = worker | live` 独立投影，并新增 `backendEpoch`、`ready`、`capabilities`。旧桥消息缺省字段仍只按无障碍 worker 主屏兼容语义解析，不能借用特权后端或 Live 授权；请求的后端/所有者/代次不匹配返回 `BACKEND_MISMATCH` / `OWNER_MISMATCH`，所选后端未就绪返回 `BACKEND_UNAVAILABLE` 且不会回退无障碍或另一块屏。非当前后端的绑定/解绑事件不扰动活动授权。
- 后端注册表（`ControlBackendRegistry`）只在授权、任务、代次、路由校验后解析唯一后端；`ShizukuControlPlatform` / `AdbControlPlatform` 通过类型化 `PrivilegedControlTransport` 与短期节点引用（`PrivilegedNodeHandle`，校验后端/代次/屏幕/窗口/有效期/动作范围）接入，不提供任意命令、剪贴板中转或远端主机参数。生产传输在 P0 真机验证完成前显式为不可用（返回 `BACKEND_UNAVAILABLE`），不伪造成功或降级。
- Live 实时协助基础（`live/`）：`LiveGrant` 仅在内存绑定目标应用、浏览器来源、后端、媒体目的地、模型、麦克风、连续画面、是否可写与单调时钟截止时间（默认 10 分钟，可选 5/10/30）；`LiveSessionController` 维护 `Idle/Checking/AwaitingConsent/Connecting/WaitingForTarget/Live/Paused/Handoff/Stopping/Ended/Failed` 与独立的录音、上行画面、模型播放、动作队列状态，`liveEpoch/turnEpoch` 校验所有异步结果，停止/过期/锁屏/节点退出/远端撤销按「关闭本地音画与写入 → 取消工具 → 清空缓存 → 释放资源」幂等清理，进程重建不恢复共享。`LiveFormPolicy` 处理严格工具白名单、禁止参数走私、读模式禁止写入、单行换行防隐式提交、提交/密码/验证码/支付等控件转人工、浏览器同包跨站暂停与无进展循环检测。
- Rust 侧新增仅嵌入节点可用的 `begin_live / invoke_live / cancel_live_turn / end_live`：分配正整数任务身份并原子获取与普通 worker 相同的独占 CUA 租约（Live 持有期间其他任务 `CONTROL_BUSY`，不抢占正在运行的 worker）；从 `MOBILE_TOOL_NAMES` 固定映射 `observe/click/type_text/scroll/ask_user/finish_review`，严格校验参数并拒绝包名、坐标、路由、授权 ID、所有者、后端、`include_screenshot`；`callId` 连接代次内去重复用结果、最多一个写请求在途、写入后令牌/快照逻辑仍由 Kotlin 复核；取消立即推进回合并取消在途令牌，旧回合/暂停/撤销后的晚到结果丢弃不重放。
- 已知边界：不保证所有 OEM/自绘 App 可操作；上架前需另行核实无障碍与前台服务政策，不声称符合商店要求；不提供录屏、全屏远控、自动解锁、绕过系统授权或静默保活。需要真实设备/模型凭据的验收项保持阻塞，不以 JVM/模拟数据、连接成功或演示录像替代三通道真机结论。

### 实时协助（看屏、语音、三通道代填）

- 入口：聊天输入「+」菜单「实时协助」，以及本机节点管理 →「开始实时协助」。远程节点聊天不会自动共享本机屏幕。
- V1：OpenAI Realtime 直连。双向语音走 WebRTC 音轨；变化后的安全画面经 `oai-events` 数据通道以 `input_image` 主动发送，不是原生视频轨。V2 自建网关才发送视频轨，契约见 [`contracts/live-gateway/v1/README.md`](../contracts/live-gateway/v1/README.md)，二进制为 `xgrass-live-gateway`。
- 执行后端：无障碍、Shizuku、本机无线 ADB 三选一，均在主屏独立完成观察/定位/中文输入/滚动/复核/撤销。关闭另外两种通道时不得回退。后台虚拟屏仍只用于普通 CUA，不能当作主屏实时协助通过。
- 授权：仅手机持有人选择一个目标应用、目的地、后端、时长（5/10/30 分钟）以及「仅看和听」或「允许代填」。读模式不能自行升级为写。授权只在内存，默认 10 分钟，进程重建不恢复。
- 安全策略：不自动提交、登录、支付、签署、处理验证码或覆盖用户已改正的字段。提交/发送/购买等控件转人工。通知暂停/停止在本地立即生效，不依赖云端识别。
- 前台服务：`LiveAssistService` 按实际使用声明 `microphone`，仅网关视频共享时才叠加 `mediaProjection`。现有 `specialUse`/`dataSync` 服务不承担录音投屏。
- 凭据：Live 使用独立 OpenAI 密钥或网关令牌，Keystore 保存，不复用 `xg_`、管理 token、Server 登录或 relay 票据。
- 真机验收记录见 [`ACCEPTANCE.md`](ACCEPTANCE.md)。无授权设备或供应商凭据时对应项保持「未验证」。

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
- 账号认领：`GET /v1/keys`、`POST /v1/keys/claim`；点击已认领节点自动选址：先共享同一发现会话等待局域网候选并先用无凭据 TLS 校验，再发送账号节点 Key 校验 `/api/meta`；局域网不可达时回退到 `/v1/keys` 返回的 `relay_endpoint`（仅接受 `https://<XGRASS_NODE_DOMAIN_SUFFIX>/n/<label>` 路径式 HTTPS base，Host 必须精确匹配构建常量 `RELAY_NODE_HOST`、默认 443、单标签路径且无 query/fragment/userinfo，无需手机运行任何隧道程序）。访问前通过 `POST /v1/relay/sessions` 获取短期内存票据并随节点请求附带 `X-Xgrass-Relay-Access`（单飞续期、仅发往已验证 base、不写日志/URL/持久化）；证书、身份、协议或鉴权失败立即停止，不会静默尝试其他来源。界面显示「扫描中」「正在通过中继连接」「重新连接中」「无可用地址」等原因。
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

- `ui/Theme.kt` 对齐 Web `ui/src/styles.css` 的 Orca 明暗语义色。主操作使用黑白反相，蓝色用于链接和提示；品牌标记保留 Xgrass 品牌绿。历史色板统一解析为 `neutral`。`ui/UiMetrics.kt` 集中定义间距 2/4/6/8/12/16/20/24/32、圆角 4/8/10/12/16、字号与行高、过程行/操作栏/输入区/设置行几何及纯函数（输入按钮状态、动态最大行数、时间线间距、抽屉宽度、阅读列宽）。
- `ui/components/UiPrimitives.kt` 提供玻璃感实色表面（圆角、hairline 描边、轻投影、无可选模糊依赖）、44 视觉/48 触区圆键、圆键胶囊、分组卡、设置图标盘、状态标签、提示横幅、圆角 16 且可滚动/动作可换行的 `XDialogShell`。线性图标使用已引入的 Material Icons Extended 矢量，不再用字符模拟齿轮/加号/关闭/麦克风/箭头。
- 输入区：外层居中最大宽 696dp、左右 16dp、面板圆角 16、轻描边；附件行仅在有文件时单行横滑；多行编辑区在上、工具栏固定在下。`BasicTextField` 跟随聊天字号，按扣除键盘后的可用高度推导最大行数并限制 2–6；审批/提问/计划审核继续替代普通输入并防重复提交。
- Markdown：Markwon 表格/任务列表/删除线/图片/预览插件链保留；主题色更新代码/链接/表格/引用/列表与代码块标题栏（语言、预览、折叠/展开）和 Web `codeBg` 块背景；展开状态跨主题重绘保留；行高按实际字体度量设置。代码块预览仍只打开完整正文，`fenceKey` / `peekFenceLiteral` 4 行 160 字规则与默认折叠设置不变。
- 设置目录与子页：分组卡圆角 12、左右 16、组距 24；行最小 52/双行 64、图标盘 32/线性图标 20、标题 15/1.4、说明 12/1.5、分隔线对齐标题；外观页主题、语言和 12–20 字号与气泡预览同步。连接/登录/鉴权/预览/任务/应用页复用的弹窗、按钮、输入框、卡片与工具栏已切换为同一组件层。

## 设置（10 个远端分区 + 本机后台提醒）

设置目录顶部显示当前节点；二级页标注「正在配置：<节点>」并提示远端设置影响使用同一节点的其他客户端。每个分区独立加载、报错、重试；只提交改动字段；切换节点立即丢弃旧页与迟到响应；表单有未保存更改时返回会确认放弃；密钥只显示是否已配置，留空不覆盖，清除/删除/扩大权限需确认。

1. **外观**：亮色、暗色或跟随系统，中英文，字号（默认 13sp）。外观保存在本机，旧色板不再影响显示。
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
- 连接与中继：已认领节点沿用 LAN 优先、原生中继回退；只有当前受信 `relay` 会话复用内存 `RelayAccess` 并在节点 `/api/` 请求附 `X-Xgrass-Relay-Access`（单飞续期；取票失败不静默降级为无票请求）。中继 `POST /api/apps/open` 显式发送与 Server/Host 的 `XGRASS_RELAY_WEB_ORIGIN` 一致的可信 Web Origin（构建常量 `RELAY_WEB_ORIGIN`，发布时由仓库变量注入，部署配置见 [`docs/deploy-relay.md`](../docs/deploy-relay.md)）；直连、手填与局域网连接不发送中继凭据或 HTTP Origin。交换请求仅中继发送该 HTTP Origin，直连 body 使用实际节点 origin。
- Worker 事件：应用级只订阅一次 `ChatController.events`，仅处理 `type=app-open && source=worker`；直连在票据有效时直接交换，缺票/过期最多补一次普通 `open`；中继只取合法 key 并调用一次 `POST /api/apps/open` 后再交换，不直接交换 SSE 内嵌票据，也不因 RPC 广播循环打开。后台或其他模态占用时只保留同 generation 最近一个待处理 key，回前台可见时再处理；用户关闭或切节点清空。
- 生命周期与清理：每次打开以 `(generation, openId)` 隔离，切应用/刷新/关闭/切节点/鉴权丢失/加载失败都使旧回调失效；先停载销毁 WebView，再用原 session 限时 `apps_close`（不跨 session 借用新 Key），等待 `removeAllCookies`/站点数据/缓存清理完成再写新 Cookie。`apps_close` 只撤销应用会话，不停止节点应用；超时只报告本地已关闭、远端未确认且不排队补发。旋转/重建只保留应用 key 与返回目标，重新申请票据。WebView 禁用 file/content、mixed content、第三方 Cookie、下载、弹窗、文件选择、权限请求与调试日志；`window.confirm` 使用受控原生对话框（可取消）。AndroidX WebKit 不可用时 Tasks 仅提示并禁用原生详情入口。
- 内置 Tasks 原生桥：仅 `builtin=true && key=release:tasks` 的独立视图在加载前用 `WebViewCompat.addWebMessageListener` 注册 `xgrassTasksNative`，允许规则只含当前规范化节点 origin；每条消息复核 `sourceOrigin`、主框架、当前 Tasks UI 文档路径、活动状态与 generation/openId。页面先安装 `onmessage` 再发 `{type:"xgrass.tasksReady"}`；原生回复 `{type:"xgrass.tasksActive",active}`；页面只发 `{type:"xgrass.openTaskPreview",taskId,focusSeq?}`（正整数、`taskId <= Int.MAX_VALUE`、`focusSeq` 为 JS 安全正整数）。原生任务详情覆盖在应用之上不销毁底层 Tasks；打开详情时 Tasks 置为非活动，返回后恢复活动、筛选与滚动。桌面/Web iframe 保留对象消息，握手后锁定非 opaque 精确父 origin，拒绝来源变化，禁用 `targetOrigin="*"`。
- 证书限制：OkHttp 的会话信任证书不传给 System WebView。系统受信 HTTPS 节点可正常使用；仅由当前会话 `trustedCertPem` 信任的 LAN 私有 CA 在 WebView 中会被拒绝并显示明确限制，不调用 `proceed()`、不信任所有用户 CA、不关闭主机名检查、不降级 HTTP，保留原生聊天。隔离原生中继默认关闭，仅在试点节点、节点授权与账号认领就绪时验证。
- 测试与验收：JVM 覆盖 `AppsModelsTest`、`AppsRepositoryTest`、`AppsControllerTest`（URL 策略、直连/中继请求头与交换 body、无重定向/重试、票据续期/失败/取消、状态机与 Worker 去重/后台暂存/超时/切节点等）；`npm run test:builtin-apps` 覆盖 Browser/Library/Tasks 的 `lib.test.mjs`（Terminal 无独立 `lib.test.mjs`）。真机验证记录与未验证项见 [`ACCEPTANCE.md`](ACCEPTANCE.md)；完整验收要求见 [`docs/release-acceptance.md`](../docs/release-acceptance.md) 与 [`android/README.md`](README.md)。

## 文件预览

统一 `PreviewSource`（本地 `content://`、当前节点受控路径、内嵌文本、外部 HTTPS 图片）与全屏 `FilePreviewScreen`，覆盖待发送附件、历史附件、助手交付文件、计划与审核卡、任务详情/报告文件。

- **图片**：PNG/JPEG/GIF/WebP/BMP/SVG/AVIF/ICO；ImageDecoder 按需降采样（低内存设备更低）、EXIF 方向、GIF/WebP 动图、双指缩放/平移/双击/复位；SVG 用 AndroidSVG 本地渲染，不执行脚本、不加载外部资源。
- **音视频**：节点音视频都走 Media3 `HlsMediaSource`（`GET /api/attachment/hls` 播放列表与 TS 分片，不下载完整文件）；本地待发附件仍用 `ProgressiveMediaSource`。OkHttp 仅向当前节点 origin 附加 Bearer（及中继票据），拒绝重定向；自定义播放器铺满预览（播放/暂停/进度/时长/全屏）；音频不显示画面区；不支持编码明确提示；退出或切节点释放播放器。
- **PDF**：`PdfRenderer` 连续滚动、页码跳转、缩放、缩略图与目录导航/无目录提示；前 300 页按需渲染，正文单页 ≤16MP、缩略图 ≤2MP，低内存设备更低；加密/损坏/空文档分别提示；目录由 PDFBox-Android 读取。
- **Word `.docx`**：本地安全 OOXML 解析（标题层级、段落、列表、表格、内嵌图片；流式 LazyColumn）。
- **Excel `.xlsx`**：本地解析（多工作表切换、行列号、双向滚动、共享字符串、数值/日期格式、公式缓存值；每表最多 200 行 × 80 列并提示截断；不执行公式/外部连接）。
- **PowerPoint `.pptx`**：本地解析（演示顺序、页码、文字、嵌入图片、空页提示；最多 300 页、每页 8 张图片）。
- **文本与代码**：等宽、选择复制、轻量语法高亮、长行滚动；Markdown（Markwon GFM 子集）与 HTML（清洗脚本/表单/远程引用后的静态排版）支持预览/源码双模式；超过 40,000 字符明确截断提示，另存保留原文件。
- **不支持类型**（ZIP、旧版 `.doc/.xls/.ppt`、未知二进制等）：显示文件名/格式/大小，不渲染乱码；仅在用户明确操作后通过系统文件选择器「另存为」，或经 FileProvider 临时只读 URI「用其他应用打开」，不自动打开/安装/执行。
- **安全与限制**：`GET /api/attachment` 与 HLS `GET /api/attachment/hls` / `.../hls/seg` 只附加到当前节点 Bearer，不跟随跳转；下载写入按账号/节点/代次/文件 hash 隔离的应用私有缓存；文档与文本 64 MiB 限制（先检查已知大小、未知大小边读边计数），媒体不受该限制；切节点/退出清理缓存；预览待发送附件不上传；外部图片不带任何节点/账号凭据。

## 通知

- 本地三层渠道：回复完成、提醒到期、等待审批，可独立开关；Android 13+ 在后台提醒页请求 `POST_NOTIFICATIONS`，拒绝权限不阻塞聊天与连接。
- 聊天已聚焦（前台且未被全屏浮层覆盖）时抑制本地通知；同一节点同一事件 ID 去重（SSE 与推送共用内存表）。点击通知先检查当前账号与节点：同节点回到对话；跨节点/未连接仅打开连接面板并要求先验证连接，绝不直接批准任何操作。
- 可选前台服务（用户主动开启「后台保持通知连接」）：`dataSync` 类型，遵守 Android 15 超时；仅保持当前进程 SSE，仅连接期间接收提醒，不承诺用户强行停止应用后的送达。
- 远端推送：无 Google 服务/未配置 FCM 时注册 `push_provider: "none"` 并降级为本地 SSE/前台服务；Server 支持可替换 FCM HTTP v1 发送器，凭据仅来自运行环境，不写入数据库；本客户端构建不包含 Google 私有配置。
- 测试入口/说明：Debug Server `/v1/devices` 可查看本设备注册；真实 FCM 需要测试项目、已登记且启用通知的节点与支持 GMS 的设备，本仓库测试替身通过不等于真实送达。

## 测试与已知限制

- Rust 侧（桌面可运行）：`cargo test --locked -p xgrass-android --lib` 覆盖内嵌真实 host 启停/身份复用、严格 Bearer、最后普通 Key 撤销后仍需鉴权、本机/LAN 独立证书、LAN 排除管理路由与 `/api/keys`、网络丢失撤销旧监听；`cargo test --locked -p xgrass-core --lib cua` 覆盖手机控制投影/预加载、授权门禁、旧任务不可借用新授权、JNI 异步请求注入可信标识、截图图像返回、错误映射、写超时结果未知与取消；`cargo test --locked -p xgrass-core --lib pipeline` 覆盖管线；`cargo test --locked -p xgrass-host --lib` 等覆盖桌面 Host 回归。
- 跨语言契约：`contracts/android-bridge/v1/{success,expired,window_changed,task_cancelled}.json` 同时由 Rust `mobile_control` 与 Kotlin `ControlExecutorTest` 反序列化；公开协议仍在 `contracts/v1`，桥标识、包白名单、密钥不进入公开 SSE。
- 单元测试（JVM，无需设备/Google 配置）：既有 `SseParserTest`（直接复用 `contracts/v1/sse.json`）、`ServerApiTest`、`HarnessApiTest`、`SettingsRepositoryTest`、`SettingsIsolationTest`、`ChatReducerTest`、`TaskPreviewTest`、`PreviewKindTest`、`LanRegistryTest`、`LanDiscoveryTypeTest`、`EmulatorHostProbeTest`、`ConnectionStoreTest`、`OfficeParsersTest`、`RelayAccessTest`、`AppsModelsTest`、`AppsRepositoryTest`、`AppsControllerTest`、`TasksNativeBridgeTest`、`ThemePaletteTest`、`TurnActionsTest`、`UiMetricsTest`、`MarkdownPreviewPluginTest` 等，以及本轮新增的 `ControlSessionTest`（无障碍/空选择/通知不可用门槛、单调时钟过期、撤销与新授权 epoch、进程重建不恢复）与 `ControlExecutorTest`（拒绝时零读取零动作、停止后无后续动作、未选第三 App、密码框过滤与禁止操作、截图开关/API/敏感窗口、窗口变化与快照失效、任务租约互斥、读取中过期、写超时结果未知、后台启动需人工、旧任务不能借用新授权、契约 fixture）。
- 真机/模拟器上的 NSD 发现、局域网私有 CA、跨网络原生中继、真实 FCM 送达与媒体编码组合需在具备对应环境的设备上补充实测；Android 无障碍跨应用任务、窗口截图、通知与锁屏失效、前后台切换与 Wi-Fi 换网需要 API 34+ 真机人工授权验收；低于 API 34 验证无截图路径，API 26 验证最低版本启动和降级；模拟器不能证明同网段 mDNS。应用 WebView 的真实 TLS/Cookie/WSS、IME/旋转与内置应用移动操作同样需真机验收（见 [`ACCEPTANCE.md`](ACCEPTANCE.md)）；未配置模型/Server/真机时仅在交付报告标注未验证，不视为通过。
- 实时协助新增 JVM 测试：`LiveSessionTest` 覆盖单调到期/权限分离/暂停与恢复不延长/插话递增回合/幂等有序清理/进程重建/人工接管/浏览器来源；`LiveFormPolicyTest` 覆盖控件分类/多语言提交拦截/参数与模式校验/隐式换行/页面来源/循环检测；`ControlExecutorTest` 新增 `shizuku+live` 显式绑定、旧请求拒绝、其他后端解绑不扰动、后端缺失/未就绪返回 `BACKEND_UNAVAILABLE` 且零读取；`ControlSessionTest` 覆盖新授权字段与后端就绪校验；Rust `mobile_control` / `cua::tests::live_*` 覆盖共享 fixture、旧桥兼容、独占租约争抢、工具子集、参数走私、重复 callId、单写并发、取消/暂停/撤销后晚到结果丢弃。真机三通道独立验收（关闭另两种通道）、真实 Shizuku/无线 ADB 辅助端、P0 帧源/表单语义探针、Realtime 直连、V1 性能与隐私负例、V2 网关仍未执行，详见 `ACCEPTANCE.md`。
- 远端设置与任务均作用于节点；请只使用隔离测试节点验收设置写操作。
