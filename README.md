# Xgrass Chat

一条对话、一个 agent、两个壳：

| 壳 | 启动 | 传输 |
|---|---|---|
| Axum 浏览器 | `cargo run -p xgrass-web` → <http://127.0.0.1:3000> | `POST /api/chat` + `GET /api/events` (SSE) |
| Tauri 2 桌面 | `npm run tauri dev` | `invoke` / `chat-event` emit |

两边共用 `ui/`（Vite + React 19）和 `crates/xgrass-core`。没有侧边栏、会话列表、任务管理页；提醒只在对话卡片里展开。

## 环境准备

- Rust 1.89+（含 Cargo）
- Node.js 20+、pnpm
- Windows 上运行 Tauri 需要 WebView2
- LLM、工具、JSONL session、subagent、jobs 与 PTY 由本仓库的 `crates/xgrass-harness` 提供（对齐 DeepSeek Harness 契约，不依赖 Node 运行时）

```bash
npm install              # 根目录的 @tauri-apps/cli
pnpm --dir ui install
pnpm --dir ui build      # Axum 生产静态文件；Tauri build 也会自动执行
```

## 启动

```bash
# 浏览器壳（读取 ui/dist）
cargo run -p xgrass-web

# 前端热更新（Vite 1420，/api 代理到 127.0.0.1:3000）
cargo run -p xgrass-web       # 终端 1
pnpm --dir ui dev             # 终端 2

# Tauri 2（devUrl 指向 Vite，beforeDevCommand 自动启动 Vite）
npm run tauri dev
```

桌面端带系统托盘：左键托盘图标显示/隐藏窗口，右键菜单可显示窗口或退出；关闭窗口时隐藏到托盘而不是退出。debug 与 release 都使用 Windows GUI subsystem，不显示控制台黑框。

## 桌面安装包

本机打包前先安装依赖：

```bash
npm install
pnpm --dir ui install
```

```bash
npm run tauri:build          # Windows → NSIS
# npm run tauri:build:mac    # 仅 macOS
# npm run tauri:build:linux  # 仅 Linux
```

`beforeBuildCommand` 会先执行 `pnpm --dir ui build`，前端会打进安装包。产物在 workspace 的 `target/` 下：

- Windows：`target/release/bundle/nsis/xgrass-chat_0.1.0_x64-setup.exe`
- macOS：`target/release/bundle/dmg/*.dmg`
- Linux：`target/release/bundle/deb/*.deb`

Windows 安装包按 per-machine 安装：需要管理员权限，默认装到 `C:\Program Files\xgrass-chat`，开始菜单文件夹为 `Xgrass Chat`；安装向导里也可以改路径。不在本机交叉编译：Windows 只打 NSIS，macOS 和 Linux 脚本要在对应系统上运行。发新版本时先改 `src-tauri/tauri.conf.json` 的 `version`（可同步 Cargo workspace 的 `version`）。

图标由 `ui/scripts/gen-brand.py` 生成，Tauri 需要的 `icon.icns` 等整套尺寸用 `npx tauri icon src-tauri/icons/icon.png` 重新生成；`tray.ico` / `tray.png` 供托盘使用，不要删除。

## GitHub Actions 手动发布

工作流 `.github/workflows/publish-desktop.yml` 只在 Actions 页面手动触发，不会在 push/tag 时自动运行。可选择 Windows / macOS / Linux，默认全选，产物追加到 `desktop-v<version>` Release，版本取自 `src-tauri/tauri.conf.json`。

| 平台 | 产物 | 说明 |
|---|---|---|
| Windows x64 | NSIS `xgrass-chat_<version>_x64-setup.exe` | 需管理员；默认 `C:\Program Files\xgrass-chat` |
| macOS | unsigned `.dmg` | 未签名/未公证，需右键打开 |
| Ubuntu x64 | `.deb` | 链接 Ubuntu 24.04 glibc |

不需要额外 secrets，只用内置 `GITHUB_TOKEN`。发新版本先改 `src-tauri/tauri.conf.json` 的 `version`，再手动运行工作流。

## 环境变量

