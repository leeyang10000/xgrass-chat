# Xgrass Chat Mobile 验收记录（进行中，诚实边界）

日期：2026-12-27。本文件按计划图 59 的交付格式记录 A–J 模块的改动、已实现内容、证据、未验证项与偏差。**“已实现但未实测”不等于通过；环境阻塞不写成通过。**

## 1. 环境实测

- 主机：Windows 11，工作目录 `D:\Projects\xgrass-chat`
- Node `24.14.0`，pnpm `11.9.0`
- JDK：Android Studio 自带 JBR 25（`C:\Program Files\Android\Android Studio\jbr`）
- Android SDK：`C:\Users\Administrator\AppData\Local\Android\Sdk`；已安装 `platforms;android-37.0`、`build-tools;36.0.0`、`platform-tools`、emulator/system-images；**未发现 NDK/CMake/adb 在 PATH**
- Xcode / CocoaPods / macOS：不可用（Windows）
- MySQL 8.4 / Docker：未启动验证；Server MySQL ignored 测试未执行
- 真机设备、私有 CA 节点、测试账号、FCM/APNs 凭据：不可用

## 2. 本次实际执行的命令与结果

| 命令 | 结果 |
|---|---|
| `pnpm --dir mobile typecheck` | 通过（TS strict，无错误） |
| `pnpm --dir mobile lint` | 通过：`0 errors, 91 warnings`（warning 为未使用变量/依赖提示等） |
| `pnpm --dir mobile test` | 通过：8 suites / 79 tests（contracts、core、archive/office、serverHarness、chat、appsPreviewNotifications、connection、components） |
| `cargo test --locked -p xgrass-server --lib` | 通过：64 passed / 0 failed / 7 ignored（MySQL 8.4） |
| `cargo test --locked -p xgrass-server --test api` | 默认用例通过：2 passed / 8 ignored（contract fixtures 与 CLI；MySQL ignored） |
| `cargo test --locked -p xgrass-core skills::tests::template_creation_writes_a_loadable_skill` | 通过（新增 description/content 创建测试；全套 core 未重跑） |
| `cargo test --locked -p xgrass-host --test app_proxy` | 通过：3 passed / 0 failed（因 Host 修改按图 56 追加） |
| `pnpm --dir ui test` | 通过：418 tests / 0 failed |
| `pnpm --dir ui build` | 通过（Vite 构建成功） |
| `npm run test:builtin-apps` | 通过：66 tests / 0 failed |
| Android Gradle 构建 | 见 §7：本机 `:app:lintDebug`、`:app:assembleDebug`、`:app:assembleRelease` **通过**（代理 `http://127.0.0.1:7890` 仅用于本机下载；产物为测试签名 APK，未装设备） |
| iOS Pods / 模拟器构建 / 真机 | **未执行（环境阻塞：Windows 无 Xcode/CocoaPods）** |
| 真机视觉/录屏/性能/无障碍 | **未执行（缺少设备与双端环境）** |

## 3. 模块交付（图 01–59）

### A · 工程脚手架、协作边界（图 01–02）
- 改动：`mobile/` 新建 RN 0.89.1 + React 19.3 + TS strict 工程；`mobile/package.json`、`pnpm-lock.yaml`、`tsconfig.json`、`app.json`、`index.js`、`App.tsx`、`babel.config.js`、`metro.config.js`、`.eslintrc.js`；`mobile/android/`、`mobile/ios/` 原生壳；根 `package.json` 增加 `mobile:*` 脚本并保留 `android:reverse`；根 `README.md` 增加移动端入口；`android/README.md` 顶部仅加 Deprecated 说明，未改旧业务代码/测试/历史。
- 已实现：Android `applicationId=top.xgrass.chat`、iOS Bundle ID `top.xgrass.chat`、minSdk 26、iOS 15.1、Debug/Release 分离；旧 `com.xgrass.chat` 不参与默认 CI/新版发布。
- 证据：`mobile/README.md`；`pnpm --dir mobile typecheck`；文件清单；CI/发布工作流更新（`ci.yml`、`publish-android.yml`）。
- 偏差：Gradle Wrapper 从模板 9.4.1 调整为 9.6.0（本机下载 9.4.1 超时，9.6.0 已缓存且与旧 Android 一致）；添加 `@react-native/gradle-plugin@0.89.1` 为 devDependency 以便 pnpm 正确解析 Gradle included build。
- 未验证：RN CLI `pod install`/Xcode 构建；真实设备运行。

