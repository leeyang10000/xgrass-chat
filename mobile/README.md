# Xgrass Chat Mobile（React Native · Android / iOS）

> **暂停维护（Paused）**：按《原生 Android 回归与界面优化》计划，Android 主线已恢复为 [`android/`](../android/)（Kotlin + Jetpack Compose，`com.xgrass.chat`）。`mobile/` 的 RN Android/iOS 构建、测试与发布暂停，仅保留源码、测试、历史产物与 `mobile-v*` 标签，不再参与默认 CI 或 `publish-android.yml`；不要删除本目录，也不要恢复 RN 构建。仅聊天输入面板的视觉参考保留在 [`src/features/chat/ChatComposer.tsx`](src/features/chat/ChatComposer.tsx)。

`mobile/` 原为双端 React Native + TypeScript 客户端，Android `applicationId` 与 iOS `Bundle Identifier` 均为 `top.xgrass.chat`，可与原生 `com.xgrass.chat` 同装，不读写原生应用数据或凭据。

手机仍是远端节点的视图壳：`xgrass-harness`、Apps、Skills、MCP、PTY、Browser/CUA 及工作区始终运行在节点机器上。

## 技术栈与版本

- React Native `0.89.1`（官方社区 CLI 模板，Hermes，`newArchEnabled=true`）
- React `19.3.0`，TypeScript `6.0.3`（strict）
- pnpm `11.9.0`，`pnpm-lock.yaml` 锁定依赖；Node `>= 22.11`；`mobile/.npmrc` 使用 `node-linker=hoisted`，以便 Android Gradle 能解析 `node_modules/@react-native/codegen`；直接依赖 `hermes-compiler`（与 RN 0.89.1 对齐），Release 打包才能找到 `hermesc`
- 设计系统：`src/design/`（六套调色板 × 浅/深色、字号 12–20、系统字体缩放、中英文 i18n、SVG 图标、共有组件）
- 导航：`@react-navigation/native-stack` + `react-native-screens`；抽屉手势使用 `react-native-gesture-handler` / `react-native-reanimated`
- 存储/文件/分享：`react-native-keychain`（系统安全存储）、`@react-native-async-storage/async-storage`、`@react-native-documents/picker`、`react-native-share`
- 预览解析：纯 JS ZIP/Office 解析（`pako` 等），HTML/SVG 使用无网络沙箱
- Android：`minSdk 26`，`compileSdk 37`，`targetSdk 37`，`buildTools 36.0.0`，NDK `28.2.13676358`；Gradle `9.6.0` Wrapper（RN 模板默认 9.4.1 在本机下载超时，改用与仓库旧 Android 一致的缓存版本；见 `ACCEPTANCE.md` 偏差记录）；Kotlin/AGP 由 RN Gradle Plugin 对齐；`kotlin.jvm.target.validation.mode=warning`（autolink 库 Java 11 与本机 JBR 25/CI JDK 17 的 Kotlin target 不一致时不中断构建）；Windows 上 SDK CMake 自带 ninja 1.10.2 无法编译超长 codegen 路径，CI/本机构建需 ninja 1.12.1；OkHttp `4.12.0`
- iOS：`IPHONEOS_DEPLOYMENT_TARGET = 15.1`（RN 0.89 `min_ios_version_supported`），CocoaPods，Swift 5，Bundle ID `top.xgrass.chat`

## 目录

```text
mobile/
├─ android/            RN Android 壳、Gradle/Manifest/签名、Kotlin 原生模块
├─ ios/                RN iOS 壳、Podfile、Info.plist、Swift/ObjC 原生模块
├─ src/app/            RootApp、导航、AppServices、依赖装配
├─ src/design/         主题、i18n、图标、动效、公共组件
├─ src/core/           传输、SSE、模型、会话、聊天/连接/设置/应用/任务/预览/通知控制器
├─ src/platform/       XgrassNative 桥接与通知端口
├─ src/features/       connection / chat / settings / apps / preview 页面
└─ tests/              Jest 单测、组件测试、契约 fixtures 测试
```

