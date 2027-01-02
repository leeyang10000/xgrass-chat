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
  assert.deepEqual(Lib.categoryOf({ engine: "mili-tts", mode: "tts", family: "mili" }), { group: "audio", sub: "tts" });
  assert.deepEqual(Lib.categoryOf({ engine: "zhima-tts", mode: "tts", family: "zhima" }), { group: "audio", sub: "tts" });
  assert.deepEqual(Lib.categoryOf({ engine: "lvdou-tts", mode: "tts", family: "lvdou" }), { group: "audio", sub: "tts" });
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

test("model lifecycle collapses to five user-facing states", () => {
  const empty = { instances: [], downloads: [], operations: [] };
  assert.equal(Lib.modelLifecycle(model({ status: "available", catalog_only: true }), empty), "not_downloaded");
  assert.equal(Lib.modelLifecycle(model({ status: "downloading" }), empty), "downloading");
  assert.equal(
    Lib.modelLifecycle(model({ status: "available", catalog_id: "mili-tts" }), {
      ...empty,
      downloads: [{ id: "dl1", kind: "model", target_id: "model-a", catalog_id: "mili-tts", phase: "verifying" }],
    }),
    "downloading"
  );
  assert.equal(Lib.modelLifecycle(model({ status: "ready" }), empty), "downloaded");
  assert.equal(Lib.modelLifecycle(model({ status: "partial" }), empty), "downloaded");
  assert.equal(Lib.modelLifecycle(model({ status: "broken" }), empty), "downloaded");
  assert.equal(
    Lib.modelLifecycle(model(), { ...empty, instances: [{ id: "i", status: "starting", model_ids: ["model-a"] }] }),
    "starting"
  );
  assert.equal(
    Lib.modelLifecycle(model(), { ...empty, instances: [{ id: "i", status: "ready", model_ids: ["model-a"] }] }),
    "running"
  );
  assert.equal(
    Lib.modelLifecycle(model(), { ...empty, instances: [{ id: "i", status: "stopping", model_ids: ["model-a"] }] }),
    "running"
  );
  assert.equal(
    Lib.modelLifecycle(model({ status: "available" }), {
      ...empty,
      operations: [{ kind: "model_download", status: "pending_approval", resource_ids: { model_id: "model-a" } }],
    }),
    "downloading"
  );
  assert.equal(
    Lib.modelLifecycle(model({ status: "ready" }), {
      ...empty,
      operations: [{ kind: "engine_start", status: "pending_approval", resource_ids: { model_ids: ["model-a"] } }],
    }),
    "starting"
  );
  assert.equal(
    Lib.modelLifecycle(model({ status: "ready" }), {
      ...empty,
      operations: [{ kind: "engine_start", status: "running", resource_ids: { model_ids: ["model-a"] } }],
    }),
    "starting"
  );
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
    operations: [{ operation_id: "op1", status: "pending_approval", kind: "model_download", resource_ids: { model_id: "model-a" } }],
  };
  const waiting = Lib.primaryAction(model(), pending);
  assert.equal(waiting.key, "waiting_approval");
  assert.equal(waiting.disabled, true);
  const pendingStart = {
    ...ctx,
    operations: [{ operation_id: "op-start", status: "pending_approval", kind: "engine_start", resource_ids: { model_ids: ["model-a"] } }],
  };
  assert.equal(Lib.primaryAction(model(), pendingStart).key, "start");
  const runningStart = {
    ...ctx,
    operations: [{ operation_id: "op-run", status: "running", kind: "engine_start", resource_ids: { model_ids: ["model-a"] } }],
  };
  const startingOp = Lib.primaryAction(model(), runningStart);
  assert.equal(startingOp.key, "starting");
  assert.equal(startingOp.disabled, true);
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
  assert.equal(Lib.sensevoiceRoleForPath("silero_vad.onnx"), "vad");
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

test("mili-tts recipe maps Hugging Face files and builtin runtime starts TTS", () => {
  assert.ok(Lib.DOWNLOAD_ENGINES.includes("mili-tts"));
  assert.equal(Lib.MILI_TTS_RECIPE.repo, "kevinzhow/mili-tts");
  assert.equal(Lib.miliTtsRoleForPath("mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"), "main");
  assert.equal(Lib.miliTtsRoleForPath("mili-yomi-zh/mili-yomi-zh-q8_0.gguf"), "yomi");
  assert.equal(Lib.miliTtsRoleForPath("mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf"), "voice");
  const applied = Lib.applyMiliTtsRecipe([
    { path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf" },
    { path: "mili-yomi-zh/mili-yomi-zh-q8_0.gguf" },
    { path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf" },
    { path: "README.md" },
  ]);
  assert.equal(applied.roles["mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"], "main");
  assert.equal(applied.roles["mili-yomi-zh/mili-yomi-zh-q8_0.gguf"], "yomi");
  assert.equal(applied.selected["README.md"], undefined);
  const action = Lib.primaryAction(
    model({ id: "mili", engine: "mili-tts", mode: "tts", family: "mili", status: "ready" }),
    { runtimes: [{ id: "host-mili-tts", engine: "mili-tts", status: "ready", builtin: true }], instances: [], downloads: [], operations: [] },
  );
  assert.equal(action.key, "start");
});

test("supportedRuntimes lists catalog and matching installed engines", () => {
  const mili = {
    engine: "mili-tts",
    catalog: { runtimes: [{ id: "host-mili-tts", kind: "builtin", engine: "mili-tts" }] },
  };
  const miliListed = Lib.supportedRuntimes(mili, [
    { id: "host-mili-tts", engine: "mili-tts", status: "ready", builtin: true },
    { id: "rt-llama", engine: "llama.cpp", status: "ready" },
  ]);
  assert.equal(miliListed.length, 1);
  assert.equal(miliListed[0].id, "host-mili-tts");
  assert.equal(miliListed[0].prescribed, true);
  assert.equal(miliListed[0].builtin, true);
  assert.equal(miliListed[0].status, "ready");
  const llama = { engine: "llama.cpp" };
  assert.equal(Lib.supportedRuntimes(llama, []).length, 0);
  const installed = Lib.supportedRuntimes(llama, [
    { id: "rt-llama", engine: "llama.cpp", status: "ready", backend: "cuda", tag: "b1" },
    { id: "host-mili-tts", engine: "mili-tts", status: "ready", builtin: true },
  ]);
  assert.equal(installed.length, 1);
  assert.equal(installed[0].id, "rt-llama");
  const missingCatalog = Lib.supportedRuntimes(mili, []);
  assert.equal(missingCatalog[0].id, "host-mili-tts");
  assert.equal(missingCatalog[0].status, "missing");
  const multi = {
    engine: "llama.cpp",
    catalog: {
      runtimes: [
        { engine: "llama.cpp", kind: "package", backend: "cuda" },
        { engine: "llama.cpp", kind: "package", backend: "vulkan" },
      ],
    },
  };
  const listed = Lib.supportedRuntimes(multi, [
    { id: "rt-cuda", engine: "llama.cpp", status: "ready", backend: "cuda", tag: "b1" },
    { id: "rt-cuda-2", engine: "llama.cpp", status: "ready", backend: "cuda", tag: "b2" },
    { id: "rt-vk", engine: "llama.cpp", status: "broken", backend: "vulkan" },
  ]);
  assert.deepEqual(
    listed.map((item) => item.id),
    ["rt-cuda", "rt-cuda-2", "rt-vk"],
  );
  const compatible = Lib.compatibleRuntimes(multi, [
    { id: "rt-cuda", engine: "llama.cpp", status: "ready", backend: "cuda" },
    { id: "rt-vk", engine: "llama.cpp", status: "broken", backend: "vulkan" },
    { id: "host-mili-tts", engine: "mili-tts", status: "ready", builtin: true },
  ]);
  assert.deepEqual(
    compatible.map((item) => item.id),
    ["rt-cuda"],
  );
  assert.equal(
    Lib.preferredStartRuntimeId(
      {
        engine: "mili-tts",
        catalog: { start: { runtime_id: "host-mili-tts" }, runtimes: [{ id: "host-mili-tts", engine: "mili-tts" }] },
      },
      [
        { id: "host-mili-tts", engine: "mili-tts", status: "ready", builtin: true },
        { id: "host-onnxruntime", engine: "onnxruntime", status: "ready", builtin: true },
      ],
    ),
    "host-mili-tts",
  );
  assert.equal(
    Lib.preferredStartRuntimeId({ engine: "llama.cpp" }, [
      { id: "rt-b", engine: "llama.cpp", status: "ready", variant: "vulkan", tag: "b1" },
      { id: "rt-a", engine: "llama.cpp", status: "ready", variant: "cuda", tag: "b1" },
    ]),
    "rt-a",
  );
  assert.equal(Lib.preferredStartRuntimeId({ engine: "llama.cpp" }, []), "");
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

test("catalog presets merge with installed models and download as primary", () => {
  const catalog = [
    {
      id: "sensevoice-small",
      name: "SenseVoice Small",
      name_zh: "SenseVoice Small",
      description: "On-device ASR",
      description_zh: "端侧语音识别",
      engine: "onnxruntime",
      mode: "asr",
      family: "sensevoice",
      source: "modelscope",
      repo: "iic/SenseVoiceSmall-onnx",
      revision: "master",
      runtime: { id: "host-onnxruntime", kind: "builtin", engine: "onnxruntime" },
      start: { runtime_id: "host-onnxruntime", endpoint: "/api/asr" },
      files: [{ path: "model_quant.onnx", role: "main", url: "https://modelscope.cn/models/iic/SenseVoiceSmall-onnx/resolve/master/model_quant.onnx" }],
    },
    {
      id: "mili-tts",
      name: "mili-tts",
      description: "On-device speech",
      engine: "mili-tts",
      mode: "tts",
      family: "mili",
      source: "huggingface",
      repo: "kevinzhow/mili-tts",
      revision: "main",
      runtime: { id: "host-mili-tts", kind: "builtin", engine: "mili-tts" },
      start: { runtime_id: "host-mili-tts", endpoint: "/api/tts" },
      files: [{ path: "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf", role: "main", url: "https://huggingface.co/kevinzhow/mili-tts/resolve/main/mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf" }],
    },
  ];
  const empty = Lib.mergeCatalogModels([], catalog, "zh");
  assert.equal(empty.length, 2);
  assert.equal(empty[0].id, "catalog:sensevoice-small");
  assert.equal(empty[0].status, "available");
  assert.equal(empty[0].catalog_only, true);
  assert.equal(empty[0].description, "端侧语音识别");
  assert.equal(empty[0].files[0].url.includes("model_quant.onnx"), true);
  const download = Lib.primaryAction(empty[0], { instances: [], downloads: [], operations: [], runtimes: [] });
  assert.deepEqual({ key: download.key, kind: download.kind, catalogId: download.catalogId }, { key: "download", kind: "catalog_download", catalogId: "sensevoice-small" });
  const pending = Lib.primaryAction(empty[0], {
    instances: [],
    downloads: [],
    operations: [{ operation_id: "op-cat", status: "pending_approval", resource_ids: { catalog_id: "sensevoice-small" } }],
    runtimes: [],
  });
  assert.equal(pending.key, "waiting_approval");
  const installed = Lib.mergeCatalogModels(
    [
      model({
        id: "sv-ready",
        name: "SenseVoice Small",
        engine: "onnxruntime",
        mode: "asr",
        family: "sensevoice",
        source: "modelscope",
        repo: "iic/SenseVoiceSmall-onnx",
        files: [{ role: "main", path: "model_quant.onnx", remote_path: "model_quant.onnx" }],
      }),
    ],
    catalog,
    "en",
  );
  assert.equal(installed.length, 2);
  assert.equal(installed[0].id, "sv-ready");
  assert.equal(installed[0].catalog_id, "sensevoice-small");
  assert.equal(installed[0].catalog_only, undefined);
  assert.equal(installed[0].files[0].url.includes("model_quant.onnx"), true);
  assert.equal(installed[1].id, "catalog:mili-tts");
  assert.equal(Lib.primaryAction(installed[0], { runtimes: [{ id: "host-onnxruntime", engine: "onnxruntime", status: "ready" }], instances: [], downloads: [], operations: [] }).key, "start");
});

test("catalog download fills missing files on an installed preset", () => {
  const catalog = [
    {
      id: "sensevoice-small",
      engine: "onnxruntime",
      family: "sensevoice",
      repo: "iic/SenseVoiceSmall-onnx",
      files: [
        { path: "model_quant.onnx", role: "main" },
        { path: "silero_vad.onnx", role: "vad" },
      ],
    },
  ];
  const merged = Lib.mergeCatalogModels(
    [
      model({
        id: "sv-ready",
        engine: "onnxruntime",
        family: "sensevoice",
        repo: "iic/SenseVoiceSmall-onnx",
        files: [{ role: "main", path: "model_quant.onnx", remote_path: "model_quant.onnx" }],
      }),
    ],
    catalog,
    "en",
  );
  const gaps = Lib.catalogGaps(merged[0]);
  assert.equal(gaps.length, 1);
  assert.equal(gaps[0].role, "vad");
  const action = Lib.primaryAction(merged[0], {
    runtimes: [{ id: "host-onnxruntime", engine: "onnxruntime", status: "ready" }],
    instances: [],
    downloads: [],
    operations: [],
  });
  assert.equal(action.key, "complete_download");
  assert.equal(action.kind, "catalog_download");
  assert.equal(action.catalogId, "sensevoice-small");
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

test("manage dialog offers start or restart and never stop", () => {
  const ctx = { instances: [], downloads: [], operations: [], runtimes: [runtime] };
  const instance = (status, id = "i-1") => ({ id, status, model_ids: ["model-a"] });
  assert.deepEqual(Lib.manageAction(model(), ctx), { key: "start", disabled: false });
  assert.deepEqual(Lib.manageAction(model(), { ...ctx, instances: [instance("ready")] }), {
    key: "restart",
    instanceId: "i-1",
    disabled: false,
  });
  assert.deepEqual(Lib.manageAction(model(), { ...ctx, instances: [instance("starting")] }), { key: "starting", disabled: true });
  assert.deepEqual(Lib.manageAction(model(), { ...ctx, instances: [instance("stopping")] }), { key: "stopping", disabled: true });
  const restarting = [{ operation_id: "op", status: "running", kind: "engine_start", resource_ids: { model_ids: ["model-a"], instance_id: "i-1" } }];
  assert.equal(Lib.manageAction(model(), { ...ctx, instances: [instance("stopping")], operations: restarting }).key, "starting");
  assert.equal(Lib.manageAction(model(), { ...ctx, instances: [instance("ready"), instance("ready", "i-2")] }), null);
  assert.equal(Lib.manageAction(model(), { ...ctx, runtimes: [] }), null);
});

test("manage dialog copy keys exist in both locales", () => {
  const app = readFileSync(join(here, "app.js"), "utf8");
  for (const key of [
    "action.manage",
    "action.restart",
    "toast.restarting",
    "manage.voiceHintRunning",
    "manage.title",
    "manage.voice",
    "manage.voiceHint",
    "manage.voiceSaved",
    "manage.noVoiceAsr",
    "manage.noVoiceFixed",
    "voice.suqing",
    "voice.linxi",
    "voice.luchuan",
  ]) {
    const matches = [...app.matchAll(new RegExp('"' + key.replace(".", "\\.") + '":', "g"))];
    assert.equal(matches.length, 2, "locale copy missing " + key);
  }
  assert.match(app, /data-act": "open-manage"/);
  assert.match(app, /"manage-restart" : "manage-start"/);
  assert.match(app, /submitWrite\("engine_restart"/);
  assert.doesNotMatch(app, /manage-stop/);
  assert.doesNotMatch(app, /data-act": "open-start"/);
  assert.doesNotMatch(app, /data-act": "view-services"/);
});

test("card menu closes in place and hands focus back to its trigger", () => {
  const app = readFileSync(join(here, "app.js"), "utf8");
  const css = readFileSync(join(here, "style.css"), "utf8");
  // Clearing the flag alone leaves a stale menu in the DOM.
  assert.equal([...app.matchAll(/state\.menuFor = null/g)].length, 1);
  assert.match(app, /openDetailDialog\(target\.dataset\.modelId, dismissCardMenu\(target\)\)/);
  assert.match(app, /openManageDialog\(target\.dataset\.modelId, dismissCardMenu\(target\)\)/);
  assert.match(css, /@media \(hover: hover\) \{[^@]*\.lm-menu-item:hover/);
  assert.match(css, /:not\(\[data-input="pointer"\]\) \.lm-menu-item:focus \{[^}]*var\(--command-ring\)/);
});
