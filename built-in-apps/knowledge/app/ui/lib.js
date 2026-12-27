(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.KnowledgeLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  /* ------------------------------------------------------------------ *
   * Transport / formatting helpers (contract layer, unchanged exports)  *
   * ------------------------------------------------------------------ */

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

  function formatTime(value) {
    var date = new Date(value);
    if (!value || Number.isNaN(date.getTime())) return String(value || "");
    try {
      return date.toLocaleString();
    } catch (error) {
      return date.toISOString();
    }
  }

  function formatBytes(value) {
    var bytes = Number(value);
    if (!Number.isFinite(bytes) || bytes < 0) return "";
    if (bytes < 1024) return bytes + " B";
    if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
    return (bytes / (1024 * 1024)).toFixed(1) + " MB";
  }

  var SUPPORTED_EXTENSIONS = ["pdf", "docx", "pptx", "md", "markdown", "txt"];

  function fileExtension(name) {
    var raw = String(name || "").trim();
    var slash = Math.max(raw.lastIndexOf("/"), raw.lastIndexOf("\\"));
    var base = slash === -1 ? raw : raw.slice(slash + 1);
    var dot = base.lastIndexOf(".");
    if (dot <= 0 || dot === base.length - 1) return "";
    return base.slice(dot + 1).toLowerCase();
  }

  function isSupportedFile(name) {
    return SUPPORTED_EXTENSIONS.indexOf(fileExtension(name)) !== -1;
  }

  function fileTypeLabel(name) {
    var ext = fileExtension(name);
    if (!ext) return "FILE";
    if (ext === "markdown") return "MD";
    return ext.toUpperCase();
  }

  var DEFAULT_CHUNK_SIZE = 512 * 1024;

  function planChunks(size, chunkSize) {
    var total = Number(size);
    if (!Number.isFinite(total) || total <= 0) return { chunks: 0, chunkSize: 0 };
    var sizeLimit = Number(chunkSize) > 0 ? Math.floor(Number(chunkSize)) : DEFAULT_CHUNK_SIZE;
    return { chunks: Math.ceil(total / sizeLimit), chunkSize: sizeLimit };
  }

  function uploadFailureMessage(fileName, error) {
    return "Upload failed for " + fileName + ": " + errorMessage(error);
  }

  function validateDocumentId(id) {
    return typeof id === "string" && id.length > 0 && id.length <= 200 && /^[A-Za-z0-9._-]+$/.test(id);
  }

  function validateArtifactId(id) {
    return typeof id === "string" && /^[A-Za-z0-9._:-]{1,160}$/.test(id);
  }

  function isMobileViewport(width) {
    var value = Number(width);
    return Number.isFinite(value) && value > 0 && value <= 640;
  }

  function pdfPageSpec(totalPages) {
    var total = Number(totalPages);
    if (!Number.isFinite(total) || total <= 0) return "1";
    return total <= 10 ? "1-" + total : "1-8";
  }

  /* ------------------------------------------------------------------ *
   * Layout                                                              *
   * ------------------------------------------------------------------ */

  // stack  (<720)  : one column at a time, with a back button
  // two    (<1100) : list + reader, collection tree becomes a drawer
  // full   (>=1100): tree + list + reader
  function layoutMode(width) {
    var value = Number(width);
    if (!Number.isFinite(value) || value <= 0) return "full";
    if (value < 720) return "stack";
    if (value < 1100) return "two";
    return "full";
  }

  /* ------------------------------------------------------------------ *
   * Time                                                                *
   * ------------------------------------------------------------------ */

  function formatRelative(value, lang, now) {
    var date = new Date(value);
    if (!value || Number.isNaN(date.getTime())) return "";
    var ref = typeof now === "number" ? now : Date.now();
    var zh = lang !== "en";
    var sec = Math.round((ref - date.getTime()) / 1000);
    if (sec < 45) return zh ? "刚刚" : "just now";
    var min = Math.round(sec / 60);
    if (min < 60) return zh ? min + " 分钟前" : min + " min ago";
    var hr = Math.round(min / 60);
    if (hr < 24) return zh ? hr + " 小时前" : hr + "h ago";
    var day = Math.round(hr / 24);
    if (day < 7) return zh ? day + " 天前" : day + "d ago";
    return date.toISOString().slice(0, 10);
  }

  /* ------------------------------------------------------------------ *
   * Document status / sorting                                           *
   * ------------------------------------------------------------------ */

  // The stored record only ever carries "completed"; indexing / failed are
  // derived from what the UI itself is doing (uploads, reindex) plus any
  // explicit status a future backend may send.
  function documentStatus(doc, ctx) {
    var context = ctx || {};
    var id = doc && doc.id;
    var raw = String((doc && doc.status) || "").toLowerCase();
    if ((context.failedIds || []).indexOf(id) !== -1) return "failed";
    if ((context.indexingIds || []).indexOf(id) !== -1) return "indexing";
    if (raw === "failed" || raw === "error") return "failed";
    if (raw === "indexing" || raw === "pending" || raw === "processing" || raw === "queued") return "indexing";
    if (doc && doc.page_count === 0) return "failed";
    return "ready";
  }

  function sortDocuments(docs, key, dir) {
    var list = (docs || []).map(function (doc, index) { return { doc: doc, index: index }; });
    var sign = dir === "asc" ? 1 : -1;
    function value(doc) {
      if (key === "name") return String(doc.name || "").toLowerCase();
      if (key === "pages") return Number(doc.page_count) || 0;
      if (key === "type") return fileTypeLabel(doc.name);
      return String(doc.created_at || "");
    }
    list.sort(function (a, b) {
      var left = value(a.doc);
      var right = value(b.doc);
      if (left < right) return -1 * sign;
      if (left > right) return 1 * sign;
      return a.index - b.index;
    });
    return list.map(function (item) { return item.doc; });
  }

  /* ------------------------------------------------------------------ *
   * Multi-select state machine (immutable)                              *
   * ------------------------------------------------------------------ *
   * { ids: [ordered selection], anchor: id | null }                     */

  function selectionEmpty() {
    return { ids: [], anchor: null };
  }

  function selectionHas(sel, id) {
    return sel.ids.indexOf(id) !== -1;
  }

  function selectionSet(sel, id) {
    return { ids: [id], anchor: id };
  }

  function selectionToggle(sel, id) {
    var ids = sel.ids.slice();
    var at = ids.indexOf(id);
    if (at === -1) ids.push(id);
    else ids.splice(at, 1);
    return { ids: ids, anchor: id };
  }

  function selectionRange(sel, order, id) {
    var to = order.indexOf(id);
    if (to === -1) return sel;
    var anchor = sel.anchor !== null && order.indexOf(sel.anchor) !== -1 ? sel.anchor : id;
    var from = order.indexOf(anchor);
    var lo = Math.min(from, to);
    var hi = Math.max(from, to);
    return { ids: order.slice(lo, hi + 1), anchor: anchor };
  }

  function selectionAll(order) {
    return { ids: order.slice(), anchor: order.length ? order[0] : null };
  }

  function selectionPrune(sel, order) {
    var ids = sel.ids.filter(function (id) { return order.indexOf(id) !== -1; });
    var anchor = sel.anchor !== null && order.indexOf(sel.anchor) !== -1 ? sel.anchor : null;
    return { ids: ids, anchor: anchor };
  }

  // none | some | all  (drives the tri-state header checkbox)
  function selectionState(sel, order) {
    var count = order.filter(function (id) { return sel.ids.indexOf(id) !== -1; }).length;
    if (count === 0) return "none";
    return count === order.length ? "all" : "some";
  }

  function selectionToggleAll(sel, order) {
    return selectionState(sel, order) === "all" ? selectionEmpty() : selectionAll(order);
  }

  // Plain click replaces, Ctrl/Cmd toggles, Shift extends a range.
  function selectionClick(sel, order, id, mods) {
    var m = mods || {};
    if (m.shift) return selectionRange(sel, order, id);
    if (m.ctrl || m.meta) return selectionToggle(sel, id);
    return selectionSet(sel, id);
  }

  function summarizeBatch(results) {
    var ok = 0;
    var failedIds = [];
    (results || []).forEach(function (entry) {
      if (entry && entry.ok) ok += 1;
      else failedIds.push(entry && entry.id);
    });
    return { ok: ok, failed: failedIds.length, failedIds: failedIds, total: ok + failedIds.length };
  }

  /* ------------------------------------------------------------------ *
   * Upload queue state machine                                          *
   * ------------------------------------------------------------------ */

  function createUploadItem(id, meta) {
    var m = meta || {};
    return {
      id: id,
      name: String(m.name || ""),
      size: Number(m.size) || 0,
      state: "queued",
      progress: 0,
      chunks: 0,
      chunksDone: 0,
      uploadId: null,
      collectionId: m.collectionId || null,
      replaceDocumentId: m.replaceDocumentId || null,
      errorCode: "",
      error: "",
      attempts: 0,
    };
  }

  function copyItem(item) {
    var out = {};
    Object.keys(item).forEach(function (key) { out[key] = item[key]; });
    return out;
  }

  function isActiveUpload(item) {
    return item.state === "uploading" || item.state === "indexing";
  }

  // Events: start, created{uploadId,chunks}, chunk{index}, indexing,
  //         done, fail{code,message}, cancel, retry. Invalid moves are no-ops.
  function uploadStep(item, event) {
    var next = copyItem(item);
    var type = event && event.type;
    if (type === "start" && item.state === "queued") {
      next.state = "uploading";
      next.progress = 0;
      return next;
    }
    if (type === "created" && item.state === "uploading") {
      next.uploadId = event.uploadId || null;
      next.chunks = Number(event.chunks) || item.chunks;
      return next;
    }
    if (type === "chunk" && item.state === "uploading") {
      var total = item.chunks > 0 ? item.chunks : 1;
      next.chunksDone = Math.min(total, Math.max(item.chunksDone, Number(event.index) + 1));
      next.progress = Math.min(0.95, (next.chunksDone / total) * 0.95);
      return next;
    }
    if (type === "indexing" && item.state === "uploading") {
      next.state = "indexing";
      next.progress = 0.97;
      return next;
    }
    if (type === "done" && (item.state === "indexing" || item.state === "uploading")) {
      next.state = "done";
      next.progress = 1;
      next.errorCode = "";
      next.error = "";
      return next;
    }
    if (type === "fail" && (item.state === "queued" || isActiveUpload(item))) {
      next.state = "error";
      next.errorCode = String((event && event.code) || "");
      next.error = String((event && event.message) || "");
      return next;
    }
    if (type === "cancel" && (item.state === "queued" || isActiveUpload(item))) {
      next.state = "cancelled";
      return next;
    }
    if (type === "retry" && (item.state === "error" || item.state === "cancelled")) {
      next.state = "queued";
      next.progress = 0;
      next.chunks = 0;
      next.chunksDone = 0;
      next.uploadId = null;
      next.errorCode = "";
      next.error = "";
      next.attempts = item.attempts + 1;
      return next;
    }
    return item;
  }

  // Ids of queued items that may start now, keeping at most maxActive running.
  function nextToStart(items, maxActive) {
    var limit = Number(maxActive) > 0 ? Math.floor(Number(maxActive)) : 1;
    var active = items.filter(isActiveUpload).length;
    var room = Math.max(0, limit - active);
    return items
      .filter(function (item) { return item.state === "queued"; })
      .slice(0, room)
      .map(function (item) { return item.id; });
  }

  function uploadQueueSummary(items) {
    var summary = { total: items.length, queued: 0, active: 0, done: 0, failed: 0, cancelled: 0, progress: 0 };
    var counted = 0;
    var sum = 0;
    items.forEach(function (item) {
      if (item.state === "queued") summary.queued += 1;
      else if (isActiveUpload(item)) summary.active += 1;
      else if (item.state === "done") summary.done += 1;
      else if (item.state === "error") summary.failed += 1;
      else if (item.state === "cancelled") summary.cancelled += 1;
      if (item.state !== "cancelled") {
        counted += 1;
        sum += item.state === "done" ? 1 : item.progress || 0;
      }
    });
    summary.progress = counted ? sum / counted : 0;
    summary.busy = summary.queued + summary.active > 0;
    return summary;
  }

  // Map a transport error to a message key the UI translates.
  function classifyError(error) {
    if (!error) return "unknown";
    var code = String(error.code || "").toLowerCase();
    var table = {
      payload_too_large: "tooLarge",
      unsupported: "unsupported",
      extract_failed: "extract",
      validation: "validation",
      invalid_arguments: "validation",
      confirm_required: "validation",
      io: "disk",
      not_found: "expired",
      unauthorized: "auth",
      rate_limited: "busy",
      service_failed: "service",
      already_exists: "exists",
      source_unavailable: "source",
      empty: "empty",
      network: "network",
    };
    if (table[code]) return table[code];
    var status = Number(error.status);
    if (status === 413) return "tooLarge";
    if (status === 401 || status === 403) return "auth";
    if (status === 404) return "expired";
    if (status === 429) return "busy";
    if (status >= 500) return "service";
    if (!code && !status) return "network";
    return "unknown";
  }

  /* ------------------------------------------------------------------ *
   * Search: grouping and hit highlighting                               *
   * ------------------------------------------------------------------ */

  function groupSearchResults(data, collectionNameOf) {
    var docs = (data && data.documents) || [];
    var groups = [];
    docs.forEach(function (doc) {
      if (!doc || !validateDocumentId(doc.id)) return;
      var seen = {};
      var matches = [];
      (doc.matches || []).forEach(function (match) {
        var page = Number(match && (match.page || match.pageNo)) || 1;
        if (seen[page]) return;
        seen[page] = true;
        matches.push({
          docId: doc.id,
          page: page,
          title: String((match && match.title) || ""),
          snippet: String((match && match.snippet) || ""),
        });
      });
      groups.push({
        docId: doc.id,
        name: String(doc.name || doc.id),
        collectionId: doc.collectionId || "",
        collectionName: collectionNameOf ? String(collectionNameOf(doc.collectionId) || "") : "",
        matches: matches,
      });
    });
    var hits = [];
    groups.forEach(function (group, groupIndex) {
      group.matches.forEach(function (match, matchIndex) {
        hits.push({ docId: group.docId, page: match.page, groupIndex: groupIndex, matchIndex: matchIndex });
      });
    });
    return { groups: groups, hits: hits, hitCount: hits.length, total: Number(data && data.total) || groups.length };
  }

  function queryTokens(query) {
    var seen = {};
    var out = [];
    String(query || "")
      .toLowerCase()
      .split(/\s+/)
      .forEach(function (token) {
        if (!token || seen[token] || out.length >= 8) return;
        seen[token] = true;
        out.push(token);
      });
    return out;
  }

  // [start, end) ranges of every query token inside text, merged.
  function highlightRanges(text, query) {
    var source = String(text || "");
    var tokens = queryTokens(query);
    if (!source || tokens.length === 0) return [];
    var lower = source.toLowerCase();
    if (lower.length !== source.length) lower = source;
    var ranges = [];
    tokens.forEach(function (token) {
      var from = 0;
      while (from <= lower.length - token.length) {
        var at = lower.indexOf(token, from);
        if (at === -1) break;
        ranges.push([at, at + token.length]);
        from = at + token.length;
      }
    });
    ranges.sort(function (a, b) { return a[0] - b[0] || a[1] - b[1]; });
    var merged = [];
    ranges.forEach(function (range) {
      var last = merged[merged.length - 1];
      if (last && range[0] <= last[1]) last[1] = Math.max(last[1], range[1]);
      else merged.push([range[0], range[1]]);
    });
    return merged;
  }

  function splitByRanges(text, ranges) {
    var source = String(text || "");
    var out = [];
    var cursor = 0;
    (ranges || []).forEach(function (range) {
      if (range[0] > cursor) out.push({ text: source.slice(cursor, range[0]), hit: false });
      out.push({ text: source.slice(range[0], range[1]), hit: true });
      cursor = range[1];
    });
    if (cursor < source.length) out.push({ text: source.slice(cursor), hit: false });
    return out;
  }

  /* ------------------------------------------------------------------ *
   * Keyboard navigation: roving lists and the collection tree           *
   * ------------------------------------------------------------------ */

  // New index for a roving-tabindex list, or -1 when the key is not handled.
  function rovingIndex(current, length, key) {
    var count = Number(length);
    if (!Number.isFinite(count) || count <= 0) return -1;
    var at = Number(current);
    if (!Number.isFinite(at) || at < 0) at = 0;
    if (key === "ArrowDown") return Math.min(count - 1, at + 1);
    if (key === "ArrowUp") return Math.max(0, at - 1);
    if (key === "Home") return 0;
    if (key === "End") return count - 1;
    if (key === "PageDown") return Math.min(count - 1, at + 10);
    if (key === "PageUp") return Math.max(0, at - 10);
    return -1;
  }

  function treeVisibleRows(rows, expanded) {
    var byId = {};
    rows.forEach(function (row) { byId[row.id] = row; });
    return rows.filter(function (row) {
      var parent = row.parentId;
      while (parent) {
        if (expanded.indexOf(parent) === -1) return false;
        parent = byId[parent] ? byId[parent].parentId : null;
      }
      return true;
    });
  }

  // rows: depth-first [{ id, parentId|null }]. Returns the id to focus and the
  // new expanded set; unknown keys leave both untouched.
  function treeKey(rows, expanded, currentId, key) {
    var open = expanded.slice();
    var visible = treeVisibleRows(rows, open);
    if (visible.length === 0) return { focusId: null, expanded: open };
    var at = 0;
    visible.forEach(function (row, index) { if (row.id === currentId) at = index; });
    var current = visible[at];
    var hasChildren = rows.some(function (row) { return row.parentId === current.id; });
    var focusAt = at;
    if (key === "ArrowDown") focusAt = Math.min(visible.length - 1, at + 1);
    else if (key === "ArrowUp") focusAt = Math.max(0, at - 1);
    else if (key === "Home") focusAt = 0;
    else if (key === "End") focusAt = visible.length - 1;
    else if (key === "ArrowRight") {
      if (hasChildren && open.indexOf(current.id) === -1) {
        open.push(current.id);
      } else if (hasChildren) {
        var child = visible[at + 1];
        if (child && child.parentId === current.id) focusAt = at + 1;
      }
    } else if (key === "ArrowLeft") {
      if (hasChildren && open.indexOf(current.id) !== -1) {
        open.splice(open.indexOf(current.id), 1);
      } else if (current.parentId) {
        visible.forEach(function (row, index) { if (row.id === current.parentId) focusAt = index; });
      }
    }
    return { focusId: visible[focusAt].id, expanded: open };
  }

  /* ------------------------------------------------------------------ *
   * Command palette                                                     *
   * ------------------------------------------------------------------ */

  function fuzzyScore(query, text) {
    var q = String(query || "").trim().toLowerCase();
    var t = String(text || "").toLowerCase();
    if (!q) return 1;
    if (!t) return -1;
    var at = t.indexOf(q);
    if (at !== -1) return 100 - Math.min(at, 50) + (at === 0 ? 20 : 0);
    var cursor = 0;
    var bonus = 0;
    var previous = -2;
    for (var i = 0; i < q.length; i += 1) {
      var found = t.indexOf(q.charAt(i), cursor);
      if (found === -1) return -1;
      if (found === previous + 1) bonus += 3;
      previous = found;
      cursor = found + 1;
    }
    return 10 + bonus;
  }

  function rankCommands(commands, query) {
    var ranked = [];
    (commands || []).forEach(function (command, index) {
      var label = fuzzyScore(query, command.label);
      var words = command.keywords ? fuzzyScore(query, command.keywords) - 5 : -1;
      var score = Math.max(label, words);
      if (score > 0) ranked.push({ command: command, score: score, index: index });
    });
    ranked.sort(function (a, b) { return b.score - a.score || a.index - b.index; });
    return ranked.map(function (entry) { return entry.command; });
  }

  /* ------------------------------------------------------------------ *
   * Reader: outline and page windows                                    *
   * ------------------------------------------------------------------ */

  function flattenOutline(structure) {
    var out = [];
    function walk(node, level) {
      if (!node || typeof node !== "object") return;
      if (Array.isArray(node)) {
        node.forEach(function (child) { walk(child, level); });
        return;
      }
      var start = Number(node.start_index) || 0;
      var end = Number(node.end_index) || start;
      var titled = Boolean(node.title);
      if (titled) {
        out.push({ title: String(node.title), start: start, end: end, level: level, nodeId: String(node.node_id || "") });
      }
      (node.nodes || []).forEach(function (child) { walk(child, titled ? level + 1 : level); });
    }
    walk(structure, 0);
    return out;
  }

  function clampPage(page, total) {
    var count = Number(total);
    var value = Math.floor(Number(page));
    if (!Number.isFinite(value) || value < 1) value = 1;
    if (Number.isFinite(count) && count >= 1 && value > count) value = count;
    return value;
  }

  function pageNumbers(total, cap) {
    var count = Math.floor(Number(total));
    if (!Number.isFinite(count) || count < 1) return [];
    var limit = Number(cap) > 0 ? Math.floor(Number(cap)) : 2000;
    var out = [];
    for (var page = 1; page <= Math.min(count, limit); page += 1) out.push(page);
    return out;
  }

  // Page spec for reading `size` pages starting at `page`.
  function pageWindow(page, total, size) {
    var start = clampPage(page, total);
    var span = Number(size) > 0 ? Math.floor(Number(size)) : 1;
    var count = Number(total);
    var end = Number.isFinite(count) && count >= 1 ? Math.min(count, start + span - 1) : start + span - 1;
    return { start: start, end: end, spec: start === end ? String(start) : start + "-" + end };
  }

  /* ------------------------------------------------------------------ *
   * Drag and drop                                                       *
   * ------------------------------------------------------------------ */

  var DOC_DRAG_TYPE = "application/x-xgrass-kb-docs";

  function isFileDrag(types) {
    var list = Array.prototype.slice.call(types || []);
    return list.indexOf("Files") !== -1;
  }

  function encodeDragDocs(ids) {
    return JSON.stringify((ids || []).filter(validateDocumentId).slice(0, 200));
  }

  function decodeDragDocs(raw) {
    try {
      var value = JSON.parse(String(raw || "[]"));
      if (!Array.isArray(value)) return [];
      return value.filter(validateDocumentId).slice(0, 200);
    } catch (error) {
      return [];
    }
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    errorMessage: errorMessage,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    hostFocusPath: hostFocusPath,
    formatTime: formatTime,
    formatBytes: formatBytes,
    SUPPORTED_EXTENSIONS: SUPPORTED_EXTENSIONS,
    fileExtension: fileExtension,
    isSupportedFile: isSupportedFile,
    fileTypeLabel: fileTypeLabel,
    DEFAULT_CHUNK_SIZE: DEFAULT_CHUNK_SIZE,
    planChunks: planChunks,
    uploadFailureMessage: uploadFailureMessage,
    validateDocumentId: validateDocumentId,
    validateArtifactId: validateArtifactId,
    isMobileViewport: isMobileViewport,
    pdfPageSpec: pdfPageSpec,
    layoutMode: layoutMode,
    formatRelative: formatRelative,
    documentStatus: documentStatus,
    sortDocuments: sortDocuments,
    selectionEmpty: selectionEmpty,
    selectionHas: selectionHas,
    selectionSet: selectionSet,
    selectionToggle: selectionToggle,
    selectionRange: selectionRange,
    selectionAll: selectionAll,
    selectionPrune: selectionPrune,
    selectionState: selectionState,
    selectionToggleAll: selectionToggleAll,
    selectionClick: selectionClick,
    summarizeBatch: summarizeBatch,
    createUploadItem: createUploadItem,
    uploadStep: uploadStep,
    nextToStart: nextToStart,
    uploadQueueSummary: uploadQueueSummary,
    classifyError: classifyError,
    groupSearchResults: groupSearchResults,
    queryTokens: queryTokens,
    highlightRanges: highlightRanges,
    splitByRanges: splitByRanges,
    rovingIndex: rovingIndex,
    treeVisibleRows: treeVisibleRows,
    treeKey: treeKey,
    fuzzyScore: fuzzyScore,
    rankCommands: rankCommands,
    flattenOutline: flattenOutline,
    clampPage: clampPage,
    pageNumbers: pageNumbers,
    pageWindow: pageWindow,
    DOC_DRAG_TYPE: DOC_DRAG_TYPE,
    isFileDrag: isFileDrag,
    encodeDragDocs: encodeDragDocs,
    decodeDragDocs: decodeDragDocs,
  };
});
