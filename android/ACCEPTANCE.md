# Android 客户端验收与交接记录

日期：2026-12-21。验收基于本仓库当前工作树；未推送、未部署、未使用生产凭据。

## 构建与自动化测试

环境：

- Windows 11，JDK：Android Studio 自带 JBR 25（`JAVA_HOME=C:\Program Files\Android\Android Studio\jbr`）
- Android SDK：`compileSdk 37`、`minSdk 26`、`targetSdk 35`、build-tools 36.0.0
- Gradle 9.6.0 Wrapper、AGP 9.5.1、Kotlin 2.2.10、Compose BOM 2025.10.00
- 模拟器：`Medium_Phone_API_35-ext15`（1080×2400，420 dpi，API 35），无 Google/Firebase 私有配置

| 命令 | 结果 |
|---|---|
| `cd android && .\gradlew.bat :app:testDebugUnitTest :app:lintDebug :app:assembleDebug` | 通过（51 个单元测试，0 失败；lintDebug 0 errors；APK 已生成） |
| `cargo test --locked -p xgrass-server` | 通过：13 unit + 2 API contract，9 ignored MySQL 未运行 |
| `cargo test --locked -p xgrass-host` | 通过：22 unit + contract/http/sync/frp/app_proxy 测试，2 ignored MySQL 未运行 |
| `cargo test -p xgrass-core task_preview_returns_metadata_and_child_messages` | 通过 |
| `pnpm --dir ui test` | 通过：275 tests，0 failed |
| `cargo fmt --all -- --check` | 未通过：仓库既有未格式化文件（`xgrass-app/gateway.rs`、部分 `xgrass-core`/`xgrass-harness`、`xgrass-host/cli.rs`、`xgrass-server/frp.rs`、`src-tauri/src/lan.rs` 等）在本次改动之前即存在；本次新增/修改的 Rust 文件已用 `rustfmt --edition 2021 --config skip_children=true --check` 单独验证 |

未运行：

- `connectedDebugAndroidTest`：当前工程没有设备专用 instrumentation 用例，改为在模拟器上人工安装、点击与截图走查。
- `cargo test ... -- --ignored`（MySQL 8.4）：本机 Docker daemon 不可用，无法提供隔离 MySQL；新增的设备/通知 MySQL 集成测试已编译但未执行。
- 真实 FCM 送达、真实 GMS 设备、真实局域网 Wi-Fi mDNS、真实 FRP 生产隧道：环境不具备，未验证。

APK：`android/app/build/outputs/apk/debug/app-debug.apk`

模拟器安装启动命令：

```powershell
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n com.xgrass.chat/.MainActivity
```

## 模拟器实测记录

使用本地脱敏 Mock 节点（`http://127.0.0.1:3000`，经 `adb reverse tcp:3000 tcp:3000`；实现 `/api/meta`、`/api/history`、`/api/events`、`/api/chat`、`/api/approval`、设置/提供商/任务/附件端点）验证界面与主要交互：

已实测通过：

- 首次启动连接面板：局域网持续发现会话启动（模拟器返回 NSD 错误 0，界面展示原因、退避重试与刷新；仅模拟器环境异常，真实局域网未验证）；手填直连字段校验、TLS 预检、`/api/meta` 鉴权与协议/身份校验后连接；保存手填节点，杀进程重开后列表仍在，点击即恢复连接。
- 聊天：历史加载、Markdown 渲染（Markwon）、工具过程折叠、计划卡、任务卡/报告卡、提醒卡、任务列表面板；发送消息后流式中文分片/工具/回复完成、上下文百分比更新、自动滚动到底部；发送包含 `test` 的文本触发审批卡（替换输入区），点击「允许一次」后返回对话并继续回复。
- 设置：目录与节点提示；外观页主题/配色/字号/语言即时预览并写回节点（切到暗色 + 森林后返回聊天，主题实时生效）；模型页（提供商列表、编辑页、环境变量检测显示已配置）；后台提醒页展示未授权状态、请求系统通知权限并授权成功。
- 任务详情：从运行中任务列表打开 `#42`，展示子智能体/类型/创建更新时间/任务原文/清单 1/2/执行流程/思考过程、实时状态；只读无管理按钮。
- 文件预览：计划 Markdown 预览/源码双模式；HTML 预览/源码；PNG 图片缩放控件与放大；SVG 本地渲染；DOCX 标题/段落/列表/表格；XLSX 网格/行号列号/多工作表标签；PPTX 两页按页阅读；PDF 两页滚动渲染、目录书签 “Chapter 1” 与缩略图/页码/缩放控件；ZIP 不支持提示与「另存为 / 用其他应用打开」按钮；42→43 单元测试覆盖分类规则。
- 网络健壮性：Mock 节点重启后 SSE 自动重连并重新校准历史；读取客户端允许重试过期连接池，写客户端仍单次请求不自动重试。

截图（`android/screenshots/`，均为模拟器 1080×2400 实测，不是线框图）：

