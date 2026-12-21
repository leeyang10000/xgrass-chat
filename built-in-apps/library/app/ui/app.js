(function () {
  "use strict";

  var Lib = window.LibraryLib;
  var lang = (navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
  var TEXT = {
    zh: {
      title: "资料库",
      tabKb: "知识库",
      tabArtifacts: "任务产物",
      search: "搜索",
      searchPlaceholder: "搜索知识库（关键词）…",
      refresh: "刷新",
      prev: "上一页",
      next: "下一页",
      importTitle: "从工作区导入文档",
      importPath: "工作区相对路径（PDF/MD/TXT/DOCX/PPTX）",
      importName: "显示名称（可选）",
      importMeta: "元数据 JSON（可选）",
      import: "导入并索引",
      schemaTitle: "元数据字段 Schema",
      schemaHint: "保存会裁剪不符合新 schema 的已有元数据值；出现裁剪时会先要求确认。",
      schemaSave: "保存 Schema",
      schemaConfirm: "保存后将从 {count} 处元数据裁剪无效字段。继续保存吗？",
      schemaSaved: "Schema 已保存。",
      loading: "加载中…",
      loadingDocs: "正在加载知识库…",
      loadingPreview: "正在加载预览…",
      emptyDocs: "知识库还没有文档。可在下方按工作区相对路径导入。",
      emptySearch: "没有匹配的文档。",
      emptyArtifacts: "当前工作区还没有已登记的任务产物。只有上线后成功完成并交付文件的任务会被记录。",
      retry: "重试",
      pages: "页",
      structure: "查看结构",
      pagesAction: "读取页面",
      pagesSpecPlaceholder: "页码，例如 1-3,7",
      metadata: "元数据",
      metadataSave: "保存元数据",
      metadataSaved: "元数据已保存。",
      reindexPath: "重索引来源（工作区相对路径；历史/归档记录需重新选择文件）",
      reindex: "重新索引",
      delete: "删除文档",
      deleteConfirm: "删除知识库记录“{name}”？只删除索引记录，不会删除源文件。",
      deleted: "已删除记录。",
      imported: "文档已导入：{name}",
      reindexed: "重新索引完成：{name}",
      noSource: "该记录没有可读的工作区来源；请填写工作区相对路径后重新索引。",
      id: "ID",
      description: "描述",
      created: "创建时间",
      source: "来源",
      taskFilter: "任务 ID",
      taskFilterPlaceholder: "按任务 ID 筛选（可选）",
      task: "任务",
      delivered: "交付时间",
      path: "路径",
      preview: "产物预览",
      selectArtifact: "从左侧选择一个产物预览。",
      missing: "文件已缺失或被移走。",
      tooLarge: "内容超过预览上限，仅显示元数据。",
      unsupported: "不支持的预览格式，仅显示元数据。",
      truncated: "内容已截断。",
      imagePreview: "图片预览",
      metadataOnly: "该类型仅显示元数据。",
      noAccess: "缺少 Library 访问凭据，请从启动台重新打开 Library。",
      back: "返回",
      invalidWorkspacePath: "请输入节点工作区内的相对路径（不能是绝对路径、URL 或包含 ..）。",
      unknownTask: "未指定任务",
      docId: "文档 ID",
      metaInvalid: "元数据必须是 JSON 对象。",
      schemaInvalid: "Schema 必须是 JSON 对象，字段形如 {\"name\":{\"type\":\"string\"}}。",
    },
    en: {
      title: "Library",
      tabKb: "Knowledge Base",
      tabArtifacts: "Task Artifacts",
      search: "Search",
      searchPlaceholder: "Search knowledge base (keywords)…",
      refresh: "Refresh",
      prev: "Previous",
      next: "Next",
      importTitle: "Import a workspace document",
      importPath: "Workspace-relative path (PDF/MD/TXT/DOCX/PPTX)",
      importName: "Display name (optional)",
      importMeta: "Metadata JSON (optional)",
      import: "Import and index",
      schemaTitle: "Metadata field schema",
      schemaHint: "Saving prunes existing metadata that no longer matches the schema; pruning asks for confirmation first.",
      schemaSave: "Save schema",
      schemaConfirm: "Saving will prune invalid values from {count} metadata entries. Continue?",
      schemaSaved: "Schema saved.",
      loading: "Loading…",
      loadingDocs: "Loading knowledge base…",
      loadingPreview: "Loading preview…",
      emptyDocs: "The knowledge base has no documents yet. Import a workspace-relative file below.",
      emptySearch: "No matching documents.",
      emptyArtifacts: "No delivered artifacts recorded for this workspace yet. Only tasks completed after this feature shipped are recorded.",
      retry: "Retry",
      pages: "pages",
      structure: "View structure",
      pagesAction: "Read pages",
      pagesSpecPlaceholder: "Pages, e.g. 1-3,7",
      metadata: "Metadata",
      metadataSave: "Save metadata",
      metadataSaved: "Metadata saved.",
      reindexPath: "Reindex source (workspace-relative path; historical/archived records require selecting a file)",
      reindex: "Reindex",
      delete: "Delete document",
      deleteConfirm: "Delete knowledge-base record \"{name}\"? Only the index record is removed; source files are untouched.",
      deleted: "Record deleted.",
      imported: "Document imported: {name}",
      reindexed: "Reindex complete: {name}",
      noSource: "This record has no readable workspace source; enter a workspace-relative path to reindex.",
      id: "ID",
      description: "Description",
      created: "Created",
      source: "Source",
      taskFilter: "Task ID",
      taskFilterPlaceholder: "Filter by task id (optional)",
      task: "Task",
      delivered: "Delivered",
      path: "Path",
      preview: "Artifact preview",
      selectArtifact: "Select an artifact on the left to preview it.",
      missing: "The file is missing or was moved.",
      tooLarge: "Content exceeds the preview limit; metadata only.",
      unsupported: "Unsupported preview format; metadata only.",
      truncated: "Content was truncated.",
      imagePreview: "Image preview",
      metadataOnly: "Metadata only for this type.",
      noAccess: "Missing Library access capability. Reopen Library from the Launchpad.",
      back: "Back",
      invalidWorkspacePath: "Enter a relative path inside the node workspace (no absolute path, URL or ..).",
      unknownTask: "No task",
      docId: "Document ID",
      metaInvalid: "Metadata must be a JSON object.",
      schemaInvalid: "Schema must be a JSON object shaped like {\"name\":{\"type\":\"string\"}}.",
    },
  };
  function t(key, params) {
    var text = (TEXT[lang] && TEXT[lang][key]) || TEXT.en[key] || key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.replace("{" + name + "}", String(params[name]));
      });
    }
    return text;
  }

  var access = Lib.parseAccessHash(window.location.hash, "libraryAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "library");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var state = {
    tab: "kb",
    kbOffset: 0,
    kbLimit: 10,
    kbTotal: 0,
    kbHasMore: false,
    kbQuery: "",
    kbItems: [],
    kbView: Lib.createLibraryViewState(),
    selectedDoc: null,
    kbBusy: false,
    artOffset: 0,
    artLimit: 20,
    artTotal: 0,
    artHasMore: false,
    artTask: "",
    artItems: [],
    artView: Lib.createLibraryViewState(),
    focusSeq: 0,
  };

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        if (key === "text") node.textContent = attrs[key];
        else if (key === "className") node.className = attrs[key];
        else if (key === "onClick") node.addEventListener("click", attrs[key]);
        else if (key === "disabled") node.disabled = Boolean(attrs[key]);
        else if (key === "type") node.type = attrs[key];
        else if (attrs[key] !== undefined && attrs[key] !== null) node.setAttribute(key, String(attrs[key]));
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function byId(id) {
    return document.getElementById(id);
  }

  function showError(id, message) {
    var node = byId(id);
    if (!node) return;
    node.textContent = message || "";
    node.hidden = !message;
  }

  function status(message) {
    var node = byId("library-status");
    if (!node) return;
    node.textContent = message || "";
    node.hidden = !message;
  }

  function api(method, path, body, query) {
    if (!access) return Promise.reject({ code: "UNAUTHORIZED", message: t("noAccess") });
    var url = apiBase + path + Lib.buildQuery(query || {});
    var options = {
      method: method,
      headers: { "x-library-access": access },
      cache: "no-store",
    };
    if (method !== "GET" && body !== undefined) {
      options.headers["content-type"] = "application/json";
      options.body = JSON.stringify(body);
    }
    return fetch(url, options).then(function (response) {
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

  function applyLabels() {
    document.title = t("title");
    byId("tab-kb").textContent = t("tabKb");
    byId("tab-artifacts").textContent = t("tabArtifacts");
    byId("kb-search").placeholder = t("searchPlaceholder");
    byId("kb-search-btn").textContent = t("search");
    byId("kb-refresh-btn").textContent = t("refresh");
    byId("kb-prev").textContent = t("prev");
    byId("kb-next").textContent = t("next");
    byId("kb-back").textContent = t("back");
    byId("art-back").textContent = t("back");
    byId("kb-import-title").textContent = t("importTitle");
    byId("kb-import-path-label").textContent = t("importPath");
    byId("kb-import-name-label").textContent = t("importName");
    byId("kb-import-meta-label").textContent = t("importMeta");
    byId("kb-import-btn").textContent = t("import");
    byId("kb-schema-title").textContent = t("schemaTitle");
    byId("kb-schema-hint").textContent = t("schemaHint");
    byId("kb-schema-save").textContent = t("schemaSave");
    byId("art-task").placeholder = t("taskFilterPlaceholder");
    byId("art-refresh-btn").textContent = t("refresh");
    byId("art-prev").textContent = t("prev");
    byId("art-next").textContent = t("next");
  }

  function currentViewportWidth() {
    return window.innerWidth || document.documentElement.clientWidth || 0;
  }

  function applyLayout() {
    ["kb", "art"].forEach(function (kind) {
      var view = kind === "kb" ? state.kbView : state.artView;
      var section = byId(kind === "kb" ? "view-kb" : "view-artifacts");
      if (section) {
        section.dataset.mobile = view.mobile ? "true" : "false";
        section.dataset.pane = view.pane;
      }
      var listCol = byId(kind + "-list-col");
      var detailCol = byId(kind + "-detail-col");
      if (listCol && Math.abs(listCol.scrollTop - view.listScroll) > 1) {
        listCol.scrollTop = view.listScroll;
      }
      if (detailCol && Math.abs(detailCol.scrollTop - view.detailScroll) > 1) {
        detailCol.scrollTop = view.detailScroll;
      }
    });
  }

  function syncLayout() {
    var width = currentViewportWidth();
    state.kbView = Lib.updateLibraryLayout(state.kbView, width);
    state.artView = Lib.updateLibraryLayout(state.artView, width);
    applyLayout();
  }

  function switchTab(tab) {
    state.tab = tab;
    byId("view-kb").hidden = tab !== "kb";
    byId("view-artifacts").hidden = tab !== "artifacts";
    byId("tab-kb").setAttribute("aria-selected", tab === "kb" ? "true" : "false");
    byId("tab-artifacts").setAttribute("aria-selected", tab === "artifacts" ? "true" : "false");
    applyLayout();
    if (tab === "artifacts" && state.artItems.length === 0) void loadArtifacts();
  }

  function retryNode(target, onClick) {
    return el("div", { className: "library-detail" }, [
      el("button", { className: "library-btn", type: "button", text: t("retry"), onClick: onClick }),
    ]);
  }

  // ------------------------------------------------------------ Knowledge base

  function loadKb() {
    if (state.kbBusy) return Promise.resolve();
    state.kbBusy = true;
    showError("kb-error", "");
    var list = byId("kb-list");
    list.textContent = "";
    list.appendChild(el("div", { className: "library-muted", text: state.kbQuery ? t("loading") : t("loadingDocs") }));
    var request = state.kbQuery
      ? api("POST", "/search", { mode: "keyword", query: state.kbQuery, limit: state.kbLimit, offset: state.kbOffset })
      : api("GET", "/documents", undefined, { offset: state.kbOffset, limit: state.kbLimit });
    return request
      .then(function (data) {
        state.kbBusy = false;
        state.kbItems = (data && data.documents) || [];
        state.kbTotal = Number((data && data.total) || 0);
        state.kbHasMore = Boolean(data && data.has_more);
        renderKbList();
      })
      .catch(function (error) {
        state.kbBusy = false;
        showError("kb-error", Lib.errorMessage(error));
        list.textContent = "";
        list.appendChild(retryNode(list, function () { void loadKb(); }));
      });
  }

  function renderKbList() {
    var list = byId("kb-list");
    list.textContent = "";
    if (state.kbItems.length === 0) {
      list.appendChild(el("div", { className: "library-muted", text: state.kbQuery ? t("emptySearch") : t("emptyDocs") }));
    }
    state.kbItems.forEach(function (doc) {
      var meta = doc.metadata && typeof doc.metadata === "object" ? doc.metadata : {};
      var metaKeys = Object.keys(meta);
      var button = el("button", {
        type: "button",
        className: "library-item",
        "aria-selected": doc.id === state.kbView.selectedId ? "true" : "false",
        onClick: function () { void selectDocument(doc.id); },
      }, [
        el("div", { className: "library-item-name", text: doc.name || doc.id || "?" }),
        el("div", { className: "library-muted", text: (doc.description || "") }),
        el("div", { className: "library-muted" }, [
          el("span", { className: "library-pill", text: String(doc.page_count || 0) + " " + t("pages") }),
          metaKeys.length ? el("span", { className: "library-pill", text: metaKeys.join(", ") }) : null,
        ]),
      ]);
      list.appendChild(button);
    });
    var start = state.kbTotal === 0 ? 0 : state.kbOffset + 1;
    var end = state.kbOffset + state.kbItems.length;
    byId("kb-page").textContent = state.kbTotal === 0 ? "0 / 0" : start + "–" + end + " / " + state.kbTotal;
    byId("kb-prev").disabled = state.kbOffset <= 0;
    byId("kb-next").disabled = !state.kbHasMore;
    applyLayout();
  }

  function selectDocument(id) {
    if (!id) return Promise.resolve();
    state.kbView = Lib.selectLibraryItem(state.kbView, id);
    renderKbList();
    applyLayout();
    showError("kb-error", "");
    var detail = byId("kb-detail");
    detail.textContent = "";
    detail.appendChild(el("div", { className: "library-muted", text: t("loading") }));
    return api("GET", "/documents/" + encodeURIComponent(id))
      .then(function (doc) {
        state.selectedDoc = doc;
        renderKbDetail(doc);
      })
      .catch(function (error) {
        showError("kb-error", Lib.errorMessage(error));
        detail.textContent = "";
        detail.appendChild(retryNode(detail, function () { void selectDocument(id); }));
      });
  }

  function renderKbDetail(doc) {
    var detail = byId("kb-detail");
    detail.textContent = "";
    var meta = doc.metadata && typeof doc.metadata === "object" ? doc.metadata : {};
    detail.appendChild(el("h3", { text: doc.name || "" }));
    var info = el("ul", { className: "library-kv" }, [
      el("li", { text: t("docId") + ": " + (doc.id || "") }),
      el("li", { text: t("description") + ": " + (doc.description || "") }),
      el("li", { text: t("pages") + ": " + String(doc.page_count || 0) }),
      el("li", { text: t("created") + ": " + Lib.formatTime(doc.created_at) }),
      doc.source ? el("li", { text: t("source") + ": " + doc.source }) : null,
    ]);
    detail.appendChild(info);

    var output = el("pre", { className: "library-preview-text" });
    output.hidden = true;
    detail.appendChild(output);

    var structureBtn = el("button", {
      type: "button",
      className: "library-btn",
      text: t("structure"),
      onClick: function () {
        void api("GET", "/documents/" + encodeURIComponent(doc.id) + "/structure", undefined, { part: 1 })
          .then(function (data) {
            output.hidden = false;
            output.textContent = JSON.stringify(data && data.structure ? data.structure : data, null, 2);
          })
          .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
      },
    });
    var pagesInput = el("input", { className: "library-input", type: "text", placeholder: t("pagesSpecPlaceholder") });
    pagesInput.value = "1";
    var pagesBtn = el("button", {
      type: "button",
      className: "library-btn",
      text: t("pagesAction"),
      onClick: function () {
        void api("GET", "/documents/" + encodeURIComponent(doc.id) + "/pages", undefined, { pages: pagesInput.value || "1" })
          .then(function (data) {
            output.hidden = false;
            var chunks = (data && data.content) || [];
            output.textContent = chunks.map(function (page) {
              return "--- page " + page.page + " ---\n" + (page.text || "");
            }).join("\n\n");
          })
          .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
      },
    });
    detail.appendChild(el("div", { className: "library-row" }, [structureBtn, pagesInput, pagesBtn]));

    var metaInput = el("textarea", { className: "library-textarea", rows: "3", spellcheck: "false" });
    metaInput.value = JSON.stringify(meta, null, 2);
    var metaSave = el("button", {
      type: "button",
      className: "library-btn",
      text: t("metadataSave"),
      onClick: function () {
        var parsed;
        try {
          parsed = JSON.parse(metaInput.value || "{}");
        } catch (error) {
          showError("kb-error", t("metaInvalid"));
          return;
        }
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
          showError("kb-error", t("metaInvalid"));
          return;
        }
        void api("PATCH", "/documents/" + encodeURIComponent(doc.id) + "/metadata", { metadata: parsed })
          .then(function () {
            status(t("metadataSaved"));
            return Promise.all([loadKb(), doc.id === state.kbView.selectedId ? selectDocument(doc.id) : null]);
          })
          .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
      },
    });
    detail.appendChild(el("div", { className: "library-box" }, [
      el("div", { className: "library-muted", text: t("metadata") }),
      metaInput,
      metaSave,
    ]));

    var reindexInput = el("input", { className: "library-input", type: "text", spellcheck: "false" });
    reindexInput.value = doc.source || "";
    var reindexBtn = el("button", {
      type: "button",
      className: "library-btn",
      text: t("reindex"),
      onClick: function () {
        var reindexPath = reindexInput.value.trim();
        if (reindexPath && !Lib.isWorkspaceRelativePath(reindexPath)) {
          showError("kb-error", t("invalidWorkspacePath"));
          return;
        }
        showError("kb-error", "");
        var body = { metadata: JSON.parse(metaInput.value || "{}") };
        if (reindexPath) body.path = reindexPath;
        else if (!doc.source) {
          showError("kb-error", t("noSource"));
          return;
        }
        void api("POST", "/documents/" + encodeURIComponent(doc.id) + "/reindex", body)
          .then(function (result) {
            status(t("reindexed", { name: (result && result.name) || doc.name }));
            return Promise.all([loadKb(), selectDocument(doc.id)]);
          })
          .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
      },
    });
    var deleteBtn = el("button", {
      type: "button",
      className: "library-btn",
      text: t("delete"),
      onClick: function () {
        if (!window.confirm(t("deleteConfirm", { name: doc.name || doc.id }))) return;
        void api("DELETE", "/documents/" + encodeURIComponent(doc.id))
          .then(function () {
            state.kbView = Lib.libraryAfterDelete(state.kbView, doc.id);
            state.selectedDoc = null;
            detail.textContent = "";
            status(t("deleted"));
            applyLayout();
            return loadKb();
          })
          .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
      },
    });
    detail.appendChild(el("div", { className: "library-box" }, [
      el("label", { className: "library-field" }, [
        el("span", { className: "library-muted", text: t("reindexPath") }),
        reindexInput,
      ]),
      el("div", { className: "library-row" }, [reindexBtn, deleteBtn]),
    ]));
  }

  function importDocument() {
    showError("kb-error", "");
    var path = byId("kb-import-path").value.trim();
    if (!path) {
      showError("kb-error", t("importPath"));
      return;
    }
    if (!Lib.isWorkspaceRelativePath(path)) {
      showError("kb-error", t("invalidWorkspacePath"));
      return;
    }
    var meta;
    try {
      meta = JSON.parse(byId("kb-import-meta").value.trim() || "{}");
    } catch (error) {
      showError("kb-error", t("metaInvalid"));
      return;
    }
    if (!meta || typeof meta !== "object" || Array.isArray(meta)) {
      showError("kb-error", t("metaInvalid"));
      return;
    }
    var button = byId("kb-import-btn");
    button.disabled = true;
    var body = { path: path, metadata: meta };
    var name = byId("kb-import-name").value.trim();
    if (name) body.name = name;
    api("POST", "/documents", body)
      .then(function (result) {
        byId("kb-import-path").value = "";
        byId("kb-import-name").value = "";
        status(t("imported", { name: (result && result.name) || path }));
        state.kbOffset = 0;
        return Promise.all([loadKb(), selectDocument(result.id)]);
      })
      .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); })
      .finally(function () { button.disabled = false; });
  }

  function loadSchema() {
    return api("GET", "/schema")
      .then(function (data) {
        byId("kb-schema").value = JSON.stringify((data && data.fields) || {}, null, 2);
      })
      .catch(function (error) { showError("kb-error", Lib.errorMessage(error)); });
  }

  function saveSchema(confirm) {
    showError("kb-error", "");
    var fields;
    try {
      fields = JSON.parse(byId("kb-schema").value || "{}");
    } catch (error) {
      showError("kb-error", t("schemaInvalid"));
      return;
    }
    if (!fields || typeof fields !== "object" || Array.isArray(fields)) {
      showError("kb-error", t("schemaInvalid"));
      return;
    }
    var body = { fields: fields };
    if (confirm) body.confirm = true;
    void api("PUT", "/schema", body)
      .then(function (data) {
        status(t("schemaSaved") + (data && data.updated_documents ? " (" + data.updated_documents + ")" : ""));
        return Promise.all([loadSchema(), loadKb(), state.kbView.selectedId ? selectDocument(state.kbView.selectedId) : null]);
      })
      .catch(function (error) {
        if (error && error.code === "confirm_required") {
          var match = /prune (\d+)/.exec(error.message || "");
          var count = match ? match[1] : "?";
          if (window.confirm(t("schemaConfirm", { count: count }) + "\n" + error.message)) {
            saveSchema(true);
          }
          return;
        }
        showError("kb-error", Lib.errorMessage(error));
      });
  }

  // --------------------------------------------------------------- Artifacts

  function loadArtifacts() {
    showError("art-error", "");
    var list = byId("art-list");
    list.textContent = "";
    list.appendChild(el("div", { className: "library-muted", text: t("loading") }));
    var task = byId("art-task").value.trim();
    var query = { offset: state.artOffset, limit: state.artLimit };
    if (task) {
      if (!/^\d+$/.test(task)) {
        showError("art-error", t("taskFilter") + " must be numeric");
        list.textContent = "";
        return Promise.resolve();
      }
      query.taskId = task;
    }
    return api("GET", "/artifacts", undefined, query)
      .then(function (data) {
        state.artItems = (data && data.items) || [];
        state.artTotal = Number((data && data.total) || 0);
        state.artHasMore = Boolean(data && data.hasMore);
        renderArtifacts();
      })
      .catch(function (error) {
        showError("art-error", Lib.errorMessage(error));
        list.textContent = "";
        list.appendChild(retryNode(list, function () { void loadArtifacts(); }));
      });
  }

  function renderArtifacts() {
    var list = byId("art-list");
    list.textContent = "";
    if (state.artItems.length === 0) {
      list.appendChild(el("div", { className: "library-muted", text: t("emptyArtifacts") }));
    }
    state.artItems.forEach(function (item) {
      var button = el("button", {
        type: "button",
        className: "library-item",
        "aria-selected": item.id === state.artView.selectedId ? "true" : "false",
        onClick: function () { void selectArtifact(item.id); },
      }, [
        el("div", { className: "library-item-name", text: item.path || "" }),
        el("div", { className: "library-muted", text: item.description || "" }),
        el("div", { className: "library-muted" }, [
          el("span", { className: "library-pill", text: t("task") + " " + String(item.taskId) }),
          el("span", { className: "library-pill", text: Lib.formatTime(item.deliveredAt) }),
        ]),
      ]);
      list.appendChild(button);
    });
    var start = state.artTotal === 0 ? 0 : state.artOffset + 1;
    var end = state.artOffset + state.artItems.length;
    byId("art-page").textContent = state.artTotal === 0 ? "0 / 0" : start + "–" + end + " / " + state.artTotal;
    byId("art-prev").disabled = state.artOffset <= 0;
    byId("art-next").disabled = !state.artHasMore;
    applyLayout();
  }

  function selectArtifact(id) {
    state.artView = Lib.selectLibraryItem(state.artView, id);
    renderArtifacts();
    applyLayout();
    showError("art-error", "");
    var box = byId("art-preview");
    box.textContent = "";
    box.appendChild(el("div", { className: "library-muted", text: t("loadingPreview") }));
    return api("GET", "/artifacts/" + encodeURIComponent(id) + "/preview")
      .then(renderArtifactPreview)
      .catch(function (error) {
        showError("art-error", Lib.errorMessage(error));
        box.textContent = "";
        box.appendChild(retryNode(box, function () { void selectArtifact(id); }));
      });
  }

  function renderArtifactPreview(data) {
    var box = byId("art-preview");
    box.textContent = "";
    if (!data) return;
    box.appendChild(el("h3", { text: data.path || "" }));
    var info = el("ul", { className: "library-kv" }, [
      el("li", { text: t("task") + ": " + String(data.taskId) }),
      el("li", { text: t("delivered") + ": " + Lib.formatTime(data.deliveredAt) }),
      el("li", { text: t("path") + ": " + (data.path || "") }),
      data.description ? el("li", { text: t("description") + ": " + data.description }) : null,
      data.size !== undefined ? el("li", { text: "size: " + String(data.size) + " B" }) : null,
    ]);
    box.appendChild(info);
    if (data.status === "missing") {
      box.appendChild(el("div", { className: "library-error", text: t("missing") }));
      return;
    }
    if (data.status === "too_large") {
      box.appendChild(el("div", { className: "library-muted", text: t("tooLarge") }));
      return;
    }
    if (data.status === "unsupported") {
      box.appendChild(el("div", { className: "library-muted", text: t("unsupported") }));
      return;
    }
    if (data.kind === "text") {
      if (data.truncated) {
        box.appendChild(el("div", { className: "library-muted", text: t("truncated") }));
      }
      box.appendChild(el("pre", { className: "library-preview-text", text: data.text || "" }));
      return;
    }
    if (data.kind === "image" && Lib.isAllowedImageMime(data.mime) && typeof data.base64 === "string") {
      var image = el("img", {
        className: "library-preview-image",
        alt: data.path || t("imagePreview"),
        src: "data:" + data.mime + ";base64," + data.base64,
      });
      box.appendChild(image);
      box.appendChild(el("div", { className: "library-muted", text: String(data.width) + " × " + String(data.height) }));
      return;
    }
    box.appendChild(el("div", { className: "library-muted", text: t("metadataOnly") }));
  }

  // ----------------------------------------------------------------- Focus

  function pollFocus() {
    if (!access) return;
    var url = focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 });
    fetch(url, { method: "GET", headers: { "x-library-access": access }, cache: "no-store" })
      .then(function (response) {
        if (!response.ok) throw new Error("focus poll failed");
        return response.json();
      })
      .then(function (data) {
        var intent = data && data.intent;
        if (intent && typeof intent.seq === "number" && intent.seq > state.focusSeq) {
          state.focusSeq = intent.seq;
          if (intent.kind === "document") {
            switchTab("kb");
            if (intent.id) {
              void selectDocument(intent.id);
            }
          }
        }
      })
      .catch(function () {})
      .finally(function () {
        window.setTimeout(pollFocus, 400);
      });
  }

  // ---------------------------------------------------------------- Wiring

  function wireColumnScroll(kind) {
    var viewKey = kind === "kb" ? "kbView" : "artView";
    var listCol = byId(kind + "-list-col");
    var detailCol = byId(kind + "-detail-col");
    var save = function () {
      state[viewKey] = Lib.libraryWithScroll(
        state[viewKey],
        listCol ? listCol.scrollTop : 0,
        detailCol ? detailCol.scrollTop : 0,
      );
    };
    if (listCol) listCol.addEventListener("scroll", save, { passive: true });
    if (detailCol) detailCol.addEventListener("scroll", save, { passive: true });
  }

  function init() {
    applyLabels();
    syncLayout();
    byId("kb-back").addEventListener("click", function () {
      state.kbView = Lib.libraryBack(state.kbView);
      applyLayout();
    });
    byId("art-back").addEventListener("click", function () {
      state.artView = Lib.libraryBack(state.artView);
      applyLayout();
    });
    wireColumnScroll("kb");
    wireColumnScroll("art");
    window.addEventListener("resize", syncLayout);
    window.addEventListener("orientationchange", syncLayout);
    byId("tab-kb").addEventListener("click", function () { switchTab("kb"); });
    byId("tab-artifacts").addEventListener("click", function () { switchTab("artifacts"); });
    byId("kb-search-btn").addEventListener("click", function () {
      state.kbQuery = byId("kb-search").value.trim();
      state.kbOffset = 0;
      void loadKb();
    });
    byId("kb-search").addEventListener("keydown", function (event) {
      if (event.key === "Enter") {
        state.kbQuery = byId("kb-search").value.trim();
        state.kbOffset = 0;
        void loadKb();
      }
    });
    byId("kb-refresh-btn").addEventListener("click", function () {
      state.kbQuery = byId("kb-search").value.trim();
      void Promise.all([loadKb(), loadSchema()]);
    });
    byId("kb-prev").addEventListener("click", function () {
      state.kbOffset = Math.max(0, state.kbOffset - state.kbLimit);
      void loadKb();
    });
    byId("kb-next").addEventListener("click", function () {
      if (!state.kbHasMore) return;
      state.kbOffset += state.kbLimit;
      void loadKb();
    });
    byId("kb-import-btn").addEventListener("click", importDocument);
    byId("kb-schema-save").addEventListener("click", function () { saveSchema(false); });
    byId("art-refresh-btn").addEventListener("click", function () {
      state.artOffset = 0;
      void loadArtifacts();
    });
    byId("art-task").addEventListener("keydown", function (event) {
      if (event.key === "Enter") {
        state.artOffset = 0;
        void loadArtifacts();
      }
    });
    byId("art-prev").addEventListener("click", function () {
      state.artOffset = Math.max(0, state.artOffset - state.artLimit);
      void loadArtifacts();
    });
    byId("art-next").addEventListener("click", function () {
      if (!state.artHasMore) return;
      state.artOffset += state.artLimit;
      void loadArtifacts();
    });
    if (!access) {
      showError("kb-error", t("noAccess"));
      status(t("noAccess"));
      return;
    }
    void Promise.all([loadKb(), loadSchema()]);
    pollFocus();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
