# Xgrass Chat iOS 原生客户端

独立 SwiftUI iPhone 客户端（iOS 17+，`com.xgrass.chat.ios`）。它与 Android 原生主线（`android/`）使用同一套 Harness / Server 协议。手机只作为远端节点遥控壳：Harness、工具、PTY、浏览器、CUA 与 Apps 运行时都运行在节点机器上。

## 目录结构

- `XgrassChat.xcodeproj`：共享 Scheme `XgrassChat`、Debug/Release 配置、App / 单元测试 / UI 测试三个 Target。
- `XgrassChat/App`：入口、`AppContainer` 依赖装配、`RootView` 覆盖层与通知路由。
- `XgrassChat/Core`：JSON、协议模型、SSE 解析、Keychain 安全存储、无重定向 HTTP/TLS 探测、Server API、Node API、RelayAccess、Bonjour 发现。
- `XgrassChat/Domain`：聊天归并/流式 reducer、用量计算、预览分类、受限 OOXML 解析、ZIP 限额读取。
- `XgrassChat/Data`：会话代次、聊天控制器、连接/账号/局域网/中继控制器、设置/任务/预览/应用仓库与控制器、推送与本地通知。
- `XgrassChat/UI`：主题、令牌、组件、聊天/抽屉/输入区、连接面板、12 个设置页、任务详情、预览、应用中心、单非持久 WKWebView 与 Tasks 桥。
- `XgrassChatTests`：读取仓库根 `contracts/v1/` 的 SSE/meta/通知契约样例及解码、归并、策略、预览解析测试。
- `XgrassChatUITests`：模拟器启动冒烟。

## 构建与测试（本机）

本机默认 `xcode-select` 指向 Command Line Tools，构建时显式指定 Xcode：

```bash
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
xcodebuild -project ios/XgrassChat.xcodeproj -scheme XgrassChat -list
xcodebuild -resolvePackageDependencies -project ios/XgrassChat.xcodeproj -scheme XgrassChat
xcodebuild build -project ios/XgrassChat.xcodeproj -scheme XgrassChat -configuration Debug \
  -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO
xcodebuild build -project ios/XgrassChat.xcodeproj -scheme XgrassChat -configuration Release \
  -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO
# 使用本机可用 iPhone 模拟器 UDID：
xcodebuild test -project ios/XgrassChat.xcodeproj -scheme XgrassChat -configuration Debug \
  -destination 'platform=iOS Simulator,id=<UDID>' CODE_SIGNING_ALLOWED=NO \
  -only-testing:XgrassChatTests -only-testing:XgrassChatUITests
```

也可用 `DEVELOPER_DIR=... xcrun simctl list devices available` 选择模拟器。

Swift Package Manager 依赖锁定在 `XgrassChat.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved`（Firebase iOS SDK 13.3.0，`FirebaseMessaging` 产品）；CI 先解析依赖并检查 lockfile 未变化。

## 配置与网络边界

| 项目 | Debug | Release |
|---|---|---|
| 默认 Server | `http://127.0.0.1:3100`（可在登录页覆盖，仅 Debug） | 仓库变量 `XGRASS_SERVER_URL`（源码占位 `https://chat-server.example.com`） |
| 明文 HTTP | 仅回环（`127.0.0.1` / `localhost` / `::1`），Info-Debug 的 `NSAllowsLocalNetworking` 仅用于本地开发 | 无 ATS 例外，`HarnessAPI`/`ServerAPI` 拒绝非 HTTPS |
| 证书 | 探测叶子证书，主机名/有效期/系统信任校验失败时要求逐地址显式确认 PIN；证书变化不得复用旧 Key | 同左；中继地址必须系统信任，WebView 从不受应用内 PIN 放宽 |
| Bundle ID | `com.xgrass.chat.ios` | 同左 |
| Entitlement | `aps-environment=development` | `aps-environment=production` |

- 所有账号/节点 API 都拒绝重定向；写请求单次发送不自动重试；错误区分 HTTP 状态与 `200 + ok:false`。
- 会话、账号 token、节点 Key、局域网绑定、手工节点、信任证书与本地偏好保存在 Keychain 单个条目（`AfterFirstUnlockThisDeviceOnly`），Log 不输出正文、令牌、票据或 Cookie。
- 节点 API 只在同源 `/api/` 路径附 Bearer；中继票据只发往严格匹配的 `https://<XGRASS_NODE_DOMAIN_SUFFIX>/n/<label>`，内存保存且单飞续期，不落盘；证书/身份/协议/鉴权失败不换路重试。
- 每次切换/断开节点递增 `generation` 并清除旧 SSE、预览缓存、应用 WebView/Cookie 与草稿、队列、弹层，迟到结果被丢弃。
- 聊天页顶部状态与左抽屉显示真实连接状态；向上阅读暂停跟随，距底约 140pt 出现回到底部按钮；审批/提问/计划审核替代输入区且不可重复提交。
- 预览：ImageIO/PDFKit/AVPlayer 受控媒体流；Markdown/HTML/SVG 源码切换与无脚本 WebView（清理 script/iframe/form/on* / javascript: 并注入 CSP）；DOCX/XLSX/PPTX 限制解压总量、条目、嵌套与行列/页数；未知格式仅用户主动导出/分享。
- 应用中心：列表/搜索/分类/诊断/启停/打开、刷新、关闭；仅一个非持久 WKWebView，关闭释放视图与 Cookie 但不停服；原生用无凭据专用客户端交换一次性票据，核对 Origin/路径/`xg_app_*` Cookie 后加载。仅受信内置 Tasks/Library/Knowledge 页面可经 `xgrassTasksNative` 桥操作原生任务详情，逐条校验主框架、securityOrigin、文档路径、活动态与 `(generation, openId)`。

