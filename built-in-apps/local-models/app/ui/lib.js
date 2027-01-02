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

  var DOWNLOAD_ENGINES = ["llama.cpp", "audio.cpp", "stable-diffusion.cpp", "onnxruntime", "mili-tts", "zhima-tts", "lvdou-tts"];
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
      "silero_vad.onnx": "vad",
    },
  };
  var MILI_TTS_RECIPE = {
    source: "huggingface",
    repo: "kevinzhow/mili-tts",
    revision: "main",
    engine: "mili-tts",
    mode: "tts",
    family: "mili",
    name: "mili-tts",
    files: {
      "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf": "main",
      "mili-yomi-zh-q8_0.gguf": "yomi",
      "mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf": "voice",
      "mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf": "voice",
      "mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf": "voice",
    },
  };

  function categoryOf(model) {
    var engine = model && model.engine;
    var mode = model && (model.task || model.mode);
    if (engine === "mili-tts" || engine === "zhima-tts" || engine === "lvdou-tts") {
      return { group: "audio", sub: "tts" };
    }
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
      model.catalog_id,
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
      var request = item.request || {};
      if (item.kind === "model" && model.catalog_id && request.engine === model.engine && request.mode === model.mode) {
        var files = request.files || [];
        var repo = files.length ? files[0].repo : "";
        if (repo && repo === model.repo) return item;
      }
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

  function modelLifecycle(model, ctx) {
    if (!model) return "not_downloaded";
    ctx = ctx || {};
    var instances = ctx.instances || [];
    var downloads = ctx.downloads || [];
    var operations = ctx.operations || [];
    var active = activeInstancesForModel(instances, model && model.id);
    if (active.some(function (item) {
      return item.status === "starting";
    })) {
      return "starting";
    }
    if (active.some(function (item) {
      return item.status === "ready" || item.status === "stopping";
    })) {
      return "running";
    }
    var pending = pendingOperationFor(model, { instances: instances, downloads: downloads, operations: operations });
    var pendingKind = pending && pending.kind;
    if (pendingKind === "engine_start") return "starting";
    if (modelDownloading(model, downloads) || pendingKind === "model_download" || pendingKind === "download_cancel") {
      return "downloading";
    }
    if (model && (model.status === "ready" || model.status === "partial" || model.status === "broken")) {
      return "downloaded";
    }
    return "not_downloaded";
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
        if (!op || (op.status !== "pending_approval" && op.status !== "running")) return false;
        var ids = op.resource_ids || {};
        if (ids.model_id === model.id) return true;
        if (model.catalog_id && ids.catalog_id === model.catalog_id) return true;
        if (Array.isArray(ids.model_ids) && ids.model_ids.indexOf(model.id) !== -1) return true;
        if (ids.download_id && latest && ids.download_id === latest.id) return true;
        if (latest && ids.download_id === latest.id) return true;
        if (ids.instance_id && activeIds.indexOf(ids.instance_id) !== -1) return true;
        return false;
      }) || null
    );
  }

  function catalogRuntimeList(model) {
    if (!model) return [];
    var catalog = model.catalog || null;
    if (catalog && catalog.runtimes && catalog.runtimes.length) return catalog.runtimes;
    if (model.runtimes && model.runtimes.length) return model.runtimes;
    if (catalog && catalog.runtime) return [catalog.runtime];
    if (model.runtime) return [model.runtime];
    return [];
  }

  function runtimeMatchesSpec(runtime, spec) {
    if (!runtime || !spec) return false;
    if (spec.id) return runtime.id === spec.id;
    if (spec.engine && runtime.engine !== spec.engine) return false;
    if (spec.backend && runtime.backend !== spec.backend) return false;
    if (spec.variant && runtime.variant !== spec.variant) return false;
    return Boolean(spec.engine);
  }

  function preferredStartRuntimeId(model, runtimes) {
    var candidates = compatibleRuntimes(model, runtimes);
    if (!candidates.length) return "";
    var catalogStart = model && model.catalog && model.catalog.start;
    var wanted = (catalogStart && catalogStart.runtime_id) || (model && model.runtime && model.runtime.id);
    if (!wanted) {
      var specs = catalogRuntimeList(model);
      var withId = specs.find(function (spec) {
        return spec && spec.id;
      });
      if (withId) wanted = withId.id;
    }
    if (wanted) {
      var match = candidates.find(function (runtime) {
        return runtime.id === wanted;
      });
      if (match) return match.id;
    }
    return candidates[0].id;
  }

  function compatibleRuntimes(model, runtimes) {
    var specs = catalogRuntimeList(model);
    return (runtimes || [])
      .filter(function (runtime) {
        if (!runtime || runtime.status !== "ready") return false;
        if (specs.length) {
          return specs.some(function (spec) {
            return runtimeMatchesSpec(runtime, spec);
          });
        }
        return runtime.engine === model.engine;
      })
      .sort(function (a, b) {
        var av = String(a.variant || "");
        var bv = String(b.variant || "");
        if (av !== bv) return av.localeCompare(bv);
        return String(b.tag || "").localeCompare(String(a.tag || ""));
      });
  }

  function supportedRuntimes(model, runtimes) {
    var specs = catalogRuntimeList(model);
    var installed = runtimes || [];
    var out = [];
    var seen = {};
    function push(item) {
      var key = item.id ? "id:" + item.id : "spec:" + [item.engine, item.kind, item.backend, item.variant].join(":");
      if (!item || seen[key]) return;
      seen[key] = true;
      out.push(item);
    }
    function fromInstalled(runtime, spec, prescribed) {
      push({
        id: runtime.id,
        engine: runtime.engine || (spec && spec.engine),
        kind: (spec && spec.kind) || (runtime.builtin ? "builtin" : "installed"),
        prescribed: Boolean(prescribed),
        builtin: Boolean(runtime.builtin || (spec && spec.kind === "builtin")),
        status: runtime.status || "unknown",
        tag: runtime.tag,
        backend: runtime.backend || (spec && spec.backend),
        variant: runtime.variant || (spec && spec.variant),
      });
    }
    if (specs.length) {
      specs.forEach(function (spec) {
        var matches = installed.filter(function (runtime) {
          return runtime && runtime.id && runtimeMatchesSpec(runtime, spec);
        });
        if (matches.length) {
          matches.forEach(function (runtime) {
            fromInstalled(runtime, spec, true);
          });
          return;
        }
        push({
          id: spec.id || "",
          engine: spec.engine,
          kind: spec.kind,
          prescribed: true,
          builtin: spec.kind === "builtin",
          status: "missing",
          backend: spec.backend,
          variant: spec.variant,
        });
      });
      return out;
    }
    installed.forEach(function (runtime) {
      if (runtime && runtime.id && runtime.engine === (model && model.engine)) fromInstalled(runtime, null, false);
    });
    return out;
  }

  function primaryAction(model, ctx) {
    ctx = ctx || {};
    var active = activeInstancesForModel(ctx.instances, model.id);
    var pending = pendingOperationFor(model, ctx);
    if (pending && pending.kind !== "engine_start" && pending.kind !== "engine_stop") {
      return { key: "waiting_approval", kind: "waiting", disabled: true };
    }
    if (pending && pending.kind === "engine_start" && pending.status === "running") {
      return { key: "starting", kind: "waiting", disabled: true };
    }
    if (pending && pending.kind === "engine_stop" && pending.status === "running") {
      return { key: "stopping", kind: "waiting", disabled: true };
    }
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
    if (model.status === "available") {
      return { key: "download", kind: "catalog_download", catalogId: model.catalog_id, disabled: false };
    }
    if (model.status === "ready") {
      if (model.catalog_id && catalogGaps(model).length) {
        return {
          key: "complete_download",
          kind: "catalog_download",
          catalogId: model.catalog_id,
          disabled: false,
        };
      }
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

  // The manage dialog only starts or restarts; stopping stays on the card.
  function manageAction(model, ctx) {
    var action = primaryAction(model, ctx);
    if (action.kind === "start") return { key: "start", disabled: false };
    if (action.key === "stop") return { key: "restart", instanceId: action.instanceId, disabled: false };
    if (action.key === "starting" || action.key === "cancel_start") return { key: "starting", disabled: true };
    if (action.key === "stopping") return { key: "stopping", disabled: true };
    return null;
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
    if (name.indexOf("silero") !== -1 || name.indexOf("vad") !== -1) return "vad";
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

  function miliTtsRoleForPath(path) {
    var name = String(path || "").replace(/\\/g, "/").split("/").pop().toLowerCase();
    if (MILI_TTS_RECIPE.files[name]) return MILI_TTS_RECIPE.files[name];
    if (name.indexOf("yomi") !== -1) return "yomi";
    if (name.indexOf("suqing") !== -1 || name.indexOf("linxi") !== -1 || name.indexOf("luchuan") !== -1 || name.indexOf("film") !== -1) {
      return "voice";
    }
    if (name.endsWith(".gguf")) return "main";
    return "voice";
  }

  function applyMiliTtsRecipe(files) {
    var selected = {};
    var roles = {};
    (files || []).forEach(function (file) {
      var name = String(file.path || "").replace(/\\/g, "/").split("/").pop();
      if (MILI_TTS_RECIPE.files[name]) {
        selected[file.path] = true;
        roles[file.path] = MILI_TTS_RECIPE.files[name];
      }
    });
    return { selected: selected, roles: roles };
  }

  function catalogFileKey(file) {
    return String((file && (file.remote_path || file.path)) || "").replace(/\\/g, "/");
  }

  function catalogFileName(file) {
    var path = catalogFileKey(file);
    var parts = path.split("/");
    return parts[parts.length - 1] || path;
  }

  function catalogGaps(model) {
    var catalog = model && model.catalog;
    if (!catalog || !catalog.files || !catalog.files.length) return [];
    if (model.catalog_only || model.status === "available") return catalog.files.slice();
    var have = {};
    (model.files || []).forEach(function (file) {
      have[catalogFileKey(file)] = true;
      have[catalogFileName(file)] = true;
    });
    return catalog.files.filter(function (item) {
      return !have[catalogFileKey(item)] && !have[catalogFileName(item)];
    });
  }

  function catalogMatches(entry, model) {
    if (!entry || !model) return false;
    if (model.catalog_id && model.catalog_id === entry.id) return true;
    if (model.engine !== entry.engine) return false;
    if ((entry.family || "") && (model.family || "") !== entry.family) return false;
    if ((entry.repo || "") && (model.repo || "") !== entry.repo) return false;
    return Boolean(entry.engine);
  }

  function catalogLabel(entry, lang) {
    if (!entry) return "";
    if (lang === "zh" && entry.name_zh) return entry.name_zh;
    return entry.name || entry.id || "";
  }

  function catalogDescription(entry, lang) {
    if (!entry) return "";
    if (lang === "zh" && entry.description_zh) return entry.description_zh;
    return entry.description || "";
  }

  function catalogAsModel(entry, lang) {
    var files = (entry.files || []).map(function (file) {
      return {
        role: file.role,
        path: file.path,
        remote_path: file.path,
        source: file.source || entry.source,
        repo: file.repo || entry.repo,
        revision: file.revision || entry.revision,
        url: file.url,
        size: file.size || 0,
      };
    });
    return {
      id: "catalog:" + entry.id,
      catalog_id: entry.id,
      catalog: entry,
      catalog_only: true,
      status: "available",
      name: catalogLabel(entry, lang),
      description: catalogDescription(entry, lang),
      engine: entry.engine,
      mode: entry.mode,
      family: entry.family,
      task: entry.task,
      source: entry.source,
      repo: entry.repo,
      revision: entry.revision,
      size_bytes: 0,
      files: files,
      runtime: entry.runtime,
      runtimes: entry.runtimes || (entry.runtime ? [entry.runtime] : []),
      start: entry.start,
    };
  }

  function mergeCatalogModels(installed, catalog, lang) {
    var remaining = (installed || []).slice();
    var out = [];
    (catalog || []).forEach(function (entry) {
      var index = remaining.findIndex(function (model) {
        return catalogMatches(entry, model);
      });
      if (index !== -1) {
        var model = {};
        Object.keys(remaining[index]).forEach(function (key) {
          model[key] = remaining[index][key];
        });
        remaining.splice(index, 1);
        model.catalog_id = entry.id;
        model.catalog = entry;
        var label = catalogLabel(entry, lang);
        if (label) model.name = label;
        var description = catalogDescription(entry, lang);
        if (description) model.description = description;
        if (entry.files && model.files) {
          model.files = model.files.map(function (file) {
            var match = entry.files.find(function (item) {
              return item.path === file.remote_path || item.path === file.path;
            });
            if (!match || !match.url) return file;
            var copy = {};
            Object.keys(file).forEach(function (key) {
              copy[key] = file[key];
            });
            copy.url = match.url;
            return copy;
          });
        }
        out.push(model);
      } else {
        out.push(catalogAsModel(entry, lang));
      }
    });
    remaining.forEach(function (model) {
      out.push(model);
    });
    return out;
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
    modelLifecycle: modelLifecycle,
    pendingOperationFor: pendingOperationFor,
    catalogRuntimeList: catalogRuntimeList,
    runtimeMatchesSpec: runtimeMatchesSpec,
    compatibleRuntimes: compatibleRuntimes,
    preferredStartRuntimeId: preferredStartRuntimeId,
    supportedRuntimes: supportedRuntimes,
    primaryAction: primaryAction,
    manageAction: manageAction,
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
    MILI_TTS_RECIPE: MILI_TTS_RECIPE,
    sensevoiceRoleForPath: sensevoiceRoleForPath,
    applySenseVoiceRecipe: applySenseVoiceRecipe,
    miliTtsRoleForPath: miliTtsRoleForPath,
    applyMiliTtsRecipe: applyMiliTtsRecipe,
    catalogGaps: catalogGaps,
    catalogMatches: catalogMatches,
    catalogLabel: catalogLabel,
    catalogAsModel: catalogAsModel,
    mergeCatalogModels: mergeCatalogModels,
    ACTIVE: ACTIVE,
    ACTIVE_DOWNLOAD: ACTIVE_DOWNLOAD,
  };
});
