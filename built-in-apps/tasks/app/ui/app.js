(function () {
'use strict';

var Lib = window.TasksLib;
var Theme = window.XgrassTheme || null;
var lang = Theme ? Theme.initialLocale() : ((navigator.language || 'en').toLowerCase().indexOf('zh') === 0 ? 'zh' : 'en');

var TEXT = {
  zh: {
    title: '任务', back: '返回', lensLabel: '视角', lensList: '列表', lensBoard: '看板', lensMap: '脑图',
    searchPlaceholder: '搜索，或输入 status:failed 这类筛选', searchLabel: '搜索任务', more: '更多操作',
    menuPalette: '命令面板', menuHelp: '快捷键', menuRefresh: '刷新', chipsLabel: '当前筛选', addFilter: '筛选',
    clearFilters: '清除全部', removeFilter: '移除筛选 {text}', groupsLabel: '任务分组', groupsTitle: '智能分组',
    listLabel: '任务流', boardLabel: '任务看板', mapLabel: '任务局部图：方向键平移，加减号缩放，0 适应视口',
    zoomIn: '放大', zoomOut: '缩小', fit: '适应视口', closeInspector: '关闭检视器', inspector: '任务详情',
    paletteTitle: '命令面板', palettePlaceholder: '输入命令、任务编号或筛选，如 status:failed',
    paletteHint: '↑↓ 选择 · Enter 执行 · Esc 关闭', helpTitle: '键盘快捷键', close: '关闭',
    g_needs_you: '需要你', g_running: '运行中', g_retry: '重试 / 中断', g_failed: '失败', g_done_today: '今日完成', g_all: '全部',
    sec_just: '刚刚', sec_today: '今天', sec_earlier: '更早',
    statusPending: '待处理', statusRunning: '运行中', statusRetrying: '重试中', statusWaiting: '等待用户',
    statusInterrupted: '已中断', statusCompleted: '已完成', statusFailed: '失败', statusUnknown: '未知状态',
    statusActive: '进行中', statusEnded: '已结束',
    fk_status: '状态', fk_worker: '执行者', fk_role: '角色', fk_has: '含',
    has_deliveries: '有交付', has_todos: '有待办', has_error: '有错误',
    stepNext: '下一步：{text}', stepLast: '最后记录：{text}', stepNone: '暂无步骤信息',
    needReply: '需要你回复', needReplyLong: '这个任务正在等你回复，回复后它才会继续。',
    progressDone: '已完成 {completed}/{total}', progressCancelled: '已取消 {count} 项', progressUnknown: '未知 {count} 项',
    deliveryCount: '{count} 个交付', relNow: '刚刚', relM: '{n} 分钟前', relH: '{n} 小时前', relD: '{n} 天前',
    note_cleared: '待办清单已被清空', note_invalid: '待办记录无效，无法显示', note_partial: '部分待办记录无效，已忽略',
    note_unavailable: '会话日志不可读，无法显示待办', note_empty: '没有待办清单',
    cancelledHeading: '已取消（{count}）', todoCurrent: '进行中', todoUnknown: '未知状态',
    expandChecklist: '展开待办清单', collapseChecklist: '收起待办清单',
    secStep: '当前步骤', secResult: '结果', secFailure: '失败原因', secInterrupted: '中断原因', secWaiting: '等待你',
    secChecklist: '待办清单', secInfo: '信息', fullTask: '完整任务描述', worker: '执行者', role: '角色',
    deliveries: '交付', created: '创建', updated: '更新', taskId: '编号', noResult: '没有结果摘要', noDelivery: '无交付',
    actionDeliveries: '查看交付文件', actionOpenHost: '在宿主中打开任务详情', actionShowMap: '在脑图中查看',
    emptyNeverTitle: '还没有任务', emptyNeverHint: '派发 worker 任务后，它们会出现在这里。',
    emptyFilteredTitle: '没有符合筛选的任务', emptyFilteredHint: '换个关键词，或清除筛选。',
    empty_needs_you_t: '没有需要你处理的任务', empty_needs_you_h: '任务在等你回复时会出现在这里。',
    empty_running_t: '当前没有运行中的任务', empty_running_h: '任务开始执行后会出现在这里。',
    empty_retry_t: '没有重试或中断的任务', empty_retry_h: '重试中或被中断的任务会出现在这里。',
    empty_failed_t: '没有失败的任务', empty_failed_h: '任务失败时会显示失败原因。',
    empty_done_today_t: '今天还没有完成的任务', empty_done_today_h: '今天完成的任务会出现在这里。',
    empty_all_t: '没有任务', empty_all_h: '换个视角看看。',
    errorTitle: '加载任务失败', retry: '重试', showAll: '查看全部任务', loading: '正在加载任务…',
    bannerStale: '连接已断开，当前数据可能已过期，正在重连…', bannerRefreshFailed: '刷新失败：{message}（保留上次成功的数据）',
    authMissing: '缺少 Tasks 访问凭据，请从启动台重新打开 Tasks。', authInvalid: 'Tasks 访问凭据无效或已过期，请从启动台重新打开 Tasks。',
    connConnecting: '连接中', connLive: '实时', connReconnecting: '重连中', connStale: '数据可能过期',
    footCount: '共 {total} 个任务，显示 {shown} 个', footTime: '更新于 {time}',
    mapHint: '拖动平移 · 滚轮缩放 · 方向键平移 · +/− 缩放 · 0 适应', mapMore: '另有 {count} 项',
    mapEmptyTitle: '没有可显示的任务', mapEmptyHint: '选择一个任务，这里会显示它周围的局部图。',
    palGoto: '跳转：{name}', palLens: '视图：{name}', palRefresh: '刷新', palHelp: '显示快捷键',
    palClear: '清除全部筛选', palFilter: '筛选：{name}', palFilterWorker: '筛选执行者：{name}',
    palApply: '应用筛选：{text}', palNoResults: '没有匹配项', filterPrefix: '筛选 ',
    annNew: '新任务 #{id} {title}', annStatus: '任务 #{id} {title}：{from} → {to}', annMore: '另有 {count} 项变化',
    annShown: '显示 {count} 个任务',
    hNav: '导航', hSearch: '搜索与筛选', hView: '视图', hMap: '脑图', hOther: '其它',
    helpMove: '在列表中移动', helpHomeEnd: '跳到首项 / 末项', helpOpen: '打开检视器（焦点移入）',
    helpPreview: '快速预览（焦点不动）', helpExpand: '展开 / 收起待办清单', helpEsc: '关闭检视器 / 返回',
    helpSearch: '聚焦搜索', helpPalette: '命令面板', helpSyntax: '搜索框输入 status:failed、worker:名称、role:角色、has:files，Enter 变为筛选标签',
    helpLens: '切换 列表 / 看板 / 脑图', helpGroup: '切换智能分组', helpPan: '平移', helpZoom: '缩放', helpFit: '适应视口',
    helpRefresh: '刷新', helpHelp: '打开本表'
  },
  en: {
    title: 'Tasks', back: 'Back', lensLabel: 'Lens', lensList: 'List', lensBoard: 'Board', lensMap: 'Map',
    searchPlaceholder: 'Search, or type a filter like status:failed', searchLabel: 'Search tasks', more: 'More actions',
    menuPalette: 'Command palette', menuHelp: 'Keyboard shortcuts', menuRefresh: 'Refresh', chipsLabel: 'Active filters', addFilter: 'Filter',
    clearFilters: 'Clear all', removeFilter: 'Remove filter {text}', groupsLabel: 'Task groups', groupsTitle: 'SMART GROUPS',
    listLabel: 'Task stream', boardLabel: 'Task board', mapLabel: 'Local task map: arrow keys pan, plus and minus zoom, 0 fits the view',
    zoomIn: 'Zoom in', zoomOut: 'Zoom out', fit: 'Fit to view', closeInspector: 'Close inspector', inspector: 'TASK DETAILS',
    paletteTitle: 'Command palette', palettePlaceholder: 'Type a command, task id or filter such as status:failed',
    paletteHint: 'Up/Down select · Enter run · Esc close', helpTitle: 'Keyboard shortcuts', close: 'Close',
    g_needs_you: 'Needs you', g_running: 'Running', g_retry: 'Retry / interrupted', g_failed: 'Failed', g_done_today: 'Done today', g_all: 'All',
    sec_just: 'Just now', sec_today: 'Today', sec_earlier: 'Earlier',
    statusPending: 'Pending', statusRunning: 'Running', statusRetrying: 'Retrying', statusWaiting: 'Waiting for you',
    statusInterrupted: 'Interrupted', statusCompleted: 'Completed', statusFailed: 'Failed', statusUnknown: 'Unknown status',
    statusActive: 'Active', statusEnded: 'Ended',
    fk_status: 'Status', fk_worker: 'Worker', fk_role: 'Role', fk_has: 'Has',
    has_deliveries: 'deliveries', has_todos: 'checklist', has_error: 'error',
    stepNext: 'Next: {text}', stepLast: 'Last recorded: {text}', stepNone: 'No step information',
    needReply: 'Your reply is needed', needReplyLong: 'This task is waiting for your reply and will continue after you answer.',
    progressDone: 'Completed {completed}/{total}', progressCancelled: '{count} cancelled', progressUnknown: '{count} unknown',
    deliveryCount: '{count} delivered', relNow: 'just now', relM: '{n}m ago', relH: '{n}h ago', relD: '{n}d ago',
    note_cleared: 'The checklist was cleared', note_invalid: 'Checklist records are invalid and cannot be shown',
    note_partial: 'Some checklist records were invalid and ignored', note_unavailable: 'The session log is unreadable, so the checklist is unavailable',
    note_empty: 'No checklist', cancelledHeading: 'Cancelled ({count})', todoCurrent: 'In progress', todoUnknown: 'Unknown status',
    expandChecklist: 'Expand checklist', collapseChecklist: 'Collapse checklist',
    secStep: 'CURRENT STEP', secResult: 'RESULT', secFailure: 'FAILURE', secInterrupted: 'INTERRUPTED', secWaiting: 'WAITING FOR YOU',
    secChecklist: 'CHECKLIST', secInfo: 'INFO', fullTask: 'Full task description', worker: 'Worker', role: 'Role',
    deliveries: 'Deliveries', created: 'Created', updated: 'Updated', taskId: 'Id', noResult: 'No result summary', noDelivery: 'No deliveries',
    actionDeliveries: 'View delivered files', actionOpenHost: 'Open task details in host', actionShowMap: 'Show in map',
    emptyNeverTitle: 'No tasks yet', emptyNeverHint: 'Tasks appear here once workers are dispatched.',
    emptyFilteredTitle: 'No tasks match the filters', emptyFilteredHint: 'Try other words or clear the filters.',
    empty_needs_you_t: 'Nothing needs you', empty_needs_you_h: 'Tasks waiting for your reply show up here.',
    empty_running_t: 'Nothing is running', empty_running_h: 'Tasks appear here once they start.',
    empty_retry_t: 'No retrying or interrupted tasks', empty_retry_h: 'Retrying and interrupted tasks show up here.',
    empty_failed_t: 'No failed tasks', empty_failed_h: 'Failure reasons appear here when a task fails.',
    empty_done_today_t: 'Nothing completed today yet', empty_done_today_h: 'Tasks completed today show up here.',
    empty_all_t: 'No tasks', empty_all_h: 'Try another lens.',
    errorTitle: 'Could not load tasks', retry: 'Retry', showAll: 'Show all tasks', loading: 'Loading tasks…',
    bannerStale: 'Connection lost. Data may be stale while reconnecting…', bannerRefreshFailed: 'Refresh failed: {message} (keeping the last good data)',
    authMissing: 'Missing Tasks access capability. Reopen Tasks from the Launchpad.', authInvalid: 'Tasks access capability is invalid or expired. Reopen Tasks from the Launchpad.',
    connConnecting: 'Connecting', connLive: 'Live', connReconnecting: 'Reconnecting', connStale: 'Data may be stale',
    footCount: '{total} tasks, {shown} shown', footTime: 'Updated {time}',
    mapHint: 'Drag to pan · wheel to zoom · arrows pan · +/- zoom · 0 fit', mapMore: '{count} more',
    mapEmptyTitle: 'Nothing to show', mapEmptyHint: 'Select a task to see the local map around it.',
    palGoto: 'Go to: {name}', palLens: 'Lens: {name}', palRefresh: 'Refresh', palHelp: 'Show keyboard shortcuts',
    palClear: 'Clear all filters', palFilter: 'Filter: {name}', palFilterWorker: 'Filter worker: {name}',
    palApply: 'Apply filter: {text}', palNoResults: 'No matches', filterPrefix: 'Filter ',
    annNew: 'New task #{id} {title}', annStatus: 'Task #{id} {title}: {from} → {to}', annMore: '{count} more changes',
    annShown: 'Showing {count} tasks',
    hNav: 'NAVIGATION', hSearch: 'SEARCH AND FILTER', hView: 'LENSES', hMap: 'MAP', hOther: 'OTHER',
    helpMove: 'Move in the list', helpHomeEnd: 'Jump to first / last', helpOpen: 'Open inspector (focus moves in)',
    helpPreview: 'Quick preview (focus stays)', helpExpand: 'Expand / collapse checklist', helpEsc: 'Close inspector / go back',
    helpSearch: 'Focus search', helpPalette: 'Command palette', helpSyntax: 'Type status:failed, worker:name, role:name or has:files in search, then Enter to make a chip',
    helpLens: 'Switch List / Board / Map', helpGroup: 'Switch smart group', helpPan: 'Pan', helpZoom: 'Zoom', helpFit: 'Fit to view',
    helpRefresh: 'Refresh', helpHelp: 'Open this sheet'
  }
};

function t(key, params) {
  var text = (TEXT[lang] && TEXT[lang][key]) || TEXT.en[key] || key;
  if (params) Object.keys(params).forEach(function (n) { text = text.split('{' + n + '}').join(String(params[n])); });
  return text;
}

function byId(id) { return document.getElementById(id); }

function el(tag, attrs, children) {
  var node = document.createElement(tag);
  if (attrs) {
    Object.keys(attrs).forEach(function (key) {
      var value = attrs[key];
      if (value === undefined || value === null) return;
      if (key === 'text') node.textContent = String(value);
      else if (key === 'className') node.className = value;
      else if (key === 'onClick') node.addEventListener('click', value);
      else if (key === 'hidden') node.hidden = Boolean(value);
      else if (key === 'disabled') node.disabled = Boolean(value);
      else node.setAttribute(key, String(value));
    });
  }
  (children || []).forEach(function (child) {
    if (child === null || child === undefined) return;
    node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
  });
  return node;
}

function clear(node) {
  while (node && node.firstChild) node.removeChild(node.firstChild);
  return node;
}

var SVG_NS = 'http://www.w3.org/2000/svg';

function svgEl(tag, attrs, children) {
  var node = document.createElementNS(SVG_NS, tag);
  if (attrs) {
    Object.keys(attrs).forEach(function (key) {
      var value = attrs[key];
      if (value === undefined || value === null) return;
      node.setAttribute(key, String(value));
    });
  }
  (children || []).forEach(function (child) {
    if (child === null || child === undefined) return;
    node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
  });
  return node;
}

var CIRCLE = 'M12 3a9 9 0 100 18 9 9 0 000-18z';
var ICONS = {
  inbox: ['M4 13l2-8h12l2 8', 'M4 13v6h16v-6', 'M4 13h5l1 2h4l1-2h5'],
  list: ['M8 6h12', 'M8 12h12', 'M8 18h12', 'M4 6h.01', 'M4 12h.01', 'M4 18h.01'],
  board: ['M4 5h6v14H4z', 'M14 5h6v9h-6z'],
  map: ['M4 12h5', 'M9 12l5-6h6', 'M9 12l5 6h6'],
  search: ['M11 4a7 7 0 100 14 7 7 0 000-14z', 'M20 20l-4-4'],
  more: ['M5 12h.01', 'M12 12h.01', 'M19 12h.01'],
  command: ['M9 6a3 3 0 10-3 3h12a3 3 0 10-3-3v12a3 3 0 103-3H6a3 3 0 103 3z'],
  keyboard: ['M3 7h18v10H3z', 'M7 11h.01', 'M11 11h.01', 'M15 11h.01', 'M8 14h8'],
  refresh: ['M20 11a8 8 0 10-2 6', 'M20 5v6h-6'],
  plus: ['M12 5v14', 'M5 12h14'],
  minus: ['M5 12h14'],
  close: ['M6 6l12 12', 'M18 6L6 18'],
  back: ['M15 6l-6 6 6 6'],
  fit: ['M4 9V4h5', 'M20 9V4h-5', 'M4 15v5h5', 'M20 15v5h-5'],
  chev: ['M9 6l6 6-6 6'],
  open: ['M14 4h6v6', 'M20 4l-9 9', 'M18 14v5H5V6h5'],
  files: ['M7 3h7l5 5v13H7z', 'M14 3v5h5'],
  alert: ['M12 4l9 16H3z', 'M12 10v4', 'M12 17h.01'],
  s_pending: [CIRCLE],
  s_running: ['M21 12a9 9 0 11-9-9'],
  s_waiting: [CIRCLE, 'M12 8v5', 'M12 16h.01'],
  s_retrying: ['M20 11a8 8 0 10-2 6', 'M20 5v6h-6'],
  s_interrupted: [CIRCLE, 'M10 9v6', 'M14 9v6'],
  s_completed: [CIRCLE, 'M8 12l3 3 5-6'],
  s_failed: [CIRCLE, 'M9 9l6 6', 'M15 9l-6 6'],
  s_unknown: [CIRCLE, 'M9.5 9.5a2.5 2.5 0 015 0c0 1.5-2.5 2-2.5 3.5', 'M12 17h.01'],
  t_current: [CIRCLE, 'M12 8v4l3 2'],
  t_cancelled: [CIRCLE, 'M8 12h8']
};

function icon(name, extra) {
  var svg = svgEl('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true', focusable: 'false' });
  (ICONS[name] || []).forEach(function (d) { svg.appendChild(svgEl('path', { d: d })); });
  var span = el('span', { className: 'tk-ico' + (extra ? ' ' + extra : '') });
  span.appendChild(svg);
  return span;
}

function shapeIcon(shape) {
  var node = icon('s_' + shape, shape === 'running' ? 'tk-spin' : '');
  node.setAttribute('data-shape', shape);
  return node;
}

function todoIcon(status) {
  var node;
  if (status === 'completed') { node = icon('s_completed'); node.setAttribute('data-shape', 'completed'); }
  else if (status === 'in_progress') { node = icon('t_current'); node.setAttribute('data-shape', 'running'); }
  else if (status === 'pending') { node = icon('s_pending'); node.setAttribute('data-shape', 'pending'); }
  else if (status === 'cancelled') { node = icon('t_cancelled'); node.setAttribute('data-shape', 'unknown'); }
  else { node = icon('s_unknown'); node.setAttribute('data-shape', 'unknown'); }
  return node;
}

function fillIcons(root) {
  var nodes = root.querySelectorAll('[data-icon]');
  for (var i = 0; i < nodes.length; i += 1) {
    if (!nodes[i].firstChild) nodes[i].appendChild(icon(nodes[i].getAttribute('data-icon')));
  }
}

var access = Lib.parseAccessHash(window.location.hash, 'tasksAccess');
var apiBase = Lib.hostCapabilityBase(window.location.pathname, 'tasks');
var focusUrl = Lib.hostFocusPath(window.location.pathname);
var boardCache = Lib.createBoardCache();
var GROUPS = Lib.SMART_GROUPS;
var mqNarrow = window.matchMedia ? window.matchMedia('(max-width: 719px)') : { matches: false };

var state = {
  lens: 'list', group: 'running', groupTouched: false, q: '', chips: [],
  snapshot: null, hasLoaded: false, loading: true, error: '', authInvalid: false, authMessage: '',
  conn: 'connecting', lastUpdated: 0, now: Date.now(),
  selectedId: null, inspectorOpen: false, enterAnim: false, cursorId: null, expanded: {}, pane: 'list',
  tasks: [], counts: null, sections: [], boardCols: [], order: [],
  activated: false, parentOrigin: '', pendingLibraryTask: null, nativeChannel: null, parentHandshake: null,
  refresher: null, focus: null, controllers: [], unloaded: false, messageHandler: null,
  sseController: null, sseTimer: null, sseBackoff: 1000, sseStopped: false, staleTimer: null,
  focusController: null, focusTimer: null, focusStopped: false, calibrationTimer: null, tickTimer: null,
  layout: null, mapGroup: null, mapKey: null, view: { zoom: 1, panX: 0, panY: 0 }, mapDrag: null, suppressClickUntil: 0,
  menuOpen: false
};
var pal = { items: [], active: 0, opener: null };
var helpOpener = null;

function isNarrow() { return Boolean(mqNarrow.matches); }

function taskById(id) {
  var list = state.snapshot ? state.snapshot.tasks : [];
  for (var i = 0; i < list.length; i += 1) if (list[i].id === id) return list[i];
  return null;
}

function trackController(controller) { state.controllers.push(controller); return controller; }
function releaseController(controller) {
  var index = state.controllers.indexOf(controller);
  if (index !== -1) state.controllers.splice(index, 1);
}

function announce(message) {
  var live = byId('live');
  if (!live) return;
  live.textContent = '';
  window.setTimeout(function () { live.textContent = message; }, 30);
}

/* ---------------------------------------------------------- host messaging */

function postToParent(message) {
  if (state.nativeChannel) { state.nativeChannel.send(message); return; }
  if (!window.parent || window.parent === window) return;
  if (!state.parentHandshake) return;
  state.parentHandshake.post(message);
}

function openTask(taskId) {
  if (!state.focus) return;
  state.focus.openTask(taskId);
}

function openLibraryForTask(taskId) {
  try { window.localStorage.setItem('xgrass.libraryPendingTask', String(taskId)); } catch (error) { /* storage unavailable */ }
  var message = { type: 'xgrass.openLibraryTask', taskId: taskId };
  if (state.nativeChannel) { state.nativeChannel.send(message); return; }
  if (!window.parent || window.parent === window) return;
  if (state.parentOrigin && state.activated) {
    try { window.parent.postMessage(message, state.parentOrigin); } catch (error) { /* ignore */ }
  } else {
    state.pendingLibraryTask = taskId;
  }
}

function onWindowMessage(event) {
  if (!state.parentHandshake) return;
  if (!window.parent || window.parent === window) return;
  var result = state.parentHandshake.receive({
    sourceOk: event.source === window.parent,
    origin: event.origin,
    data: event.data
  });
  if (!result) {
    if (event.source === window.parent && typeof event.origin === 'string' && event.origin && event.origin !== 'null') {
      if (!state.parentOrigin) state.parentOrigin = event.origin;
    }
    return;
  }
  state.parentOrigin = result.origin || '';
  handleActivation(result.active);
}

/* ---------------------------------------------------------------- transport */

function readError(resp) {
  return resp.text().then(function (text) {
    var data = null;
    try { data = text ? JSON.parse(text) : null; } catch (error) { data = null; }
    return {
      status: resp.status,
      code: (data && data.code) || 'HTTP_' + resp.status,
      message: (data && data.message) || resp.statusText || 'Request failed'
    };
  });
}

function authPromptText() {
  if (state.authMessage) return state.authMessage;
  return access ? t('authInvalid') : t('authMissing');
}

function handleAuthInvalid() {
  state.authInvalid = true;
  state.loading = false;
  state.authMessage = t('authInvalid');
  state.error = '';
  state.sseStopped = true;
  state.focusStopped = true;
  if (state.sseController) { try { state.sseController.abort(); } catch (error) { /* ignore */ } state.sseController = null; }
  if (state.focusController) { try { state.focusController.abort(); } catch (error) { /* ignore */ } state.focusController = null; }
  if (state.sseTimer !== null) { window.clearTimeout(state.sseTimer); state.sseTimer = null; }
  if (state.focusTimer !== null) { window.clearTimeout(state.focusTimer); state.focusTimer = null; }
  stopCalibration();
  render();
}

function loadBoard() {
  if (state.authInvalid || state.unloaded) return Promise.resolve();
  var controller = trackController(new AbortController());
  return fetch(apiBase + "/board", {
    method: 'GET',
    headers: { 'x-tasks-access': access },
    cache: 'no-store',
    signal: controller.signal
  })
    .then(function (resp) {
      if (resp.status === 401 || resp.status === 403) {
        var authError = { name: 'AuthInvalid' };
        authError.authInvalid = true;
        throw authError;
      }
      if (!resp.ok) return readError(resp).then(function (error) { throw error; });
      return resp.json();
    })
    .then(function (data) {
      releaseController(controller);
      if (state.unloaded) return;
      var prev = state.snapshot;
      state.snapshot = Lib.normalizeSnapshot(data);
      boardCache.write(state.snapshot);
      state.lastUpdated = Date.now();
      state.loading = false;
      state.error = '';
      state.authInvalid = false;
      state.authMessage = '';
      if (!state.hasLoaded) {
        state.hasLoaded = true;
        if (!state.groupTouched) state.group = Lib.defaultGroup(Lib.groupCounts(state.snapshot, { now: Date.now() }));
      } else if (prev) {
        announceChanges(Lib.diffSnapshots(prev, state.snapshot));
      }
      render();
    })
    .catch(function (error) {
      releaseController(controller);
      if (state.unloaded) return;
      if (error && error.name === 'AbortError') return;
      if (error && (error.authInvalid || error.name === 'AuthInvalid')) { handleAuthInvalid(); return; }
      state.loading = false;
      state.error = Lib.errorMessage(error);
      render();
    });
}

function announceChanges(changes) {
  if (!changes || !changes.length) return;
  var parts = changes.slice(0, 3).map(function (change) {
    var title = Lib.truncateText(change.title, 40);
    if (change.kind === 'new') return t('annNew', { id: change.id, title: title });
    return t('annStatus', { id: change.id, title: title, from: bucketLabel(change.from), to: bucketLabel(change.status) });
  });
  if (changes.length > 3) parts.push(t('annMore', { count: changes.length - 3 }));
  announce(parts.join('; '));
}

function setConn(next) {
  if (state.conn === next) return;
  state.conn = next;
  renderBar();
  renderBanner();
  renderFooter();
}

function markDropped() {
  if (state.conn === 'live' || state.conn === 'connecting') setConn('reconnecting');
  if (state.staleTimer === null) {
    state.staleTimer = window.setTimeout(function () {
      state.staleTimer = null;
      if (state.conn === 'reconnecting') setConn('stale');
    }, 12000);
  }
}

function scheduleSseReconnect() {
  if (state.unloaded || state.sseStopped || state.authInvalid) return;
  if (state.sseTimer !== null) window.clearTimeout(state.sseTimer);
  var delay = state.sseBackoff;
  state.sseBackoff = Math.min(state.sseBackoff * 2, 30000);
  state.sseTimer = window.setTimeout(function () { state.sseTimer = null; connectSse(); }, delay);
}

function connectSse() {
  if (state.unloaded || state.sseStopped || state.authInvalid || !access) return;
  if (state.sseController) { try { state.sseController.abort(); } catch (error) { /* ignore */ } state.sseController = null; }
  var controller = trackController(new AbortController());
  state.sseController = controller;
  fetch(apiBase + "/events", {
    method: 'GET',
    headers: { 'x-tasks-access': access, 'accept': 'text/event-stream' },
    cache: 'no-store',
    signal: controller.signal
  })
    .then(function (resp) {
      if (resp.status === 401 || resp.status === 403) {
        var authError = { name: 'AuthInvalid' };
        authError.authInvalid = true;
        throw authError;
      }
      if (!resp.ok) throw new Error('SSE HTTP ' + resp.status);
      if (!resp.body || typeof resp.body.getReader !== 'function') throw new Error('stream unavailable');
      state.sseBackoff = 1000;
      if (state.staleTimer !== null) { window.clearTimeout(state.staleTimer); state.staleTimer = null; }
      setConn('live');
      // Events may have been missed while disconnected: re-read the snapshot.
      if (state.hasLoaded && state.refresher) state.refresher.kick();
      var reader = resp.body.getReader();
      var decoder = new TextDecoder('utf-8');
      var parser = Lib.createSseParser(function (event) {
        if (event.event === 'ready' || event.event === 'changed') {
          if (state.refresher) state.refresher.request();
        }
      });
      function pump() {
        return reader.read().then(function (result) {
          if (result.done) { parser.push(decoder.decode()); parser.flush(); return; }
          parser.push(decoder.decode(result.value, { stream: true }));
          return pump();
        });
      }
      return pump();
    })
    .then(function () {
      releaseController(controller);
      if (state.sseController === controller) state.sseController = null;
      if (state.unloaded || state.sseStopped || state.authInvalid) return;
      markDropped();
      scheduleSseReconnect();
    })
    .catch(function (error) {
      releaseController(controller);
      if (state.sseController === controller) state.sseController = null;
      if (state.unloaded || state.sseStopped || state.authInvalid) return;
      if (error && error.name === 'AbortError') return;
      if (error && (error.authInvalid || error.name === 'AuthInvalid')) { handleAuthInvalid(); return; }
      markDropped();
      scheduleSseReconnect();
    });
}

function scheduleFocus(delay) {
  if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
  if (state.focusTimer !== null) window.clearTimeout(state.focusTimer);
  state.focusTimer = window.setTimeout(function () { state.focusTimer = null; pollFocus(); }, delay);
}

function pollFocus() {
  if (state.unloaded || state.focusStopped || state.authInvalid || !access) return;
  var after = state.focus ? state.focus.getAfter() : 0;
  var controller = trackController(new AbortController());
  state.focusController = controller;
  var url = focusUrl + Lib.buildQuery({ after: after, wait: 20000 });
  fetch(url, {
    method: 'GET',
    headers: { 'x-tasks-access': access },
    cache: 'no-store',
    signal: controller.signal
  })
    .then(function (resp) {
      if (resp.status === 401 || resp.status === 403) {
        var authError = { name: 'AuthInvalid' };
        authError.authInvalid = true;
        throw authError;
      }
      if (!resp.ok) throw new Error('focus poll failed');
      return resp.json();
    })
    .then(function (data) {
      releaseController(controller);
      if (state.focusController === controller) state.focusController = null;
      if (state.unloaded) return;
      var intent = data && data.intent;
      if (intent && state.focus) state.focus.handleFocus(intent);
      scheduleFocus(0);
    })
    .catch(function (error) {
      releaseController(controller);
      if (state.focusController === controller) state.focusController = null;
      if (state.unloaded || state.focusStopped || state.authInvalid) return;
      if (error && error.name === 'AbortError') return;
      if (error && (error.authInvalid || error.name === 'AuthInvalid')) { handleAuthInvalid(); return; }
      scheduleFocus(1000);
    });
}

function startCalibration() {
  if (state.calibrationTimer !== null) window.clearInterval(state.calibrationTimer);
  state.calibrationTimer = null;
  if (!state.activated || state.authInvalid || state.unloaded) return;
  state.calibrationTimer = window.setInterval(function () {
    if (state.unloaded || state.authInvalid || !state.activated) return;
    if (state.refresher) state.refresher.kick();
  }, 30000);
}

function stopCalibration() {
  if (state.calibrationTimer !== null) { window.clearInterval(state.calibrationTimer); state.calibrationTimer = null; }
}

function handleActivation(active) {
  if (state.focus) state.focus.setActive(active);
  state.activated = active;
  if (active && state.pendingLibraryTask !== null && state.parentOrigin) {
    var pendingTaskId = state.pendingLibraryTask;
    state.pendingLibraryTask = null;
    try { window.parent.postMessage({ type: 'xgrass.openLibraryTask', taskId: pendingTaskId }, state.parentOrigin); } catch (error) { /* ignore */ }
  }
  if (active) {
    startCalibration();
    if (state.refresher && !state.authInvalid && access) { state.error = ''; state.refresher.kick(); }
  } else {
    stopCalibration();
  }
}

function retryLoad() {
  if (state.authInvalid) return;
  state.error = '';
  if (!state.snapshot) state.loading = true;
  render();
  if (state.refresher) state.refresher.kick();
}

/* ------------------------------------------------------------------ labels */

var BUCKET_KEYS = {
  pending: 'statusPending', running: 'statusRunning', retrying: 'statusRetrying', waiting_user: 'statusWaiting',
  interrupted: 'statusInterrupted', completed: 'statusCompleted', failed: 'statusFailed', other: 'statusUnknown',
  active: 'statusActive', ended: 'statusEnded'
};

function bucketLabel(bucket) { return t(BUCKET_KEYS[bucket] || 'statusUnknown'); }
function statusLabel(status) { return bucketLabel(Lib.statusBucket(status)); }

function relTime(value) {
  var parts = Lib.relativeParts(Lib.parseTime(value), state.now);
  if (!parts) return '';
  if (parts.unit === 'now') return t('relNow');
  return t(parts.unit === 'm' ? 'relM' : parts.unit === 'h' ? 'relH' : 'relD', { n: parts.n });
}

function absTime(value) {
  var ms = Lib.parseTime(value);
  if (ms === null) return '';
  try { return new Date(ms).toLocaleString(); } catch (error) { return String(value); }
}

function stepDisplay(step) {
  if (step.kind === 'next') return t('stepNext', { text: step.text });
  if (step.kind === 'last') return t('stepLast', { text: step.text });
  if (step.kind === 'none' || step.kind === 'needs_reply') return '';
  return step.text;
}

function progressText(progress) {
  var parts = [];
  if (progress.total > 0) parts.push(t('progressDone', { completed: progress.completed, total: progress.total }));
  if (progress.cancelled > 0) parts.push(t('progressCancelled', { count: progress.cancelled }));
  if (progress.unknown > 0) parts.push(t('progressUnknown', { count: progress.unknown }));
  return parts.join(' · ');
}

function applyLabels() {
  document.title = t('title');
  var nodes = document.querySelectorAll('[data-i18n]');
  for (var i = 0; i < nodes.length; i += 1) nodes[i].textContent = t(nodes[i].getAttribute('data-i18n'));
  nodes = document.querySelectorAll('[data-i18n-aria]');
  for (i = 0; i < nodes.length; i += 1) nodes[i].setAttribute('aria-label', t(nodes[i].getAttribute('data-i18n-aria')));
  nodes = document.querySelectorAll('[data-i18n-title]');
  for (i = 0; i < nodes.length; i += 1) nodes[i].setAttribute('title', t(nodes[i].getAttribute('data-i18n-title')));
  nodes = document.querySelectorAll('[data-i18n-ph]');
  for (i = 0; i < nodes.length; i += 1) nodes[i].setAttribute('placeholder', t(nodes[i].getAttribute('data-i18n-ph')));
  byId('map-hint').textContent = t('mapHint');
}

/* -------------------------------------------------------------- selection */

function spec() {
  var parsed = Lib.parseFilterInput(state.q);
  return { group: state.group, text: parsed.text, chips: state.chips.concat(parsed.chips), now: state.now };
}

function compute() {
  state.now = Date.now();
  var snap = state.snapshot;
  if (!snap) {
    state.tasks = []; state.counts = null; state.sections = []; state.boardCols = []; state.order = [];
    return;
  }
  var sp = spec();
  state.tasks = Lib.selectTasks(snap, sp);
  state.counts = Lib.groupCounts(snap, { text: sp.text, chips: sp.chips, now: sp.now });
  state.sections = Lib.sectionize(state.tasks, state.now);
  state.boardCols = Lib.buildBoardColumns(state.tasks).filter(function (column) { return column.count > 0; });
  var order = [];
  if (state.lens === 'board') {
    state.boardCols.forEach(function (column) { column.tasks.forEach(function (task) { order.push(task); }); });
  } else {
    state.sections.forEach(function (section) { section.tasks.forEach(function (task) { order.push(task); }); });
  }
  state.order = order;
  if (state.selectedId !== null && !taskById(state.selectedId)) {
    state.selectedId = null;
    state.inspectorOpen = false;
    if (state.pane === 'inspector') state.pane = 'list';
  }
}

function cursorTaskId() {
  for (var i = 0; i < state.order.length; i += 1) if (state.order[i].id === state.cursorId) return state.cursorId;
  return state.order.length ? state.order[0].id : null;
}

function captureFocus() {
  var ae = document.activeElement;
  if (!ae || ae === document.body || !ae.closest) return '';
  var row = ae.closest('.tk-row');
  if (row) return '.tk-row[data-task-id="' + row.getAttribute('data-task-id') + '"]';
  if (ae.classList.contains('tk-expander')) return '.tk-expander[data-task-id="' + ae.getAttribute('data-task-id') + '"]';
  if (ae.classList.contains('tk-group')) return '.tk-group[data-group="' + ae.getAttribute('data-group') + '"]';
  if (ae.id === 'insp-title') return '#insp-title';
  var act = ae.getAttribute('data-act');
  if (act) return '[data-act="' + act + '"]';
  return '';
}

function restoreFocus(selector) {
  if (!selector) return;
  var ae = document.activeElement;
  if (ae && ae !== document.body && ae.isConnected) return;
  var node = document.querySelector(selector);
  if (node) node.focus({ preventScroll: true });
}

/* ------------------------------------------------------------------ render */

function render() {
  if (state.unloaded) return;
  var keep = captureFocus();
  compute();
  applyLabels();
  renderBar();
  renderGroups();
  renderChips();
  renderBanner();
  renderStage();
  renderInspector();
  renderFooter();
  restoreFocus(keep);
}

function connLabel() {
  return t(state.conn === 'live' ? 'connLive' : state.conn === 'reconnecting' ? 'connReconnecting' : state.conn === 'stale' ? 'connStale' : 'connConnecting');
}

function renderBar() {
  var app = byId('app');
  app.setAttribute('data-pane', state.pane);
  ['list', 'board', 'map'].forEach(function (lens) {
    var btn = byId('lens-' + lens);
    btn.setAttribute('aria-selected', state.lens === lens ? 'true' : 'false');
    btn.setAttribute('tabindex', state.lens === lens ? '0' : '-1');
  });
  byId('groups-btn-label').textContent = t('g_' + state.group);
  byId('back-btn').hidden = !(isNarrow() && state.pane !== 'list');
  var dot = byId('live-dot');
  dot.setAttribute('data-state', state.conn);
  dot.setAttribute('aria-label', connLabel());
  dot.setAttribute('title', connLabel());
}

function groupIcon(group) {
  var shapes = { needs_you: 'waiting', running: 'running', retry: 'retrying', failed: 'failed', done_today: 'completed' };
  return shapes[group] ? shapeIcon(shapes[group]) : icon('inbox');
}

function renderGroups() {
  var nav = clear(byId('groups'));
  nav.appendChild(el('div', { className: 'tk-groups-title', text: t('groupsTitle') }));
  GROUPS.forEach(function (group) {
    var count = state.counts ? state.counts[group] : 0;
    var btn = el('button', {
      type: 'button', className: 'tk-group', 'data-group': group,
      'aria-label': t('g_' + group) + ', ' + count
    }, [
      groupIcon(group),
      el('span', { className: 'tk-group-label', text: t('g_' + group) }),
      el('span', { className: 'tk-count', text: String(count), 'data-hot': group === 'needs_you' && count > 0 ? 'true' : 'false' })
    ]);
    if (state.group === group) btn.setAttribute('aria-current', 'true');
    btn.addEventListener('click', function () { setGroup(group); });
    nav.appendChild(btn);
  });
}

function chipText(chip) {
  if (chip.key === 'status') return bucketLabel(chip.value);
  if (chip.key === 'has') return t('has_' + chip.value);
  return chip.value;
}

function renderChips() {
  var box = clear(byId('chips'));
  state.chips.forEach(function (chip) {
    var text = t('fk_' + chip.key) + ': ' + chipText(chip);
    var remove = el('button', { type: 'button', className: 'tk-chip-x', 'aria-label': t('removeFilter', { text: text }), title: t('removeFilter', { text: text }) }, [icon('close')]);
    remove.addEventListener('click', function () {
      state.chips = Lib.removeChip(state.chips, chip);
      render();
      announce(t('annShown', { count: state.tasks.length }));
      byId('add-filter').focus();
    });
    box.appendChild(el('span', { className: 'tk-chip', role: 'listitem' }, [
      el('span', { className: 'tk-chip-key', text: t('fk_' + chip.key) + ':' }),
      el('span', { text: chipText(chip) }),
      remove
    ]));
  });
  byId('clear-filters').hidden = !(state.chips.length || state.q.trim());
}

function renderBanner() {
  var banner = byId('banner');
  clear(banner);
  banner.hidden = true;
  banner.removeAttribute('data-kind');
  if (!state.snapshot) return;
  var message = '';
  var kind = '';
  if (state.authInvalid) { message = authPromptText(); kind = 'error'; }
  else if (state.error) { message = t('bannerRefreshFailed', { message: state.error }); kind = 'error'; }
  else if (state.conn === 'reconnecting' || state.conn === 'stale') { message = t('bannerStale'); kind = 'warn'; }
  if (!message) return;
  banner.hidden = false;
  banner.setAttribute('data-kind', kind);
  banner.appendChild(el('span', { text: message }));
  if (!state.authInvalid) banner.appendChild(el('button', { type: 'button', className: 'tk-linkbtn', text: t('retry'), onClick: retryLoad }));
}

function renderFooter() {
  var conn = byId('foot-conn');
  clear(conn);
  var dot = el('span', { className: 'tk-live', 'data-state': state.conn, 'aria-hidden': 'true' });
  conn.appendChild(dot);
  conn.appendChild(el('span', { text: connLabel() }));
  byId('foot-count').textContent = state.snapshot ? t('footCount', { total: state.snapshot.tasks.length, shown: state.tasks.length }) : '';
  var time = '';
  if (state.lastUpdated) { try { time = new Date(state.lastUpdated).toLocaleTimeString(); } catch (error) { time = ''; } }
  byId('foot-time').textContent = time ? t('footTime', { time: time }) : '';
}

function showStateCard(cfg) {
  var box = clear(byId('state'));
  box.hidden = false;
  box.setAttribute('data-kind', cfg.kind);
  if (cfg.kind === 'loading') {
    box.setAttribute('aria-busy', 'true');
    box.appendChild(el('span', { className: 'tk-sr', text: t('loading') }));
    for (var i = 0; i < 7; i += 1) {
      var line1 = el('span', { className: 'tk-skel' });
      line1.style.width = (48 + ((i * 17) % 36)) + '%';
      var line2 = el('span', { className: 'tk-skel' });
      line2.style.width = (28 + ((i * 11) % 30)) + '%';
      box.appendChild(el('div', { className: 'tk-skel-row', 'aria-hidden': 'true' }, [
        el('span', { className: 'tk-skel tk-skel-dot' }),
        el('div', { className: 'tk-skel-lines' }, [line1, line2]),
        el('span', { className: 'tk-skel' })
      ]));
    }
    return;
  }
  box.removeAttribute('aria-busy');
  box.appendChild(el('div', { className: 'tk-state-mark' }, [icon(cfg.icon)]));
  box.appendChild(el('h2', { className: 'tk-state-title', text: cfg.title }));
  if (cfg.hint) box.appendChild(el('p', { className: 'tk-state-hint', text: cfg.hint }));
  if (cfg.actions && cfg.actions.length) {
    var actions = el('div', { className: 'tk-state-actions' });
    cfg.actions.forEach(function (action) {
      actions.appendChild(el('button', { type: 'button', className: 'tk-btn' + (action.primary ? ' tk-btn-primary' : ''), text: action.label, onClick: action.run }));
    });
    box.appendChild(actions);
  }
}

function clearFilters() {
  state.chips = [];
  state.q = '';
  byId('q').value = '';
  render();
}

function stateConfig() {
  var snap = state.snapshot;
  if (!snap) {
    if (state.authInvalid) return { kind: 'error', icon: 'alert', title: t('errorTitle'), hint: authPromptText() };
    if (state.error) return { kind: 'error', icon: 'alert', title: t('errorTitle'), hint: state.error, actions: [{ label: t('retry'), primary: true, run: retryLoad }] };
    return { kind: 'loading' };
  }
  if (snap.tasks.length === 0) return { kind: 'empty', icon: 'inbox', title: t('emptyNeverTitle'), hint: t('emptyNeverHint') };
  if (state.tasks.length === 0) {
    var filtered = state.chips.length > 0 || Lib.parseFilterInput(state.q).text !== '' || Lib.parseFilterInput(state.q).chips.length > 0;
    if (filtered) {
      return { kind: 'empty', icon: 'search', title: t('emptyFilteredTitle'), hint: t('emptyFilteredHint'), actions: [{ label: t('clearFilters'), primary: true, run: clearFilters }] };
    }
    var cfg = { kind: 'empty', icon: 'inbox', title: t('empty_' + state.group + '_t'), hint: t('empty_' + state.group + '_h') };
    if (state.group !== 'all') cfg.actions = [{ label: t('showAll'), run: function () { setGroup('all'); } }];
    return cfg;
  }
  return null;
}

function renderStage() {
  var cfg = stateConfig();
  var list = byId('view-list');
  var board = byId('view-board');
  var map = byId('view-map');
  list.hidden = Boolean(cfg) || state.lens !== 'list';
  board.hidden = Boolean(cfg) || state.lens !== 'board';
  map.hidden = Boolean(cfg) || state.lens !== 'map';
  var box = byId('state');
  if (cfg) {
    clear(byId('list-scroll'));
    clear(byId('board'));
    clear(byId('map-svg'));
    showStateCard(cfg);
    return;
  }
  box.hidden = true;
  if (state.lens !== 'list') clear(byId('list-scroll'));
  if (state.lens !== 'board') clear(byId('board'));
  if (state.lens !== 'map') clear(byId('map-svg'));
  if (state.lens === 'list') renderList();
  else if (state.lens === 'board') renderBoard();
  else renderMap();
}

/* -------------------------------------------------------------------- rows */

function hasChecklistInfo(task) {
  return (Array.isArray(task.todos) && task.todos.length > 0) || Lib.todosNotice(task) !== '' && Lib.todosNotice(task) !== 'empty';
}

function buildRing(progress) {
  var radius = 7.5;
  var dash = Lib.ringDash(Lib.ringFraction(progress), radius);
  var svg = svgEl('svg', { 'class': 'tk-ring', viewBox: '0 0 18 18', 'aria-hidden': 'true', 'data-done': progress.total > 0 && progress.completed === progress.total ? 'true' : 'false' });
  svg.appendChild(svgEl('circle', { 'class': 'tk-ring-track', cx: 9, cy: 9, r: radius }));
  svg.appendChild(svgEl('circle', { 'class': 'tk-ring-arc', cx: 9, cy: 9, r: radius, 'stroke-dasharray': dash.circumference, 'stroke-dashoffset': dash.offset }));
  return svg;
}

function buildRow(task, card, col, rowIndex) {
  var id = task.id;
  var shape = Lib.statusShape(task.status);
  var title = Lib.taskTitle(task) || ('#' + id);
  var step = Lib.stepLine(task);
  var stepText = stepDisplay(step);
  var progress = Lib.progressFor(task.todos);
  var deliveries = Number(task.deliveryCount) > 0 ? Number(task.deliveryCount) : 0;
  var rel = relTime(task.updatedAt);
  var label = ['#' + id + ' ' + title, statusLabel(task.status)];
  if (step.kind === 'needs_reply') label.push(t('needReply'));
  else if (stepText) label.push(stepText);
  var prog = progressText(progress);
  if (prog) label.push(prog);
  if (deliveries) label.push(t('deliveryCount', { count: deliveries }));
  if (rel) label.push(rel);
  var btn = el('button', {
    type: 'button', className: 'tk-row' + (card ? ' tk-card' : ''), 'data-task-id': String(id), 'aria-current': state.selectedId === id ? 'true' : null,
    tabindex: id === cursorTaskId() ? '0' : '-1', 'aria-label': label.join(', ')
  });
  if (col !== undefined) { btn.setAttribute('data-col', String(col)); btn.setAttribute('data-row', String(rowIndex)); }
  var ico = el('span', { className: 'tk-row-ico', title: statusLabel(task.status) }, [shapeIcon(shape)]);
  var stepNode;
  if (step.kind === 'needs_reply') {
    stepNode = el('span', { className: 'tk-row-step' }, [el('span', { className: 'tk-row-badge' }, [shapeIcon('waiting'), el('span', { text: t('needReply') })])]);
  } else {
    stepNode = el('span', { className: 'tk-row-step', 'data-kind': stepText ? step.kind : 'muted', text: stepText || t('stepNone') });
  }
  var body = el('span', { className: 'tk-row-body' }, [
    el('span', { className: 'tk-row-title' }, [el('span', { className: 'tk-row-id', text: '#' + id }), document.createTextNode(title)]),
    stepNode
  ]);
  var meta = el('span', { className: 'tk-row-meta' });
  if (progress.total > 0) {
    meta.appendChild(el('span', { className: 'tk-prog' }, [buildRing(progress), el('span', { text: progress.completed + '/' + progress.total })]));
  }
  if (progress.cancelled > 0) meta.appendChild(el('span', { className: 'tk-prog', text: t('progressCancelled', { count: progress.cancelled }) }));
  if (deliveries) meta.appendChild(el('span', { className: 'tk-deliv' }, [icon('files'), el('span', { text: String(deliveries) })]));
  if (rel) meta.appendChild(el('span', { className: 'tk-time', text: rel }));
  btn.appendChild(ico);
  btn.appendChild(body);
  btn.appendChild(meta);
  btn.addEventListener('click', function () { select(id, { focus: true }); });
  return btn;
}

function buildChecklist(task) {
  var wrap = el('div', { className: 'tk-sub' });
  var todos = Array.isArray(task.todos) ? task.todos : [];
  var notice = Lib.todosNotice(task);
  var active = todos.filter(function (todo) { return todo && todo.status !== 'cancelled'; });
  var cancelled = todos.filter(function (todo) { return todo && todo.status === 'cancelled'; });
  function item(todo) {
    var status = typeof todo.status === 'string' ? todo.status : '';
    var li = el('li', { className: 'tk-todo', 'data-status': status || 'unknown' }, [
      el('span', { className: 'tk-todo-mark' }, [todoIcon(status)]),
      el('span', { text: typeof todo.content === 'string' ? todo.content : '' })
    ]);
    if (status === 'in_progress') li.appendChild(el('span', { className: 'tk-todo-tag', text: t('todoCurrent') }));
    else if (['completed', 'pending', 'cancelled'].indexOf(status) === -1) li.appendChild(el('span', { className: 'tk-todo-tag', text: t('todoUnknown') }));
    return li;
  }
  if (active.length) {
    var ul = el('ul', { className: 'tk-todos' });
    active.forEach(function (todo) { ul.appendChild(item(todo)); });
    wrap.appendChild(ul);
  }
  if (cancelled.length) {
    wrap.appendChild(el('div', { className: 'tk-sub-note', text: t('cancelledHeading', { count: cancelled.length }) }));
    var cul = el('ul', { className: 'tk-todos' });
    cancelled.forEach(function (todo) { cul.appendChild(item(todo)); });
    wrap.appendChild(cul);
  }
  if (notice) wrap.appendChild(el('p', { className: 'tk-sub-note', text: t('note_' + notice) }));
  return wrap;
}

function renderList() {
  var box = byId('list-scroll');
  var scroll = box.scrollTop;
  clear(box);
  state.sections.forEach(function (section) {
    box.appendChild(el('h3', { className: 'tk-sec', text: t('sec_' + section.key) + ' · ' + section.tasks.length }));
    var ul = el('ul', { className: 'tk-list', 'aria-label': t('sec_' + section.key) });
    section.tasks.forEach(function (task) {
      var li = el('li', { className: 'tk-item' });
      li.appendChild(buildRow(task, false));
      var expandable = hasChecklistInfo(task);
      var expanded = Boolean(state.expanded[task.id]) && expandable;
      if (expandable) {
        var label = t(expanded ? 'collapseChecklist' : 'expandChecklist');
        var toggle = el('button', { type: 'button', className: 'tk-expander', tabindex: '-1', 'aria-expanded': expanded ? 'true' : 'false', 'aria-label': label, title: label, 'data-task-id': String(task.id) }, [icon('chev')]);
        toggle.addEventListener('click', function () { toggleExpanded(task.id); });
        li.appendChild(toggle);
      }
      if (expanded) li.appendChild(buildChecklist(task));
      ul.appendChild(li);
    });
    box.appendChild(ul);
  });
  box.scrollTop = scroll;
}

function toggleExpanded(id, force) {
  var next = force === undefined ? !state.expanded[id] : force;
  if (Boolean(state.expanded[id]) === next) return;
  state.expanded[id] = next;
  render();
}

function renderBoard() {
  var board = byId('board');
  var left = board.scrollLeft;
  var tops = {};
  var bodies = board.querySelectorAll('[data-column]');
  for (var i = 0; i < bodies.length; i += 1) tops[bodies[i].getAttribute('data-column')] = bodies[i].scrollTop;
  clear(board);
  state.boardCols.forEach(function (column, colIndex) {
    var body = el('div', { className: 'tk-col-body', role: 'group', 'aria-label': bucketLabel(column.key), 'data-column': column.key });
    column.tasks.forEach(function (task, rowIndex) { body.appendChild(buildRow(task, true, colIndex, rowIndex)); });
    board.appendChild(el('section', { className: 'tk-col' }, [
      el('header', { className: 'tk-col-h' }, [shapeIcon(Lib.statusShape(column.key)), el('span', { text: bucketLabel(column.key) }), el('span', { className: 'tk-count', text: String(column.count) })]),
      body
    ]));
    if (tops[column.key]) body.scrollTop = tops[column.key];
  });
  board.scrollLeft = left;
}

/* --------------------------------------------------------------- inspector */

function inspSection(title, children) {
  return el('section', { className: 'tk-insp-sec' }, [el('h3', { className: 'tk-insp-sec-h', text: title })].concat(children));
}

function renderInspector() {
  var app = byId('app');
  var aside = byId('inspector');
  var body = byId('insp-body');
  var task = state.inspectorOpen ? taskById(state.selectedId) : null;
  app.setAttribute('data-inspector', task ? 'open' : 'closed');
  aside.hidden = !task;
  if (!task) { clear(body); aside.removeAttribute('data-enter'); return; }
  if (state.enterAnim) {
    state.enterAnim = false;
    aside.setAttribute('data-enter', 'true');
    window.setTimeout(function () { aside.removeAttribute('data-enter'); }, 220);
  }
  var scroll = body.scrollTop;
  clear(body);
  var bucket = Lib.statusBucket(task.status);
  var step = Lib.stepLine(task);
  var title = Lib.taskTitle(task) || ('#' + task.id);
  body.appendChild(el('h2', { id: 'insp-title', className: 'tk-insp-title', tabindex: '-1', text: title }));
  body.appendChild(el('span', { className: 'tk-insp-status' }, [shapeIcon(Lib.statusShape(task.status)), el('span', { text: statusLabel(task.status) })]));
  if (bucket === 'waiting_user') {
    body.appendChild(inspSection(t('secWaiting'), [el('p', { className: 'tk-insp-text', text: t('needReplyLong') })]));
  } else if (bucket === 'completed') {
    var summary = typeof task.summary === 'string' ? task.summary.trim() : '';
    body.appendChild(inspSection(t('secResult'), [el('p', { className: 'tk-insp-text', text: summary || t('noResult') })]));
  } else if (bucket === 'failed' || bucket === 'interrupted') {
    var reason = Lib.taskErrorLine(task);
    var failText = reason || (step.text ? stepDisplay(step) : '');
    body.appendChild(inspSection(t(bucket === 'failed' ? 'secFailure' : 'secInterrupted'), [el('p', { className: 'tk-insp-text', 'data-kind': 'error', text: failText || t('stepNone') })]));
  } else if (bucket !== 'other') {
    body.appendChild(inspSection(t('secStep'), [el('p', { className: 'tk-insp-text', text: stepDisplay(step) || t('stepNone') })]));
  }
  var progress = Lib.progressFor(task.todos);
  var heading = t('secChecklist');
  var ptext = progressText(progress);
  body.appendChild(inspSection(heading + (ptext ? ' · ' + ptext : ''), [buildChecklist(task)]));
  var text = typeof task.task === 'string' ? task.task : '';
  if (text) {
    var det = el('details', { className: 'tk-insp-sec tk-details' }, [el('summary', { text: t('fullTask') }), el('pre', { text: text })]); if (state.taskTextOpen) det.open = true; det.addEventListener('toggle', function () { state.taskTextOpen = det.open; }); body.appendChild(det);
  }
  var deliveries = Number(task.deliveryCount) > 0 ? Number(task.deliveryCount) : 0;
  var info = el('dl', { className: 'tk-kv' }, [
    el('dt', { text: t('worker') }), el('dd', { text: Lib.subAgentName(state.snapshot, task) }),
    el('dt', { text: t('role') }), el('dd', { text: Lib.className(state.snapshot, task.classId) }),
    el('dt', { text: t('deliveries') }), el('dd', { text: deliveries ? t('deliveryCount', { count: deliveries }) : t('noDelivery') }),
    el('dt', { text: t('created') }), el('dd', { text: absTime(task.createdAt) || '—' }),
    el('dt', { text: t('updated') }), el('dd', { text: absTime(task.updatedAt) || '—' }),
    el('dt', { text: t('taskId') }), el('dd', { text: '#' + task.id })
  ]);
  body.appendChild(inspSection(t('secInfo'), [info]));
  var actions = el('div', { className: 'tk-insp-actions' });
  actions.appendChild(el('button', { type: 'button', className: 'tk-btn tk-btn-primary', 'data-act': 'host', onClick: function () { openTask(task.id); } }, [icon('open'), el('span', { text: t('actionOpenHost') })]));
  var libBtn = el('button', { type: 'button', className: 'tk-btn', 'data-act': 'library', disabled: deliveries === 0, title: deliveries ? '' : t('noDelivery'), onClick: function () { openLibraryForTask(task.id); } }, [icon('files'), el('span', { text: t('actionDeliveries') })]);
  actions.appendChild(libBtn);
  if (state.lens !== 'map') {
    actions.appendChild(el('button', { type: 'button', className: 'tk-btn', 'data-act': 'map', onClick: function () { setLens('map'); } }, [icon('map'), el('span', { text: t('actionShowMap') })]));
  }
  body.appendChild(actions);
  body.scrollTop = scroll;
}

function focusInspector() {
  var title = byId('insp-title');
  if (title) title.focus();
}

function select(id, opts) {
  var o = opts || {};
  if (!taskById(id)) return;
  var wasOpen = state.inspectorOpen;
  state.selectedId = id;
  state.cursorId = id;
  if (o.open !== false) {
    state.inspectorOpen = true;
    if (isNarrow()) state.pane = 'inspector';
    if (!wasOpen) state.enterAnim = true;
  }
  render();
  if (o.focus && state.inspectorOpen) focusInspector();
}

function focusRow(id) {
  var node = document.querySelector('.tk-row[data-task-id="' + id + '"]');
  if (!node) return false;
  updateRoving(id);
  node.focus();
  if (state.inspectorOpen && !isNarrow() && id !== state.selectedId) followSelection(id);
  return true;
}

function updateRoving(id) {
  state.cursorId = id;
  var rows = document.querySelectorAll('.tk-row');
  for (var i = 0; i < rows.length; i += 1) {
    rows[i].setAttribute('tabindex', rows[i].getAttribute('data-task-id') === String(id) ? '0' : '-1');
  }
}

function closeInspector() {
  if (!state.inspectorOpen) return;
  state.inspectorOpen = false;
  if (isNarrow()) state.pane = 'list';
  render();
  if (state.selectedId !== null && focusRow(state.selectedId)) return;
  if (state.lens === 'map') byId('map-wrap').focus();
}

function setGroup(group) {
  state.group = group;
  state.groupTouched = true;
  if (isNarrow()) state.pane = 'list';
  render();
  announce(t('annShown', { count: state.tasks.length }));
}

function setLens(lens) {
  if (state.lens === lens) return;
  state.lens = lens;
  if (isNarrow() && state.pane === 'inspector') state.pane = 'list';
  render();
}

function addFilterChip(chip) {
  state.chips = Lib.addChip(state.chips, chip);
  render();
  announce(t('annShown', { count: state.tasks.length }));
}

function revealTask(id) {
  var task = taskById(id);
  if (!task) return;
  var visible = state.order.some(function (item) { return item.id === id; });
  if (!visible) {
    state.chips = [];
    state.q = '';
    byId('q').value = '';
    var target = 'all';
    for (var i = 0; i < GROUPS.length - 1; i += 1) {
      if (Lib.taskInGroup(task, GROUPS[i], Date.now())) { target = GROUPS[i]; break; }
    }
    state.group = target;
    state.groupTouched = true;
  }
  if (isNarrow()) state.pane = 'list';
  state.selectedId = id;
  state.cursorId = id;
  state.inspectorOpen = true;
  state.enterAnim = true;
  if (isNarrow()) state.pane = 'inspector';
  render();
  focusInspector();
}

/* ---------------------------------------------------------------- local map */

function mapCenterId() {
  if (state.selectedId !== null && taskById(state.selectedId)) return state.selectedId;
  return state.order.length ? state.order[0].id : null;
}

function mapViewport() {
  var wrap = byId('map-wrap');
  if (!wrap) return null;
  var width = wrap.clientWidth;
  var height = wrap.clientHeight;
  if (!(width > 0) || !(height > 0)) return null;
  return { width: width, height: height };
}

function applyMapView() {
  var viewport = mapViewport();
  if (!state.layout || !state.mapGroup || !viewport) return;
  state.view = Lib.clampView(state.view, { width: state.layout.width, height: state.layout.height }, viewport, 80);
  state.mapGroup.setAttribute('transform', 'translate(' + state.view.panX + ',' + state.view.panY + ') scale(' + state.view.zoom + ')');
  byId('map-zoom-label').textContent = Math.round(state.view.zoom * 100) + '%';
}

function fitMap() {
  var viewport = mapViewport();
  if (!state.layout || !state.layout.nodes.length || !viewport) return;
  state.view = Lib.fitView({ width: state.layout.width, height: state.layout.height }, viewport, 24);
  applyMapView();
}

function mapNodeText(node, maxChars) { return Lib.truncateText(node.text || '', maxChars); }

function renderMap() {
  var svg = clear(byId('map-svg'));
  svg.removeAttribute('aria-hidden');
  var centerId = mapCenterId();
  var layout = Lib.layoutFocusMap(state.snapshot, centerId);
  state.layout = layout;
  state.mapGroup = null;
  if (!layout.nodes.length) {
    showStateCard({ kind: 'empty', icon: 'map', title: t('mapEmptyTitle'), hint: t('mapEmptyHint') });
    byId('view-map').hidden = true;
    return;
  }
  var group = svgEl('g', { 'class': 'tk-map-viewport' });
  layout.edges.forEach(function (edge) {
    var mid = (edge.x1 + edge.x2) / 2;
    group.appendChild(svgEl('path', { 'class': 'tk-map-edge', d: 'M' + edge.x1 + ' ' + edge.y1 + ' C' + mid + ' ' + edge.y1 + ' ' + mid + ' ' + edge.y2 + ' ' + edge.x2 + ' ' + edge.y2 }));
  });
  layout.nodes.forEach(function (node) {
    var isTask = node.type === 'task';
    var attrs = { 'class': 'tk-map-node', 'data-type': node.type, 'data-center': node.isCenter ? 'true' : 'false', transform: 'translate(' + node.x + ',' + node.y + ')' };
    if (isTask) {
      attrs.tabindex = '0';
      attrs.role = 'button';
      attrs['data-task-id'] = String(node.taskId);
      attrs['aria-label'] = '#' + node.id + ' ' + node.text + ', ' + statusLabel(node.status) + (node.isCenter ? '' : '');
    }
    var g = svgEl('g', attrs);
    g.appendChild(svgEl('title', {}, [node.type === 'more' ? t('mapMore', { count: node.count }) : (node.text || '')]));
    g.appendChild(svgEl('rect', { 'class': 'tk-map-box', width: node.width, height: node.height, rx: 8, ry: 8 }));
    var textX = 9;
    if (isTask || node.type === 'todo') {
      var glyph = svgEl('svg', { x: 8, y: node.height / 2 - 7, width: 14, height: 14, viewBox: '0 0 24 24', 'class': 'tk-map-glyph' });
      var iconName;
      var shape;
      if (isTask) { shape = Lib.statusShape(node.status); iconName = 's_' + shape; }
      else if (node.status === 'completed') { shape = 'completed'; iconName = 's_completed'; }
      else if (node.status === 'in_progress') { shape = 'running'; iconName = 't_current'; }
      else if (node.status === 'pending') { shape = 'pending'; iconName = 's_pending'; }
      else if (node.status === 'cancelled') { shape = 'unknown'; iconName = 't_cancelled'; }
      else { shape = 'unknown'; iconName = 's_unknown'; }
      glyph.setAttribute('data-shape', shape);
      ICONS[iconName].forEach(function (d) { glyph.appendChild(svgEl('path', { d: d })); });
      g.appendChild(glyph);
      textX = 28;
    }
    var right = isTask && node.progressText ? node.progressText : '';
    var maxPx = node.width - textX - (right ? 44 : 10);
    var label = node.type === 'more' ? t('mapMore', { count: node.count }) : Lib.truncateToWidth(node.text || '', maxPx, 6.6, 12.5);
    g.appendChild(svgEl('text', { 'class': 'tk-map-label', x: textX, y: node.height / 2 + 1, 'dominant-baseline': 'middle' }, [label]));
    if (right) g.appendChild(svgEl('text', { 'class': 'tk-map-sub', x: node.width - 8, y: node.height / 2 + 1, 'text-anchor': 'end', 'dominant-baseline': 'middle' }, [right]));
    if (isTask) {
      var activate = function () {
        if (Date.now() < state.suppressClickUntil) return;
        if (node.isCenter) select(node.taskId, { focus: true });
        else select(node.taskId, { open: false });
      };
      g.addEventListener('click', function (event) { event.stopPropagation(); activate(); });
      g.addEventListener('keydown', function (event) {
        if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); event.stopPropagation(); activate(); }
      });
    }
    group.appendChild(g);
  });
  svg.appendChild(group);
  state.mapGroup = group;
  if (state.mapKey !== centerId) { state.mapKey = centerId; fitMap(); }
  else applyMapView();
}

