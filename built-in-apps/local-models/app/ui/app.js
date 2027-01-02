(function () {
  "use strict";

  var Lib = window.LocalModelsLib;
  var Theme = window.XgrassTheme || null;
  var base = window.location.pathname.split("/ui/")[0];
  var API = base + "/local-models/v1";

  // ---------------------------------------------------------------------------
  // Icons (inline SVG, currentColor)
  // ---------------------------------------------------------------------------
  var ICONS = {
    models: '<rect x="4" y="4" width="16" height="16" rx="3"/><path d="M9 9h6v6H9z"/>',
    grid: '<rect x="3.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.5"/>',
    cpu: '<rect x="7" y="7" width="10" height="10" rx="2"/><path d="M9 3v4M15 3v4M9 17v4M15 17v4M3 9h4M3 15h4M17 9h4M17 15h4"/>',
    server: '<rect x="4" y="4" width="16" height="6" rx="2"/><rect x="4" y="14" width="16" height="6" rx="2"/><path d="M8 7h.01M8 17h.01"/>',
    download: '<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5"/><path d="M5 19h14"/>',
    search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4 4"/>',
    close: '<path d="m6 6 12 12M18 6 6 18"/>',
    filter: '<path d="M4 6h16M7 12h10M10 18h4"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    chevron: '<path d="m7 10 5 5 5-5"/>',
    more: '<circle cx="6" cy="12" r="1.7" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.7" fill="currentColor" stroke="none"/><circle cx="18" cy="12" r="1.7" fill="currentColor" stroke="none"/>',
    copy: '<rect x="8" y="8" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/>',
    play: '<path d="M8 5.5v13l10-6.5z"/>',
    stop: '<rect x="7" y="7" width="10" height="10" rx="1.5"/>',
    trash: '<path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/>',
    info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 8h.01"/>',
    refresh: '<path d="M19 12a7 7 0 1 1-2.05-4.95"/><path d="M19 5v4h-4"/>',
    check: '<path d="m5 12 4.5 4.5L19 7"/>',
    alert: '<path d="M12 4 3.5 19h17z"/><path d="M12 10v4M12 16.5h.01"/>',
    arrowUp: '<path d="M12 19V5M6.5 10.5 12 5l5.5 5.5"/>',
    arrowDown: '<path d="M12 5v14M6.5 13.5 12 19l5.5-5.5"/>',
    folder: '<path d="M4 7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/>',
    sliders: '<path d="M4 8h10M18 8h2M14 6v4M4 16h4M10 16h10M8 14v4"/>',
  };

  function iconSvg(name, size) {
    var inner = ICONS[name] || ICONS.info;
    var px = size || 16;
    return (
      '<svg viewBox="0 0 24 24" width="' +
      px +
      '" height="' +
      px +
      '" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' +
      inner +
      "</svg>"
    );
  }

  function iconSpan(name, size) {
    var span = document.createElement("span");
    span.className = "lm-icon";
    span.setAttribute("aria-hidden", "true");
    span.innerHTML = iconSvg(name, size);
    return span;
  }

  // ---------------------------------------------------------------------------
  // Localization
  // ---------------------------------------------------------------------------
  var COPY = {
    en: {
      "brand": "Local Models",
      "nav.models": "Models",
      "nav.runtimes": "Runtimes",
      "nav.instances": "Services",
      "nav.downloads": "Downloads",
      "running.title": "Running",
      "running.empty": "No running services",
      "running.stop": "Stop {name}",
      "running.stopAffected": "Stop {name} (models: {models})",
      "running.multi": "{port} · {id} · {count} models",
      "running.single": "Port {port} · {id}",
      "search.placeholder": "Search name, repo, purpose, files",
      "search.clear": "Clear search",
      "filter.button": "Filter",
      "filter.title": "Filter and sort",
      "filter.engine": "Engine",
      "filter.source": "Source",
      "filter.all": "All",
      "filter.sort": "Sort",
      "filter.sortDefault": "Default",
      "filter.sortName": "Name",
      "filter.sortSize": "File size",
      "filter.reset": "Reset filters and sort",
      "filter.active": "Filter and sort (active filters)",
      "categories.all": "All",
      "categories.text": "Text & vision",
      "categories.audio": "Audio",
      "categories.image": "Image generation",
      "categories.vector": "Embeddings & rerank",
      "sub.all": "All",
      "sub.chat": "Chat",
      "sub.vision": "Vision",
      "sub.tts": "TTS",
      "sub.asr": "ASR",
      "sub.embedding": "Embedding",
      "sub.rerank": "Rerank",
      "sub.image": "Image",
      "tabs.all": "All",
      "tabs.installed": "Downloaded",
      "tabs.running": "Running",
      "tabs.downloading": "Downloading",
      "status.ready": "Ready",
      "status.partial": "Incomplete",
      "status.broken": "Broken",
      "status.downloading": "Downloading",
      "status.pending": "Waiting for approval",
      "status.running": "Running",
      "status.starting": "Starting",
      "status.stopping": "Stopping",
      "status.stopped": "Stopped",
      "status.failed": "Failed",
      "status.queued": "Queued",
      "status.verifying": "Verifying",
      "status.installing": "Installing",
      "status.completed": "Completed",
      "status.cancelled": "Cancelled",
      "status.denied": "Denied",
      "status.expired": "Expired",
      "status.not_downloaded": "Not downloaded",
      "status.downloaded": "Downloaded",
      "status.available": "Available",
      "status.missing": "Not installed",
      "status.loading": "Loading…",
      "status.canceling": "Cancelling…",
      "mode.chat": "Chat",
      "mode.vision": "Vision",
      "mode.embedding": "Embedding",
      "mode.rerank": "Rerank",
      "mode.tts": "Text to speech",
      "mode.asr": "Speech recognition",
      "mode.image": "Image generation",
      "action.download": "Download",
      "action.downloadModel": "Download model",
      "action.completeDownload": "Download missing files",
      "action.installRuntime": "Install runtime",
      "action.start": "Start",
      "action.starting": "Starting…",
      "action.stop": "Stop",
      "action.restart": "Restart",
      "action.cancelDownload": "Cancel download",
      "action.waitingApproval": "Waiting for approval",
      "action.continueDownload": "Continue download",
      "action.redownload": "Download again",
      "action.manageInstances": "Manage instances ({n})",
      "action.cancelStart": "Cancel start",
      "action.stopping": "Stopping…",
      "action.copy": "Copy",
      "action.copied": "Copied",
      "action.copyName": "Copy name",
      "action.more": "More actions",
      "action.details": "Details",
      "action.manage": "Manage",
      "action.openFolder": "Open folder",
      "action.startSettings": "Start settings",
      "action.relatedServices": "Related services",
      "action.delete": "Delete",
      "action.close": "Close",
      "action.retry": "Retry start",
      "action.copyAddress": "Copy API address",
      "action.install": "Install",
      "action.goInstall": "Install runtime",
      "action.query": "List versions",
      "action.loadMore": "Load more",
      "action.showAll": "Show all",
      "action.clearFilters": "Clear filters",
      "action.refresh": "Refresh",
      "empty.models.title": "No local models yet",
      "empty.models.hint": "Choose a preset below or download from Hugging Face or ModelScope. Approval happens in the chat card.",
      "empty.filtered.title": "No models match this view",
      "empty.filtered.hint": "Try a different search, category, status or filter.",
      "empty.status.title": "No models in this status",
      "empty.status.hint": "Switch back to All or another status tab.",
      "empty.loading.title": "Loading local models…",
      "empty.offline.title": "Can't reach the Local Models service",
      "empty.offline.hint": "The app service is not responding. Start Local Models, then refresh.",
      "empty.runtimes.title": "No runtimes installed",
      "empty.runtimes.hint": "Choose an engine, backend and release tag, then list versions to install.",
      "empty.instances.title": "No services yet",
      "empty.instances.hint": "Start a ready model with a matching runtime. Inference is served only on this machine.",
      "empty.downloads.title": "No downloads yet",
      "empty.downloads.hint": "Model and runtime downloads appear here with approval, progress and resume state.",
      "card.meta.purpose": "Purpose",
      "card.meta.source": "Source",
      "card.meta.size": "Size",
      "card.meta.quant": "Quantization",
      "card.progress.indeterminate": "Size unknown · {phase}",
      "card.progress.bytes": "{done} / {total}",
      "card.error": "Last error: {code}: {message}",
      "card.resume": "Partial data is kept and can resume.",
      "card.instances": "{n} running",
      "detail.title": "Model details",
      "detail.source": "Source",
      "detail.repository": "Repository",
      "detail.revision": "Revision",
      "detail.engine": "Engine",
      "detail.purpose": "Purpose",
      "detail.size": "Size",
      "detail.components": "Components",
      "detail.verification": "Verification",
      "detail.instances": "Associated services",
      "detail.noInstances": "No service references this model.",
      "detail.fullSha": "Full SHA-256: {sha}",
      "detail.verification.local_only": "local_only (sha256 computed locally)",
      "detail.verification.sha256": "SHA-256 (repository metadata)",
      "detail.verification.sha256_declared": "SHA-256 (declared)",
      "detail.runtime": "Runtime",
      "detail.runtimes": "Supported runtimes",
      "detail.runtimeBuiltin": "built-in",
      "detail.runtimeMissing": "No compatible {engine} runtime is installed.",
      "detail.start": "Start",
      "detail.startHost": "Loads into the host at {endpoint}. No child port.",
      "detail.startPort": "Start with runtime {runtime}. Loopback port is assigned automatically unless you set one.",
      "detail.fileLink": "Open file URL",
      "detail.catalog": "Preset",
      "detail.about": "About",
      "detail.noDescription": "No description for this model.",
      "detail.filesDir": "Local files",
      "detail.deleteHint": "Delete permanently removes the managed model directory and its files.",
      "manage.title": "Manage",
      "manage.voice": "Voice",
      "manage.voiceHint": "Pick a voice, then Start. Starting later from the card reuses this voice.",
      "manage.voiceHintRunning": "Pick a voice, then Restart. Starting later from the card reuses this voice.",
      "manage.voiceSaved": "Voice set to {voice}.",
      "manage.noVoiceAsr": "This is a speech-recognition model. It has no speaking voice to switch.",
      "manage.noVoiceFixed": "This model has no switchable voice. Voice, if any, is fixed when the model starts.",
      "manage.loaded": "This TTS engine is running. Changing the voice or knobs applies to the next Speak.",
      "manage.notLoaded": "Start uses the voice and knobs selected here. Later card Start uses the same settings.",
      "manage.gender.female": "Female",
      "manage.gender.male": "Male",
      "manage.gender.neutral": "Neutral",
      "manage.gender.child": "Child",
      "manage.knobs": "Voice knobs",
      "manage.place": "Where it speaks",
      "manage.knob.pitch": "Pitch",
      "manage.knob.range": "Intonation",
      "manage.knob.tract": "Throat",
      "manage.knob.speed": "Speed",
      "manage.knob.cord": "Vocal cords",
      "manage.knob.air": "Breath",
      "manage.knob.shake": "Shake",
      "manage.knob.crowd": "Together",
      "manage.knob.original": "Original",
      "manage.knob.flat": "Flat line",
      "manage.knob.off": "Off",
      "manage.knob.none": "None",
      "manage.knob.thin": "Thin {value}",
      "manage.knob.thick": "Thick {value}",
      "manage.knob.semitone": "{value} st",
      "manage.knob.speakers": "{n} speakers",
      "manage.place.none": "Nearby",
      "manage.place.phone": "On the phone",
      "manage.place.cave": "In a cave",
      "manage.place.horn": "Loudspeaker",
      "voice.suqing": "Suqing",
      "voice.linxi": "Linxi",
      "voice.luchuan": "Luchuan",
      "voice.zhima": "Zhima",
      "voice.lvdou": "Lvdou",
      "voice.robot": "Robot",
      "voice.child": "Child",
      "voice.uncle": "Uncle",
      "voice.elf": "Elf",
      "voice.drama": "Drama",
      "voice.cold": "Cold",
      "voice.crowd": "Crowd",
      "detail.occupied": "In use by {ids}. Stop those services before deleting.",
      "detail.pending": "Waiting for approval in chat.",
      "detail.copy": "Copy name",
      "download.title": "Download model",
      "download.source": "Source",
      "download.repo": "Repository (owner/name)",
      "download.revision": "Revision / commit",
      "download.repoPlaceholder": "org/repo",
      "download.revisionPlaceholder": "main / commit",
      "download.prefix": "Path prefix (optional)",
      "download.files": "Files",
      "download.noFiles": "Enter a repository and list files to choose components.",
      "download.listFiles": "List files",
      "download.selected": "{n} selected · about {size}",
      "download.name": "Display name",
      "download.engine": "Engine",
      "download.mode": "Mode",
      "download.family": "Audio family",
      "download.familyPlaceholder": "e.g. kokoro",
      "download.task": "Audio task",
      "download.submit": "Request download",
      "download.submitting": "Sending request…",
      "download.needRepo": "A repository in owner/name form is required.",
      "download.needFiles": "Select at least one file and assign a role to each.",
      "download.needName": "A display name is required.",
      "download.needFamily": "Audio models require a family.",
      "download.sensevoice": "Prefill SenseVoice Small (ModelScope)",
      "download.militts": "Prefill mili-tts (Hugging Face)",
      "download.hostRecipesHint": "Host engines need no ZIP. Prefill SenseVoice or a catalog TTS, then start with the matching built-in runtime.",
      "download.catalogs": "Supported presets",
      "download.catalogsHint": "Files, runtime and start command are defined in the model catalog. Approval happens in the chat card.",
      "download.catalogAction": "Download {name}",
      "runtimes.builtin": "Built-in host runtimes: ONNX Runtime for SenseVoice ASR (CoreML on Apple) and mili-tts / 芝麻 TTS / 绿豆 TTS for speech. Start each catalog model separately; they can run together. No ZIP install.",
      "runtimes.builtinNameOnnx": "Built-in ONNX Runtime",
      "runtimes.builtinNameMili": "Built-in mili-tts",
      "runtimes.builtinNameZhima": "Built-in 芝麻 TTS",
      "runtimes.builtinNameLvdou": "Built-in 绿豆 TTS",
      "start.hostAsr": "This engine loads into the host, including Silero VAD. Chat microphone streams GET/POST /api/asr on this harness (no child port).",
      "start.hostTts": "This engine loads into the host. Chat Speak uses GET/POST /api/tts on this harness (no child port).",
      "download.role": "Role",
      "download.verification": "Verification: {v}",
      "download.waiting": "Waiting for approval in the chat card.",
      "download.fetchFailed": "Could not list files: {message}",
      "download.noMatches": "No files returned for this repository or prefix.",
      "start.title": "Start service",
      "start.models": "Models",
      "start.noModels": "No ready models are installed. Download a model first.",
      "start.audioHint": "Audio can serve several compatible models in one instance.",
      "start.runtime": "Runtime",
      "start.noRuntime": "No compatible runtime is installed for {engine}.",
      "start.noRuntimeHint": "Go to Runtimes to list versions and install one. Your selected models stay selected.",
      "start.port": "Port (optional)",
      "start.portPlaceholder": "Automatic free port",
      "start.portHint": "Loopback 127.0.0.1 only. Leave empty to allocate a free port.",
      "start.deps": "Dependencies",
      "start.deps.ok": "Components complete: {roles}",
      "start.deps.missing": "Missing components: {roles}",
      "start.submit": "Start service",
      "start.needModel": "Select at least one ready model.",
      "start.needRuntime": "Select a compatible runtime.",
      "start.needPort": "Port must be an integer between 1024 and 65535.",
      "start.pending": "Waiting for approval in the chat card.",
      "instances.dialog.title": "Instances for {name}",
      "instances.dialog.empty": "No active instances for this model.",
      "instances.dialog.hint": "Multiple instances are shown by port and instance id; stopping affects only the chosen instance.",
      "runtimes.install": "Install runtime",
      "runtimes.form.title": "Install runtime",
      "runtimes.engine": "Engine",
      "runtimes.backend": "Backend",
      "runtimes.tag": "Release tag",
      "runtimes.tagPlaceholder": "latest or exact tag",
      "runtimes.variant": "Variant (optional)",
      "runtimes.variantPlaceholder": "e.g. cuda-12.4 or vulkan",
      "runtimes.variantHint": "Required when the release has several CUDA builds.",
      "runtimes.available": "Available builds",
      "runtimes.noBuilds": "No matching Windows x64 service builds were found.",
      "runtimes.queryHint": "Select an engine and backend, then list versions. No download starts until you approve the chat card.",
      "runtimes.installed": "Installed runtimes",
      "runtimes.deps": "Dependencies: {deps}",
      "runtimes.depsNone": "No extra dependency archives",
      "runtimes.total": "Download size: {size}",
      "runtimes.checksumOk": "Trusted SHA-256 available",
      "runtimes.checksumMissing": "No trusted SHA-256 available",
      "runtimes.occupied": "In use by {ids}",
      "runtimes.downloading": "Downloading",
      "runtimes.installAction": "Install",
      "instances.loadMode.eager": "Loaded eagerly",
      "instances.loadMode.registered": "Registered, loads on demand",
      "instances.loadMode.loaded": "Loaded",
      "instances.models": "Models",
      "instances.runtime": "Runtime",
      "instances.port": "Port",
      "instances.log": "Log",
      "instances.noLog": "No log output yet.",
      "instances.addressHint": "Only available on the machine running the harness.",
      "instances.retry": "Retry start",
      "instances.stop": "Stop",
      "instances.retryPrefills": "Start dialog pre-filled with this instance's runtime and models.",
      "downloads.pending": "Waiting for approval",
      "downloads.pendingHint": "Approve or deny the card in the chat. This page refreshes automatically; closing it does not cancel an accepted task.",
      "downloads.noPending": "No operations are waiting for approval.",
      "downloads.tasks": "Tasks",
      "downloads.recentOps": "Recent operations",
      "downloads.noOps": "No operations yet.",
      "downloads.resumable": "Partial data can resume",
      "downloads.notResumable": "Local-only checksum; restart from the beginning",
      "downloads.kind.model": "Model",
      "downloads.kind.runtime": "Runtime",
      "downloads.retry": "Retry",
      "downloads.attempt": "{done} / {total}",
      "downloads.unknownTotal": "Size unknown",
      "downloads.current": "Current file: {file}",
      "downloads.opError": "{code}: {message}",
      "downloads.cancel": "Cancel download",
      "toast.pending": "Waiting for approval in the chat card.",
      "toast.accepted": "Request accepted.",
      "toast.starting": "Starting…",
      "toast.restarting": "Restarting…",
      "toast.failed": "Request failed: {code} {message}",
      "toast.copied": "Copied to clipboard.",
      "toast.copyFailed": "Could not copy to clipboard.",
      "toast.offline": "Connection lost. Retrying…",
      "toast.reset": "Filters and sort reset.",
      "toast.deleteBusy": "Cannot delete: {reason}",
      "toast.folderOpened": "Opened the model folder.",
      "toast.folderMissing": "This model has no local folder yet.",
      "toast.waiting": "Waiting for the chat approval card.",
      "toast.installedPreselect": "Engine {engine} selected. List versions and install a runtime; your model selection is kept.",
      "copy.addressHint": "Copy the ready loopback API address. Only available on the machine running the harness.",
      "conn.online": "Connected",
      "conn.connecting": "Connecting…",
      "conn.offline": "Reconnecting…",
      "summary": "{models} models · {instances} services · {downloads} active downloads",
      "updated": "Updated {time}",
      "reason.occupied": "in use by {ids}",
      "reason.pending": "waiting for approval",
      "reason.downloading": "download in progress",
      "reason.notInstalled": "download the model first — there is no local folder yet",
      "action.retryDownload": "Retry download",
      "action.copyAddressShort": "Copy address",
    },
    zh: {
      "brand": "本地模型",
      "nav.models": "模型中心",
      "nav.runtimes": "运行时",
      "nav.instances": "服务",
      "nav.downloads": "下载",
      "running.title": "正在运行",
      "running.empty": "暂无运行中的服务",
      "running.stop": "停止 {name}",
      "running.stopAffected": "停止 {name}（受影响模型：{models}）",
      "running.multi": "端口 {port} · {id} · {count} 个模型",
      "running.single": "端口 {port} · {id}",
      "search.placeholder": "搜索名称、仓库、用途、文件",
      "search.clear": "清空搜索",
      "filter.button": "筛选",
      "filter.title": "筛选与排序",
      "filter.engine": "引擎",
      "filter.source": "来源",
      "filter.all": "全部",
      "filter.sort": "排序",
      "filter.sortDefault": "默认",
      "filter.sortName": "名称",
      "filter.sortSize": "文件大小",
      "filter.reset": "重置筛选与排序",
      "filter.active": "筛选与排序（已启用）",
      "categories.all": "全部",
      "categories.text": "文本与视觉",
      "categories.audio": "音频",
      "categories.image": "图像生成",
      "categories.vector": "向量与重排",
      "sub.all": "全部",
      "sub.chat": "对话",
      "sub.vision": "视觉",
      "sub.tts": "语音合成",
      "sub.asr": "语音识别",
      "sub.embedding": "嵌入",
      "sub.rerank": "重排",
      "sub.image": "图像",
      "tabs.all": "全部",
      "tabs.installed": "已下载",
      "tabs.running": "运行中",
      "tabs.downloading": "下载中",
      "status.ready": "已就绪",
      "status.partial": "未完成",
      "status.broken": "已损坏",
      "status.downloading": "下载中",
      "status.pending": "等待聊天确认",
      "status.running": "运行中",
      "status.starting": "启动中",
      "status.stopping": "停止中",
      "status.stopped": "已停止",
      "status.failed": "失败",
      "status.queued": "排队中",
      "status.verifying": "校验中",
      "status.installing": "安装中",
      "status.completed": "已完成",
      "status.cancelled": "已取消",
      "status.denied": "已拒绝",
      "status.expired": "已过期",
      "status.not_downloaded": "未下载",
      "status.downloaded": "已下载",
      "status.available": "可下载",
      "status.missing": "未安装",
      "status.loading": "加载中…",
      "status.canceling": "正在取消…",
      "mode.chat": "对话",
      "mode.vision": "视觉",
      "mode.embedding": "嵌入",
      "mode.rerank": "重排",
      "mode.tts": "语音合成",
      "mode.asr": "语音识别",
      "mode.image": "图像生成",
      "action.download": "下载",
      "action.downloadModel": "下载模型",
      "action.completeDownload": "补全文件",
      "action.installRuntime": "安装运行时",
      "action.start": "启动",
      "action.starting": "启动中…",
      "action.stop": "停止",
      "action.restart": "重启",
      "action.cancelDownload": "取消下载",
      "action.waitingApproval": "等待聊天确认",
      "action.continueDownload": "继续下载",
      "action.redownload": "重新下载",
      "action.manageInstances": "管理实例（{n}）",
      "action.cancelStart": "取消启动",
      "action.stopping": "停止中…",
      "action.copy": "复制",
      "action.copied": "已复制",
      "action.copyName": "复制名称",
      "action.more": "更多操作",
      "action.details": "详情",
      "action.manage": "管理",
      "action.openFolder": "打开目录",
      "action.startSettings": "启动设置",
      "action.relatedServices": "查看关联服务",
      "action.delete": "删除",
      "action.close": "关闭",
      "action.retry": "重试启动",
      "action.copyAddress": "复制 API 地址",
      "action.install": "安装",
      "action.goInstall": "安装运行时",
      "action.query": "查询版本",
      "action.loadMore": "加载更多",
      "action.showAll": "查看全部",
      "action.clearFilters": "清除筛选",
      "action.refresh": "刷新",
      "empty.models.title": "还没有本地模型",
      "empty.models.hint": "从下方预设选择，或从 Hugging Face / ModelScope 自行下载。提交后请在聊天审批卡片中确认。",
      "empty.filtered.title": "没有符合当前条件的模型",
      "empty.filtered.hint": "尝试修改搜索、分类、状态或筛选条件。",
      "empty.status.title": "该状态下没有模型",
      "empty.status.hint": "切换到全部或其他状态页签。",
      "empty.loading.title": "正在加载本地模型…",
      "empty.offline.title": "无法连接本地模型服务",
      "empty.offline.hint": "应用服务暂无响应。请先启动「本地模型」，然后刷新。",
      "empty.runtimes.title": "尚未安装运行时",
      "empty.runtimes.hint": "选择引擎、后端和发布版本，查询版本后安装对应运行时。",
      "empty.instances.title": "还没有推理服务",
      "empty.instances.hint": "为已就绪的模型选择匹配的运行时启动服务，推理接口仅在本机回环地址可用。",
      "empty.downloads.title": "还没有下载任务",
      "empty.downloads.hint": "模型和运行时下载会在这里显示审批、进度和续传状态。",
      "card.meta.purpose": "用途",
      "card.meta.source": "来源",
      "card.meta.size": "大小",
      "card.meta.quant": "量化",
      "card.progress.indeterminate": "大小未知 · {phase}",
      "card.progress.bytes": "{done} / {total}",
      "card.error": "最近错误：{code}：{message}",
      "card.resume": "已保留部分数据，可继续下载。",
      "card.instances": "{n} 个运行中",
      "detail.title": "模型详情",
      "detail.source": "来源",
      "detail.repository": "仓库",
      "detail.revision": "版本",
      "detail.engine": "引擎",
      "detail.purpose": "用途",
      "detail.size": "大小",
      "detail.components": "组件",
      "detail.verification": "校验",
      "detail.instances": "关联服务",
      "detail.noInstances": "暂无服务使用该模型。",
      "detail.fullSha": "完整 SHA-256：{sha}",
      "detail.verification.local_only": "local_only（本地计算 SHA-256）",
      "detail.verification.sha256": "SHA-256（仓库元数据）",
      "detail.verification.sha256_declared": "SHA-256（提交声明）",
      "detail.runtime": "运行时",
      "detail.runtimes": "支持的运行时",
      "detail.runtimeBuiltin": "内置",
      "detail.runtimeMissing": "尚未安装兼容 {engine} 的运行时。",
      "detail.start": "启动",
      "detail.startHost": "加载到宿主 {endpoint}，无子进程端口。",
      "detail.startPort": "使用运行时 {runtime} 启动。除非指定端口，否则自动分配本机回环端口。",
      "detail.fileLink": "打开文件链接",
      "detail.catalog": "预设",
      "detail.about": "介绍",
      "detail.noDescription": "这个模型还没有详细介绍。",
      "detail.filesDir": "本地文件",
      "detail.deleteHint": "删除会永久移除模型目录及其文件。",
      "manage.title": "管理",
      "manage.voice": "音色",
      "manage.voiceHint": "选择音色后点启动。之后在卡片上启动时会沿用这次选择。",
      "manage.voiceHintRunning": "选择音色后点重启。之后在卡片上启动时会沿用这次选择。",
      "manage.voiceSaved": "已将音色设为{voice}。",
      "manage.noVoiceAsr": "这是语音识别模型，没有可切换的朗读音色。",
      "manage.noVoiceFixed": "这个模型没有可切换的音色。如有声音，在启动时即由权重决定。",
      "manage.loaded": "该朗读引擎正在运行。更换音色或旋钮会用于下一次朗读。",
      "manage.notLoaded": "启动使用这里选择的音色和旋钮。之后在卡片上启动也会用同一套设置。",
      "manage.gender.female": "女声",
      "manage.gender.male": "男声",
      "manage.gender.neutral": "中性",
      "manage.gender.child": "童声",
      "manage.knobs": "声音旋钮",
      "manage.place": "在哪儿说",
      "manage.knob.pitch": "音高",
      "manage.knob.range": "语调起伏",
      "manage.knob.tract": "嗓门粗细",
      "manage.knob.speed": "语速",
      "manage.knob.cord": "声带",
      "manage.knob.air": "气流",
      "manage.knob.shake": "发抖",
      "manage.knob.crowd": "一起说",
      "manage.knob.original": "原样",
      "manage.knob.flat": "一条直线",
      "manage.knob.off": "关掉",
      "manage.knob.none": "不抖",
      "manage.knob.thin": "细 {value}",
      "manage.knob.thick": "粗 {value}",
      "manage.knob.semitone": "{value} 个半音",
      "manage.knob.speakers": "{n} 颗绿豆",
      "manage.place.none": "身边",
      "manage.place.phone": "电话里",
      "manage.place.cave": "山洞里",
      "manage.place.horn": "大喇叭",
      "voice.suqing": "苏晴",
      "voice.linxi": "林溪",
      "voice.luchuan": "陆川",
      "voice.zhima": "芝麻",
      "voice.lvdou": "绿豆",
      "voice.robot": "机器人",
      "voice.child": "小朋友",
      "voice.uncle": "大叔",
      "voice.elf": "小精灵",
      "voice.drama": "戏精",
      "voice.cold": "冻僵了",
      "voice.crowd": "一群绿豆",
      "detail.occupied": "正在被 {ids} 占用，请先停止对应服务再删除。",
      "detail.pending": "等待聊天确认。",
      "download.title": "下载模型",
      "download.source": "来源",
      "download.repo": "仓库（owner/name）",
      "download.revision": "分支 / 提交",
      "download.repoPlaceholder": "org/repo",
      "download.revisionPlaceholder": "main / 提交哈希",
      "download.prefix": "路径前缀（可选）",
      "download.files": "文件",
      "download.noFiles": "输入仓库后获取文件列表，再选择需要下载的组件。",
      "download.listFiles": "获取文件",
      "download.selected": "已选 {n} 个 · 约 {size}",
      "download.name": "展示名称",
      "download.engine": "引擎",
      "download.mode": "模式",
      "download.family": "音频家族",
      "download.familyPlaceholder": "例如 kokoro",
      "download.task": "音频任务",
      "download.submit": "提交下载",
      "download.submitting": "正在提交…",
      "download.needRepo": "请输入 owner/name 形式的仓库。",
      "download.needFiles": "至少选择一个文件，并为每个文件指定角色。",
      "download.needName": "请输入展示名称。",
      "download.needFamily": "音频模型必须填写家族。",
      "download.sensevoice": "预填 SenseVoice Small（ModelScope）",
      "download.militts": "预填 mili-tts（Hugging Face）",
      "download.hostRecipesHint": "宿主引擎无需安装 ZIP。预填 SenseVoice 或目录里的朗读模型后，用对应内置运行时启动即可。",
      "download.catalogs": "支持的预设",
      "download.catalogsHint": "文件链接、运行时和启动命令已写在模型目录中。提交后请在聊天审批卡片中确认。",
      "download.catalogAction": "下载 {name}",
      "runtimes.builtin": "内置宿主运行时：ONNX Runtime 用于 SenseVoice 语音识别（Apple 上走 CoreML），mili-tts / 芝麻 TTS / 绿豆 TTS 用于朗读。模型中心分别启动，可以同时运行。无需安装 ZIP。",
      "runtimes.builtinNameOnnx": "内置 ONNX Runtime",
      "runtimes.builtinNameMili": "内置 mili-tts",
      "runtimes.builtinNameZhima": "内置芝麻 TTS",
      "runtimes.builtinNameLvdou": "内置绿豆 TTS",
      "start.hostAsr": "该引擎连同 Silero VAD 一起加载到宿主。聊天麦克风使用本机 GET/POST /api/asr 流式识别（无子进程端口）。",
      "start.hostTts": "该引擎加载到宿主。聊天朗读使用本机 GET/POST /api/tts（无子进程端口）。",
      "download.role": "角色",
      "download.verification": "校验：{v}",
      "download.waiting": "等待聊天审批卡片确认。",
      "download.fetchFailed": "获取文件列表失败：{message}",
      "download.noMatches": "该仓库或前缀没有返回文件。",
      "start.title": "启动服务",
      "start.models": "模型",
      "start.noModels": "尚未安装就绪的模型，请先下载模型。",
      "start.audioHint": "音频实例可同时服务多个兼容模型。",
      "start.runtime": "运行时",
      "start.noRuntime": "没有与 {engine} 匹配的已就绪运行时。",
      "start.noRuntimeHint": "请前往“运行时”查询版本并安装，已选模型会保留。",
      "start.port": "端口（可选）",
      "start.portPlaceholder": "自动分配空闲端口",
      "start.portHint": "仅绑定 127.0.0.1；留空会自动分配空闲端口。",
      "start.deps": "依赖检查",
      "start.deps.ok": "组件完整：{roles}",
      "start.deps.missing": "缺少组件：{roles}",
      "start.submit": "启动服务",
      "start.needModel": "请至少选择一个已就绪模型。",
      "start.needRuntime": "请选择兼容的运行时。",
      "start.needPort": "端口必须是 1024 到 65535 之间的整数。",
      "start.pending": "等待聊天审批卡片确认。",
      "instances.dialog.title": "{name} 的实例",
      "instances.dialog.empty": "该模型暂无活动实例。",
      "instances.dialog.hint": "同一模型的多个实例按端口和实例 ID 区分，停止只影响所选实例。",
      "runtimes.install": "安装运行时",
      "runtimes.form.title": "安装运行时",
      "runtimes.engine": "引擎",
      "runtimes.backend": "后端",
      "runtimes.tag": "发布版本",
      "runtimes.tagPlaceholder": "latest 或确切 tag",
      "runtimes.variant": "变体（可选）",
      "runtimes.variantPlaceholder": "例如 cuda-12.4 或 vulkan",
      "runtimes.variantHint": "同一发布有多个 CUDA 构建时必须明确指定。",
      "runtimes.available": "可选构建",
      "runtimes.noBuilds": "没有找到匹配的 Windows x64 服务包。",
      "runtimes.queryHint": "选择引擎与后端后查询版本。只有聊天卡片批准后才会开始下载。",
      "runtimes.installed": "已安装运行时",
      "runtimes.deps": "配套依赖：{deps}",
      "runtimes.depsNone": "无额外依赖包",
      "runtimes.total": "下载总量：{size}",
      "runtimes.checksumOk": "已有可信 SHA-256",
      "runtimes.checksumMissing": "缺少可信 SHA-256",
      "runtimes.occupied": "正在被 {ids} 占用",
      "runtimes.downloading": "下载中",
      "runtimes.installAction": "安装",
      "instances.loadMode.eager": "已加载（立即加载）",
      "instances.loadMode.registered": "已注册，按需加载",
      "instances.loadMode.loaded": "已加载",
      "instances.models": "模型",
      "instances.runtime": "运行时",
      "instances.port": "端口",
      "instances.log": "日志",
      "instances.noLog": "暂无日志输出。",
      "instances.addressHint": "仅在运行 harness 的机器上可用。",
      "instances.retry": "重试启动",
      "instances.stop": "停止",
      "instances.retryPrefills": "启动弹窗已带入该实例的运行时和模型，由你确认后再启动。",
      "downloads.pending": "等待聊天确认",
      "downloads.pendingHint": "请在聊天区域批准或拒绝审批卡片。本页会自动刷新；关闭页面不会取消已受理任务。",
      "downloads.noPending": "当前没有等待审批的操作。",
      "downloads.tasks": "任务",
      "downloads.recentOps": "最近操作",
      "downloads.noOps": "暂无操作记录。",
      "downloads.resumable": "可保留部分数据并续传",
      "downloads.notResumable": "仅本地校验和，需重新下载",
      "downloads.kind.model": "模型",
      "downloads.kind.runtime": "运行时",
      "downloads.retry": "重试",
      "downloads.attempt": "{done} / {total}",
      "downloads.unknownTotal": "大小未知",
      "downloads.current": "当前文件：{file}",
      "downloads.opError": "{code}：{message}",
      "downloads.cancel": "取消下载",
      "toast.pending": "等待聊天审批卡片确认。",
      "toast.accepted": "请求已受理。",
      "toast.starting": "正在启动…",
      "toast.restarting": "正在重启…",
      "toast.failed": "请求失败：{code} {message}",
      "toast.copied": "已复制到剪贴板。",
      "toast.copyFailed": "复制到剪贴板失败。",
      "toast.offline": "连接已断开，正在重试…",
      "toast.reset": "已重置筛选与排序。",
      "toast.deleteBusy": "无法删除：{reason}",
      "toast.folderOpened": "已打开模型目录。",
      "toast.folderMissing": "这个模型还没有本地目录。",
      "toast.waiting": "正在等待聊天审批卡片。",
      "toast.installedPreselect": "已预选引擎 {engine}，请查询版本并安装运行时；已选模型会保留。",
      "copy.addressHint": "复制本机回环 API 地址，仅在运行 harness 的机器上可用。",
      "conn.online": "已连接",
      "conn.connecting": "连接中…",
      "conn.offline": "重新连接中…",
      "summary": "{models} 个模型 · {instances} 个服务 · {downloads} 个进行中下载",
      "updated": "更新于 {time}",
      "reason.occupied": "正被 {ids} 占用",
      "reason.pending": "等待审批",
      "reason.downloading": "正在下载",
      "reason.notInstalled": "尚未下载，没有本地目录",
      "action.retryDownload": "重试下载",
      "action.copyAddressShort": "复制地址",
    },
  };

  var lang = "en";
  function initialLang() {
    if (Theme && typeof Theme.initialLocale === "function") {
      lang = Theme.initialLocale() === "zh" ? "zh" : "en";
    } else {
      lang = (navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
    }
  }
  function tr(key, params) {
    var table = COPY[lang] || COPY.en;
    var text = table[key];
    if (text === undefined) text = COPY.en[key];
    if (text === undefined) text = key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  // ---------------------------------------------------------------------------
  // DOM helpers
  // ---------------------------------------------------------------------------
  function el(tag, props, children) {
    var node = document.createElement(tag);
    if (props) {
      Object.keys(props).forEach(function (key) {
        var value = props[key];
        if (value === undefined || value === null || value === false) return;
        if (key === "text") node.textContent = String(value);
        else if (key === "html") node.innerHTML = value;
        else if (key === "class") node.className = value;
        else if (key === "dataset") {
          Object.keys(value).forEach(function (name) {
            if (value[name] !== undefined && value[name] !== null) node.dataset[name] = String(value[name]);
          });
        } else if (key.indexOf("on") === 0 && typeof value === "function") {
          node.addEventListener(key.slice(2).toLowerCase(), value);
        } else if (key === "disabled" || key === "checked" || key === "selected") {
          node[key] = Boolean(value);
          if (value) node.setAttribute(key === "disabled" ? "disabled" : key, "");
        } else {
          node.setAttribute(key, value === true ? "" : String(value));
        }
      });
    }
    function append(kid) {
      if (kid === undefined || kid === null || kid === false) return;
      if (Array.isArray(kid)) {
        kid.forEach(append);
      } else if (kid.nodeType === 1 || kid.nodeType === 3 || kid.nodeType === 11) {
        node.appendChild(kid);
      } else {
        node.appendChild(document.createTextNode(String(kid)));
      }
    }
    append(children);
    return node;
  }

  function clear(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function requestId(prefix) {
    var random = Math.random().toString(36).slice(2, 10) + Date.now().toString(36);
    return (prefix || "ui") + "-" + random;
  }

  // ---------------------------------------------------------------------------
  // Application state
  // ---------------------------------------------------------------------------
  var state = {
    view: "models",
    data: null,
    applied: null,
    conn: "connecting",
    loading: false,
    dirty: false,
    seq: 0,
    seqApplied: 0,
    search: "",
    category: "all",
    subcategory: "all",
    engine: "all",
    source: "all",
    sort: "default",
    direction: "asc",
    status: "all",
    filterOpen: false,
    menuFor: null,
    runningOpen: false,
    dialog: null,
    busy: {},
    busyRequests: {},
    toastTimer: null,
    events: null,
    hostEvents: null,
    retryTimer: null,
    eventRetry: null,
    unloaded: false,
    loadedOnce: false,
    dataError: "",
    runtimeForm: { engine: "llama.cpp", backend: "cuda", tag: "latest", variant: "", builds: null, loading: false, error: "" },
    runtimeSeq: 0,
    highlightInstance: null,
    gridSignature: "",
    focusInstance: null,
    seenOps: {},
  };
  var dialogEl = byId("dialog");
  var dialogKeyHandler = null;

  function setBusy(key, value) {
    if (value) state.busy[key] = true;
    else delete state.busy[key];
  }

  function isBusy(key) {
    return Boolean(state.busy[key]);
  }

  function primaryBusyKey(action, model) {
    if (!action || !model) return "";
    if (action.key === "stop" || action.key === "cancel_start") return "stop:" + action.instanceId;
    if (action.key === "cancel_download") return "cancel:" + (action.downloadId || model.download_id || model.id);
    if (action.kind === "start") return "start:" + model.id;
    if (action.kind === "catalog_download" || action.kind === "model_download" || action.kind === "model_download_manifest") {
      return "primary:" + model.id;
    }
    return "primary:" + model.id;
  }

  function toast(message, isError) {
    var node = byId("toast");
    node.textContent = message;
    node.className = "lm-toast" + (isError ? " is-error" : "");
    node.hidden = false;
    byId("live").textContent = message;
    if (state.toastTimer) clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(function () {
      node.hidden = true;
      state.toastTimer = null;
    }, 3600);
  }

  function announce(message) {
    byId("live").textContent = message;
  }

  // ---------------------------------------------------------------------------
  // API
  // ---------------------------------------------------------------------------
  function callAction(name, args) {
    return fetch(API + "/actions/" + encodeURIComponent(name), {
      method: "POST",
      cache: "no-store",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(args || {}),
    }).then(function (response) {
      return response
        .json()
        .catch(function () {
          return null;
        })
        .then(function (payload) {
          if (!response.ok) {
            var error = new Error((payload && payload.message) || "HTTP " + response.status);
            error.code = (payload && payload.code) || "SERVICE_FAILED";
            error.httpStatus = response.status;
            throw error;
          }
          return payload;
        });
    });
  }

  function writeToastKey(action, result) {
    if (result && result.pending_approval) return tr("toast.pending");
    if (action === "engine_start") return tr("toast.starting");
    if (action === "engine_restart") return tr("toast.restarting");
    return tr("toast.accepted");
  }

  function noticeOperationOutcomes(incoming) {
    var next = {};
    ((incoming && incoming.operations) || []).forEach(function (op) {
      if (!op || !op.id) return;
      var prev = state.seenOps[op.id];
      next[op.id] = op.status;
      if (prev === "running" && (op.status === "failed" || op.status === "rejected" || op.status === "denied")) {
        var err = op.error || {};
        toast(
          tr("toast.failed", {
            code: err.code || "SERVICE_FAILED",
            message: err.message || "",
          }),
          true
        );
      }
    });
    state.seenOps = next;
  }

  function submitWrite(action, args, intentKey) {
    if (isBusy(intentKey)) return;
    var key = intentKey || action;
    var id = state.busyRequests[key] || requestId("ui");
    state.busyRequests[key] = id;
    setBusy(key, true);
    state.gridSignature = "";
    renderCurrentViewOnly();
    var payload = Object.assign({}, args || {}, { request_id: id });
    callAction(action, payload)
      .then(function (result) {
        delete state.busyRequests[key];
        delete state.busy[key];
        state.gridSignature = "";
        toast(writeToastKey(action, result), false);
        renderCurrentViewOnly();
        loadState();
      })
      .catch(function (error) {
        delete state.busy[key];
        if (error.httpStatus) {
          delete state.busyRequests[key];
        }
        state.gridSignature = "";
        toast(tr("toast.failed", { code: error.code || "SERVICE_FAILED", message: error.message || "" }), true);
        renderCurrentViewOnly();
      });
  }

  // ---------------------------------------------------------------------------
  // State loading, SSE and polling
  // ---------------------------------------------------------------------------
  function hasActiveWork(data) {
    if (!data) return false;
    if ((data.downloads || []).some(function (item) {
      return Lib.ACTIVE_DOWNLOAD[item.phase];
    })) return true;
    if ((data.instances || []).some(function (item) {
      return item.status === "starting" || item.status === "stopping";
    })) return true;
    if ((data.operations || []).some(function (item) {
      return item.status === "pending_approval" || item.status === "running";
    })) return true;
    return false;
  }

  function loadState() {
    if (state.loading) {
      state.dirty = true;
      return;
    }
    state.loading = true;
    var seq = ++state.seq;
    fetch(API + "/state", { cache: "no-store" })
      .then(function (response) {
        if (!response.ok) {
          return response
            .json()
            .catch(function () {
              return {};
            })
            .then(function (payload) {
              var error = new Error(payload.message || "HTTP " + response.status);
              error.code = payload.code || "SERVICE_FAILED";
              error.httpStatus = response.status;
              throw error;
            });
        }
        return response.json();
      })
      .then(function (incoming) {
        if (seq < state.seqApplied) return;
        if (!Lib.reconcileState(state.applied, incoming)) return;
        state.seqApplied = seq;
        state.applied = { generation: incoming.generation, revision: incoming.revision };
        noticeOperationOutcomes(incoming);
        state.data = incoming;
        state.dataError = "";
        state.loadedOnce = true;
        state.conn = "online";
        if (state.focusInstance) {
          state.highlightInstance = state.focusInstance;
          state.focusInstance = null;
        }
        renderAll();
      })
      .catch(function (error) {
        state.conn = "offline";
        state.dataError = (error && (error.message || error.code)) || "";
        renderAll();
        if (!state.retryTimer && !state.unloaded) {
          state.retryTimer = setTimeout(function () {
            state.retryTimer = null;
            loadState();
          }, 2000);
        }
      })
      .finally(function () {
        state.loading = false;
        if (state.dirty) {
          state.dirty = false;
          loadState();
        }
      });
  }

  function scheduleFetch(delay) {
    if (state.unloaded) return;
    if (state.fetchTimer) return;
    state.fetchTimer = setTimeout(function () {
      state.fetchTimer = null;
      loadState();
    }, delay || 60);
  }

  function connectEvents() {
    if (state.unloaded || typeof EventSource === "undefined") return;
    if (state.events) {
      try {
        state.events.close();
      } catch (error) {
        /* ignore */
      }
    }
    var source = new EventSource(API + "/events");
    state.events = source;
    var onFrame = function () {
      scheduleFetch(60);
    };
    source.addEventListener("ready", onFrame);
    source.addEventListener("state", onFrame);
    source.onopen = function () {
      state.conn = "online";
      renderConn();
      scheduleFetch(60);
    };
    source.onerror = function () {
      try {
        source.close();
      } catch (error) {
        /* ignore */
      }
      if (state.events === source) state.events = null;
      if (state.eventRetry || state.unloaded) return;
      state.eventRetry = setTimeout(function () {
        state.eventRetry = null;
        connectEvents();
      }, 1500);
    };
  }

  function connectHostActivity() {
    if (state.unloaded || typeof EventSource === "undefined") return;
    try {
      var source = new EventSource(base + "/host/activity/events");
      state.hostEvents = source;
      source.addEventListener("snapshot", function () {
        scheduleFetch(80);
      });
      source.addEventListener("activity", function () {
        scheduleFetch(80);
      });
      source.onerror = function () {
        /* Browser reconnects SSE automatically. */
      };
    } catch (error) {
      /* host activity is a refresh hint only */
    }
  }

  function startPolling() {
    setInterval(function () {
      if (state.unloaded || document.hidden) return;
      if (hasActiveWork(state.data)) loadState();
    }, 1000);
  }

  // ---------------------------------------------------------------------------
  // Rendering: chrome and sidebar
  // ---------------------------------------------------------------------------
  function updateLang() {
    if (Theme && typeof Theme.get === "function") {
      var settings = Theme.get();
      if (settings && settings.locale) lang = settings.locale === "zh" ? "zh" : "en";
    }
  }

  function applyI18n() {
    document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
    document.title = tr("brand");
    byId("brand-name").textContent = tr("brand");
    document.querySelectorAll("[data-i18n]").forEach(function (node) {
      var key = node.getAttribute("data-i18n");
      node.textContent = tr(key);
    });
    byId("view-title").textContent = tr("nav.models");
    var search = byId("search");
    search.placeholder = tr("search.placeholder");
    search.setAttribute("aria-label", tr("search.placeholder"));
    byId("search-clear").setAttribute("aria-label", tr("search.clear"));
    byId("filter-close").setAttribute("aria-label", tr("action.close"));
  }

  function renderNav() {
    document.querySelectorAll(".lm-nav-btn").forEach(function (btn) {
      if (btn.dataset.nav === state.view) btn.setAttribute("aria-current", "page");
      else btn.removeAttribute("aria-current");
    });
    document.querySelectorAll("[data-toolbar]").forEach(function (group) {
      group.hidden = group.dataset.toolbar !== state.view;
    });
    document.querySelectorAll(".lm-view").forEach(function (view) {
      view.hidden = view.id !== state.view + "-view";
    });
  }

  function renderToolbar() {
    byId("search").value = state.search;
    byId("search-clear").hidden = !state.search;
    document.querySelectorAll('input[name="filter-engine"]').forEach(function (input) {
      input.checked = input.value === state.engine;
    });
    document.querySelectorAll('input[name="filter-source"]').forEach(function (input) {
      input.checked = input.value === state.source;
    });
    var filterActive = Lib.isFilterButtonNonDefault(state);
    var filterBtn = byId("filter-btn");
    filterBtn.setAttribute("aria-expanded", state.filterOpen ? "true" : "false");
    filterBtn.setAttribute("aria-label", filterActive ? tr("filter.active") : tr("filter.button"));
    byId("filter-dot").hidden = !filterActive;
    byId("filter-pop").hidden = !state.filterOpen;
    byId("filter-reset").disabled = Lib.isDefaultView(state);
    document.querySelectorAll(".lm-sort-btn").forEach(function (btn) {
      var value = btn.dataset.sort;
      var active = state.sort === value;
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      var dir = btn.querySelector(".lm-sort-dir");
      if (dir) {
        clear(dir);
        if (active && value !== "default") {
          dir.appendChild(iconSpan(state.direction === "desc" ? "arrowDown" : "arrowUp", 12));
        }
      }
      var label = tr(value === "default" ? "filter.sortDefault" : value === "name" ? "filter.sortName" : "filter.sortSize");
      btn.setAttribute(
        "aria-label",
        active && value !== "default"
          ? label + " (" + (state.direction === "desc" ? (lang === "zh" ? "降序" : "descending") : lang === "zh" ? "升序" : "ascending") + ")"
          : label
      );
    });
    byId("runtime-install-open").setAttribute("aria-label", tr("runtimes.install"));
  }

  function renderConn() {
    var node = byId("conn-status");
    var key = state.conn === "online" ? "conn.online" : state.conn === "offline" ? "conn.offline" : "conn.connecting";
    node.textContent = tr(key);
    node.className = "lm-conn" + (state.conn === "offline" ? " is-offline" : state.conn === "connecting" ? " is-connecting" : "");
    var data = state.data;
    byId("summary-counts").textContent = data
      ? tr("summary", {
          models: viewModels().length,
          instances: (data.instances || []).filter(function (item) {
            return item.status === "ready";
          }).length,
          downloads: (data.downloads || []).filter(function (item) {
            return Lib.ACTIVE_DOWNLOAD[item.phase];
          }).length,
        })
      : "";
    if (data && data.updated_at) {
      var date = new Date(data.updated_at);
      var time = isNaN(date.getTime()) ? "" : date.toLocaleTimeString(lang === "zh" ? "zh-CN" : "en-US", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
      byId("last-updated").textContent = tr("updated", { time: time });
    } else {
      byId("last-updated").textContent = "";
    }
  }

  function modelName(data, id) {
    var model = (data.models || []).find(function (item) {
      return item.id === id;
    });
    return model ? model.name || model.id : id;
  }

  function renderSidebar() {
    var data = state.data || { instances: [], models: [] };
    var ready = Lib.readyInstances(data.instances || []);
    var panel = byId("running-panel");
    panel.classList.toggle("is-open", state.runningOpen);
    var toggle = byId("running-toggle");
    toggle.setAttribute("aria-expanded", state.runningOpen ? "true" : "false");
    byId("running-count").textContent = String(ready.length);
    byId("running-empty").hidden = ready.length > 0;
    var list = clear(byId("running-list"));
    ready.forEach(function (instance) {
      var names = (instance.models || []).map(function (item) {
        return item.name || item.id;
      });
      if (!names.length) names = (instance.model_ids || []).map(function (id) {
        return modelName(data, id);
      });
      var label = names.join(" / ") || instance.name || instance.id;
      var count = names.length || 1;
      var meta =
        count > 1
          ? tr("running.multi", { port: instance.port, id: instance.id, count: count })
          : tr("running.single", { port: instance.port, id: instance.id });
      var body = el(
        "button",
        {
          type: "button",
          class: "lm-run-item-body",
          "data-act": "open-instance",
          "data-instance-id": instance.id,
          "data-focus-key": "run:" + instance.id,
          title: label + " · " + meta,
        },
        [el("span", { class: "lm-run-name", text: label }), el("span", { class: "lm-run-meta", text: meta })]
      );
      var stop = el(
        "button",
        {
          type: "button",
          class: "lm-icon-btn",
          "data-act": "stop-instance",
          "data-instance-id": instance.id,
          "data-focus-key": "run-stop:" + instance.id,
          "aria-label": tr("running.stopAffected", { name: label, models: names.join(", ") }),
          title: tr("running.stopAffected", { name: label, models: names.join(", ") }),
        },
        iconSpan("stop", 14)
      );
      list.appendChild(el("div", { class: "lm-run-item", role: "listitem" }, [body, stop]));
    });
  }

  // ---------------------------------------------------------------------------
  // Rendering: models view
  // ---------------------------------------------------------------------------
  function viewContext() {
    var data = state.data || {};
    return {
      instances: data.instances || [],
      downloads: data.downloads || [],
      operations: data.operations || [],
      runtimes: data.runtimes || [],
    };
  }

  function viewModels() {
    var data = state.data || {};
    return Lib.mergeCatalogModels(data.models || [], data.catalog || [], lang);
  }

  function statusLabel(status) {
    var key = "status." + status;
    var text = tr(key);
    return text === key ? status || "" : text;
  }

  function modeLabel(model) {
    var mode = model.task || model.mode;
    var key = "mode." + mode;
    var text = tr(key);
    return text === key ? mode || "" : text;
  }

  function primaryLabel(action, model, ctx) {
    if (!action) return "";
    if (action.key === "waiting_approval") return tr("action.waitingApproval");
    if (action.key === "cancel_download") return tr("action.cancelDownload");
    if (action.key === "continue_download") return tr("action.continueDownload");
    if (action.key === "redownload") return tr("action.redownload");
    if (action.key === "cancel_start") return tr("action.cancelStart");
    if (action.key === "stopping") return tr("action.stopping");
    if (action.key === "starting") return tr("action.starting");
    if (action.key === "stop") return tr("action.stop");
    if (action.key === "start") return tr("action.start");
    if (action.key === "install_runtime") return tr("action.installRuntime");
    if (action.key === "manage_instances") {
      var count = Lib.activeInstancesForModel(ctx.instances, model.id).length;
      return tr("action.manageInstances", { n: count });
    }
    if (action.key === "details") return tr("action.details");
    if (action.key === "download") return tr("action.download");
    if (action.key === "complete_download") return tr("action.completeDownload");
    return tr("action.start");
  }

  function cardDisplayStatus(model, ctx) {
    var key = Lib.modelLifecycle(model, ctx);
    return { text: tr("status." + key), cls: "lm-status-" + key };
  }

  function latestDownload(model, ctx) {
    return Lib.latestDownloadForModel(ctx.downloads, model) || (ctx.downloads || []).find(function (item) {
      return item.id === model.download_id;
    }) || null;
  }

  function buildProgress(model, download) {
    if (!download) return null;
    if (!Lib.isDownloadActive(download) && download.phase !== "cancelled" && download.phase !== "failed") return null;
    var percent = Lib.progressPercent(download);
    var wrap = el("div", { class: "lm-card-progress" });
    var barClass = "lm-progress" + (percent === null ? " is-indeterminate" : "");
    var progress = el("div", { class: barClass, role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100" }, [
      el("div", { class: "lm-progress-bar", style: "width:" + (percent === null ? 40 : percent) + "%" }),
    ]);
    if (percent !== null) progress.setAttribute("aria-valuenow", String(Math.round(percent)));
    progress.dataset.progressId = download.id;
    var label;
    if (download.phase === "failed") {
      label = tr("card.error", {
        code: (download.error && download.error.code) || "DOWNLOAD_FAILED",
        message: (download.error && download.error.message) || "",
      });
    } else if (download.phase === "cancelled") {
      label = statusLabel("cancelled") + (download.resumable ? " · " + tr("card.resume") : "");
    } else if (percent === null) {
      label = tr("card.progress.indeterminate", { phase: statusLabel(download.phase) });
    } else {
      label = tr("card.progress.bytes", {
        done: Lib.formatBytes(download.bytes_written),
        total: Lib.formatBytes(download.total_bytes),
      });
    }
    wrap.appendChild(progress);
    wrap.appendChild(el("span", { class: "lm-progress-label", text: label, title: download.current_file || "" }));
    return wrap;
  }

  function buildCard(model, ctx) {
    var action = Lib.primaryAction(model, ctx);
    var display = cardDisplayStatus(model, ctx);
    var meta = [];
    meta.push(modeLabel(model));
    var catalog = model.catalog || null;
    var runtimeSpecs = Lib.catalogRuntimeList(model);
    if (runtimeSpecs.length) {
      runtimeSpecs.forEach(function (spec) {
        var label = spec.id || [spec.engine, spec.backend, spec.variant].filter(Boolean).join(" ");
        if (label) meta.push(label);
      });
    } else if (model.engine) meta.push(model.engine);
    var quant = Lib.inferQuantization(model.files || []);
    if (quant) meta.push(tr("card.meta.quant") + " " + quant);
    if (model.source) meta.push(model.source === "huggingface" ? "Hugging Face" : model.source === "modelscope" ? "ModelScope" : model.source === "github" ? "GitHub" : model.source);
    var size = Number(model.size_bytes) || Number(model.total_bytes) || 0;
    if (size > 0) meta.push(Lib.formatBytes(size));

    var copyBtn = el(
      "button",
      {
        type: "button",
        class: "lm-icon-btn",
        "data-act": "copy-name",
        "data-model-id": model.id,
        "data-focus-key": "copy:" + model.id,
        "aria-label": tr("action.copyName"),
        title: tr("action.copyName"),
      },
      iconSpan("copy", 14)
    );
    var nameBtn = el("button", {
      type: "button",
      class: "lm-card-name",
      "data-act": "open-detail",
      "data-model-id": model.id,
      "data-focus-key": "name:" + model.id,
      text: model.name || model.id,
      title: model.name || model.id,
    });
    var head = el("div", { class: "lm-card-head" }, [
      el("span", { class: "lm-avatar", "aria-hidden": "true", text: String(model.name || model.id || "?").trim().charAt(0).toUpperCase() || "?" }),
      el("div", { class: "lm-card-title-wrap" }, [nameBtn, el("span", { class: "lm-card-status " + display.cls, text: display.text })]),
      copyBtn,
    ]);

    var metaRow = el("div", { class: "lm-card-meta" }, meta.map(function (item) {
      return el("span", { text: item });
    }));
    var description = model.description || "";
    var descRow = el("div", { class: "lm-card-body" }, [
      el("p", { class: "lm-card-desc", text: description, title: description || null }),
    ]);

    var latest = latestDownload(model, ctx);
    var progress = buildProgress(model, latest);
    var errorText = "";
    if (model.status === "broken" || model.status === "partial") {
      errorText = model.problem || statusLabel(model.status);
    } else if (latest && latest.phase === "failed" && !Lib.isDownloadActive(latest)) {
      errorText = tr("card.error", {
        code: (latest.error && latest.error.code) || "DOWNLOAD_FAILED",
        message: (latest.error && latest.error.message) || "",
      });
    } else if (model.download_id && !latest) {
      errorText = "";
    }
    var footLeft = progress || el("div", { class: "lm-card-progress" }, [
      errorText ? el("span", { class: "lm-progress-label", text: errorText, title: errorText }) : null,
    ]);
    if (progress && errorText) {
      footLeft.appendChild(el("span", { class: "lm-progress-label", text: errorText, title: errorText }));
    }

    var busyKey = primaryBusyKey(action, model);
    var primaryDisabled = Boolean(action.disabled) || isBusy(busyKey);
    var showSpin = isBusy(busyKey) || action.key === "starting" || action.key === "stopping";
    var primary = el(
      "button",
      {
        type: "button",
        class: "lm-btn lm-btn-primary lm-btn-sm",
        "data-act": "primary",
        "data-model-id": model.id,
        "data-focus-key": "primary:" + model.id,
        disabled: primaryDisabled ? true : null,
        "aria-disabled": primaryDisabled ? "true" : null,
        title: action.key === "waiting_approval" ? tr("status.pending") : null,
      },
      [showSpin ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, primaryLabel(action, model, ctx)]
    );
    primary.dataset.actionKind = action.kind || "";
    primary.dataset.actionKey = action.key || "";

    var menuBtn = el(
      "button",
      {
        type: "button",
        class: "lm-icon-btn",
        "data-act": "toggle-menu",
        "data-model-id": model.id,
        "data-focus-key": "more:" + model.id,
        "aria-label": tr("action.more"),
        "aria-haspopup": "menu",
        "aria-expanded": state.menuFor === model.id ? "true" : "false",
        title: tr("action.more"),
      },
      iconSpan("more", 15)
    );
    var moreWrap = el("div", { class: "lm-card-more", "data-menu-root": model.id }, [menuBtn]);
    if (state.menuFor === model.id) moreWrap.appendChild(buildCardMenu(model, ctx));
    var actions = el("div", { class: "lm-card-actions" }, [primary, moreWrap]);
    var foot = el("div", { class: "lm-card-foot" }, [footLeft, actions]);
    return el("article", { class: "lm-card" + (state.menuFor === model.id ? " is-menu-open" : ""), role: "listitem", "data-model-id": model.id }, [head, metaRow, descRow, foot]);
  }

  function buildCardMenu(model, ctx) {
    var deleteBlock = deleteActionState(model, ctx);
    return el("div", { class: "lm-card-menu", role: "menu", "aria-label": tr("action.more") }, [
      el("button", { type: "button", class: "lm-menu-item", role: "menuitem", tabindex: "-1", "data-act": "open-detail", "data-focus-key": "menu:open-detail:" + model.id, "data-model-id": model.id }, [iconSpan("info", 14), tr("action.details")]),
      el("button", { type: "button", class: "lm-menu-item", role: "menuitem", tabindex: "-1", "data-act": "open-manage", "data-focus-key": "menu:open-manage:" + model.id, "data-model-id": model.id }, [iconSpan("sliders", 14), tr("action.manage")]),
      el(
        "button",
        {
          type: "button",
          class: "lm-menu-item lm-danger",
          role: "menuitem",
          tabindex: "-1",
          "data-focus-key": "menu:delete-model:" + model.id,
          "data-act": "delete-model",
          "data-model-id": model.id,
          "aria-disabled": deleteBlock.disabled ? "true" : null,
          "data-reason": deleteBlock.reason || null,
          title: deleteBlock.reason || tr("detail.deleteHint"),
        },
        [iconSpan("trash", 14), tr("action.delete")]
      ),
    ]);
  }

  function computeGridSignature(models, ctx) {
    return JSON.stringify(
      models.map(function (model) {
        var action = Lib.primaryAction(model, ctx);
        var latest = latestDownload(model, ctx);
        var display = cardDisplayStatus(model, ctx);
        return [
          model.id,
          model.name,
          model.status,
          model.engine,
          model.mode,
          model.size_bytes,
          display.text,
          action.key,
          action.instanceId || "",
          action.downloadId || "",
          latest ? latest.phase : "",
          latest && latest.error ? latest.error.code + latest.error.message : "",
          (model.files || []).length,
          isBusy(primaryBusyKey(action, model)) ? "busy" : "",
        ];
      })
    );
  }

  function updateProgressInPlace() {
    var data = state.data || {};
    (data.downloads || []).forEach(function (download) {
      var node = document.querySelector('[data-progress-id="' + String(download.id).replace(/"/g, '\\"') + '"]');
      if (!node) return;
      var percent = Lib.progressPercent(download);
      node.classList.toggle("is-indeterminate", percent === null);
      var bar = node.querySelector(".lm-progress-bar");
      if (bar) bar.style.width = (percent === null ? 40 : percent) + "%";
      if (percent !== null) node.setAttribute("aria-valuenow", String(Math.round(percent)));
      var label = node.nextElementSibling;
      if (label && label.classList.contains("lm-progress-label")) {
        var text;
        if (download.phase === "failed") {
          text = tr("card.error", {
            code: (download.error && download.error.code) || "DOWNLOAD_FAILED",
            message: (download.error && download.error.message) || "",
          });
        } else if (download.phase === "cancelled") {
          text = statusLabel("cancelled") + (download.resumable ? " · " + tr("card.resume") : "");
        } else if (percent === null) {
          text = tr("card.progress.indeterminate", { phase: statusLabel(download.phase) });
        } else {
          text = tr("card.progress.bytes", {
            done: Lib.formatBytes(download.bytes_written),
            total: Lib.formatBytes(download.total_bytes),
          });
        }
        label.textContent = text;
      }
    });
  }

  function renderModelsNav(filtered, ctx) {
    var nav = clear(byId("models-nav"));
    var categories = [
      ["all", "categories.all", []],
      ["text", "categories.text", ["chat", "vision"]],
      ["audio", "categories.audio", ["tts", "asr"]],
      ["image", "categories.image", ["image"]],
      ["vector", "categories.vector", ["embedding", "rerank"]],
    ];
    var catRow = el("div", { class: "lm-chip-row", role: "group", "aria-label": lang === "zh" ? "用途分类" : "Purpose categories" });
    categories.forEach(function (item) {
      var active = state.category === item[0];
      catRow.appendChild(
        el(
          "button",
          {
            type: "button",
            class: "lm-chip",
            "aria-pressed": active ? "true" : "false",
            "data-act": "category",
            "data-category": item[0],
            "data-focus-key": "cat:" + item[0],
            text: tr(item[1]),
          },
          []
        )
      );
    });
    nav.appendChild(catRow);
    var group = categories.find(function (item) {
      return item[0] === state.category;
    });
    if (group && group[2].length) {
      var subRow = el("div", { class: "lm-chip-row lm-subchips", role: "group", "aria-label": lang === "zh" ? "子分类" : "Subcategories" });
      ["all"].concat(group[2]).forEach(function (sub) {
        var active = state.subcategory === sub || (sub === "all" && state.subcategory === "all");
        subRow.appendChild(
          el(
            "button",
            {
              type: "button",
              class: "lm-chip",
              "aria-pressed": active ? "true" : "false",
              "data-act": "subcategory",
              "data-subcategory": sub,
              "data-focus-key": "sub:" + sub,
              text: sub === "all" ? tr("sub.all") : tr("sub." + sub),
            },
            []
          )
        );
      });
      nav.appendChild(subRow);
    }
    var counts = Lib.statusCounts(filtered, ctx.instances, ctx.downloads);
    var tabs = el("div", { class: "lm-status-tabs", role: "tablist", "aria-label": lang === "zh" ? "状态" : "Status" });
    [
      ["all", "tabs.all", counts.all],
      ["installed", "tabs.installed", counts.installed],
      ["running", "tabs.running", counts.running],
      ["downloading", "tabs.downloading", counts.downloading],
    ].forEach(function (tab) {
      tabs.appendChild(
        el(
          "button",
          {
            type: "button",
            class: "lm-tab",
            role: "tab",
            "aria-selected": state.status === tab[0] ? "true" : "false",
            "data-act": "status",
            "data-status": tab[0],
            "data-focus-key": "tab:" + tab[0],
          },
          [tr(tab[1]), el("span", { class: "lm-chip-count", text: String(tab[2]) })]
        )
      );
    });
    nav.appendChild(tabs);
  }

  function renderModelsView() {
    var data = state.data;
    var ctx = viewContext();
    var models = viewModels();
    var filtered = Lib.filteredModels(models, state);
    var banner = byId("banner");
    var grid = byId("models-grid");
    var empty = byId("models-empty");
    if (state.dataError) {
      banner.hidden = false;
      banner.className = "lm-banner is-error";
      banner.textContent = state.dataError;
    } else {
      banner.hidden = true;
      banner.className = "lm-banner";
    }
    if (!data) {
      try {
        renderModelsNav([], ctx);
      } catch (error) {
        /* categories are secondary to the empty/error explanation */
      }
      clear(grid);
      empty.hidden = false;
      if (state.dataError) {
        renderEmpty(empty, offlineEmpty("folder"));
      } else {
        renderEmpty(empty, { icon: "folder", title: tr("empty.loading.title") });
      }
      state.gridSignature = "";
      return;
    }
    renderModelsNav(filtered, ctx);
    var visible = Lib.applyStatusFilter(filtered, state.status, ctx);
    var sorted = Lib.sortModels(visible, state.sort, state.direction);
    var signature = computeGridSignature(sorted, ctx);
    if (signature === state.gridSignature && grid.childElementCount && state.activeViewRendered === "models") {
      updateProgressInPlace();
      renderEmptyStateIfNeeded(models, filtered, sorted, empty, grid);
      return;
    }
    state.gridSignature = signature;
    clear(grid);
    if (!models.length) {
      empty.hidden = false;
      renderEmpty(empty, { icon: "folder", title: tr("empty.models.title"), hint: tr("empty.models.hint"), action: "open-download", label: tr("action.downloadModel") });
      return;
    }
    if (!filtered.length) {
      empty.hidden = false;
      renderEmpty(empty, { icon: "search", title: tr("empty.filtered.title"), hint: tr("empty.filtered.hint"), action: "clear-filters", label: tr("action.clearFilters") });
      return;
    }
    if (!sorted.length) {
      empty.hidden = false;
      renderEmpty(empty, { icon: "filter", title: tr("empty.status.title"), hint: tr("empty.status.hint"), action: "status-all", label: tr("action.showAll") });
      return;
    }
    empty.hidden = true;
    clear(empty);
    sorted.forEach(function (model) {
      grid.appendChild(buildCard(model, ctx));
    });
    positionOpenMenu();
  }

  function renderEmptyStateIfNeeded(models, filtered, sorted, empty, grid) {
    if (!models.length) {
      grid.innerHTML = "";
      empty.hidden = false;
      renderEmpty(empty, { icon: "folder", title: tr("empty.models.title"), hint: tr("empty.models.hint"), action: "open-download", label: tr("action.downloadModel") });
    } else if (!filtered.length) {
      grid.innerHTML = "";
      empty.hidden = false;
      renderEmpty(empty, { icon: "search", title: tr("empty.filtered.title"), hint: tr("empty.filtered.hint"), action: "clear-filters", label: tr("action.clearFilters") });
    } else if (!sorted.length) {
      grid.innerHTML = "";
      empty.hidden = false;
      renderEmpty(empty, { icon: "filter", title: tr("empty.status.title"), hint: tr("empty.status.hint"), action: "status-all", label: tr("action.showAll") });
    } else {
      empty.hidden = true;
      if (!grid.childElementCount) {
        var ctx = viewContext();
        sorted.forEach(function (model) {
          grid.appendChild(buildCard(model, ctx));
        });
      }
    }
  }

  function renderEmpty(container, options) {
    var opts = typeof options === "string" ? { icon: options, title: arguments[2], hint: arguments[3], action: arguments[4], label: arguments[5] } : options;
    var host = container;
    clear(container);
    if (!container.classList.contains("lm-empty")) {
      host = el("div", { class: "lm-empty" });
      container.appendChild(host);
    }
    host.appendChild(el("div", { class: "lm-empty-icon" }, iconSpan(opts.icon || "info", 20)));
    host.appendChild(el("p", { class: "lm-empty-title", text: opts.title || "" }));
    if (opts.hint) host.appendChild(el("p", { class: "lm-empty-hint", text: opts.hint }));
    if (opts.action) {
      host.appendChild(
        el("button", {
          type: "button",
          class: "lm-btn lm-btn-primary",
          "data-act": opts.action,
          "data-focus-key": "empty-action",
          text: opts.label || "",
        })
      );
    }
  }

  function offlineEmpty(icon) {
    return {
      icon: icon || "info",
      title: tr("empty.offline.title"),
      hint: tr("empty.offline.hint"),
      action: "retry-state",
      label: tr("action.refresh"),
    };
  }

  function serviceErrorBanner() {
    if (!state.dataError) return null;
    return el("div", { class: "lm-banner is-error", role: "status", text: state.dataError });
  }

  // ---------------------------------------------------------------------------
  // Rendering: runtimes view
  // ---------------------------------------------------------------------------
  function renderRuntimesView() {
    var container = clear(byId("runtimes-view"));
    var form = state.runtimeForm;
    var formBox = el("section", { class: "lm-section", "aria-label": tr("runtimes.form.title") }, [
      el("h2", { class: "lm-section-title", text: tr("runtimes.form.title") }),
      el("p", { class: "lm-hint", text: tr("runtimes.queryHint") }),
      el("p", { class: "lm-hint", text: tr("runtimes.builtin") }),
      el("div", { class: "lm-runtime-form" }, [
        el("div", { class: "lm-field" }, [
          el("label", { for: "rf-engine", text: tr("runtimes.engine") }),
          el(
            "select",
            {
              id: "rf-engine",
              class: "lm-select",
              "data-rform": "engine",
              "data-focus-key": "rf-engine",
            },
            ["llama.cpp", "audio.cpp", "stable-diffusion.cpp"].map(function (engine) {
              return el("option", { value: engine, text: engine, selected: form.engine === engine });
            })
          ),
        ]),
        el("div", { class: "lm-field" }, [
          el("label", { for: "rf-backend", text: tr("runtimes.backend") }),
          el(
            "select",
            { id: "rf-backend", class: "lm-select", "data-rform": "backend", "data-focus-key": "rf-backend" },
            ["cuda", "vulkan"].map(function (backend) {
              return el("option", { value: backend, text: backend === "cuda" ? "CUDA" : "Vulkan", selected: form.backend === backend });
            })
          ),
        ]),
        el("div", { class: "lm-field" }, [
          el("label", { for: "rf-tag", text: tr("runtimes.tag") }),
          el("input", {
            id: "rf-tag",
            class: "lm-input",
            type: "text",
            value: form.tag,
            placeholder: tr("runtimes.tagPlaceholder"),
            autocomplete: "off",
            spellcheck: "false",
            "data-rform": "tag",
            "data-focus-key": "rf-tag",
          }),
        ]),
        el("div", { class: "lm-field" }, [
          el("label", { for: "rf-variant", text: tr("runtimes.variant") }),
          el("input", {
            id: "rf-variant",
            class: "lm-input",
            type: "text",
            value: form.variant,
            placeholder: tr("runtimes.variantPlaceholder"),
            autocomplete: "off",
            spellcheck: "false",
            "data-rform": "variant",
            "data-focus-key": "rf-variant",
            title: tr("runtimes.variantHint"),
          }),
        ]),
        el("div", { class: "lm-field-actions" }, [
          el(
            "button",
            {
              type: "button",
              class: "lm-btn lm-btn-primary",
              "data-act": "query-releases",
              "data-focus-key": "rf-query",
              disabled: form.loading,
            },
            [form.loading ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, tr("action.query")]
          ),
        ]),
      ]),
    ]);
    container.appendChild(formBox);
    if (form.error) {
      container.appendChild(el("div", { class: "lm-banner is-error", role: "status", text: form.error }));
    }
    if (form.builds) {
      var buildsSection = el("section", { class: "lm-section", "aria-label": tr("runtimes.available") }, [
        el("h2", { class: "lm-section-title", text: tr("runtimes.available") }),
      ]);
      if (!form.builds.length) {
        buildsSection.appendChild(el("p", { class: "lm-hint", text: tr("runtimes.noBuilds") }));
      } else {
        var buildList = el("div", { class: "lm-building-list" });
        form.builds.forEach(function (build) {
          var deps = (build.dependencies || []).length ? build.dependencies.join(", ") : tr("runtimes.depsNone");
          var busyKey = "runtime-install:" + build.engine + ":" + build.backend + ":" + build.tag + ":" + build.variant;
          buildList.appendChild(
            el("div", { class: "lm-building" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: build.tag + " · " + build.variant + " · " + build.backend }),
                el("span", { class: "lm-row-sub", text: tr("runtimes.deps", { deps: deps }) }),
                el("span", { class: "lm-row-sub", text: tr("runtimes.total", { size: Lib.formatBytes(build.total_bytes) }) }),
                el(
                  "span",
                  { class: "lm-row-sub " + (build.checksum_available ? "lm-status-ready" : "lm-status-failed"), text: build.checksum_available ? tr("runtimes.checksumOk") : tr("runtimes.checksumMissing") }
                ),
              ]),
              el(
                "button",
                {
                  type: "button",
                  class: "lm-btn lm-btn-primary lm-btn-sm",
                  "data-act": "install-build",
                  "data-engine": build.engine,
                  "data-backend": build.backend,
                  "data-tag": build.tag,
                  "data-variant": build.variant,
                  "data-focus-key": "install-build:" + build.engine + ":" + build.tag + ":" + build.variant,
                  disabled: !build.checksum_available || isBusy(busyKey),
                  title: build.checksum_available ? null : tr("runtimes.checksumMissing"),
                },
                [isBusy(busyKey) ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, tr("runtimes.installAction")]
              ),
            ])
          );
        });
        buildsSection.appendChild(buildList);
      }
      container.appendChild(buildsSection);
    }
    var data = state.data || { runtimes: [] };
    var runtimes = data.runtimes || [];
    var installedSection = el("section", { class: "lm-section", "aria-label": tr("runtimes.installed") }, [
      el("h2", { class: "lm-section-title", text: tr("runtimes.installed") }),
    ]);
    var banner = serviceErrorBanner();
    if (banner) container.insertBefore(banner, container.firstChild);
    if (!state.data) {
      if (state.dataError) renderEmpty(installedSection, offlineEmpty("cpu"));
      else installedSection.appendChild(el("p", { class: "lm-hint", text: tr("empty.loading.title") }));
    } else if (!runtimes.length) {
      renderEmpty(installedSection, { icon: "cpu", title: tr("empty.runtimes.title"), hint: tr("empty.runtimes.hint") });
    } else {
      var list = el("div", { class: "lm-list" });
      runtimes.forEach(function (runtime) {
        var occupied = runtime.occupied_by || [];
        var activeDownload = runtime.download_id && (runtime.status === "downloading" || Lib.ACTIVE_DOWNLOAD[runtime.download_phase]);
        var deleteDisabled = occupied.length > 0 || activeDownload;
        var reason = occupied.length
          ? tr("runtimes.occupied", { ids: occupied.join(", ") })
          : activeDownload
          ? tr("reason.downloading")
          : "";
        var busyKey = "delete-runtime:" + runtime.id;
        var statusText = statusLabel(runtime.status);
        if (runtime.download_phase && Lib.ACTIVE_DOWNLOAD[runtime.download_phase]) statusText = statusLabel(runtime.download_phase);
        list.appendChild(
          el("article", { class: "lm-row-card" }, [
            el("div", { class: "lm-row-top" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: runtime.builtin ? builtinRuntimeLabel(runtime) : (runtime.engine || "runtime") + " · " + (runtime.tag || "") + " · " + (runtime.variant || "") }),
                el("span", { class: "lm-row-sub", text: runtime.id }),
                el("div", { class: "lm-kv" }, [
                  el("span", { text: statusText, class: runtime.status === "ready" ? "lm-status-ready" : runtime.status === "broken" ? "lm-status-broken" : "lm-status-pending" }),
                  el("span", { text: (runtime.backend || "") + (runtime.size_bytes ? " · " + Lib.formatBytes(runtime.size_bytes) : "") }),
                  runtime.dependencies && runtime.dependencies.length ? el("span", { text: tr("runtimes.deps", { deps: runtime.dependencies.join(", ") }) }) : null,
                  runtime.problem ? el("span", { text: runtime.problem, class: "lm-status-failed" }) : null,
                  occupied.length ? el("span", { text: tr("runtimes.occupied", { ids: occupied.join(", ") }) }) : null,
                ]),
              ]),
              el("div", { class: "lm-row-actions" }, [
                activeDownload && runtime.download_id
                  ? el(
                      "button",
                      {
                        type: "button",
                        class: "lm-btn lm-btn-danger lm-btn-sm",
                        "data-act": "cancel-download",
                        "data-download-id": runtime.download_id,
                        "data-focus-key": "cancel-rt:" + runtime.download_id,
                        disabled: isBusy("cancel:" + runtime.download_id),
                      },
                      tr("action.cancelDownload")
                    )
                  : null,
                runtime.builtin
                  ? null
                  : el(
                  "button",
                  {
                    type: "button",
                    class: "lm-btn lm-btn-danger lm-btn-sm",
                    "data-act": "delete-runtime",
                    "data-runtime-id": runtime.id,
                    "data-focus-key": "delete-runtime:" + runtime.id,
                    "aria-disabled": deleteDisabled ? "true" : null,
                    title: reason || tr("action.delete"),
                    disabled: isBusy(busyKey),
                  },
                  [isBusy(busyKey) ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, tr("action.delete")]
                ),
              ]),
            ]),
          ])
        );
      });
      installedSection.appendChild(list);
    }
    container.appendChild(installedSection);
  }

  // ---------------------------------------------------------------------------
  // Rendering: instances view
  // ---------------------------------------------------------------------------
  function instanceLoadMode(instance) {
    if (instance.load_mode === "lazy") {
      return instance.loaded ? tr("instances.loadMode.loaded") : tr("instances.loadMode.registered");
    }
    return instance.loaded ? tr("instances.loadMode.loaded") : tr("instances.loadMode.eager");
  }

  function renderInstancesView() {
    var container = clear(byId("instances-view"));
    var data = state.data;
    if (!data) {
      renderEmpty(container, state.dataError ? offlineEmpty("server") : { icon: "server", title: tr("empty.loading.title") });
      var banner = serviceErrorBanner();
      if (banner) container.insertBefore(banner, container.firstChild);
      return;
    }
    var instances = (data.instances || []).slice().sort(function (a, b) {
      var order = { ready: 0, starting: 1, stopping: 2, failed: 3, stopped: 4 };
      var diff = (order[a.status] === undefined ? 9 : order[a.status]) - (order[b.status] === undefined ? 9 : order[b.status]);
      if (diff !== 0) return diff;
      return String(a.created_at || "").localeCompare(String(b.created_at || ""));
    });
    if (!instances.length) {
      renderEmpty(container, { icon: "server", title: tr("empty.instances.title"), hint: tr("empty.instances.hint") });
      return;
    }
    var list = el("div", { class: "lm-list" });
    instances.forEach(function (instance) {
      var names = (instance.models || []).map(function (item) {
        return item.name || item.id;
      });
      var stopBusy = isBusy("stop:" + instance.id);
      var addressBlock = null;
      if (instance.status === "ready" && instance.address) {
        var addresses = [{ label: "primary", url: instance.address }];
        Object.keys(instance.addresses || {}).forEach(function (key) {
          if (instance.addresses[key] && instance.addresses[key] !== instance.address) addresses.push({ label: key, url: instance.addresses[key] });
        });
        addressBlock = el("div", { class: "lm-detail-group" }, [
          el("div", { class: "lm-address" }, [
            el("code", { text: instance.address }),
            el(
              "button",
              {
                type: "button",
                class: "lm-btn lm-btn-sm",
                "data-act": "copy-text",
                "data-copy": instance.address,
                "data-focus-key": "copy-addr:" + instance.id,
                title: tr("copy.addressHint"),
                "aria-label": tr("action.copyAddress"),
              },
              [iconSpan("copy", 13), tr("action.copyAddressShort")]
            ),
          ]),
          addresses.length > 1
            ? el("div", { class: "lm-address" }, addresses.slice(1).map(function (item) {
                return el("code", { text: item.label + " " + item.url });
              }))
            : null,
          el("span", { class: "lm-hint", text: tr("instances.addressHint") }),
        ]);
      }
      var actions = [];
      if (instance.status === "starting" || instance.status === "ready" || instance.status === "stopping") {
        actions.push(
          el(
            "button",
            {
              type: "button",
              class: "lm-btn lm-btn-danger lm-btn-sm",
              "data-act": "stop-instance",
              "data-instance-id": instance.id,
              "data-focus-key": "stop-inst:" + instance.id,
              disabled: stopBusy || instance.status === "stopping",
            },
            [stopBusy ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, instance.status === "stopping" ? tr("action.stopping") : tr("instances.stop")]
          )
        );
      } else {
        actions.push(
          el(
            "button",
            {
              type: "button",
              class: "lm-btn lm-btn-sm",
              "data-act": "retry-instance",
              "data-instance-id": instance.id,
              "data-runtime-id": instance.runtime_id,
              "data-model-ids": JSON.stringify(instance.model_ids || []),
              "data-focus-key": "retry-inst:" + instance.id,
              disabled: stopBusy,
            },
            [iconSpan("refresh", 13), tr("instances.retry")]
          )
        );
      }
      var highlighted = state.highlightInstance === instance.id;
      list.appendChild(
        el(
          "article",
          {
            class: "lm-row-card",
            "data-instance-card": instance.id,
            "data-focus-key": "instance:" + instance.id,
            style: highlighted ? "border-color: var(--blue-border); background: color-mix(in srgb, var(--blue) 6%, var(--surface));" : null,
          },
          [
            el("div", { class: "lm-row-top" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: names.join(" / ") || instance.name || instance.id }),
                el("span", { class: "lm-row-sub", text: instance.id }),
                el("div", { class: "lm-kv" }, [
                  el("span", { text: statusLabel(instance.status), class: instance.status === "ready" ? "lm-status-ready" : instance.status === "failed" ? "lm-status-failed" : instance.status === "stopped" ? "" : "lm-status-pending" }),
                  el("span", { text: (instance.engine || "") + " / " + (instance.backend || "") }),
                  el("span", { text: tr("instances.port") + " " + instance.port }),
                  el("span", { text: tr("instances.runtime") + " " + instance.runtime_id }),
                  el("span", { text: instanceLoadMode(instance) }),
                ]),
                instance.error
                  ? el("span", { class: "lm-row-sub lm-status-failed", text: tr("downloads.opError", { code: instance.error.code || "PROCESS_EXITED", message: instance.error.message || "" }) })
                  : null,
              ]),
              el("div", { class: "lm-row-actions" }, actions),
            ]),
            addressBlock,
            el("details", { class: "lm-details" }, [
              el("summary", { text: tr("instances.log") }),
              el("pre", { class: "lm-log", tabindex: "0", text: instance.log_tail || tr("instances.noLog") }),
            ]),
          ]
        )
      );
    });
    container.appendChild(list);
  }

  // ---------------------------------------------------------------------------
  // Rendering: downloads view
  // ---------------------------------------------------------------------------
  function renderDownloadsView() {
    var container = clear(byId("downloads-view"));
    var data = state.data;
    var pending = ((data && data.operations) || []).filter(function (op) {
      return op.status === "pending_approval";
    });
    var pendingSection = el("section", { class: "lm-section", "aria-label": tr("downloads.pending") }, [
      el("h2", { class: "lm-section-title", text: tr("downloads.pending") }),
      el("p", { class: "lm-hint", text: tr("downloads.pendingHint") }),
    ]);
    if (!pending.length) {
      pendingSection.appendChild(el("p", { class: "lm-hint", text: tr("downloads.noPending") }));
    } else {
      var pendingList = el("div", { class: "lm-list" });
      pending.forEach(function (op) {
        pendingList.appendChild(
          el("article", { class: "lm-row-card" }, [
            el("div", { class: "lm-row-top" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: op.summary || op.kind }),
                el("span", { class: "lm-row-sub", text: op.kind + " · " + op.operation_id }),
                op.resource_ids && Object.keys(op.resource_ids).length
                  ? el("span", { class: "lm-row-sub", text: Object.keys(op.resource_ids).map(function (key) {
                      var value = op.resource_ids[key];
                      return key + ": " + (Array.isArray(value) ? value.join(", ") : value);
                    }).join(" · ") })
                  : null,
              ]),
              el("div", { class: "lm-row-actions" }, [el("span", { class: "lm-row-sub lm-status-pending", text: tr("status.pending") })]),
            ]),
          ])
        );
      });
      pendingSection.appendChild(pendingList);
    }
    container.appendChild(pendingSection);

    var tasks = (data && data.downloads) || [];
    var taskSection = el("section", { class: "lm-section", "aria-label": tr("downloads.tasks") }, [
      el("h2", { class: "lm-section-title", text: tr("downloads.tasks") }),
    ]);
    var banner = serviceErrorBanner();
    if (banner) container.insertBefore(banner, container.firstChild);
    if (!tasks.length) {
      if (!data && state.dataError) renderEmpty(taskSection, offlineEmpty("download"));
      else if (!data) taskSection.appendChild(el("p", { class: "lm-hint", text: tr("empty.loading.title") }));
      else renderEmpty(taskSection, { icon: "download", title: tr("empty.downloads.title"), hint: tr("empty.downloads.hint") });
    } else {
      var taskList = el("div", { class: "lm-list" });
      tasks
        .slice()
        .reverse()
        .forEach(function (task) {
          var percent = Lib.progressPercent(task);
          var active = Boolean(Lib.ACTIVE_DOWNLOAD[task.phase]);
          var progress = el(
            "div",
            {
              class: "lm-progress" + (percent === null && active ? " is-indeterminate" : ""),
              role: "progressbar",
              "aria-valuemin": "0",
              "aria-valuemax": "100",
              "aria-valuenow": percent === null ? null : Math.round(percent),
              "data-progress-id": task.id,
            },
            [el("div", { class: "lm-progress-bar", style: "width:" + (percent === null ? 40 : percent) + "%" })]
          );
          var pctText = percent === null ? (task.total_bytes ? tr("downloads.unknownTotal") : tr("downloads.unknownTotal")) : Math.round(percent) + "%";
          var actions = [];
          if (active) {
            var cancelKey = "cancel:" + task.id;
            actions.push(
              el(
                "button",
                {
                  type: "button",
                  class: "lm-btn lm-btn-danger lm-btn-sm",
                  "data-act": "cancel-download",
                  "data-download-id": task.id,
                  "data-focus-key": "cancel:" + task.id,
                  disabled: isBusy(cancelKey),
                },
                [isBusy(cancelKey) ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, tr("downloads.cancel")]
              )
            );
          } else if ((task.phase === "failed" || task.phase === "cancelled") && task.request) {
            var retryKey = "retry-dl:" + task.id;
            actions.push(
              el(
                "button",
                {
                  type: "button",
                  class: "lm-btn lm-btn-sm",
                  "data-act": "retry-download",
                  "data-download-id": task.id,
                  "data-focus-key": "retry-dl:" + task.id,
                  disabled: isBusy(retryKey),
                },
                [iconSpan("refresh", 13), tr("downloads.retry")]
              )
            );
          }
          taskList.appendChild(
            el("article", { class: "lm-row-card" }, [
              el("div", { class: "lm-row-top" }, [
                el("div", { class: "lm-row-main" }, [
                  el("span", { class: "lm-row-title", text: task.name || task.id }),
                  el("span", { class: "lm-row-sub", text: tr("downloads.kind." + task.kind) + " · " + (task.target_id || "") + " · " + task.id }),
                  el("div", { class: "lm-kv" }, [
                    el("span", { text: statusLabel(task.phase), class: task.phase === "failed" ? "lm-status-failed" : task.phase === "completed" ? "lm-status-ready" : active ? "lm-status-downloading" : "" }),
                    el("span", { text: pctText }),
                    task.phase === "cancelled" || task.phase === "failed"
                      ? el("span", { text: task.resumable ? tr("downloads.resumable") : tr("downloads.notResumable") })
                      : null,
                  ]),
                ]),
                el("div", { class: "lm-row-actions" }, actions),
              ]),
              progress,
              el("span", { class: "lm-hint", text: task.current_file ? tr("downloads.current", { file: task.current_file }) : "" }),
              task.error
                ? el("span", { class: "lm-row-sub lm-status-failed", text: tr("downloads.opError", { code: task.error.code || "DOWNLOAD_FAILED", message: task.error.message || "" }) })
                : null,
            ])
          );
        });
      taskSection.appendChild(taskList);
    }
    container.appendChild(taskSection);

    var operations = ((data && data.operations) || []).slice().reverse();
    var opSection = el("section", { class: "lm-section", "aria-label": tr("downloads.recentOps") }, [
      el("h2", { class: "lm-section-title", text: tr("downloads.recentOps") }),
    ]);
    if (!operations.length) {
      opSection.appendChild(el("p", { class: "lm-hint", text: tr("downloads.noOps") }));
    } else {
      var opList = el("div", { class: "lm-list" });
      operations.slice(0, 20).forEach(function (op) {
        var linked = [];
        if (op.download_id) linked.push("download: " + op.download_id);
        if (op.instance_id) linked.push("instance: " + op.instance_id);
        opList.appendChild(
          el("article", { class: "lm-row-card" }, [
            el("div", { class: "lm-row-top" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: op.summary || op.kind }),
                el("span", { class: "lm-row-sub", text: op.kind + " · " + op.operation_id + (linked.length ? " · " + linked.join(" · ") : "") }),
                op.error
                  ? el("span", { class: "lm-row-sub lm-status-failed", text: tr("downloads.opError", { code: op.error.code || "", message: op.error.message || "" }) })
                  : null,
              ]),
              el("div", { class: "lm-row-actions" }, [
                el("span", {
                  class: "lm-row-sub " + (op.status === "failed" || op.status === "denied" ? "lm-status-failed" : op.status === "completed" ? "lm-status-ready" : "lm-status-pending"),
                  text: statusLabel(op.status === "pending_approval" ? "pending" : op.status),
                }),
              ]),
            ]),
          ])
        );
      });
      opSection.appendChild(opList);
    }
    container.appendChild(opSection);
  }

  // ---------------------------------------------------------------------------
  // Global render
  // ---------------------------------------------------------------------------
  function renderCurrentViewOnly() {
    if (state.view === "models") renderModelsView();
    else if (state.view === "runtimes") renderRuntimesView();
    else if (state.view === "instances") renderInstancesView();
    else if (state.view === "downloads") renderDownloadsView();
    renderSidebar();
    renderConn();
  }

  function renderAll() {
    applyI18n();
    renderNav();
    renderToolbar();
    renderSidebar();
    renderConn();
    var content = byId("content");
    var scrollTop = content.scrollTop;
    var focusKey = null;
    if (!(dialogEl.open && dialogEl.contains(document.activeElement)) && document.activeElement && document.activeElement.dataset && document.activeElement.dataset.focusKey) {
      focusKey = document.activeElement.dataset.focusKey;
    }
    state.activeViewRendered = state.view;
    try {
      if (state.view === "models") renderModelsView();
      else if (state.view === "runtimes") renderRuntimesView();
      else if (state.view === "instances") renderInstancesView();
      else if (state.view === "downloads") renderDownloadsView();
    } catch (error) {
      var banner = byId("banner");
      if (banner) {
        banner.hidden = false;
        banner.className = "lm-banner is-error";
        banner.textContent = error && error.message ? error.message : String(error);
      }
    }
    if (state.activeViewRendered === state.view) content.scrollTop = scrollTop;
    if (focusKey && !(dialogEl.open && dialogEl.contains(document.activeElement))) {
      var target = document.querySelector('[data-focus-key="' + cssEscape(focusKey) + '"]');
      if (target && typeof target.focus === "function") target.focus({ preventScroll: true });
    }
    updateLang();
  }

  function cssEscape(value) {
    if (window.CSS && typeof window.CSS.escape === "function") return window.CSS.escape(value);
    return String(value).replace(/["\\]/g, "\\$&");
  }

  // ---------------------------------------------------------------------------
  // Dialogs
  // ---------------------------------------------------------------------------
  function focusables(root) {
    return Array.prototype.filter.call(
      root.querySelectorAll('button, [href], input, select, textarea, summary, [tabindex]:not([tabindex="-1"])'),
      function (node) {
        return !node.disabled && node.offsetParent !== null;
      }
    );
  }

  function closeDialog() {
    if (!dialogEl.open) {
      state.dialog = null;
      return;
    }
    dialogEl.close();
    state.dialog = null;
    if (dialogKeyHandler) {
      dialogEl.removeEventListener("keydown", dialogKeyHandler);
      dialogKeyHandler = null;
    }
    var opener = state.dialogOpener;
    state.dialogOpener = null;
    // A live refresh may have rebuilt the control that opened the dialog.
    if (opener && !document.contains(opener) && opener.dataset && opener.dataset.focusKey) {
      opener = document.querySelector('[data-focus-key="' + cssEscape(opener.dataset.focusKey) + '"]');
    }
    if (opener && document.contains(opener) && typeof opener.focus === "function") {
      opener.focus({ preventScroll: true });
    } else {
      var title = byId("view-title");
      if (title) title.focus({ preventScroll: true });
    }
  }

  function openDialogNode(content, opener) {
    closeDialog();
    state.dialogOpener = opener || document.activeElement;
    clear(dialogEl);
    dialogEl.appendChild(content);
    dialogEl.showModal();
    dialogKeyHandler = function (event) {
      if (event.key === "Escape") {
        event.preventDefault();
        closeDialog();
        return;
      }
      if (event.key !== "Tab") return;
      var items = focusables(dialogEl);
      if (!items.length) return;
      var first = items[0];
      var last = items[items.length - 1];
      if (event.shiftKey) {
        if (document.activeElement === first || !dialogEl.contains(document.activeElement)) {
          event.preventDefault();
          last.focus();
        }
      } else if (document.activeElement === last) {
        event.preventDefault();
        first.focus();
      }
    };
    dialogEl.addEventListener("keydown", dialogKeyHandler);
    dialogEl.addEventListener(
      "cancel",
      function (event) {
        event.preventDefault();
        closeDialog();
      },
      { once: true }
    );
    var firstFocus =
      dialogEl.querySelector(".lm-dialog-body [data-autofocus]") ||
      dialogEl.querySelector("[data-autofocus]") ||
      focusables(dialogEl)[0];
    if (firstFocus) firstFocus.focus({ preventScroll: true });
  }

  function dialogShell(title, subtitle, bodyNodes, footerNodes, onClose) {
    return el("div", { class: "lm-dialog-inner" }, [
      el("div", { class: "lm-dialog-head" }, [
        el("div", { class: "lm-dialog-title-wrap" }, [
          el("h2", { id: "dialog-title", class: "lm-dialog-title", text: title }),
          subtitle ? el("span", { class: "lm-hint", text: subtitle }) : null,
        ]),
        el("button", { type: "button", class: "lm-icon-btn", "aria-label": tr("action.close"), "data-dlg-close": "1", "data-autofocus": "1" }, iconSpan("close", 16)),
      ]),
      el("div", { class: "lm-dialog-body" }, bodyNodes),
      el("div", { class: "lm-dialog-foot" }, footerNodes || []),
    ]);
  }

  function bindDialogClose(root) {
    root.querySelectorAll("[data-dlg-close]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        closeDialog();
      });
    });
  }

  function findModel(id) {
    return viewModels().find(function (item) {
      return item.id === id;
    });
  }

  function formatSupportedRuntime(item) {
    var parts = [];
    if (item.id) parts.push(item.id);
    if (item.builtin || item.kind === "builtin") parts.push(tr("detail.runtimeBuiltin"));
    if (item.engine && item.engine !== item.id) parts.push(item.engine);
    if (item.backend) parts.push(item.backend);
    if (item.variant) parts.push(item.variant);
    if (item.tag) parts.push(item.tag);
    parts.push(statusLabel(item.status || "missing"));
    return parts.join(" · ");
  }

  function folderActionState(model) {
    if (!model || model.catalog_only) {
      return { disabled: true, reason: tr("reason.notInstalled") };
    }
    return { disabled: false, reason: "" };
  }

  function deleteActionState(model, ctx) {
    if (!model || model.catalog_only) {
      return { disabled: true, reason: tr("reason.notInstalled") };
    }
    var occupied = (model.occupied_by || []).length > 0;
    var pending = Lib.pendingOperationFor(model, ctx);
    if (occupied) return { disabled: true, reason: tr("reason.occupied", { ids: (model.occupied_by || []).join(", ") }) };
    if (pending) return { disabled: true, reason: tr("reason.pending") };
    return { disabled: false, reason: "" };
  }

  function revealModelFolder(modelId) {
    var model = findModel(modelId);
    var block = folderActionState(model);
    if (block.disabled) {
      toast(tr("toast.folderMissing"), true);
      return;
    }
    callAction("model_reveal", { model_id: model.id })
      .then(function () {
        toast(tr("toast.folderOpened"), false);
      })
      .catch(function (error) {
        toast(tr("toast.failed", { code: error.code || "SERVICE_FAILED", message: error.message || "" }), true);
      });
  }

  function openDetailDialog(modelId, opener) {
    var model = findModel(modelId);
    if (!model) return;
    var ctx = viewContext();
    var instances = (ctx.instances || []).filter(function (instance) {
      return (instance.model_ids || []).indexOf(model.id) !== -1;
    });
    var pending = Lib.pendingOperationFor(model, ctx);
    var catalogOnly = Boolean(model.catalog_only);
    var folderBlock = folderActionState(model);
    var deleteBlock = deleteActionState(model, ctx);
    var body = [];
    var nameRow = el("div", { class: "lm-detail-group" }, [
      el("h3", { text: cardDisplayStatus(model, ctx).text }),
      el("div", { class: "lm-address" }, [
        el("strong", { text: model.name || model.id }),
        el(
          "button",
          {
            type: "button",
            class: "lm-btn lm-btn-sm",
            "data-act": "copy-name",
            "data-model-id": model.id,
            "aria-label": tr("action.copyName"),
          },
          [iconSpan("copy", 13), tr("action.copy")]
        ),
      ]),
    ]);
    body.push(nameRow);
    body.push(
      el("div", { class: "lm-detail-group" }, [
        el("h3", { text: tr("detail.about") }),
        el("p", { class: "lm-detail-intro", text: model.description || tr("detail.noDescription") }),
      ])
    );
    var catalog = model.catalog || null;
    var runtimeSpecs = Lib.catalogRuntimeList(model);
    var runtime = runtimeSpecs[0] || (catalog && catalog.runtime) || model.runtime || null;
    var start = (catalog && catalog.start) || model.start || null;
    var runtimeId = (start && start.runtime_id) || (runtime && runtime.id) || "";
    var supported = Lib.supportedRuntimes(model, ctx.runtimes);
    var runtimeLines = supported.length
      ? supported.map(formatSupportedRuntime)
      : [tr("detail.runtimeMissing", { engine: model.engine || "—" })];
    var startLines = [];
    if (start && start.endpoint) startLines.push(tr("detail.startHost", { endpoint: start.endpoint }));
    else if (runtimeId) startLines.push(tr("detail.startPort", { runtime: runtimeId }));
    var groups = [
      catalog ? [tr("detail.catalog"), [catalog.id]] : null,
      [tr("detail.source"), [model.source || "—", model.repo || "", model.revision || ""]],
      [tr("detail.engine"), [model.engine || "—", modeLabel(model), model.family ? (lang === "zh" ? "家族 " : "family ") + model.family : ""]],
      [tr("detail.runtimes"), runtimeLines],
      startLines.length ? [tr("detail.start"), startLines] : null,
      [tr("detail.size"), [Lib.formatBytes(Number(model.size_bytes) || Number(model.total_bytes) || 0), catalogOnly ? "" : model.id || ""]],
      catalogOnly ? null : [tr("detail.filesDir"), ["models/" + model.id + "/files"]],
      catalogOnly
        ? null
        : [
            tr("detail.instances"),
            instances.length
              ? instances.map(function (instance) {
                  return instance.id + " · " + statusLabel(instance.status) + " · " + tr("instances.port") + " " + instance.port;
                })
              : [tr("detail.noInstances")],
          ],
    ].filter(Boolean);
    groups.forEach(function (group) {
      body.push(
        el("div", { class: "lm-detail-group" }, [
          el("h3", { text: group[0] }),
          el("div", { class: "lm-detail-value" }, group[1].filter(Boolean).map(function (line) {
            return el("div", { text: line });
          })),
        ])
      );
    });
    var compGroup = el("div", { class: "lm-detail-group" }, [
      el("h3", { text: tr("detail.components") }),
      el(
        "ul",
        { class: "lm-code-list" },
        (model.files || []).map(function (file) {
          var verification = file.verification || (file.sha256 ? "sha256" : file.url ? "" : "local_only");
          var verifyText = verification ? tr("detail.verification." + verification) : "";
          if (verifyText.indexOf("detail.verification") === 0) verifyText = verification;
          var sha = file.sha256 ? " · " + file.sha256.slice(0, 16) + "…" : "";
          var sizeText = file.size ? " · " + Lib.formatBytes(file.size) : "";
          var link = file.url
            ? el("a", {
                class: "lm-file-link",
                href: file.url,
                target: "_blank",
                rel: "noreferrer noopener",
                text: tr("detail.fileLink"),
              })
            : null;
          return el(
            "li",
            { title: file.sha256 ? tr("detail.fullSha", { sha: file.sha256 }) : file.url || "" },
            [el("strong", { text: file.role || "file" }), " · ", file.path || "", sizeText, sha, verifyText ? " · " + verifyText : "", link ? [" · ", link] : null]
          );
        })
      ),
    ]);
    body.push(compGroup);
    if (deleteBlock.disabled && deleteBlock.reason) {
      body.unshift(el("div", { class: "lm-dialog-note is-warning", text: deleteBlock.reason }));
    } else if (!catalogOnly) {
      body.push(el("p", { class: "lm-hint", text: tr("detail.deleteHint") }));
    }
    var footer = [
      el(
        "button",
        {
          type: "button",
          class: "lm-btn lm-btn-sm",
          "data-act": "open-folder",
          "data-model-id": model.id,
          "aria-disabled": folderBlock.disabled ? "true" : null,
          title: folderBlock.reason || tr("action.openFolder"),
          disabled: folderBlock.disabled,
        },
        [iconSpan("folder", 14), tr("action.openFolder")]
      ),
      catalogOnly
        ? el("button", {
            type: "button",
            class: "lm-btn lm-btn-primary",
            "data-act": "catalog-download-dialog",
            "data-model-id": model.id,
            disabled: isBusy("primary:" + model.id) || Boolean(pending),
            text: tr("action.download"),
          })
        : el("button", {
            type: "button",
            class: "lm-btn lm-btn-danger",
            "data-act": "delete-model-dialog",
            "data-model-id": model.id,
            "aria-disabled": deleteBlock.disabled ? "true" : null,
            "data-reason": deleteBlock.reason || null,
            title: deleteBlock.reason || tr("detail.deleteHint"),
            disabled: isBusy("delete-model:" + model.id),
            text: deleteBlock.disabled ? tr("action.delete") + " (" + deleteBlock.reason + ")" : tr("action.delete"),
          }),
      el("button", { type: "button", class: "lm-btn", "data-dlg-close": "1", text: tr("action.close") }),
    ];
    var content = dialogShell(tr("detail.title"), tr("brand"), body, footer);
    bindDialogClose(content);
    var deleteBtn = content.querySelector('[data-act="delete-model-dialog"]');
    if (deleteBtn) {
      deleteBtn.addEventListener("click", function (event) {
        var btn = event.currentTarget;
        if (btn.getAttribute("aria-disabled") === "true") {
          toast(tr("toast.deleteBusy", { reason: btn.dataset.reason || "" }), true);
          return;
        }
        closeDialog();
        submitWrite("model_delete", { model_id: model.id }, "delete-model:" + model.id);
      });
    }
    var catalogBtn = content.querySelector('[data-act="catalog-download-dialog"]');
    if (catalogBtn) {
      catalogBtn.addEventListener("click", function () {
        closeDialog();
        handlePrimary(model.id);
      });
    }
    openDialogNode(content, opener);
  }

  function isHostTtsModel(model) {
    var engine = model && model.engine;
    return engine === "mili-tts" || engine === "zhima-tts" || engine === "lvdou-tts";
  }

  function isAsrModel(model) {
    return Boolean(model && (model.task || model.mode) === "asr");
  }

  function defaultVoiceFor(engine) {
    if (engine === "zhima-tts") return "zhima";
    if (engine === "lvdou-tts") return "lvdou";
    return "suqing";
  }

  function fallbackTtsVoices(engine) {
    if (engine === "zhima-tts") {
      return [{ id: "zhima", nameZh: "芝麻", nameEn: "Zhima", gender: "female" }];
    }
    if (engine === "lvdou-tts") {
      return [
        { id: "lvdou", nameZh: "绿豆", nameEn: "Lvdou", gender: "female" },
        { id: "robot", nameZh: "机器人", nameEn: "Robot", gender: "neutral" },
        { id: "child", nameZh: "小朋友", nameEn: "Child", gender: "child" },
        { id: "uncle", nameZh: "大叔", nameEn: "Uncle", gender: "male" },
        { id: "elf", nameZh: "小精灵", nameEn: "Elf", gender: "female" },
        { id: "drama", nameZh: "戏精", nameEn: "Drama", gender: "female" },
        { id: "cold", nameZh: "冻僵了", nameEn: "Cold", gender: "neutral" },
        { id: "crowd", nameZh: "一群绿豆", nameEn: "Crowd", gender: "neutral" },
      ];
    }
    return [
      { id: "suqing", nameZh: "苏晴", nameEn: "Suqing", gender: "female" },
      { id: "linxi", nameZh: "林溪", nameEn: "Linxi", gender: "female" },
      { id: "luchuan", nameZh: "陆川", nameEn: "Luchuan", gender: "male" },
    ];
  }

  function voicesForModel(model, ttsStatus) {
    var engine = model && model.engine;
    var fallback = fallbackTtsVoices(engine);
    var engines = ttsStatus && Array.isArray(ttsStatus.engines) ? ttsStatus.engines : [];
    var match = engines.filter(function (item) {
      return item && item.engine === engine;
    })[0];
    if (match && Array.isArray(match.voices) && match.voices.length) return match.voices;
    var allowed = {};
    fallback.forEach(function (voice) {
      allowed[voice.id] = true;
    });
    var all = ttsStatus && Array.isArray(ttsStatus.voices) ? ttsStatus.voices : [];
    var filtered = all.filter(function (voice) {
      return allowed[voice.id || voice];
    });
    return filtered.length ? filtered : fallback;
  }

  function rememberedTtsVoice(modelId) {
    var data = state.data || {};
    var byModel = data.tts_voices || {};
    if (modelId && byModel[modelId]) return String(byModel[modelId]);
    if (data.tts_voice) return String(data.tts_voice);
    return "";
  }

  var MIX_PLAIN = { pitch: 0, range: 1, tract: 1, speed: 1, cord: 1, air: 1, shake: 0, crowd: 1, place: "none" };
  var MIX_PRESETS = {
    robot: { range: 0 },
    child: { pitch: 6.5, tract: 1.2 },
    uncle: { pitch: -10, tract: 0.84 },
    elf: { pitch: 12, tract: 1.38, speed: 1.2 },
    drama: { pitch: 1, range: 2, speed: 0.95 },
    cold: { pitch: 2, shake: 1.6, air: 1.6, speed: 0.9 },
    crowd: { crowd: 12 },
  };
  var MIX_KNOBS = [
    { id: "pitch", min: -18, max: 18, step: 0.5 },
    { id: "range", min: 0, max: 2.5, step: 0.05 },
    { id: "tract", min: 0.65, max: 1.5, step: 0.01 },
    { id: "speed", min: 0.5, max: 2, step: 0.05 },
    { id: "cord", min: 0, max: 1.5, step: 0.05 },
    { id: "air", min: 0, max: 4, step: 0.1 },
    { id: "shake", min: 0, max: 4, step: 0.1 },
    { id: "crowd", min: 1, max: 30, step: 1 },
  ];
  var MIX_PLACES = ["none", "phone", "cave", "horn"];

  function cloneMix(mix) {
    return Object.assign({}, MIX_PLAIN, mix || {});
  }

  function mixForVoice(engine, voiceId, previous) {
    var mix = cloneMix(engine === "lvdou-tts" ? MIX_PRESETS[voiceId] : previous);
    if (previous && previous.place) mix.place = previous.place;
    if (mix.crowd) mix.crowd = Math.round(Number(mix.crowd) || 1);
    return mix;
  }

  function rememberedTtsMix(modelId) {
    var data = state.data || {};
    var byModel = data.tts_mixes || {};
    if (modelId && byModel[modelId] && typeof byModel[modelId] === "object") return cloneMix(byModel[modelId]);
    if (data.tts_mix && typeof data.tts_mix === "object") return cloneMix(data.tts_mix);
    return null;
  }

  function cacheTtsVoice(voice, modelId) {
    if (!voice) return;
    state.data = state.data || {};
    state.data.tts_voice = voice;
    state.data.tts_voices = state.data.tts_voices || {};
    if (modelId) state.data.tts_voices[modelId] = voice;
  }

  function cacheTtsMix(mix, modelId) {
    if (!mix) return;
    state.data = state.data || {};
    state.data.tts_mix = cloneMix(mix);
    state.data.tts_mixes = state.data.tts_mixes || {};
    if (modelId) state.data.tts_mixes[modelId] = cloneMix(mix);
  }

  function persistTtsVoice(voice, modelId, mix) {
    if (!voice) return Promise.resolve(voice);
    var payload = modelId ? { voice: voice, model_id: modelId } : { voice: voice };
    if (mix) payload.mix = cloneMix(mix);
    return callAction("tts_set_voice", payload).then(function (result) {
      var saved = (result && result.voice) || voice;
      cacheTtsVoice(saved, modelId);
      if (result && result.mix) cacheTtsMix(result.mix, modelId);
      else if (mix) cacheTtsMix(mix, modelId);
      return saved;
    });
  }

  function formatKnobValue(id, value) {
    var n = Number(value);
    if (id === "pitch") {
      if (Math.abs(n) < 0.05) return tr("manage.knob.original");
      var sign = n > 0 ? "+" : "−";
      return tr("manage.knob.semitone", { value: sign + Math.abs(n).toFixed(n % 1 ? 1 : 0) });
    }
    if (id === "range") {
      if (Math.abs(n) < 0.02) return tr("manage.knob.flat");
      return "×" + n.toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
    }
    if (id === "tract") {
      if (Math.abs(n - 1) < 0.005) return tr("manage.knob.original");
      if (n > 1) return tr("manage.knob.thin", { value: "×" + n.toFixed(2) });
      return tr("manage.knob.thick", { value: "×" + (1 / n).toFixed(2) });
    }
    if (id === "speed") return "×" + n.toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
    if (id === "cord" || id === "air") {
      if (Math.abs(n) < 0.02) return tr("manage.knob.off");
      return "×" + n.toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
    }
    if (id === "shake") {
      if (n < 0.05) return tr("manage.knob.none");
      return tr("manage.knob.semitone", { value: n.toFixed(1) });
    }
    if (id === "crowd") return tr("manage.knob.speakers", { n: String(Math.round(n)) });
    return String(value);
  }

  function ttsVoiceName(voice) {
    if (!voice) return "";
    if (typeof voice === "string") {
      var key = "voice." + voice;
      var named = tr(key);
      return named === key ? voice : named;
    }
    var localized = lang === "zh" ? voice.nameZh || voice.name_zh : voice.nameEn || voice.name_en;
    if (localized) return localized;
    return ttsVoiceName(voice.id);
  }

  function manageModelFacts(model, ctx) {
    var display = cardDisplayStatus(model, ctx);
    return el("div", { class: "lm-detail-group" }, [
      el("h3", { text: tr("detail.engine") }),
      el("div", { class: "lm-detail-value" }, [
        el("div", { text: (model.engine || "—") + (modeLabel(model) ? " · " + modeLabel(model) : "") }),
        model.family ? el("div", { text: (lang === "zh" ? "家族 " : "family ") + model.family }) : null,
        el("div", { text: display.text }),
      ]),
    ]);
  }

  function openManageDialog(modelId, opener) {
    var model = findModel(modelId);
    if (!model) return;
    if (isHostTtsModel(model)) {
      var remembered = rememberedTtsVoice(model.id) || defaultVoiceFor(model.engine);
      callAction("tts_status", {})
        .then(function (status) {
          status = status || {};
          if (remembered) status.voice = remembered;
          showManageDialog(model, opener, status);
        })
        .catch(function () {
          showManageDialog(model, opener, { voice: remembered, voices: fallbackTtsVoices(model.engine), loaded: false });
        });
      return;
    }
    showManageDialog(model, opener, null);
  }

  function manageBusyKey(action, model) {
    return action.key === "restart" ? "stop:" + action.instanceId : "start:" + model.id;
  }

  function manageActionFooter(model, ctx) {
    var action = Lib.manageAction(model, ctx);
    var footer = [el("button", { type: "button", class: "lm-btn", "data-dlg-close": "1", text: tr("action.close") })];
    if (action) {
      var restart = action.key === "restart";
      footer.push(
        el("button", {
          type: "button",
          class: "lm-btn lm-btn-primary",
          "data-act": restart ? "manage-restart" : "manage-start",
          "data-model-id": model.id,
          "data-instance-id": restart ? action.instanceId : null,
          disabled: action.disabled || isBusy(manageBusyKey(action, model)) ? true : null,
          "aria-busy": action.disabled ? "true" : null,
          text: tr("action." + action.key),
        })
      );
    }
    return footer;
  }

  function showManageDialog(model, opener, ttsStatus) {
    var ctx = viewContext();
    var body = [];
    var footer = manageActionFooter(model, ctx);
    var current = "";
    if (ttsStatus) {
      var voices = voicesForModel(model, ttsStatus);
      current = String(ttsStatus.voice || rememberedTtsVoice(model.id) || defaultVoiceFor(model.engine));
      if (!voices.some(function (voice) { return (voice.id || voice) === current; })) {
        current = (voices[0] && (voices[0].id || voices[0])) || defaultVoiceFor(model.engine);
      }
      var mix = cloneMix(
        rememberedTtsMix(model.id) || mixForVoice(model.engine, current, ttsStatus.mix)
      );
      var running = Lib.modelLifecycle(model, ctx) === "running";
      var persistTimer = 0;
      function persistNow(announceVoice) {
        persistTtsVoice(current, model.id, mix)
          .then(function (saved) {
            current = saved || current;
            if (announceVoice) toast(tr("manage.voiceSaved", { voice: ttsVoiceName(current) }), false);
          })
          .catch(function (error) {
            toast(tr("toast.failed", { code: error.code || "SERVICE_FAILED", message: error.message || "" }), true);
          });
      }
      function persistSoon() {
        if (persistTimer) clearTimeout(persistTimer);
        persistTimer = setTimeout(function () {
          persistTimer = 0;
          persistNow(false);
        }, 160);
      }
      var list = el(
        "div",
        { class: "lm-voice-list", role: "radiogroup", "aria-labelledby": "lm-voice-label" },
        voices.map(function (voice) {
          var id = voice.id || voice;
          var checked = id === current;
          var genderKey = voice.gender ? "manage.gender." + voice.gender : "";
          var genderText = genderKey ? tr(genderKey) : "";
          return el("label", { class: "lm-choice" + (checked ? " is-selected" : "") }, [
            el("input", {
              type: "radio",
              name: "lm-tts-voice",
              value: id,
              checked: checked,
              "data-autofocus": checked ? "1" : null,
            }),
            el("span", { text: ttsVoiceName(voice) }),
            genderText && genderText !== genderKey ? el("span", { class: "lm-voice-meta", text: genderText }) : null,
          ]);
        })
      );
      var knobs = el(
        "div",
        { class: "lm-knob-grid" },
        MIX_KNOBS.map(function (spec) {
          var input = el("input", {
            type: "range",
            min: String(spec.min),
            max: String(spec.max),
            step: String(spec.step),
            value: String(mix[spec.id]),
            "aria-label": tr("manage.knob." + spec.id),
            "data-knob": spec.id,
          });
          var output = el("output", { text: formatKnobValue(spec.id, mix[spec.id]) });
          input.addEventListener("input", function () {
            var value = spec.id === "crowd" ? Math.round(Number(input.value)) : Number(input.value);
            mix[spec.id] = value;
            output.textContent = formatKnobValue(spec.id, value);
            persistSoon();
          });
          return el("label", { class: "lm-knob" }, [
            el("span", { class: "lm-knob-name", text: tr("manage.knob." + spec.id) }),
            output,
            input,
          ]);
        })
      );
      var place = el(
        "div",
        { class: "lm-place", role: "radiogroup", "aria-labelledby": "lm-place-label" },
        MIX_PLACES.map(function (id) {
          return el("label", { class: "lm-choice" + (mix.place === id ? " is-selected" : "") }, [
            el("input", { type: "radio", name: "lm-tts-place", value: id, checked: mix.place === id }),
            el("span", { text: tr("manage.place." + id) }),
          ]);
        })
      );
      function paintKnobs() {
        knobs.querySelectorAll("[data-knob]").forEach(function (input) {
          var id = input.getAttribute("data-knob");
          input.value = String(mix[id]);
          var output = input.parentElement && input.parentElement.querySelector("output");
          if (output) output.textContent = formatKnobValue(id, mix[id]);
        });
        place.querySelectorAll('input[name="lm-tts-place"]').forEach(function (radio) {
          radio.checked = radio.value === mix.place;
          if (radio.parentElement) radio.parentElement.classList.toggle("is-selected", radio.checked);
        });
      }
      body.push(
        el("div", { class: "lm-detail-group" }, [
          el("h3", { id: "lm-voice-label", text: tr("manage.voice") }),
          el("p", { class: "lm-hint", text: tr(running ? "manage.voiceHintRunning" : "manage.voiceHint") }),
          list,
        ])
      );
      body.push(
        el("div", { class: "lm-detail-group" }, [
          el("h3", { text: tr("manage.knobs") }),
          knobs,
        ])
      );
      body.push(
        el("div", { class: "lm-detail-group" }, [
          el("h3", { id: "lm-place-label", text: tr("manage.place") }),
          place,
          el("p", { class: "lm-hint", text: running ? tr("manage.loaded") : tr("manage.notLoaded") }),
        ])
      );
      body.push(manageModelFacts(model, ctx));
      var content = dialogShell(tr("manage.title"), model.name || model.id, body, footer);
      bindDialogClose(content);
      list.addEventListener("change", function (event) {
        var input = event.target;
        if (!input || input.name !== "lm-tts-voice") return;
        var next = input.value;
        if (next === current) return;
        var previous = current;
        var previousMix = cloneMix(mix);
        current = next;
        mix = mixForVoice(model.engine, next, mix);
        paintKnobs();
        list.querySelectorAll(".lm-choice").forEach(function (label) {
          var radio = label.querySelector("input");
          label.classList.toggle("is-selected", Boolean(radio && radio.checked));
        });
        persistTtsVoice(next, model.id, mix)
          .then(function (saved) {
            current = saved || next;
            toast(tr("manage.voiceSaved", { voice: ttsVoiceName(current) }), false);
          })
          .catch(function (error) {
            current = previous;
            mix = previousMix;
            paintKnobs();
            list.querySelectorAll('input[name="lm-tts-voice"]').forEach(function (radio) {
              radio.checked = radio.value === previous;
              if (radio.parentElement) radio.parentElement.classList.toggle("is-selected", radio.checked);
            });
            toast(tr("toast.failed", { code: error.code || "SERVICE_FAILED", message: error.message || "" }), true);
          });
      });
      place.addEventListener("change", function (event) {
        var input = event.target;
        if (!input || input.name !== "lm-tts-place") return;
        mix.place = input.value;
        place.querySelectorAll(".lm-choice").forEach(function (label) {
          var radio = label.querySelector("input");
          label.classList.toggle("is-selected", Boolean(radio && radio.checked));
        });
        persistNow(false);
      });
      bindManageActions(content, model, function () {
        return current;
      }, function () {
        // The caller saves this mix now; drop any pending debounced save.
        if (persistTimer) clearTimeout(persistTimer);
        persistTimer = 0;
        return mix;
      });
      openDialogNode(content, opener);
      dialogEl.addEventListener(
        "close",
        function onClose() {
          dialogEl.removeEventListener("close", onClose);
          if (!persistTimer) return;
          clearTimeout(persistTimer);
          persistTimer = 0;
          persistNow(false);
        },
        { once: true }
      );
      return;
    }
    body.push(el("p", { class: "lm-detail-intro", text: isAsrModel(model) ? tr("manage.noVoiceAsr") : tr("manage.noVoiceFixed") }));
    body.push(manageModelFacts(model, ctx));
    var info = dialogShell(tr("manage.title"), model.name || model.id, body, footer);
    bindDialogClose(info);
    bindManageActions(info, model, null);
    openDialogNode(info, opener);
  }

  function bindManageActions(root, model, currentVoice, currentMix) {
    var button = root.querySelector('[data-act="manage-start"], [data-act="manage-restart"]');
    if (!button) return;
    button.addEventListener("click", function () {
      if (button.disabled) return;
      var voice = isHostTtsModel(model) && currentVoice ? currentVoice() : "";
      var mix = currentMix ? currentMix() : null;
      var instanceId = button.dataset.instanceId;
      function go() {
        closeDialog();
        if (!instanceId) {
          startModelsNow([model.id]);
          return;
        }
        var payload = { instance_id: instanceId };
        if (voice) payload.voice = voice;
        submitWrite("engine_restart", payload, manageBusyKey({ key: "restart", instanceId: instanceId }, model));
      }
      if (!voice) {
        go();
        return;
      }
      button.disabled = true;
      button.setAttribute("aria-busy", "true");
      persistTtsVoice(voice, model.id, mix)
        .then(go)
        .catch(function (error) {
          button.disabled = false;
          button.removeAttribute("aria-busy");
          toast(tr("toast.failed", { code: error.code || "SERVICE_FAILED", message: error.message || "" }), true);
        });
    });
  }

  // --- Download model dialog --------------------------------------------------
  function isHostEngine(engine) {
    return engine === "onnxruntime" || engine === "mili-tts" || engine === "zhima-tts" || engine === "lvdou-tts";
  }

  function builtinRuntimeLabel(runtime) {
    if (runtime && runtime.engine === "mili-tts") return tr("runtimes.builtinNameMili");
    if (runtime && runtime.engine === "zhima-tts") return tr("runtimes.builtinNameZhima");
    if (runtime && runtime.engine === "lvdou-tts") return tr("runtimes.builtinNameLvdou");
    return tr("runtimes.builtinNameOnnx");
  }

  function engineRoles(engine) {
    if (engine === "llama.cpp") return ["main", "mmproj", "tokenizer", "config", "other"];
    if (engine === "audio.cpp") return ["main", "tokenizer", "vocoder", "encoder", "decoder", "config", "other"];
    if (engine === "onnxruntime") return ["main", "tokenizer", "config", "other", "vad"];
    if (engine === "mili-tts") return ["main", "yomi", "voice"];
    if (engine === "zhima-tts" || engine === "lvdou-tts") return ["main", "g2p", "wasm", "g2p_wasm"];
    return ["checkpoint", "diffusion_model", "vae", "llm", "clip", "text_encoder", "other"];
  }

  function engineModes(engine) {
    if (engine === "llama.cpp") return ["chat", "vision", "embedding", "rerank"];
    if (engine === "audio.cpp") return ["tts", "asr"];
    if (engine === "onnxruntime") return ["asr"];
    if (engine === "mili-tts" || engine === "zhima-tts" || engine === "lvdou-tts") return ["tts"];
    return ["image"];
  }

  function defaultRole(engine, path, selectedRoles) {
    var lower = String(path || "").toLowerCase();
    if (engine === "llama.cpp") {
      if (lower.indexOf("mmproj") !== -1) return "mmproj";
      if (lower.endsWith(".gguf")) return "main";
      return "other";
    }
    if (engine === "audio.cpp") {
      if (selectedRoles.indexOf("main") === -1) return "main";
      if (lower.indexOf("token") !== -1) return "tokenizer";
      if (lower.indexOf("vocoder") !== -1) return "vocoder";
      return "other";
    }
    if (engine === "onnxruntime") {
      return Lib.sensevoiceRoleForPath(path);
    }
    if (engine === "mili-tts") {
      return Lib.miliTtsRoleForPath(path);
    }
    if (engine === "zhima-tts" || engine === "lvdou-tts") {
      if (lower.endsWith(".wasm") && lower.indexOf("g2p") !== -1) return "g2p_wasm";
      if (lower.endsWith(".wasm")) return "wasm";
      if (lower.endsWith(".zg2u") || lower.indexOf("g2p") !== -1) return "g2p";
      return "main";
    }
    if (lower.indexOf("vae") !== -1) return "vae";
    if (lower.indexOf("clip") !== -1 || lower.indexOf("text_encoder") !== -1) return "clip";
    if (lower.indexOf("llm") !== -1 || lower.indexOf("t5") !== -1) return "llm";
    if (lower.indexOf("diffusion") !== -1) return "diffusion_model";
    return "checkpoint";
  }

  function applyEngineRecipe(dl, files) {
    if (dl.engine === "onnxruntime") return Lib.applySenseVoiceRecipe(files);
    if (dl.engine === "mili-tts") return Lib.applyMiliTtsRecipe(files);
    return { selected: {}, roles: {} };
  }

  function openDownloadDialog(opener) {
    var dl = {
      source: "huggingface",
      repo: "",
      revision: "",
      prefix: "",
      engine: "llama.cpp",
      mode: "chat",
      name: "",
      nameTouched: false,
      family: "",
      files: [],
      selected: {},
      roles: {},
      cursor: null,
      loadingFiles: false,
      error: "",
      requestId: requestId("ui-dl"),
      submitting: false,
      fetched: false,
    };
    state.dialog = { type: "download", data: dl };
    var sourceSelect = el(
      "select",
      { class: "lm-select", id: "dlg-source" },
      ["huggingface", "modelscope", "github"].map(function (source) {
        return el("option", {
          value: source,
          text: source === "huggingface" ? "Hugging Face" : source === "modelscope" ? "ModelScope" : "GitHub",
          selected: dl.source === source,
        });
      })
    );
    var repoInput = el("input", {
      class: "lm-input",
      id: "dlg-repo",
      type: "text",
      placeholder: tr("download.repoPlaceholder"),
      autocomplete: "off",
      spellcheck: "false",
      "data-autofocus": "1",
    });
    var revisionInput = el("input", {
      class: "lm-input",
      id: "dlg-revision",
      type: "text",
      placeholder: tr("download.revisionPlaceholder"),
      autocomplete: "off",
      spellcheck: "false",
    });
    var prefixInput = el("input", {
      class: "lm-input",
      id: "dlg-prefix",
      type: "text",
      placeholder: "subdir/",
      autocomplete: "off",
      spellcheck: "false",
    });
    var listBtn = el("button", { type: "button", class: "lm-btn lm-btn-primary", "data-focus-key": "dlg-listfiles" }, [tr("download.listFiles")]);
    var filesBox = el("div", { class: "lm-file-table", id: "dlg-files-box" });
    var filesNote = el("span", { class: "lm-hint", id: "dlg-files-note" });
    var loadMoreBtn = el("button", { type: "button", class: "lm-btn lm-btn-sm", hidden: true }, [tr("action.loadMore")]);
    var selectedSummary = el("span", { class: "lm-hint", id: "dlg-selected-summary" });
    var nameInput = el("input", {
      class: "lm-input",
      id: "dlg-name",
      type: "text",
      autocomplete: "off",
      maxlength: "80",
    });
    var engineSelect = el(
      "select",
      { class: "lm-select", id: "dlg-engine" },
      Lib.DOWNLOAD_ENGINES.map(function (engine) {
        return el("option", { value: engine, text: engine, selected: dl.engine === engine });
      })
    );
    var modeSelect = el("select", { class: "lm-select", id: "dlg-mode" });
    var familyField = el("div", { class: "lm-field" }, [
      el("label", { for: "dlg-family", text: tr("download.family") }),
      el("input", {
        class: "lm-input",
        id: "dlg-family",
        type: "text",
        placeholder: tr("download.familyPlaceholder"),
        autocomplete: "off",
        spellcheck: "false",
        maxlength: "32",
      }),
    ]);
    var taskSelect = el(
      "select",
      { class: "lm-select", id: "dlg-task" },
      ["tts", "asr"].map(function (task) {
        return el("option", { value: task, text: tr("mode." + task), selected: dl.mode === task });
      })
    );
    var taskField = el("div", { class: "lm-field" }, [el("label", { for: "dlg-task", text: tr("download.task") }), taskSelect]);
    var errorNote = el("div", { class: "lm-dialog-note is-error", role: "alert", hidden: true, id: "dlg-error" });
    var prefillSensevoice = el("button", { type: "button", class: "lm-btn lm-btn-sm", id: "dlg-sensevoice" }, [tr("download.sensevoice")]);
    var prefillMilitts = el("button", { type: "button", class: "lm-btn lm-btn-sm", id: "dlg-militts" }, [tr("download.militts")]);
    var catalogEntries = ((state.data && state.data.catalog) || []).slice();
    var catalogButtons = catalogEntries.map(function (entry) {
      return el(
        "button",
        {
          type: "button",
          class: "lm-btn lm-btn-sm",
          "data-catalog-id": entry.id,
        },
        [tr("download.catalogAction", { name: Lib.catalogLabel(entry, lang) })]
      );
    });

    function setError(message) {
      var note = byId("dlg-error");
      if (!note) {
        toast(message, true);
        return;
      }
      note.textContent = message || "";
      note.hidden = !message;
    }

    function refreshModeOptions() {
      clear(modeSelect);
      engineModes(dl.engine).forEach(function (mode) {
        modeSelect.appendChild(el("option", { value: mode, text: tr("mode." + mode), selected: dl.mode === mode }));
      });
      if (engineModes(dl.engine).indexOf(dl.mode) === -1) {
        dl.mode = engineModes(dl.engine)[0];
        modeSelect.value = dl.mode;
      }
      var isAudio = dl.engine === "audio.cpp";
      var isOnnx = dl.engine === "onnxruntime";
      var isHostTts = dl.engine === "mili-tts" || dl.engine === "zhima-tts" || dl.engine === "lvdou-tts";
      familyField.hidden = !(isAudio || isOnnx || isHostTts);
      taskField.hidden = !isAudio;
      if (isAudio) taskSelect.value = dl.mode;
      var familyInput = familyField.querySelector("input");
      if (isOnnx && !dl.family) {
        dl.family = "sensevoice";
        if (familyInput) familyInput.value = "sensevoice";
      }
      if (dl.engine === "mili-tts" && !dl.family) {
        dl.family = "mili";
        if (familyInput) familyInput.value = "mili";
      }
      if (dl.engine === "zhima-tts" && !dl.family) {
        dl.family = "zhima";
        if (familyInput) familyInput.value = "zhima";
      }
      if (dl.engine === "lvdou-tts" && !dl.family) {
        dl.family = "lvdou";
        if (familyInput) familyInput.value = "lvdou";
      }
      refreshFiles();
    }

    function refreshSummary() {
      var count = 0;
      var total = 0;
      dl.files.forEach(function (file) {
        if (dl.selected[file.path]) {
          count += 1;
          total += Number(file.size) || 0;
        }
      });
      var summary = byId("dlg-selected-summary");
      if (summary) summary.textContent = tr("download.selected", { n: count, size: Lib.formatBytes(total) });
    }

    function refreshFiles() {
      var box = byId("dlg-files-box");
      if (!box) return;
      clear(box);
      if (!dl.files.length) {
        box.appendChild(el("span", { class: "lm-hint", text: dl.fetched ? tr("download.noMatches") : tr("download.noFiles") }));
      } else {
        var roles = engineRoles(dl.engine);
        dl.files.forEach(function (file) {
          var checkbox = el("input", {
            type: "checkbox",
            checked: Boolean(dl.selected[file.path]),
            "aria-label": file.path,
          });
          checkbox.addEventListener("change", function () {
            if (checkbox.checked) {
              dl.selected[file.path] = true;
              if (!dl.roles[file.path]) {
                var used = dl.files
                  .filter(function (item) {
                    return item.path !== file.path && dl.selected[item.path];
                  })
                  .map(function (item) {
                    return dl.roles[item.path];
                  });
                dl.roles[file.path] = defaultRole(dl.engine, file.path, used);
              }
            } else {
              delete dl.selected[file.path];
            }
            refreshFiles();
          });
          var roleSelect = el(
            "select",
            { class: "lm-role-select", "aria-label": tr("download.role") + " " + file.path, disabled: !dl.selected[file.path] },
            roles.map(function (role) {
              return el("option", {
                value: role,
                text: role,
                selected: (dl.roles[file.path] || defaultRole(dl.engine, file.path, [])) === role,
              });
            })
          );
          roleSelect.addEventListener("change", function () {
            dl.roles[file.path] = roleSelect.value;
          });
          if (dl.selected[file.path] && !dl.roles[file.path]) dl.roles[file.path] = defaultRole(dl.engine, file.path, []);
          var shaText = file.sha256 ? file.sha256.slice(0, 12) + "…" : "local_only";
          box.appendChild(
            el("div", { class: "lm-file-row", title: file.path + " · " + shaText }, [
              checkbox,
              el("span", { class: "lm-file-path", text: file.path }),
              el("span", { class: "lm-file-size", text: Lib.formatBytes(file.size) + " · " + (file.verification || "local_only") }),
              roleSelect,
            ])
          );
        });
      }
      refreshSummary();
      var more = byId("dlg-load-more");
      if (more) more.hidden = !dl.cursor || dl.loadingFiles;
    }

    function fetchFiles(append) {
      var repo = repoInput.value.trim();
      if (!repo || repo.indexOf("/") === -1) {
        setError(tr("download.needRepo"));
        return;
      }
      var query = { source: sourceSelect.value, repo: repo, limit: 50 };
      var revision = revisionInput.value.trim();
      if (revision) query.revision = revision;
      var prefix = prefixInput.value.trim();
      if (prefix) query.prefix = prefix;
      if (append && dl.cursor) query.cursor = dl.cursor;
      dl.loadingFiles = true;
      listBtn.disabled = true;
      setError("");
      callAction("model_files", query)
        .then(function (result) {
          dl.loadingFiles = false;
          listBtn.disabled = false;
          dl.fetched = true;
          dl.cursor = result.next_cursor || null;
          if (append) {
            dl.files = dl.files.concat(result.files || []);
          } else {
            dl.files = (result.files || []).slice();
            dl.selected = {};
            dl.roles = {};
            dl.cursor = result.next_cursor || null;
            if (isHostEngine(dl.engine)) {
              var applied = applyEngineRecipe(dl, dl.files);
              dl.selected = applied.selected;
              dl.roles = applied.roles;
            }
          }
          refreshFiles();
        })
        .catch(function (error) {
          dl.loadingFiles = false;
          listBtn.disabled = false;
          setError(tr("download.fetchFailed", { message: (error.code || "ERROR") + ": " + (error.message || "") }));
          refreshFiles();
        });
    }

    listBtn.addEventListener("click", function () {
      fetchFiles(false);
    });
    function applyPrefill(recipe) {
      dl.source = recipe.source;
      dl.repo = recipe.repo;
      dl.revision = recipe.revision;
      dl.engine = recipe.engine;
      dl.mode = recipe.mode;
      dl.family = recipe.family;
      dl.name = recipe.name;
      dl.nameTouched = true;
      sourceSelect.value = recipe.source;
      repoInput.value = recipe.repo;
      revisionInput.value = recipe.revision;
      engineSelect.value = recipe.engine;
      nameInput.value = recipe.name;
      var familyInput = familyField.querySelector("input");
      if (familyInput) familyInput.value = recipe.family;
      refreshModeOptions();
      fetchFiles(false);
    }
    prefillSensevoice.addEventListener("click", function () {
      applyPrefill(Lib.SENSEVOICE_RECIPE);
    });
    prefillMilitts.addEventListener("click", function () {
      applyPrefill(Lib.MILI_TTS_RECIPE);
    });
    loadMoreBtn.id = "dlg-load-more";
    loadMoreBtn.addEventListener("click", function () {
      fetchFiles(true);
    });
    sourceSelect.addEventListener("change", function () {
      dl.source = sourceSelect.value;
    });
    repoInput.addEventListener("input", function () {
      if (!dl.nameTouched) {
        var value = repoInput.value.trim();
        var tail = value.indexOf("/") !== -1 ? value.slice(value.lastIndexOf("/") + 1) : value;
        dl.name = tail;
        nameInput.value = tail;
      }
    });
    revisionInput.addEventListener("input", function () {
      dl.revision = revisionInput.value;
    });
    prefixInput.addEventListener("input", function () {
      dl.prefix = prefixInput.value;
    });
    nameInput.addEventListener("input", function () {
      dl.name = nameInput.value;
      dl.nameTouched = true;
    });
    engineSelect.addEventListener("change", function () {
      dl.engine = engineSelect.value;
      dl.mode = engineModes(dl.engine)[0];
      dl.selected = {};
      dl.roles = {};
      refreshModeOptions();
    });
    modeSelect.addEventListener("change", function () {
      dl.mode = modeSelect.value;
      if (dl.engine === "audio.cpp") taskSelect.value = dl.mode;
    });
    taskSelect.addEventListener("change", function () {
      if (dl.engine === "audio.cpp") {
        dl.mode = taskSelect.value;
        modeSelect.value = dl.mode;
      }
    });
    familyField.querySelector("input").addEventListener("input", function (event) {
      dl.family = event.target.value;
    });

    var body = [
      catalogButtons.length
        ? el("div", { class: "lm-detail-group" }, [
            el("h3", { text: tr("download.catalogs") }),
            el("span", { class: "lm-hint", text: tr("download.catalogsHint") }),
            el("div", { class: "lm-catalog-actions" }, catalogButtons),
          ])
        : null,
      el("div", { class: "lm-form-grid" }, [
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-source", text: tr("download.source") }), sourceSelect]),
        el("div", { class: "lm-field" }, [
          el("label", { for: "dlg-repo", text: tr("download.repo") }),
          el("div", { style: "display:flex; gap:6px; align-items:center;" }, [repoInput, listBtn]),
        ]),
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-revision", text: tr("download.revision") }), revisionInput]),
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-prefix", text: tr("download.prefix") }), prefixInput]),
      ]),
      el("div", { class: "lm-dialog-note" }, [
        el("span", { text: tr("download.hostRecipesHint") }),
        prefillSensevoice,
        prefillMilitts,
      ]),
      el("div", { class: "lm-detail-group" }, [
        el("h3", { text: tr("download.files") }),
        filesBox,
        el("div", { style: "display:flex; gap:8px; align-items:center; flex-wrap:wrap;" }, [selectedSummary, loadMoreBtn]),
        filesNote,
      ]),
      el("div", { class: "lm-form-grid" }, [
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-name", text: tr("download.name") }), nameInput]),
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-engine", text: tr("download.engine") }), engineSelect]),
        el("div", { class: "lm-field" }, [el("label", { for: "dlg-mode", text: tr("download.mode") }), modeSelect]),
        familyField,
        taskField,
      ]),
      errorNote,
    ];
    var submitBtn = el("button", { type: "button", class: "lm-btn lm-btn-primary", "data-focus-key": "dlg-submit" }, [tr("download.submit")]);
    var footer = [el("button", { type: "button", class: "lm-btn", "data-dlg-close": "1", text: tr("action.close") }), submitBtn];
    var content = dialogShell(tr("download.title"), tr("brand"), body, footer);
    bindDialogClose(content);
    content.querySelectorAll("[data-catalog-id]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var catalogId = btn.getAttribute("data-catalog-id");
        if (!catalogId) return;
        closeDialog();
        submitWrite("model_download", { catalog_id: catalogId }, "primary:catalog:" + catalogId);
      });
    });
    submitBtn.addEventListener("click", function () {
      if (dl.submitting) return;
      var repo = repoInput.value.trim();
      if (!repo || repo.indexOf("/") === -1) {
        setError(tr("download.needRepo"));
        return;
      }
      var selectedFiles = dl.files.filter(function (file) {
        return dl.selected[file.path];
      });
      if (!selectedFiles.length) {
        setError(tr("download.needFiles"));
        return;
      }
      var name = (dl.name || "").trim();
      if (!name) {
        setError(tr("download.needName"));
        return;
      }
      if ((dl.engine === "audio.cpp" || isHostEngine(dl.engine)) && !(dl.family || "").trim()) {
        setError(tr("download.needFamily"));
        return;
      }
      var spec = {
        name: name,
        engine: dl.engine,
        mode: dl.mode,
        files: selectedFiles.map(function (file) {
          var entry = {
            source: sourceSelect.value,
            repo: repo,
            path: file.path,
            role: dl.roles[file.path] || defaultRole(dl.engine, file.path, []),
          };
          var revision = revisionInput.value.trim();
          if (revision) entry.revision = revision;
          return entry;
        }),
      };
      if (dl.engine === "audio.cpp") {
        spec.family = (dl.family || "").trim().toLowerCase();
        spec.task = dl.mode;
      }
      if (isHostEngine(dl.engine)) {
        spec.family = (dl.family || "").trim().toLowerCase();
      }
      dl.submitting = true;
      submitBtn.disabled = true;
      setError("");
      callAction("model_download", Object.assign({}, spec, { request_id: dl.requestId }))
        .then(function (result) {
          dl.submitting = false;
          closeDialog();
          toast(tr(result && result.pending_approval ? "toast.pending" : "toast.accepted"), false);
          loadState();
        })
        .catch(function (error) {
          dl.submitting = false;
          submitBtn.disabled = false;
          setError(tr("toast.failed", { code: error.code || "ERROR", message: error.message || "" }));
        });
    });
    openDialogNode(content, opener);
    refreshModeOptions();
  }

  // --- Instances selection dialog --------------------------------------------
  function openInstancesDialog(modelId, opener) {
    var model = findModel(modelId);
    if (!model) return;
    var instances = ((state.data && state.data.instances) || []).filter(function (instance) {
      return (instance.model_ids || []).indexOf(modelId) !== -1 && Lib.ACTIVE[instance.status];
    });
    var body = [el("p", { class: "lm-hint", text: tr("instances.dialog.hint") })];
    if (!instances.length) {
      body.push(el("p", { class: "lm-hint", text: tr("instances.dialog.empty") }));
    } else {
      var list = el("div", { class: "lm-list" });
      instances.forEach(function (instance) {
        list.appendChild(
          el("div", { class: "lm-row-card" }, [
            el("div", { class: "lm-row-top" }, [
              el("div", { class: "lm-row-main" }, [
                el("span", { class: "lm-row-title", text: instance.id }),
                el("span", { class: "lm-row-sub", text: statusLabel(instance.status) + " · " + tr("instances.port") + " " + instance.port + " · " + (instance.models || []).map(function (item) {
                  return item.name || item.id;
                }).join(", ") }),
              ]),
              el("div", { class: "lm-row-actions" }, [
                el(
                  "button",
                  {
                    type: "button",
                    class: "lm-btn lm-btn-danger lm-btn-sm",
                    "data-act": "stop-instance",
                    "data-instance-id": instance.id,
                    disabled: isBusy("stop:" + instance.id) || instance.status === "stopping",
                  },
                  [isBusy("stop:" + instance.id) ? el("span", { class: "lm-spinner", "aria-hidden": "true" }) : null, tr("instances.stop")]
                ),
              ]),
            ]),
          ])
        );
      });
      body.push(list);
    }
    var content = dialogShell(tr("instances.dialog.title", { name: model.name || model.id }), tr("brand"), body, [
      el("button", { type: "button", class: "lm-btn", "data-dlg-close": "1", text: tr("action.close") }),
    ]);
    bindDialogClose(content);
    content.addEventListener("click", function (event) {
      var btn = event.target.closest('[data-act="stop-instance"]');
      if (!btn) return;
      var instanceId = btn.dataset.instanceId;
      closeDialog();
      submitWrite("engine_stop", { instance_id: instanceId }, "stop:" + instanceId);
    });
    openDialogNode(content, opener);
  }

  // ---------------------------------------------------------------------------
  // Event handling
  // ---------------------------------------------------------------------------
  function copyText(text) {
    function fallback() {
      try {
        var area = document.createElement("textarea");
        area.value = text;
        area.setAttribute("readonly", "readonly");
        area.style.position = "fixed";
        area.style.opacity = "0";
        document.body.appendChild(area);
        area.select();
        var ok = document.execCommand("copy");
        document.body.removeChild(area);
        if (ok) toast(tr("toast.copied"), false);
        else toast(tr("toast.copyFailed"), true);
      } catch (error) {
        toast(tr("toast.copyFailed"), true);
      }
    }
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(function () {
        toast(tr("toast.copied"), false);
      }, fallback);
    } else {
      fallback();
    }
  }

  function navigate(view) {
    if (state.view === view) return;
    state.view = view;
    closeCardMenuNow();
    state.filterOpen = false;
    renderAll();
    byId("content").scrollTop = 0;
  }

  function startModelsNow(modelIds, runtimeId) {
    var ids = [];
    (modelIds || []).forEach(function (id) {
      if (id && ids.indexOf(id) === -1) ids.push(id);
    });
    if (!ids.length) return;
    var first = findModel(ids[0]);
    if (!first || first.status !== "ready" || first.catalog_only) {
      toast(tr("start.needModel"), true);
      return;
    }
    var runtime = runtimeId || Lib.preferredStartRuntimeId(first, (state.data && state.data.runtimes) || []);
    if (!runtime) {
      state.runtimeForm.engine = first.engine || "llama.cpp";
      navigate("runtimes");
      toast(tr("start.noRuntime", { engine: first.engine || "" }) + " " + tr("start.noRuntimeHint"), true);
      return;
    }
    var payload = { runtime_id: runtime, model_ids: ids };
    if (isHostTtsModel(first)) {
      var voice = rememberedTtsVoice(first.id);
      if (voice) payload.voice = voice;
    }
    submitWrite("engine_start", payload, "start:" + ids.join(","));
  }

  var menuCloseTimer = null;
  var menuOpenedByPointer = false;

  function isCardMenuTarget(node) {
    return Boolean(node && node.closest && node.closest("[data-menu-root], .lm-card-menu"));
  }

  function cancelCloseCardMenu() {
    if (menuCloseTimer) {
      clearTimeout(menuCloseTimer);
      menuCloseTimer = null;
    }
  }

  function cardMenuButton(id) {
    return id ? document.querySelector('[data-focus-key="more:' + cssEscape(id) + '"]') : null;
  }

  function cardMenuItems() {
    return Array.prototype.slice.call(document.querySelectorAll(".lm-card-menu .lm-menu-item"));
  }

  function focusCardMenuItem(index) {
    var items = cardMenuItems();
    if (!items.length) return;
    items[(index + items.length) % items.length].focus({ preventScroll: true });
  }

  // WebKit can match :focus-visible after a tap or a programmatic refocus,
  // so the menu styles follow the input that was actually used last.
  function setInputMode(mode) {
    if (document.documentElement.dataset.input !== mode) document.documentElement.dataset.input = mode;
  }

  // The menu is mounted in place: rebuilding the grid would drop focus and
  // swallow the click that dismissed it.
  function closeCardMenuNow() {
    cancelCloseCardMenu();
    menuOpenedByPointer = false;
    if (!state.menuFor) return;
    var btn = cardMenuButton(state.menuFor);
    state.menuFor = null;
    var menu = document.querySelector(".lm-card-menu");
    if (menu) menu.remove();
    if (btn) {
      btn.setAttribute("aria-expanded", "false");
      var card = btn.closest(".lm-card");
      if (card) card.classList.remove("is-menu-open");
    }
  }

  // Closes the menu for a chosen item and returns the control that should
  // get focus back, since the item itself is gone.
  function dismissCardMenu(target) {
    if (!target.closest(".lm-card-menu")) return target;
    var btn = cardMenuButton(target.dataset.modelId);
    closeCardMenuNow();
    return btn || target;
  }

  function closeCardMenuSoon() {
    cancelCloseCardMenu();
    if (!state.menuFor) return;
    menuCloseTimer = setTimeout(function () {
      menuCloseTimer = null;
      var active = document.activeElement;
      if (document.documentElement.dataset.input === "keyboard" && active && active.closest(".lm-card-menu")) return;
      closeCardMenuNow();
    }, 160);
  }

  function openCardMenu(id, byPointer) {
    if (!id) return;
    cancelCloseCardMenu();
    if (state.menuFor === id) {
      menuOpenedByPointer = Boolean(byPointer);
      positionOpenMenu();
      return;
    }
    closeCardMenuNow();
    var btn = cardMenuButton(id);
    var model = findModel(id);
    if (!btn || !model) return;
    menuOpenedByPointer = Boolean(byPointer);
    state.menuFor = id;
    btn.setAttribute("aria-expanded", "true");
    var card = btn.closest(".lm-card");
    if (card) card.classList.add("is-menu-open");
    btn.parentNode.appendChild(buildCardMenu(model, viewContext()));
    positionOpenMenu();
  }

  function handleCardMenuKey(event) {
    var target = event.target;
    if (!isCardMenuTarget(target)) return;
    var key = event.key;
    var items = cardMenuItems();
    var index = items.indexOf(target);
    var step = key === "ArrowDown" ? 1 : key === "ArrowUp" ? -1 : 0;
    if (index === -1) {
      if (!step || target.dataset.act !== "toggle-menu") return;
      openCardMenu(target.dataset.modelId, false);
      focusCardMenuItem(step > 0 ? 0 : -1);
      event.preventDefault();
      return;
    }
    if (step) focusCardMenuItem(index + step);
    else if (key === "Home") focusCardMenuItem(0);
    else if (key === "End") focusCardMenuItem(-1);
    else if (key === "Tab") {
      // Let the browser continue from the trigger.
      dismissCardMenu(target).focus({ preventScroll: true });
      return;
    } else return;
    event.preventDefault();
  }

  function positionOpenMenu() {
    var menu = document.querySelector(".lm-card-menu");
    var btn = document.querySelector('.lm-card.is-menu-open [data-act="toggle-menu"]');
    if (!menu || !btn) return;
    var rect = btn.getBoundingClientRect();
    var gap = 4;
    menu.style.position = "fixed";
    menu.style.left = "auto";
    menu.style.right = Math.max(8, window.innerWidth - rect.right) + "px";
    var height = menu.offsetHeight || 168;
    if (rect.top - gap - height < 8) {
      menu.style.top = Math.min(window.innerHeight - height - 8, rect.bottom + gap) + "px";
      menu.style.bottom = "auto";
    } else {
      menu.style.top = "auto";
      menu.style.bottom = Math.max(8, window.innerHeight - rect.top + gap) + "px";
    }
  }

  function handlePrimary(modelId) {
    var model = findModel(modelId);
    if (!model) {
      toast(tr("toast.failed", { code: "NOT_FOUND", message: modelId || "" }), true);
      return;
    }
    var ctx = viewContext();
    var action = Lib.primaryAction(model, ctx);
    if (action.disabled) {
      toast(
        action.key === "starting"
          ? tr("toast.starting")
          : action.key === "waiting_approval" || action.key === "stopping"
            ? tr("toast.waiting")
            : tr("toast.accepted"),
        false
      );
      return;
    }
    if (action.kind === "engine_stop") {
      submitWrite("engine_stop", { instance_id: action.instanceId }, "stop:" + action.instanceId);
    } else if (action.kind === "download_cancel") {
      submitWrite("download_cancel", { download_id: action.downloadId }, "cancel:" + action.downloadId);
    } else if (action.kind === "catalog_download") {
      if (!action.catalogId) {
        toast(tr("download.needFiles"), true);
        return;
      }
      submitWrite("model_download", { catalog_id: action.catalogId }, "primary:" + modelId);
    } else if (action.kind === "model_download") {
      submitWrite("model_download", action.request, "primary:" + modelId);
    } else if (action.kind === "model_download_manifest") {
      var req = Lib.manifestRequestFromModel(model);
      if (!req) {
        toast(tr("download.needFiles"), true);
        return;
      }
      submitWrite("model_download", req, "primary:" + modelId);
    } else if (action.kind === "install_runtime") {
      state.runtimeForm.engine = action.engine || model.engine || "llama.cpp";
      navigate("runtimes");
      toast(tr("toast.installedPreselect", { engine: state.runtimeForm.engine }), false);
    } else if (action.kind === "start") {
      startModelsNow([modelId]);
    } else if (action.kind === "open_instances") {
      openInstancesDialog(modelId, document.activeElement);
    } else if (action.kind === "details") {
      openDetailDialog(modelId, document.activeElement);
    }
  }

  function handleActClick(event) {
    var target = event.target.closest("[data-act]");
    if (state.menuFor && !isCardMenuTarget(event.target) && !(target && target.dataset.act === "toggle-menu")) {
      closeCardMenuNow();
    }
    if (!target) {
      if (event.target.closest(".lm-filter-wrap")) return;
      if (state.filterOpen) {
        state.filterOpen = false;
        renderToolbar();
      }
      return;
    }
    var act = target.dataset.act;
    if (act === "category") {
      state.category = target.dataset.category || "all";
      state.subcategory = "all";
      if (state.category === "all") state.status = state.status;
      renderCurrentViewOnly();
    } else if (act === "subcategory") {
      state.subcategory = target.dataset.subcategory || "all";
      renderCurrentViewOnly();
    } else if (act === "status") {
      state.status = target.dataset.status || "all";
      renderCurrentViewOnly();
    } else if (act === "primary") {
      handlePrimary(target.dataset.modelId);
    } else if (act === "open-detail") {
      openDetailDialog(target.dataset.modelId, dismissCardMenu(target));
    } else if (act === "open-manage") {
      openManageDialog(target.dataset.modelId, dismissCardMenu(target));
    } else if (act === "open-folder") {
      closeCardMenuNow();
      if (target.getAttribute("aria-disabled") === "true" || target.disabled) {
        toast(tr("toast.folderMissing"), true);
        return;
      }
      revealModelFolder(target.dataset.modelId);
    } else if (act === "copy-name") {
      var model = findModel(target.dataset.modelId);
      copyText((model && (model.name || model.id)) || target.dataset.modelId || "");
    } else if (act === "copy-text") {
      copyText(target.dataset.copy || "");
    } else if (act === "toggle-menu") {
      event.preventDefault();
      var id = target.dataset.modelId;
      cancelCloseCardMenu();
      if (state.menuFor === id) {
        if (menuOpenedByPointer) {
          // Hover already opened it. Do not pin: leaving still dismisses.
          return;
        }
        closeCardMenuNow();
        return;
      }
      openCardMenu(id, false);
      // Clicks without a pointer (Enter, Space, assistive tech) enter the menu.
      if (event.detail === 0 && document.documentElement.dataset.input !== "pointer") focusCardMenuItem(0);
    } else if (act === "delete-model") {
      var returnTo = dismissCardMenu(target);
      if (returnTo !== target && document.documentElement.dataset.input === "keyboard") returnTo.focus({ preventScroll: true });
      var reason = target.dataset.reason;
      if (target.getAttribute("aria-disabled") === "true") {
        toast(tr("toast.deleteBusy", { reason: reason || "" }), true);
        return;
      }
      submitWrite("model_delete", { model_id: target.dataset.modelId }, "delete-model:" + target.dataset.modelId);
    } else if (act === "stop-instance") {
      submitWrite("engine_stop", { instance_id: target.dataset.instanceId }, "stop:" + target.dataset.instanceId);
    } else if (act === "cancel-download") {
      submitWrite("download_cancel", { download_id: target.dataset.downloadId }, "cancel:" + target.dataset.downloadId);
    } else if (act === "retry-download") {
      var task = ((state.data && state.data.downloads) || []).find(function (item) {
        return item.id === target.dataset.downloadId;
      });
      if (!task || !task.request) return;
      if (task.kind === "model") submitWrite("model_download", task.request, "retry-dl:" + task.id);
      else submitWrite("runtime_install", task.request, "retry-dl:" + task.id);
    } else if (act === "open-instance") {
      state.highlightInstance = target.dataset.instanceId;
      state.focusInstance = null;
      closeCardMenuNow();
      state.view = "instances";
      state.filterOpen = false;
      renderAll();
      byId("content").scrollTop = 0;
      var card = document.querySelector('[data-instance-card="' + cssEscape(target.dataset.instanceId || "") + '"]');
      if (card && typeof card.scrollIntoView === "function") card.scrollIntoView({ block: "nearest" });
      var stopBtn = document.querySelector('[data-focus-key="stop-inst:' + cssEscape(target.dataset.instanceId || "") + '"]');
      if (stopBtn) stopBtn.focus({ preventScroll: true });
    } else if (act === "retry-instance") {
      var ids = [];
      try {
        ids = JSON.parse(target.dataset.modelIds || "[]");
      } catch (error) {
        ids = [];
      }
      startModelsNow(ids, target.dataset.runtimeId);
    } else if (act === "query-releases") {
      queryReleases();
    } else if (act === "install-build") {
      submitWrite(
        "runtime_install",
        {
          engine: target.dataset.engine,
          backend: target.dataset.backend,
          tag: target.dataset.tag,
          variant: target.dataset.variant,
        },
        "runtime-install:" + target.dataset.engine + ":" + target.dataset.backend + ":" + target.dataset.tag + ":" + target.dataset.variant
      );
    } else if (act === "delete-runtime") {
      var disabled = target.getAttribute("aria-disabled") === "true";
      if (disabled) {
        toast(tr("toast.deleteBusy", { reason: target.title || "" }), true);
        return;
      }
      submitWrite("runtime_delete", { runtime_id: target.dataset.runtimeId }, "delete-runtime:" + target.dataset.runtimeId);
    } else if (act === "retry-state") {
      if (state.retryTimer) {
        clearTimeout(state.retryTimer);
        state.retryTimer = null;
      }
      loadState();
    } else if (act === "open-download") {
      openDownloadDialog(target);
    } else if (act === "clear-filters") {
      resetFilters();
    } else if (act === "status-all") {
      state.status = "all";
      renderCurrentViewOnly();
    }
  }

  function resetFilters() {
    state.filterOpen = false;
    state.search = "";
    state.category = "all";
    state.subcategory = "all";
    state.engine = "all";
    state.source = "all";
    state.sort = "default";
    state.direction = "asc";
    state.status = "all";
    renderToolbar();
    renderCurrentViewOnly();
  }

  function queryReleases() {
    var form = state.runtimeForm;
    var args = { engine: form.engine, backend: form.backend };
    if (form.tag.trim()) args.tag = form.tag.trim();
    form.loading = true;
    form.error = "";
    renderRuntimesView();
    var seq = ++state.runtimeSeq;
    callAction("runtime_releases", args)
      .then(function (result) {
        if (seq !== state.runtimeSeq) return;
        form.loading = false;
        form.builds = result.builds || [];
      })
      .catch(function (error) {
        if (seq !== state.runtimeSeq) return;
        form.loading = false;
        form.builds = [];
        form.error = tr("toast.failed", { code: error.code || "ERROR", message: error.message || "" });
      })
      .then(function () {
        if (seq === state.runtimeSeq) {
          state.runtimeForm = form;
          renderToolbar();
          renderRuntimesView();
          var focus = document.querySelector('[data-focus-key="rf-query"]');
          if (focus) focus.focus({ preventScroll: true });
        }
      });
  }

  function bindStaticEvents() {
    byId("search").addEventListener("input", function (event) {
      state.search = event.target.value;
      renderToolbar();
      renderCurrentViewOnly();
    });
    byId("search-clear").addEventListener("click", function () {
      state.search = "";
      renderToolbar();
      renderCurrentViewOnly();
      byId("search").focus();
    });
    byId("filter-btn").addEventListener("click", function () {
      state.filterOpen = !state.filterOpen;
      renderToolbar();
      if (state.filterOpen) {
        var first = document.querySelector('#filter-pop input[name="filter-engine"]');
        if (first) first.focus();
      }
    });
    byId("filter-close").addEventListener("click", function () {
      state.filterOpen = false;
      renderToolbar();
      byId("filter-btn").focus();
    });
    document.querySelectorAll('input[name="filter-engine"]').forEach(function (input) {
      input.addEventListener("change", function () {
        if (input.checked) {
          state.engine = input.value;
          renderToolbar();
          renderCurrentViewOnly();
        }
      });
    });
    document.querySelectorAll('input[name="filter-source"]').forEach(function (input) {
      input.addEventListener("change", function () {
        if (input.checked) {
          state.source = input.value;
          renderToolbar();
          renderCurrentViewOnly();
        }
      });
    });
    document.querySelectorAll(".lm-sort-btn").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var value = btn.dataset.sort;
        if (value === "default") {
          state.sort = "default";
          state.direction = "asc";
        } else if (state.sort === value) {
          state.direction = state.direction === "asc" ? "desc" : "asc";
        } else {
          state.sort = value;
          state.direction = "asc";
        }
        renderToolbar();
        renderCurrentViewOnly();
        var again = document.querySelector('.lm-sort-btn[data-sort="' + value + '"]');
        if (again) again.focus({ preventScroll: true });
      });
    });
    byId("filter-reset").addEventListener("click", function () {
      state.filterOpen = false;
      resetFilters();
      toast(tr("toast.reset"), false);
      byId("filter-btn").focus();
    });
    byId("download-model-btn").addEventListener("click", function (event) {
      openDownloadDialog(event.currentTarget);
    });
    byId("runtime-install-open").addEventListener("click", function () {
      var input = byId("rf-engine");
      if (input) input.focus();
      byId("content").scrollTop = 0;
    });
    byId("running-toggle").addEventListener("click", function () {
      state.runningOpen = !state.runningOpen;
      renderSidebar();
    });
    document.querySelectorAll(".lm-nav-btn").forEach(function (btn) {
      btn.addEventListener("click", function () {
        navigate(btn.dataset.nav);
      });
    });
    document.addEventListener("click", handleActClick);
    document.addEventListener(
      "pointerdown",
      function (event) {
        setInputMode("pointer");
        if (!state.menuFor) return;
        if (!isCardMenuTarget(event.target)) closeCardMenuNow();
      },
      true
    );
    document.addEventListener(
      "keydown",
      function (event) {
        if (event.metaKey || event.ctrlKey || event.altKey) return;
        if (event.key === "Shift" || event.key === "Meta" || event.key === "Control" || event.key === "Alt") return;
        setInputMode("keyboard");
      },
      true
    );
    document.addEventListener("pointermove", function (event) {
      if (!state.menuFor || event.pointerType !== "mouse") return;
      if ((event.movementX || event.movementY) && isCardMenuTarget(event.target)) setInputMode("pointer");
    });
    // iOS WebKit only applies :active when a touch listener exists.
    document.addEventListener("touchstart", function () {}, { passive: true });
    document.addEventListener("pointerover", function (event) {
      if (event.pointerType && event.pointerType !== "mouse") return;
      var root = event.target.closest && event.target.closest("[data-menu-root], .lm-card-menu");
      if (!root) return;
      var id = root.dataset.menuRoot || (root.closest("[data-menu-root]") && root.closest("[data-menu-root]").dataset.menuRoot);
      if (id) openCardMenu(id, true);
    });
    document.addEventListener("pointerout", function (event) {
      if (event.pointerType && event.pointerType !== "mouse") return;
      var from = isCardMenuTarget(event.target);
      var to = isCardMenuTarget(event.relatedTarget);
      if (from && !to) closeCardMenuSoon();
    });
    document.documentElement.addEventListener("mouseleave", function () {
      if (state.menuFor) closeCardMenuSoon();
    });
    window.addEventListener("resize", positionOpenMenu);
    byId("content").addEventListener("scroll", function () {
      if (state.menuFor) positionOpenMenu();
    }, { passive: true });
    document.addEventListener("change", function (event) {
      var field = event.target.closest("[data-rform]");
      if (!field) return;
      var key = field.dataset.rform;
      if (key === "engine" || key === "backend") {
        state.runtimeForm[key] = field.value;
        state.runtimeForm.builds = null;
        state.runtimeForm.error = "";
      } else if (key === "tag" || key === "variant") {
        state.runtimeForm[key] = field.value;
      }
    });
    document.addEventListener("input", function (event) {
      var field = event.target.closest("[data-rform]");
      if (!field) return;
      var key = field.dataset.rform;
      if (key === "tag" || key === "variant") {
        state.runtimeForm[key] = field.value;
      }
    });
    document.addEventListener("keydown", function (event) {
      handleCardMenuKey(event);
      if (event.key === "Escape") {
        if (state.menuFor) {
          var btn = cardMenuButton(state.menuFor);
          closeCardMenuNow();
          if (btn) btn.focus({ preventScroll: true });
          event.preventDefault();
        } else if (state.filterOpen) {
          state.filterOpen = false;
          renderToolbar();
          byId("filter-btn").focus();
          event.preventDefault();
        }
      }
    });
    document.addEventListener("visibilitychange", function () {
      if (!document.hidden) loadState();
    });
    window.addEventListener("pagehide", function () {
      state.unloaded = true;
      if (state.events) {
        try {
          state.events.close();
        } catch (error) {
          /* ignore */
        }
        state.events = null;
      }
      if (state.hostEvents) {
        try {
          state.hostEvents.close();
        } catch (error) {
          /* ignore */
        }
        state.hostEvents = null;
      }
      if (state.retryTimer) clearTimeout(state.retryTimer);
      if (state.eventRetry) clearTimeout(state.eventRetry);
      if (state.fetchTimer) clearTimeout(state.fetchTimer);
      if (state.toastTimer) clearTimeout(state.toastTimer);
    });
  }

  function initIcons() {
    document.querySelectorAll("[data-icon]").forEach(function (node) {
      var name = node.dataset.icon;
      node.innerHTML = iconSvg(name, 16);
    });
  }

  function init() {
    initialLang();
    initIcons();
    bindStaticEvents();
    renderAll();
    if (Theme) {
      try {
        Theme.start();
      } catch (error) {
        /* host settings are best-effort before first state fetch */
      }
      Theme.onChange(function (settings) {
        if (settings && settings.locale) lang = settings.locale === "zh" ? "zh" : "en";
        renderAll();
      });
    }
    connectEvents();
    connectHostActivity();
    loadState();
    startPolling();
  }

  init();
})();
