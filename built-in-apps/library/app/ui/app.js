(function () {
  "use strict";

  var Lib = window.LibraryLib;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");
  var TEXT = {
    zh: {
      title: "资料库",
      refresh: "刷新",
      searchPlaceholder: "搜索文件名、用途说明或任务…",
      kindAll: "全部类型",
      kindText: "文本",
      kindImage: "图片",
      kindPdf: "PDF",
      kindDocument: "文档",
      kindSheet: "表格",
      kindSlide: "演示文稿",
      kindOther: "其他",
      sinceAll: "全部时间",
      since24h: "最近 24 小时",
      since7d: "最近 7 天",
      since30d: "最近 30 天",
      sourceAll: "全部来源任务",
      sourceTask: "任务 #{id}",
      prev: "上一页",
      next: "下一页",
      loading: "加载中…",
      loadingPreview: "正在加载预览…",
      empty: "当前工作区还没有已登记的交付文件。任务成功交付文件后会出现在这里。",
      emptySearch: "没有符合筛选条件的文件。",
      indexFailed: "读取失败：{message}",
      retry: "重试",
      back: "返回",
      delivered: "交付时间",
      path: "路径",
      size: "大小",
      type: "类型",
      description: "用途说明",
      fallbackNote: "未填写用途说明，以下为任务摘要：{summary}",
      titleField: "标题",
      actor: "执行者",
      batch: "交付批次",
      task: "来源任务",
      openTask: "查看来源任务",
      saveKnowledge: "存入知识库",
      savedRequest: "已请求打开知识库导入：{name}",
      preview: "预览",
      currentFileNote: "预览的是当前文件，并非历史快照。",
      missing: "文件已从工作区移除或路径已变更。",
      tooLarge: "文件超过预览上限，可下载后查看。",
      unsupported: "该格式不支持内嵌预览。",
      metadataOnly: "该类型仅提供打开或下载。",
      truncated: "内容已截断。",
      imagePreview: "图片预览",
      deliveries: "同路径交付记录（{count}）",
      current: "当前查看",
      download: "下载",
      noteCurrent: "历史交付只记录来源信息，预览始终读取当前文件。",
      noAccess: "缺少 Library 访问凭据，请从启动台重新打开资料库。",
      previewTitle: "交付文件",
      open: "打开",
      minutesRefresh: "刷新失败：{message}（保留上次数据）",
      taskFiltered: "已筛选来源任务 #{id}",
    },
    en: {
      title: "Library",
      refresh: "Refresh",
      searchPlaceholder: "Search file name, purpose note or task…",
      kindAll: "All types",
      kindText: "Text",
      kindImage: "Image",
      kindPdf: "PDF",
      kindDocument: "Document",
      kindSheet: "Spreadsheet",
      kindSlide: "Presentation",
      kindOther: "Other",
      sinceAll: "All time",
      since24h: "Last 24 hours",
      since7d: "Last 7 days",
      since30d: "Last 30 days",
      sourceAll: "All source tasks",
      sourceTask: "Task #{id}",
      prev: "Previous",
      next: "Next",
      loading: "Loading…",
      loadingPreview: "Loading preview…",
      empty: "No delivered files recorded for this workspace yet. Files appear here after a task completes with deliverables.",
      emptySearch: "No files match the current filters.",
      indexFailed: "Could not read the library: {message}",
      retry: "Retry",
      back: "Back",
      delivered: "Delivered",
      path: "Path",
      size: "Size",
      type: "Type",
      description: "Purpose note",
      fallbackNote: "No purpose note was provided. Task summary: {summary}",
      titleField: "Title",
      actor: "Worker",
      batch: "Delivery batch",
      task: "Source task",
      openTask: "View source task",
      saveKnowledge: "Save to Knowledge",
      savedRequest: "Requested Knowledge import for {name}",
      preview: "Preview",
      currentFileNote: "Previewing the current file, not a historical snapshot.",
      missing: "The file was removed from the workspace or its path changed.",
      tooLarge: "The file exceeds the preview limit; download it to view.",
      unsupported: "This format does not support inline preview.",
      metadataOnly: "Metadata only for this type; open or download it instead.",
      truncated: "Content was truncated.",
      imagePreview: "Image preview",
      deliveries: "Deliveries of this path ({count})",
      current: "Current view",
      download: "Download",
      noteCurrent: "Historical deliveries keep source info only; preview always reads the current file.",
      noAccess: "Missing Library access capability. Reopen Library from the Launchpad.",
      previewTitle: "Delivered file",
      open: "Open",
      minutesRefresh: "Refresh failed: {message} (keeping last data)",
      taskFiltered: "Filtered to source task #{id}",
    },
  };

  function t(key, params) {
    var text = (TEXT[lang] && TEXT[lang][key]) || TEXT.en[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split("{" + name + "}").join(String(params[name]));
      });
    }
    return text;
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (key === "text") node.textContent = value == null ? "" : String(value);
        else if (key === "className") node.className = value;
        else if (key === "onClick") node.addEventListener("click", value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else if (key === "hidden") node.hidden = Boolean(value);
        else if (key === "selected") node.selected = Boolean(value);
        else if (key === "value") node.value = value == null ? "" : String(value);
        else if (value !== undefined && value !== null) node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function clear(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
    return node;
  }

  var access = Lib.parseAccessHash(window.location.hash, "libraryAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "library");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var state = {
    items: [],
    sources: [],
    total: 0,
    offset: 0,
    limit: 30,
    hasMore: false,
    search: "",
    kind: "",
    since: "",
    taskId: "",
    selectedId: null,
    preview: null,
    previewError: "",
    view: Lib.createLibraryViewState(),
    focusSeq: 0,
    focusStopped: false,
    parentOrigin: "",
    active: false,
    pendingTask: null,
    pendingKnowledge: null,
    loading: false,
  };

  function api(method, path, query) {
    if (!access) return Promise.reject({ code: "UNAUTHORIZED", message: t("noAccess") });
    var url = apiBase + path + Lib.buildQuery(query || {});
    return fetch(url, {
      method: method,
      headers: { "x-library-access": access },
      cache: "no-store",
    }).then(function (response) {
      return response.text().then(function (text) {
        var data = null;
        try {
          data = text ? JSON.parse(text) : null;
        } catch (error) {
          data = null;
        }
        if (!response.ok) {
          throw {
            status: response.status,
            code: (data && data.code) || "HTTP_" + response.status,
            message: (data && data.message) || response.statusText || "Request failed",
          };
        }
        return data;
      });
    });
  }

  function showError(message) {
    var node = byId("library-error");
    node.textContent = message || "";
    node.hidden = !message;
  }

  function status(message) {
    var node = byId("library-status");
    node.textContent = message || "";
    node.hidden = !message;
  }

  function applyLabels() {
    document.title = t("title");
    byId("library-title").textContent = t("title");
    byId("refresh-btn").textContent = t("refresh");
    byId("search-input").placeholder = t("searchPlaceholder");
    byId("prev-btn").textContent = t("prev");
    byId("next-btn").textContent = t("next");
    byId("back-btn").textContent = t("back");
    fillSelect(byId("kind-filter"), [
      ["", "kindAll"], ["text", "kindText"], ["image", "kindImage"], ["pdf", "kindPdf"],
      ["document", "kindDocument"], ["sheet", "kindSheet"], ["slide", "kindSlide"], ["other", "kindOther"],
    ], state.kind);
    fillSelect(byId("since-filter"), [
      ["", "sinceAll"], ["24h", "since24h"], ["7d", "since7d"], ["30d", "since30d"],
    ], state.since);
    renderSourceFilter();
  }

  function fillSelect(node, entries, selected) {
    clear(node);
    entries.forEach(function (entry) {
      var option = el("option", { value: entry[0], text: t(entry[1]) });
      if (entry[0] === selected) option.selected = true;
      node.appendChild(option);
    });
  }

  function renderSourceFilter() {
    var node = byId("source-filter");
    clear(node);
    var all = el("option", { value: "", text: t("sourceAll") });
    if (!state.taskId) all.selected = true;
    node.appendChild(all);
    state.sources.forEach(function (source) {
      var label = t("sourceTask", { id: source.taskId });
      if (source.title) label += " · " + source.title;
      var option = el("option", { value: String(source.taskId), text: label });
      if (String(source.taskId) === String(state.taskId)) option.selected = true;
      node.appendChild(option);
    });
    if (state.taskId && !state.sources.some(function (source) { return String(source.taskId) === String(state.taskId); })) {
      var extra = el("option", { value: String(state.taskId), text: t("sourceTask", { id: state.taskId }) });
      extra.selected = true;
      node.appendChild(extra);
    }
  }

  function applyLayout() {
    var width = window.innerWidth || document.documentElement.clientWidth || 0;
    state.view = Lib.updateLibraryLayout(state.view, width);
    var columns = byId("library-columns");
    columns.dataset.mobile = state.view.mobile ? "true" : "false";
    columns.dataset.pane = state.view.pane;
    var listCol = byId("list-col");
    if (listCol && Math.abs(listCol.scrollTop - state.view.listScroll) > 1) {
      listCol.scrollTop = state.view.listScroll;
    }
    var detailCol = byId("detail-col");
    if (detailCol && Math.abs(detailCol.scrollTop - state.view.detailScroll) > 1) {
      detailCol.scrollTop = state.view.detailScroll;
    }
  }

  function loadList() {
    state.loading = true;
    showError("");
    var list = clear(byId("artifact-list"));
    list.appendChild(el("div", { className: "library-muted", text: t("loading") }));
    return api("GET", "/artifacts", Lib.filterParams({
      offset: state.offset,
      limit: state.limit,
      search: state.search,
      kind: state.kind,
      since: state.since,
      taskId: state.taskId,
    })).then(function (data) {
      state.loading = false;
      state.items = (data && data.items) || [];
      state.total = Number((data && data.total) || 0);
      state.hasMore = Boolean(data && data.hasMore);
      state.sources = (data && data.sources) || [];
      renderSourceFilter();
      renderList();
    }).catch(function (error) {
      state.loading = false;
      var message = t("indexFailed", { message: Lib.errorMessage(error) });
      showError(message);
      list.textContent = "";
      list.appendChild(el("div", { className: "library-row" }, [
        el("span", { className: "library-muted", text: message }),
        el("button", { className: "library-btn", type: "button", text: t("retry"), onClick: function () { void loadList(); } }),
      ]));
    });
  }

  function renderList() {
    var list = clear(byId("artifact-list"));
    if (state.items.length === 0) {
      var text = state.search || state.kind || state.since || state.taskId ? t("emptySearch") : t("empty");
      list.appendChild(el("div", { className: "library-muted", text: text }));
    }
    state.items.forEach(function (item) {
      var desc = item.description || "";
      var fallback = !desc && item.source ? t("fallbackNote", { summary: item.source }) : "";
      var pills = el("div", { className: "library-pills" }, [
        el("span", { className: "library-pill", text: item.type || "" }),
        el("span", { className: "library-pill", text: t("sourceTask", { id: item.taskId }) }),
        item.deliveryCount > 1 ? el("span", { className: "library-pill", text: "×" + item.deliveryCount }) : null,
      ]);
      var button = el("button", {
        type: "button",
        className: "library-item",
        "aria-selected": item.id === state.view.selectedId ? "true" : "false",
        onClick: function () { void selectItem(item.id); },
      }, [
        el("span", { className: "library-item-name", text: item.filename || item.path || "" }),
        desc ? el("span", { className: "library-muted", text: desc }) : null,
        fallback ? el("span", { className: "library-muted", text: fallback }) : null,
        pills,
        el("span", { className: "library-muted", text: Lib.formatTime(item.deliveredAt) }),
      ]);
      list.appendChild(button);
    });
    byId("page-label").textContent = state.total === 0
      ? "0 / 0"
      : (state.offset + 1) + "–" + (state.offset + state.items.length) + " / " + state.total;
    byId("prev-btn").disabled = state.offset <= 0;
    byId("next-btn").disabled = !state.hasMore;
    applyLayout();
  }

  function selectItem(id) {
    state.view = Lib.selectLibraryItem(state.view, id);
    state.selectedId = id;
    state.preview = null;
    state.previewError = "";
    renderList();
    applyLayout();
    showError("");
    var box = clear(byId("detail-box"));
    box.appendChild(el("div", { className: "library-muted", text: t("loadingPreview") }));
    return api("GET", "/artifacts/" + encodeURIComponent(id) + "/preview")
      .then(function (data) {
        state.preview = data;
        renderPreview();
      })
      .catch(function (error) {
        state.previewError = Lib.errorMessage(error);
        box.textContent = "";
        box.appendChild(el("div", { className: "library-row" }, [
          el("span", { className: "library-muted", text: t("indexFailed", { message: state.previewError }) }),
          el("button", { className: "library-btn", type: "button", text: t("retry"), onClick: function () { void selectItem(id); } }),
        ]));
      });
  }

  function postOpenTask(taskId) {
    var message = { type: "xgrass.openTaskPreview", taskId: taskId };
    if (window.parent && window.parent !== window) {
      if (!state.parentOrigin) {
        state.pendingTask = taskId;
        return;
      }
      try { window.parent.postMessage(message, state.parentOrigin); } catch (error) { /* ignore */ }
    }
    var native = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (native && typeof native.postMessage === "function") {
      try { native.postMessage(JSON.stringify(message)); } catch (error) { /* ignore */ }
    }
  }

  function requestSaveToKnowledge(artifact) {
    var payload = {
      type: "xgrass.openKnowledgeImport",
      artifactId: artifact.id,
      filename: artifact.filename || artifact.path || "",
      taskId: artifact.taskId,
    };
    try {
      window.localStorage.setItem("xgrass.knowledgePendingArtifact", JSON.stringify(payload));
    } catch (error) { /* storage unavailable */ }
    if (window.parent && window.parent !== window) {
      if (state.parentOrigin) {
        try { window.parent.postMessage(payload, state.parentOrigin); } catch (error) { /* ignore */ }
      } else {
        state.pendingKnowledge = payload;
      }
    }
    var native = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (native && typeof native.postMessage === "function") {
      try { native.postMessage(JSON.stringify(payload)); } catch (error) { /* ignore */ }
    }
    status(t("savedRequest", { name: artifact.filename || artifact.path || "" }));
  }

  function downloadArtifact(artifact) {
    status(t("loading"));
    api("GET", "/artifacts/" + encodeURIComponent(artifact.id) + "/download")
      .then(function (data) {
        var bytes = Lib.decodeBase64ToBytes(data.base64 || "");
        var blob = new Blob([bytes], { type: data.mime || "application/octet-stream" });
        var url = URL.createObjectURL(blob);
        var link = el("a", { href: url, download: data.filename || artifact.filename || "file" });
        document.body.appendChild(link);
        link.click();
        link.remove();
        window.setTimeout(function () { URL.revokeObjectURL(url); }, 15000);
        status("");
      })
      .catch(function (error) {
        status("");
        showError(Lib.errorMessage(error));
      });
  }

  function renderPreview() {
    var data = state.preview;
    var box = clear(byId("detail-box"));
    if (!data) return;
    box.appendChild(el("h3", { text: data.filename || data.path || "" }));
    if (data.description) {
      box.appendChild(el("div", { className: "library-muted", text: data.description }));
    } else if (data.source || data.title) {
      box.appendChild(el("div", { className: "library-note", text: t("fallbackNote", { summary: data.source || data.title }) }));
    }
    var info = el("ul", { className: "library-kv" });
    info.appendChild(el("li", { text: t("path") + ": " + (data.path || "") }));
    info.appendChild(el("li", { text: t("type") + ": " + (data.type || "") }));
    if (data.size !== undefined) info.appendChild(el("li", { text: t("size") + ": " + Lib.formatBytes(data.size) }));
    info.appendChild(el("li", { text: t("task") + ": #" + String(data.taskId) + (data.title ? " · " + data.title : "") }));
    info.appendChild(el("li", { text: t("delivered") + ": " + Lib.formatTime(data.deliveredAt) }));
    if (data.batch || data.deliveryId) info.appendChild(el("li", { text: t("batch") + ": " + (data.deliveryId || data.batch) }));
    if (data.actor) info.appendChild(el("li", { text: t("actor") + ": " + data.actor }));
    box.appendChild(info);

    box.appendChild(el("div", { className: "library-note", text: t("currentFileNote") }));
    box.appendChild(el("div", { className: "library-row" }, [
      el("button", {
        className: "library-btn library-btn-primary",
        type: "button",
        text: t("openTask"),
        onClick: function () { postOpenTask(data.taskId); },
      }),
      el("button", {
        className: "library-btn",
        type: "button",
        text: t("saveKnowledge"),
        onClick: function () { requestSaveToKnowledge(data); },
      }),
      el("button", {
        className: "library-btn",
        type: "button",
        text: t("download"),
        onClick: function () { downloadArtifact(data); },
      }),
    ]));

    var previewBox = el("div", { className: "library-detail" });
    if (data.status === "missing") {
      previewBox.appendChild(el("div", { className: "library-note", text: t("missing") }));
    } else if (data.status === "too_large") {
      previewBox.appendChild(el("div", { className: "library-note", text: t("tooLarge") }));
    } else if (data.status === "unsupported") {
      previewBox.appendChild(el("div", { className: "library-note", text: t("unsupported") }));
    } else if (data.kind === "text") {
      if (data.truncated) previewBox.appendChild(el("div", { className: "library-note", text: t("truncated") }));
      previewBox.appendChild(el("pre", { className: "library-preview-text", text: data.text || "" }));
    } else if (data.kind === "image" && Lib.isAllowedImageMime(data.mime) && typeof data.base64 === "string") {
      previewBox.appendChild(el("img", {
        className: "library-preview-image",
        alt: data.filename || t("imagePreview"),
        src: "data:" + data.mime + ";base64," + data.base64,
      }));
      previewBox.appendChild(el("div", { className: "library-muted", text: String(data.width) + " × " + String(data.height) }));
    } else {
      previewBox.appendChild(el("div", { className: "library-note", text: t("metadataOnly") }));
    }
    box.appendChild(previewBox);

    var deliveries = Array.isArray(data.deliveries) ? data.deliveries : [];
    if (deliveries.length > 0) {
      var section = el("details", { className: "library-deliveries" });
      section.appendChild(el("summary", { text: t("deliveries", { count: deliveries.length }) }));
      section.appendChild(el("div", { className: "library-muted", text: t("noteCurrent") }));
      deliveries.forEach(function (entry) {
        section.appendChild(el("div", {
          className: "library-delivery",
          "data-current": entry.current ? "true" : "false",
        }, [
          el("div", { className: "library-row" }, [
            el("strong", { text: t("sourceTask", { id: entry.taskId }) }),
            entry.current ? el("span", { className: "library-pill", text: t("current") }) : null,
          ]),
          el("div", { className: "library-muted", text: Lib.formatTime(entry.deliveredAt) }),
          entry.title ? el("div", { text: entry.title }) : null,
          entry.description ? el("div", { className: "library-muted", text: entry.description }) : null,
          el("div", { className: "library-muted", text: (entry.deliveryId || "") }),
        ]));
      });
      box.appendChild(section);
    }
  }

  function wireScroll() {
    ["list-col", "detail-col"].forEach(function (id) {
      var node = byId(id);
      if (!node) return;
      node.addEventListener("scroll", function () {
        state.view = Lib.libraryWithScroll(state.view, byId("list-col").scrollTop, byId("detail-col").scrollTop);
      }, { passive: true });
    });
  }

  function handleFocusIntent(intent) {
    if (!intent || typeof intent !== "object") return;
    if (intent.kind === "task") {
      var id = Lib.buildQuery({ taskId: intent.id });
      if (id) {
        state.taskId = String(intent.id);
        state.offset = 0;
        status(t("taskFiltered", { id: intent.id }));
        renderSourceFilter();
        void loadList();
      }
    } else if (intent.kind === "artifact" && intent.id) {
      void selectItem(intent.id);
    } else if (intent.kind === "app") {
      status("");
    }
  }

  function pollFocus() {
    if (!access || state.focusStopped) return;
    fetch(focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 }), {
      method: "GET",
      headers: { "x-library-access": access },
      cache: "no-store",
    })
      .then(function (response) {
        if (!response.ok) throw new Error("focus poll failed");
        return response.json();
      })
      .then(function (data) {
        var intent = data && data.intent;
        if (intent && typeof intent.seq === "number" && intent.seq > state.focusSeq) {
          state.focusSeq = intent.seq;
          handleFocusIntent(intent);
        }
      })
      .catch(function () {})
      .finally(function () {
        if (!state.focusStopped) window.setTimeout(pollFocus, 400);
      });
  }

  function onMessage(event) {
    if (!window.parent || window.parent === window || event.source !== window.parent) return;
    if (!state.parentOrigin && event.origin && event.origin !== "null") state.parentOrigin = event.origin;
    var data = event.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "xgrass.tasksActive" || data.type === "xgrass.libraryActive") {
      if (state.parentOrigin && event.origin !== state.parentOrigin) return;
      state.active = Boolean(data.active);
      if (state.active && state.pendingTask) {
        var taskId = state.pendingTask;
        state.pendingTask = null;
        postOpenTask(taskId);
      }
      if (state.active && state.pendingKnowledge) {
        var payload = state.pendingKnowledge;
        state.pendingKnowledge = null;
        if (state.parentOrigin) {
          try { window.parent.postMessage(payload, state.parentOrigin); } catch (error) { /* ignore */ }
        }
      }
      return;
    }
    if (data.type === "xgrass.openLibraryTask") {
      if (state.parentOrigin && event.origin !== state.parentOrigin) return;
      var id = Number(data.taskId);
      if (Number.isSafeInteger(id) && id > 0) {
        state.taskId = String(id);
        state.offset = 0;
        status(t("taskFiltered", { id: id }));
        renderSourceFilter();
        void loadList();
      }
    }
  }

  function setupNativeBridge() {
    if (window.parent !== window) return;
    var bridge = window.xgrassTasksNative || window.xgrassLibraryNative;
    if (!bridge || typeof bridge.postMessage !== "function") return;
    try {
      bridge.onmessage = function (event) {
        var data = event && event.data;
        if (typeof data === "string") {
          try { data = JSON.parse(data); } catch (error) { return; }
        }
        if (!data || typeof data !== "object") return;
        if (data.type === "xgrass.tasksActive" || data.type === "xgrass.libraryActive") {
          state.active = Boolean(data.active);
        }
        if (data.type === "xgrass.openLibraryTask") {
          var nativeTaskId = Number(data.taskId);
          if (Number.isSafeInteger(nativeTaskId) && nativeTaskId > 0) {
            state.taskId = String(nativeTaskId);
            state.offset = 0;
            status(t("taskFiltered", { id: nativeTaskId }));
            renderSourceFilter();
            void loadList();
          }
        }
      };
      bridge.postMessage(JSON.stringify({ type: "xgrass.tasksReady" }));
    } catch (error) { /* ignore */ }
  }

  // Re-render every visible string after the host locale changes (live, no reload).
  function relocalize() {
    applyLabels();
    renderList();
    if (state.preview) renderPreview();
  }

  // Follow host locale / theme / palette / font size live (read-only).
  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      relocalize();
    });
    Theme.start();
  }

  function init() {
    startTheme();
    applyLabels();
    setupNativeBridge();
    wireScroll();
    window.addEventListener("resize", applyLayout);
    window.addEventListener("orientationchange", applyLayout);
    window.addEventListener("message", onMessage);
    byId("refresh-btn").addEventListener("click", function () { void loadList(); });
    byId("search-input").addEventListener("input", function (event) {
      state.search = event.target.value.trim();
      state.offset = 0;
      void loadList();
    });
    byId("kind-filter").addEventListener("change", function (event) {
      state.kind = event.target.value;
      state.offset = 0;
      void loadList();
    });
    byId("since-filter").addEventListener("change", function (event) {
      state.since = event.target.value;
      state.offset = 0;
      void loadList();
    });
    byId("source-filter").addEventListener("change", function (event) {
      state.taskId = event.target.value;
      state.offset = 0;
      void loadList();
    });
    byId("prev-btn").addEventListener("click", function () {
      state.offset = Math.max(0, state.offset - state.limit);
      void loadList();
    });
    byId("next-btn").addEventListener("click", function () {
      if (!state.hasMore) return;
      state.offset += state.limit;
      void loadList();
    });
    byId("back-btn").addEventListener("click", function () {
      state.view = Lib.libraryBack(state.view);
      applyLayout();
    });
    if (!access) {
      showError(t("noAccess"));
      return;
    }
    try {
      var pending = window.localStorage.getItem("xgrass.libraryPendingTask");
      if (pending && /^[1-9][0-9]*$/.test(pending)) {
        window.localStorage.removeItem("xgrass.libraryPendingTask");
        state.taskId = pending;
        status(t("taskFiltered", { id: pending }));
      }
    } catch (error) { /* storage unavailable */ }
    void loadList();
    pollFocus();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
