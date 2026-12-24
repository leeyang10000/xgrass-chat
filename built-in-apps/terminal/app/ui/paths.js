(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassTerminalPaths = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  function decodeSegment(segment) {
    try {
      return decodeURIComponent(segment);
    } catch (error) {
      return null;
    }
  }

  function validSegment(segment) {
    if (typeof segment !== "string" || !segment) return false;
    if (segment === "." || segment === "..") return false;
    var decoded = decodeSegment(segment);
    if (decoded === null || !decoded) return false;
    if (decoded === "." || decoded === "..") return false;
    if (decoded.indexOf("/") !== -1 || decoded.indexOf("\\") !== -1) return false;
    return true;
  }

  // Static UIs live at `/apps/{channel}/{id}/ui/{entry}` (for dev:
  // `/apps/dev/{task}/{id}/ui/{entry}`) optionally below a relay node prefix
  // `/n/{label}`. Host routes (`/host/settings`, `/pty/sessions`, `/pty`) are
  // siblings of `/ui/`, so keep the exact original path segments up through the
  // app id and never re-encode or silently fall back to another node/root.
  function appBasePath(pathname) {
    if (typeof pathname !== "string" || pathname.charAt(0) !== "/") return null;
    if (/[?#\\]/.test(pathname)) return null;
    var parts = pathname.split("/");
    var index = 1;
    if (parts[index] === "n") {
      if (!validSegment(parts[index + 1])) return null;
      index += 2;
    }
    if (parts[index] !== "apps") return null;
    var channel = parts[index + 1];
    var end;
    if (channel === "release") {
      if (!validSegment(parts[index + 2])) return null;
      end = index + 3;
    } else if (channel === "dev") {
      if (!validSegment(parts[index + 2]) || !validSegment(parts[index + 3])) {
        return null;
      }
      end = index + 4;
    } else {
      return null;
    }
    if (parts.length <= end) return null;
    for (var i = end; i < parts.length; i += 1) {
      if (!validSegment(parts[i])) return null;
    }
    return "/" + parts.slice(1, end).join("/");
  }

  function ptyAccessQuery(access) {
    return access ? "&ptyAccess=" + encodeURIComponent(access) : "";
  }

  function ptyUrl(options) {
    if (!options || typeof options !== "object") return null;
    var basePath = options.basePath;
    var host = options.host;
    if (typeof basePath !== "string" || !basePath) return null;
    if (typeof host !== "string" || !host) return null;
    var protocol =
      options.protocol === "https:"
        ? "wss:"
        : options.protocol === "http:"
          ? "ws:"
          : null;
    if (!protocol) return null;
    return (
      protocol +
      "//" +
      host +
      basePath +
      "/pty?owner=" +
      encodeURIComponent(String(options.owner || "")) +
      "&session=" +
      encodeURIComponent(String(options.sessionId || "")) +
      ptyAccessQuery(options.ptyAccess)
    );
  }

  return {
    appBasePath: appBasePath,
    ptyAccessQuery: ptyAccessQuery,
    ptyUrl: ptyUrl,
  };
});