| 变量 | 默认 | 说明 |
|---|---|---|
| `API_KEY` | — | 环境提供商的通用密钥（也接受 `DEEPSEEK_API_KEY` / `XGRASS_API_KEY`） |
| `BASE_URL` | — | 环境提供商的 OpenAI Completions 兼容地址 |
| `MODEL` | — | 环境提供商的模型名 |
| `THINKING` | `off` | `off` / `minimal` / `low` / `medium` / `high` / `xhigh` / `max` |
| `XGRASS_PROVIDER` | — | 请求里的 provider 名 |
| `XGRASS_WORKDIR` | `~/.xgrass-chat/workspace` | read/write/edit/bash 的工作区 |
| `XGRASS_HOME` | `~/.xgrass-chat` | 数据根目录；未设置时用系统 home |
| `XGRASS_DATA_DIR` | `$XGRASS_HOME` | `xgrass.db` 与默认 `workspace/` 所在目录 |
| `PORT` | `3000` | 浏览器壳监听端口（仅 Axum） |
| `XGRASS_UI_DIR` | `ui/dist` | Axum 静态文件目录覆盖 |

首次启动会创建：

```text
~/.xgrass-chat/
  xgrass.db
  workspace/                 # 默认工具 cwd

<workdir>/.xgrass-chat/
  skills/                    # SKILL.md
  mcp.json
  uploads/                   # 附件副本

<workdir>/tasks/{id}/        # 每个 task 的默认 cwd（新文件默认落在这里）
```

`tasks/{id}/` 只是组织约定，不是写权限边界：沙箱可写根仍是整个 `<workdir>`，lead 和 worker 都能读写其中的兄弟任务目录、uploads 与用户文件。worker 的相对路径和未指定 `workdir` 的 `bash`/`pwsh` 默认解析到自己的 task 目录；`glob`/`grep` 也默认在那里，传工作区绝对路径即可搜索整棵树。

设置弹窗（顶栏齿轮）分「外观」「模型」两栏。外观保存亮/暗/跟随主题与六套配色；模型页是提供商列表：从目录添加的提供商（包括 DeepSeek）都可编辑、可删除，另有自定义 OpenAI Completions 兼容 API；保存提供商或切换模型会立即重建 provider / model / tools / system prompt。工作目录可在模型页底部设置，也可点输入框工具栏左侧的目录 chip 快速修改；模型与推理等级改在输入框发送按钮左侧的两级菜单里选择。API Key 按提供商保存在 `xgrass.db`，读接口只返回 `hasApiKey`。没有提供商时发送会提示先在设置中添加；旧版数据库里的内置 DeepSeek 行会在启动时降为可删除的目录条目，已有密钥、地址和模型保持不变。

## 输入与附件

输入胶囊左下角的 `+` 可一次选择多个文件，选中后可逐个移除。发送时文件复制到 `<workdir>/.xgrass-chat/uploads/<id>-<name>`，用户气泡显示文件名；模型收到 `[attachments]` 列表中的工作区路径，图片还会以图片块直接发给模型。附件随用户消息存入 transcript，重启后仍显示在气泡上。

## 前端结构

- `ui/src/App.tsx`：唯一对话列、事件归并、发送/停止
- `ui/src/transport.ts`：Tauri `invoke`/`listen` 或浏览器 fetch/EventSource；附件转 base64
- `ui/src/lib/theme.tsx`、`lib/palettes.ts`：主题/配色与圆形 View Transition
- `ui/src/components/SettingsDialog.tsx`：双栏设置弹窗（外观 + 模型）
- `ui/src/components/ModelsSection.tsx`：提供商列表、行内编辑器与添加卡片
- `ui/src/components/`：过程时间线、助手回复、提醒卡、胶囊输入
- `ui/src/history.ts`：历史 transcript → 渲染条目
- Markdown：`react-markdown` + `remark-gfm`

## Skills

使用标准 `SKILL.md` 格式（YAML frontmatter + Markdown 正文）。启动时按项目优先顺序加载：

1. `XGRASS_SKILLS_DIR`（可用 `;` 分隔多个目录）
2. `<workdir>/.xgrass-chat/skills`
3. `<workdir>/.agents/skills`
4. `~/.agents/skills`

同名 skill 项目目录优先。列表以 `<available_skills>` 写入 system prompt；模型调用 `skill` 工具按名字加载完整内容，不再用 `read` 猜路径。输入 `/name` 只对用户消息生效，未知或不可模型调用的名字保持普通文本。

```text
workspace/
  .xgrass-chat/skills/review/SKILL.md
```

保存设置或技能开关会立即重建运行时，不需要重启。

