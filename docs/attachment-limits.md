# 附件拖入与预览大小上限

拖入、选取、发送和预览走不同通道，上限也不一样。**同一端上图片、视频、音频、文档共用同一拖入上限**，没有按扩展名再拆一套。

下文数字均为二进制 MiB（`n × 1024²` 字节）。界面文案常写成 “50 MB”。

## 拖入 / 选取（写入当前消息）

| 端 | 入口 | 单文件上限 | 数量 | 失败提示 |
|---|---|---|---|---|
| 桌面 Tauri | 系统拖放（原生 `chat_read_file`） | **50 MiB** | 无数量上限 | 顶部堆叠 toast：过大 / 不是文件 / 读取失败 |
| 浏览器 Web | HTML5 拖放或文件选择 | 客户端不截断；发送时受下方「请求体」约束 | 无数量上限 | 拖入后 `FileList` 为空时 toast「无法读取拖入的文件」 |
| 桌面文件选择 / 粘贴 | HTML5 `File` | 同浏览器：客户端不截断 | 无数量上限 | 无单独大小校验 |
| Android | 文件 / 相册 / 相机 | **20 MiB** | 最多 8 个 | 输入框上方红色横幅 |
| iOS | 文件 / 相册 / 相机 | **20 MiB** | 最多 8 个 | 输入框上方红色横幅 |

桌面拖放必须走 Tauri 原生路径：WebView2 的 HTML5 `FileList` 对不少系统文件（尤其视频）会给出空列表或 0 字节戳，不能当作来源。

## 发送到节点

聊天消息把附件以 JSON + Base64 放进 `POST` 请求体。Harness `/api/*` 与中继上传的请求体上限都是 **64 MiB**。Base64 大约膨胀 4/3，所以**单条消息里附件原始合计大约不要超过 48 MiB**，否则发送会 `413`。

这就是技能包 / 应用 zip 在移动端写成「48 MB 上限（中继 64 MB base64 限制）」的原因。它不是聊天拖入上限，但是同一条请求体预算。

## 预览（已存在于节点或本地的文件）

| 类型 | 上限 | 说明 |
|---|---|---|
| 文档、PDF、Office、文本、HTML、普通图片 | **64 MiB** | `GET /api/attachment`；桌面 `PREVIEW_MAX_BYTES`；Android/iOS `MAX_DOCUMENT_BYTES` / `maxDocumentBytes` |
| 节点视频 | 不走 64 MiB 整包上限 | HLS：`GET /api/attachment/hls` 切片播放，源文件大小由磁盘 / ffmpeg 约束 |
| 节点音频 | 流式 Range | 不整包下载进预览缓存 |
| 本地待发图片 / 音视频 | 受上面的拖入上限 | 预览用本地 URI / blob，不再套 64 MiB |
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

- 桌面拖入：`src-tauri/src/main.rs` `chat_read_file`（50 MiB）
- 桌面拖入 toast：`ui/src/lib/fileDrop.ts`、`ui/src/components/Composer.tsx`
- HTTP 请求体：`crates/xgrass-host/src/router.rs` `DefaultBodyLimit` 64 MiB；中继 `xgrass-relay-protocol` `MAX_UPLOAD_BYTES`
- 附件预览：`crates/xgrass-host/src/router.rs` `/api/attachment` 64 MiB；HLS 见 `crates/xgrass-host/src/hls.rs`
- Android 选取：`ChatScreen.kt` `MAX_ATTACHMENT_BYTES` 20 MiB；预览 `HarnessApi.MAX_DOCUMENT_BYTES`
- iOS 选取：`AppConfig.maxAttachmentBytes` 20 MiB；预览 `maxDocumentBytes`
