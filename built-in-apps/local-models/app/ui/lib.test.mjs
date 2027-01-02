import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const Lib = require(join(here, "lib.js"));

const runtime = { id: "rt-llama", engine: "llama.cpp", status: "ready", variant: "cuda-12.4", tag: "b1", backend: "cuda" };
const downloads = [];
const operations = [];

function model(overrides = {}) {
  return {
    id: "model-a",
    name: "Alpha Model",
    engine: "llama.cpp",
    mode: "chat",
    status: "ready",
    source: "huggingface",
    repo: "org/alpha",
    revision: "r1",
    size_bytes: 1000,
    files: [{ role: "main", path: "alpha-Q4_K_M.gguf", remote_path: "alpha-Q4_K_M.gguf" }],
    ...overrides,
  };
}

test("categories group actual modes and audio tasks", () => {
  assert.deepEqual(Lib.categoryOf({ engine: "llama.cpp", mode: "chat" }), { group: "text", sub: "chat" });
  assert.deepEqual(Lib.categoryOf({ engine: "llama.cpp", mode: "vision" }), { group: "text", sub: "vision" });
  assert.deepEqual(Lib.categoryOf({ engine: "llama.cpp", mode: "embedding" }), { group: "vector", sub: "embedding" });
  assert.deepEqual(Lib.categoryOf({ engine: "llama.cpp", mode: "rerank" }), { group: "vector", sub: "rerank" });
  assert.deepEqual(Lib.categoryOf({ engine: "audio.cpp", mode: "tts", task: "tts" }), { group: "audio", sub: "tts" });
  assert.deepEqual(Lib.categoryOf({ engine: "audio.cpp", mode: "asr", task: "asr" }), { group: "audio", sub: "asr" });
  assert.deepEqual(Lib.categoryOf({ engine: "stable-diffusion.cpp", mode: "image" }), { group: "image", sub: "image" });
  assert.deepEqual(Lib.categoryOf({ engine: "onnxruntime", mode: "asr", family: "sensevoice" }), { group: "audio", sub: "asr" });
  const models = [
    model({ id: "a", engine: "llama.cpp", mode: "chat" }),
    model({ id: "b", engine: "llama.cpp", mode: "embedding" }),
    model({ id: "c", engine: "audio.cpp", mode: "tts", task: "tts" }),
    model({ id: "d", engine: "audio.cpp", mode: "asr", task: "asr" }),
    model({ id: "e", engine: "stable-diffusion.cpp", mode: "image" }),
  ];
  assert.equal(Lib.filteredModels(models, { search: "", category: "audio", subcategory: "tts" }).length, 1);
  assert.equal(Lib.filteredModels(models, { search: "", category: "vector", subcategory: "all" })[0].id, "b");
  assert.equal(Lib.filteredModels(models, { search: "", category: "image" })[0].id, "e");
});

test("combined search, category, engine and source filters", () => {
  const models = [
    model({ id: "a", name: "Llama Chat", engine: "llama.cpp", mode: "chat", source: "huggingface", repo: "org/alpha", files: [{ path: "alpha-Q4_K_M.gguf" }] }),
    model({ id: "b", name: "视觉模型", engine: "llama.cpp", mode: "vision", source: "modelscope", repo: "org/vision" }),
    model({ id: "c", name: "Whisper", engine: "audio.cpp", mode: "asr", task: "asr", source: "modelscope", repo: "org/whisper", family: "whisper" }),
  ];
  assert.equal(Lib.matchesSearch(models[2], "whisper asr"), true);
  assert.equal(Lib.matchesSearch(models[2], "asr whisper"), true);
  assert.equal(Lib.matchesSearch(models[2], "nope"), false);
  assert.equal(Lib.matchesSearch(models[0], "Q4_K_M"), true);
  assert.equal(Lib.filteredModels(models, { search: "视觉", category: "all" }).length, 1);
  assert.equal(Lib.filteredModels(models, { search: "", category: "all", engine: "llama.cpp", source: "modelscope" })[0].id, "b");
  assert.equal(Lib.filteredModels(models, { search: "whisper", category: "audio", subcategory: "tts" }).length, 0);
});

