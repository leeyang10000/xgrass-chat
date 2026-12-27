/*
 * xgrass built-in app persistent UI state.
 *
 * Keeps the app's durable preferences (view mode, font size, renamed labels,
 * ...) on the harness host instead of the browser:
 *
 *   GET {base}/host/state -> { revision, state: { key: json } }
 *   PUT {base}/host/state <- { expectedRevision, set: {...}, remove: [...] }
 *       200 -> new document; 409 { code: "conflict", revision, state } on a
 *       revision mismatch; 400 invalid_input; 413 payload_too_large.
 *
 * Semantics: an in-memory mirror answers get() synchronously; writes are
 * merged and sent as one PUT after a 300 ms debounce with the last known
 * revision. A 409 merges the returned state into the mirror (local unsent
 * changes win) and retries, at most 3 times per flush. Network and 5xx
 * failures keep the in-memory value, never touch localStorage, and retry with
 * exponential backoff (1 s .. 30 s). Concurrent writers: last write wins per
 * key. Authentication is the same-origin app session, exactly like
 * {base}/host/settings; no token header is added here.
 *
 * localStorage is only *read* by migrateLegacy(), once, to move old values to
 * the host and then delete them.
 *
 * This file is identical in the library, browser and terminal built-in apps.
 * Edit the knowledge copy and run `node scripts/sync-builtin-theme.mjs`.
 */