function setMapView(view) {
  state.view = view;
  applyMapView();
}

function onMapKeydown(event) {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  var size = mapViewport();
  if (!size) return;
  var next = Lib.applyMapKey(state.view, event.key, { width: size.width, height: size.height, shift: event.shiftKey });
  if (!next) return;
  event.preventDefault();
  if (next.fit) fitMap(); else setMapView(next);
}

function onMapWheel(event) {
  if (state.lens !== 'map') return;
  event.preventDefault();
  var rect = byId('map-wrap').getBoundingClientRect();
  var factor = Math.exp(-event.deltaY * 0.0015);
  setMapView(Lib.zoomAbout(state.view, factor, event.clientX - rect.left, event.clientY - rect.top));
}

function onMapPointerDown(event) {
  if (event.pointerType === 'mouse' && event.button !== 0) return;
  if (event.target.closest && event.target.closest('.tk-map-tools')) return;
  state.mapDrag = { id: event.pointerId, x: event.clientX, y: event.clientY, panX: state.view.panX, panY: state.view.panY, moved: false };
}

function onMapPointerMove(event) {
  var drag = state.mapDrag;
  if (!drag || drag.id !== event.pointerId) return;
  var dx = event.clientX - drag.x;
  var dy = event.clientY - drag.y;
  if (!drag.moved && Math.abs(dx) + Math.abs(dy) > 4) {
    drag.moved = true;
    byId('map-wrap').setAttribute('data-dragging', 'true');
    try { byId('map-wrap').setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
  }
  if (!drag.moved) return;
  setMapView({ zoom: state.view.zoom, panX: drag.panX + dx, panY: drag.panY + dy });
}

function onMapPointerEnd(event) {
  var drag = state.mapDrag;
  if (!drag || drag.id !== event.pointerId) return;
  state.mapDrag = null;
  byId('map-wrap').removeAttribute('data-dragging');
  if (drag.moved) state.suppressClickUntil = Date.now() + 250;
}

function mapZoomButton(factor) {
  var size = mapViewport();
  if (!size) return;
  setMapView(Lib.zoomAbout(state.view, factor, size.width / 2, size.height / 2));
}

/* -------------------------------------------------------------- keyboard */

function onStageKeydown(event) {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  var row = event.target.closest ? event.target.closest('.tk-row') : null;
  if (!row) return;
  var id = Lib.taskIdFromString(row.getAttribute('data-task-id'));
  if (id === null) return;
  var key = event.key;
  if (key === 'Enter') { event.preventDefault(); select(id, { focus: true }); return; }
  if (key === ' ' || key === 'Spacebar') { event.preventDefault(); select(id, { focus: false }); return; }
  if (state.lens === 'board') {
    var counts = state.boardCols.map(function (column) { return column.tasks.length; });
    var pos = Lib.gridMove(counts, Number(row.getAttribute('data-col')), Number(row.getAttribute('data-row')), key);
    if (pos && ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].indexOf(key) !== -1) {
      event.preventDefault();
      var target = state.boardCols[pos.col].tasks[pos.row];
      if (target) focusRow(target.id);
    }
    return;
  }
  if (key === 'ArrowRight' || key === 'ArrowLeft') {
    var task = taskById(id);
    if (task && hasChecklistInfo(task)) { event.preventDefault(); toggleExpanded(id, key === 'ArrowRight'); }
    return;
  }
  if (['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].indexOf(key) !== -1) {
    event.preventDefault();
    var index = -1;
    for (var i = 0; i < state.order.length; i += 1) if (state.order[i].id === id) { index = i; break; }
    var page = Math.max(3, Math.floor(byId('list-scroll').clientHeight / 56));
    var next = Lib.moveIndex(index, state.order.length, key, page);
    if (next >= 0 && state.order[next]) focusRow(state.order[next].id);
  }
}

function onStageKeyup(event) {
  if ((event.key === ' ' || event.key === 'Spacebar') && event.target.closest && event.target.closest('.tk-row')) event.preventDefault();
}

function dialogOpen() { return byId('palette').open || byId('help').open; }

function closeMenu(focusButton) {
  state.menuOpen = false;
  byId('more-menu').hidden = true;
  byId('more-btn').setAttribute('aria-expanded', 'false');
  if (focusButton) byId('more-btn').focus();
}

function toggleMenu() {
  state.menuOpen = !state.menuOpen;
  byId('more-menu').hidden = !state.menuOpen;
  byId('more-btn').setAttribute('aria-expanded', state.menuOpen ? 'true' : 'false');
  if (state.menuOpen) { var first = byId('more-menu').querySelector('.tk-menu-item'); if (first) first.focus(); }
}

/* ---------------------------------------------- menu, palette, shortcut sheet */

function focusCurrentView() {
  if (state.lens === 'map') { byId('map-wrap').focus(); return; }
  var id = cursorTaskId();
  if (id !== null && focusRow(id)) return;
  byId('q').focus();
}

function restoreFocusTo(node) {
  if (node && node !== document.body && node.isConnected && typeof node.focus === 'function') node.focus();
  else focusCurrentView();
}

function showDialog(dlg) {
  if (typeof dlg.showModal === 'function') dlg.showModal();
  else dlg.setAttribute('open', '');
}

function hideDialog(dlg) {
  if (typeof dlg.close === 'function') dlg.close();
  else dlg.removeAttribute('open');
}

function stepGroup(delta) {
  var index = GROUPS.indexOf(state.group);
  var next = (index + delta + GROUPS.length) % GROUPS.length;
  setGroup(GROUPS[next]);
}

// Inspector follows the focused row without re-rendering the list.
function followSelection(id) {
  state.selectedId = id;
  var rows = document.querySelectorAll('.tk-row');
  for (var i = 0; i < rows.length; i += 1) {
    if (rows[i].getAttribute('data-task-id') === String(id)) rows[i].setAttribute('aria-current', 'true'); else rows[i].removeAttribute('aria-current');
  }
  renderInspector();
}

function refreshNow() { retryLoad(); }

function runMenuAction(name) {
  if (name === 'palette') openPalette('');
  else if (name === 'help') openHelp();
  else if (name === 'refresh') refreshNow();
}

function onMenuKeydown(event) {
  var items = Array.prototype.slice.call(byId('more-menu').querySelectorAll('.tk-menu-item'));
  var index = items.indexOf(document.activeElement);
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Home' || event.key === 'End') {
    event.preventDefault();
    var next = Lib.moveIndex(index, items.length, event.key);
    if (next >= 0) items[next].focus();
  } else if (event.key === 'Tab') {
    closeMenu(false);
  }
}