### B · 统一设计系统与交互（图 03–09）
- 改动：`mobile/src/design/{tokens,ThemeProvider,i18n,motion,icons}.tsx|ts`；`design/components/{Screen,TopBar,Controls,Field,SettingRow,Feedback,AppText,useUnsavedGuard}.tsx`。
- 已实现：六色调色板 × 浅/深、字号 12–20、系统字体缩放、中英双语、SVG 线性图标、动效常量/减少动态、Screen/TopBar/IconButton/Button/Field/SettingRow/SegmentedChoice/StatusLabel/Notice/Sheet/ConfirmDialog/FileRow/EmptyState 等；无硬编码散落颜色（统一走主题）。
- 证据：`tests/components.test.tsx`（按钮禁用/提交态、字段错误/密码切换、分段开关、对话框/Sheet、主题字体缩放）。
- 未验证：真实设备截图对比、读屏 TalkBack/VoiceOver、横屏/窄屏大字体人工矩阵、系统分享/键盘视觉验收。

### C · 双端传输、平台接口、iOS 登录/设备/推送契约（图 10–11）
- 改动：`mobile/src/core/{url,json,bytes,sse,transport,models,errors,x509,serverClient,relay,harnessClient,session,connectionController,settingsRepository}.ts`；`mobile/src/platform/nativeBridge.ts`；原生实现 `NativeHttp.kt`/`XgrassNativeModule.kt`、`XgrassNativeModule.swift`/`.m`；Server `crates/xgrass-server/src/{api,store,push}.rs`；契约 `contracts/v1/devices_register_ios_{request,response}.json`、`contracts/v1/README.md`、`crates/xgrass-server/tests/api.rs`。
- 已实现：`client: "ios"`/`X-Xgrass-Client: ios` 返回 Bearer session 且不混为 Android；设备注册接受 `android|ios`；fan-out 查询含两端设备；iOS push payload 走 APNs alert + 通用本地化 key + 关闭信封；TLS 证书 PEM 解析/固定/校验返回叶证书；OkHttp/URLSession 网络桥、SSE 字节流、文件下载、无重定向、上行写入不重试；URL/Origin/中继校验。
- 证据：`mobile/tests/contracts.test.ts`、`core.test.ts`、`serverHarness.test.ts`；Rust `push::tests::fcm_sender_posts_v1_data_only_message_and_classifies_responses`（含 iOS APNs payload 断言）、`api.rs` 设备校验与 `contract_fixtures_match_server_wire_shapes`（含 iOS fixture）。
- 未验证：真实 TLS 私有 CA 握手与证书展示（Jest 使用 MockTransport/TLS mock）；真实 iOS URLSession 固定证书实现未编译；MySQL 集成未运行。

### D · 连接门禁、账号、节点、局域网与信任（图 12–18）
- 改动：`mobile/src/core/{connectionController,lanDiscovery,accountDeviceSelector,secureStore}.ts`；`mobile/src/features/connection/*`（Launch/Login/Register/AccountDevices/OtherConnections/ManualConnect/KeyEntry/TrustConfirm/Auth/CreateKey）；原生发现 Android NSD/iOS Bonjour。
- 已实现：恢复会话、登录/注册/退出、设备选择、已认领节点（LAN 优先/中继回退/手动地址）、局域网发现合并/防抖/去重/冲突/权限/网络状态、信任确认与证书绑定、Keychain/AsyncStorage 存储、Debug 仅本机 HTTP / Release 强制 HTTPS。
- 证据：`tests/connection.test.ts`（账号/节点/绑定/信任/退出）、`tests/core.test.ts`（LAN 规则/URL/证书）、`tests/components.test.tsx`（设计组件交互）。
- 未验证：真实 NSD/Bonjour 多播网络、真实私有 CA/HTTPS 节点、iOS 本地网络权限弹窗、真机重连/切网/续票。

