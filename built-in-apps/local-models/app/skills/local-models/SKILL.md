---
name: local-models
description: Use when the user asks about local models managed by the built-in Local Models app (release:local-models) on every desktop host: on-device mili-tts voices, built-in ONNX Runtime SenseVoice ASR (ModelScope iic/SenseVoiceSmall-onnx), llama.cpp / audio.cpp / stable-diffusion.cpp runtimes, Hugging Face / ModelScope weights, or starting loopback inference. Prefer mcp__app-local-models-tts__speak over inventing a TTS pipeline. Do not transcribe audio yourself; start SenseVoice then the chat mic uses host /api/asr. Do not use for cloud model APIs or remote inference.
---

# Local Models app (release:local-models)

This skill drives the built-in **Local Models** app through its Host MCP servers.
The app manages on-device mili-tts voices (host process), a built-in ONNX
Runtime (host process, no ZIP), official Windows x64 llama.cpp / audio.cpp /
stable-diffusion.cpp packages, model files and local engine processes under
`$XGRASS_APP_DATA/models/<model-id>/` and `$XGRASS_APP_DATA/runtime/<runtime-id>/`.
It never transcribes or runs llama/audio/sd inference for the user and never
changes chat models. Host TTS tools appear only while Local Models is running;
chat Speak uses `/api/tts` without this app. Chat microphone uses host
`GET/POST /api/asr` when a SenseVoice session is loaded.

## 1. Before calling tools

1. Confirm the exact app key with the `app` tool: `list` / `get` should show
   `release:local-models` (id `local-models`). Do not guess another key or edit
   `$XGRASS_HOME/apps` by hand.
2. `app open` **only displays the UI**. It does not download, install, start or
   change anything. Use it only when the user wants to see the page, then stop.
3. The app's management service starts only by explicit user/launch action
   (`app start` or Opening it when the user asks). Starting the app does **not**
   download weights, install runtimes or auto-start a previous inference
   instance.
4. Tools and this skill appear on the **next worker turn** after the service is
   running. When the current worker turn has no Local Models tools, report the
   remaining step explicitly; do not bypass it with shell or direct HTTP.
5. Always discover the actual injected tool names in this turn. They normally
   look like `mcp__app-local-models-models__model_list`,
   `mcp__app-local-models-models__runtime_install`, or
   `mcp__app-local-models-tts__speak`. Use the prefix actually injected by the
   harness; never assume a different server or call HTTP directly.
6. Do not use shell, PowerShell, Python, curl, or host filesystem commands to
   replace these tools. Do not read or print host tokens, MCP credentials,
   service ports, `XGRASS_*` environment variables or absolute data paths.

## 2. Read first (no approval needed)

Read-only tools are safe to call immediately:

- `runtime_releases(engine, backend?, tag?)` — list official Windows x64
  packages, variants, dependencies, sizes and checksum availability. `latest`
  is resolved to an exact tag before any approval request. Does **not** apply
  to `onnxruntime` (built-in host runtime `host-onnxruntime`, always ready).
- `runtime_list(runtime_id?)` — installed runtimes, status and occupying
  instances; works offline. Always includes `host-onnxruntime`.
- `model_list(model_id?, engine?)` — locally managed models, components,
  modes, status and occupying instances.
- `model_files(source, repo, revision?, prefix?, cursor?, limit?)` — list files
  in a public Hugging Face (`huggingface`) or ModelScope (`modelscope`)
  repository. Default page size is 50, max 200; follow `next_cursor`.
- `operation_status(operation_id)` — approval state and final
  `download_id` / `instance_id` for the current app generation.
- `download_status(download_id?)` — progress, current file, total bytes,
  failures and whether a partial download can resume.
- `engine_status(instance_id?)` — instance phase, models, backend, load mode,
  ready loopback address or failure reason.

## 3. Write workflow (every change needs chat approval)

All write tools return immediately after preflight with `operation_id` and
`pending_approval: true`. They do **not** mean the action completed.