function chipLabelFull(chip) { return t('fk_' + chip.key) + ': ' + chipText(chip); }

var STATUS_SUGGEST = ['waiting_user', 'running', 'retrying', 'interrupted', 'failed', 'completed', 'pending', 'active', 'ended'];
var HAS_SUGGEST = ['deliveries', 'todos', 'error'];

function paletteItems(query) {
  var q = String(query || '').trim();
  var parsed = Lib.parseFilterInput(q);
  var snap = state.snapshot;
  var pinned = [];
  var actions = [];
  var filters = [];
  var tasks = [];
  if (parsed.chips.length) {
    pinned.push({
      label: t('palApply', { text: parsed.chips.map(chipLabelFull).join(' ') }),
      keywords: q,
      icon: 'search',
      run: function () {
        parsed.chips.forEach(function (chip) { state.chips = Lib.addChip(state.chips, chip); });
        state.q = parsed.text;
        byId('q').value = parsed.text;
        render();
        announce(t('annShown', { count: state.tasks.length }));
      }
    });
  }
  [['list', 'lensList', 'list'], ['board', 'lensBoard', 'board'], ['map', 'lensMap', 'map']].forEach(function (entry) {
    actions.push({ label: t('palLens', { name: t(entry[1]) }), keywords: 'lens view ' + entry[0], icon: entry[2], run: function () { setLens(entry[0]); } });
  });
  GROUPS.forEach(function (group) {
    actions.push({ label: t('palGoto', { name: t('g_' + group) }), keywords: 'group ' + group, hint: state.counts ? String(state.counts[group]) : '', icon: 'inbox', run: function () { setGroup(group); } });
  });
  actions.push({ label: t('palRefresh'), keywords: 'refresh reload', icon: 'refresh', run: refreshNow });
  actions.push({ label: t('palHelp'), keywords: 'help keyboard shortcuts', icon: 'keyboard', run: function () { openHelp(); } });
  if (state.chips.length || state.q.trim()) {
    actions.push({ label: t('palClear'), keywords: 'clear filters', icon: 'close', run: clearFilters });
  }
  if (state.inspectorOpen) {
    actions.push({ label: t('closeInspector'), keywords: 'close inspector', icon: 'close', run: closeInspector });
  }
  STATUS_SUGGEST.forEach(function (value) {
    filters.push({ label: t('palFilter', { name: t('fk_status') + ' = ' + bucketLabel(value) }), keywords: 'status:' + value, icon: 'search', run: function () { addFilterChip({ key: 'status', value: value }); } });
  });
  HAS_SUGGEST.forEach(function (value) {
    filters.push({ label: t('palFilter', { name: t('fk_has') + ' ' + t('has_' + value) }), keywords: 'has:' + value, icon: 'search', run: function () { addFilterChip({ key: 'has', value: value }); } });
  });
  if (snap) {
    Lib.workerOptions(snap).slice(0, 8).forEach(function (worker) {
      filters.push({ label: t('palFilterWorker', { name: worker.name }), keywords: 'worker:' + worker.name, hint: String(worker.count), icon: 'search', run: function () { addFilterChip({ key: 'worker', value: worker.name }); } });
    });
    Lib.sortTasksByUpdated(snap.tasks).slice(0, 300).forEach(function (task) {
      tasks.push({
        label: '#' + task.id + ' ' + (Lib.taskTitle(task) || ''),
        keywords: Lib.subAgentName(snap, task) + ' ' + statusLabel(task.status),
        hint: statusLabel(task.status),
        icon: 's_' + Lib.statusShape(task.status),
        run: function () { revealTask(task.id); }
      });
    });
  }
  if (!q) return pinned.concat(actions, tasks.slice(0, 5));
  return pinned.concat(Lib.rankItems(actions.concat(filters, tasks), q, 40));
}

