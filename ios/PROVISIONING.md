# iOS 开通与签名（账号持有人）

本文件列出把 `com.xgrass.chat.ios` 接到真机、APNs 和 TestFlight 所需的外部步骤。仓库不保存证书、描述文件、API Key 或 `GoogleService-Info.plist`。未完成下列任一步时，对应真机/推送/内测项记为阻塞，不记为通过。

## 1. Apple Developer

1. 使用团队账号开通 Apple Developer Program 并接受协议。
2. Certificates, Identifiers & Profiles → Identifiers → 创建 **Explicit App ID** `com.xgrass.chat.ios`（不要用 Wildcard）。
3. 为该 App ID 启用 **Push Notifications**。
4. 创建 **Apple Distribution** 证书（p12 导出时设置密码）。
5. 创建 **App Store** 分发描述文件，绑定上述 App ID 与 Distribution 证书。
6. 在 Keys 创建 **APNs** 认证密钥（.p8），记下 Key ID；私钥只交给 Firebase，不入库。
7. 另建 **App Store Connect API Key**（App Manager 或更高），记下 Key ID、Issuer ID；.p8 只放入受保护 GitHub Environment `ios-release`。

## 2. App Store Connect

1. 新建 iOS App，Bundle ID 选择 `com.xgrass.chat.ios`，SKU 自定。
2. 填写出口合规：本应用 `ITSAppUsesNonExemptEncryption = false`（仅 HTTPS）。
3. 创建 **Internal Testing** 组并添加内部测试者（必须用非开发安装的 TestFlight 包验收）。
4. 隐私政策 URL、截图与分级在首次对外分发前补齐；内部测试可先用最少元数据。

## 3. Firebase

1. Firebase 控制台新建或选择项目，添加 iOS 应用，Bundle ID 必须为 `com.xgrass.chat.ios`。
2. 下载 `GoogleService-Info.plist`。本机调试放到 `ios/XgrassChat/Resources/GoogleService-Info.plist`（已 gitignore）；发布由 secret `IOS_FIREBASE_GOOGLE_SERVICE_INFO_PLIST_BASE64` 注入。
3. Project settings → Cloud Messaging → 上传 APNs 认证密钥（.p8 + Key ID + Team ID）。
4. 确认 Cloud Messaging API 对 Server 使用的服务账号可用。Server 通过 `XGRASS_FCM_PROJECT_ID` 与 `XGRASS_FCM_ACCESS_TOKEN` 或轮换文件 `XGRASS_FCM_ACCESS_TOKEN_FILE` 调用 FCM HTTP v1，不把 OAuth 令牌写入数据库。

## 4. 本机 Xcode 与真机

1. 构建命令显式指定 `DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer`，不要改全局 `xcode-select`。
2. 在 Xcode 为 Debug 选择开发团队后，用开发描述文件安装到真机。
3. 首次在真机上验证：本地网络权限弹窗、Bonjour 发现、私有证书确认、WKWebView 打开应用、通知授权。无 Firebase plist 时应注册 `push_provider: none`。

## 5. GitHub Environment `ios-release`

在仓库 Settings → Environments 创建 `ios-release`，开启 required reviewers，并添加：

| Secret | 用途 |
|---|---|
| `APPLE_TEAM_ID` | 团队 ID |
| `IOS_DISTRIBUTION_CERT_P12_BASE64` | Distribution 证书 p12 的 base64 |
| `IOS_DISTRIBUTION_CERT_PASSWORD` | p12 密码 |
| `IOS_APP_STORE_PROVISIONING_PROFILE_BASE64` | App Store 描述文件的 base64 |
| `APP_STORE_CONNECT_API_KEY_ID` | ASC API Key ID |
| `APP_STORE_CONNECT_API_ISSUER_ID` | ASC Issuer ID |
| `APP_STORE_CONNECT_API_KEY_P8` | ASC 私钥全文 |
| `IOS_FIREBASE_GOOGLE_SERVICE_INFO_PLIST_BASE64` | Firebase plist 的 base64 |

`publish-ios.yml` 在缺少任一项时失败，不会改用无签名包。临时钥匙串、描述文件、p12、API Key 与暂存 plist 在 `if: always()` 中删除。

## 6. 发布顺序

1. 先部署已通过 `cargo test --locked -p xgrass-server` 的 Server（iOS `aps.alert` 本地化字段、FCM 令牌文件轮换、设备通知偏好）。
2. 确认营销版本与 `ios/XgrassChat.xcodeproj` 的 `MARKETING_VERSION` 一致，构建号大于当前 `CURRENT_PROJECT_VERSION`。
3. Actions → **Publish iOS to TestFlight** → 输入版本与新构建号。
4. Apple 处理完成后加入内部测试组，用 TestFlight 安装包（不是 Xcode 开发安装）按 [`ACCEPTANCE.md`](ACCEPTANCE.md) 与 [`docs/release-acceptance.md`](../docs/release-acceptance.md) 第 8 节验收。失败则停止该构建，保留可用旧构建并递增构建号重发。