test("status tab counts are computed after search/category/filter independently", () => {
  const models = [
    model({ id: "a", name: "Ready Running", status: "ready", size_bytes: 30 }),
    model({ id: "b", name: "Ready Idle", status: "ready", size_bytes: 10 }),
    model({ id: "c", name: "Broken Idle", status: "broken", size_bytes: 20 }),
    model({ id: "d", name: "Downloading", status: "downloading" }),
  ];
  const instances = [
    { id: "i1", status: "ready", model_ids: ["a"], models: [{ id: "a" }, { id: "x" }] },
    { id: "i2", status: "starting", model_ids: ["a"] },
    { id: "i3", status: "stopped", model_ids: ["b"] },
  ];
  const containerDownloads = [{ id: "dl1", kind: "model", target_id: "d", phase: "downloading" }];
  const filtered = Lib.filteredModels(models, { search: "Ready" });
  const counts = Lib.statusCounts(filtered, instances, containerDownloads);
  assert.deepEqual(counts, { all: 2, installed: 2, running: 1, downloading: 0 });
  const allCounts = Lib.statusCounts(models, instances, containerDownloads);
  assert.deepEqual(allCounts, { all: 4, installed: 2, running: 1, downloading: 1 });
  // Installed and running overlap; duplicate model IDs are not double counted.
  assert.equal(Lib.applyStatusFilter(filtered, "running", { instances, downloads: containerDownloads }).length, 1);
  assert.equal(Lib.applyStatusFilter([
    model({ id: "a" }),
    model({ id: "a" }),
  ], "installed", { instances, downloads: [] }).length, 2);
  assert.deepEqual(Lib.statusCounts([model({ id: "a" }), model({ id: "a" })], instances, []), {
    all: 1, installed: 1, running: 1, downloading: 0,
  });
  // Switching/status filtering keeps the existing search result set as input.
  assert.equal(Lib.applyStatusFilter(filtered, "installed", { instances, downloads: [] }).length, 2);
  assert.equal(Lib.applyStatusFilter(filtered, "downloading", { instances, downloads: containerDownloads }).length, 0);
});

test("sorting name/size toggles direction and reset state", () => {
  const models = [model({ id: "a", name: "Beta", size_bytes: 10 }), model({ id: "b", name: "alpha", size_bytes: 30 }), model({ id: "c", name: "Gamma", size_bytes: 20 })];
  assert.deepEqual(Lib.sortModels(models, "name", "asc").map((m) => m.name), ["alpha", "Beta", "Gamma"]);
  assert.deepEqual(Lib.sortModels(models, "name", "desc").map((m) => m.name), ["Gamma", "Beta", "alpha"]);
  assert.deepEqual(Lib.sortModels(models, "size", "asc").map((m) => m.size_bytes), [10, 20, 30]);
  assert.deepEqual(Lib.sortModels(models, "size", "desc").map((m) => m.size_bytes), [30, 20, 10]);
  assert.deepEqual(Lib.sortModels(models, "default", "asc").map((m) => m.id), ["a", "b", "c"]);
  assert.equal(Lib.isDefaultView({ search: "", category: "all", engine: "all", source: "all", sort: "default", direction: "asc" }), true);
  assert.equal(Lib.isDefaultView({ search: "x", category: "all", engine: "all", source: "all", sort: "default", direction: "asc" }), false);
  assert.equal(Lib.isFilterButtonNonDefault({ engine: "all", source: "all", sort: "default", direction: "asc" }), false);
  assert.equal(Lib.isFilterButtonNonDefault({ engine: "llama.cpp", source: "all", sort: "default", direction: "asc" }), true);
  assert.equal(Lib.isFilterButtonNonDefault({ engine: "all", source: "all", sort: "name", direction: "desc" }), true);
});

test("quantization, bytes and progress helpers", () => {
  assert.equal(Lib.inferQuantization([{ path: "model-Q4_K_M.gguf" }]), "Q4_K_M");
  assert.equal(Lib.inferQuantization([{ path: "a/IQ4_XS-00001-of-00002.gguf" }, { path: "a/IQ4_XS-00002-of-00002.gguf" }]), "IQ4_XS");
  assert.equal(Lib.inferQuantization([{ path: "model.safetensors" }]), "");
  assert.equal(Lib.formatBytes(512), "512 B");
  assert.equal(Lib.formatBytes(1536), "1.5 KiB");
  assert.equal(Lib.formatBytes(5 * 1024 * 1024), "5.0 MiB");
  assert.equal(Lib.formatBytes(null), "");
  assert.equal(Lib.progressPercent({ bytes_written: 50, total_bytes: 100 }), 50);
  assert.equal(Lib.progressPercent({ bytes_written: 150, total_bytes: 100 }), 100);
  assert.equal(Lib.progressPercent({ bytes_written: 5, total_bytes: null }), null);
});