1. **Preflight and preconditions.** Read state first. For example, before
   starting: `model_list` must show `status: "ready"`, and `runtime_list` must
   show a ready runtime with the same engine. Before deleting, ensure nothing
   occupies the resource.
2. **Submit once.** Call the write tool with a fresh `request_id` (retries of
   the same intent reuse the same `request_id`; do not submit a second time
   while `pending_approval` is true). The user approves or denies the existing
   chat approval card. Never claim the user approved it yourself.
3. **Wait for approval result.** Poll `operation_status(operation_id)` until it
   is no longer `pending_approval`:
   - `completed` with a `download_id` or `instance_id`: continue to track that
     task/instance.
   - `denied` / `failed` with `error.code` `APPROVAL_DENIED` or
     `APPROVAL_TIMEOUT`: stop. **Do not retry the write automatically.** Ask
     the user if they want to submit a new request.
   - Preflight errors returned synchronously (for example
     `RESOURCE_BUSY`, `NOT_FOUND`, `PORT_IN_USE`, `INVALID_ARGUMENTS`) have no
     operation; fix the cause or report it.
4. **Track downloads.** Use `download_status(download_id)` until its phase is
   `completed` (`queued → downloading → verifying → installing → completed`),
   `failed` (codes such as `CHECKSUM_MISMATCH`, `DOWNLOAD_FAILED`,
   `RESOURCE_BUSY`) or `cancelled`. Then re-read `model_list` / `runtime_list`
   to confirm `status: "ready"`. A model or runtime is usable only when its
   ready manifest exists.
5. **Start and wait for ready.** Call `engine_start(runtime_id, model_ids[],
   port?)`, wait for the operation to provide `instance_id`, then poll
   `engine_status(instance_id)` until `status: "ready"` (or `failed` with
   `START_TIMEOUT`, `PROCESS_EXITED`, `MODEL_INCOMPATIBLE`, …). Only a `ready`
   instance has an address. Starting can take up to 300 seconds on large
   models; loading / lazy-registered states are not ready.
6. **Deliver the address.** Report the returned loopback address such as
   `http://127.0.0.1:<port>/v1` (llama/audio/sd) or host `/api/asr` for
   onnxruntime, and remind the user that it is **only reachable on the machine
   running the harness**. State which engine, backend, model and instance id
   are running. Do not call the inference API yourself and do not claim that
   inference was tested or works on the GPU; only the engine's readiness probe
   was verified. For SenseVoice, tell the user the chat microphone will use
   host ASR while that session is loaded.
7. **Stop / delete and verify.** `engine_stop(instance_id)` stops only that
   instance's process tree; multiple instances of the same model are separate
   and must be stopped by their own `instance_id`. After approval, re-read
   `engine_status(instance_id)` to confirm `stopped`. `model_delete` /
   `runtime_delete` fail with `RESOURCE_BUSY` while an instance or download
   uses them; stop/delete in the right order and re-read the lists to confirm.

## 4. Tool arguments and examples

### Four engine starters

- **llama.cpp** — one main GGUF (or a complete shard set), optional mmproj for
  vision. Modes: `chat`, `vision`, `embedding`, `rerank`.
  ```json
  model_download({
    "name": "Qwen GGUF",
    "engine": "llama.cpp",
    "mode": "chat",
    "files": [
      { "source": "huggingface", "repo": "org/model", "revision": "main",
        "path": "model-Q4_K_M.gguf", "role": "main" }
    ]
  })
  engine_start({ "runtime_id": "rt-...", "model_ids": ["qwen-gguf-..."] })
  ```
  Vision adds `{ "source": "...", "repo": "...", "path": "mmproj.gguf",
  "role": "mmproj" }`. Embedding/rerank use their modes and start with
  `--embedding` / `--reranking`; the app builds engine arguments from the
  verified manifest — you never pass commands or flags.

