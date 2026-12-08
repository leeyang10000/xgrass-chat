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
- `rpi-agent` / `rpi-ai` / `rpi-tools` / `rpi-harness` 使用 crates.io `=1.1.0`，MCP 使用 `rpi-mcp-core = 0.1.5`，不再依赖本地 `D:\pi-rust`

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
```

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

使用 rpi-harness 的标准 `SKILL.md` 格式（YAML frontmatter + Markdown 正文）。启动时按项目优先顺序加载：

1. `XGRASS_SKILLS_DIR`（可用 `;` 分隔多个目录）
2. `<workdir>/.xgrass-chat/skills`
3. `<workdir>/.rpi/skills`（旧路径，只读回退）
4. `<workdir>/.agents/skills`（旧路径，只读回退）
5. `<workdir>/.claude/skills`（旧路径，只读回退）
6. `~/.rpi/agent/skills`
7. `~/.agents/skills`
8. `~/.claude/skills`

同名 skill 项目目录优先。加载后的列表会以 `<available_skills>` 写入 system prompt，模型会按需用 `read` 读取完整的 `SKILL.md`。

```text
workspace/
  .xgrass-chat/skills/review/SKILL.md
```

添加或修改 skill 后重启应用生效。

## MCP

MCP 使用 `rpi-mcp-core` 的持久 stdio / Streamable HTTP 连接。模型可调用：

- `mcp_list`：列出配置的服务，或发现某个服务的工具
- `mcp_call`：调用 `server`/`url` 上的 `tool`，传 `arguments`
- `mcp_resource`：`list` / `read` / `subscribe` / `unsubscribe` 资源

配置查找顺序：

1. `XGRASS_MCP_CONFIG`
2. `<workdir>/.xgrass-chat/mcp.json`
3. `<workdir>/.rpi/mcp.json`（旧路径，只读回退）
4. `<workdir>/.mcp.json`
5. `~/.rpi/agent/mcp.json`
6. `~/.xgrass/mcp.json`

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

`rpi-mcp-core` 会校验工具目录、超时、消息大小，并复用连接。配置修改后下一次工具调用生效。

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

## 数据

`~/.xgrass-chat/xgrass.db`（SQLite，WAL）保存：

- `messages`：本会话的 `AgentMessage` 历史，启动时重新载入。
- `schedules`：提醒记录；重启后重装下一次触发。
- `settings`：提供商列表（含各自的 API Key）、当前提供商/模型、工作目录、Thinking、theme 与 palette。
- `meta`：迁移标记。

旧版本的 `transcript.json` / `schedules.json` / `settings.json` 会在表为空时导入一次，随后由 `meta` 标记保证不再重复导入。上传的文件保留在 `<workdir>/.xgrass-chat/uploads/`。

## 常用命令

```bash
cargo test -p xgrass-core
cargo check -p xgrass-core -p xgrass-web -p xgrass-chat
pnpm --dir ui build
npm run tauri dev
```
