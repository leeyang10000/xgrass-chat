<h1 align="center">
  <img src="../../src-tauri/icons/128x128.png" alt="Xgrass Chat" width="64" valign="middle" /> Xgrass Chat
</h1>

<p align="center">
  <a href="https://github.com/leeyang10000/xgrass-chat"><img src="https://img.shields.io/github/stars/leeyang10000/xgrass-chat?style=flat&amp;label=%E2%98%85&amp;color=08C" alt="GitHub Star 数" /></a>
  <img src="https://img.shields.io/badge/license-Apache%202.0-08C?style=flat" alt="许可证: Apache-2.0" />
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20iOS%20%7C%20Android-4493F8?style=flat-square" alt="支持平台：macOS、Windows、Linux、iOS、Android" />
</p>

<p align="center">
  <sub><a href="../../README.md">English</a> &nbsp;|&nbsp; <strong>中文</strong></sub>
</p>

<h2 align="center">你的 Agent，跑在你的机器上</h2>

<p align="center">
  开源。在 Mac、Windows 电脑或 Linux Docker 节点上运行 Agent。
  用桌面、浏览器或 iPhone 与它协作。工具在节点上执行。
  模型请求走你配置的供应商。
</p>

<h3 align="center"><a href="#安装"><ins>安装</ins></a> &nbsp;·&nbsp; <a href="../showcase.md"><ins>功能演示 →</ins></a></h3>

<p align="center">
  <img src="../images/hero.png" alt="Xgrass Chat 的 macOS 桌面、浏览器与 iPhone" width="960" />
</p>

主图是 **macOS** 桌面、**Web** 客户端和 **iPhone**。Android、Windows、Linux 同样支持，此处不展示。场景脚本与待补录屏见 [功能演示](../showcase.md)。

## 特性

<table>
<tr>
<td width="50%" valign="top">

### 人和 Agent 轮流操作同一个网页

内置浏览器用本机 Edge 或 Chrome。个人标签页私有；Agent 标签页与当前任务共享。取得控制、改筛选条件，再交还。