function renderPalette() {
  var input = byId('palette-input');
  var list = clear(byId('palette-list'));
  if (!pal.items.length) {
    list.appendChild(el('li', { className: 'tk-pal-item', role: 'presentation', text: t('palNoResults') }));
    input.setAttribute('aria-activedescendant', '');
    return;
  }
  pal.items.forEach(function (item, index) {
    var li = el('li', { className: 'tk-pal-item', role: 'option', id: 'pal-' + index, 'aria-selected': index === pal.active ? 'true' : 'false' }, [
      icon(item.icon),
      el('span', { className: 'tk-pal-label', text: item.label }),
      item.hint ? el('span', { className: 'tk-pal-hint', text: item.hint }) : null
    ]);
    li.addEventListener('click', function () { runPaletteItem(index); });
    list.appendChild(li);
  });
  input.setAttribute('aria-activedescendant', 'pal-' + pal.active);
  var node = list.children[pal.active];
  if (node && node.scrollIntoView) node.scrollIntoView({ block: 'nearest' });
}

function buildPalette() {
  pal.items = paletteItems(byId('palette-input').value);
  pal.active = 0;
  renderPalette();
}

function openPalette(prefill) {
  var dlg = byId('palette');
  if (dlg.open) return;
  closeMenu(false);
  pal.opener = document.activeElement;
  byId('palette-input').value = prefill || '';
  showDialog(dlg);
  buildPalette();
  byId('palette-input').focus();
}