## 常用命令

```bash
pnpm --dir mobile install --frozen-lockfile
pnpm --dir mobile typecheck
pnpm --dir mobile lint
pnpm --dir mobile test

# 开发服务器与运行
pnpm --dir mobile start
pnpm --dir mobile android    # 或仓库根 npm run mobile:android
pnpm --dir mobile ios        # 需要 macOS + Xcode + CocoaPods
pnpm --dir mobile ios:pods   # cd ios && pod install
```

Android 构建（Windows 示例）：

```powershell
$env:JAVA_HOME = 'C:\Program Files\Android\Android Studio\jbr'
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
cd mobile\android
.\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleRelease --no-daemon --console=plain
```

Debug 构建默认 Server 为 `http://127.0.0.1:3100`（`npm run android:reverse` / `adb reverse tcp:3100 tcp:3100`），仅 Debug 资源允许 `127.0.0.1` / `localhost` / `10.0.2.2` 明文；Release 固定 `https://chat-server.example.com` 且禁止明文。也可以手填本机 HTTPS 节点（需信任确认）。

## 原生能力桥（`NativeModules.XgrassNative`）

JS 侧契约在 `src/platform/nativeBridge.ts`；原生模块缺失时生产壳不可用原生网络/文件能力（测试注入 `MockTransport` / `FetchTransport`）。两端方法一致：

- Android：`android/app/src/main/java/top/xgrass/chat/XgrassNativeModule.kt`（`XgrassNativePackage` 注册），拆分 `NativeHttp.kt`、`NativeNotifications.kt`、`XgrassForegroundService.kt`、`NativeDiscovery.kt`、`NativeVoice.kt`、`NativePdf.kt`
- iOS：`ios/XgrassChat/XgrassNativeModule.swift` + Objective-C 导出 `XgrassNativeModule.m`；`AppDelegate.swift` 设置通知代理；`Info.plist` 含麦克风/语音识别/本地网络与 Bonjour 说明
- `getBuildInfo`：真实版本号/构建号/构建类型/服务器地址/稳定设备 ID（Android 持久化 `android-<uuid>`，iOS `ios-<uuid>`）
- `httpRequest` / `downloadFile` / `openSse` / `verifyTls`：OkHttp（Android）与 URLSession（iOS）实现；按节点证书 PEM 固定叶证书（仅信任指定证书，不关闭主机名校验）、拒绝重定向、SSE 字节块回传、下载大小上限与隔离缓存目录 `preview/`；写请求不自动重试。`verifyTls` 不携带任何凭据，失败时返回观察到的叶证书供信任确认页展示
- `readFileBase64` / `writeCacheFile` / `clearPreviewCache`：系统文件选择器与缓存隔离；退出/切节点清理
- `shareFile` / `shareText` / `copyToClipboard` / `pickFile`：文件只通过 FileProvider/系统分享面板导出隔离缓存内的文件
- 通知：Android 通知渠道、POST_NOTIFICATIONS、10 分钟原生去重、用户主动开启的 `dataSync` 前台服务（`onTimeout` 停止）；iOS `UNUserNotificationCenter` 授权、本地通知、前台抑制、点击回传（`XgrassNotificationTap`），冷启动通过 `getPendingNotificationTap` 消费
- 局域网发现：Android NSD（`_xgrass-harness._tcp.`，Android 13+ `NEARBY_WIFI_DEVICES`、网络回调、多播锁）；iOS Bonjour（`NetServiceBrowser`，Info.plist 声明 `_xgrass-harness._tcp`）。只发现线索，不发送 Key
- 语音：Android `SpeechRecognizer`（RECORD_AUDIO 权限，结果只回填草稿，不自动发送）；iOS `SFSpeechRecognizer` + `AVAudioEngine`
- PDF：Android `PdfRenderer`，iOS PDFKit；`pdfPageInfo`/`pdfRenderPage` 按需渲染，限制前 300 页、单页像素和内存
- WebView 隔离：`setWebViewCookies` / `clearWebViewData` 使用系统 `CookieManager` / `WKHTTPCookieStore` + 站点数据清理

