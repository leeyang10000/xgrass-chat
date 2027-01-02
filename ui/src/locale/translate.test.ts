import test from "node:test";
import assert from "node:assert/strict";
import { normalizeLocale, translate } from "./translate.ts";

test("new interface keys reach both dictionaries", () => {
  assert.equal(translate("en", "settings.nav.about"), "About");
  assert.equal(translate("zh", "about.license"), "开源协议");
  assert.equal(translate("en", "about.licenseName"), "Apache License 2.0");
  assert.equal(translate("zh", "settings.nav.opensource"), "开源库声明");
  assert.equal(translate("en", "settings.nav.opensource"), "Open source");
  assert.equal(translate("en", "settings.nav.search"), "Search");
  assert.equal(translate("zh", "settings.nav.search"), "搜索");
  assert.equal(translate("en", "settings.nav.general"), "General");
  assert.equal(translate("zh", "settings.nav.voice"), "语音助手");
  assert.equal(translate("en", "settings.nav.voice"), "Voice");
  assert.equal(translate("zh", "settings.voice.localHint"), "语音助手只保存在这台设备上，不会同步到其他客户端。");
  assert.equal(translate("zh", "settings.voice.autoTts.title"), "自动朗读回复");
  assert.equal(translate("zh", "settings.voice.ttsModel.title"), "使用 TTS 模型");
  assert.equal(translate("zh", "settings.voice.autoAsr.title"), "自动语音识别");
  assert.equal(translate("zh", "settings.voice.model.zhima-tts"), "芝麻 TTS");
  assert.equal(translate("zh", "settings.voice.autoAsrSend.title"), "停止识别后自动发送");
  assert.equal(translate("en", "settings.voice.autoAsrSend.title"), "Send after dictation");
  assert.equal(translate("en", "settings.voice.asrModel.title"), "ASR model");
  assert.equal(translate("en", "settings.voice.autoAsr.title"), "Auto speech input");
  assert.equal(translate("zh", "tts.preparing"), "正在下载并启动朗读模型，请稍候");
  assert.equal(translate("zh", "tts.ready"), "朗读模型已就绪");
  assert.equal(translate("zh", "composer.dictationPreparing"), "正在下载并启动语音识别，请稍候");
  assert.equal(translate("zh", "composer.dictationReady"), "语音识别已就绪");
  assert.equal(translate("en", "settings.nav.skills"), "Skills");
  assert.equal(translate("en", "settings.nav.mcp"), "MCP");
  assert.equal(translate("en", "settings.nav.browser"), "Browser");
  assert.equal(translate("en", "settings.nav.desktop"), "Desktop");
  assert.equal(translate("zh", "settings.nav.general"), "通用");
  assert.equal(translate("zh", "settings.nav.skills"), "技能");
  assert.equal(translate("zh", "settings.nav.mcp"), "MCP");
  assert.equal(translate("zh", "settings.nav.browser"), "浏览器");
  assert.equal(translate("zh", "settings.nav.desktop"), "桌面");
  assert.equal(translate("en", "composer.placeholder"), "How can I help?");
  assert.equal(translate("zh", "composer.dictationListening"), "正在听… 再次点击麦克风结束");
  assert.equal(translate("zh", "composer.dictationError", { reason: "NotAllowedError" }), "语音输入失败：NotAllowedError");
  assert.equal(translate("zh", "tts.error"), "朗读失败");
  assert.equal(translate("zh", "tts.needModel"), "请先在本地模型中启动 mili-tts，再使用朗读");
  assert.equal(
    translate("en", "tts.needModel"),
    "Start mili-tts in Local Models first, then try speaking again",
  );
  assert.equal(translate("zh", "composer.dictationNeedModel"), "请先在本地模型中启动 SenseVoice，再使用语音输入");
  assert.equal(
    translate("en", "composer.dictationNeedModel"),
    "Start SenseVoice in Local Models first, then try voice input again",
  );
  assert.equal(
    translate("zh", "connection.keychainReadFailed"),
    "无法读取钥匙串中的登录信息。请重试读取，或重新登录。",
  );
  assert.equal(
    translate("en", "connection.keychainDenied"),
    "Keychain access was denied. Retry reading and choose Always Allow in the system dialog.",
  );
  assert.equal(translate("zh", "connection.retryRead"), "重试读取");
  assert.equal(translate("en", "user.queued"), "Queued");
  assert.equal(translate("en", "queue.title", { count: 2 }), "2 queued messages");
  assert.equal(
    translate("en", "provider.validation.idRequired"),
    "Provider ID cannot be empty",
  );
  assert.notEqual(translate("zh", "settings.nav.about"), "settings.nav.about");
  assert.equal(translate("zh", "agent.skills"), "技能");
  assert.equal(translate("zh", "agent.skillImport"), "导入技能");
  assert.equal(translate("zh", "agent.skillImportZip"), "选择 zip 或 Markdown");
  assert.equal(translate("zh", "presented.openTab"), "在新标签页打开");
  assert.equal(translate("en", "attachment.openTab"), "Open in new tab");
  assert.equal(translate("zh", "attachment.hlsStreaming"), "HLS 分片预览，不会下载完整文件");
  assert.equal(translate("zh", "player.speed"), "倍速");
  assert.equal(translate("zh", "player.speedNormal"), "正常");
  assert.equal(translate("zh", "player.mirror"), "镜像画面");
  assert.equal(translate("en", "player.moreSettings"), "More playback settings");
  assert.equal(translate("zh", "player.playbackPause"), "播完暂停");
  assert.equal(translate("en", "player.nativePip"), "Picture in picture");
  assert.equal(translate("en", "player.expandCover"), "Enlarge cover");
  assert.equal(translate("zh", "player.collapseCover"), "收起封面");
  assert.equal(translate("zh", "player.lyrics"), "歌词");
  assert.equal(translate("en", "player.captions"), "Captions");
  assert.equal(translate("zh", "player.danmaku"), "弹幕");
  assert.equal(translate("zh", "player.danmakuHide"), "关闭弹幕");
  assert.equal(translate("en", "player.danmakuSearch"), "Search danmaku");
  assert.equal(translate("zh", "player.danmakuSearchHint"), "按片名模糊搜索");
  assert.equal(translate("en", "composer.dropNeedsPath", { name: "a.mp4" }), "a.mp4 needs a local file path. Drag the file in from disk.");
  assert.equal(translate("zh", "attachment.popupBlocked"), "浏览器拦截了新标签页，请允许弹出窗口后重试");
  assert.equal(translate("en", "agent.skillImportSubmit"), "Import");
  assert.equal(translate("en", "agent.skillImportZip"), "Choose zip or Markdown");
  assert.equal(translate("en", "agent.mcp"), "MCP servers");
  assert.equal(translate("en", "composer.skillUserOnly"), "User only");
  assert.equal(translate("zh", "tool.skill", { name: "review" }), "加载技能 review");
  assert.equal(translate("zh", "stats.counts", { turns: 4, steps: 9 }), "4 轮 9 步");
  assert.equal(translate("zh", "stats.tokPerSecond", { tps: 89 }), "89 tok/s");
  assert.equal(translate("zh", "stats.cacheHit", { percent: 92 }), "缓存命中 92%");
  assert.equal(translate("zh", "context.used", { percent: 2 }), "上下文已用 2%");
  assert.equal(translate("zh", "context.system"), "系统提示词");
  assert.equal(translate("zh", "context.tools"), "工具定义");
  assert.equal(translate("zh", "context.skills"), "技能");
  assert.equal(translate("zh", "context.mcp"), "MCP 与动态工具");
  assert.equal(translate("zh", "context.subagents"), "子代理定义");
  assert.equal(translate("zh", "context.messages"), "对话消息");
  assert.equal(translate("zh", "agent.workdirHint"), "工作目录暂不支持修改。");
  assert.equal(
    translate("en", "agent.workdirHint"),
    "Changing the working directory is not supported yet.",
  );
  assert.equal(translate("zh", "agent.contextSize"), "上下文大小");
  assert.equal(translate("en", "agent.contextSize"), "Context size");
  assert.equal(translate("zh", "roleModels.chatContext"), "对话上下文大小");
  assert.equal(translate("en", "roleModels.workerContext"), "Worker context size");
  assert.equal(translate("zh", "agent.contextSizeUnit"), "K");
  assert.equal(translate("en", "agent.contextSizeUnit"), "K");
  assert.equal(translate("zh", "provider.contextWindow"), "最大上下文");
  assert.equal(
    translate("en", "provider.contextWindowDetected", { value: "262,144" }),
    "Detected 262,144",
  );
  assert.equal(
    translate("en", "provider.reasoningCatalog"),
    "Built-in deepseek-harness levels; editing one saves an override.",
  );
  assert.equal(
    translate("zh", "provider.reasoningCatalog"),
    "内置 deepseek-harness 等级；编辑后会保存为覆盖。",
  );
  assert.equal(translate("zh", "settings.transcript.title"), "工作步骤展示");
  assert.equal(translate("en", "settings.collapse.nextInput"), "On next message");
  assert.equal(translate("zh", "settings.foldedReplies.final"), "仅最终回答");
  assert.equal(translate("zh", "settings.codeBlockCollapsed.title"), "代码块默认折叠");
  assert.equal(translate("zh", "settings.codeBlockCollapsed.collapsed"), "默认折叠");
  assert.equal(translate("en", "settings.codeBlockCollapsed.expanded"), "Expanded");
  assert.equal(translate("zh", "settings.previewMode.title"), "预览方式");
  assert.equal(translate("en", "settings.previewMode.dialog"), "Dialog");
  assert.equal(translate("zh", "settings.previewMode.tab"), "标签页");
  assert.equal(translate("zh", "settings.linkOpen.title"), "打开链接");
  assert.equal(translate("en", "settings.linkOpen.external"), "System browser");
  assert.equal(translate("zh", "settings.linkOpen.app"), "应用内新标签");
  assert.equal(translate("zh", "settings.allowUnlimitedThinking.title"), "允许无限思考");
  assert.equal(translate("zh", "settings.allowUnlimitedThinking.on"), "允许");
  assert.equal(translate("en", "settings.allowUnlimitedThinking.off"), "Not allowed");
  assert.equal(
    translate("en", "settings.allowUnlimitedThinking.title"),
    "Allow unlimited thinking",
  );
  assert.equal(translate("zh", "markdown.expand"), "取消折叠");
  assert.equal(translate("zh", "history.compacted", { count: 5 }), "已压缩 5 条历史");
  assert.equal(translate("en", "changes.filterFiles"), "Filter files…");
  assert.equal(translate("zh", "changes.filterEmpty"), "没有匹配的文件。");
  assert.equal(translate("en", "changes.filterExtensions"), "File extensions");
  assert.equal(translate("zh", "changes.filterNoExtension"), "无扩展名");
  assert.equal(translate("zh", "app.loadingOlder"), "正在加载更早对话…");
  assert.equal(translate("zh", "app.turnRail"), "对话轮次");
  assert.equal(
    translate("en", "app.turnRailJump", { label: "weather" }),
    "Jump to: weather",
  );
  assert.equal(translate("en", "app.loadingOlder"), "Loading earlier conversation…");
  assert.equal(
    translate("zh", "history.loadFailed", { message: "timeout" }),
    "加载对话失败：timeout",
  );
  assert.equal(
    translate("en", "history.refreshFailed", { message: "502" }),
    "Could not refresh conversation (current content kept): 502",
  );
  assert.equal(translate("zh", "history.retry"), "重试");
  assert.equal(
    translate("zh", "app.subscriptionFailed", { message: "stream" }),
    "实时更新连接失败：stream",
  );
  assert.equal(
    translate("en", "apps.refreshFailed", { message: "503" }),
    "Could not refresh apps (current list kept): 503",
  );
  assert.equal(translate("en", "process.live.compact"), "Compacting context");
  assert.equal(translate("en", "composer.builtinCompact"), "Compact older context now to free space (takes no arguments)");
  assert.equal(translate("zh", "composer.compactNoHistory"), "暂无可压缩的历史记录。");
  assert.equal(translate("en", "composer.compactNoHistory"), "No compactable history yet.");
  assert.equal(
    translate("zh", "composer.compactSubmitted"),
    "已提交后台压缩，可继续聊天。",
  );
  assert.equal(
    translate("en", "composer.compactSubmitted"),
    "Background compaction submitted; you can keep chatting.",
  );
  assert.equal(
    translate("zh", "composer.compactFailed.notSmaller"),
    "这次压缩没能腾出空间：生成的摘要并不比原文更短。",
  );
  assert.equal(
    translate("en", "composer.compactFailed"),
    "Compaction could not finish. Try again later.",
  );
  assert.equal(translate("zh", "usage.provider"), "提供方");
  assert.equal(translate("en", "usage.model"), "Model");
  assert.equal(translate("zh", "tasklist.mainAgent"), "主智能体");
  assert.equal(translate("en", "tasklist.mainAgentName"), "Xgrass");
  assert.equal(translate("zh", "tasklist.showMain"), "显示主智能体对话");
  assert.equal(translate("zh", "tasklist.showSidebar"), "显示任务列表");
  assert.equal(translate("en", "tasklist.hideSidebar"), "Hide task list");
  assert.equal(translate("zh", "tasklist.empty"), "暂无任务");
  assert.equal(translate("zh", "tasklist.searchPlaceholder"), "搜索任务…");
  assert.equal(translate("en", "tasklist.noMatches"), "No matching tasks");
  assert.equal(translate("zh", "tasklist.loading"), "正在加载任务…");
  assert.equal(translate("en", "tasklist.loadingOlder"), "Loading earlier tasks…");
  assert.equal(translate("zh", "tasklist.resizer"), "调整任务列表宽度");
  assert.equal(translate("en", "tasklist.resizer"), "Resize task list");
  assert.equal(translate("zh", "task.status.completed"), "已完成");
  assert.equal(translate("en", "task.status.waitingUser"), "Waiting for you");
  assert.equal(translate("en", "task.previewTitle", { id: 7 }), "Task #7");
  assert.equal(
    translate("zh", "task.mention", { id: 13, name: "researcher" }),
    "任务 #13 · researcher",
  );
  assert.equal(translate("en", "task.mentionId", { id: 13 }), "Task #13");
  assert.equal(
    translate("en", "task.composerPlaceholder", { name: "writer" }),
    "Message writer…",
  );
  assert.equal(
    translate("zh", "task.sendFailed", { message: "timeout" }),
    "发送失败：timeout",
  );
  assert.equal(
    translate("en", "task.agentDeleted"),
    "This sub-agent was deleted. The transcript is still readable.",
  );
  assert.equal(translate("zh", "agent.afterDispatch"), "分发完任务后");
  assert.equal(translate("en", "agent.afterDispatch.wait"), "Wait");
  assert.equal(translate("zh", "agent.afterDispatch.continue"), "继续");
  assert.equal(translate("zh", "agent.onCrashTasks.stop"), "停止");
  assert.equal(translate("en", "agent.onCrashTasks.continue"), "Continue");
  assert.equal(translate("zh", "agent.onInterrupt"), "中断任务");
  assert.equal(translate("en", "agent.onInterrupt.stop"), "Stop now");
  assert.equal(translate("zh", "agent.multiTask"), "多任务处理");
  assert.equal(translate("zh", "agent.multiTask.serial"), "串行");
  assert.equal(translate("zh", "agent.multiTask.parallel"), "并行");
  assert.equal(translate("en", "agent.multiTask.serial"), "Serial");
  assert.equal(translate("zh", "agent.imageRead"), "读取图片方式");
  assert.equal(translate("en", "agent.imageRead.direct"), "Inline");
  assert.equal(translate("zh", "agent.imageRead.tool"), "工具读");
  assert.equal(translate("zh", "settings.screenshot"), "截图快捷键");
  assert.equal(translate("en", "settings.screenshot"), "Screenshot shortcut");
  assert.equal(translate("zh", "screenshot.hint"), "拖动框选区域 · Esc 取消 · Enter 复制并添加");
  assert.equal(translate("zh", "composer.menuScreenshot"), "截图");
  assert.equal(translate("en", "composer.menuScreenshotHint"), "Capture a screen region");
  assert.equal(
    translate("en", "screenshot.copy"),
    "Copy to clipboard and attach to chat",
  );
  assert.equal(translate("zh", "tool.interruptTask"), "中断任务");
  assert.equal(translate("en", "tool.interruptTask.running"), "Interrupting task");
  assert.equal(translate("zh", "task.status.interrupted"), "已中断");
  assert.equal(translate("en", "task.status.interrupted"), "Interrupted");
  assert.equal(translate("zh", "task.interrupt"), "中断");
  assert.equal(translate("en", "task.confirmInterrupt"), "Confirm interrupt");
  assert.equal(translate("zh", "roleModels.chat"), "对话模型");
  assert.equal(translate("en", "roleModels.worker"), "Worker models");
  assert.equal(translate("zh", "roleModels.add"), "添加");
  assert.equal(translate("en", "roleModels.remove"), "Remove");
  assert.equal(translate("zh", "roleModels.none"), "未添加，使用对话模型");
  assert.equal(translate("en", "roleModels.addPlaceholder"), "Choose a model to enable");
  assert.equal(translate("zh", "todolist.showSidebar"), "显示待办清单");
  assert.equal(translate("en", "todolist.hideSidebar"), "Hide to-do list");
  assert.equal(translate("zh", "todolist.empty"), "暂无待办");
  assert.equal(translate("en", "todolist.count", { count: 3 }), "3 to-dos");
  assert.equal(translate("zh", "todolist.status.inProgress"), "进行中");
  assert.equal(translate("zh", "approval.openTask"), "打开任务");
  assert.equal(translate("en", "approval.backToChat"), "Back to chat");
});

test("unknown locales fall back to Chinese", () => {
  assert.equal(normalizeLocale("en"), "en");
  assert.equal(normalizeLocale("zh"), "zh");
  assert.equal(normalizeLocale("fr"), "zh");
  assert.equal(normalizeLocale(undefined), "zh");
});

test("missing keys fall back to Chinese then the key itself", () => {
  assert.equal(translate("en", "usage.title"), "Turn usage");
  assert.equal(translate("zh", "process.row.thinkingDone"), "思考完成");
  assert.equal(translate("en", "process.row.thinkingDone"), "Thought");
  assert.equal(translate("en", "no.such.key"), "no.such.key");
});

test("count selects one/other forms", () => {
  assert.equal(translate("en", "counts.commands", { count: 1 }), "1 command");
  assert.equal(translate("en", "counts.commands", { count: 9 }), "9 commands");
  assert.equal(translate("zh", "counts.commands", { count: 1 }), "1 条命令");
  assert.equal(translate("zh", "counts.thoughts", { count: 22 }), "22 次思考");
});
