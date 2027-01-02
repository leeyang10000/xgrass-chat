(function () {
  "use strict";

  var COPY = {
    zh: {
      title: "任务",
      add: "添加",
      placeholder: "新任务标题",
      revision: "版本 {n}",
      toggle: "标记完成",
      workerActive: "Worker 活动：{server}/{tool}（{count} 个进行中）",
      workerLast: "上次 Worker 操作：{server}/{tool} {phase}",
      loadFailed: "无法加载任务：{reason}",
      addFailed: "无法添加任务：{reason}",
      updateFailed: "无法更新任务：{reason}",
    },
    en: {
      title: "Tasks",
      add: "Add",
      placeholder: "New task title",
      revision: "rev {n}",
      toggle: "Toggle done",
      workerActive: "Worker activity: {server}/{tool} ({count} active)",
      workerLast: "Last worker action: {server}/{tool} {phase}",
      loadFailed: "Could not load tasks: {reason}",
      addFailed: "Could not add task: {reason}",
      updateFailed: "Could not update task: {reason}",
    },
  };
  var locale = "zh";
  var settingsSource = null;

  function t(key, params) {
    var table = COPY[locale] || COPY.zh;
    var text = table[key] || COPY.zh[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  function applyLocale(next) {
    locale = next === "en" ? "en" : "zh";
    document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
    document.title = t("title");
    var nodes = document.querySelectorAll("[data-i18n]");
    for (var i = 0; i < nodes.length; i += 1) {
      nodes[i].textContent = t(nodes[i].getAttribute("data-i18n"));
    }
    nodes = document.querySelectorAll("[data-i18n-ph]");
    for (i = 0; i < nodes.length; i += 1) {
      nodes[i].setAttribute("placeholder", t(nodes[i].getAttribute("data-i18n-ph")));
    }
    render();
    renderStatus();
  }

  var form = document.getElementById("create-form");
  var titleInput = document.getElementById("title");
  var listEl = document.getElementById("tasks");
  var revisionEl = document.getElementById("revision");
  var statusEl = document.getElementById("status");
  var errorEl = document.getElementById("error");

  var state = { revision: 0, tasks: [] };
  var requestSeq = 0;
  var appliedSeq = 0;
  var refetchTimer = null;
  var activitySource = null;
  var connectedAt = 0;
  var seenActivity = {};
  var calls = {};
  var lastActivity = null;
  var disposed = false;

  function setError(message) {
    errorEl.textContent = message || "";
  }

  function activitySummary() {
    var active = Object.keys(calls);
    if (active.length > 0) {
      var latest = calls[active[active.length - 1]];
      return t("workerActive", {
        server: latest.server,
        tool: latest.tool,
        count: active.length,
      });
    }
    if (lastActivity) {
      return t("workerLast", {
        server: lastActivity.server,
        tool: lastActivity.tool,
        phase: lastActivity.phase,
      });
    }
    return "";
  }

  function renderStatus() {
    statusEl.textContent = activitySummary();
  }

  function render() {
    revisionEl.textContent = t("revision", { n: state.revision });
    listEl.textContent = "";
    for (var i = 0; i < state.tasks.length; i += 1) {
      (function (task) {
        var row = document.createElement("li");
        row.dataset.done = task.done ? "true" : "false";
        var checkbox = document.createElement("input");
        checkbox.type = "checkbox";
        checkbox.checked = Boolean(task.done);
        checkbox.title = t("toggle");
        checkbox.addEventListener("change", function () {
          toggleTask(task.id, checkbox.checked, task);
        });
        var title = document.createElement("span");
        title.className = "task-title";
        title.textContent = task.title;
        var id = document.createElement("span");
        id.className = "task-id";
        id.textContent = task.id;
        row.appendChild(checkbox);
        row.appendChild(title);
        row.appendChild(id);
        listEl.appendChild(row);
      })(state.tasks[i]);
    }
  }

  function applySnapshot(payload, seq) {
    // Ignore stale responses so a slower older read can never overwrite a
    // newer revision.
    if (seq < appliedSeq) return;
    appliedSeq = seq;
    state = {
      revision: Number(payload.revision) || 0,
      tasks: Array.isArray(payload.tasks) ? payload.tasks : [],
    };
    render();
  }

  function fetchTasks() {
    var seq = ++requestSeq;
    return fetch("/api/tasks", { cache: "no-store" })
      .then(function (response) {
        if (!response.ok) throw new Error("HTTP " + response.status);
        return response.json();
      })
      .then(function (payload) {
        if (disposed) return;
        applySnapshot(payload, seq);
      })
      .catch(function (error) {
        if (disposed) return;
        setError(t("loadFailed", { reason: error.message }));
      });
  }

  function scheduleRefetch() {
    if (refetchTimer) return;
    refetchTimer = window.setTimeout(function () {
      refetchTimer = null;
      fetchTasks();
    }, 40);
  }

  form.addEventListener("submit", function (event) {
    event.preventDefault();
    var title = titleInput.value.trim();
    if (!title) return;
    setError("");
    var id = "ui-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 8);
    fetch("/api/tasks", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ id: id, title: title }),
    })
      .then(function (response) {
        return response.json().then(function (body) {
          if (!response.ok) {
            throw new Error((body.error && body.error.message) || "request failed");
          }
          return body;
        });
      })
      .then(function (payload) {
        titleInput.value = "";
        // Commit only after the write succeeded; re-read the authoritative
        // state instead of trusting an optimistic local list.
        return fetchTasks().then(function () {
          if (payload && payload.task) setError("");
        });
      })
      .catch(function (error) {
        setError(t("addFailed", { reason: error.message }));
        fetchTasks();
      });
  });

  function toggleTask(id, done, previousTask) {
    setError("");
    // Optimistic local flip; roll back to the authoritative snapshot if the
    // write fails, then re-read.
    state.tasks = state.tasks.map(function (task) {
      return task.id === id ? Object.assign({}, task, { done: done }) : task;
    });
    render();
    fetch("/api/tasks/" + encodeURIComponent(id), {
      method: "PATCH",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ done: done, expectedRevision: state.revision }),
    })
      .then(function (response) {
        return response.json().then(function (body) {
          if (!response.ok) {
            throw new Error((body.error && body.error.message) || "request failed");
          }
          return body;
        });
      })
      .then(function () {
        return fetchTasks();
      })
      .catch(function (error) {
        setError(t("updateFailed", { reason: error.message }));
        state.tasks = state.tasks.map(function (task) {
          return task.id === id && previousTask ? previousTask : task;
        });
        render();
        fetchTasks();
      });
  }

  function recordSeen(id) {
    if (!id) return false;
    if (seenActivity[id]) return true;
    seenActivity[id] = true;
    return false;
  }

  function handleActivity(event, replay) {
    if (!event || typeof event !== "object") return;
    if (event.phase === "started") {
      calls[event.callId] = event;
    } else {
      delete calls[event.callId];
      lastActivity = event;
    }
    renderStatus();
    // Activity is a change notification only; business data is always read
    // from the authoritative API. Replayed events restore display state and
    // never execute commands.
    if (!replay || event.phase !== "started") scheduleRefetch();
  }

  function connectHostLocale() {
    if (typeof EventSource === "undefined") return;
    fetch("/host/settings", { cache: "no-store" })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (settings) {
        if (settings) applyLocale(settings.locale);
      })
      .catch(function () { /* SSE delivers the snapshot when available */ });
    settingsSource = new EventSource("/host/settings/events");
    settingsSource.addEventListener("settings", function (frame) {
      try {
        applyLocale(JSON.parse(frame.data).locale);
      } catch (_error) {
        /* ignore */
      }
    });
  }

  function connectActivity() {
    if (typeof EventSource === "undefined") return;
    activitySource = new EventSource("/host/activity/events");
    activitySource.onopen = function () {
      connectedAt = Date.now();
      // Also re-read after any reconnect so missed changes are picked up.
      fetchTasks();
    };
    activitySource.addEventListener("snapshot", function (frame) {
      var data;
      try {
        data = JSON.parse(frame.data);
      } catch (_error) {
        return;
      }
      var events = Array.isArray(data.events) ? data.events : [];
      calls = {};
      for (var i = 0; i < events.length; i += 1) {
        var item = events[i];
        if (!item) continue;
        var id =
          typeof data.generation === "number" && typeof item.seq === "number"
            ? data.generation + ":" + item.seq
            : "";
        if (recordSeen(id)) continue;
        if (item.phase === "started") {
          calls[item.callId] = item;
        } else {
          lastActivity = item;
        }
      }
      renderStatus();
    });
    activitySource.addEventListener("activity", function (frame) {
      var event;
      try {
        event = JSON.parse(frame.data);
      } catch (_error) {
        return;
      }
      if (recordSeen(frame.lastEventId || "")) return;
      var replay =
        connectedAt > 0 &&
        typeof event.ts === "number" &&
        event.ts < connectedAt - 250;
      handleActivity(event, replay);
    });
    activitySource.onerror = function () {
      // EventSource reconnects automatically and sends Last-Event-ID.
    };
  }

  document.addEventListener("visibilitychange", function () {
    if (!document.hidden) fetchTasks();
  });

  window.addEventListener("beforeunload", function () {
    disposed = true;
    if (refetchTimer) {
      window.clearTimeout(refetchTimer);
      refetchTimer = null;
    }
    if (activitySource) {
      try {
        activitySource.close();
      } catch (_error) {
        // ignore
      }
    }
    if (settingsSource) {
      try {
        settingsSource.close();
      } catch (_error) {
        // ignore
      }
    }
  });

  applyLocale(locale);
  fetchTasks();
  connectHostLocale();
  connectActivity();
})();
