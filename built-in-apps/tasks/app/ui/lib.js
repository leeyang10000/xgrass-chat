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

  var BOARD_CACHE_KEY = "xgrass.tasks.board.v1";

  /**
   * Last successful board snapshot, used so a remounted iframe can paint
   * immediately while `/board` refreshes. Storage is injectable for tests.
   * @param {{storage?: Storage|null, key?: string}} [options]
   */
  function createBoardCache(options) {
    var opts = options || {};
    var storage = opts.storage;
    if (storage === undefined) {
      try {
        storage = typeof sessionStorage === "undefined" ? null : sessionStorage;
      } catch (error) {
        storage = null;
      }
    }
    var key = typeof opts.key === "string" && opts.key ? opts.key : BOARD_CACHE_KEY;
    return {
      /**
       * @returns {{classes: Array, subAgents: Array, tasks: Array}|null}
       */
      read: function () {
        if (!storage || typeof storage.getItem !== "function") return null;
        try {
          var raw = storage.getItem(key);
          if (!raw) return null;
          var parsed = JSON.parse(raw);
          if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
          return normalizeSnapshot(parsed);
        } catch (error) {
          return null;
        }
      },
      /**
       * @param {object} snapshot
       */
      write: function (snapshot) {
        if (!storage || typeof storage.setItem !== "function") return;
        try {
          storage.setItem(key, JSON.stringify(normalizeSnapshot(snapshot)));
        } catch (error) {
          /* quota / private mode */
        }
      }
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

  // ======================================================================
  // Inbox redesign: pure view logic (smart groups, time sections, filter
  // syntax, keyboard navigation, local mind map, palette ranking).
  // Everything below is DOM-free and covered by lib.view.test.mjs.
  // ======================================================================

  var SMART_GROUPS = ["needs_you", "running", "retry", "failed", "done_today", "all"];
  var JUST_NOW_MS = 10 * 60 * 1000;
  var FILTER_KEYS = ["status", "worker", "role", "has"];
  var STATUS_FILTER_VALUES = [
    "pending", "running", "retrying", "waiting_user", "interrupted",
    "completed", "failed", "active", "ended", "other",
  ];
  var STATUS_ALIASES = {
    wait: "waiting_user",
    waiting: "waiting_user",
    "waiting-user": "waiting_user",
    waitinguser: "waiting_user",
    need: "waiting_user",
    needs: "waiting_user",
    user: "waiting_user",
    run: "running",
    working: "running",
    fail: "failed",
    error: "failed",
    done: "completed",
    complete: "completed",
    retry: "retrying",
    interrupt: "interrupted",
    queued: "pending",
    queue: "pending",
  };
  var HAS_ALIASES = {
    deliveries: "deliveries",
    delivery: "deliveries",
    files: "deliveries",
    todos: "todos",
    todo: "todos",
    checklist: "todos",
    error: "error",
    errors: "error",
  };
  var STATUS_SHAPES = {
    pending: "pending",
    running: "running",
    retrying: "retrying",
    waiting_user: "waiting",
    interrupted: "interrupted",
    completed: "completed",
    failed: "failed",
    other: "unknown",
  };

  function parseTime(value) {
    if (typeof value === "number") return Number.isFinite(value) ? value : null;
    if (typeof value !== "string" || !value.trim()) return null;
    var ms = Date.parse(value);
    return Number.isNaN(ms) ? null : ms;
  }

  function isSameLocalDay(left, right) {
    var a = new Date(left);
    var b = new Date(right);
    return a.getFullYear() === b.getFullYear() &&
      a.getMonth() === b.getMonth() &&
      a.getDate() === b.getDate();
  }

  function statusShape(status) {
    return STATUS_SHAPES[statusBucket(status)] || "unknown";
  }

  function taskInGroup(task, group, nowMs) {
    if (!task || typeof task !== "object") return false;
    var bucket = statusBucket(task.status);
    if (group === "needs_you") return bucket === "waiting_user";
    if (group === "running") return bucket === "running";
    if (group === "retry") return bucket === "retrying" || bucket === "interrupted";
    if (group === "failed") return bucket === "failed";
    if (group === "done_today") {
      if (bucket !== "completed") return false;
      var updated = parseTime(task.updatedAt);
      return updated !== null && isSameLocalDay(updated, nowMs);
    }
    return group === "all";
  }

  function normalizeStatusFilter(value) {
    var key = String(value == null ? "" : value).trim().toLowerCase();
    if (STATUS_ALIASES[key]) key = STATUS_ALIASES[key];
    return STATUS_FILTER_VALUES.indexOf(key) === -1 ? "" : key;
  }

  function normalizeHasFilter(value) {
    var key = String(value == null ? "" : value).trim().toLowerCase();
    return HAS_ALIASES[key] || "";
  }

  function statusMatchesFilter(task, value) {
    var bucket = statusBucket(task.status);
    if (value === "active") return bucket === "running" || bucket === "retrying";
    if (value === "ended") {
      return bucket === "completed" || bucket === "failed" || bucket === "interrupted";
    }
    return value === bucket;
  }

  function taskHaystack(source, task) {
    var todos = Array.isArray(task.todos) ? task.todos : [];
    var todoText = todos.map(function (todo) {
      return todo && typeof todo.content === "string" ? todo.content : "";
    }).join("\n");
    return [
      "#" + String(task.id),
      String(task.id),
      taskText(task),
      typeof task.title === "string" ? task.title : "",
      typeof task.summary === "string" ? task.summary : "",
      typeof task.error === "string" ? task.error : "",
      subAgentName(source, task),
      className(source, task.classId),
      todoText,
    ].join("\n").toLowerCase();
  }

  function hasMatches(task, value) {
    if (value === "deliveries") return Number(task.deliveryCount) > 0;
    if (value === "todos") return Array.isArray(task.todos) && task.todos.length > 0;
    if (value === "error") return Boolean(taskErrorLine(task));
    return false;
  }

  /**
   * Select tasks for the inbox. spec: { group, text, chips:[{key,value}], now }.
   * Chips of the same key are OR-ed, different keys AND-ed; text terms are AND-ed.
   */
  function selectTasks(snapshot, spec) {
    var source = normalizeSnapshot(snapshot);
    var opts = spec && typeof spec === "object" ? spec : {};
    var now = typeof opts.now === "number" ? opts.now : Date.now();
    var group = opts.group || "all";
    var by = { status: [], worker: [], role: [], has: [] };
    (Array.isArray(opts.chips) ? opts.chips : []).forEach(function (chip) {
      if (chip && by[chip.key]) by[chip.key].push(String(chip.value == null ? "" : chip.value));
    });
    var tokens = String(opts.text == null ? "" : opts.text)
      .toLowerCase().split(/\s+/).filter(Boolean);
    var out = source.tasks.filter(function (task) {
      if (!taskInGroup(task, group, now)) return false;
      if (by.status.length && !by.status.some(function (v) { return statusMatchesFilter(task, v); })) {
        return false;
      }
      if (by.worker.length) {
        var worker = subAgentName(source, task).toLowerCase();
        var workerId = String(task.subAgentId);
        if (!by.worker.some(function (v) {
          var needle = v.toLowerCase();
          return needle === workerId || (needle !== "" && worker.indexOf(needle) !== -1);
        })) return false;
      }
      if (by.role.length) {
        var role = className(source, task.classId).toLowerCase();
        if (!by.role.some(function (v) {
          var needle = v.toLowerCase();
          return needle !== "" && role.indexOf(needle) !== -1;
        })) return false;
      }
      for (var i = 0; i < by.has.length; i += 1) {
        if (!hasMatches(task, by.has[i])) return false;
      }
      if (tokens.length) {
        var hay = taskHaystack(source, task);
        for (var j = 0; j < tokens.length; j += 1) {
          if (hay.indexOf(tokens[j]) === -1) return false;
        }
      }
      return true;
    });
    return sortTasksByUpdated(out);
  }

  function groupCounts(snapshot, spec) {
    var base = spec && typeof spec === "object" ? spec : {};
    var counts = {};
    SMART_GROUPS.forEach(function (group) {
      counts[group] = selectTasks(snapshot, {
        group: group,
        text: base.text,
        chips: base.chips,
        now: base.now,
      }).length;
    });
    return counts;
  }

  /** Default landing group: needs-you, else running; else all when something exists. */
  function defaultGroup(counts) {
    var c = counts || {};
    if (c.needs_you > 0) return "needs_you";
    if (c.running > 0) return "running";
    if (c.all > 0) return "all";
    return "running";
  }

  function timeSection(updatedAt, nowMs) {
    var ms = parseTime(updatedAt);
    if (ms === null) return "earlier";
    if (ms >= nowMs - JUST_NOW_MS) return "just";
    if (isSameLocalDay(ms, nowMs)) return "today";
    return "earlier";
  }

  /** Split already-sorted tasks into just now / today / earlier (empty sections dropped). */
  function sectionize(tasks, nowMs) {
    var buckets = { just: [], today: [], earlier: [] };
    (Array.isArray(tasks) ? tasks : []).forEach(function (task) {
      buckets[timeSection(task && task.updatedAt, nowMs)].push(task);
    });
    return ["just", "today", "earlier"]
      .filter(function (key) { return buckets[key].length > 0; })
      .map(function (key) { return { key: key, tasks: buckets[key] }; });
  }

  function tokenizeFilterInput(input) {
    var text = String(input == null ? "" : input);
    var re = /[^\s":]+:"[^"]*"|"[^"]*"|\S+/g;
    return text.match(re) || [];
  }

  /**
   * Parse command-bar text such as `status:failed worker:"Code Reader" retry`.
   * Recognised key:value tokens become chips; everything else stays free text.
   */
  function parseFilterInput(input) {
    var chips = [];
    var seen = {};
    var rest = [];
    tokenizeFilterInput(input).forEach(function (token) {
      var colon = token.indexOf(":");
      var key = colon > 0 ? token.slice(0, colon).toLowerCase() : "";
      var raw = colon > 0 ? token.slice(colon + 1) : token;
      raw = raw.replace(/^"|"$/g, "").trim();
      if (colon > 0 && FILTER_KEYS.indexOf(key) !== -1 && raw) {
        var value = raw;
        if (key === "status") value = normalizeStatusFilter(raw);
        else if (key === "has") value = normalizeHasFilter(raw);
        if (value) {
          var id = key + ":" + value.toLowerCase();
          if (!seen[id]) {
            seen[id] = true;
            chips.push({ key: key, value: value });
          }
          return;
        }
      }
      rest.push(token.replace(/^"|"$/g, ""));
    });
    return { chips: chips, text: rest.join(" ").trim() };
  }

  function chipId(chip) {
    return String(chip && chip.key) + ":" + String(chip && chip.value).toLowerCase();
  }

  function addChip(chips, chip) {
    var list = Array.isArray(chips) ? chips.slice() : [];
    if (!chip || FILTER_KEYS.indexOf(chip.key) === -1 || !chip.value) return list;
    var id = chipId(chip);
    for (var i = 0; i < list.length; i += 1) {
      if (chipId(list[i]) === id) return list;
    }
    list.push({ key: chip.key, value: String(chip.value) });
    return list;
  }

  function removeChip(chips, chip) {
    var id = chipId(chip);
    return (Array.isArray(chips) ? chips : []).filter(function (item) {
      return chipId(item) !== id;
    });
  }

  function workerOptions(snapshot) {
    var source = normalizeSnapshot(snapshot);
    var byId = {};
    source.tasks.forEach(function (task) {
      var key = String(task.subAgentId);
      if (!byId[key]) byId[key] = { id: task.subAgentId, name: subAgentName(source, task), count: 0 };
      byId[key].count += 1;
    });
    return Object.keys(byId).map(function (key) { return byId[key]; }).sort(function (a, b) {
      if (a.count !== b.count) return b.count - a.count;
      return a.name < b.name ? -1 : a.name > b.name ? 1 : 0;
    });
  }

  /** Roving-tabindex index movement for a vertical list. */
  function moveIndex(current, count, key, pageSize) {
    if (!(count > 0)) return -1;
    var cur = typeof current === "number" && current >= 0 && current < count ? current : -1;
    var page = pageSize > 0 ? pageSize : 8;
    var base = cur < 0 ? 0 : cur;
    if (key === "ArrowDown") return cur < 0 ? 0 : Math.min(count - 1, cur + 1);
    if (key === "ArrowUp") return cur < 0 ? 0 : Math.max(0, cur - 1);
    if (key === "Home") return 0;
    if (key === "End") return count - 1;
    if (key === "PageDown") return Math.min(count - 1, base + page);
    if (key === "PageUp") return Math.max(0, base - page);
    return cur;
  }

  /** Roving movement across board columns. Returns {col,row} or null when empty. */
  function gridMove(colCounts, col, row, key) {
    var counts = Array.isArray(colCounts) ? colCounts : [];
    var firstFilled = -1;
    for (var i = 0; i < counts.length; i += 1) {
      if (counts[i] > 0) { firstFilled = i; break; }
    }
    if (firstFilled === -1) return null;
    var c = typeof col === "number" && counts[col] > 0 ? col : -1;
    if (c === -1) return { col: firstFilled, row: 0 };
    var r = typeof row === "number" ? Math.max(0, Math.min(counts[c] - 1, row)) : 0;
    if (key === "ArrowDown") return { col: c, row: Math.min(counts[c] - 1, r + 1) };
    if (key === "ArrowUp") return { col: c, row: Math.max(0, r - 1) };
    if (key === "Home") return { col: c, row: 0 };
    if (key === "End") return { col: c, row: counts[c] - 1 };
    if (key === "ArrowRight" || key === "ArrowLeft") {
      var dir = key === "ArrowRight" ? 1 : -1;
      for (var n = c + dir; n >= 0 && n < counts.length; n += dir) {
        if (counts[n] > 0) return { col: n, row: Math.min(counts[n] - 1, r) };
      }
    }
    return { col: c, row: r };
  }

  function lastStepText(todos) {
    var list = Array.isArray(todos) ? todos : [];
    var found = null;
    for (var i = list.length - 1; i >= 0; i -= 1) {
      var item = list[i];
      if (!item || typeof item.content !== "string" || !item.content.trim()) continue;
      if (item.status === "in_progress") return item.content;
      if (found === null && item.status !== "cancelled" && item.status !== "pending") found = item.content;
    }
    return found || "";
  }

  /** One-line "what is happening now" for a row: {kind, text}. */
  function stepLine(task) {
    if (!task || typeof task !== "object") return { kind: "none", text: "" };
    var bucket = statusBucket(task.status);
    var todos = Array.isArray(task.todos) ? task.todos : [];
    if (bucket === "waiting_user") return { kind: "needs_reply", text: "" };
    if (bucket === "running" || bucket === "retrying" || bucket === "pending") {
      var current = currentTodo(todos);
      if (current && current.item && typeof current.item.content === "string" && current.item.content.trim()) {
        return {
          kind: current.item.status === "in_progress" ? "current" : "next",
          text: current.item.content.trim(),
        };
      }
      return { kind: "none", text: "" };
    }
    if (bucket === "completed") {
      var summary = typeof task.summary === "string" ? task.summary.trim() : "";
      return summary ? { kind: "summary", text: truncateText(summary, 160) } : { kind: "none", text: "" };
    }
    if (bucket === "failed" || bucket === "interrupted") {
      var error = taskErrorLine(task);
      if (error) return { kind: "error", text: error };
      var last = lastStepText(todos);
      return last ? { kind: "last", text: truncateText(last, 160) } : { kind: "none", text: "" };
    }
    return { kind: "none", text: "" };
  }

  /** Why the checklist is empty (or doubtful): cleared / invalid / partial / unavailable / empty / "". */
  function todosNotice(task) {
    if (!task || typeof task !== "object") return "empty";
    var state = typeof task.todosState === "string" ? task.todosState : "none";
    if (state === "cleared" || state === "invalid" || state === "unavailable" || state === "partial") {
      return state;
    }
    var todos = Array.isArray(task.todos) ? task.todos : [];
    return todos.length === 0 ? "empty" : "";
  }

  function ringFraction(progress) {
    if (!progress || !(progress.total > 0)) return 0;
    return Math.max(0, Math.min(1, progress.completed / progress.total));
  }

  function ringDash(fraction, radius) {
    var circumference = 2 * Math.PI * radius;
    var f = Math.max(0, Math.min(1, Number(fraction) || 0));
    return { circumference: circumference, offset: circumference * (1 - f) };
  }

  function relativeParts(thenMs, nowMs) {
    if (typeof thenMs !== "number" || !Number.isFinite(thenMs)) return null;
    var diff = Math.max(0, nowMs - thenMs);
    if (diff < 45 * 1000) return { unit: "now", n: 0 };
    if (diff < 60 * 60 * 1000) return { unit: "m", n: Math.max(1, Math.floor(diff / 60000)) };
    if (diff < 24 * 60 * 60 * 1000) return { unit: "h", n: Math.floor(diff / 3600000) };
    return { unit: "d", n: Math.floor(diff / 86400000) };
  }

  /** Status transitions between two normalized snapshots (for aria-live). */
  function diffSnapshots(prev, next) {
    if (!prev || !next || !Array.isArray(prev.tasks) || !Array.isArray(next.tasks)) return [];
    var before = {};
    prev.tasks.forEach(function (task) { before[String(task.id)] = task; });
    var changes = [];
    next.tasks.forEach(function (task) {
      var old = before[String(task.id)];
      if (!old) {
        changes.push({ kind: "new", id: task.id, title: taskTitle(task), from: "", status: statusBucket(task.status) });
      } else if (String(old.status || "") !== String(task.status || "")) {
        changes.push({
          kind: "status",
          id: task.id,
          title: taskTitle(task),
          from: statusBucket(old.status),
          status: statusBucket(task.status),
        });
      }
    });
    return changes;
  }

  function fuzzyToken(token, text) {
    var index = text.indexOf(token);
    if (index !== -1) {
      var boundary = index === 0 || /[\s\-_/#:]/.test(text.charAt(index - 1));
      return 1000 - index * 2 - (text.length - token.length) * 0.1 + (boundary ? 50 : 0);
    }
    var pos = 0;
    var gaps = 0;
    var last = -1;
    for (var i = 0; i < token.length; i += 1) {
      var found = text.indexOf(token.charAt(i), pos);
      if (found === -1) return -1;
      if (last !== -1) gaps += found - last - 1;
      last = found;
      pos = found + 1;
    }
    return Math.max(1, 200 - gaps * 3 - (text.length - token.length) * 0.1);
  }

  /** Subsequence fuzzy score; -1 means no match, 0 means empty query. */
  function fuzzyScore(query, text) {
    var tokens = String(query == null ? "" : query).toLowerCase().split(/\s+/).filter(Boolean);
    if (tokens.length === 0) return 0;
    var hay = String(text == null ? "" : text).toLowerCase();
    var total = 0;
    for (var i = 0; i < tokens.length; i += 1) {
      var score = fuzzyToken(tokens[i], hay);
      if (score < 0) return -1;
      total += score;
    }
    return total;
  }

  /** Rank palette items ({label, keywords?}); stable for ties, limited. */
  function rankItems(items, query, limit) {
    var list = Array.isArray(items) ? items : [];
    var max = limit > 0 ? limit : list.length;
    var scored = [];
    list.forEach(function (item, index) {
      var score = fuzzyScore(query, item && item.label);
      var alt = fuzzyScore(query, item && item.keywords);
      if (alt >= 0 && alt * 0.8 > score) score = alt * 0.8;
      if (score < 0) return;
      scored.push({ item: item, score: score, index: index });
    });
    scored.sort(function (a, b) {
      if (a.score !== b.score) return b.score - a.score;
      return a.index - b.index;
    });
    return scored.slice(0, max).map(function (entry) { return entry.item; });
  }

  // ------------------------------------------------- local (focus) mind map

  var FOCUS_LAYOUT = {
    nodeHeight: 30,
    rowGap: 8,
    colGap: 56,
    padding: 20,
    maxTodos: 12,
    maxSiblings: 6,
    widths: { class: 150, worker: 150, task: 240, todo: 220 },
  };

  /** Truncate to a pixel budget; CJK / wide glyphs count wider than latin ones. */
  function truncateToWidth(value, maxPx, latinPx, widePx) {
    var text = String(value == null ? "" : value);
    var latin = latinPx > 0 ? latinPx : 6.6;
    var wide = widePx > 0 ? widePx : 12.5;
    var chars = Array.from(text);
    var widths = chars.map(function (ch) { return ch.codePointAt(0) >= 0x2e80 ? wide : latin; });
    var total = widths.reduce(function (sum, w) { return sum + w; }, 0);
    if (total <= maxPx) return text;
    var ellipsis = latin * 1.5;
    var used = 0;
    var out = "";
    for (var i = 0; i < chars.length; i += 1) {
      if (used + widths[i] + ellipsis > maxPx) break;
      used += widths[i];
      out += chars[i];
    }
    return out + "…";
  }

  function emptyFocusMap() {
    return { nodes: [], edges: [], width: 0, height: 0, centerKey: "" };
  }

  /**
   * Local graph around one task: role -> worker -> (recent tasks of that worker,
   * the selected one in the middle) -> its checklist. Never the whole workspace.
   */
  function layoutFocusMap(snapshot, taskId, options) {
    var source = normalizeSnapshot(snapshot);
    var opts = options || {};
    var L = FOCUS_LAYOUT;
    var h = opts.nodeHeight == null ? L.nodeHeight : opts.nodeHeight;
    var gap = opts.rowGap == null ? L.rowGap : opts.rowGap;
    var colGap = opts.colGap == null ? L.colGap : opts.colGap;
    var pad = opts.padding == null ? L.padding : opts.padding;
    var maxTodos = opts.maxTodos > 1 ? opts.maxTodos : L.maxTodos;
    var maxSiblings = opts.maxSiblings >= 0 ? opts.maxSiblings : L.maxSiblings;
    var widths = L.widths;

    var center = null;
    for (var i = 0; i < source.tasks.length; i += 1) {
      if (source.tasks[i].id === taskId) { center = source.tasks[i]; break; }
    }
    if (!center) return emptyFocusMap();

    var family = sortTasksByUpdated(source.tasks.filter(function (task) {
      return task.classId === center.classId && task.subAgentId === center.subAgentId;
    }));
    var centerIdx = 0;
    for (var f = 0; f < family.length; f += 1) {
      if (family[f].id === center.id) { centerIdx = f; break; }
    }
    var span = Math.min(family.length, maxSiblings + 1);
    var start = Math.max(0, centerIdx - Math.floor(maxSiblings / 2));
    var end = Math.min(family.length, start + span);
    start = Math.max(0, end - span);
    var column = family.slice(start, end);
    var centerRow = centerIdx - start;

    var todos = Array.isArray(center.todos) ? center.todos : [];
    var shownTodos = todos.length > maxTodos ? visibleTodos(todos, false, maxTodos - 1) : todos.slice();
    var moreCount = todos.length - shownTodos.length;
    var todoRows = shownTodos.length + (moreCount > 0 ? 1 : 0);

    function stackHeight(rows) { return rows > 0 ? rows * h + (rows - 1) * gap : 0; }
    var taskTop = 0;
    var centerY = centerRow * (h + gap) + h / 2;
    var todoTop = centerY - stackHeight(todoRows) / 2;
    var shift = Math.min(taskTop, todoTop) < 0 ? -Math.min(taskTop, todoTop) : 0;
    taskTop += shift;
    todoTop += shift;
    centerY += shift;
    var bottom = Math.max(taskTop + stackHeight(column.length), todoRows ? todoTop + stackHeight(todoRows) : 0);

    var xClass = pad;
    var xWorker = xClass + widths.class + colGap;
    var xTask = xWorker + widths.worker + colGap;
    var xTodo = xTask + widths.task + colGap;
    var right = (todoRows ? xTodo + widths.todo : xTask + widths.task) + pad;

    var nodes = [];
    var edges = [];
    var byKey = {};
    function add(node) {
      node.height = h;
      node.centerY = node.y + h / 2;
      nodes.push(node);
      byKey[node.key] = node;
      return node;
    }
    function link(from, to) {
      var a = byKey[from];
      var b = byKey[to];
      if (!a || !b) return;
      edges.push({ from: from, to: to, x1: a.x + a.width, y1: a.centerY, x2: b.x, y2: b.centerY });
    }

    var classKey = "class:" + String(center.classId);
    var workerKey = "worker:" + String(center.subAgentId);
    add({ key: classKey, type: "class", id: center.classId, text: className(source, center.classId), x: xClass, y: centerY - h / 2, width: widths.class });
    add({ key: workerKey, type: "worker", id: center.subAgentId, text: subAgentName(source, center), x: xWorker, y: centerY - h / 2, width: widths.worker });
    link(classKey, workerKey);

    column.forEach(function (task, index) {
      var progress = progressFor(task.todos);
      var key = "task:" + String(task.id);
      add({
        key: key,
        type: "task",
        id: task.id,
        taskId: task.id,
        text: taskTitle(task),
        status: typeof task.status === "string" ? task.status : "",
        isCenter: task.id === center.id,
        progressText: progress.total > 0 ? progress.completed + "/" + progress.total : "",
        x: xTask,
        y: taskTop + index * (h + gap),
        width: widths.task,
      });
      link(workerKey, key);
    });

    var centerKey = "task:" + String(center.id);
    shownTodos.forEach(function (todo, index) {
      var key = "todo:" + String(center.id) + ":" + index;
      add({
        key: key,
        type: "todo",
        id: todo && todo.id != null ? String(todo.id) : String(index),
        text: todo && typeof todo.content === "string" ? todo.content : "",
        status: todo && typeof todo.status === "string" ? todo.status : "pending",
        x: xTodo,
        y: todoTop + index * (h + gap),
        width: widths.todo,
      });
      link(centerKey, key);
    });
    if (moreCount > 0) {
      var moreKey = "more:" + String(center.id);
      add({
        key: moreKey,
        type: "more",
        id: center.id,
        text: "+" + moreCount,
        count: moreCount,
        x: xTodo,
        y: todoTop + shownTodos.length * (h + gap),
        width: widths.todo,
      });
      link(centerKey, moreKey);
    }

    return {
      nodes: nodes,
      edges: edges,
      width: right,
      height: bottom + pad * 2,
      centerKey: centerKey,
    };
  }

  // Pan / zoom model for the local map (pure so keyboard handling is testable).
  var MAP_ZOOM_MIN = 0.3;
  var MAP_ZOOM_MAX = 2.5;

  function clampZoomValue(value) {
    return Math.max(MAP_ZOOM_MIN, Math.min(MAP_ZOOM_MAX, value));
  }

  function zoomAbout(view, factor, cx, cy) {
    var zoom = clampZoomValue(view.zoom * factor);
    if (zoom === view.zoom) return { zoom: view.zoom, panX: view.panX, panY: view.panY };
    var wx = (cx - view.panX) / view.zoom;
    var wy = (cy - view.panY) / view.zoom;
    return { zoom: zoom, panX: cx - wx * zoom, panY: cy - wy * zoom };
  }

  function clampAxis(value, contentSize, viewportSize, margin) {
    var min = margin - contentSize;
    var max = viewportSize - margin;
    if (min > max) {
      var mid = (min + max) / 2;
      min = mid;
      max = mid;
    }
    return Math.max(min, Math.min(max, value));
  }

  function clampView(view, content, viewport, margin) {
    var m = margin == null ? 80 : margin;
    return {
      zoom: view.zoom,
      panX: clampAxis(view.panX, content.width * view.zoom, viewport.width, m),
      panY: clampAxis(view.panY, content.height * view.zoom, viewport.height, m),
    };
  }

  function fitView(content, viewport, margin, maxZoom) {
    var m = margin == null ? 24 : margin;
    var cap = maxZoom == null ? 1.25 : maxZoom;
    if (!(content.width > 0) || !(content.height > 0)) return { zoom: 1, panX: 0, panY: 0 };
    var sx = (viewport.width - m * 2) / content.width;
    var sy = (viewport.height - m * 2) / content.height;
    var zoom = Math.max(MAP_ZOOM_MIN, Math.min(cap, Math.min(sx, sy)));
    return {
      zoom: zoom,
      panX: (viewport.width - content.width * zoom) / 2,
      panY: (viewport.height - content.height * zoom) / 2,
    };
  }

  /**
   * Keyboard handling for the map viewport. Returns a new view, {fit:true} for
   * the reset key, or null when the key is not a map shortcut.
   */
  function applyMapKey(view, key, opts) {
    var o = opts || {};
    var step = (o.step > 0 ? o.step : 48) * (o.shift ? 3 : 1);
    var cx = (o.width || 0) / 2;
    var cy = (o.height || 0) / 2;
    var next = { zoom: view.zoom, panX: view.panX, panY: view.panY };
    if (key === "ArrowLeft") next.panX += step;
    else if (key === "ArrowRight") next.panX -= step;
    else if (key === "ArrowUp") next.panY += step;
    else if (key === "ArrowDown") next.panY -= step;
    else if (key === "+" || key === "=") return zoomAbout(view, 1.2, cx, cy);
    else if (key === "-" || key === "_") return zoomAbout(view, 1 / 1.2, cx, cy);
    else if (key === "0") return { fit: true };
    else return null;
    return next;
  }

  return {
    SMART_GROUPS: SMART_GROUPS,
    FOCUS_LAYOUT: FOCUS_LAYOUT,
    MAP_ZOOM_MIN: MAP_ZOOM_MIN,
    MAP_ZOOM_MAX: MAP_ZOOM_MAX,
    parseTime: parseTime,
    isSameLocalDay: isSameLocalDay,
    statusShape: statusShape,
    taskInGroup: taskInGroup,
    normalizeStatusFilter: normalizeStatusFilter,
    selectTasks: selectTasks,
    groupCounts: groupCounts,
    defaultGroup: defaultGroup,
    timeSection: timeSection,
    sectionize: sectionize,
    parseFilterInput: parseFilterInput,
    chipId: chipId,
    addChip: addChip,
    removeChip: removeChip,
    workerOptions: workerOptions,
    moveIndex: moveIndex,
    gridMove: gridMove,
    stepLine: stepLine,
    todosNotice: todosNotice,
    ringFraction: ringFraction,
    ringDash: ringDash,
    relativeParts: relativeParts,
    diffSnapshots: diffSnapshots,
    fuzzyScore: fuzzyScore,
    rankItems: rankItems,
    layoutFocusMap: layoutFocusMap,
    truncateToWidth: truncateToWidth,
    zoomAbout: zoomAbout,
    clampView: clampView,
    fitView: fitView,
    applyMapKey: applyMapKey,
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
    createBoardCache: createBoardCache,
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
