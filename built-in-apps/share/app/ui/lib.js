(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.ShareLib = api;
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

  function createSseParser(onEvent) {
    var buffer = "";
    var eventName = "";
    var dataLines = [];

    function dispatch() {
      if (eventName || dataLines.length > 0) {
        onEvent({ event: eventName || "message", data: dataLines.join("\n") });
      }
      eventName = "";
      dataLines = [];
    }

    function push(chunk) {
      buffer += String(chunk || "");
      var lines = buffer.split(/\r?\n/);
      buffer = lines.pop() || "";
      for (var i = 0; i < lines.length; i += 1) {
        var line = lines[i];
        if (!line) {
          dispatch();
          continue;
        }
        if (line.charAt(0) === ":") continue;
        if (line.indexOf("event:") === 0) eventName = line.slice(6).trim();
        else if (line.indexOf("data:") === 0) dataLines.push(line.slice(5).replace(/^ /, ""));
      }
    }

    function flush() {
      if (buffer) {
        push("\n");
        buffer = "";
      }
      dispatch();
    }

    return { push: push, flush: flush };
  }

  function sanitizeFileName(raw) {
    var name = String(raw == null ? "" : raw).replace(/\\/g, "/");
    var slash = name.lastIndexOf("/");
    if (slash !== -1) name = name.slice(slash + 1);
    name = name.replace(/[\u0000-\u001f\u007f]/g, "").trim();
    if (!name || name === "." || name === "..") return "";
    if (name.length > 200) {
      var dot = name.lastIndexOf(".");
      var ext = dot > 0 && dot > name.length - 21 ? name.slice(dot) : "";
      name = name.slice(0, 200 - ext.length) + ext;
    }
    return name;
  }

  function formatBytes(n) {
    var value = Number(n);
    if (!isFinite(value) || value < 0) return "0 B";
    if (value < 1024) return Math.round(value) + " B";
    var units = ["KB", "MB", "GB"];
    var size = value / 1024;
    var unit = 0;
    while (size >= 1024 && unit < units.length - 1) {
      size /= 1024;
      unit += 1;
    }
    var digits = size >= 10 || unit === 0 ? 0 : 1;
    return size.toFixed(digits) + " " + units[unit];
  }

  function filterFiles(files, search) {
    var needle = String(search || "").trim().toLowerCase();
    var list = (files || []).slice();
    if (needle) {
      list = list.filter(function (file) {
        return String(file && file.name ? file.name : "").toLowerCase().indexOf(needle) !== -1;
      });
    }
    return list.sort(function (a, b) {
      var ta = Number(a && a.updatedAt) || 0;
      var tb = Number(b && b.updatedAt) || 0;
      if (tb !== ta) return tb - ta;
      return String(a.name || "").localeCompare(String(b.name || ""));
    });
  }

  function shouldApplyRemotePad(local, remote) {
    if (!remote || typeof remote.rev !== "number") return false;
    if (remote.rev <= (local && local.rev ? local.rev : 0)) return false;
    if (local && local.dirty && local.text !== remote.text) return false;
    return true;
  }

  return {
    parseAccessHash: parseAccessHash,
    buildQuery: buildQuery,
    errorMessage: errorMessage,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    createSseParser: createSseParser,
    sanitizeFileName: sanitizeFileName,
    formatBytes: formatBytes,
    filterFiles: filterFiles,
    shouldApplyRemotePad: shouldApplyRemotePad,
  };
});