- **audio.cpp** — one instance can serve several TTS/ASR models. Family is
  required; task matches the mode (`tts` / `asr`).
  ```json
  model_download({
    "name": "Kokoro TTS",
    "engine": "audio.cpp",
    "mode": "tts",
    "family": "kokoro",
    "task": "tts",
    "files": [
      { "source": "modelscope", "repo": "org/kokoro", "revision": "master",
        "path": "model.onnx", "role": "main" }
    ]
  })
  engine_start({ "runtime_id": "rt-...", "model_ids": ["kokoro-tts-..."] })
  ```
  Add more compatible audio model ids in `model_ids[]` to serve several models
  in one instance. Instances load models lazily; `engine_status` distinguishes
  registered / on-demand from actually loaded.

- **stable-diffusion.cpp** — one image model per instance. Use either one
  `checkpoint` part, or `diffusion_model` plus `vae` and one of `llm`, `clip`,
  `text_encoder`.
  ```json
  model_download({
    "name": "SD Image",
    "engine": "stable-diffusion.cpp",
    "mode": "image",
    "files": [
      { "source": "huggingface", "repo": "org/sd", "path": "model.safetensors", "role": "checkpoint" }
    ]
  })
  engine_start({ "runtime_id": "rt-...", "model_ids": ["sd-image-..."] })
  ```

- **onnxruntime** — built-in host ONNX Runtime (CPU) on Windows, macOS and
  Linux, including Apple Silicon. Do **not** call `runtime_install`. Download
  FunASR SenseVoice Small ONNX from ModelScope, then start with
  `runtime_id: "host-onnxruntime"`. One ASR model per instance. Start asks the
  host to `onnx.load` those files; the instance address is this harness
  `http://127.0.0.1:<host-port>/api/asr`. Chat microphone uses that endpoint
  while the session is loaded. MCP still does not transcribe.
  ```json
  model_download({
    "name": "SenseVoice Small",
    "engine": "onnxruntime",
    "mode": "asr",
    "family": "sensevoice",
    "files": [
      { "source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "revision": "master",
        "path": "model_quant.onnx", "role": "main" },
      { "source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "revision": "master",
        "path": "tokens.json", "role": "tokenizer" },
      { "source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "revision": "master",
        "path": "config.yaml", "role": "config" },
      { "source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "revision": "master",
        "path": "am.mvn", "role": "other" },
      { "source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "revision": "master",
        "path": "chn_jpn_yue_eng_ko_spectok.bpe.model", "role": "other" }
    ]
  })
  engine_start({ "runtime_id": "host-onnxruntime", "model_ids": ["sensevoice-small-..."] })
  ```

### Runtime install

Call `runtime_releases(engine, backend, tag)` first, pick an exact `tag` and
`variant` from the returned builds (if several CUDA builds exist, `variant` is
mandatory, e.g. `cuda-12.4`; Vulkan uses `vulkan`), then:

```json
runtime_install({
  "engine": "llama.cpp",
  "backend": "cuda",
  "tag": "b5000",
  "variant": "cuda-12.4",
  "request_id": "rt-llama-b5000-cuda124"
})
```

Official sources only: `llama.cpp` from `ggml-org/llama.cpp`, `audio.cpp` from
`0xShug0/audio.cpp`, `stable-diffusion.cpp` from `leejet/stable-diffusion.cpp`.
Never invent asset names, mirrors, hashes or local paths. Missing trusted
SHA-256 or program/dependency files fail instead of falling back to CPU or an
arbitrary source.

## 5. Failure recovery

- `INVALID_ARGUMENTS` / `MODEL_INCOMPATIBLE`: correct the arguments or choose a
  runtime matching the model engine/mode. Do not retry unchanged.
- `NOT_FOUND`: re-read `runtime_list` / `model_list` / `download_status`; the
  resource may have been deleted.
- `RESOURCE_BUSY`: stop the occupying instance first (`engine_status` and
  `engine_stop`) or wait for the active download to finish/cancel. Never delete
  or stop unrelated resources to clear it.
- `PORT_IN_USE`: call `engine_start` again without `port` (auto allocation) or
  choose a free port; do not kill processes to free a port.
- `CHECKSUM_MISMATCH` / `DOWNLOAD_FAILED`: read `download_status` error; if the
  task can resume (`resumable: true`) resubmit the same download request (a new
  operation is still required), otherwise start a clean download. Never bypass
  verification or fabricate a ready manifest.