### E · 对话、流式、审批/提问/计划（图 19–29）
- 改动：`mobile/src/core/{chatController,chatDomain,markdown,turnActions,taskRepository,models}.ts`；`mobile/src/features/chat/*`（ChatScreen/ChatDrawer/ChatComposer/ChatPanels/TurnComponents/MarkdownView/TaskDetailScreen/FullTextScreen）。
- 已实现：历史游标合并与实时快照、SSE 流式重连/鉴权停止、思考/工具/过程折叠、任务卡/任务报告、审批一次提交与错误保留、提问单选/多选/自定义、计划评审与反馈、排队/插话/停止/压缩/计划模式、Markdown 表格/列表/代码折叠/长代码截图预览、文件和语音入口（系统支持时）、上下文占比、消息分享/复制/全文。
- 证据：`tests/chat.test.ts`（reducer/历史/审批并发/任务提取/停止等）、`tests/components.test.tsx`（审批/提问/计划面板、MarkdownView、MessageRow、ChatComposer）。
- 未验证：真实节点 30 秒长流式/1000 条历史性能与滚动；真机键盘/输入法中文组合；语音真机识别；截图/录屏。

### F · 远端设置 12 入口与本地偏好（图 30–42）
- 改动：`mobile/src/features/settings/*`（SettingsScreen 及 12 个入口页）；`mobile/src/core/{settingsRepository,settings}.ts`；Host/Core 技能创建字段扩展 `crates/xgrass-core/src/{skills.rs,chat.rs}`、`crates/xgrass-host/src/router.rs`。
- 已实现：外观（本地即时生效并同步节点）、模型/提供商/Worker 模型、搜索、通用与节点权限、浏览器、桌面/CUA、代理、技能（含新建说明/内容）、MCP 增改启停删除与传输切换、通知、关于与诊断；设置写失败保留草稿/回滚提示。
- 证据：`tests/components.test.tsx`（外观切换/字号/色板、通知本地设置）；`tests/settings` 逻辑在 `core.test.ts`/`connection.test.ts` 覆盖；`cargo test -p xgrass-core skills::...` 通过；`app_proxy` 3 passed。
- 未验证：隔离节点上逐项真实读写/失败回滚、真实 MCP/技能/浏览器/CUA 接口联调。

### G · 应用中心与单活动应用 WebView（图 43–46）
- 改动：`mobile/src/core/{apps,appsController,tasksBridge}.ts`；`mobile/src/features/apps/{AppsScreen,AppViewerScreen}.tsx`；平台 `clearWebViewData`/`setWebViewCookies`；Android/iOS 原生实现。
- 已实现：应用列表/分类/搜索/启动/停止/诊断；一次性 `apps/open` → 专用无凭据 exchange → 校验路径与 Cookie 后加载；单活动 WebView 生命周期、`(generation, openId)` 失效、串行清理 Cookie/站点数据、失败/超时提示；内置 Tasks 桥消息校验（origin/文档路径/代次/active/ready/focusSeq 去重）；Android 使用 `WebMessageListener` 提供的 sourceOrigin（经 `nativeEvent.url`）。
- 证据：`tests/appsPreviewNotifications.test.ts`（控制器 A→B 快切/Worker 去重/关闭超时/路径与 Cookie/任务桥）；`tests/contracts.test.ts`；`npm run test:builtin-apps` 66 passed。
- 偏差/未验证：iOS/旧 WebView fallback 无原生 frame sourceOrigin 字段，依赖主文档 URL 校验 + 受控注入；同源 iframe 场景与真实 HTTPS/WSS/Cookie/WKWebView/Android System WebView 待真机验证；私有 CA 失败提示待真机。

