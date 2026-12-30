# 内置应用整体重设计规格（v2）

> 范围：`built-in-apps/{tasks,library,knowledge,browser,terminal,schedule}`。
> 原则：**不是改皮肤**。信息架构、版面、交互、键盘操作、空/错/加载状态全部重新设计；
> 宿主契约（见“不可变更”）保持不变。
> 现状备份：`/tmp/xgrass-built-in-apps-backup-20261227`（仅供对照契约，不得照搬布局或交互）。

## 1. 不可变更（契约层）

- `app.json`：`id` / `host` / `mcp` / `skills` / `channel` / `ui.entry` / `multiInstance` 不动；`version` 提升一个小版本；`i18n.zh` 与 `description` 同步更新为新交互的描述。
- 访问令牌（URL hash `…Access`）、`apiBase`、`/board` `/events` `/artifacts` `/collections` `/documents` `/tabs` 等 HTTP/SSE/WS 接口及请求头。
- focus 长轮询（`after` / `wait`）与 `focusSeq` 去重；`postMessage` 协议：
  `xgrass.tasksActive` / `xgrass.libraryActive` / `xgrass.openTaskPreview` / `xgrass.openLibraryTask` /
  `xgrass.openKnowledgeImport` / `xgrass.knowledgePendingArtifact` / `xgrass.tasksReady`，以及 native bridge。
- 宿主主题：`theme.css` / `theme.js` 五个应用字节一致，**不得单独修改副本**；只改 knowledge 源文件，再运行 `node scripts/sync-builtin-theme.mjs`。
- 纯逻辑 `lib.js` 及其测试：可以新增导出，**不得破坏现有导出与测试**；视图层逻辑迁移到新模块也可，但要有测试。
- worker 侧工具语义不变（SKILL.md 描述的 MCP 行为）；SKILL.md 只在 UI 描述变化处同步更新。

## 2. 视觉约束（xgrass.md 覆盖层）

- 只用宿主令牌 `var(--bg|--surface|--text|--border|--blue…)`；样式文件**零十六进制色值**、不得使用 `prefers-color-scheme`。
- 外框 0.5px 发丝线，输入框 1px；控件圆角 8px，卡片 10–12px；仅 hover / focus-within 使用 `--card-shadow-hover`。主操作用 `--primary` + `--primary-foreground`，蓝色保留给链接和提示。
- 指针设备控件高 28px，粗指针与 ≤640px 为 44px；颜色过渡 150ms；`:focus-visible` 用 `--focus-ring`。界面使用本地 Geist，正文字号跟随宿主（默认 13px）。
- 图标全部内联 SVG（currentColor）；图标按钮必须有可访问名称；禁止 emoji 作图标、禁止 CDN / 远程字体。
- 空状态：居中图标 + 标题 + 一行提示，不用虚线框。
- 选中态使用 `--selected-surface` 和内描边，链接类选择可用 `--blue-soft` + `--blue-border`；状态必须配文字或图形，不能只靠颜色。
- 遵守 `prefers-reduced-motion`；动效只用 transform/opacity，时长 110–220ms，退出快于进入。
- `index.html` 中 `theme.css` 先于 `style.css`，`theme.js` 在 `<head>`；`app.js` 使用 `window.XgrassTheme`，调用 `Theme.start(` 与 `Theme.onChange`，locale 变化时整体重渲染 zh/en。
- 第六个内置应用 Schedules（`release:schedule`）沿用同一视觉契约：宿主 token、0.5px 发丝线、8/10px 圆角、28/44px 控件、`focus-visible` 焦点环、内联 SVG 图标、空态图标+标题+提示与 zh/en 实时切换。

## 3. 共用交互语法（五个应用一致）

1. **命令条（Command bar）取代“标题栏 + 一排按钮”**
   不再重复应用名（宿主已有标签页标题）。左：范围/视图切换；中：搜索框，`/` 或 `Ctrl/Cmd+K` 聚焦；右：实时状态点 + 溢出菜单。
2. **主-从-检视器**：列表选中后在右侧检视器内展开详情（不整页跳转）；`Esc` 关闭检视器；窄屏（<720px）退化为单栏栈式导航并带返回。
3. **键盘优先**：列表为 roving tabindex，`↑/↓` 移动、`Enter` 打开、`Space` 快速预览、`Home/End`、`Esc` 返回；所有快捷键在命令面板中可发现（`?` 打开快捷键表）。
4. **命令面板**：`Ctrl/Cmd+K` 打开，模糊匹配本应用动作与对象，`Enter` 执行；每个应用至少提供：跳转对象、切换视图、刷新、定位到某任务/文件等。
5. **统一状态页脚**：左侧连接状态（实时 / 重连中 / 数据可能过期）、中间计数、右侧最后更新时间；断线时在列表上方出现一条不遮挡内容的细横幅，不弹窗。
6. **统一三态**：加载用骨架屏（保留布局，避免 CLS）；空态按“从未有过 / 筛选无结果 / 无权限”区分文案；错误就近显示并带重试。
7. **乐观反馈**：任何操作 100ms 内有视觉反馈；长操作显示进度；破坏性操作用行内二次确认（不用 `confirm()`）。
8. **无障碍**：对比度 ≥ 4.5:1；`aria-live=polite` 播报实时更新；检视器打开时焦点移入、关闭时还原；列表项有完整可读名称。

## 4. 各应用的新设计

