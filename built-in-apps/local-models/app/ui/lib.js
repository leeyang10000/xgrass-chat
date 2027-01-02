/*
 * Pure view/state logic for the Local Models UI (no DOM, testable in Node).
 */
(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.LocalModelsLib = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var ACTIVE = { starting: true, ready: true, stopping: true };
  var ACTIVE_DOWNLOAD = { queued: true, downloading: true, verifying: true, installing: true };

  var DOWNLOAD_ENGINES = ["llama.cpp", "audio.cpp", "stable-diffusion.cpp", "onnxruntime"];
  var SENSEVOICE_RECIPE = {
    source: "modelscope",
    repo: "iic/SenseVoiceSmall-onnx",
    revision: "master",
    engine: "onnxruntime",
    mode: "asr",
    family: "sensevoice",
    name: "SenseVoice Small",
    files: {
      "model_quant.onnx": "main",
      "tokens.json": "tokenizer",
      "config.yaml": "config",
      "am.mvn": "other",
      "chn_jpn_yue_eng_ko_spectok.bpe.model": "other",
    },
  };

  function categoryOf(model) {
    var engine = model && model.engine;
    var mode = model && (model.task || model.mode);
    if (engine === "onnxruntime") {
      return { group: "audio", sub: mode || "asr" };
    }
    if (engine === "audio.cpp" || mode === "tts" || mode === "asr") {
      return { group: "audio", sub: mode || "tts" };
    }
    if (engine === "stable-diffusion.cpp" || mode === "image") {
      return { group: "image", sub: "image" };
    }
    if (mode === "embedding" || mode === "rerank") {
      return { group: "vector", sub: mode };
    }
    return { group: "text", sub: mode === "vision" ? "vision" : "chat" };
  }

  function matchesCategory(model, category, subcategory) {
    if (!category || category === "all") return true;
    var info = categoryOf(model);
    if (info.group !== category) return false;
    if (!subcategory || subcategory === "all") return true;
    return info.sub === subcategory;
  }

  function searchText(model) {
    var parts = [
      model.name,
      model.id,
      model.repo,
      model.source,
      model.engine,
      model.mode,
      model.task,
      model.family,
      model.description,
    ];
    (model.files || []).forEach(function (file) {
      if (file && file.path) parts.push(file.path);
      if (file && file.remote_path) parts.push(file.remote_path);
    });
    return parts.filter(Boolean).join(" ").toLowerCase();
  }

  function matchesSearch(model, search) {
    var needle = String(search || "").trim().toLowerCase();
    if (!needle) return true;
    var haystack = searchText(model);
    return needle.split(/\s+/).every(function (part) {
      return haystack.indexOf(part) !== -1;
    });
  }

  function valueSet(value) {
    if (!value || value === "all") return null;
    if (Array.isArray(value)) return value.length ? value : null;
    return [value];
  }

  function matchesFilter(model, filterState) {
    var engines = valueSet(filterState && filterState.engine);
    var sources = valueSet(filterState && filterState.source);
    if (engines && engines.indexOf(model.engine) === -1) return false;
    if (sources && sources.indexOf(model.source) === -1) return false;
    return true;
  }

  function filteredModels(models, view) {
    return (models || []).filter(function (model) {
      return (
        matchesSearch(model, view.search) &&
        matchesCategory(model, view.category, view.subcategory) &&
        matchesFilter(model, view)
      );
    });
  }

  function activeInstancesForModel(instances, modelId) {
    return (instances || []).filter(function (instance) {
      return ACTIVE[instance.status] && (instance.model_ids || []).indexOf(modelId) !== -1;
    });
  }

  function latestDownloadForModel(downloads, model) {
    var list = downloads || [];
    for (var i = list.length - 1; i >= 0; i--) {
      var item = list[i];
      if (item.kind === "model" && item.target_id === model.id) return item;
      if (model.download_id && item.id === model.download_id) return item;
    }
    return null;
  }

  function isDownloadActive(download) {
    return Boolean(download && ACTIVE_DOWNLOAD[download.phase]);
  }

  function modelDownloading(model, downloads) {
    var latest = latestDownloadForModel(downloads, model);
    if (isDownloadActive(latest)) return true;
    if (model.status === "downloading") return true;
    return Boolean(model.download_phase && ACTIVE_DOWNLOAD[model.download_phase]);
  }

  function pendingOperationFor(model, ctx) {
    var ops = (ctx && ctx.operations) || [];
    var instances = (ctx && ctx.instances) || [];
    var downloads = (ctx && ctx.downloads) || [];
    var activeIds = activeInstancesForModel(instances, model.id).map(function (item) {
      return item.id;
    });
    var latest = latestDownloadForModel(downloads, model);
    return (
      ops.find(function (op) {
        if (!op || op.status !== "pending_approval") return false;
        var ids = op.resource_ids || {};
        if (ids.model_id === model.id) return true;
        if (Array.isArray(ids.model_ids) && ids.model_ids.indexOf(model.id) !== -1) return true;
        if (ids.download_id && latest && ids.download_id === latest.id) return true;
        if (latest && ids.download_id === latest.id) return true;
        if (ids.instance_id && activeIds.indexOf(ids.instance_id) !== -1) return true;
        return false;
      }) || null
    );
  }

  function compatibleRuntimes(model, runtimes) {
    return (runtimes || [])
      .filter(function (runtime) {
        return runtime && runtime.status === "ready" && runtime.engine === model.engine;
      })
      .sort(function (a, b) {
        var av = String(a.variant || "");
        var bv = String(b.variant || "");
        if (av !== bv) return av.localeCompare(bv);
        return String(b.tag || "").localeCompare(String(a.tag || ""));
      });
  }

  function primaryAction(model, ctx) {
    ctx = ctx || {};
    var active = activeInstancesForModel(ctx.instances, model.id);
    var pending = pendingOperationFor(model, ctx);
    if (pending) return { key: "waiting_approval", kind: "waiting", disabled: true };
    var starting = active.find(function (item) {
      return item.status === "starting";
    });
    if (starting) {
      return { key: "cancel_start", kind: "engine_stop", instanceId: starting.id, disabled: false };
    }
    var stopping = active.find(function (item) {
      return item.status === "stopping";
    });
    if (stopping) return { key: "stopping", kind: "waiting", disabled: true, instanceId: stopping.id };
    if (active.length > 1) return { key: "manage_instances", kind: "open_instances", disabled: false };
    if (active.length === 1) {
      return { key: "stop", kind: "engine_stop", instanceId: active[0].id, disabled: false };
    }
    var latest = latestDownloadForModel(ctx.downloads, model);
    if (modelDownloading(model, ctx.downloads)) {
      return {
        key: "cancel_download",
        kind: "download_cancel",
        downloadId: latest ? latest.id : model.download_id,
        disabled: !latest && !model.download_id,
      };
    }
    if (!latest && model.download_id) {
      latest = (ctx.downloads || []).find(function (item) {
        return item.id === model.download_id;
      }) || null;
    }
    if (model.status === "broken" || model.status === "partial") {
      var hasFiles = (model.files || []).length > 0 && model.source && model.repo;
      if (latest && (latest.phase === "failed" || latest.phase === "cancelled") && latest.request) {
        return {
          key: latest.phase === "cancelled" && latest.resumable ? "continue_download" : "redownload",
          kind: "model_download",
          request: latest.request,
          downloadId: latest.id,
          disabled: false,
        };
      }
      if (hasFiles) return { key: "redownload", kind: "model_download_manifest", disabled: false };
      return { key: "details", kind: "details", disabled: false };
    }
    if (latest && (latest.phase === "failed" || latest.phase === "cancelled")) {
      if (latest.request) {
        return {
          key: latest.phase === "cancelled" && latest.resumable ? "continue_download" : "redownload",
          kind: "model_download",
          request: latest.request,
          downloadId: latest.id,
          disabled: false,
        };
      }
      if (model.status === "ready") {
        return { key: "start", kind: "start", disabled: false };
      }
    }
    if (model.status === "ready") {
      if (compatibleRuntimes(model, ctx.runtimes).length === 0) {
        return { key: "install_runtime", kind: "install_runtime", engine: model.engine, disabled: false };
      }
      return { key: "start", kind: "start", disabled: false };
    }
    if (model.status === "downloading") {
      return {
        key: "cancel_download",
        kind: "download_cancel",
        downloadId: latest ? latest.id : model.download_id,
        disabled: false,
      };
    }
    return { key: "details", kind: "details", disabled: false };
  }

  function statusCounts(models, instances, downloads) {
    var seen = {};
    var counts = { all: 0, installed: 0, running: 0, downloading: 0 };
    (models || []).forEach(function (model) {
      if (seen[model.id]) return;
      seen[model.id] = true;
      counts.all += 1;
      if (model.status === "ready") counts.installed += 1;
      if (activeInstancesForModel(instances, model.id).length > 0) counts.running += 1;
      if (modelDownloading(model, downloads)) counts.downloading += 1;
    });
    return counts;
  }

  function applyStatusFilter(models, status, ctx) {
    if (!status || status === "all") return models;
    return models.filter(function (model) {
      if (status === "installed") return model.status === "ready";
      if (status === "running") return activeInstancesForModel(ctx.instances, model.id).length > 0;
      if (status === "downloading") return modelDownloading(model, ctx.downloads);
      return true;
    });
  }

  function sortModels(models, sort, direction) {
    var list = (models || []).slice();
    var dir = direction === "desc" ? -1 : 1;
    if (!sort || sort === "default") return list;
    list.sort(function (a, b) {
      var result = 0;
      if (sort === "name") {
        result = String(a.name || a.id || "").localeCompare(String(b.name || b.id || ""), undefined, {
          numeric: true,
          sensitivity: "base",
        });
      } else if (sort === "size") {
        result = (Number(a.size_bytes) || Number(a.total_bytes) || 0) - (Number(b.size_bytes) || Number(b.total_bytes) || 0);
      }
      if (result === 0) result = String(a.id || "").localeCompare(String(b.id || ""));
      return result * dir;
    });
    return list;
  }

  function isDefaultView(view) {
    return (
      !String(view.search || "").trim() &&
      (!view.category || view.category === "all") &&
      (!view.engine || view.engine === "all") &&
      (!view.source || view.source === "all") &&
      (!view.sort || view.sort === "default") &&
      (!view.direction || view.direction === "asc")
    );
  }

  function isFilterButtonNonDefault(view) {
    return (
      (view.engine && view.engine !== "all") ||
      (view.source && view.source !== "all") ||
      (view.sort && view.sort !== "default") ||
      view.direction === "desc"
    );
  }

  function inferQuantization(files) {
    var pattern = /\b(IQ\d(?:_[A-Z0-9]+)*|Q\d(?:_[A-Z0-9]+)*|F16|FP16|BF16|F32)\b/i;
    var found = [];
    (files || []).forEach(function (file) {
      var path = (file && (file.path || file.remote_path)) || "";
      var match = path.match(pattern);
      if (match) {
        var label = match[1].toUpperCase();
        if (found.indexOf(label) === -1) found.push(label);
      }
    });
    return found.join(" / ");
  }

  function formatBytes(value) {
    if (value === null || value === undefined || isNaN(Number(value))) return "";
    var number = Number(value);
    if (number < 1024) return number + " B";
    var units = ["KiB", "MiB", "GiB", "TiB"];
    var index = -1;
    do {
      number /= 1024;
      index += 1;
    } while (number >= 1024 && index < units.length - 1);
    return (number >= 100 ? number.toFixed(0) : number.toFixed(1)) + " " + units[index];
  }

  function progressPercent(item) {
    if (!item) return null;
    if (!item.total_bytes || item.total_bytes <= 0) return null;
    var value = (100 * (Number(item.bytes_written) || 0)) / Number(item.total_bytes);
    if (value < 0) return 0;
    if (value > 100) return 100;
    return value;
  }

  function readyInstances(instances) {
    return (instances || [])
      .filter(function (item) {
        return item.status === "ready";
      })
      .sort(function (a, b) {
        return String(a.created_at || "").localeCompare(String(b.created_at || ""));
      });
  }

  function reconcileState(applied, incoming) {
    if (!incoming || typeof incoming !== "object") return false;
    if (typeof incoming.generation !== "number" || typeof incoming.revision !== "number") return false;
    if (!applied) return true;
    if (incoming.generation < applied.generation) return false;
    if (incoming.generation === applied.generation && incoming.revision < applied.revision) return false;
    return true;
  }

  function manifestRequestFromModel(model) {
    if (!model || !model.files || !model.files.length) return null;
    var files = model.files
      .map(function (file) {
        return {
          source: file.source || model.source,
          repo: file.repo || model.repo,
          revision: file.revision || model.revision,
          path: file.remote_path || file.path,
          role: file.role,
        };
      })
      .filter(function (file) {
        return file.source && file.repo && file.revision && file.path && file.role;
      });
    if (!files.length) return null;
    var request = {
      name: model.name,
      engine: model.engine,
      mode: model.mode,
      files: files,
    };
    if (model.family) request.family = model.family;
    if (model.task) request.task = model.task;
    return request;
  }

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

  function sensevoiceRoleForPath(path) {
    var name = String(path || "").replace(/\\/g, "/").split("/").pop().toLowerCase();
    if (SENSEVOICE_RECIPE.files[name]) return SENSEVOICE_RECIPE.files[name];
    if (name.endsWith(".onnx")) return "main";
    if (name.indexOf("token") !== -1) return "tokenizer";
    if (name.indexOf("config") !== -1) return "config";
    return "other";
  }

  function applySenseVoiceRecipe(files) {
    var selected = {};
    var roles = {};
    (files || []).forEach(function (file) {
      var name = String(file.path || "").replace(/\\/g, "/").split("/").pop();
      if (SENSEVOICE_RECIPE.files[name]) {
        selected[file.path] = true;
        roles[file.path] = SENSEVOICE_RECIPE.files[name];
      }
    });
    return { selected: selected, roles: roles };
  }

  function wavFromBase64(raw) {
    var text = String(raw || "");
    var binary = typeof atob === "function" ? atob(text) : Buffer.from(text, "base64").toString("binary");
    var bytes = new Uint8Array(binary.length);
    for (var i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
    return typeof Blob === "function" ? new Blob([bytes], { type: "audio/wav" }) : bytes;
  }

  return {
    categoryOf: categoryOf,
    matchesCategory: matchesCategory,
    matchesSearch: matchesSearch,
    matchesFilter: matchesFilter,
    filteredModels: filteredModels,
    activeInstancesForModel: activeInstancesForModel,
    latestDownloadForModel: latestDownloadForModel,
    isDownloadActive: isDownloadActive,
    modelDownloading: modelDownloading,
    pendingOperationFor: pendingOperationFor,
    compatibleRuntimes: compatibleRuntimes,
    primaryAction: primaryAction,
    statusCounts: statusCounts,
    applyStatusFilter: applyStatusFilter,
    sortModels: sortModels,
    isDefaultView: isDefaultView,
    isFilterButtonNonDefault: isFilterButtonNonDefault,
    inferQuantization: inferQuantization,
    formatBytes: formatBytes,
    progressPercent: progressPercent,
    readyInstances: readyInstances,
    reconcileState: reconcileState,
    manifestRequestFromModel: manifestRequestFromModel,
    parseAccessHash: parseAccessHash,
    errorMessage: errorMessage,
    appRootFromPath: appRootFromPath,
    hostCapabilityBase: hostCapabilityBase,
    wavFromBase64: wavFromBase64,
    DOWNLOAD_ENGINES: DOWNLOAD_ENGINES,
    SENSEVOICE_RECIPE: SENSEVOICE_RECIPE,
    sensevoiceRoleForPath: sensevoiceRoleForPath,
    applySenseVoiceRecipe: applySenseVoiceRecipe,
    ACTIVE: ACTIVE,
    ACTIVE_DOWNLOAD: ACTIVE_DOWNLOAD,
  };
});