function closePalette() { hideDialog(byId('palette')); }

function runPaletteItem(index) {
  var item = pal.items[index];
  if (!item) return;
  pal.skipRestore = true;
  closePalette();
  item.run();
  var active = document.activeElement;
  if (!active || active === document.body) focusCurrentView();
}

function helpSections() {
  var mod = /Mac/i.test(navigator.platform || '') ? 'Cmd' : 'Ctrl';
  return [
    [t('hNav'), [[['↑', '↓'], t('helpMove')], [['Home', 'End'], t('helpHomeEnd')], [['Enter'], t('helpOpen')], [['Space'], t('helpPreview')], [['→', '←'], t('helpExpand')], [['Esc'], t('helpEsc')]]],
    [t('hSearch'), [[['/'], t('helpSearch')], [[mod, 'K'], t('helpPalette')], [[], t('helpSyntax')]]],
    [t('hView'), [[['1', '2', '3'], t('helpLens')], [['[', ']'], t('helpGroup')]]],
    [t('hMap'), [[['↑', '↓', '←', '→'], t('helpPan')], [['+', '−'], t('helpZoom')], [['0'], t('helpFit')]]],
    [t('hOther'), [[['R'], t('helpRefresh')], [['?'], t('helpHelp')]]]
  ];
}

function buildHelp() {
  var body = clear(byId('help-body'));
  helpSections().forEach(function (section) {
    body.appendChild(el('div', { className: 'tk-help-h', text: section[0] }));
    section[1].forEach(function (row) {
      var keys = el('span', { className: 'tk-help-keys' });
      row[0].forEach(function (key) { keys.appendChild(el('kbd', { className: 'tk-kbd', text: key })); });
      body.appendChild(el('div', { className: 'tk-help-row' }, [el('span', { text: row[1] }), keys]));
    });
  });
}