### H · 文件与媒体预览（图 47–53）
- 改动：`mobile/src/core/{previewKind,previewRepository,previewSandbox,archive,office,x509}.ts`；`mobile/src/features/preview/*`（PreviewScreen/ImageViewer/MediaViewer/PdfViewer/OfficeViews）；原生文件/PDF 桥。
- 已实现：统一 PreviewSource（待发/节点/内联/外链 HTTPS 图）；权限/大小检查、隔离缓存、代次取消；图片缩放/平移/双击复位/旋转适配；音视频本地缓存播放（整文件下载）；PDF 目录/缩略图/跳页/缩放/按需渲染前 300 页；DOCX/XLSX/PPTX 纯 JS 解析；文本/Markdown/HTML/SVG 预览（HTML/SVG 无网络 sandbox CSP）；ZIP 目录只读与 TAR/TGZ 元数据；不支持格式说明与安全分享。
- 证据：`tests/archiveOffice.test.ts`、`appsPreviewNotifications.test.ts`（待发零上传、外链零凭据 25MiB 限制、节点下载隔离/代次、HTML/SVG 沙箱）；`core.test.ts`（预览类型）。
- 偏差/未验证：媒体未做节点 Range/206 边下边播（本地下载后播放）；PDF/Office 真实大文件/低内存/旋转/嵌套返回未真机验收。

### I · 通知、后台与点击（图 54–55）
- 改动：`mobile/src/core/notificationController.ts`、`src/platform/notificationPort.ts`、`src/features/settings/NotificationsScreen.tsx`、`RootApp.tsx` 通知点击/推送事件；Android `NativeNotifications.kt` + `XgrassForegroundService.kt`；iOS `XgrassNotificationDelegate` + `UNUserNotificationCenter` 逻辑；Server push 与契约更新。
- 已实现：权限状态/按需请求、三种类型开关、10 分钟去重（JS + 原生）、前台无遮挡抑制、Android 用户主动开启 dataSync 前台服务及 `onTimeout` 停止、iOS 本地通知/点击/冷启动 pending tap、安全点击路由（同账号同节点会话有效回聊天同步，否则连接面板）、远程推送关闭信封去重。
- 证据：`tests/appsPreviewNotifications.test.ts`（通知权限/去重/点击决策/前台抑制/退出停止前台服务）、`components.test.tsx`（通知设置切换）；Rust `push.rs` iOS/Android payload 单测；Android 原生通知代码审阅。
- 未验证：Android 13+ 真机权限弹窗、锁屏/退后台/强制停止、真实 FCM、iOS APNs/FCM 配置与锁屏/冷启动、真机通知点击。默认无 Firebase 配置按 `none` 注册，设置页显示“未配置”。

### J · 集成、CI、发布与交接（图 56–59）
- 改动：`.github/workflows/ci.yml`（Android 转 `mobile/` + 新增 iOS 无签名模拟器 job）、`.github/workflows/publish-android.yml`（`mobile/`、`top.xgrass.chat`、tag `mobile-v<version>`、测试签名标注、独立产物名）、根 `README.md`/`package.json`/`android/README.md`、`mobile/README.md`、本文件、`contracts/v1/README.md`。
- 已实现：手动 CI/发布路径、旧 `android/` 不再参与默认 CI/新版发布、签名环境变量与未配置 debug-keystore 测试产物说明、旧标签/历史不覆盖。
- 证据：见 §2 命令结果与 §7 APK；CI 文件与文档；js 测试 79、Rust server/api/核心技能/app_proxy 3 passed、UI 418、内置应用 66。本机 Android lint + Debug/Release APK 已构建。
- 未验证/环境阻塞：iOS CI job 与 Xcode 构建未执行；真实 Android/iOS 设备视觉矩阵（图 57）、双端录屏、图 58 性能与端到端真机验收、人工发布确认、MySQL 8.4 集成、Docker 冒烟均未执行。**不得据此宣称完整迁移验收通过。**

