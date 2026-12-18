(function () {
  "use strict";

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
      return "Worker activity: " + latest.server + "/" + latest.tool + " (" + active.length + " active)";
    }
    if (lastActivity) {
      return "Last worker action: " + lastActivity.server + "/" + lastActivity.tool + " " + lastActivity.phase;
    }
    return "";
  }

  function renderStatus() {
    statusEl.textContent = activitySummary();
  }

  function render() {
    revisionEl.textContent = "rev " + state.revision;
    listEl.textContent = "";
    for (var i = 0; i < state.tasks.length; i += 1) {
      (function (task) {
        var row = document.createElement("li");
        row.dataset.done = task.done ? "true" : "false";
        var checkbox = document.createElement("input");
        checkbox.type = "checkbox";
        checkbox.checked = Boolean(task.done);
        checkbox.title = "Toggle done";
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
        setError("Could not load tasks: " + error.message);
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
        setError("Could not add task: " + error.message);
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
        setError("Could not update task: " + error.message);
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
  });

  fetchTasks();
  connectActivity();
})();