- `APPROVAL_DENIED` / `APPROVAL_TIMEOUT`: no side effect occurred. Do not retry
  automatically; report the denial/timeout to the user.
- `START_TIMEOUT` / `PROCESS_EXITED`: read `engine_status` log tail (sanitized)
  and retry start only after the cause is addressed; retrying is a new write and
  needs a new approval.
- Download cancel: `download_cancel(download_id)` requires approval; after
  approval re-read `download_status`; partial data remains only for tasks with
  a trusted SHA-256 and can be resumed by submitting the install/download again.
- Stopping the app or host kills its service and engine processes; committed
  models/runtimes remain, interrupted downloads do not auto-resume, and old
  running instances never come back automatically.

## 6. Host mili-tts (Speech page)

The Speech page lives inside Local Models. Synthesis runs in the host with
[mili-tts](https://github.com/kevinzhow/mili-tts): bilingual (zh/en) GGUF trunk,
`mili-yomi-zh`, and FiLM voice adapters. Audio is 24 kHz WAV. Weights cache
under `$XGRASS_HOME` `tts/`, not the app's model directory.

The manifest also declares `mcp: [{ "name": "tts", "command": "host" }]`,
exposed as `app-local-models-tts` while the app is running:

- `mcp__app-local-models-tts__voices` — list voices and whether models are on disk.
- `mcp__app-local-models-tts__ensure` — download missing GGUF files into the host
  TTS cache. Do this once before the first speak if `ready` is false.
- `mcp__app-local-models-tts__speak` `{ "text": string, "voice"?: "suqing"|"linxi"|"luchuan" }`
  — synthesize and play on the host. Keep `text` under 8000 characters.
  Returns `id`, `voice`, `durationMs`. It does not return WAV bytes.
- `mcp__app-local-models-tts__focus` — show Local Models on the Speech page
  (voices, download, test). Display only.

Voices:

- `suqing` (苏晴, default) — female
- `linxi` (林溪) — female
- `luchuan` (陆川) — male

The selected voice is a host setting shared with the chat Speak button.

Use `speak` when the user asks to hear a reply, read a paragraph aloud, or
preview a voice. Do not speak every assistant turn. Do not claim the models
are ready until `voices` or `ensure` says `ready: true`. There is no cloud TTS
and no extra API key. Weights come from Hugging Face `kevinzhow/mili-tts`
(override the hub with `HF_ENDPOINT` if needed). Chat Speak uses `/api/tts` on
the host and does not need this MCP.

`app open` only displays the UI. Host TTS tools are available on the **next**
worker turn after Local Models is running. The iframe uses `#ttsAccess` /
`x-tts-access` for `/apps/release/local-models/tts/...`. It never posts to the
app inbox token. The Python `/v1` proxy stays on
`/apps/release/local-models/local-models/v1` and does not require the TTS token.

## 7. Boundaries and prohibitions

- Never call shell commands, write files under `$XGRASS_HOME/apps`,
  `$XGRASS_HOME/apps/local-models/data` or runtime directories, or invoke
  engine executables directly. The app owns all downloads, extraction, locks
  and process trees.
- Never expose `XGRASS_APP_TOKEN`, MCP credentials, the internal service port or
  absolute user paths in any response, log or chat message.
- Never modify the app's `Host` MCP path through the UI proxy (`/mcp` is not a
  UI route), and never skip the MCP bridge authentication.
- Never claim a model downloaded, verified, started, stopped or deleted until
  you have re-read its state from the shared business tools (UI and MCP share
  one state). The `/host/activity/events` stream is only a refresh hint.
- Never claim inference results, GPU utilization, VRAM estimates or benchmark
  performance. Only report what the tools return: readiness, load mode,
  backend, loopback address and sanitized errors.
- Never transcribe audio yourself, never call `/api/asr/transcribe`, and never
  delete `host-onnxruntime`. Start SenseVoice through `engine_start`; the chat
  microphone uses host ASR while that session is loaded.