## 推送（Firebase Messaging / APNs）

1. 在 Firebase 控制台为 iOS 应用（Bundle ID `com.xgrass.chat.ios`）下载 `GoogleService-Info.plist`，放到 `ios/XgrassChat/Resources/GoogleService-Info.plist`（已加入 `.gitignore`，不要提交），或由受保护发布环境通过 `IOS_FIREBASE_GOOGLE_SERVICE_INFO_PLIST_BASE64` 注入。
2. 在 Apple Developer 创建显式 App ID 并启用 Push Notifications；开发/分发描述文件与 APNs 认证密钥交给 Firebase 上传。
3. App 首次请求通知权限并注册 APNs；Firebase 配置存在时通过 `Messaging.messaging().token` 获取 **FCM 注册令牌**，上传 `POST /v1/devices`（`platform:"ios"`、`push_provider:"fcm"`）。未授权、无 Firebase 配置（缺 plist）、或模拟器无 APNs 时注册 `push_provider:"none"`，不会把 APNs token 冒充 FCM token 上传。注册冲突（409）只提示，不接管其他账号设备。
4. 设备偏好（回复完成/提醒到期/等待审批）在客户端与 Server `GET/PUT /v1/devices/{id}/notifications` 双向同步；旧设备默认全开。
5. 前台聚焦时抑制横幅；同一 `(kind, harness_id, event_id)` 去重；已启用远推的认领节点只由远推负责系统横幅，不再用 SSE 补发本地通知；跨节点通知只弹连接面板，不自动批准；冷启动校验账号与当前节点。
6. 通知数据只含 `{kind, harness_id, event_id}`；客户端文案通过 `Localizable.strings` 的 `XGRASS_CHAT_TITLE` / `XGRASS_CHAT_DONE` / `XGRASS_REMINDER_DUE` / `XGRASS_APPROVAL_WAITING` 本地化，服务端向 FCM 发送 `apns.payload.aps.alert` 的 `title-loc-key` / `loc-key`。

## TestFlight 手动发布

工作流 `.github/workflows/publish-ios.yml` 仅 `workflow_dispatch`，绑定受保护 Environment `ios-release`（需在仓库 Settings → Environments 配置必需审批人），不使用无签名包替代。

工程不提交 Apple Team ID；本机在 Xcode 里选团队即可，不要把 `DEVELOPMENT_TEAM` 写回 `project.pbxproj`。TestFlight 由工作流从 Secret 注入。

受保护环境 Secrets：

- `APPLE_TEAM_ID`
- `IOS_DISTRIBUTION_CERT_P12_BASE64`、`IOS_DISTRIBUTION_CERT_PASSWORD`（Apple Distribution 证书）
- `IOS_APP_STORE_PROVISIONING_PROFILE_BASE64`（App Store 分发描述文件，Bundle ID 必须为 `com.xgrass.chat.ios`）
- `APP_STORE_CONNECT_API_KEY_ID`、`APP_STORE_CONNECT_API_ISSUER_ID`、`APP_STORE_CONNECT_API_KEY_P8`
- `IOS_FIREBASE_GOOGLE_SERVICE_INFO_PLIST_BASE64`（Firebase 配置，`BUNDLE_ID` 必须匹配）

流程：校验输入版本与工程 `MARKETING_VERSION` 一致、新构建号大于当前 `CURRENT_PROJECT_VERSION` 并递增写入工程 → 校验 Release 无 ATS 例外、固定生产 Server、权限文案、隐私清单、`aps-environment=production`、Bundle ID、Firebase 配置 → 临时钥匙串安装证书与描述文件 → `xcodebuild archive`（手动分发签名、App Store Connect API 密钥） → 验签/entitlement/嵌入描述文件/隐私清单/Firebase plist → `-exportArchive` 导出 IPA 并核对内容 → 归档 dSYM artifact → `xcrun altool --upload-app` 上传 App Store Connect → `if: always()` 清除临时钥匙串、描述文件、p12、API Key、暂存 Firebase plist 与临时导出。失败即停止；不会降级为未签名构建。

上传后等待 Apple 处理，加入内部测试组，再用**非开发安装的 TestFlight 包**按 `docs/release-acceptance.md` 第 8 节完成生产验收。

## 已知限制与阻塞

- 本机无 Apple Developer 账号/分发证书/描述文件、无真实 Firebase `GoogleService-Info.plist`、无 APNs 真机环境；因此真实 APNs 送达、TestFlight 内部安装与生产推送均未验证（列为阻塞，不记为通过）。
- 应用内信任的私有证书不会放宽 WKWebView 的校验；中继下 Apps 的端到端加载/WS 仍需真实中继与双节点环境验证。
- `xcrun altool` 的可用性取决于所选 Xcode；若 CI runner 的 Xcode 移除该工具，发布步骤会失败并需改用受支持的 App Store Connect 上传方式，不得跳过上传或校验。