### 4.1 Tasks（原：列表 / 看板 / 脑图三页签 + 三个下拉过滤）
**新模型：“注意力优先的收件箱”。**
- 左侧窄栏为智能分组并带计数：`需要你`（waiting user）、`运行中`、`重试/中断`、`失败`、`今日完成`、`全部`。默认落在“需要你”，若为空则落在“运行中”。
- 中间为按时间分段（刚刚 / 今天 / 更早）的任务流；每行只展示：状态图形 + 标题 + 当前一步 + 进度环 + 交付数；清单默认折叠，用 `→` 展开。
- 右侧检视器：当前步骤、完整待办清单（含 cancelled 单独呈现）、结果/失败原因、worker/角色、“查看交付文件”（走 `xgrass.openLibraryTask`）、“在宿主中打开任务详情”（走 `xgrass.openTaskPreview`）。
- “看板”与“脑图”降级为同一数据的**镜头（Lens）**：命令条里 `列表 | 看板 | 脑图` 分段控件；筛选与搜索跨镜头共享。脑图需重做：以所选任务为中心的放射/树状局部图，而不是全量大图；支持键盘平移缩放。
- 筛选改为命令条上的“筛选标签（chips）”：状态、worker、有交付；可在命令面板中用文字指令添加（如 `status:failed`）。

### 4.2 Library（原：搜索 + 三个下拉 + 列表/详情双栏 + 分页）
**新模型：“快速查看的交付物画廊”。**
- 顶部为类型分面 chips（全部 / 文本 / 图片 / PDF / 文档 / 表格 / 演示 / 其他，带计数）；时间与来源任务收进“更多筛选”弹层。
- 视图可在“网格（缩略/类型图标）”与“紧凑表格”之间切换，按“今天/昨天/本周/更早”分组；无分页按钮，改为无限滚动 + 虚拟化。
- `Space` 触发快速预览（Quick Look 覆盖层，`←/→` 切换文件，`Esc` 关闭）；右侧检视器展示路径、大小、来源任务、交付批次与同路径历史版本时间线。
- 主操作：`查看来源任务`、`保存到知识库`、`打开/下载`；操作结果用行内 toast 反馈并可撤销（仅限前端状态）。

### 4.3 Knowledge（原：首页集合卡片 / 集合内列表 / 详情三页 + 面包屑）
**新模型：“三栏知识工作台”。**
- 左栏：集合树（含“全部文档”“最近”），支持行内重命名、删除前展示影响面（沿用 `/impact`）；集合可拖拽接收文件。
- 中栏：文档列表（状态：索引中/就绪/失败；类型；页数；更新时间），支持多选与批量移动/重建索引/删除。
- 右栏：阅读器——文档大纲（页缩略/页码列表）+ 页内容 + 元数据编辑抽屉；搜索结果点击后直达“文档 + 页”并高亮命中。
- 搜索升级为**全局 omni 搜索**：范围 chips（当前集合 / 全部），结果按文档分组并显示命中页片段。
- 上传：整个窗口为拖放目标；底部“上传托盘”显示队列、分块进度、失败重试；“从交付物导入”改为托盘内的第二入口并接收 `xgrass.knowledgePendingArtifact`。

### 4.4 Browser（原：标签栏 + 工具栏 + 画布，质量下拉常驻）
**新模型：“人与 Agent 共驾”。**
- 标签条按归属分组：`你的`（私有）与 `Agent · 任务名`（共享），归属用图形徽标 + 文字，不只靠颜色；标签可键盘切换（`Ctrl+Tab`、`Ctrl+W`、`Ctrl+T`）。
- 统一地址栏（omnibox）：输入 URL 或关键词，只允许 http(s)，非法输入就地提示；前进/后退/刷新合并为紧凑组。
- Agent 正在控制时，画布顶部出现**驾驶条**：显示“Agent 正在操作”与醒目的 `获取控制`；获取后变为 `交还控制`，并明确提示“输入可能被该任务读取”。
- 连接状态与画质收进地址栏右侧的“连接”弹层（直连/中继/本地、画质三档、重连）。
- **不得改动**画布渲染、WebRTC/WS、输入合成、IME 的逻辑，只重做外壳与交互；相关 `lib.test.mjs` 必须继续通过。

### 4.5 Terminal（原：顶部标签 + 单一窗格）
**新模型：“会话侧栏 + 活动时间线”。**
- 左侧窄会话栏分两组：`我的终端`（私有）与 `Agent 会话`（共享，带共享徽标）；每项显示名称、运行/退出状态、cwd 末段；支持重命名、关闭（行内确认）。窄屏收为顶部下拉。
- 主区为 xterm；顶部细条显示当前会话信息与“共享：worker 可见”提示。
- 底部可折叠的**活动时间线**：记录 worker 的创建/写入/读取/关闭（含读取行范围与是否截断、写入是否提交），可点击行高亮对应会话。
- 增强：终端内查找（`Ctrl/Cmd+F`）、字号 `Ctrl/Cmd +/-`、`Ctrl/Cmd+Shift+T` 新建、`Ctrl+Tab` 切换。
- **不得改动** PTY 数据流、尺寸几何（`geometry.js`）、路径（`paths.js`）及其测试；xterm vendor 文件不动。

## 5. 验收

- `node --test built-in-apps/` 全部通过（含 `theme.test.mjs`、各 `lib.test.mjs`、terminal 的 geometry/paths 测试）；`node scripts/sync-builtin-theme.mjs --check` 通过。
- 无硬编码十六进制色、无 `prefers-color-scheme`、无外链资源。
- 在 375 / 768 / 1024 / 1440 宽度，浅/深色（仅 light/dark，无 palette）下手动检查；大字号（宿主 fontSize 18）不溢出；theme/fontSize/locale 通过 SSE 实时跟随。
- 键盘可完成每个应用的全部主要操作；`prefers-reduced-motion` 下无位移动画。
- 每个应用交付一份“旧 → 新交互对照”小结（写在该应用目录的 `app/README.md` 以外的 PR 描述里，不新增文件）。
