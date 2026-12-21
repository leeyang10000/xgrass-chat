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
    retrying: "running",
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

  function filterSnapshot(snapshot, query) {
    var source = normalizeSnapshot(snapshot);
    var needle = String(query == null ? "" : query).trim().toLowerCase();
    if (!needle) {
      return {
        classes: source.classes.slice(),
        subAgents: source.subAgents.slice(),
        tasks: source.tasks.slice(),
      };
    }
    var subNames = {};
    source.subAgents.forEach(function (sub) {
      subNames[String(sub.id)] = typeof sub.name === "string" ? sub.name : "";
    });
    var tasks = source.tasks.filter(function (task) {
      var name = Object.prototype.hasOwnProperty.call(subNames, String(task.subAgentId))
        ? subNames[String(task.subAgentId)]
        : "";
      var haystack = (taskText(task) + "\n" + subAgentName({ subAgents: source.subAgents }, task) + "\n" + name).toLowerCase();
      return haystack.indexOf(needle) !== -1;
    });
    return {
      classes: source.classes.slice(),
      subAgents: source.subAgents.slice(),
      tasks: tasks,
    };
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
    for (var i = 0; i < list.length; i += 1) {
      var item = list[i];
      if (item && item.status === "completed") completed += 1;
    }
    return { completed: completed, total: list.length };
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