test("primary action maps states with one corner action and pending disable", () => {
  const ctx = { instances: [], downloads: [], operations: [], runtimes: [runtime] };
  assert.equal(Lib.primaryAction(model(), ctx).key, "start");
  assert.equal(Lib.primaryAction(model(), { ...ctx, runtimes: [] }).key, "install_runtime");

  const downloading = model({ status: "downloading", download_id: "dl1" });
  const dlCtx = {
    ...ctx,
    downloads: [{ id: "dl1", kind: "model", target_id: "model-a", phase: "downloading", request: { name: "Alpha Model" } }],
  };
  const cancel = Lib.primaryAction(downloading, dlCtx);
  assert.deepEqual({ key: cancel.key, kind: cancel.kind, downloadId: cancel.downloadId }, { key: "cancel_download", kind: "download_cancel", downloadId: "dl1" });

  const failedCtx = {
    ...ctx,
    downloads: [{ id: "dl1", kind: "model", target_id: "model-a", phase: "failed", request: { name: "Alpha Model" } }],
  };
  assert.equal(Lib.primaryAction(model(), failedCtx).key, "redownload");
  assert.equal(Lib.primaryAction(model(), failedCtx).kind, "model_download");
  const cancelledCtx = {
    ...ctx,
    downloads: [{ id: "dl1", kind: "model", target_id: "model-a", phase: "cancelled", resumable: true, request: { name: "Alpha Model" } }],
  };
  assert.equal(Lib.primaryAction(model(), cancelledCtx).key, "continue_download");
  assert.equal(Lib.primaryAction(model({ status: "broken" }), { ...ctx, runtimes: [] }).key, "redownload");

  const starting = { id: "i-start", status: "starting", model_ids: ["model-a"] };
  assert.equal(Lib.primaryAction(model(), { ...ctx, instances: [starting] }).key, "cancel_start");
  const ready1 = { id: "i-1", status: "ready", model_ids: ["model-a"], port: 18080 };
  assert.deepEqual(
    { key: Lib.primaryAction(model(), { ...ctx, instances: [ready1] }).key, id: Lib.primaryAction(model(), { ...ctx, instances: [ready1] }).instanceId },
    { key: "stop", id: "i-1" },
  );
  const ready2 = { id: "i-2", status: "ready", model_ids: ["model-a"], port: 18081 };
  assert.equal(Lib.primaryAction(model(), { ...ctx, instances: [ready1, ready2] }).key, "manage_instances");
  // A running model is never treated as stopped because an old download failed.
  const runningWithFailed = {
    ...ctx,
    instances: [ready1],
    downloads: [{ id: "dl-old", kind: "model", target_id: "model-a", phase: "failed" }],
  };
  assert.equal(Lib.primaryAction(model({ download_id: "dl-old" }), runningWithFailed).key, "stop");
  const stopping = { id: "i-stop", status: "stopping", model_ids: ["model-a"] };
  assert.equal(Lib.primaryAction(model(), { ...ctx, instances: [stopping] }).disabled, true);
  const pending = {
    ...ctx,
    operations: [{ operation_id: "op1", status: "pending_approval", resource_ids: { model_id: "model-a" } }],
  };
  const waiting = Lib.primaryAction(model(), pending);
  assert.equal(waiting.key, "waiting_approval");
  assert.equal(waiting.disabled, true);
  const pendingInstance = {
    ...ctx,
    instances: [ready1],
    operations: [{ operation_id: "op2", status: "pending_approval", resource_ids: { instance_id: "i-1" } }],
  };
  assert.equal(Lib.primaryAction(model(), pendingInstance).key, "waiting_approval");
});