| 文件 | 内容 |
|---|---|
| `01-connection-empty.png` | 首次连接面板（未连接、局域网/手填/Server 分组） |
| `02-connection-connected.png` | 连接面板已连接状态（连接摘要、手填节点已连接） |
| `03-chat-history.png` | 浅色聊天：历史、任务报告卡、提醒卡、任务列表、输入区、上下文占比 |
| `04-task-detail-running.png` | 运行中任务 #42 详情 |
| `05-settings-directory.png` | 设置目录（当前节点提示） |
| `06-settings-models.png` | 模型设置 |
| `07-provider-editor.png` | 提供商编辑页（环境变量、密钥已配置不回显） |
| `08-settings-appearance.png` | 外观设置（亮色） |
| `09-appearance-dark-forest.png` | 外观设置（暗色 + 森林，节点回写） |
| `10-chat-dark-forest.png` | 暗色 + 森林聊天 |
| `11-chat-streaming-dark.png` | 暗色流式生成阶段 |
| `12-chat-done-dark.png` | 暗色回复完成阶段 |
| `13-preview-markdown.png` | Markdown 文件预览 |
| `14-preview-markdown-source.png` | Markdown 源码模式 |
| `15-connection-remembered-manual.png` | 杀进程重开后手填节点仍在并可连接 |
| `16-preview-unsupported-zip.png` | 不支持类型（ZIP）降级与显式操作 |
| `17-preview-html.png` | HTML 静态预览 |
| `18-preview-image-png.png` / `18b-preview-image-zoom.png` | PNG 图片预览与缩放 |
| `19-preview-image-svg.png` | SVG 本地渲染 |
| `20-preview-docx.png` | DOCX 流式排版 |
| `21-preview-pdf.png` / `22-preview-pdf-outline.png` | PDF 渲染与目录书签 |
| `23-preview-xlsx.png` | XLSX 多表网格 |
| `24-preview-pptx.png` | PPTX 按页阅读 |
| `25-chat-approval.png` | 审批卡替换输入区 |
| `26-chat-approval-allowed-light.png` | 允许审批后继续回复 |
| `27-settings-notifications.png` / `27b-notifications-granted.png` | 本机后台提醒与系统权限授权 |

## 未在真机/真实环境验证的项目

- 真实局域网 mDNS 设备发现/丢失 5 秒宽限/切 Wi-Fi 旧回调丢弃/授权后恢复：仅单元测试覆盖 `LanRegistry` 与代码走查；模拟器 NSD 服务报错误 0，无法提供真实局域网广播对端。
- 局域网私有 CA 证书信任弹窗：实现并通过单元测试验证 TLS 失败不发送 Key；真实自签证书节点未搭建。
- Server 账号登录/注册/认领/设备注册：Android 单元测试使用 MockWebServer 验证请求形状、Bearer session、错误包络、跨源保护、设备接口；真实 Server + 隔离 MySQL 未运行（`cargo test --ignored` 未执行）。
- FRP 真实隧道连通与证书：未搭建生产/隔离 FRP 环境；客户端已验证仅接受受信任 `*.nodes.example.com` HTTPS 端点且失败即停止。
- 真实 FCM 推送送达、无 GMS 设备、前台服务长时间后台保活：模拟器无 Google 配置，注册 `push_provider: "none"`；服务端 FCM 发送器仅单元测试替身验证。
- 音视频实际播放与编码组合（MP3/WAV/M4A/FLAC/OGG/MP4/WebM/MKV 等）：Mock 附件未提供媒体样本，未做实际播放截图；实现了 Media3 Progressive 播放、Range 流式鉴权、控制条、错误降级与释放逻辑，需在有媒体样本/真机时补测。
- 大文件 64 MiB、无 Content-Length 流式中断、损坏/加密 PDF、超页数截断的真实样本：单元测试覆盖越界与损坏 OOXML；PDF 加密/损坏分支仅代码路径，未逐一构造真样本截图。
- 通知点击回跳（同节点回到聊天、跨节点先确认）与本地通知弹窗：尚未在模拟器上触发真实通知事件点击，代码路径已实现，待补真机验证。
- 真实任务子事件（子智能体流式文本/工具/重试/等待回答/工作区变更）与任务结束从运行列表移除：单元测试覆盖 reducer 事件与 HTML/Office 解析；Mock 节点只提供静态运行中任务 #42 与完成报告 #41，未跑真实多任务节点。

## 剩余风险

- Android 15 对 `dataSync` 前台服务有时限；用户强行停止应用后本地 SSE 通知不保证送达，已在界面与 README 明示。
- 局域网可信绑定以 `harness_id + host + port + 证书信任` 绑定；同一主机 IP 变化时会要求重新确认并输入 Key（比仅按证书复用更严格，避免旧 Key 发往变化目标）。
- PDFBox-Android 首次加载初始化有少量启动开销；加密 PDF 的提示依赖 `PdfRenderer` 抛出 SecurityException 或解析异常。
- 服务端 FCM HTTP v1 发送器需要外部刷新并提供 access token（`XGRASS_FCM_ACCESS_TOKEN` 或文件），尚未实现服务账号私钥 JWKS/JWT 自动换票。
- `cargo fmt --all -- --check` 受仓库既有未格式化文件影响，未在本次变更范围外重排。