(function (root, factory) {
  var api = factory(root);
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassHostState = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function (root) {
  "use strict";

  var KEY_RE = /^[A-Za-z0-9._-]{1,64}$/;
  var MAX_VALUE_BYTES = 4096;
  var MAX_DOC_BYTES = 32768;
  var MAX_KEYS = 128;
  var DEFAULT_DEBOUNCE_MS = 300;
  var MAX_CONFLICT_RETRIES = 3;
  var BACKOFF_BASE_MS = 1000;
  var BACKOFF_MAX_MS = 30000;

  function own(object, key) {
    return Object.prototype.hasOwnProperty.call(object, key);
  }

  // Same derivation as theme.js so relay node roots (/n/<node>/apps/...) match.
  function appRootFromPath(pathname) {
    var path = String(pathname || "");
    var marker = path.indexOf("/ui/");
    if (marker !== -1) return path.slice(0, marker);
    var slash = path.lastIndexOf("/");
    return slash <= 0 ? "" : path.slice(0, slash);
  }

  function byteLength(text) {
    var bytes = 0;
    for (var i = 0; i < text.length; i += 1) {
      var code = text.charCodeAt(i);
      if (code < 0x80) bytes += 1;
      else if (code < 0x800) bytes += 2;
      else if (code >= 0xd800 && code <= 0xdbff) {
        bytes += 4;
        i += 1;
      } else bytes += 3;
    }
    return bytes;
  }

  function canonical(value) {
    if (Array.isArray(value)) return "[" + value.map(canonical).join(",") + "]";
    if (value && typeof value === "object") {
      return "{" + Object.keys(value).sort().map(function (key) {
        return JSON.stringify(key) + ":" + canonical(value[key]);
      }).join(",") + "}";
    }
    return JSON.stringify(value);
  }

  function same(a, b) {
    return a === b || canonical(a) === canonical(b);
  }

  function clone(value) {
    return value !== null && typeof value === "object" ? JSON.parse(JSON.stringify(value)) : value;
  }

  function isDoc(doc) {
    return Boolean(doc) &&
      typeof doc.revision === "number" && isFinite(doc.revision) && doc.revision >= 0 &&
      Boolean(doc.state) && typeof doc.state === "object" && !Array.isArray(doc.state);
  }

  function permanentStatus(status) {
    return status >= 400 && status < 500 && status !== 408 && status !== 409 && status !== 429;
  }

  /** Validate one key/value pair; returns { ok, json } or { ok:false, reason }. */
  function encode(key, value) {
    if (typeof key !== "string" || !KEY_RE.test(key)) {
      return { ok: false, reason: "key " + JSON.stringify(key) + " must match " + KEY_RE };
    }
    var json;
    try {
      json = JSON.stringify(value);
    } catch (error) {
      json = undefined;
    }
    if (typeof json !== "string") {
      return { ok: false, reason: "value for " + key + " is not JSON-serialisable" };
    }
    if (byteLength(json) > MAX_VALUE_BYTES) {
      return { ok: false, reason: "value for " + key + " exceeds " + MAX_VALUE_BYTES + " bytes" };
    }
    return { ok: true, json: json };
  }

  function create(options) {
    var opts = options || {};
    var debounceMs = typeof opts.debounceMs === "number" ? opts.debounceMs : DEFAULT_DEBOUNCE_MS;
    var setTimer = opts.setTimeout || function (fn, ms) { return root.setTimeout(fn, ms); };
    var clearTimer = opts.clearTimeout || function (id) { root.clearTimeout(id); };

    var base = null;
    var started = false;
    var disposed = false;
    var settledInitial = false;
    var loaded = false;
    var revision = 0;
    var mirror = {};
    var dirty = {};
    var inflight = false;
    var controller = null;
    var flushTimer = null;
    var retryTimer = null;
    var loadTimer = null;
    var putFailures = 0;
    var loadFailures = 0;
    var status = "idle";
    var changeListeners = [];
    var statusListeners = [];
    var waiters = [];
    var warned = {};
    var pageListening = false;
    var readyResolve = null;
    var ready = new Promise(function (resolve) { readyResolve = resolve; });

    function warnOnce(id, message) {
      if (warned[id]) return;
      warned[id] = true;
      try {
        root.console.warn("[XgrassHostState] " + message);
      } catch (error) { /* console unavailable */ }
    }

    function doFetch(url, init) {
      var impl = opts.fetch || root.fetch;
      if (typeof impl !== "function") return Promise.reject(new Error("fetch unavailable"));
      return opts.fetch ? opts.fetch(url, init) : root.fetch(url, init);
    }

    function legacyStorage() {
      if (opts.storage !== undefined) return opts.storage;
      try {
        return root.localStorage || null;
      } catch (error) {
        return null;
      }
    }

    function hasDirty() {
      return Object.keys(dirty).length > 0;
    }

    function settle(ok) {
      var pending = waiters;
      waiters = [];
      for (var i = 0; i < pending.length; i += 1) pending[i](ok);
    }

    function setStatus(next, detail) {
      if (status === next) return;
      status = next;
      var copy = statusListeners.slice();
      for (var i = 0; i < copy.length; i += 1) {
        try {
          copy[i](next, detail || null);
        } catch (error) { /* a bad listener must not break the others */ }
      }
    }

    function emitChange(keys) {
      if (!keys.length) return;
      var copy = changeListeners.slice();
      for (var i = 0; i < copy.length; i += 1) {
        try {
          copy[i](keys.slice());
        } catch (error) { /* ignore */ }
      }
    }

    function settleInitial() {
      if (settledInitial) return;
      settledInitial = true;
      readyResolve(loaded);
    }

    function markLoaded() {
      loaded = true;
      loadFailures = 0;
      if (loadTimer !== null) {
        clearTimer(loadTimer);
        loadTimer = null;
      }
    }

    // Merge a host document into the mirror. Unsent local changes win.
    function mergeRemote(state) {
      var changed = [];
      var key;
      for (key in state) {
        if (!own(state, key) || dirty[key] || !KEY_RE.test(key)) continue;
        if (!own(mirror, key) || !same(mirror[key], state[key])) {
          mirror[key] = clone(state[key]);
          changed.push(key);
        }
      }
      for (key in mirror) {
        if (!own(mirror, key) || dirty[key] || own(state, key)) continue;
        delete mirror[key];
        changed.push(key);
      }
      emitChange(changed);
    }

    function backoffDelay(failures) {
      return Math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * Math.pow(2, Math.max(0, failures - 1)));
    }

    function armFlush(ms) {
      if (flushTimer !== null) clearTimer(flushTimer);
      flushTimer = setTimer(function () {
        flushTimer = null;
        flushNow();
      }, ms);
    }

    function schedule() {
      if (!started || disposed || !settledInitial) return;
      if (retryTimer !== null) return; // the pending backoff retry carries it
      armFlush(debounceMs);
    }

    // -------------------------------------------------------------- loading
    function load() {
      loadTimer = null;
      if (disposed || loaded) return;
      var request;
      try {
        request = doFetch(base + "/host/state", { cache: "no-store" });
      } catch (error) {
        request = Promise.reject(error);
      }
      request
        .then(function (response) {
          if (!response || !response.ok) {
            return { failed: true, permanent: Boolean(response) && permanentStatus(response.status) };
          }
          return Promise.resolve(response.json()).then(function (doc) { return { doc: doc }; });
        })
        .then(function (result) { return result; }, function () { return { failed: true, permanent: false }; })
        .then(function (result) {
          if (disposed) return;
          if (result.doc && isDoc(result.doc)) {
            if (loaded) return;
            revision = result.doc.revision;
            markLoaded();
            mergeRemote(result.doc.state);
          } else if (!loaded) {
            loadFailures += 1;
            if (!result.permanent) loadTimer = setTimer(load, backoffDelay(loadFailures));
          }
          settleInitial();
          if (hasDirty() && retryTimer === null) armFlush(debounceMs);
        });
    }

    // -------------------------------------------------------------- writing
    function flushNow(flushOptions) {
      if (flushTimer !== null) {
        clearTimer(flushTimer);
        flushTimer = null;
      }
      if (retryTimer !== null) {
        clearTimer(retryTimer);
        retryTimer = null;
      }
      if (disposed || !started || !settledInitial || inflight) return;
      if (!hasDirty()) {
        settle(true);
        return;
      }
      send(0, Boolean(flushOptions && flushOptions.keepalive));
    }

    function send(conflicts, keepalive) {
      var snapshot = {};
      var setMap = {};
      var removeList = [];
      Object.keys(dirty).forEach(function (key) {
        var entry = dirty[key];
        snapshot[key] = entry;
        if (entry.remove) removeList.push(key);
        else setMap[key] = entry.value;
      });
      inflight = true;
      var init = {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ expectedRevision: revision, set: setMap, remove: removeList }),
        cache: "no-store",
      };
      controller = null;
      if (keepalive) {
        init.keepalive = true;
      } else if (typeof root.AbortController === "function") {
        controller = new root.AbortController();
        init.signal = controller.signal;
      }
      var request;
      try {
        request = doFetch(base + "/host/state", init);
      } catch (error) {
        request = Promise.reject(error);
      }
      request
        .then(function (response) {
          var parsed = response && typeof response.json === "function"
            ? Promise.resolve(response.json()).then(function (doc) { return doc; }, function () { return null; })
            : Promise.resolve(null);
          return parsed.then(function (doc) {
            return { status: response.status, ok: Boolean(response.ok), doc: doc };
          });
        })
        .then(function (result) { return { result: result }; }, function (error) { return { error: error }; })
        .then(function (outcome) {
          controller = null;
          inflight = false;
          if (disposed) return;
          if (outcome.error) onTransientFailure({ network: true });
          else onResponse(outcome.result, snapshot, conflicts);
        });
    }

    function dropSent(snapshot) {
      Object.keys(snapshot).forEach(function (key) {
        if (dirty[key] === snapshot[key]) delete dirty[key];
      });
    }

    function onTransientFailure(detail) {
      putFailures += 1;
      setStatus("error", detail);
      settle(false);
      if (retryTimer !== null) clearTimer(retryTimer);
      retryTimer = setTimer(function () {
        retryTimer = null;
        flushNow();
      }, backoffDelay(putFailures));
    }

    function onResponse(result, snapshot, conflicts) {
      if (result.ok) {
        putFailures = 0;
        dropSent(snapshot);
        if (isDoc(result.doc)) {
          revision = result.doc.revision;
          markLoaded();
          mergeRemote(result.doc.state);
        } else {
          revision += 1; // a stale guess only costs one 409 round trip
        }
        setStatus("idle");
        if (hasDirty()) armFlush(waiters.length ? 0 : debounceMs);
        else settle(true);
        return;
      }
      if (result.status === 409) {
        if (isDoc(result.doc)) {
          revision = result.doc.revision;
          markLoaded();
          mergeRemote(result.doc.state);
          if (conflicts < MAX_CONFLICT_RETRIES) {
            send(conflicts + 1, false);
            return;
          }
        }
        onTransientFailure({ status: 409, code: "conflict" });
        return;
      }
      if (permanentStatus(result.status)) {
        var code = result.doc && typeof result.doc.code === "string" ? result.doc.code : "http_" + result.status;
        warnOnce("put:" + code, "host rejected the state write (" + code + "); keeping the value in memory only");
        dropSent(snapshot);
        setStatus("error", { status: result.status, code: code });
        settle(false);
        if (hasDirty()) armFlush(debounceMs);
        return;
      }
      onTransientFailure({ status: result.status });
    }

    // ----------------------------------------------------------- public API
    function candidateFits(key, value) {
      var candidate = {};
      Object.keys(mirror).forEach(function (existing) { candidate[existing] = mirror[existing]; });
      candidate[key] = value;
      if (Object.keys(candidate).length > MAX_KEYS) {
        return "state would exceed " + MAX_KEYS + " keys";
      }
      if (byteLength(JSON.stringify(candidate)) > MAX_DOC_BYTES) {
        return "state would exceed " + MAX_DOC_BYTES + " bytes";
      }
      return "";
    }

    function get(key, fallback) {
      if (typeof key === "string" && own(mirror, key)) return clone(mirror[key]);
      return fallback;
    }

    function has(key) {
      return typeof key === "string" && own(mirror, key);
    }

    function keys(prefix) {
      var wanted = typeof prefix === "string" ? prefix : "";
      return Object.keys(mirror).filter(function (key) { return key.indexOf(wanted) === 0; });
    }

    function set(key, value) {
      if (disposed) return false;
      var encoded = encode(key, value);
      if (!encoded.ok) {
        warnOnce("invalid:" + encoded.reason, "dropped an invalid state write: " + encoded.reason);
        return false;
      }
      var stored = JSON.parse(encoded.json);
      if (own(mirror, key) && !dirty[key] && same(mirror[key], stored)) return true;
      var overflow = own(mirror, key) ? "" : candidateFits(key, stored);
      if (!overflow && own(mirror, key)) overflow = candidateFits(key, stored);
      if (overflow) {
        warnOnce("limit:" + overflow, "dropped a state write: " + overflow);
        return false;
      }
      mirror[key] = stored;
      dirty[key] = { remove: false, value: stored };
      schedule();
      return true;
    }

    function remove(key) {
      if (disposed) return false;
      var checked = encode(key, null);
      if (!checked.ok) {
        warnOnce("invalid:" + checked.reason, "dropped an invalid state write: " + checked.reason);
        return false;
      }
      if (loaded && !own(mirror, key) && !dirty[key]) return true;
      delete mirror[key];
      dirty[key] = { remove: true };
      schedule();
      return true;
    }

    function onChange(listener) {
      changeListeners.push(listener);
      return function () {
        var index = changeListeners.indexOf(listener);
        if (index !== -1) changeListeners.splice(index, 1);
      };
    }

    function onStatus(listener) {
      statusListeners.push(listener);
      return function () {
        var index = statusListeners.indexOf(listener);
        if (index !== -1) statusListeners.splice(index, 1);
      };
    }

    /** Resolves true once everything pending is stored on the host. */
    function flush() {
      if (disposed) return Promise.resolve(!hasDirty());
      if (!hasDirty() && !inflight) return Promise.resolve(true);
      return new Promise(function (resolve) {
        waiters.push(resolve);
        flushNow();
      });
    }

    /**
     * One-time move of old localStorage values to the host.
     *
     * `map` is { localKey: spec } where spec is a host key string, or
     * { key, transform(raw) -> value | undefined }, or { expand(raw) ->
     * { hostKey: value } }. Per host key: host already has a value -> only the
     * local key is deleted (never overwrites the host); otherwise the value is
     * written and the local key is deleted only after the host acknowledged the
     * write. No local value -> nothing happens. If the host state could not be
     * read, nothing is touched and the local keys stay for the next start.
     * Call it before reacting to `ready`, so migrated values are in the mirror
     * by the time the app reads its preferences.
     */
    function migrateLegacy(map) {
      return ready.then(function () {
        var report = { migrated: [], removed: [], kept: [] };
        var storage = legacyStorage();
        if (disposed || !map || !storage) return report;
        var localKeys = Object.keys(map);
        if (!loaded) {
          report.kept = localKeys;
          return report;
        }
        var afterFlush = [];
        localKeys.forEach(function (localKey) {
          var raw = null;
          try {
            raw = storage.getItem(localKey);
          } catch (error) {
            raw = null;
          }
          if (raw === null || raw === undefined) return;
          var spec = map[localKey];
          var writes = {};
          try {
            if (typeof spec === "string") writes[spec] = raw;
            else if (spec && typeof spec.expand === "function") writes = spec.expand(raw) || {};
            else if (spec && typeof spec.key === "string") {
              var value = typeof spec.transform === "function" ? spec.transform(raw) : raw;
              if (value !== undefined) writes[spec.key] = value;
            }
          } catch (error) {
            writes = {};
          }
          var wrote = false;
          Object.keys(writes).forEach(function (hostKey) {
            if (has(hostKey) || dirty[hostKey]) return; // the host value wins
            if (set(hostKey, writes[hostKey])) wrote = true;
          });
          if (wrote) {
            afterFlush.push(localKey);
            report.migrated.push(localKey);
          } else {
            removeLocal(storage, localKey);
            report.removed.push(localKey);
          }
        });
        if (!afterFlush.length) return report;
        return flush().then(function (ok) {
          afterFlush.forEach(function (localKey) {
            if (ok) {
              removeLocal(storage, localKey);
              report.removed.push(localKey);
            } else {
              report.kept.push(localKey);
            }
          });
          return report;
        });
      });
    }

    function removeLocal(storage, localKey) {
      try {
        storage.removeItem(localKey);
      } catch (error) { /* storage unavailable */ }
    }

    function onPageHide() {
      if (disposed) return;
      if (hasDirty() && settledInitial && !inflight) flushNow({ keepalive: true });
      teardown(false);
    }

    function teardown(abortInflight) {
      if (disposed) return;
      disposed = true;
      [flushTimer, retryTimer, loadTimer].forEach(function (timer) {
        if (timer !== null) clearTimer(timer);
      });
      flushTimer = null;
      retryTimer = null;
      loadTimer = null;
      if (abortInflight && controller) {
        try { controller.abort(); } catch (error) { /* ignore */ }
      }
      controller = null;
      if (pageListening && root.removeEventListener) {
        root.removeEventListener("pagehide", onPageHide);
        root.removeEventListener("beforeunload", onPageHide);
      }
      pageListening = false;
      changeListeners = [];
      statusListeners = [];
      settle(!hasDirty());
      settleInitial();
    }

    function dispose() {
      teardown(true);
    }

    /**
     * Start syncing. `options.base` overrides the app root derived from the
     * page path (relay node roots). Safe to call once per instance.
     */
    function start(startOptions) {
      if (started || disposed) return;
      started = true;
      var given = startOptions && typeof startOptions.base === "string" ? startOptions.base : null;
      base = (given !== null ? given : appRootFromPath(root.location && root.location.pathname)).replace(/\/+$/, "");
      if (root.addEventListener) {
        root.addEventListener("pagehide", onPageHide);
        root.addEventListener("beforeunload", onPageHide);
        pageListening = true;
      }
      load();
    }

    return {
      start: start,
      get: get,
      has: has,
      keys: keys,
      set: set,
      remove: remove,
      onChange: onChange,
      onStatus: onStatus,
      status: function () { return status; },
      isLoaded: function () { return loaded; },
      revision: function () { return revision; },
      flush: flush,
      migrateLegacy: migrateLegacy,
      ready: ready,
      dispose: dispose,
    };
  }

  var singleton = create();
  var api = {
    create: create,
    appRootFromPath: appRootFromPath,
    KEY_RE: KEY_RE,
    MAX_VALUE_BYTES: MAX_VALUE_BYTES,
    MAX_DOC_BYTES: MAX_DOC_BYTES,
    MAX_KEYS: MAX_KEYS,
    DEBOUNCE_MS: DEFAULT_DEBOUNCE_MS,
    MAX_CONFLICT_RETRIES: MAX_CONFLICT_RETRIES,
    start: singleton.start,
    get: singleton.get,
    has: singleton.has,
    keys: singleton.keys,
    set: singleton.set,
    remove: singleton.remove,
    onChange: singleton.onChange,
    onStatus: singleton.onStatus,
    status: singleton.status,
    isLoaded: singleton.isLoaded,
    flush: singleton.flush,
    migrateLegacy: singleton.migrateLegacy,
    ready: singleton.ready,
    dispose: singleton.dispose,
  };
  return api;
});