## 4. 未验证 / 环境阻塞汇总（最短复测步骤）

1. **Android 装机**：本机已产出 Debug/Release APK（§7）。下一步在模拟器/真机 `adb install` 后走图 57 路径；Windows 构建需 ninja ≥ 1.12.1（CI 已自动替换 SDK 自带 1.10.2）。
2. **iOS 构建**：在 macOS 执行 `cd mobile/ios && pod install`，打开/构建 `XgrassChat.xcworkspace`（模拟器 + 真机签名归档）；当前 Swift 代码未经过编译器验证，可能需要修正 API/签名细节。
3. **真机双端第 5 节路径**：按图 57 录制 `恢复连接 → 流式回答中上滑 → 抽屉与设置 → 返回原位置 → 任务 → 文件 → 连续返回`，并用虚构数据截取图 13/14/20/22/25/28/30/32/43/44/49/54 交集及窄屏大字/深色英文/横屏键盘/长文件名。
4. **安全/网络真机**：私有 CA 节点信任/拒绝、固定证书变更、中继远程访问、Apps Cookie/WSS 清理、Tasks 桥同源 iframe 攻击面、外链图片零凭据。
5. **通知真机**：Android 13+ 权限/渠道/前台服务超时停止；iOS APNs/FCM 配置与 token 更新、退出解绑、锁屏/冷启动点击去重。
6. **性能**：Release 真机预热后三次，1000 条混合历史 + 30s 流式，记录设备/系统/刷新率/P95/慢帧比例；当前无数据。
7. **MySQL 8.4**：设置 `XGRASS_TEST_MYSQL_ADMIN_URL` 运行 `cargo test --locked -p xgrass-server mysql_ -- --ignored --test-threads=2` 与 Host sync ignored；本次未执行。

## 5. 偏差记录