## Server / 契约变更

- `crates/xgrass-server/src/api.rs`：`client: "ios"` 与 `X-Xgrass-Client: ios` 走可撤销 Bearer session（不回退为 `android`/`desktop`）
- `crates/xgrass-server/src/store.rs`：`POST /v1/devices` 接受 `platform: "android" | "ios"`；通知 fan-out 查询同时包含两端设备
- `crates/xgrass-server/src/push.rs`：Android 经 FCM 发 data-only 关闭信封；iOS 经 FCM/APNs 发通用本地化 alert（`XGRASS_CHAT_TITLE` + `XGRASS_CHAT_DONE`/`XGRASS_REMINDER_DUE`/`XGRASS_APPROVAL_WAITING`）和同一 `{kind,harness_id,event_id}` 信封，不含聊天正文/命令/文件/密钥
- `contracts/v1/devices_register_ios_request.json` / `devices_register_ios_response.json` 与 `contracts/v1/README.md` 已同步
- `crates/xgrass-host/src/router.rs` + `crates/xgrass-core`：工作区技能创建支持可选 `description` / `content`（与图 40 对齐）

## 构建、签名与发布（历史记录）

- 根目录 `mobile:*` 脚本已移除；仓库根仅保留 `android:reverse`。本目录仍可用 `pnpm --dir mobile …` 作为历史参考，**不再进入默认 CI 或 `publish-android.yml`**。
- Android 签名：`ANDROID_KEYSTORE_FILE` / `ANDROID_KEYSTORE_PASSWORD` / `ANDROID_KEY_ALIAS` / `ANDROID_KEY_PASSWORD`（后一个缺省同 store 密码）。未配置时 release 使用 Android debug keystore，产物必须视为**测试产物**，不得当正式上架包
- iOS 签名：证书/描述文件由 macOS/Xcode 另行注入；历史 CI 曾验证 Pods 与无签名模拟器构建
- 当前默认 CI 的 `android` job 与 `publish-android.yml` 均从 [`android/`](../android/) 构建原生客户端，产物标签为 `android-v<versionName>`（`xgrass-chat-android-<versionName>.apk`）；历史 `mobile-v*` 保留不删、不覆盖
- 原生主线为 `android/`（`com.xgrass.chat`）；本目录仅保留源码、测试、历史产物与标签

## 已知偏差与未验证项（详见 `ACCEPTANCE.md`）

- 当前开发机为 Windows：无 Xcode/CocoaPods，iOS 原生 Swift/Pods 编译与真机路径**未实测**；仅通过 TypeScript/Jest 与静态配置检查
- 真实 Android 设备/模拟器、私有 CA 节点、MySQL 8.4 集成、真实 FCM/APNs、真机性能与双端截图/录屏**未验证**（属环境阻塞/需人工验收）
- Tasks 桥来源校验：Android 复用 `react-native-webview` 的 `WebMessageListener`（原生回调提供 `sourceOrigin`，经 `nativeEvent.url` 传入校验）；iOS/旧 WebView fallback 没有暴露原生 frame sourceOrigin，依赖主文档 URL/路径校验 + 受控内置应用；同源 iframe 场景须在真机安全验收中复核
- 媒体预览当前通过带鉴权的 `/api/attachment` 下载到隔离缓存后本地播放（未直接向系统播放器暴露节点 `Range/206` 流式 URL）；原生下载层支持 Range 请求头透传，整文件下载限制按调用方传入
- 远端推送：Server 契约与 payload 已实现；移动端默认不包含 Firebase SDK/google-services 配置，按 `push_provider: "none"` 注册，设置页如实显示“未配置”。接入真实 FCM/APNs 后需在真机验证 token 更新、账号退出解绑、锁屏/冷启动点击
- 技能创建字段与新 Host 逻辑已加，但完整 Host 测试集/真实节点写操作未在本机全量执行
