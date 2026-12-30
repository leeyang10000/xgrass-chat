# 附件拖入与预览大小上限

拖入、选取、发送和预览走不同通道，上限也不一样。**桌面视频拖入不按大小截断**；其它类型在同一端共用一条上限。

下文数字均为二进制 MiB（`n × 1024²` 字节）。界面文案常写成 “50 MB”。

## 拖入 / 选取（写入当前消息）

| 端 | 入口 | 单文件上限 | 数量 | 失败提示 |
|---|---|---|---|---|
| 桌面 Tauri · **音频 / 视频** | 系统拖放（只记本机真实路径；软链接进 `uploads/`，Windows 无权限时改用目录联接） | **不限** | 无数量上限 | 不是文件 / 没有真实路径 / 空文件 / 软链接失败 / 读取失败时顶部 toast |
| 桌面 Tauri · 其它类型 | 系统拖放（`chat_read_file` 读入 webview） | **50 MiB** | 无数量上限 | 顶部堆叠 toast：过大 / 不是文件 / 读取失败 |
| 浏览器 Web | HTML5 拖放或文件选择 | 客户端不截断；发送时受下方「请求体」约束（音视频若没有本地路径，同样走 Base64） | 无数量上限 | 拖入后 `FileList` 为空时 toast「无法读取拖入的文件」 |
| 桌面文件选择 / 粘贴 | HTML5 `File` | 音视频在能拿到 OS 路径时不限；否则同浏览器 | 无数量上限 | 无单独大小校验 |
| Android | 文件 / 相册 / 相机 | **20 MiB** | 最多 8 个 | 输入框上方红色横幅 |
| iOS | 文件 / 相册 / 相机 | **20 MiB** | 最多 8 个 | 输入框上方红色横幅 |

桌面拖放必须走 Tauri 原生路径：WebView2 的 HTML5 `FileList` 对不少系统文件（尤其视频）会给出空列表或 0 字节戳，不能当作来源。

音视频进模型时仍然只有 `[attachments]` 路径清单，不把字节发给供应商。大文件只为预览（HLS）和 worker 按路径处理而落盘。

## 发送到节点

非视频附件把字节以 JSON + Base64 放进 `POST` 请求体。Harness `/api/*` 与中继上传的请求体上限都是 **64 MiB**。Base64 大约膨胀 4/3，所以**单条消息里这类附件原始合计大约不要超过 48 MiB**，否则发送会 `413`。

桌面音视频走 `AttachmentInput.path`（源文件真实路径），不占这条 JSON 预算；节点只软链接进 `uploads/`，不复制、不硬链接。Windows 文件软链接需要开发人员模式；普通用户改用目录联接（junction）指向源文件夹，同样不占额外空间、可跨本地磁盘。

技能包 / 应用 zip 在移动端写成「48 MB 上限（中继 64 MB base64 限制）」是同一条请求体预算，不是聊天拖入上限。

## 预览（已存在于节点或本地的文件）

| 类型 | 上限 | 说明 |
|---|---|---|
| 文档、PDF、Office、文本、HTML、普通图片 | **64 MiB** | `GET /api/attachment`；桌面 `PREVIEW_MAX_BYTES`；Android/iOS `MAX_DOCUMENT_BYTES` / `maxDocumentBytes` |
| 节点音频 / 视频 | 不走 64 MiB 整包上限 | HLS：`GET /api/attachment/hls` 切片播放；桌面附件软链接进 `uploads/` |
| 本地待发音视频（路径附件） | 发送前芯片可用，完整播放在软链接进 uploads 之后 | 不把整文件读进 webview |
| 本地待发图片 / 小文件 | 受上面的拖入上限 | 预览用 blob |
| SVG / HTML 内联文本 | 字符截断 40 000（HTML/SVG 预览保留全文） | 与字节上限独立 |
| 压缩包目录列表（zip / tar / tar.gz） | **64 MiB**，最多 2048 条 | rar / 7z / 分卷不展开 |
| Android 外链图片 | **25 MiB** | 仅远程 URL 图片 |
| 桌面「外部打开」内存文件 | **64 MiB** | `desktop_open_bytes`；本机路径直接 OS 打开，不读进内存 |

## 相关但不是聊天拖入

| 场景 | 上限 |
|---|---|
| 知识库文件上传 | 50 MiB |
| 技能 zip / 应用 zip（经中继） | 约 48 MiB（请求体 64 MiB） |
| Apps UI 静态文件 | 64 MiB |

## 代码锚点

- 桌面非视频拖入：`src-tauri/src/main.rs` `chat_read_file`（50 MiB）
- 桌面音视频拖入：`chat_stat_file` + `ui/src/lib/localAttachment.ts`；发送 `AttachmentInput.path`
- 节点音视频软链接（Windows 无权限时用 junction）：`crates/xgrass-core/src/chat.rs` `persist_stream_path_attachment`
- 桌面拖入 toast：`ui/src/lib/fileDrop.ts`、`ui/src/components/Composer.tsx`
- HTTP 请求体：`crates/xgrass-host/src/router.rs` `DefaultBodyLimit` 64 MiB；中继 `xgrass-relay-protocol` `MAX_UPLOAD_BYTES`
- 附件预览：`crates/xgrass-host/src/router.rs` `/api/attachment` 64 MiB；HLS 见 `crates/xgrass-host/src/hls.rs`
- Android 选取：`ChatScreen.kt` `MAX_ATTACHMENT_BYTES` 20 MiB；预览 `HarnessApi.MAX_DOCUMENT_BYTES`
- iOS 选取：`AppConfig.maxAttachmentBytes` 20 MiB；预览 `maxDocumentBytes`