function openHelp() {
  var dlg = byId('help');
  if (dlg.open) return;
  closeMenu(false);
  helpOpener = document.activeElement;
  buildHelp();
  showDialog(dlg);
  byId('help-close').focus();
}

/* ------------------------------------------------------- keyboard and boot */

var searchTimer = null;

function isTyping(target) {
  var tag = target && target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || Boolean(target && target.isContentEditable);
}

function onGlobalKeydown(event) {
  var key = event.key;
  var mod = event.ctrlKey || event.metaKey;
  if (mod && !event.altKey && (key === 'k' || key === 'K')) {
    event.preventDefault();
    if (byId('palette').open) closePalette(); else openPalette('');
    return;
  }
  if (dialogOpen()) return;
  if (key === 'Escape') {
    if (state.menuOpen) { event.preventDefault(); closeMenu(true); return; }
    if (event.target && event.target.id === 'q') return;
    if (state.inspectorOpen) { event.preventDefault(); closeInspector(); return; }
    if (isNarrow() && state.pane === 'groups') {
      event.preventDefault();
      state.pane = 'list';
      render();
      focusCurrentView();
    }
    return;
  }
  if (mod || event.altKey || isTyping(event.target) || state.menuOpen) return;
  var lenses = { '1': 'list', '2': 'board', '3': 'map' };
  if (key === '/') { event.preventDefault(); byId('q').focus(); byId('q').select(); return; }
  if (key === '?') { event.preventDefault(); openHelp(); return; }
  if (key === 'r' || key === 'R') { event.preventDefault(); refreshNow(); return; }
  if (lenses[key]) { event.preventDefault(); setLens(lenses[key]); focusCurrentView(); return; }
  if (key === '[') { event.preventDefault(); stepGroup(-1); return; }
  if (key === ']') { event.preventDefault(); stepGroup(1); }
}