- **Gradle Wrapper 9.6.0**（非模板 9.4.1）：本机下载 9.4.1 超时；9.6.0 与旧 Android 缓存一致。CI 仍用 wrapper 指定版本，需确认服务器下载/缓存可用。
- **pnpm hoist + hermes-compiler**：RN 模板默认 npm；本仓库用 pnpm。`node-linker=hoisted`、直接依赖 `@react-native/codegen` 与 `hermes-compiler@260318099.0.9`，否则 Gradle/Hermesc 解析失败。
- **Windows ninja 1.12.1**：CI `ci.yml` / `publish-android.yml` 在 SDK CMake 3.22.1 之后把 ninja 换成 1.12.1，否则 Release 新架构 codegen 路径超过 260 字符。本机同样替换了 `%ANDROID_HOME%\cmake\3.22.1\bin\ninja.exe`（SDK 原文件备份为 `ninja.exe.sdk`，不入库）。
- **Tasks 桥源校验**：Android 通过 RN WebView 的 WebMessageListener 得到 `sourceOrigin`（JS `nativeEvent.url`），iOS/fallback 无原生 sourceOrigin，仅做文档 URL/路径/代次校验；属于平台能力差异，需真机安全复核。
- **媒体预览**：整文件鉴权下载后本地播放，未直接流式使用节点 Range/206；若需边下边播/拖动断点，需扩展原生桥暴露带鉴权本地代理或媒体播放器。
- **远端推送**：未集成 Firebase SDK/google-services.json；默认 `none` 并如实展示未配置，Server 侧 FCM/APNs 代码与契约就绪但真实送达未验证。
- **语音**：依赖系统识别服务/权限，真机未验证；Android 识别单次语句，结果仅回填草稿不自动发送。
- **旧 android/**：仅 `android/README.md` 顶部加 Deprecated 声明；业务代码、测试、历史未改。

## 6. 图号证据索引（实现位置）

| 图 | 实现位置（主要） | 验证类型 |
|---|---|---|
| 01–02 | `mobile/` 全目录、`README.md`、`package.json`、CI | 文件/脚本/typecheck/lint/test |
| 03–09 | `mobile/src/design/**`、`tests/components.test.tsx` | 组件测试（视觉未实测） |
| 10–11 | `mobile/src/core/{transport,sse,serverClient,harnessClient}.ts`、`platform/nativeBridge.ts`、原生 Http、Server api/store/push、contracts fixtures | 单测 + 契约 fixtures + Rust 单测；真机未测 |
| 12–18 | `features/connection/**`、`core/connectionController.ts`、`lanDiscovery.ts`、原生发现 | 控制器单测；真机网络/CA 未测 |
| 19–29 | `core/chat*`、`features/chat/**` | reducer/控制器/组件测试；性能/键盘真机未测 |
| 30–42 | `features/settings/**`、`core/settingsRepository.ts`、Host 技能接口 | 组件/逻辑测试 + Rust 技能测试；隔离节点写操作未测 |
| 43–46 | `core/apps*`、`tasksBridge.ts`、`features/apps/**`、原生 WebView cookie 函数 | 控制器/桥单测 + 内置应用 66 测试；WebView 真机未测 |
| 47–53 | `core/preview*`、`archive.ts`、`office.ts`、`features/preview/**`、原生 PDF/文件 | 单测 + Office/archive 测试；大文件/真机未测 |
| 54–55 | `core/notificationController.ts`、`features/settings/NotificationsScreen.tsx`、原生通知、Server push | 单测 + Server push 单测；真实推送未测 |
| 56–59 | CI/发布工作流、文档、本文件 | 已执行命令见 §2；iOS/真机/性能见 §4 |

## 7. Android 原生构建记录

命令（本机，`JAVA_HOME` = Android Studio JBR 25，`ANDROID_HOME` = `%LOCALAPPDATA%\Android\Sdk`，HTTP 代理 `http://127.0.0.1:7890` 仅用于依赖下载，未写入仓库）：

```
cd mobile/android
.\gradlew.bat :app:lintDebug :app:assembleDebug :app:assembleRelease --no-daemon
```

| 任务 | 结果 |
|---|---|
| `:app:lintDebug` | 通过（`Wrote HTML report to .../lint-results-debug.html`；`abortOnError=true`） |
| `:app:assembleDebug` | 通过；`mobile/android/app/build/outputs/apk/debug/app-debug.apk`（约 231 MiB，四 ABI Debug） |
| `:app:assembleRelease` | 通过；`mobile/android/app/build/outputs/apk/release/app-release.apk`（约 90 MiB，四 ABI；无 `ANDROID_KEYSTORE_FILE`，debug keystore 测试签名） |
| 安装到模拟器/真机并启动 | **未执行** |
| iOS `pod install` / `xcodebuild` | **未执行（Windows）** |

构建过程中修复并记入仓库的问题（均有对应文件，不是“跳过测试”）：

1. pnpm 默认隔离布局导致 Gradle 找不到 `@react-native/codegen` → `mobile/.npmrc` `node-linker=hoisted`，并把 `@react-native/codegen` 列为直接依赖。
2. AGP 9 对 autolink 库 Java 11 / Kotlin 本机 JDK 25 的 JVM target 校验 → `kotlin.jvm.target.validation.mode=warning`。
3. `XgrassNativeModule` `onActivityResult` 签名与 RN 0.89 `BaseActivityEventListener` 不一致 → 参数改为非空 `Activity`。
4. SDK 自带 CMake 3.22.1 的 ninja **1.10.2** 在 Windows 上拒绝超过 260 字符的 object 路径（gesture-handler codegen）→ 本机/CI 将 ninja 升级为 **1.12.1**（`LongPathsEnabled=1` 仍不够，必须换 ninja）。
5. Release Hermes 编译找不到 `hermesc` → 直接依赖 `hermes-compiler@260318099.0.9`（与 RN 0.89.1 对齐），hoist 到 `node_modules/hermes-compiler`。

**结论**：Android lint + Debug/Release APK 在本机构建成功，属于“已实现并验证（构建）”。未装机、未做图 57 视觉矩阵、未做图 58 性能，不得宣称完整迁移验收通过。