[演示 →](../showcase.md#1-人和-agent-轮流操作同一个网页)

</td>
<td width="50%" valign="top">

### 多个任务在跑，先看哪一项需要我

任务中心是只读看板：需要你、运行中、失败、今日完成，以及以选中任务为中心的局部脑图。审批和提问在聊天里。

[演示 →](../showcase.md#2-多个任务在跑先看哪一项需要我)

</td>
</tr>
<tr>
<td width="50%">
  <img src="../images/macos-chat.png" alt="macOS 对话：任务列表、已交付的音频和视频、用量栏" width="100%" />
</td>
<td width="50%">
  <img src="../images/macos-apps.png" alt="macOS 应用中心：浏览器、知识库、资料库、任务、终端、定时任务" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="top">

### 在 Mac 上发起，在 iPhone 上跟进

同一节点可同时在浏览器和 iPhone 上打开。出门审批，打开交付的简报，不必坐在电脑前。手机只持有视图；执行仍在节点上。

[演示 →](../showcase.md#3-在-mac-上发起在-iphone-上跟进)

</td>
<td width="50%" valign="top">

### 浏览器里是同一条对话

节点在线时打开 `chat.example.com`。工具仍在那台机器上执行。

</td>
</tr>
<tr>
<td width="50%">
  <img src="../images/web-chat.png" alt="Web 客户端：macOS 浏览器中的任务列表和已交付的 SVG 走势图" width="100%" />
</td>
<td width="50%">
  <img src="../images/ios-chat.png" alt="iPhone 对话：局域网同一节点上的音频和视频附件" width="100%" />
</td>
</tr>
<tr>
<td width="50%" valign="top">

### 资料库

当前工作区交付文件的画廊，带来源任务和同路径时间线（记录来源，不是版本回滚）。

[演示 →](../showcase.md#4-资料库交付文件与来源任务)

</td>
<td width="50%" valign="top">

### 知识库

导入这些文件，便于检索命中高亮并打开引用原文。

[演示 →](../showcase.md#5-知识库导入检索引用原文)

</td>
</tr>
<tr>
<td width="50%" valign="top">

### 文件预览

在产出它们的对话旁打开 PDF、Office、Markdown、SVG、音频和视频。预览在节点上完成。

</td>
<td width="50%" valign="top">

图表和其他文件同样在对话旁打开。

</td>
</tr>
<tr>
<td width="50%">
  <img src="../images/macos-preview.png" alt="macOS 对话中预览已交付的 MP4" width="100%" />
</td>
<td width="50%">
  <img src="../images/macos-svg.png" alt="macOS 对话中预览已交付的 SVG 走势图" width="100%" />
</td>
</tr>
</table>

**此外还有：**

- **Skills 与 MCP**：在节点加载 `SKILL.md` 以及 stdio / HTTP MCP。
- **终端**：个人私有会话与 Agent 共享会话，带活动时间线。
- **定时任务**：RRULE 提醒与投递记录。
- **文件预览**：Mac 与 iPhone 上的 PDF、Office、Markdown、SVG、音视频（见上图）。
- **电脑操作**：桌面节点可选 CUA（Docker 镜像不含）；Android 手机启动内嵌本机节点后，可由手机持有人限时授权，通过系统无障碍服务操作选定应用。
- **本地模型**：仅 Windows x64 CUDA 或 Vulkan。

## 支持的端

| 端 | 角色 | 说明 |
|---|---|---|
| macOS / Windows / Linux 桌面 | 客户端 + 可作节点 | Tauri 2。Windows 需要 WebView2。不交叉编译。 |
| 浏览器 Web | 客户端 | 连接已有节点。生产 SPA 为静态镜像。 |
| iPhone（iOS 17+） | 客户端 | 原生 SwiftUI，`com.xgrass.chat.ios`。 |
| Android 8.0+ | 客户端 + 可选手机节点 | 原生 Kotlin，`com.xgrass.chat`；内嵌真实 Rust 节点（`libxgrass_android.so`，arm64-v8a/x86_64）。支持本机回环、局域网 HTTPS 或 Server 中继；手机控制必须由手机持有人显式限时授权并开启无障碍。 |
| `xgrass-harness` 节点 | 执行面 | 本机二进制或 Docker（`linux/amd64`）。持有 `ChatService`。 |
| `xgrass-server` | 可选控制面 | 账号、设备、认领、中继。需要 MySQL 8.4。不执行聊天。 |
| 管理后台 | 可选 | 邀请码、用户、设备、中继与配额。 |

没有 Server 时，本机桌面和手填直连仍然可用。

## 安装

### 桌面 — macOS、Windows、Linux

从源码启动（不需要 Server、MySQL 或管理后台）：

```bash
npm install
pnpm --dir ui install
npm run tauri dev
```

成功标志：窗口打开，且不必手填本机 key。在设置里添加模型供应商后，发一条测试消息。

本地浏览器 UI（两个终端）：`pnpm dev` 再 `pnpm ui:dev`。连接 `http://127.0.0.1:3000`，key 用 `xgrass-harness keys copy`。

### Docker 节点 — linux/amd64

在 Linux x86-64 服务器上常驻 `xgrass-harness`。节点镜像 **不必** 同机安装 Server、MySQL 或管理后台。Rust 库 [`xgrass-harness`](../../crates/xgrass-harness/README.md) 是 agent 引擎；命令和镜像 `xgrass-harness` 由 [`xgrass-host`](../../crates/xgrass-host/README.md) 提供。

```bash
cp deploy/docker/env.node.example deploy/docker/.env.node
chmod 600 deploy/docker/.env.node
# 填写 IMAGE_PREFIX、已发布的固定 IMAGE_TAG、XGRASS_ALLOWED_ORIGINS。
# 远程入网再填 XGRASS_SERVER_URL / XGRASS_LOGIN_EMAIL / XGRASS_LOGIN_PASSWORD。
cd deploy/docker
docker compose --env-file .env.node -f compose.node.yaml config -q
docker compose --env-file .env.node -f compose.node.yaml up -d
docker compose --env-file .env.node -f compose.node.yaml ps
```

成功标志：`harness` 服务为 running。数据在卷 `harness_data`。默认 Compose **不发布宿主机端口**。容器起来不等于客户端已能连。远程访问还需要 `XGRASS_RELAY_ENABLED=1` 和 Server 策略。镜像含 Chromium、Node.js、Python 3，不含桌面环境或 CUA。

完整说明：[Docker](../docker-deploy.md) · [中继](../deploy-relay.md)

### 移动端 — iOS、Android

iOS 是远程客户端。Android 同时是远程客户端和可安装的独立节点：在连接面板启动「本机节点」即可在手机上配置模型、聊天、接收 SSE，无需电脑、Root、ADB 或 Server；其他客户端也可经本机、局域网 HTTPS 或现有 Server 中继连接同一手机节点。手机自动化只允许手机持有人按次限时选择应用开启，远程不能开启。启用步骤、隐私边界与未验证设备矩阵见 [android/README.md](../../android/README.md)。

- **iOS：** [ios/README.md](../../ios/README.md)（iOS 17+）
- **Android：** [android/README.md](../../android/README.md)（Android 8.0+；内置节点原生库 ABI 为 arm64-v8a/x86_64）

## 开发

Crate README 只用英文。这些包尚未发布到 crates.io，请用 `path` 或 `git` 依赖。

| 你想做的事 | Crate |
|---|---|
| 嵌入 agent 循环 | [xgrass-harness](../../crates/xgrass-harness/README.md) |
| 官方同款 ChatService | [xgrass-core](../../crates/xgrass-core/README.md) |
| 嵌入 Apps 运行时 | [xgrass-app](../../crates/xgrass-app/README.md) |
| 文件/进程沙箱 | [xgrass-sandbox](../../crates/xgrass-sandbox/README.md) |
| 中继线型协议 | [xgrass-relay-protocol](../../crates/xgrass-relay-protocol/README.md) |
| 启动或嵌入 HTTP 节点 | [xgrass-host](../../crates/xgrass-host/README.md) |
| 账号与中继控制面 | [xgrass-server](../../crates/xgrass-server/README.md) |
| 旧 `pnpm dev:web` 入口 | [xgrass-web](../../crates/xgrass-web/README.md) |
| 官方桌面壳 | [xgrass-chat](../../src-tauri/README.md) |

环境变量、打包与应用平台见 [技术指南](../technical-guide.md)。

## 致敬

向 [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness)（dsh）、[Codex](https://github.com/openai/codex) 与 [OpenCode](https://github.com/anomalyco/opencode) 致敬。

Agent 循环、工具纪律、session 布局、沙箱模式与部分浏览器/CUA 策略借鉴了 DeepSeek Harness（MIT）。运行时是本仓库的 Rust 实现，不依赖 Node，也不复制 Cordis 插件市场或 `cua_run_code` REPL。第三方组件见 [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)。

## 开源协议

Xgrass Chat 以 [Apache License 2.0](../../LICENSE) 发布。版权声明见 [NOTICE](../../NOTICE)。
