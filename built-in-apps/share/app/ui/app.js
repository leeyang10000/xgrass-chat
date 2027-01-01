(function () {
  "use strict";

  var Lib = window.ShareLib;
  var I18n = window.ShareI18n;
  var Icons = window.ShareIcons;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale()
    : ((navigator.language || "en").toLowerCase().indexOf("zh") === 0 ? "zh" : "en");

  function tr(key, params) { return I18n.t(lang, key, params); }

  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "share") + "/v1";

  var state = {
    pad: { text: "", rev: 0, updatedAt: 0 },
    files: [],
    search: "",
    selectedId: null,
    pane: "pad",
    conn: "connecting",
    dirty: false,
    saving: false,
    error: "",
    dragging: false,
    unloaded: false,
    saveTimer: null,
    sseController: null,
    sseTimer: null,
    sseBackoff: 1000,
    staleTimer: null,
  };

  function byId(id) { return document.getElementById(id); }

  function el(tag, attrs, children) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (value === undefined || value === null) return;
        if (key === "text") node.textContent = String(value);
        else if (key === "className") node.className = value;
        else if (key === "hidden") node.hidden = Boolean(value);
        else if (key === "disabled") node.disabled = Boolean(value);
        else node.setAttribute(key, String(value));
      });
    }
    (children || []).forEach(function (child) {
      if (child == null) return;
      node.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
    });
    return node;
  }

  function iconSpan(name) {
    var span = el("span", { className: "sh-ico", "aria-hidden": "true" });
    span.innerHTML = Icons.svg(name);
    return span;
  }

  function applyLabels() {
    document.title = tr("title");
    byId("sh-title").textContent = tr("title");
    byId("sh-tab-pad").textContent = tr("nav.pad");
    byId("sh-tab-files").textContent = tr("nav.files");
    byId("sh-files-title").textContent = tr("files.title");
    byId("sh-upload-label").textContent = tr("files.upload");
    byId("sh-upload").setAttribute("aria-label", tr("files.upload"));
    byId("sh-pad-title").textContent = tr("pad.label");
    var editor = byId("sh-editor");
    editor.setAttribute("aria-label", tr("pad.label"));
    editor.setAttribute("placeholder", tr("pad.placeholder"));
    var search = byId("sh-search");
    search.setAttribute("aria-label", tr("files.search"));
    search.setAttribute("placeholder", tr("files.searchPlaceholder"));
    byId("sh-search-clear").setAttribute("aria-label", tr("files.clearSearch"));
    byId("sh-drop-label").textContent = tr("files.drop");
    renderLive();
    renderFiles();
    renderFooter();
  }

  function setPane(pane) {
    state.pane = pane === "files" ? "files" : "pad";
    byId("sh-app").setAttribute("data-pane", state.pane);
    byId("sh-tab-pad").setAttribute("aria-selected", state.pane === "pad" ? "true" : "false");
    byId("sh-tab-files").setAttribute("aria-selected", state.pane === "files" ? "true" : "false");
  }

  function renderLive() {
    var live = byId("sh-live");
    live.setAttribute("data-state", state.conn);
    live.setAttribute("aria-label", tr("live." + state.conn));
    byId("sh-live-label").textContent = tr("live." + state.conn);
  }

  function renderBanner() {
    var banner = byId("sh-banner");
    if (!state.error) {
      banner.hidden = true;
      banner.textContent = "";
      return;
    }
    banner.hidden = false;
    banner.textContent = state.error;
  }

  function renderFooter() {
    byId("sh-foot-save").textContent = state.saving || state.dirty ? tr("foot.saving") : tr("foot.saved");
    byId("sh-foot-files").textContent = tr("foot.files", { count: state.files.length });
  }

  function renderFiles() {
    var list = byId("sh-file-list");
    var empty = byId("sh-files-empty");
    while (list.firstChild) list.removeChild(list.firstChild);
    var shown = Lib.filterFiles(state.files, state.search);
    var hasFiles = state.files.length > 0;
    empty.hidden = shown.length > 0;
    byId("sh-empty-title").textContent = hasFiles ? tr("files.noMatches") : tr("files.emptyTitle");
    byId("sh-empty-hint").textContent = hasFiles ? "" : tr("files.emptyHint");
    shown.forEach(function (file) {
      var row = el("div", {
        className: "sh-file",
        role: "listitem",
        "aria-selected": file.id === state.selectedId ? "true" : "false",
      });
      row.appendChild(iconSpan("file"));
      row.appendChild(el("span", { className: "sh-file-name", text: file.name, title: file.name }));
      row.appendChild(el("span", { className: "sh-file-meta", text: Lib.formatBytes(file.size) }));
      var actions = el("div", { className: "sh-file-actions" });
      var download = el("button", {
        type: "button",
        className: "sh-btn sh-icon-btn",
        "aria-label": tr("files.download", { name: file.name }),
      });
      download.appendChild(iconSpan("download"));
      download.addEventListener("click", function () { downloadFile(file); });
      var remove = el("button", {
        type: "button",
        className: "sh-btn sh-icon-btn",
        "aria-label": tr("files.delete", { name: file.name }),
      });
      remove.appendChild(iconSpan("trash"));
      remove.addEventListener("click", function () { confirmDelete(file); });
      actions.appendChild(download);
      actions.appendChild(remove);
      row.appendChild(actions);
      row.addEventListener("click", function (event) {
        if (event.target.closest("button")) return;
        state.selectedId = file.id;
        renderFiles();
      });
      list.appendChild(row);
    });
    byId("sh-drop").hidden = !state.dragging;
    renderFooter();
  }

  function parseJson(resp) {
    return resp.text().then(function (text) {
      var body = null;
      try { body = text ? JSON.parse(text) : null; } catch (error) { body = null; }
      if (!resp.ok) {
        var error = new Error((body && (body.message || body.code)) || ("HTTP " + resp.status));
        error.code = body && body.code;
        throw error;
      }
      return body;
    });
  }

  function loadAll() {
    return Promise.all([
      fetch(apiBase + "/pad", { cache: "no-store" }).then(parseJson),
      fetch(apiBase + "/files", { cache: "no-store" }).then(parseJson),
    ]).then(function (parts) {
      if (!state.dirty) {
        state.pad = parts[0];
        byId("sh-editor").value = state.pad.text || "";
      }
      state.files = (parts[1] && parts[1].files) || [];
      state.error = "";
      renderFiles();
      renderBanner();
    }).catch(function (error) {
      state.error = tr("error.load") + " " + Lib.errorMessage(error);
      renderBanner();
    });
  }

  function savePad() {
    if (!state.dirty || state.saving) return;
    state.saving = true;
    renderFooter();
    var text = byId("sh-editor").value;
    fetch(apiBase + "/pad", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ text: text, baseRev: state.pad.rev }),
    })
      .then(parseJson)
      .then(function (pad) {
        state.pad = pad;
        state.dirty = byId("sh-editor").value !== pad.text;
        state.saving = false;
        state.error = "";
        renderFooter();
        renderBanner();
        if (state.dirty) scheduleSave();
      })
      .catch(function (error) {
        state.saving = false;
        state.error = tr("error.save") + " " + Lib.errorMessage(error);
        renderFooter();
        renderBanner();
      });
  }

  function scheduleSave() {
    if (state.saveTimer !== null) window.clearTimeout(state.saveTimer);
    state.saveTimer = window.setTimeout(function () {
      state.saveTimer = null;
      savePad();
    }, 400);
  }

  function applyPad(pad) {
    if (!Lib.shouldApplyRemotePad({ rev: state.pad.rev, dirty: state.dirty, text: byId("sh-editor").value }, pad)) {
      return;
    }
    var editor = byId("sh-editor");
    var start = editor.selectionStart;
    var end = editor.selectionEnd;
    state.pad = pad;
    editor.value = pad.text || "";
    try { editor.setSelectionRange(start, end); } catch (error) { /* ignore */ }
    state.dirty = false;
    renderFooter();
  }

  function uploadFiles(fileList) {
    var files = Array.prototype.slice.call(fileList || []);
    if (!files.length) return;
    var chain = Promise.resolve();
    files.forEach(function (file) {
      chain = chain.then(function () {
        var name = Lib.sanitizeFileName(file.name);
        if (!name) return;
        return fetch(apiBase + "/files" + Lib.buildQuery({ name: name }), {
          method: "PUT",
          headers: { "content-type": file.type || "application/octet-stream", "x-share-name": encodeURIComponent(name) },
          body: file,
        }).then(parseJson);
      });
    });
    chain
      .then(loadAll)
      .catch(function (error) {
        state.error = tr("error.upload") + " " + Lib.errorMessage(error);
        renderBanner();
      });
  }

  function downloadFile(file) {
    var link = document.createElement("a");
    link.href = apiBase + "/files/" + encodeURIComponent(file.id);
    link.download = file.name;
    link.rel = "noopener";
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
  }

  function confirmDelete(file) {
    var dialog = byId("sh-dialog");
    while (dialog.firstChild) dialog.removeChild(dialog.firstChild);
    dialog.appendChild(el("h2", { id: "sh-dialog-title", className: "sh-dialog-title", text: tr("files.confirmDelete", { name: file.name }) }));
    var actions = el("div", { className: "sh-dialog-actions" });
    var cancel = el("button", { type: "button", className: "sh-btn", text: tr("files.cancel") });
    var ok = el("button", { type: "button", className: "sh-btn sh-btn-danger", text: tr("files.confirm") });
    cancel.addEventListener("click", function () { dialog.close(); });
    ok.addEventListener("click", function () {
      dialog.close();
      fetch(apiBase + "/files/" + encodeURIComponent(file.id), { method: "DELETE" })
        .then(parseJson)
        .then(loadAll)
        .catch(function (error) {
          state.error = tr("error.delete") + " " + Lib.errorMessage(error);
          renderBanner();
        });
    });
    actions.appendChild(cancel);
    actions.appendChild(ok);
    dialog.appendChild(actions);
    if (typeof dialog.showModal === "function") dialog.showModal();
  }

  function setConn(next) {
    if (state.conn === next) return;
    state.conn = next;
    renderLive();
  }

  function markDropped() {
    if (state.conn === "live" || state.conn === "connecting") setConn("reconnecting");
    if (state.staleTimer === null) {
      state.staleTimer = window.setTimeout(function () {
        state.staleTimer = null;
        if (state.conn === "reconnecting") setConn("stale");
      }, 12000);
    }
  }

  function scheduleSseReconnect() {
    if (state.unloaded) return;
    if (state.sseTimer !== null) window.clearTimeout(state.sseTimer);
    var delay = state.sseBackoff;
    state.sseBackoff = Math.min(state.sseBackoff * 2, 30000);
    state.sseTimer = window.setTimeout(function () { state.sseTimer = null; connectSse(); }, delay);
  }

  function handleSse(event) {
    var data = null;
    try { data = event.data ? JSON.parse(event.data) : null; } catch (error) { data = null; }
    if (event.event === "snapshot" && data) {
      if (!state.dirty && data.pad) applyPad(data.pad);
      if (data.files) state.files = data.files;
      renderFiles();
      return;
    }
    if (event.event === "pad" && data) applyPad(data);
    if (event.event === "files" && data && data.files) {
      state.files = data.files;
      renderFiles();
    }
  }

  function connectSse() {
    if (state.unloaded) return;
    if (state.sseController) {
      try { state.sseController.abort(); } catch (error) { /* ignore */ }
      state.sseController = null;
    }
    var controller = new AbortController();
    state.sseController = controller;
    fetch(apiBase + "/events", {
      method: "GET",
      headers: { accept: "text/event-stream", "Cache-Control": "no-store" },
      cache: "no-store",
      signal: controller.signal,
    })
      .then(function (resp) {
        if (!resp.ok) throw new Error("SSE HTTP " + resp.status);
        if (!resp.body || typeof resp.body.getReader !== "function") throw new Error("stream unavailable");
        state.sseBackoff = 1000;
        if (state.staleTimer !== null) {
          window.clearTimeout(state.staleTimer);
          state.staleTimer = null;
        }
        setConn("live");
        var reader = resp.body.getReader();
        var decoder = new TextDecoder("utf-8");
        var parser = Lib.createSseParser(handleSse);
        function pump() {
          return reader.read().then(function (result) {
            if (result.done) {
              parser.push(decoder.decode());
              parser.flush();
              return;
            }
            parser.push(decoder.decode(result.value, { stream: true }));
            return pump();
          });
        }
        return pump();
      })
      .then(function () {
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded) return;
        markDropped();
        scheduleSseReconnect();
      })
      .catch(function (error) {
        if (state.sseController === controller) state.sseController = null;
        if (state.unloaded) return;
        if (error && error.name === "AbortError") return;
        markDropped();
        scheduleSseReconnect();
      });
  }

  function bind() {
    Icons.hydrate(document);
    byId("sh-tab-pad").addEventListener("click", function () { setPane("pad"); });
    byId("sh-tab-files").addEventListener("click", function () { setPane("files"); });
    byId("sh-upload").addEventListener("click", function () { byId("sh-file-input").click(); });
    byId("sh-file-input").addEventListener("change", function (event) {
      uploadFiles(event.target.files);
      event.target.value = "";
    });
    byId("sh-search").addEventListener("input", function (event) {
      state.search = event.target.value;
      byId("sh-search-clear").hidden = !state.search;
      renderFiles();
    });
    byId("sh-search-clear").addEventListener("click", function () {
      state.search = "";
      byId("sh-search").value = "";
      byId("sh-search-clear").hidden = true;
      renderFiles();
      byId("sh-search").focus();
    });
    byId("sh-editor").addEventListener("input", function (event) {
      state.dirty = event.target.value !== (state.pad.text || "");
      scheduleSave();
      renderFooter();
    });
    var shell = byId("sh-app");
    var dragCount = 0;
    shell.addEventListener("dragenter", function (event) {
      event.preventDefault();
      dragCount += 1;
      state.dragging = true;
      byId("sh-drop").hidden = false;
    });
    shell.addEventListener("dragover", function (event) { event.preventDefault(); });
    shell.addEventListener("dragleave", function () {
      dragCount = Math.max(0, dragCount - 1);
      if (dragCount === 0) {
        state.dragging = false;
        byId("sh-drop").hidden = true;
      }
    });
    shell.addEventListener("drop", function (event) {
      event.preventDefault();
      dragCount = 0;
      state.dragging = false;
      byId("sh-drop").hidden = true;
      if (event.dataTransfer && event.dataTransfer.files) uploadFiles(event.dataTransfer.files);
    });
    window.addEventListener("pagehide", cleanup);
    window.addEventListener("beforeunload", cleanup);
  }

  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      applyLabels();
    });
    Theme.start();
  }

  function cleanup() {
    if (state.unloaded) return;
    state.unloaded = true;
    if (state.saveTimer !== null) window.clearTimeout(state.saveTimer);
    if (state.sseTimer !== null) window.clearTimeout(state.sseTimer);
    if (state.staleTimer !== null) window.clearTimeout(state.staleTimer);
    if (state.sseController) {
      try { state.sseController.abort(); } catch (error) { /* ignore */ }
    }
    if (state.dirty) savePad();
  }

  bind();
  applyLabels();
  setPane("pad");
  loadAll();
  connectSse();
  startTheme();
})();