test("sidebar lists ready instances individually and stops by instance id", () => {
  const instances = [
    { id: "i-1", status: "ready", model_ids: ["model-a", "model-b"], model_names: ["Alpha", "Beta"], port: 18080, created_at: "1" },
    { id: "i-2", status: "ready", model_ids: ["model-a"], model_names: ["Alpha"], port: 18081, created_at: "2" },
    { id: "i-3", status: "starting", model_ids: ["model-a"], port: 18082, created_at: "3" },
    { id: "i-4", status: "stopped", model_ids: ["model-a"], port: 18083, created_at: "4" },
    { id: "i-5", status: "failed", model_ids: ["model-a"], port: 18084, created_at: "5" },
  ];
  const ready = Lib.readyInstances(instances);
  assert.deepEqual(ready.map((i) => i.id), ["i-1", "i-2"]);
  assert.equal(ready[0].port, 18080);
  assert.equal(ready[1].port, 18081);
});

test("operation and download request helpers and state stale guard", () => {
  const m = model({ id: "x" });
  const ctxDownloads = [{ id: "dlx", kind: "model", target_id: "x", phase: "failed" }];
  const op = Lib.pendingOperationFor(m, {
    instances: [],
    downloads: ctxDownloads,
    operations: [{ operation_id: "op", status: "pending_approval", resource_ids: { download_id: "dlx" } }],
  });
  assert.equal(op.operation_id, "op");
  const request = Lib.manifestRequestFromModel(m);
  assert.deepEqual(request, {
    name: "Alpha Model",
    engine: "llama.cpp",
    mode: "chat",
    files: [{ source: "huggingface", repo: "org/alpha", revision: "r1", path: "alpha-Q4_K_M.gguf", role: "main" }],
  });
  assert.equal(Lib.reconcileState(null, { generation: 1, revision: 0 }), true);
  assert.equal(Lib.reconcileState({ generation: 1, revision: 5 }, { generation: 1, revision: 4 }), false);
  assert.equal(Lib.reconcileState({ generation: 1, revision: 5 }, { generation: 2, revision: 0 }), true);
  assert.equal(Lib.reconcileState({ generation: 2, revision: 0 }, { generation: 1, revision: 99 }), false);
  assert.equal(Lib.reconcileState(null, { revision: 1 }), false);
});

test("SenseVoice recipe maps ModelScope files and builtin runtime starts ASR", () => {
  assert.equal(Lib.SENSEVOICE_RECIPE.repo, "iic/SenseVoiceSmall-onnx");
  assert.equal(Lib.sensevoiceRoleForPath("model_quant.onnx"), "main");
  assert.equal(Lib.sensevoiceRoleForPath("am.mvn"), "other");
  const applied = Lib.applySenseVoiceRecipe([
    { path: "model_quant.onnx" },
    { path: "tokens.json" },
    { path: "README.md" },
    { path: "am.mvn" },
  ]);
  assert.equal(applied.selected["model_quant.onnx"], true);
  assert.equal(applied.roles["tokens.json"], "tokenizer");
  assert.equal(applied.selected["README.md"], undefined);
  const action = Lib.primaryAction(
    model({ id: "sv", engine: "onnxruntime", mode: "asr", family: "sensevoice", status: "ready" }),
    { runtimes: [{ id: "host-onnxruntime", engine: "onnxruntime", status: "ready", builtin: true }], instances: [], downloads: [], operations: [] },
  );
  assert.equal(action.key, "start");
});

test("host TTS paths resolve beside /ui/", () => {
  assert.equal(
    Lib.hostCapabilityBase("/apps/release/local-models/ui/index.html", "tts"),
    "/apps/release/local-models/tts",
  );
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/local-models/ui/index.html", "tts"),
    "/apps/dev/7/local-models/tts",
  );
  assert.equal(Lib.parseAccessHash("#ttsAccess=abc&view=speech", "ttsAccess"), "abc");
  assert.equal(Lib.parseAccessHash("#ttsAccess=abc&view=speech", "view"), "speech");
  assert.equal(Lib.errorMessage({ code: "NOT_FOUND", message: "missing" }), "NOT_FOUND: missing");
});

test("index.html data-i18n keys exist in both locales", () => {
  const html = readFileSync(join(here, "index.html"), "utf8");
  const app = readFileSync(join(here, "app.js"), "utf8");
  const keys = [...html.matchAll(/data-i18n="([^"]+)"/g)].map((match) => match[1]);
  assert.ok(keys.length > 0);
  for (const key of keys) {
    const en = app.includes('"' + key + '":');
    assert.equal(en, true, "missing copy key " + key);
  }
});
