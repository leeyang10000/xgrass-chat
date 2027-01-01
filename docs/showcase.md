# 功能演示

**简体中文** | [English](showcase.en.md)

回到 [首页](readme/README.zh-CN.md)。本页展示 **macOS 桌面**、**浏览器中的 Web 客户端** 与 **iOS**。Android 截图不收录。

账号、邮箱、密钥不会入库；出现账号的画面会先涂掉。

## 已收录

截图不收录邮箱、设备名、内网地址或密钥。出现账号的画面会涂掉后再入库。

### 桌面、浏览器与 iPhone

![三端同框](images/hero.png)

同一节点：macOS 桌面应用、浏览器里的 `chat.example.com`、以及 iPhone 原生客户端。

### 浏览器中的同一对话

![Web 对话](images/web-chat.png)

在 macOS 浏览器打开 `chat.example.com`，侧栏是同一节点上的任务，主栏是走势图交付（`btc_trend.svg`）。侧栏任务标题和回复正文里的本机路径已涂掉。

### macOS 对话与任务列表

![macOS 对话](images/macos-chat.png)

侧栏是当前节点上的任务，主栏是主智能体对话和已交付的音视频卡片。底部账号和本机路径已涂掉。

### macOS 应用中心

![macOS 应用中心](images/macos-apps.png)

内置应用：浏览器、知识库、资料库、本地模型、定时任务、任务、终端。

### macOS 视频预览

![macOS 视频预览](images/macos-preview.png)

在对话旁打开交付的 `movie.mp4`。账号和本机路径已涂掉。

### macOS SVG 预览

![macOS SVG 预览](images/macos-svg.png)

在对话旁打开交付的 `btc_trend.svg` 走势图。账号和本机路径已涂掉。

### iPhone 抽屉：对话、应用与任务

![iPhone 抽屉](images/ios-drawer.png)

原生抽屉里切换当前对话、连接与设备、应用中心，并浏览本机节点上的任务列表。底部账号已涂掉。手机不运行 Harness。

### iPhone 对话与附件

![iPhone 对话](images/ios-chat.png)

同一节点上的对话：从 iPhone 发送音频和视频附件，节点回复确认。标题是连接名「macos」，状态为局域网。手机不运行 Harness。

可尝试：在 Mac 上先 `npm run tauri dev` 起好节点，再在 iPhone 上用手填地址连接（Debug 默认 Server 为回环 `http://127.0.0.1:3100`，直连节点需填 Harness 地址与 key）。

## 场景脚本（录屏待补）

以下是首页五组重点与图集补充项。操作动图（GIF）和跨端 MP4 需要隔离的演示配置，不能截取正在使用的桌面会话。待补文件计划放在 [`media/`](media/)。

### 1. 人和 Agent 轮流操作同一个网页

1. 打开内置浏览器，确认个人标签与 Agent 标签分开。
2. 让 Agent 在演示站点改筛选条件。
3. 点「取得控制」，自己改一处筛选，再「交还控制」。

待补：`media/browser-handoff.gif`（约 8–12 秒）。

### 2. 多个任务在跑，先看哪一项需要我

1. 打开任务中心，筛选「需要你」。
2. 选中一个任务，切到局部脑图。

待补：`media/tasks-mindmap.gif`（约 6–10 秒）。任务中心是只读视图。

### 3. 在 Mac 上发起，在 iPhone 上跟进

1. Mac 发送一条「整理调研简报」类任务。
2. iPhone 打开同一节点，看原生任务详情。
3. 在聊天里完成审批。
4. 打开交付的简报预览。

待补：`media/mac-iphone-collab.mp4`（约 30–45 秒，H.264，中文字幕，无配音）。

### 4. 资料库：交付文件与来源任务

打开资料库画廊，空格预览，检视器里看来源任务和同路径交付时间线。时间线不是版本回滚。

### 5. 知识库：导入、检索、引用原文

从任务交付物导入，搜索看命中高亮，从回答引用打开原文页。

### 补充

- 终端：我的终端（私有）与 Agent 会话（共享）、底部活动时间线。
- 定时任务：重复规则与投递记录。
- 预览：Mac 与 iPhone 上的 PDF / 表格 / 演示文稿 / 音视频。
- 本地模型管理：仅 Windows x64，本页不截图。

## 采集约定

- 桌面：macOS Tauri 真实窗口，不用独立网页冒充。
- 手机：iPhone 模拟器或真机上的 SwiftUI 客户端。
- GIF 每段目标 ≤ 4 MiB；MP4 目标 ≤ 15 MiB。只提交 `docs/media/` 压缩成品。
- 图注写清设备与结果；不出现账号、邮箱、密钥、设备名、内网地址或个人目录。