function onSearchInput() {
  if (searchTimer !== null) window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(function () {
    searchTimer = null;
    state.q = byId('q').value || '';
    render();
  }, 90);
}

function onSearchKeydown(event) {
  var input = byId('q');
  if (event.key === 'Enter') {
    event.preventDefault();
    var parsed = Lib.parseFilterInput(input.value);
    if (parsed.chips.length) {
      parsed.chips.forEach(function (chip) { state.chips = Lib.addChip(state.chips, chip); });
      input.value = parsed.text;
      state.q = parsed.text;
      render();
      announce(t('annShown', { count: state.tasks.length }));
    } else {
      state.q = input.value || '';
      render();
      focusCurrentView();
    }
  } else if (event.key === 'ArrowDown') {
    event.preventDefault();
    focusCurrentView();
  } else if (event.key === 'Escape') {
    event.preventDefault();
    if (input.value) { input.value = ''; state.q = ''; render(); } else { focusCurrentView(); }
  }
}

function onLensKeydown(event) {
  var order = ['list', 'board', 'map'];
  var index = order.indexOf(state.lens);
  var next = -1;
  if (event.key === 'ArrowRight') next = (index + 1) % 3;
  else if (event.key === 'ArrowLeft') next = (index + 2) % 3;
  else if (event.key === 'Home') next = 0;
  else if (event.key === 'End') next = 2;
  if (next < 0) return;
  event.preventDefault();
  setLens(order[next]);
  byId('lens-' + order[next]).focus();
}