## MCP

MCP 使用 `rmcp` 的持久 stdio / Streamable HTTP 连接。每个服务初始只暴露 `mcp__{server}__load_tools`；模型调用后才把该服务的工具加入 schema。另有：

- `list_mcp_resources` / `list_mcp_resource_templates` / `read_mcp_resource`

配置查找顺序：

1. `XGRASS_MCP_CONFIG`
2. `<workdir>/.xgrass-chat/mcp.json`
3. `<workdir>/.mcp.json`
4. `~/.xgrass/mcp.json`

示例 `.xgrass-chat/mcp.json`：

```json
{
  "mcpServers": {
    "docs": {
      "command": "node",
      "args": ["D:/mcp/docs-server.js"],
      "timeout": 60
    },
    "remote": {
      "url": "https://example.com/mcp",
      "headers": {
        "Authorization": "Bearer <token>"
      }
    }
  }
}
```

`rmcp` 负责握手、协议版本与连接复用。配置修改会重建运行时，下一次工具调用生效。

## 提醒（完整 RRULE 子集）

模型通过 `schedule_create` / `schedule_list` / `schedule_view` / `schedule_edit` 管理提醒。`rrule` 必须是两行：

```text
DTSTART:20261208T090000Z
RRULE:FREQ=DAILY;COUNT=1
```

或带显式时区：

```text
DTSTART;TZID=Asia/Shanghai:20261208T090000
RRULE:FREQ=DAILY;COUNT=1
```

支持 `MINUTELY` / `HOURLY` / `DAILY` / `WEEKLY` / `MONTHLY` / `YEARLY`，`INTERVAL`、`COUNT`（≤ 1000）、UTC `UNTIL`，以及 `WKST`、`BYSECOND`（单值）、`BYMINUTE`、`BYHOUR`、`BYDAY`、`BYMONTHDAY`、`BYYEARDAY`、`BYWEEKNO`、`BYMONTH`、`BYSETPOS`。非法组合（例如 `SECONDLY`、`MINUTELY` 配 BY 列表、序数 `BYDAY` 用于 `DAILY`）会被拒绝。

到期时：空闲则作为新的 `prompt_message`，忙则进入 `follow_up`；停机期间漏掉的多次只投递最近一次。投递消息以 `[SCHEDULE REMINDER]` 开头，带 `schedule_id` / `occurrence_at` / `reminder_prompt`。

## Plan、todo、jobs 与终端

- **Plan 模式**：composer 的 `Agent` / `Plan` chip 切换。Plan 只允许只读工具；模型用 `exit_plan_mode` 提交计划，用户可批准、继续规划或关闭计划卡。`todo_write` 使用 `id` / `merge` / `cancelled` 协议。
- **Jobs**：`bash` / `pwsh` / `terminal_send` 可后台运行；`job_list` / `job_output` / `job_kill` 管理。完成通知按 wakeup 语义投递（空闲开新 turn，忙则注入下一步）。
- **终端**：`terminal_open` / `terminal_send` / `terminal_read` / `terminal_signal` / `terminal_close` 是 agent 自己的持久 PTY；侧栏终端由用户控制，模型只能用 `user_terminal_list` / `user_terminal_read` 查看，用户第一次按键即接管。
- **Subagent**：`subagent` / `subagent_fork` / `list_agents` / `send_message` / `wait_agent` / `interrupt_agent` 提供树状委派与完成通知。

## 数据

`~/.xgrass-chat/xgrass.db`（SQLite，WAL）保存：

- `settings`：提供商列表（含各自的 API Key）、当前提供商/模型、工作目录、Thinking、theme 与 palette。
- `schedules`：提醒记录；重启后重装下一次触发。
- `meta`：应用自己的标记。

会话历史是 append-only JSONL：`$XGRASS_HOME/sessions/--<cwd>--/<session-id>/session.v4.jsonl.zstd`，旁边有 `session.lock` 租约。没有 `messages` 表，也没有旧 `transcript.json` 导入。上传的文件保留在 `<workdir>/.xgrass-chat/uploads/`。

## 常用命令

```bash
cargo test -p xgrass-harness -p xgrass-core -p xgrass-sandbox
cargo check -p xgrass-web -p xgrass-chat
npm --prefix ui test
npm --prefix ui run build
npm run tauri dev
npm run tauri:build
```
