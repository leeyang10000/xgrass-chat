# iOS 客户端验收与交接记录

日期：2026-12-27。验收基于本仓库当前工作树；未推送、未部署、未使用生产凭据。账号持有人步骤见 [`PROVISIONING.md`](PROVISIONING.md)。

## 构建与自动化测试

环境：

- macOS，Xcode 27.3（`DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`；默认 `xcode-select` 仍指向 Command Line Tools，构建不改全局配置）
- 模拟器运行时 iOS 26.5 已安装；最低部署版本 iOS 17.0
- Swift Package Manager 锁定 Firebase iOS SDK 13.3.0（`FirebaseMessaging`）

| 命令 | 结果 |
|---|---|
| `xcodebuild -resolvePackageDependencies -project ios/XgrassChat.xcodeproj -scheme XgrassChat` | 解析 Firebase iOS SDK 13.3.0 及传递依赖；与入库 `Package.resolved` 对齐 |
| `xcodebuild build ... -configuration Debug -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO` | `** BUILD SUCCEEDED **`；Debug Server `http://127.0.0.1:3100`，含 `PrivacyInfo.xcprivacy` |
| `xcodebuild build ... -configuration Release ... CODE_SIGNING_ALLOWED=NO` | `** BUILD SUCCEEDED **`；Release Server 源码占位 `https://chat-server.example.com`（发布由 `XGRASS_SERVER_URL` 注入），无 ATS 例外 |
| `xcodebuild test ... -only-testing:XgrassChatTests`（iPhone 17 Pro 模拟器 iOS 26.5） | 35 tests / 0 failures |
| `xcodebuild test ... -only-testing:XgrassChatUITests` | 1 test / 0 failures：冷启动连接页可见 |
| `cargo test --locked -p xgrass-server --lib` | 66 passed / 0 failed / 7 ignored |
| `cargo test --locked -p xgrass-server --test api`（默认） | 2 passed / 8 ignored；契约含 `devices_notifications_*.json` |
| 真实 MySQL 8.4 ignored / 真机签名 / 真实 APNs / TestFlight | **未执行（阻塞）**：无 Apple 团队、无 Firebase plist、无分发证书 |

## 对照 Android 的交付范围

- 工程：独立 `ios/XgrassChat.xcodeproj`，共享 Scheme，Debug/Release，App / 单元测试 / UI 测试 Target，Bundle ID `com.xgrass.chat.ios`。
- 连接：手填 HTTPS、Bonjour `_xgrass-harness._tcp`、账号认领（LAN 优先、原生中继回退）、Keychain 隔离凭据、逐 origin 证书 PIN。
- 聊天：SSE、历史归并、审批/提问/计划审核、压缩、语音回填、附件（20 MiB）、generation 切换清理。
- 设置：鉴权、外观、模型、搜索、通用、浏览器、桌面、代理、技能、MCP、后台提醒、关于。
- 任务 / 预览 / Apps：只读任务详情、图片/PDF/音视频/Office/文本、单非持久 WKWebView 与 Tasks/Library/Knowledge 桥。
- 推送：Firebase Messaging + APNs；无配置时 `push_provider: none`；三类开关同步 `GET/PUT /v1/devices/{id}/notifications`。

## 未验证项（阻塞，不记通过）

- Apple Developer / App Store Connect / Firebase / 真机签名与 APNs 送达。
- TestFlight 内部测试者安装与生产推送闭环。
- 真实双节点 LAN 私有 CA、跨网中继、WKWebView WSS、语音拒权与低内存 Office 的人工真机验收。
- GitHub Actions `ios` job 与 `publish-ios.yml` 的远程运行（本机只跑等价命令与静态检查）。

未收集或打印任何真实账号密码、节点 Key、会话票据、Cookie 或能力 URL；测试数据全部为虚构值。