function onGroupsKeydown(event) {
  var items = Array.prototype.slice.call(byId('groups').querySelectorAll('.tk-group'));
  var index = items.indexOf(document.activeElement);
  if (index < 0) return;
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Home' || event.key === 'End') {
    event.preventDefault();
    var next = Lib.moveIndex(index, items.length, event.key);
    if (next >= 0) items[next].focus();
  } else if (event.key === 'ArrowRight') {
    event.preventDefault();
    focusCurrentView();
  }
}

function onGroupsButton() {
  state.pane = 'groups';
  render();
  var current = document.querySelector('.tk-group[aria-current=true]');
  if (current) current.focus();
}

function onBack() {
  if (state.pane === 'inspector') closeInspector();
  else if (state.pane === 'groups') { state.pane = 'list'; render(); focusCurrentView(); }
}

function onNarrowChange() {
  if (!isNarrow()) {
    if (state.pane !== 'list') state.pane = 'list';
  } else if (state.inspectorOpen) {
    state.pane = 'inspector';
  }
  render();
}

function onStageFocusIn(event) {
  var row = event.target.closest ? event.target.closest('.tk-row') : null;
  if (!row) return;
  var id = Lib.taskIdFromString(row.getAttribute('data-task-id'));
  if (id === null) return;
  updateRoving(id);
  if (state.inspectorOpen && id !== state.selectedId && !isNarrow()) followSelection(id);
}

// Host focus intents (worker asked to show a task) also reveal it in the inbox.
function onHostFocus(taskId) {
  if (taskById(taskId)) { revealTask(taskId); return; }
  var tries = 0;
  (function retry() {
    if (state.unloaded || tries >= 4) return;
    tries += 1;
    if (state.refresher) state.refresher.kick();
    window.setTimeout(function () {
      if (taskById(taskId)) revealTask(taskId); else retry();
    }, 700);
  })();
}

function relocalize() {
  render();
  if (byId('help').open) buildHelp();
  if (byId('palette').open) buildPalette();
}

function startTheme() {
  if (!Theme) return;
  Theme.onChange(function (view) {
    if (view.locale === lang) return;
    lang = view.locale;
    relocalize();
  });
  Theme.start();
}

function cleanup() {
  if (state.unloaded) return;
  state.unloaded = true;
  if (state.refresher) state.refresher.dispose();
  state.controllers.forEach(function (controller) {
    try { controller.abort(); } catch (error) { /* ignore */ }
  });
  state.controllers = [];
  state.sseController = null;
  state.focusController = null;
  stopCalibration();
  ['sseTimer', 'focusTimer', 'staleTimer'].forEach(function (name) {
    if (state[name] !== null) { window.clearTimeout(state[name]); state[name] = null; }
  });
  if (state.tickTimer !== null) { window.clearInterval(state.tickTimer); state.tickTimer = null; }
  if (searchTimer !== null) { window.clearTimeout(searchTimer); searchTimer = null; }
  if (state.messageHandler) window.removeEventListener('message', state.messageHandler);
  if (state.nativeChannel) { state.nativeChannel.dispose(); state.nativeChannel = null; }
  if (state.parentHandshake) { state.parentHandshake.reset(); state.parentHandshake = null; }
  state.mapDrag = null;
}

function init() {
  startTheme();
  fillIcons(document);
  state.taskTextOpen = false;
  applyLabels();
  state.focus = Lib.createFocusCoordinator({
    messageType: 'xgrass.openTaskPreview',
    send: function (message) {
      postToParent(message);
      if (message.focusSeq !== undefined) onHostFocus(message.taskId);
    }
  });
  state.messageHandler = onWindowMessage;
  window.addEventListener('message', onWindowMessage);

  var nativeBridge = window.parent === window &&
    window.xgrassTasksNative &&
    typeof window.xgrassTasksNative.postMessage === 'function'
    ? window.xgrassTasksNative
    : null;
  if (nativeBridge) {
    state.nativeChannel = Lib.createNativeBridgeChannel({
      bridge: nativeBridge,
      postMessage: function (message) { nativeBridge.postMessage(JSON.stringify(message)); }
    });
    state.nativeChannel.install(function (active) { handleActivation(active); });
  } else if (window.parent && window.parent !== window) {
    state.parentHandshake = Lib.createParentHandshake({
      send: function (message, targetOrigin) {
        if (!window.parent || window.parent === window) return;
        try { window.parent.postMessage(message, targetOrigin); } catch (error) { /* ignore */ }
      }
    });
  }

  startBoardTransport();

  ['list', 'board', 'map'].forEach(function (lens) {
    byId('lens-' + lens).addEventListener('click', function () { setLens(lens); });
  });
  byId('lens').addEventListener('keydown', onLensKeydown);
  byId('q').addEventListener('input', onSearchInput);
  byId('q').addEventListener('keydown', onSearchKeydown);
  byId('add-filter').addEventListener('click', function () { openPalette(t('filterPrefix')); });
  byId('clear-filters').addEventListener('click', clearFilters);
  byId('groups').addEventListener('keydown', onGroupsKeydown);
  byId('groups-btn').addEventListener('click', onGroupsButton);
  byId('back-btn').addEventListener('click', onBack);
  byId('insp-close').addEventListener('click', closeInspector);
  byId('more-btn').addEventListener('click', function (event) { event.stopPropagation(); toggleMenu(); });
  byId('more-menu').addEventListener('keydown', onMenuKeydown);
  byId('more-menu').addEventListener('click', function (event) {
    var item = event.target.closest ? event.target.closest('.tk-menu-item') : null;
    if (!item) return;
    var name = item.getAttribute('data-action');
    closeMenu(true);
    runMenuAction(name);
  });
  document.addEventListener('click', function (event) {
    if (state.menuOpen && !byId('more-menu').contains(event.target) && event.target !== byId('more-btn')) closeMenu(false);
  });
  document.addEventListener('keydown', onGlobalKeydown);

  var stage = byId('stage');
  stage.addEventListener('keydown', onStageKeydown);
  stage.addEventListener('keyup', onStageKeyup);
  stage.addEventListener('focusin', onStageFocusIn);

  var wrap = byId('map-wrap');
  wrap.addEventListener('keydown', onMapKeydown);
  wrap.addEventListener('wheel', onMapWheel, { passive: false });
  wrap.addEventListener('pointerdown', onMapPointerDown);
  wrap.addEventListener('pointermove', onMapPointerMove);
  wrap.addEventListener('pointerup', onMapPointerEnd);
  wrap.addEventListener('pointercancel', onMapPointerEnd);
  byId('map-zoom-in').addEventListener('click', function () { mapZoomButton(1.2); });
  byId('map-zoom-out').addEventListener('click', function () { mapZoomButton(1 / 1.2); });
  byId('map-fit').addEventListener('click', fitMap);
  window.addEventListener('resize', function () { if (state.lens === 'map') applyMapView(); });

  var palette = byId('palette');
  var paletteInput = byId('palette-input');
  paletteInput.addEventListener('input', buildPalette);
  paletteInput.addEventListener('keydown', function (event) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      var next = Lib.moveIndex(pal.active, pal.items.length, event.key);
      pal.active = next < 0 ? 0 : next;
      renderPalette();
    } else if (event.key === 'Enter') {
      event.preventDefault();
      runPaletteItem(pal.active);
    }
  });
  palette.addEventListener('close', function () {
    if (pal.skipRestore) { pal.skipRestore = false; return; }
    restoreFocusTo(pal.opener);
  });
  palette.addEventListener('click', function (event) { if (event.target === palette) closePalette(); });
  var help = byId('help');
  help.addEventListener('close', function () { restoreFocusTo(helpOpener); });
  help.addEventListener('click', function (event) { if (event.target === help) hideDialog(help); });
  byId('help-close').addEventListener('click', function () { hideDialog(help); });

  if (typeof mqNarrow.addEventListener === 'function') mqNarrow.addEventListener('change', onNarrowChange);
  else if (typeof mqNarrow.addListener === 'function') mqNarrow.addListener(onNarrowChange);

  state.tickTimer = window.setInterval(function () {
    if (state.unloaded || dialogOpen() || state.menuOpen) return;
    if (document.activeElement && document.activeElement.id === 'q') return;
    render();
  }, 60000);

  window.addEventListener('beforeunload', cleanup);
  window.addEventListener('pagehide', cleanup);
}

/**
 * Restore the last snapshot (if any) and kick `/board` before the rest of
 * the chrome finishes wiring, so first paint is not waiting on listeners.
 */
function startBoardTransport() {
  state.refresher = Lib.createBoardRefresher({
    load: loadBoard,
    delayMs: 300,
    maxDelayMs: 1200,
    onError: function () { /* loadBoard reports its own errors */ }
  });

  if (!access) {
    state.authInvalid = true;
    state.loading = false;
    state.authMessage = t('authMissing');
    render();
    return;
  }

  var cached = boardCache.read();
  if (cached) {
    state.snapshot = cached;
    state.hasLoaded = true;
    state.loading = false;
    if (!state.groupTouched) {
      state.group = Lib.defaultGroup(Lib.groupCounts(state.snapshot, { now: Date.now() }));
    }
  } else {
    state.loading = true;
  }
  render();
  state.refresher.kick();
  connectSse();
  scheduleFocus(0);
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', init);
} else {
  init();
}
})();
