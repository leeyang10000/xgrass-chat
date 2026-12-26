(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.TasksLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var BASE_COLUMNS = [
    "pending",
    "running",
    "retrying",
    "waiting_user",
    "interrupted",
    "completed",
    "failed",
  ];

  function parseAccessHash(hash, key) {
    var raw = String(hash || "").replace(/^#/, "");
    if (!raw) return "";
    var parts = raw.split("&");
    for (var i = 0; i < parts.length; i += 1) {
      var part = parts[i];
      var eq = part.indexOf("=");
      var name = eq === -1 ? part : part.slice(0, eq);
      var value = eq === -1 ? "" : part.slice(eq + 1);
      try {
        name = decodeURIComponent(name);
        value = decodeURIComponent(value);
      } catch (error) {
        /* keep raw */
      }
      if (name === key) return value;
    }
    return "";
  }

  function buildQuery(params) {
    var pairs = [];
    Object.keys(params || {}).forEach(function (key) {
      var value = params[key];
      if (value === undefined || value === null || value === "") return;
      pairs.push(encodeURIComponent(key) + "=" + encodeURIComponent(String(value)));
    });
    return pairs.length ? "?" + pairs.join("&") : "";
  }

  function errorMessage(error) {
    if (!error) return "Unknown error";
    if (typeof error === "string") return error;
    if (error.code && error.message) return error.code + ": " + error.message;
    return error.message || String(error);
  }

  var STATUS_BUCKETS = {
    pending: "pending",
    running: "running",
    working: "running",
    retrying: "retrying",
    waiting_user: "waiting_user",
    interrupted: "interrupted",
    completed: "completed",
    failed: "failed",
  };

  function statusBucket(status) {
    var key = String(status || "").trim();
    return STATUS_BUCKETS[key] || "other";
  }

  function taskIdNumber(value) {
    if (typeof value !== "number" || !Number.isFinite(value)) return null;
    if (!Number.isSafeInteger(value) || value <= 0) return null;
    return value;
  }

  function taskIdFromString(value) {
    if (typeof value !== "string" || !/^[1-9][0-9]*$/.test(value)) return null;
    var number = Number(value);
    if (!Number.isSafeInteger(number) || number <= 0) return null;
    if (String(number) !== value) return null;
    return number;
  }

  function normalizeArray(value) {
    return Array.isArray(value) ? value : [];
  }

  function normalizeSnapshot(raw) {
    var data = raw && typeof raw === "object" && !Array.isArray(raw) ? raw : {};
    return {
      classes: normalizeArray(data.classes).filter(function (item) {
        return item && typeof item === "object" && !Array.isArray(item);
      }),
      subAgents: normalizeArray(data.subAgents).filter(function (item) {
        return item && typeof item === "object" && !Array.isArray(item);
      }),
      tasks: normalizeArray(data.tasks).filter(function (item) {
        return item && typeof item === "object" && !Array.isArray(item);
      }),
    };
  }

  function taskText(task) {
    return task && typeof task.task === "string" ? task.task : "";
  }

  function subAgentName(snapshot, task) {
    var subAgents = snapshot && Array.isArray(snapshot.subAgents) ? snapshot.subAgents : [];
    for (var i = 0; i < subAgents.length; i += 1) {
      if (subAgents[i] && subAgents[i].id === task.subAgentId) {
        return typeof subAgents[i].name === "string" ? subAgents[i].name : "";
      }
    }
    return "sub-agent " + String(task.subAgentId);
  }

  function className(snapshot, classId) {
    var classes = snapshot && Array.isArray(snapshot.classes) ? snapshot.classes : [];
    for (var i = 0; i < classes.length; i += 1) {
      if (classes[i] && classes[i].id === classId) {
        return typeof classes[i].name === "string" ? classes[i].name : "";
      }
    }
    return "class " + String(classId);
  }

  function normalizeFilterOptions(query, options) {
    if (query && typeof query === "object" && !Array.isArray(query)) return query;
    var opts = options && typeof options === "object" ? options : {};
    return {
      query: query == null ? "" : query,
      status: opts.status,
      executor: opts.executor,
      hasDeliveries: opts.hasDeliveries,
    };
  }

  function taskTitle(task) {
    if (!task) return "";
    var explicit = typeof task.title === "string" ? task.title.trim() : "";
    if (explicit) return explicit;
    var text = taskText(task);
    var lines = text.split(/\r?\n/).map(function (line) { return line.trim(); }).filter(Boolean);
    var first = lines.length ? lines[0] : "";
    return truncateText(first, 80);
  }

  function filterSnapshot(snapshot, query, options) {
    var source = normalizeSnapshot(snapshot);
    var opts = normalizeFilterOptions(query, options);
    var needle = String(opts.query == null ? "" : opts.query).trim().toLowerCase();
    var statusFilter = typeof opts.status === "string" ? opts.status.trim() : "";
    var executorFilter = typeof opts.executor === "string" ? opts.executor.trim() : "";
    if (!needle && !statusFilter && !executorFilter && !opts.hasDeliveries) {
      return {
        classes: source.classes.slice(),
        subAgents: source.subAgents.slice(),
        tasks: sortTasksByUpdated(source.tasks),
      };
    }
    var subNames = {};
    source.subAgents.forEach(function (sub) {
      subNames[String(sub.id)] = typeof sub.name === "string" ? sub.name : "";
    });
    var tasks = source.tasks.filter(function (task) {
      var bucket = statusBucket(task.status);
      if (statusFilter) {
        if (statusFilter === "active") {
          if (bucket !== "running" && bucket !== "retrying") return false;
        } else if (statusFilter === "ended") {
          if (bucket !== "completed" && bucket !== "failed" && bucket !== "interrupted") return false;
        } else if (statusFilter !== bucket && String(task.status || "").trim() !== statusFilter) {
          return false;
        }
      }
      var subName = subAgentName(source, task);
      if (executorFilter && String(task.subAgentId) !== executorFilter && subName !== executorFilter) {
        return false;
      }
      if (opts.hasDeliveries && !(Number(task.deliveryCount) > 0)) return false;
      if (!needle) return true;
      var todos = Array.isArray(task.todos) ? task.todos : [];
      var todoText = todos.map(function (todo) {
        return todo && typeof todo.content === "string" ? todo.content : "";
      }).join("\n");
      var haystack = [
        "#" + String(task.id),
        String(task.id),
        taskText(task),
        typeof task.title === "string" ? task.title : "",
        typeof task.summary === "string" ? task.summary : "",
        typeof task.error === "string" ? task.error : "",
        subName,
        className(source, task.classId),
        todoText,
      ].join("\n").toLowerCase();
      return haystack.indexOf(needle) !== -1;
    });
    return {
      classes: source.classes.slice(),
      subAgents: source.subAgents.slice(),
      tasks: sortTasksByUpdated(tasks),
    };
  }

  function sortTasksByUpdated(tasks) {
    return (Array.isArray(tasks) ? tasks : []).slice().sort(function (left, right) {
      var a = String(left && left.updatedAt ? left.updatedAt : "");
      var b = String(right && right.updatedAt ? right.updatedAt : "");
      if (a !== b) return a < b ? 1 : -1;
      var ai = typeof left.id === "number" ? left.id : 0;
      var bi = typeof right.id === "number" ? right.id : 0;
      return bi - ai;
    });
  }

  function statusCounts(tasks) {
    var counts = { all: 0, pending: 0, running: 0, retrying: 0, waiting_user: 0, interrupted: 0, completed: 0, failed: 0, other: 0, active: 0, ended: 0 };
    (Array.isArray(tasks) ? tasks : []).forEach(function (task) {
      if (!task || typeof task !== "object") return;
      counts.all += 1;
      var bucket = statusBucket(task.status);
      counts[bucket] = (counts[bucket] || 0) + 1;
      if (bucket === "running" || bucket === "retrying") counts.active += 1;
      if (bucket === "completed" || bucket === "failed" || bucket === "interrupted") counts.ended += 1;
    });
    return counts;
  }

  function taskSummaryLine(task) {
    if (!task || typeof task !== "object") return "";
    var summary = typeof task.summary === "string" ? task.summary.trim() : "";
    if (summary) return truncateText(summary, 160);
    var title = typeof task.title === "string" ? task.title.trim() : "";
    if (title) return truncateText(title, 160);
    return "";
  }

  function taskErrorLine(task) {
    if (!task || typeof task !== "object") return "";
    var error = typeof task.error === "string" ? task.error.trim() : "";
    if (error) return truncateText(error, 160);
    return "";
  }

  function currentTodo(todos) {
    var list = Array.isArray(todos) ? todos : [];
    for (var i = 0; i < list.length; i += 1) {
      var item = list[i];
      if (item && item.status === "in_progress") return { item: item, index: i, next: false };
    }
    return nextTodo(todos);
  }

  function nextTodo(todos) {
    var list = Array.isArray(todos) ? todos : [];
    for (var i = 0; i < list.length; i += 1) {
      var item = list[i];
      if (item && item.status === "pending") return { item: item, index: i, next: true };
    }
    for (var j = 0; j < list.length; j += 1) {
      var candidate = list[j];
      if (candidate && candidate.status !== "completed" && candidate.status !== "cancelled") {
        return { item: candidate, index: j, next: true };
      }
    }
    return null;
  }

  function visibleTodos(todos, expanded, limit) {
    var list = Array.isArray(todos) ? todos : [];
    if (expanded) return list.slice();
    var max = limit > 0 ? limit : 3;
    if (list.length <= max) return list.slice();
    var current = currentTodo(list);
    if (!current || current.index < max) return list.slice(0, max);
    var indexes = [];
    for (var i = 0; i < list.length && indexes.length < max - 1; i += 1) {
      if (i !== current.index) indexes.push(i);
    }
    indexes.push(current.index);
    indexes.sort(function (left, right) { return left - right; });
    return indexes.map(function (index) { return list[index]; });
  }

  function sortTasksDesc(tasks) {
    return tasks.slice().sort(function (left, right) {
      var a = typeof left.id === "number" ? left.id : 0;
      var b = typeof right.id === "number" ? right.id : 0;
      return b - a;
    });
  }

  function buildBoardColumns(tasks) {
    var groups = {};
    BASE_COLUMNS.forEach(function (key) {
      groups[key] = [];
    });
    var hasOther = false;
    (Array.isArray(tasks) ? tasks : []).forEach(function (task) {
      if (!task || typeof task !== "object") return;
      var bucket = statusBucket(task.status);
      if (bucket === "other") {
        hasOther = true;
        if (!groups.other) groups.other = [];
      }
      groups[bucket].push(task);
    });
    var keys = BASE_COLUMNS.slice();
    if (hasOther) keys.push("other");
    return keys.map(function (key) {
      var items = sortTasksDesc(groups[key] || []);
      return { key: key, count: items.length, tasks: items };
    });
  }

  function progressFor(todos) {
    var list = Array.isArray(todos) ? todos : [];
    var completed = 0;
    var pending = 0;
    var inProgress = 0;
    var cancelled = 0;
    var unknown = 0;
    for (var i = 0; i < list.length; i += 1) {
      var item = list[i];
      var status = item && typeof item.status === "string" ? item.status : "";
      if (status === "completed") completed += 1;
      else if (status === "pending") pending += 1;
      else if (status === "in_progress") inProgress += 1;
      else if (status === "cancelled") cancelled += 1;
      else unknown += 1;
    }
    var total = pending + inProgress + completed;
    return {
      completed: completed,
      total: total,
      pending: pending,
      inProgress: inProgress,
      cancelled: cancelled,
      unknown: unknown,
      allCancelled: list.length > 0 && cancelled === list.length,
    };
  }

  function truncateText(value, maxChars) {
    var text = String(value == null ? "" : value);
    var limit = maxChars > 0 ? maxChars : 40;
    var chars = Array.from(text);
    if (chars.length <= limit) return text;
    return chars.slice(0, Math.max(1, limit - 1)).join("") + "…";
  }

  // ---------------------------------------------------------------- SSE parser

  function createSseParser(onEvent) {
    var buffer = "";
    var eventName = "";
    var dataLines = [];

    function dispatch() {
      if (eventName || dataLines.length > 0) {
        onEvent({
          event: eventName || "message",
          data: dataLines.join("\n"),
        });
      }
      eventName = "";
      dataLines = [];
    }

    function processLine(line) {
      if (line === "") {
        dispatch();
        return;
      }
      if (line.charAt(0) === ":") return;
      var colon = line.indexOf(":");
      var field = colon === -1 ? line : line.slice(0, colon);
      var value = colon === -1 ? "" : line.slice(colon + 1);
      if (value.charAt(0) === " ") value = value.slice(1);
      if (field === "event") eventName = value;
      else if (field === "data") dataLines.push(value);
    }

    function drain(final) {
      var index = 0;
      while (index < buffer.length) {
        var cr = buffer.indexOf("\r", index);
        var lf = buffer.indexOf("\n", index);
        var end = -1;
        var skip = 0;
        if (cr !== -1 && (lf === -1 || cr < lf)) {
          if (cr === buffer.length - 1 && !final) break;
          end = cr;
          skip = buffer.charAt(cr + 1) === "\n" ? 2 : 1;
        } else if (lf !== -1) {
          end = lf;
          skip = 1;
        } else {
          break;
        }
        processLine(buffer.slice(index, end));
        index = end + skip;
      }
      buffer = buffer.slice(index);
      if (final) {
        if (buffer.length > 0) {
          processLine(buffer);
          buffer = "";
        }
        processLine("");
      }
    }

    return {
      push: function (chunk) {
        buffer += String(chunk == null ? "" : chunk);
        drain(false);
      },
      flush: function () {
        drain(true);
      },
    };
  }

  // ------------------------------------------------------- request coalescing

  function createBoardRefresher(options) {
    var opts = options || {};
    var delay = opts.delayMs == null ? 300 : opts.delayMs;
    var maxDelay = opts.maxDelayMs == null ? 1200 : opts.maxDelayMs;
    var load = opts.load;
    var onError = opts.onError || function () {};
    var setT = opts.setTimeout || function (fn, ms) { return setTimeout(fn, ms); };
    var clearT = opts.clearTimeout || function (id) { clearTimeout(id); };
    var now = opts.now || function () { return Date.now(); };
    var timer = null;
    var firstPendingAt = null;
    var inFlight = false;
    var dirty = false;
    var disposed = false;
    var maxConcurrent = 0;
    var active = 0;
    var completed = 0;

    function schedule() {
      if (disposed) return;
      var stamp = now();
      if (firstPendingAt === null) firstPendingAt = stamp;
      var elapsed = stamp - firstPendingAt;
      var wait = Math.max(0, Math.min(delay, maxDelay - elapsed));
      if (timer !== null) clearT(timer);
      timer = setT(fire, wait);
    }

    function fire() {
      timer = null;
      if (disposed) return;
      if (inFlight) return;
      firstPendingAt = null;
      start();
    }

    function start() {
      if (inFlight || disposed) return;
      dirty = false;
      inFlight = true;
      active += 1;
      if (active > maxConcurrent) maxConcurrent = active;
      var promise;
      try {
        promise = Promise.resolve(load());
      } catch (error) {
        promise = Promise.reject(error);
      }
      promise
        .catch(function (error) {
          onError(error);
        })
        .then(function () {
          active -= 1;
          completed += 1;
          inFlight = false;
          if (!disposed && dirty) schedule();
        });
    }

    function request() {
      if (disposed) return;
      dirty = true;
      schedule();
    }

    function kick() {
      if (disposed) return;
      if (inFlight) {
        dirty = true;
        schedule();
        return;
      }
      if (timer !== null) {
        clearT(timer);
        timer = null;
      }
      firstPendingAt = null;
      start();
    }

    function dispose() {
      disposed = true;
      if (timer !== null) {
        clearT(timer);
        timer = null;
      }
    }

    function stats() {
      return {
        inFlight: inFlight,
        dirty: dirty,
        timer: timer !== null,
        maxConcurrent: maxConcurrent,
        completed: completed,
      };
    }

    return {
      request: request,
      kick: kick,
      dispose: dispose,
      stats: stats,
    };
  }

  // --------------------------------------------------------------- focus state

  function createFocusCoordinator(options) {
    var opts = options || {};
    var send = opts.send || function () {};
    var messageType = opts.messageType || "xgrass.openTaskPreview";
    var active = false;
    var lastSeq = 0;
    var pending = null;

    function emitTask(taskId, focusSeq) {
      var message = { type: messageType, taskId: taskId };
      if (focusSeq !== undefined && focusSeq !== null) {
        message.focusSeq = focusSeq;
      }
      send(message);
    }

    function handleFocus(intent) {
      if (!intent || typeof intent !== "object" || Array.isArray(intent)) return false;
      var seq = intent.seq;
      if (typeof seq !== "number" || !Number.isSafeInteger(seq) || seq <= 0 || seq <= lastSeq) {
        return false;
      }
      // Always advance past a new sequence so an invalid intent cannot cause
      // a tight long-poll loop.
      lastSeq = seq;
      if (intent.kind === "app") {
        pending = null;
        return true;
      }
      if (intent.kind === "task") {
        var taskId = taskIdFromString(intent.id);
        if (taskId === null) return true;
        if (active) emitTask(taskId, seq);
        else pending = { taskId: taskId, focusSeq: seq };
        return true;
      }
      return true;
    }

    function setActive(next) {
      var value = Boolean(next);
      var changed = value !== active;
      active = value;
      if (active && pending) {
        var item = pending;
        pending = null;
        emitTask(item.taskId, item.focusSeq);
      }
      return changed;
    }

    function openTask(taskId) {
      var id = taskIdNumber(taskId);
      if (id === null) return false;
      emitTask(id);
      return true;
    }

    function state() {
      return {
        active: active,
        lastSeq: lastSeq,
        pending: pending ? { taskId: pending.taskId, focusSeq: pending.focusSeq } : null,
      };
    }

    return {
      handleFocus: handleFocus,
      setActive: setActive,
      openTask: openTask,
      state: state,
      getAfter: function () { return lastSeq; },
    };
  }

  // ------------------------------------------------ top-level / native bridge

  function isPositiveSafeInt(value) {
    return typeof value === "number" && Number.isSafeInteger(value) && value > 0;
  }

  function validatePreviewMessage(message) {
    if (!message || typeof message !== "object" || Array.isArray(message)) return false;
    if (message.type !== "xgrass.openTaskPreview") return false;
    if (!isPositiveSafeInt(message.taskId)) return false;
    if (message.focusSeq !== undefined && !isPositiveSafeInt(message.focusSeq)) return false;
    return true;
  }

  /** Parse `{type:"xgrass.tasksActive", active:boolean}` from object or JSON string. */
  function parseTasksActivePayload(data) {
    var value = data;
    if (typeof value === "string") {
      try {
        value = JSON.parse(value);
      } catch (error) {
        return null;
      }
    }
    if (!value || typeof value !== "object" || Array.isArray(value)) return null;
    if (value.type !== "xgrass.tasksActive") return null;
    if (typeof value.active !== "boolean") return null;
    return { type: "xgrass.tasksActive", active: value.active };
  }

  /**
   * Desktop/Web iframe handshake: locks the exact non-opaque parent origin
   * after the first valid xgrass.tasksActive message, rejects source/origin
   * changes, buffers at most the last valid preview until active, and always
   * posts with the locked targetOrigin (never "*").
   */
  function createParentHandshake(options) {
    var opts = options || {};
    var send = opts.send || function () {};
    var parentOrigin = null;
    var active = false;
    var pending = null;
    function receive(event) {
      if (!event || event.sourceOk !== true) return null;
      var payload = parseTasksActivePayload(event.data);
      if (!payload) return null;
      var origin = typeof event.origin === "string" ? event.origin : "";
      if (!origin || origin === "null") return null;
      if (parentOrigin !== null && parentOrigin !== origin) return null;
      parentOrigin = origin;
      var changed = active !== payload.active;
      active = payload.active;
      var flushed = false;
      if (active && pending) {
        var message = pending;
        pending = null;
        send(message, parentOrigin);
        flushed = true;
      }
      return { active: active, changed: changed, origin: parentOrigin, flushed: flushed };
    }
    function post(message) {
      if (!validatePreviewMessage(message)) return false;
      if (parentOrigin === null || !active) {
        pending = message;
        return false;
      }
      send(message, parentOrigin);
      return true;
    }
    function state() {
      return { parentOrigin: parentOrigin, active: active, pending: pending };
    }
    function reset() {
      parentOrigin = null;
      active = false;
      pending = null;
    }
    return { receive: receive, post: post, state: state, reset: reset };
  }

  /**
   * Android top-level bridge: installs `onmessage` before sending ready,
   * accepts only valid JSON xgrass.tasksActive messages, and buffers the last
   * valid preview until active.
   */
  function createNativeBridgeChannel(options) {
    var opts = options || {};
    var bridge = opts.bridge;
    var post = opts.postMessage || function (message) {
      bridge.postMessage(JSON.stringify(message));
    };
    var active = false;
    var ready = false;
    var installed = false;
    var pending = null;
    function install(onActive) {
      if (!bridge || typeof bridge.postMessage !== "function") return false;
      bridge.onmessage = function (event) {
        var payload = parseTasksActivePayload(event && event.data);
        if (!payload) return;
        active = payload.active;
        if (onActive) onActive(active);
        if (active && pending) {
          var message = pending;
          pending = null;
          post(message);
        }
      };
      installed = true;
      post({ type: "xgrass.tasksReady" });
      ready = true;
      return true;
    }
    function send(message) {
      if (!validatePreviewMessage(message)) return false;
      if (!ready || !active) {
        pending = message;
        return false;
      }
      post(message);
      return true;
    }
    function dispose() {
      if (bridge) {
        try { bridge.onmessage = null; } catch (error) { /* ignore */ }
      }
      installed = false;
      ready = false;
      active = false;
      pending = null;
    }
    function state() {
      return { installed: installed, ready: ready, active: active, pending: pending };
    }
    return { install: install, send: send, dispose: dispose, state: state };
  }

  // ---------------------------------------------------------------- mind map

  var MAP_LAYOUT = {
    nodeHeight: 30,
    rowGap: 8,
    treeGap: 18,
    colGap: 44,
    padding: 16,
    widths: { class: 170, subAgent: 170, task: 210, todo: 170 },
  };

  function layoutMindMap(snapshot, query, options) {
    var opts = options || {};
    var padding = opts.padding == null ? MAP_LAYOUT.padding : opts.padding;
    var nodeHeight = opts.nodeHeight == null ? MAP_LAYOUT.nodeHeight : opts.nodeHeight;
    var rowGap = opts.rowGap == null ? MAP_LAYOUT.rowGap : opts.rowGap;
    var treeGap = opts.treeGap == null ? MAP_LAYOUT.treeGap : opts.treeGap;
    var colGap = opts.colGap == null ? MAP_LAYOUT.colGap : opts.colGap;
    var widths = {};
    ["class", "subAgent", "task", "todo"].forEach(function (key) {
      widths[key] = opts.widths && opts.widths[key] != null
        ? opts.widths[key]
        : MAP_LAYOUT.widths[key];
    });
    var filtered = filterSnapshot(snapshot, query);
    var base = normalizeSnapshot(snapshot);
    var classOrder = {};
    base.classes.forEach(function (item) {
      classOrder[String(item.id)] = true;
    });
    var subOrder = {};
    base.subAgents.forEach(function (item) {
      subOrder[String(item.id)] = true;
    });

    var classTree = {};
    filtered.tasks.forEach(function (task) {
      var taskId = typeof task.id === "number" ? task.id : 0;
      var classId = task.classId;
      var subId = task.subAgentId;
      var classKey = String(classId);
      if (!classTree[classKey]) {
        classTree[classKey] = {
          type: "class",
          key: "class:" + classKey,
          id: classId,
          text: className(base, classId),
          children: {},
          childOrder: [],
        };
      }
      var classNode = classTree[classKey];
      var subKey = String(subId);
      if (!classNode.children[subKey]) {
        classNode.children[subKey] = {
          type: "subAgent",
          key: "sub:" + classKey + ":" + subKey,
          id: subId,
          text: subAgentName(base, task),
          children: {},
          childOrder: [],
        };
        classNode.childOrder.push(subKey);
      }
      var subNode = classNode.children[subKey];
      var taskKey = String(taskId);
      var todos = Array.isArray(task.todos) ? task.todos : [];
      var progress = progressFor(todos);
      var progressText = todos.length > 0 && progress.total > 0
        ? " · " + progress.completed + "/" + progress.total
        : "";
      var todoNodes = [];
      todos.forEach(function (todo, index) {
        if (!todo || typeof todo !== "object") return;
        todoNodes.push({
          type: "todo",
          key: "todo:" + taskKey + ":" + index,
          id: todo.id == null ? String(index) : String(todo.id),
          text: typeof todo.content === "string" ? todo.content : "",
          status: typeof todo.status === "string" ? todo.status : "pending",
        });
      });
      subNode.children[taskKey] = {
        type: "task",
        key: "task:" + taskKey,
        id: taskId,
        taskId: taskId,
        text: taskText(task),
        titleText: taskTitle(task),
        progressText: progressText,
        status: typeof task.status === "string" ? task.status : "",
        title: subAgentName(base, task),
        children: todoNodes,
      };
      subNode.childOrder.push(taskKey);
    });

    var classes = Object.keys(classTree)
      .map(function (key) { return classTree[key]; })
      .sort(function (left, right) { return Number(left.id) - Number(right.id); });
    classes.forEach(function (classNode) {
      classNode.childOrder.sort(function (left, right) {
        return Number(left) - Number(right);
      });
      classNode.childOrder = classNode.childOrder.filter(function (key) {
        return Boolean(classNode.children[key]);
      });
    });

    if (classes.length === 0) {
      return {
        nodes: [],
        edges: [],
        width: 0,
        height: 0,
        columns: {},
        options: { nodeHeight: nodeHeight, widths: widths },
      };
    }

    var xByType = {};
    xByType.class = padding;
    xByType.subAgent = padding + widths.class + colGap;
    xByType.task = padding + widths.class + colGap + widths.subAgent + colGap;
    xByType.todo = padding + widths.class + colGap + widths.subAgent + colGap + widths.task + colGap;
    var totalWidth = xByType.todo + widths.todo + padding;
    var nodes = [];
    var edges = [];
    var cursor = padding;
    var nodeMap = {};

    function place(node, depth) {
      node.depth = depth;
      node.width = widths[node.type];
      node.height = nodeHeight;
      node.x = xByType[node.type];
      var children = [];
      if (node.type === "task") {
        children = node.children || [];
      } else {
        children = (node.childOrder || []).map(function (key) {
          return node.children[key];
        });
      }
      var centerY;
      if (children.length === 0) {
        centerY = cursor + nodeHeight / 2;
        cursor += nodeHeight + rowGap;
      } else {
        var firstCenter = null;
        var lastCenter = null;
        children.forEach(function (child) {
          var childCenter = place(child, depth + 1);
          if (firstCenter === null) firstCenter = childCenter;
          lastCenter = childCenter;
          edges.push({ from: node.key, to: child.key });
        });
        centerY = (firstCenter + lastCenter) / 2;
      }
      node.centerY = centerY;
      node.y = centerY - nodeHeight / 2;
      var output = {
        key: node.key,
        type: node.type,
        id: node.id,
        text: node.text,
        x: node.x,
        y: node.y,
        width: node.width,
        height: node.height,
        centerY: centerY,
      };
      if (node.type === "task") {
        output.taskId = node.taskId;
        output.status = node.status;
        output.subAgentName = node.title;
        output.progressText = node.progressText || "";
        output.titleText = node.titleText || "";
      }
      if (node.type === "todo") output.status = node.status;
      if (node.type === "class" || node.type === "subAgent") {
        output.fullText = node.text;
      } else {
        output.fullText = node.text;
      }
      nodes.push(output);
      nodeMap[node.key] = output;
      return centerY;
    }

    classes.forEach(function (classNode, index) {
      place(classNode, 0);
      if (index < classes.length - 1) cursor += treeGap;
    });

    var height = cursor - rowGap + padding;
    if (height < padding * 2 + nodeHeight) height = padding * 2 + nodeHeight;

    return {
      nodes: nodes,
      edges: edges.map(function (edge) {
        var from = nodeMap[edge.from];
        var to = nodeMap[edge.to];
        return {
          from: edge.from,
          to: edge.to,
          x1: from ? from.x + from.width : 0,
          y1: from ? from.centerY : 0,
          x2: to ? to.x : 0,
          y2: to ? to.centerY : 0,
        };
      }),
      width: totalWidth,
      height: height,
      columns: xByType,
      options: { nodeHeight: nodeHeight, widths: widths },
    };
  }

  // Static UIs are served at `/apps/{channel}/{id}/ui/{entry}`. Entry is
  // `ui/index.html`, so the page lives at `.../ui/ui/index.html`. Host routes
  // (`/tasks/board`, `/focus`) sit next to `/ui/`, not next to the HTML file.
  function appRootFromPath(pathname) {
    var path = String(pathname || "");
    var marker = path.indexOf("/ui/");
    if (marker !== -1) return path.slice(0, marker);
    var slash = path.lastIndexOf("/");
    return slash <= 0 ? "" : path.slice(0, slash);
  }

  function hostCapabilityBase(pathname, capability) {
    var root = appRootFromPath(pathname);
    var cap = String(capability || "").replace(/^\/+|\/+$/g, "");
    if (!cap) return root;
    return root + "/" + cap;
  }

  function hostFocusPath(pathname) {
    return appRootFromPath(pathname) + "/focus";
  }

  return {
    BASE_COLUMNS: BASE_COLUMNS,
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    errorMessage: errorMessage,
    statusBucket: statusBucket,
    taskIdNumber: taskIdNumber,
    taskIdFromString: taskIdFromString,
    normalizeSnapshot: normalizeSnapshot,
    subAgentName: subAgentName,
    className: className,
    filterSnapshot: filterSnapshot,
    sortTasksByUpdated: sortTasksByUpdated,
    sortTasksDesc: sortTasksDesc,
    taskTitle: taskTitle,
    statusCounts: statusCounts,
    taskSummaryLine: taskSummaryLine,
    taskErrorLine: taskErrorLine,
    currentTodo: currentTodo,
    nextTodo: nextTodo,
    visibleTodos: visibleTodos,
    buildBoardColumns: buildBoardColumns,
    progressFor: progressFor,
    truncateText: truncateText,
    createSseParser: createSseParser,
    createBoardRefresher: createBoardRefresher,
    createFocusCoordinator: createFocusCoordinator,
    isPositiveSafeInt: isPositiveSafeInt,
    validatePreviewMessage: validatePreviewMessage,
    parseTasksActivePayload: parseTasksActivePayload,
    createParentHandshake: createParentHandshake,
    createNativeBridgeChannel: createNativeBridgeChannel,
    layoutMindMap: layoutMindMap,
    MAP_LAYOUT: MAP_LAYOUT,
  };
});
