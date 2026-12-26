(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.KnowledgeLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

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

  function isMobileViewport(width) {
    var value = Number(width);
    return Number.isFinite(value) && value > 0 && value <= 640;
  }

  function pdfPageSpec(totalPages) {
    var total = Number(totalPages);
    if (!Number.isFinite(total) || total <= 0) return "1";
    return total <= 10 ? "1-" + total : "1-8";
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
    isMobileViewport: isMobileViewport,
    pdfPageSpec: pdfPageSpec,
  };
});
