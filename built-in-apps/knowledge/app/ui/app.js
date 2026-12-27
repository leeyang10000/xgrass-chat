(function () {
  "use strict";

  var Lib = window.KnowledgeLib;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");
  var TEXT = {
    zh: {
      title: "知识库",
      refresh: "刷新",
      back: "返回",
      home: "全部知识库",
      createPlaceholder: "新知识库名称",
      create: "新建",
      rename: "改名",
      delete: "删除",
      open: "进入",
      defaultBadge: "默认库",
      docsCount: "{count} 个文件",
      searchPlaceholder: "按关键词搜索当前库…",
      search: "搜索",
      searchAll: "搜索全部库",
      import: "导入文件",
      fromArtifact: "从任务产物导入",
      emptyCollections: "还没有知识库。新建一个开始长期保存资料。",
      emptyDocs: "这个知识库还没有文件，点击“导入文件”或拖入 PDF、DOCX、PPTX、Markdown、TXT。",
      emptySearch: "没有匹配的内容。",
      dropHint: "松开以导入到当前知识库",
      prev: "上一页",
      next: "下一页",
      pages: "页",
      openDoc: "查看",
      uploadQueued: "等待上传",
      uploadUploading: "上传中 {percent}%",
      uploadIndexing: "正在解析并建立索引…",
      uploading: "上传",
      done: "已入库",
      retry: "重试",
      remove: "移除",
      unsupported: "不支持的文件类型：{name}（仅支持 PDF、DOCX、PPTX、Markdown、TXT）",
      failedUpload: "上传失败：{name}：{message}",
      imported: "已导入：{name}",
      artifactTitle: "从任务交付文件导入",
      artifactPlaceholder: "搜索交付文件或任务…",
      artifactSearch: "搜索",
      artifactEmpty: "没有可导入的交付文件。",
      artifactImport: "存入所选知识库",
      artifactTarget: "目标知识库",
      artifactImported: "已存入知识库：{name}",
      detailEdit: "编辑信息",
      detailRename: "重命名",
      detailMove: "移动到…",
      detailReplace: "替换文件",
      detailReindex: "重新解析",
      detailDelete: "删除",
      detailPreview: "原文预览",
      detailLoadPages: "读取页面",
      pagesPlaceholder: "页码，如 1-3,7",
      detailMeta: "元数据",
      detailDescription: "用途说明",
      detailName: "名称",
      detailCollection: "所属知识库",
      detailPageCount: "页数",
      detailCreated: "创建时间",
      detailSource: "来源",
      detailManaged: "受管副本",
      detailManagedYes: "已保存受管副本",
      detailManagedNo: "旧文档无受管副本，可替换文件重新入库",
      detailNoSource: "该旧文档没有可用的受管副本，请点击“替换文件”重新选择文件。",
      detailSave: "保存",
      detailCancel: "取消",
      detailSaved: "已保存。",
      detailMoved: "已移动。",
      detailReindexed: "重新解析完成。",
      detailReplaced: "替换成功。",
      detailDeleted: "文档已删除。",
      deleteConfirm: "删除文档“{name}”？只删除知识库记录和受管副本，不会删除原始文件。",
      collectionDeleteTitle: "删除知识库“{name}”？",
      collectionDeleteAffected: "其中 {count} 个文件将被移动：",
      collectionDeleteConfirm: "确认删除并将文件移动到所选知识库",
      collectionDeleteDefault: "默认迁回默认库，确认删除吗？",
      collectionDeleteEmpty: "确认删除空知识库“{name}”？",
      collectionDeleted: "已删除知识库，移动 {count} 个文件。",
      collectionCreated: "已新建知识库。",
      collectionRenamed: "已重命名。",
      nameRequired: "名称不能为空。",
      metaInvalid: "元数据必须是 JSON 对象。",
      loading: "加载中…",
      noAccess: "缺少 Knowledge 访问凭据，请从启动台重新打开知识库。",
      searchIn: "在 {name} 中搜索“{query}”",
      searchAllLabel: "搜索全部知识库",
      hitTitle: "第 {page} 页",
      viewSourcePage: "定位原文页",
      sourceArtifact: "来自任务交付文件",
      sourceWorkspace: "来源：{source}",
      reasonCancelled: "已取消",
      uploadFailedShort: "失败",
      pendingArtifactHint: "已选择任务交付文件，请选择目标知识库并确认导入。",
    },
    en: {
      title: "Knowledge",
      refresh: "Refresh",
      back: "Back",
      home: "All knowledge bases",
      createPlaceholder: "New knowledge base name",
      create: "Create",
      rename: "Rename",
      delete: "Delete",
      open: "Open",
      defaultBadge: "Default",
      docsCount: "{count} files",
      searchPlaceholder: "Search this knowledge base…",
      search: "Search",
      searchAll: "Search all bases",
      import: "Import files",
      fromArtifact: "Import from task artifacts",
      emptyCollections: "No knowledge bases yet. Create one to keep material for the long term.",
      emptyDocs: "This knowledge base has no files yet. Use Import files or drop PDF, DOCX, PPTX, Markdown or TXT.",
      emptySearch: "No matching content.",
      dropHint: "Release to import into this knowledge base",
      prev: "Previous",
      next: "Next",
      pages: "pages",
      openDoc: "Open",
      uploadQueued: "Queued",
      uploadUploading: "Uploading {percent}%",
      uploadIndexing: "Extracting and indexing…",
      uploading: "Uploading",
      done: "Done",
      retry: "Retry",
      remove: "Remove",
      unsupported: "Unsupported file type: {name} (PDF, DOCX, PPTX, Markdown or TXT only)",
      failedUpload: "Upload failed: {name}: {message}",
      imported: "Imported: {name}",
      artifactTitle: "Import delivered task files",
      artifactPlaceholder: "Search delivered files or tasks…",
      artifactSearch: "Search",
      artifactEmpty: "No delivered files available to import.",
      artifactImport: "Save to selected knowledge base",
      artifactTarget: "Target knowledge base",
      artifactImported: "Saved to knowledge base: {name}",
      detailEdit: "Edit info",
      detailRename: "Rename",
      detailMove: "Move to…",
      detailReplace: "Replace file",
      detailReindex: "Reindex",
      detailDelete: "Delete",
      detailPreview: "Original page preview",
      detailLoadPages: "Read pages",
      pagesPlaceholder: "Pages, e.g. 1-3,7",
      detailMeta: "Metadata",
      detailDescription: "Description",
      detailName: "Name",
      detailCollection: "Knowledge base",
      detailPageCount: "Pages",
      detailCreated: "Created",
      detailSource: "Source",
      detailManaged: "Managed copy",
      detailManagedYes: "Managed copy stored",
      detailManagedNo: "Legacy document has no managed copy; replace the file to re-import",
      detailNoSource: "This legacy document has no available managed copy. Click Replace file to choose it again.",
      detailSave: "Save",
      detailCancel: "Cancel",
      detailSaved: "Saved.",
      detailMoved: "Moved.",
      detailReindexed: "Reindex complete.",
      detailReplaced: "File replaced.",
      detailDeleted: "Document deleted.",
      deleteConfirm: "Delete document \"{name}\"? Only the knowledge-base record and managed copy are removed; original files are untouched.",
      collectionDeleteTitle: "Delete knowledge base \"{name}\"?",
      collectionDeleteAffected: "{count} file(s) will be moved:",
      collectionDeleteConfirm: "Delete and move files to the selected knowledge base",
      collectionDeleteDefault: "Files will move back to the default base by default. Delete anyway?",
      collectionDeleteEmpty: "Delete empty knowledge base \"{name}\"?",
      collectionDeleted: "Knowledge base deleted; moved {count} file(s).",
      collectionCreated: "Knowledge base created.",
      collectionRenamed: "Renamed.",
      nameRequired: "Name must not be empty.",
      metaInvalid: "Metadata must be a JSON object.",
      loading: "Loading…",
      noAccess: "Missing Knowledge access capability. Reopen Knowledge from the Launchpad.",
      searchIn: "Search \"{query}\" in {name}",
      searchAllLabel: "Search all knowledge bases",
      hitTitle: "Page {page}",
      viewSourcePage: "Open original page",
      sourceArtifact: "From a delivered task file",
      sourceWorkspace: "Source: {source}",
      reasonCancelled: "Cancelled",
      uploadFailedShort: "Failed",
      pendingArtifactHint: "Delivered file selected. Choose the target knowledge base and confirm import.",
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
        else if (key === "checked") node.checked = Boolean(value);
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

  var access = Lib.parseAccessHash(window.location.hash, "knowledgeAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "knowledge");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var state = {
    view: "home",
    collections: [],
    collectionId: null,
    collection: null,
    docs: [],
    total: 0,
    offset: 0,
    limit: 50,
    hasMore: false,
    query: "",
    searchAll: false,
    searchResults: null,
    selectedDocId: null,
    detail: null,
    pages: [],
    pageQuery: "1",
    editOpen: false,
    artifactOpen: false,
    artifactItems: [],
    artifactTotal: 0,
    artifactTarget: null,
    artifactSearch: "",
    uploads: [],
    uploadSeq: 0,
    busy: false,
    focusSeq: 0,
    focusStopped: false,
    pendingArtifact: null,
    error: "",
    status: "",
  };

  function api(method, path, body, query) {
    if (!access) return Promise.reject({ code: "UNAUTHORIZED", message: t("noAccess") });
    var url = apiBase + path + Lib.buildQuery(query || {});
    var options = {
      method: method,
      headers: { "x-knowledge-access": access },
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

  function showError(message) {
    state.error = message || "";
    renderBanner();
  }

  function status(message) {
    state.status = message || "";
    var node = byId("kb-status");
    if (!node) return;
    node.textContent = state.status;
    node.hidden = !state.status;
  }

  function renderBanner() {
    var banner = byId("kb-banner");
    banner.textContent = "";
    banner.hidden = !state.error;
    if (state.error) {
      banner.dataset.kind = "error";
      banner.appendChild(el("span", { text: state.error }));
    }
  }

  function applyLabels() {
    document.title = t("title");
    byId("kb-title").textContent = t("title");
    byId("kb-refresh").textContent = t("refresh");
    byId("kb-search").placeholder = t("searchPlaceholder");
    byId("kb-search-btn").textContent = t("search");
    byId("kb-import-btn").textContent = t("import");
    byId("kb-artifact-btn").textContent = t("fromArtifact");
    byId("kb-all-scope-label").textContent = t("searchAll");
    byId("kb-prev").textContent = t("prev");
    byId("kb-next").textContent = t("next");
    byId("kb-detail-back").textContent = t("back");
  }

  // ------------------------------------------------------------ collections

  function loadCollections() {
    return api("GET", "/collections")
      .then(function (data) {
        state.collections = (data && data.collections) || [];
        renderHome();
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
  }

  function enterCollection(id) {
    var found = null;
    state.collections.forEach(function (item) {
      if (item.id === id) found = item;
    });
    state.collectionId = id;
    state.collection = found;
    state.view = "collection";
    state.offset = 0;
    state.query = "";
    state.searchResults = null;
    state.searchAll = false;
    state.artifactOpen = false;
    byId("kb-search").value = "";
    byId("kb-all-scope").checked = false;
    render();
  }

  function goHome() {
    state.view = "home";
    state.collectionId = null;
    state.collection = null;
    state.selectedDocId = null;
    state.detail = null;
    state.query = "";
    state.searchResults = null;
    render();
    void loadCollections();
  }

  function renderHome() {
    var view = clear(byId("home-view"));
    var actions = el("div", { className: "kb-home-actions" });
    var input = el("input", {
      className: "kb-input",
      type: "text",
      spellcheck: "false",
      placeholder: t("createPlaceholder"),
      maxlength: "80",
    });
    var createBtn = el("button", {
      className: "kb-btn kb-btn-primary",
      type: "button",
      text: t("create"),
      onClick: function () {
        var name = input.value.trim();
        if (!name) {
          showError(t("nameRequired"));
          return;
        }
        showError("");
        api("POST", "/collections", { name: name })
          .then(function () {
            status(t("collectionCreated"));
            return loadCollections();
          })
          .catch(function (error) { showError(Lib.errorMessage(error)); });
      },
    });
    actions.appendChild(input);
    actions.appendChild(createBtn);
    view.appendChild(actions);
    byId("kb-breadcrumb").textContent = "";
    if (state.collections.length === 0) {
      view.appendChild(el("div", { className: "kb-empty", text: t("emptyCollections") }));
      return;
    }
    var grid = el("div", { className: "kb-home-grid" });
    state.collections.forEach(function (collection) {
      var main = el("button", {
        className: "kb-card-main",
        type: "button",
        onClick: function () { enterCollection(collection.id); },
      }, [
        el("span", { className: "kb-card-name", text: collection.name || collection.id }),
        el("span", { className: "kb-card-meta" }, [
          t("docsCount", { count: collection.documentCount || 0 }),
          collection.isDefault ? " · " + t("defaultBadge") : "",
        ]),
      ]);
      var card = el("div", { className: "kb-card" }, [main]);
      var row = el("div", { className: "kb-card-actions" }, [
        el("button", {
          className: "kb-btn",
          type: "button",
          text: t("rename"),
          onClick: function () { renameCollection(collection); },
        }),
        collection.isDefault ? null : el("button", {
          className: "kb-btn",
          type: "button",
          text: t("delete"),
          onClick: function () { deleteCollection(collection); },
        }),
      ]);
      card.appendChild(row);
      grid.appendChild(card);
    });
    view.appendChild(grid);
  }

  function renameCollection(collection) {
    var name = window.prompt(t("rename"), collection.name || "");
    if (name === null) return;
    name = name.trim();
    if (!name) {
      showError(t("nameRequired"));
      return;
    }
    showError("");
    api("PATCH", "/collections/" + encodeURIComponent(collection.id), { name: name })
      .then(function () {
        status(t("collectionRenamed"));
        return loadCollections();
      })
      .catch(function (error) { showError(Lib.errorMessage(error)); });
  }

  function deleteCollection(collection) {
    showError("");
    api("GET", "/collections/" + encodeURIComponent(collection.id) + "/impact")
      .then(function (impact) {
        var count = Number((impact && impact.documentCount) || 0);
        var target = "default";
        if (count > 0) {
          var names = ((impact && impact.documents) || []).slice(0, 8).map(function (doc) { return "· " + doc.name; }).join("\n");
          var promptText = t("collectionDeleteTitle", { name: collection.name }) + "\n" +
            t("collectionDeleteAffected", { count: count }) + "\n" + names +
            (count > 8 ? "\n…" : "") + "\n\n" + t("collectionDeleteDefault");
          if (!window.confirm(promptText)) return;
          target = "default";
        } else if (!window.confirm(t("collectionDeleteEmpty", { name: collection.name }))) {
          return;
        }
        return api("DELETE", "/collections/" + encodeURIComponent(collection.id), {
          confirm: true,
          moveTo: target,
        }).then(function (result) {
          status(t("collectionDeleted", { count: (result && result.movedDocuments) || 0 }));
          return loadCollections();
        });
      })
      .catch(function (error) { showError(Lib.errorMessage(error)); });
  }

  // -------------------------------------------------------------- documents

  function loadDocuments() {
    if (!state.collectionId) return Promise.resolve();
    var list = clear(byId("kb-list"));
    list.appendChild(el("div", { className: "kb-muted", text: t("loading") }));
    return api("GET", "/documents", undefined, {
      collectionId: state.collectionId,
      offset: state.offset,
      limit: state.limit,
    }).then(function (data) {
      state.docs = (data && data.documents) || [];
      state.total = Number((data && data.total) || 0);
      state.hasMore = Boolean(data && data.has_more);
      renderDocuments();
    }).catch(function (error) {
      showError(Lib.errorMessage(error));
      list.textContent = "";
    });
  }

  function renderDocuments() {
    var list = clear(byId("kb-list"));
    if (state.docs.length === 0) {
      list.appendChild(el("div", { className: "kb-empty", text: t("emptyDocs") }));
    }
    state.docs.forEach(function (doc) {
      var meta = el("div", { className: "kb-doc-meta" }, [
        el("span", { className: "kb-pill", text: String(doc.page_count || 0) + " " + t("pages") }),
        el("span", { className: "kb-pill", text: Lib.fileTypeLabel(doc.name) }),
        el("span", { className: "kb-pill", text: doc.managed ? t("detailManagedYes") : t("detailManagedNo") }),
      ]);
      var main = el("button", {
        className: "kb-doc-main",
        type: "button",
        onClick: function () { void openDocument(doc.id); },
      }, [
        el("span", { className: "kb-doc-title", text: doc.name || doc.id }),
        doc.description ? el("span", { className: "kb-doc-desc", text: doc.description }) : null,
        meta,
      ]);
      list.appendChild(el("div", { className: "kb-doc" }, [main]));
    });
    byId("kb-page").textContent = state.total === 0
      ? "0 / 0"
      : (state.offset + 1) + "–" + (state.offset + state.docs.length) + " / " + state.total;
    byId("kb-prev").disabled = state.offset <= 0;
    byId("kb-next").disabled = !state.hasMore;
  }

  function openDocument(id, page) {
    if (!Lib.validateDocumentId(id)) return Promise.resolve();
    state.selectedDocId = id;
    state.view = "detail";
    state.detail = null;
    state.pages = [];
    state.editOpen = false;
    state.pageQuery = page ? String(page) : "1";
    render();
    showError("");
    return api("GET", "/documents/" + encodeURIComponent(id))
      .then(function (doc) {
        state.detail = doc;
        state.pageQuery = page ? String(page) : Lib.pdfPageSpec(doc.page_count || 1);
        renderDetail();
        return loadPages();
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
        renderDetail();
      });
  }

  function loadPages() {
    if (!state.selectedDocId) return Promise.resolve();
    var pagesBox = clear(byId("kb-pages"));
    pagesBox.appendChild(el("div", { className: "kb-muted", text: t("loading") }));
    return api("GET", "/documents/" + encodeURIComponent(state.selectedDocId) + "/pages", undefined, {
      pages: state.pageQuery || "1",
    }).then(function (data) {
      state.pages = (data && data.content) || [];
      renderPages();
    }).catch(function (error) {
      pagesBox.textContent = "";
      pagesBox.appendChild(el("div", { className: "kb-error", text: Lib.errorMessage(error) }));
    });
  }

  function renderPages() {
    var box = clear(byId("kb-pages"));
    if (state.pages.length === 0) {
      box.appendChild(el("div", { className: "kb-muted", text: t("emptySearch") }));
      return;
    }
    state.pages.forEach(function (page) {
      var path = Array.isArray(page.titlePath) ? page.titlePath.join(" › ") : "";
      box.appendChild(el("article", { className: "kb-page" }, [
        el("div", { className: "kb-page-head" }, [
          t("hitTitle", { page: page.page || page.pageNo || "?" }),
          path ? " · " + path : "",
        ]),
        el("div", { className: "kb-page-text", text: page.text || "" }),
      ]));
    });
  }

  function collectionName(id) {
    var found = null;
    state.collections.forEach(function (item) {
      if (item.id === id) found = item;
    });
    return found ? found.name : (id || "");
  }

  function renderDetail() {
    var detail = state.detail;
    byId("kb-breadcrumb").textContent = state.collection ? state.collection.name : collectionName(detail && detail.collectionId);
    var title = byId("kb-detail-title");
    var info = clear(byId("kb-detail-info"));
    var actions = clear(byId("kb-detail-actions"));
    var controls = clear(byId("kb-pages-controls"));
    var pagesBox = clear(byId("kb-pages"));
    var form = byId("kb-edit-form");
    if (!detail) {
      title.textContent = t("loading");
      form.hidden = true;
      return;
    }
    title.textContent = detail.name || state.selectedDocId;
    actions.appendChild(el("button", {
      className: "kb-btn",
      type: "button",
      text: t("detailEdit"),
      onClick: function () {
        state.editOpen = !state.editOpen;
        renderDetail();
      },
    }));
    actions.appendChild(el("button", {
      className: "kb-btn",
      type: "button",
      text: t("detailReplace"),
      onClick: function () {
        var input = byId("kb-file-input");
        input.setAttribute("data-replace-doc", state.selectedDocId || "");
        input.click();
      },
    }));
    actions.appendChild(el("button", {
      className: "kb-btn",
      type: "button",
      text: t("detailReindex"),
      disabled: state.busy || detail.managedAvailable === false,
      onClick: function () { void reindexDocument(detail); },
    }));
    actions.appendChild(el("button", {
      className: "kb-btn",
      type: "button",
      text: t("detailDelete"),
      onClick: function () { void deleteDocument(detail); },
    }));

    var rows = [
      [t("detailName"), detail.name || ""],
      [t("detailDescription"), detail.description || "—"],
      [t("detailCollection"), collectionName(detail.collectionId)],
      [t("detailPageCount"), String(detail.page_count || 0)],
      [t("detailCreated"), Lib.formatTime(detail.created_at)],
      [t("detailManaged"), detail.managedAvailable ? t("detailManagedYes") : t("detailManagedNo")],
      [t("detailMeta"), JSON.stringify(detail.metadata || {}, null, 2)],
    ];
    if (detail.source) rows.push([t("detailSource"), detail.source]);
    if (detail.sourceArtifactId) rows.push([t("sourceArtifact"), detail.sourceArtifactId]);
    rows.forEach(function (pair) {
      info.appendChild(el("div", { className: "kb-muted", text: pair[0] }));
      info.appendChild(el("div", { text: pair[1] }));
    });
    if (state.moveOpen) {
      var select = el("select", { className: "kb-select", "aria-label": t("detailMove") });
      state.collections.forEach(function (collection) {
        var option = el("option", { value: collection.id, text: collection.name });
        if (collection.id === detail.collectionId) option.selected = true;
        select.appendChild(option);
      });
      var applyMove = el("button", {
        className: "kb-btn kb-btn-primary",
        type: "button",
        text: t("detailMove"),
        onClick: function () {
          void api("POST", "/documents/" + encodeURIComponent(detail.id) + "/move", { collectionId: select.value })
            .then(function () {
              state.moveOpen = false;
              status(t("detailMoved"));
              return openDocument(detail.id);
            })
            .catch(function (error) { showError(Lib.errorMessage(error)); });
        },
      });
      var cancelMove = el("button", {
        className: "kb-btn",
        type: "button",
        text: t("detailCancel"),
        onClick: function () { state.moveOpen = false; renderDetail(); },
      });
      controls.appendChild(el("div", { className: "kb-row" }, [select, applyMove, cancelMove]));
    } else {
      actions.appendChild(el("button", {
        className: "kb-btn",
        type: "button",
        text: t("detailMove"),
        onClick: function () {
          if (!state.collections.length) {
            void loadCollections().then(function () {
              state.moveOpen = true;
              renderDetail();
            });
          } else {
            state.moveOpen = true;
            renderDetail();
          }
        },
      }));
    }
    controls.appendChild(el("span", { className: "kb-muted", text: t("detailPreview") }));
    var pagesInput = el("input", {
      className: "kb-input",
      type: "text",
      value: state.pageQuery,
      placeholder: t("pagesPlaceholder"),
    });
    pagesInput.style.flex = "0 1 140px";
    controls.appendChild(pagesInput);
    controls.appendChild(el("button", {
      className: "kb-btn",
      type: "button",
      text: t("detailLoadPages"),
      onClick: function () {
        state.pageQuery = pagesInput.value.trim() || "1";
        void loadPages();
      },
    }));
    if (detail.managedAvailable === false) {
      controls.appendChild(el("span", { className: "kb-error", text: t("detailNoSource") }));
    }

    if (state.editOpen) {
      form.hidden = false;
      clear(form);
      var nameInput = el("input", { className: "kb-input", type: "text", value: detail.name || "" });
      var descInput = el("input", { className: "kb-input", type: "text", value: detail.description || "" });
      var metaInput = el("textarea", {
        className: "kb-textarea",
        rows: "4",
        spellcheck: "false",
        value: JSON.stringify(detail.metadata || {}, null, 2),
      });
      form.appendChild(el("label", { className: "kb-field" }, [
        el("span", { className: "kb-muted", text: t("detailName") }),
        nameInput,
      ]));
      form.appendChild(el("label", { className: "kb-field" }, [
        el("span", { className: "kb-muted", text: t("detailDescription") }),
        descInput,
      ]));
      form.appendChild(el("label", { className: "kb-field" }, [
        el("span", { className: "kb-muted", text: t("detailMeta") }),
        metaInput,
      ]));
      form.appendChild(el("div", { className: "kb-row" }, [
        el("button", {
          className: "kb-btn kb-btn-primary",
          type: "button",
          text: t("detailSave"),
          onClick: function () {
            var metadata;
            try {
              metadata = JSON.parse(metaInput.value.trim() || "{}");
            } catch (error) {
              showError(t("metaInvalid"));
              return;
            }
            if (!metadata || typeof metadata !== "object" || Array.isArray(metadata)) {
              showError(t("metaInvalid"));
              return;
            }
            showError("");
            void api("PATCH", "/documents/" + encodeURIComponent(detail.id), {
              name: nameInput.value.trim(),
              description: descInput.value.trim(),
              metadata: metadata,
            }).then(function () {
              state.editOpen = false;
              status(t("detailSaved"));
              return openDocument(detail.id);
            }).catch(function (error) { showError(Lib.errorMessage(error)); });
          },
        }),
        el("button", {
          className: "kb-btn",
          type: "button",
          text: t("detailCancel"),
          onClick: function () {
            state.editOpen = false;
            renderDetail();
          },
        }),
      ]));
    } else {
      form.hidden = true;
    }
  }

  function reindexDocument(detail) {
    state.busy = true;
    renderDetail();
    showError("");
    return api("POST", "/documents/" + encodeURIComponent(detail.id) + "/reindex", {})
      .then(function () {
        status(t("detailReindexed"));
        return openDocument(detail.id);
      })
      .catch(function (error) {
        if (error && error.code === "SOURCE_UNAVAILABLE") {
          showError(t("detailNoSource"));
        } else {
          showError(Lib.errorMessage(error));
        }
      })
      .finally(function () {
        state.busy = false;
        if (state.view === "detail") renderDetail();
      });
  }

  function deleteDocument(detail) {
    if (!window.confirm(t("deleteConfirm", { name: detail.name || detail.id }))) return;
    showError("");
    void api("DELETE", "/documents/" + encodeURIComponent(detail.id))
      .then(function () {
        status(t("detailDeleted"));
        state.selectedDocId = null;
        state.detail = null;
        state.view = "collection";
        render();
        return loadDocuments();
      })
      .catch(function (error) { showError(Lib.errorMessage(error)); });
  }

  // ----------------------------------------------------------------- search

  function runSearch() {
    if (!state.collectionId) return;
    state.query = byId("kb-search").value.trim();
    state.searchAll = byId("kb-all-scope").checked;
    if (!state.query) {
      state.searchResults = null;
      renderSearchResults();
      return;
    }
    state.searchResults = { loading: true };
    renderSearchResults();
    var body = { mode: "keyword", query: state.query, limit: 30 };
    if (!state.searchAll) body.collectionId = state.collectionId;
    api("POST", "/search", body)
      .then(function (data) {
        state.searchResults = data || { documents: [] };
        renderSearchResults();
      })
      .catch(function (error) {
        state.searchResults = { error: Lib.errorMessage(error) };
        renderSearchResults();
      });
  }

  function renderSearchResults() {
    var box = byId("kb-search-results");
    if (!state.searchResults) {
      box.hidden = true;
      clear(box);
      return;
    }
    box.hidden = false;
    clear(box);
    if (state.searchResults.loading) {
      box.appendChild(el("div", { className: "kb-muted", text: t("loading") }));
      return;
    }
    if (state.searchResults.error) {
      box.appendChild(el("div", { className: "kb-error", text: state.searchResults.error }));
      return;
    }
    var docs = state.searchResults.documents || [];
    box.appendChild(el("div", { className: "kb-muted" }, [
      t(state.searchAll ? "searchAllLabel" : "searchIn", {
        name: state.collection ? state.collection.name : "",
        query: state.query,
      }),
    ]));
    if (docs.length === 0) {
      box.appendChild(el("div", { className: "kb-muted", text: t("emptySearch") }));
      return;
    }
    docs.forEach(function (doc) {
      box.appendChild(el("div", { className: "kb-doc-title" }, [
        doc.name,
        doc.collectionId ? " · " + collectionName(doc.collectionId) : "",
      ]));
      (doc.matches || []).forEach(function (match) {
        box.appendChild(el("button", {
          className: "kb-hit",
          type: "button",
          onClick: function () {
            void openDocument(doc.id, match.page || match.pageNo || 1);
          },
        }, [
          el("div", { className: "kb-doc-title", text: t("hitTitle", { page: match.page || match.pageNo || "?" }) }),
          el("div", { className: "kb-hit-snippet", text: match.snippet || "" }),
        ]));
      });
    });
  }

  // ---------------------------------------------------------------- uploads

  function base64FromArrayBuffer(buffer) {
    var bytes = new Uint8Array(buffer);
    var binary = "";
    var step = 0x8000;
    for (var i = 0; i < bytes.length; i += step) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
    }
    return btoa(binary);
  }

  function renderUploads() {
    var panel = byId("kb-upload-panel");
    clear(panel);
    panel.hidden = state.uploads.length === 0;
    state.uploads.forEach(function (item) {
      var row = el("div", { className: "kb-upload-row" }, [
        el("span", { className: "kb-doc-title", text: item.name }),
        el("span", { className: "kb-muted", "data-role": "label", text: uploadLabel(item) }),
      ]);
      var fill = el("div", { className: "kb-progress-fill" });
      fill.style.width = Math.round((item.progress || 0) * 100) + "%";
      var bar = el("div", { className: "kb-progress" }, [fill]);
      var actions = el("div", { className: "kb-row" });
      if (item.state === "error") {
        actions.appendChild(el("button", {
          className: "kb-btn",
          type: "button",
          text: t("retry"),
          onClick: function () { retryUpload(item); },
        }));
      }
      actions.appendChild(el("button", {
        className: "kb-btn",
        type: "button",
        text: t("remove"),
        onClick: function () { removeUpload(item); },
      }));
      if (item.error) {
        panel.appendChild(el("div", { className: "kb-upload", "data-state": item.state }, [
          row, bar,
          el("div", { className: "kb-error", text: item.error }),
          actions,
        ]));
      } else {
        panel.appendChild(el("div", { className: "kb-upload", "data-state": item.state }, [
          row, bar, actions,
        ]));
      }
    });
  }

  function uploadLabel(item) {
    if (item.state === "done") return t("done");
    if (item.state === "error") return t("uploadFailedShort");
    if (item.state === "indexing") return t("uploadIndexing");
    if (item.state === "uploading") {
      return t("uploadUploading", { percent: Math.round((item.progress || 0) * 100) });
    }
    return t("uploadQueued");
  }

  function removeUpload(item) {
    if (item.uploadId && item.state !== "done") {
      void api("DELETE", "/uploads/" + encodeURIComponent(item.uploadId)).catch(function () {});
    }
    state.uploads = state.uploads.filter(function (entry) { return entry.id !== item.id; });
    renderUploads();
  }

  function retryUpload(item) {
    if (!item.file) return;
    item.state = "queued";
    item.error = "";
    item.progress = 0;
    item.uploadId = null;
    renderUploads();
    void uploadFile(item);
  }

  function startUploads(fileList, replaceDocumentId) {
    var files = Array.prototype.slice.call(fileList || []);
    if (files.length === 0) return;
    var accepted = [];
    files.forEach(function (file) {
      if (!Lib.isSupportedFile(file.name)) {
        state.uploads.unshift({
          id: ++state.uploadSeq,
          name: file.name,
          state: "error",
          progress: 0,
          error: t("unsupported", { name: file.name }),
          file: null,
        });
        return;
      }
      var item = {
        id: ++state.uploadSeq,
        name: file.name,
        file: file,
        size: file.size,
        state: "queued",
        progress: 0,
        error: "",
        uploadId: null,
        collectionId: state.collectionId,
        replaceDocumentId: replaceDocumentId || null,
      };
      state.uploads.push(item);
      accepted.push(item);
    });
    renderUploads();
    accepted.forEach(function (item) {
      void uploadFile(item);
    });
  }

  function uploadFile(item) {
    var size = item.size;
    var plan = Lib.planChunks(size);
    if (!plan.chunks) {
      item.state = "error";
      item.error = "Empty file";
      renderUploads();
      return Promise.resolve();
    }
    var body = {
      name: item.name,
      size: size,
      chunks: plan.chunks,
      collectionId: item.collectionId || undefined,
    };
    if (item.replaceDocumentId) body.replaceDocumentId = item.replaceDocumentId;
    return api("POST", "/uploads", body)
      .then(function (created) {
        item.uploadId = created.uploadId;
        item.chunkSize = created.chunkSize || plan.chunkSize;
        item.state = "uploading";
        renderUploads();
        var sequence = Promise.resolve();
        for (var index = 0; index < plan.chunks; index += 1) {
          (function (chunkIndex) {
            sequence = sequence.then(function () {
              var start = chunkIndex * item.chunkSize;
              var blob = item.file.slice(start, Math.min(size, start + item.chunkSize));
              return blob.arrayBuffer().then(function (buffer) {
                return api("PUT", "/uploads/" + encodeURIComponent(item.uploadId) + "/chunks/" + chunkIndex, {
                  data: base64FromArrayBuffer(buffer),
                });
              }).then(function () {
                item.progress = Math.min(0.95, (chunkIndex + 1) / plan.chunks * 0.95);
                renderUploads();
              });
            });
          })(index);
        }
        return sequence;
      })
      .then(function () {
        item.state = "indexing";
        item.progress = 0.97;
        renderUploads();
        return api("POST", "/uploads/" + encodeURIComponent(item.uploadId) + "/complete", {});
      })
      .then(function (result) {
        item.state = "done";
        item.progress = 1;
        item.error = "";
        status(t("imported", { name: (result && result.name) || item.name }));
        renderUploads();
        if (item.replaceDocumentId && state.selectedDocId === item.replaceDocumentId) {
          void openDocument(item.replaceDocumentId).then(function () {
            status(t("detailReplaced"));
          });
        } else if (state.view === "collection") {
          void loadDocuments();
          void loadCollections();
        }
        if (state.view === "detail") {
          void loadCollections();
        }
      })
      .catch(function (error) {
        item.state = "error";
        item.error = t("failedUpload", { name: item.name, message: Lib.errorMessage(error) });
        renderUploads();
      });
  }

  // -------------------------------------------------------------- artifacts

  function openArtifactPicker() {
    state.artifactOpen = true;
    state.artifactTarget = state.collectionId || "default";
    byId("kb-file-input").setAttribute("data-mode", "upload");
    renderArtifactPanel();
    void loadArtifacts();
  }

  function loadArtifacts() {
    return api("GET", "/artifacts", undefined, {
      search: state.artifactSearch,
      limit: 50,
    }).then(function (data) {
      state.artifactItems = (data && data.items) || [];
      state.artifactTotal = Number((data && data.total) || 0);
      renderArtifactPanel();
    }).catch(function (error) {
      showError(Lib.errorMessage(error));
      state.artifactItems = [];
      renderArtifactPanel();
    });
  }

  function renderArtifactPanel() {
    var panel = byId("kb-artifact-panel");
    clear(panel);
    panel.hidden = !state.artifactOpen;
    if (!state.artifactOpen) return;
    var searchInput = el("input", {
      className: "kb-input",
      type: "search",
      spellcheck: "false",
      placeholder: t("artifactPlaceholder"),
      value: state.artifactSearch,
    });
    searchInput.addEventListener("keydown", function (event) {
      if (event.key === "Enter") {
        state.artifactSearch = searchInput.value.trim();
        void loadArtifacts();
      }
    });
    var select = el("select", { className: "kb-select", "aria-label": t("artifactTarget") });
    state.collections.forEach(function (collection) {
      var option = el("option", { value: collection.id, text: collection.name });
      if (collection.id === state.artifactTarget) option.selected = true;
      select.appendChild(option);
    });
    select.addEventListener("change", function () { state.artifactTarget = select.value; });
    panel.appendChild(el("div", { className: "kb-panel-head" }, [
      el("span", { className: "kb-panel-title", text: t("artifactTitle") }),
      el("button", {
        className: "kb-btn",
        type: "button",
        text: t("detailCancel"),
        onClick: function () { state.artifactOpen = false; renderArtifactPanel(); },
      }),
    ]));
    panel.appendChild(el("div", { className: "kb-row" }, [
      searchInput,
      el("button", {
        className: "kb-btn",
        type: "button",
        text: t("artifactSearch"),
        onClick: function () {
          state.artifactSearch = searchInput.value.trim();
          void loadArtifacts();
        },
      }),
    ]));
    panel.appendChild(el("label", { className: "kb-field" }, [
      el("span", { className: "kb-muted", text: t("artifactTarget") }),
      select,
    ]));
    if (state.artifactItems.length === 0) {
      panel.appendChild(el("div", { className: "kb-muted", text: t("artifactEmpty") }));
      return;
    }
    state.artifactItems.forEach(function (artifact) {
      var row = el("div", { className: "kb-doc" }, [
        el("div", { className: "kb-doc-main" }, [
          el("span", { className: "kb-doc-title", text: artifact.filename || artifact.path }),
          artifact.description || artifact.title ? el("span", { className: "kb-doc-desc", text: artifact.description || artifact.title }) : null,
          el("span", { className: "kb-doc-meta" }, [
            el("span", { className: "kb-pill", text: artifact.type || "" }),
            el("span", { className: "kb-pill", text: "#" + artifact.taskId }),
            el("span", { className: "kb-pill", text: Lib.formatTime(artifact.deliveredAt) }),
          ]),
        ]),
      ]);
      var btn = el("button", {
        className: "kb-btn",
        type: "button",
        text: t("artifactImport"),
        onClick: function () {
          showError("");
          btn.disabled = true;
          void api("POST", "/documents/from-artifact", {
            artifactId: artifact.id,
            collectionId: state.artifactTarget || state.collectionId,
          }).then(function (result) {
            status(t("artifactImported", { name: (result && result.name) || artifact.filename }));
            state.artifactOpen = false;
            renderArtifactPanel();
            return Promise.all([loadDocuments(), loadCollections()]);
          }).catch(function (error) {
            btn.disabled = false;
            showError(Lib.errorMessage(error));
          });
        },
      });
      row.appendChild(btn);
      panel.appendChild(row);
    });
  }

  // ------------------------------------------------------------------ render

  function render() {
    applyLabels();
    renderBanner();
    byId("home-view").hidden = state.view !== "home";
    byId("collection-view").hidden = state.view !== "collection";
    byId("detail-view").hidden = state.view !== "detail";
    if (state.view === "home") renderHome();
    renderUploads();
    if (state.view === "collection") {
      byId("kb-breadcrumb").textContent = state.collection ? state.collection.name : "";
      renderSearchResults();
      renderArtifactPanel();
      byId("kb-file-input").setAttribute("data-replace", "");
    }
    if (state.view === "detail") renderDetail();
  }

  function requestPendingArtifact(artifactId, filename) {
    if (!Lib.validateDocumentId(artifactId)) return;
    // Artifact ids are opaque `art-<hex>` tokens but may contain other safe
    // id characters; allow a broader safe pattern than document ids.
    if (!/^[A-Za-z0-9._:-]{1,160}$/.test(artifactId)) return;
    state.pendingArtifact = { artifactId: artifactId, filename: filename || "" };
    void applyPendingArtifact();
  }

  function applyPendingArtifact() {
    var pending = state.pendingArtifact;
    if (!pending) return;
    if (!state.collections.length) {
      void api("GET", "/collections").then(function (data) {
        state.pendingArtifact = null;
        state.collections = (data && data.collections) || [];
        state.collectionId = "default";
        state.collection = null;
        state.collections.forEach(function (item) {
          if (item.id === "default") state.collection = item;
        });
        state.view = "collection";
        render();
        state.artifactOpen = true;
        state.artifactTarget = "default";
        state.artifactSearch = pending.filename || "";
        renderArtifactPanel();
        void loadArtifacts();
        status(t("pendingArtifactHint"));
      }).catch(function (error) { showError(Lib.errorMessage(error)); });
      return;
    }
    state.pendingArtifact = null;
    var target = state.collectionId || "default";
    state.collectionId = target;
    state.view = "collection";
    state.collections.forEach(function (item) {
      if (item.id === target) state.collection = item;
    });
    render();
    state.artifactOpen = true;
    state.artifactTarget = target;
    state.artifactSearch = pending.filename || "";
    renderArtifactPanel();
    void loadArtifacts();
    status(t("pendingArtifactHint"));
  }

  function onWindowMessage(event) {
    if (!window.parent || window.parent === window || event.source !== window.parent) return;
    var data = event.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "xgrass.knowledgePendingArtifact" && typeof data.artifactId === "string") {
      requestPendingArtifact(data.artifactId, typeof data.filename === "string" ? data.filename : "");
    }
  }

  // ------------------------------------------------------------------- focus

  function handleFocusIntent(intent) {
    if (!intent || typeof intent !== "object") return;
    if (intent.kind === "document" && Lib.validateDocumentId(intent.id)) {
      if (!state.collections.length) {
        void loadCollections().then(function () {
          void openDocument(intent.id);
        });
      } else {
        void openDocument(intent.id);
      }
    } else if (intent.kind === "collection" && intent.id) {
      if (!state.collections.length) {
        void loadCollections().then(function () { enterCollection(intent.id); });
      } else {
        enterCollection(intent.id);
      }
    }
  }

  function pollFocus() {
    if (!access || state.focusStopped) return;
    fetch(focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 }), {
      method: "GET",
      headers: { "x-knowledge-access": access },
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

  // ------------------------------------------------------------------ wiring

  // Re-render every visible string after the host locale changes (live, no reload).
  function relocalize() {
    applyLabels();
    byId("kb-dropzone").textContent = t("dropHint");
    render();
    if (state.view === "collection") renderDocuments();
    if (state.view === "detail") renderPages();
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
    state.query = "";
    if (!access) {
      showError(t("noAccess"));
      return;
    }
    window.addEventListener("message", onWindowMessage);
    try {
      var pendingRaw = window.localStorage.getItem("xgrass.knowledgePendingArtifact");
      if (pendingRaw) {
        window.localStorage.removeItem("xgrass.knowledgePendingArtifact");
        var pendingValue = JSON.parse(pendingRaw);
        if (pendingValue && typeof pendingValue.artifactId === "string") {
          state.pendingArtifact = {
            artifactId: pendingValue.artifactId,
            filename: typeof pendingValue.filename === "string" ? pendingValue.filename : "",
          };
        }
      }
    } catch (error) { /* storage unavailable */ }
    byId("kb-refresh").addEventListener("click", function () {
      showError("");
      if (state.view === "home") void loadCollections();
      else if (state.view === "collection") void loadDocuments();
      else if (state.selectedDocId) void openDocument(state.selectedDocId);
    });
    byId("kb-search-btn").addEventListener("click", runSearch);
    byId("kb-search").addEventListener("keydown", function (event) {
      if (event.key === "Enter") runSearch();
    });
    byId("kb-import-btn").addEventListener("click", function () {
      byId("kb-file-input").click();
    });
    byId("kb-file-input").addEventListener("change", function (event) {
      var input = event.target;
      var files = input.files;
      var replaceId = input.getAttribute("data-replace-doc") || null;
      startUploads(files, replaceId);
      input.value = "";
      input.removeAttribute("data-replace-doc");
    });
    byId("kb-artifact-btn").addEventListener("click", openArtifactPicker);
    byId("kb-prev").addEventListener("click", function () {
      state.offset = Math.max(0, state.offset - state.limit);
      void loadDocuments();
    });
    byId("kb-next").addEventListener("click", function () {
      if (!state.hasMore) return;
      state.offset += state.limit;
      void loadDocuments();
    });
    byId("kb-detail-back").addEventListener("click", function () {
      state.view = "collection";
      state.selectedDocId = null;
      state.detail = null;
      state.editOpen = false;
      state.moveOpen = false;
      render();
      void loadDocuments();
    });
    var collectionView = byId("collection-view");
    collectionView.addEventListener("dragover", function (event) {
      if (state.view !== "collection") return;
      event.preventDefault();
      byId("kb-dropzone").hidden = false;
    });
    collectionView.addEventListener("dragleave", function (event) {
      if (event.target === collectionView) byId("kb-dropzone").hidden = true;
    });
    collectionView.addEventListener("drop", function (event) {
      event.preventDefault();
      byId("kb-dropzone").hidden = true;
      if (event.dataTransfer && event.dataTransfer.files) {
        startUploads(event.dataTransfer.files, null);
      }
    });
    byId("kb-dropzone").textContent = t("dropHint");
    // Document detail file input handles replacement using the same upload path.
    var detailReplace = function () {
      var input = byId("kb-file-input");
      input.setAttribute("data-replace-doc", state.selectedDocId || "");
      input.click();
    };
    byId("kb-detail-actions").addEventListener("click", function (event) {
      var target = event.target;
      if (target && target.getAttribute && target.getAttribute("data-action") === "replace") {
        detailReplace();
      }
    });
    byId("kb-pages-controls").addEventListener("keydown", function (event) {
      if (event.key === "Enter" && event.target && event.target.tagName === "INPUT") {
        state.pageQuery = event.target.value.trim() || "1";
        void loadPages();
      }
    });
    // Start on the collection home.
    var initial = api("GET", "/collections")
      .then(function (data) {
        state.collections = (data && data.collections) || [];
        state.view = "home";
        renderHome();
        byId("home-view").hidden = false;
        byId("collection-view").hidden = true;
        byId("detail-view").hidden = true;
      })
      .catch(function (error) {
        showError(Lib.errorMessage(error));
      });
    void initial.then(function () {
      if (state.pendingArtifact) applyPendingArtifact();
    });
    if (window.parent === window) {
      var native = window.xgrassTasksNative;
      if (native && typeof native.postMessage === "function") {
        try {
          native.onmessage = function (event) {
            var data = event && event.data;
            if (typeof data === "string") {
              try { data = JSON.parse(data); } catch (error) { return; }
            }
            if (!data || typeof data !== "object") return;
            if (data.type === "xgrass.knowledgePendingArtifact" && typeof data.artifactId === "string") {
              requestPendingArtifact(data.artifactId, typeof data.filename === "string" ? data.filename : "");
            }
          };
          native.postMessage(JSON.stringify({ type: "xgrass.tasksReady" }));
        } catch (error) { /* ignore */ }
      }
    }
    pollFocus();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
