# CUA migration baseline and D1 record

Plan: `.cursor/plans/替换桌面_cua_驱动_8d6f45f5.plan.md` (P0 + D1).

## P0 baseline (before changes)

- Base commit: `a7e0f04 feat: Embed a standalone Rust node in the Android app`.
- `git status --short`: clean.
- Toolchain on this host: Node `v24.14.0` (below upstream recommended
  `^24.22.3 || >=26.13.1`), pnpm `11.9.0`, cargo `1.99.1`; `dotnet` and `java`
  are not on `PATH`.
- Existing Node tests:
  - `node --test scripts/prepare-sidecar.test.mjs`: passed.
  - `node --test scripts/macos-dev-runner.test.mjs`: failed in this checkout
    because `@tauri-apps/cli` is not installed in `ui/node_modules` (the test
    spawns the Tauri wrapper) and several assertions read missing local inputs.
    Left unchanged (pre-existing baseline failure).
- Rust baseline `cargo test -p xgrass-core --lib cua` was started before D1,
  did not finish within the 10-minute foreground window on this host, and was
  stopped. It is not reported as passing.
- No installers, signatures, releases, or commits were produced.

## D1 status (desktop standalone runtime)

Implemented:

- `vendor/deepseek-cua/`
  - `upstream/computer-use/` — verbatim copy of the pinned upstream
    `packages/computer-use` tree (commit `361c7c02f1cd`, DeepSeek Harness
    `0.4.1-alpha.2`): `cua-mcp`, `cua`, `computer-use`, `tool-cua`,
    `cua-windows`, `cua-macos`, `app-cast`, `cua-animations` with native
    sources and tests.
  - `upstream/apps-cli/` — upstream launcher sources the adapter is reduced
    from; `upstream/THIRD_PARTY_NOTICES.md` and MIT license text preserved.
  - `adapter/launch.mjs` — xgrass-specific launcher that boots **only** the
    `cua-mcp` profile over stdio with `@deepseek-ai/dsh-app-boot`; it does not
    import the full `@deepseek-ai/dsh` CLI package (whose closure pulls
    unrelated model/UI/Electron profiles) and does not depend on `D:` paths,
    global `dsh`, or runtime network installation.
  - `package.json` + `package-lock.json` — exact pinned runtime closure
    (122 installed packages, upstream CUA packages `0.4.1-alpha.2` with
    integrity hashes). Installed at build time by `scripts/prepare-cua.mjs`.
- `scripts/prepare-cua.mjs`
  - Builds `cua-runtime/` (ignored by git) atomically with `npm ci` in a
    staging directory, validates native helpers, copies licenses, and writes
    `manifest.json` (upstream commit, entry, Node requirement, three tools,
    isolation env names, native helper paths, license checksums, component
    SHA-256).
  - Supports `--platform`, `--arch`, `--out`, `--verify`, `--force`,
    `--reuse-existing`, `--offline`, `--skip-install`.
  - Linux is skipped (no desktop CUA runtime built or packaged).
  - Windows x64 requires `dsh-cua-windows.exe` and `dsh-app-cast-helper.exe`
    from the pinned package; non-x64 requires a helper built from the vendored
    native source first.
- `scripts/cua-runtime-smoke.mjs`
  - Isolated `DSH_HOME` / `DSH_CUA_WORKSPACE` `/` `DSH_CUA_CONSENT=elicit`
    handshake: `initialize`, `tools/list` exactly
    `cua_get_api_reference` / `cua_run_code` / `cua_reset`, API reference
    completeness, cross-call variable persistence **without calling `cua.getApp`
    or touching the desktop**, `cua_reset` clearing variables, clean stdin EOF
    exit.
- `scripts/prepare-cua.test.mjs` — covers vendor pin/license provenance,
  helper layout, Linux skip, manifest reuse invalidation, Tauri resource/env
  wiring, and the live three-tool smoke test when `cua-runtime/` exists.
- `src-tauri/tauri.conf.json` + `src-tauri/src/sidecar.rs`:
  - build/dev commands run `prepare-cua.mjs` before Tauri;
  - `../cua-runtime` is bundled as resource `cua-runtime`;
  - sidecar receives `XGRASS_CUA_RUNTIME` from the existing resource lookup.
  - The legacy `cua-driver` sidecar, its downloader and its binary resource
    were removed in the D7 follow-up recorded below.

## Verification run (Windows 11 x64, Node v24.14.0)

- `node scripts/prepare-cua.mjs --force --verify` — passed:
  prepared `cua-runtime` (win32-x64, 122 packages, upstream `361c7c02f1cd`),
  3-tool handshake passed, reference length 18,322 chars.
- `node scripts/prepare-cua.mjs --verify` — passed via reuse path.
- `node --test scripts/prepare-cua.test.mjs` — 7/7 passed.
- `node --test scripts/prepare-sidecar.test.mjs` — 7/7 passed.
- `rg` over `cua-runtime` found no `D:/Projects/deepseek-harness` reference and
  no `XGRASS_CUA_DRIVER` / legacy `fetch-cua-driver` reference.

## D2–D4 and packaging follow-up (this pass)

Implemented:

- `crates/xgrass-harness/src/cua_mcp.rs`: independent MCP client for the pinned
  `cua-mcp` runtime with form-elicitation capability, structured consent
  metadata extraction (`kind=application|systemInput`, `appId`, display name,
  decision labels), cancel/timeout aware calls, exact three-tool validation,
  and sanitized environment (host tokens/API keys/XGRASS/DSH env removed).
- `crates/xgrass-core/src/cua.rs`:
  - desktop path now resolves packaged `cua-runtime` + host/managed Node;
  - per-task isolated `DSH_HOME` / workspace and stateful connection, lease
    acquired on first `cua_run_code`, not on preload/API reference;
  - worker tools are plain `cua_get_api_reference`, `cua_run_code`,
    `cua_reset`; schemas come from the runtime's `tools/list`;
  - `cua_run_code` requires `description` + `code`, defaults timeout 120s,
    caps at 600s including approvals, refuses sandbox escalation fields,
    degrades images for text-only models, cancels via reset on task cancel or
    timeout;
  - `cua_reset` clears program state/releases input without revoking grants;
  - task end/shutdown/revoke/main-switch off cancels programs, closes
    connections, removes task workspaces and releases lease; pending consent
    cards are dismissed and denied;
  - application approval is persisted under `cua-mcp:<platform>:<appId>`
    (old driver identifiers are not auto-migrated); system input asks per task
    without persistent checkbox and ignores application auto-approve;
  - Linux reports unavailable and does not build/package a runtime.
- `vendor/deepseek-cua/adapter/patch-runtime.mjs`: deterministic build-time
  patch adds structured consent metadata and the provider-qualified
  application id to form elicitation; `prepare-cua.mjs` applies it.
- `crates/xgrass-core/src/subagent_backend.rs` / `chat.rs` /
  `worker_prompt.rs`: task-aware prepare, desktop gate removed in favour of
  in-tool consent, prompts/skill/disclosure switched to the three tools, and
  legacy `mcp__cua-driver__*` logs no longer suppress desktop disclosure.
- Packaging cleanup: deleted `scripts/fetch-cua-driver.mjs`; removed
  `pretauri`, `cua-driver` external binary and old Linux driver dependencies;
  Tauri bundles only `cua-runtime` + `xgrass-harness`; publish workflow runs
  `prepare-cua.mjs --verify`; notices/open-source list/docs updated.

Verification:

- `cargo check -p xgrass-core -p xgrass-harness -p xgrass-host --lib --tests`:
  passed (warnings only).
- `cargo test -p xgrass-core --lib cua::tests`: passed (including the new
  desktop three-tool isolated-state/lease/escalation-refusal test against the
  prepared runtime).
- `cargo test -p xgrass-harness --lib cua_mcp`: 5/5 passed.
- `cargo test -p xgrass-core --lib worker_prompt`, `subagent_backend`: passed.
- `node --test scripts/prepare-cua.test.mjs scripts/prepare-sidecar.test.mjs`:
  14/14 passed; `prepare-cua.mjs --verify` three-tool smoke passed.
- `cargo check --workspace` fails only at the pre-existing `src-tauri`
  resource check because `src-tauri/binaries/xgrass-harness-*.exe` is not
  staged in this working tree; run `prepare-sidecar.mjs` before a full Tauri
  check/build.
- `cargo test -p xgrass-core --lib chat::tests::message_mode_interrupt_unblocks_pending_cua_consent`
  was started in the background and then killed because the process did not
  exit. It produced **no pass/fail result**. That does not retract the
  D1–D4 checks above. The consent-deny path itself passed in
  `cua::tests::fail_pending_for_denies_cua_wait_and_dismisses_only_its_request`.
  The chat-layer message/stop interrupt tests that construct a full
  `ChatService` remain unverified in this run.

## A1 follow-up (Android contract, pause and cancellation)

Implemented:

- `crates/xgrass-core/src/mobile_control.rs`:
  - projection adds `route`, `surfaceEpoch`, `allowLocalOcr` (old projections
    default to `main` / `0` / `false`);
  - action requests carry trusted `route` and `surfaceEpoch` outside `args`
    (old requests default to `main` / `0`);
  - `Paused` maps to `CONTROL_PAUSED`; new error codes `ROUTE_MISMATCH`,
    `SURFACE_CHANGED`, `ROUTE_UNAVAILABLE`;
  - `MobileControlBackend::cancel_request` for out-of-band cancellation.
- `crates/xgrass-core/src/mobile_cua.rs`: action requests fill route/surface
  from the authoritative projection; tool names and schemas unchanged.
- `android/.../cua/ControlSession.kt`:
  - projection JSON carries route/surfaceEpoch/allowLocalOcr;
  - `grant` accepts optional route + allowLocalOcr and assigns a new
    `surfaceEpoch` for background grants;
  - pause no longer fires the permanent invalidation listener; separate
    pause listener, retained owner task, action epoch, resume restricted to
    the original task, paused grants still expire on the original monotonic
    deadline, and resume cannot extend it.
- `android/.../cua/ControlExecutor.kt`:
  - snapshots bind `hostEpoch/grantEpoch/taskId/route/surfaceEpoch/actionEpoch/windowId`;
  - legacy main requests remain accepted, while a background grant rejects
    missing/mismatched route or surface and returns `ROUTE_UNAVAILABLE` instead
    of touching the main screen;
  - `pauseForGrant()` drops the snapshot but keeps the task lease;
  - `cancelRequest(requestId)` cancels queued/in-flight reads before actions;
  - first lease binds the original task in the session.
- JNI/Kotlin cancellation chain: Rust pending guard removes the waiter and
  notifies `onControlCancel` even when the outer future is dropped; new
  `NativeHostBridge.nativeCancelControlRequest`, `NodeHostController`
  forwarding, and bounded `Channel(16)` serial request queue in `AppContainer`;
  queue overflow returns structured `CONTROL_BUSY` without blocking revoke.
- Contracts updated (`contracts/android-bridge/v1/README.md` and
  `success.json` `route`/`surfaceEpoch`) and tests extended.

Verification:

- `cargo test -p xgrass-core --lib mobile_control`: 6/6 passed.
- `cargo check -p xgrass-android --lib --target aarch64-linux-android`
  (with Android NDK 28.2 clang on PATH): passed.
- Android Gradle JDK (`Android Studio/jbr`) and SDK available:
  `gradlew.bat :app:testDebugUnitTest -PxgrassNoNative=true`: 474 tests passed
  (includes new route binding, pause/resume/expiry, cancel-in-flight,
  hostEpoch token binding and old fixture compatibility tests).

## A2/A3/A5-main and desktop settings follow-up (this pass)

Implemented on Android (Kotlin, no copied dsh-Go source/assets):

- **A2 on-device OCR (`WindowOcr.kt`, `MlKitWindowTextRecognizer.kt`)**:
  - `WindowTextRecognizer` seam with `UnavailableWindowTextRecognizer` fallback;
    bundled offline ML Kit Chinese/Latin OCR (`text-recognition-chinese:16.0.1`,
    proprietary ML Kit terms recorded in both `THIRD_PARTY_NOTICES.md` files).
  - OCR runs only when the holder separately grants `allowLocalOcr`, API 34+,
    the accessibility tree has no text, the window has no password field, and
    the page is not OTP/payment. Tree text remains primary.
  - One window frame per observation is shared between OCR and an explicitly
    allowed model screenshot; OCR requires no screenshot upload permission.
  - Capture callback/decode/scale/compress runs on a dedicated background
    executor, not main; latch waits in cancellable 50 ms slices; canceled/late
    frames are discarded and buffers/bitmaps are released.
  - OCR entries carry `source=ocr`, mapped bounds (including 90° orientation
    mapping and clamping), `actions=[]`, and no `elementToken`; common phone,
    email, card, ID and OTP patterns are redacted; duplicates against the
    accessibility tree and overlapping OCR boxes are removed; results are
    bounded by count/length/byte budgets.
  - OCR timeout (4 s), cancellation, window change, grant change, timeout and
    sensitive text discard results. Accessible or OCR-detected OTP/payment
    pages pause the grant and return `SENSITIVE_UI`; recognized text never
    becomes clickable. Contract updated in `contracts/android-bridge/v1/README.md`.
  - Phone control page adds separate “端侧文字识别” and “允许窗口截图”
    switches (selection locked while active/paused), plus local self-test.

- **A3 progress/overlay/takeover (`ControlTaskProgress`, `ControlOverlayController.kt`,
  `NodeHostService.kt`, `NodeHostUi.kt`)**:
  - One Kotlin-only task progress state (`packageName`, `appLabel`, phase,
    steps, started time) drives notification, system overlay and in-app card;
    no input text/window content/screenshot enters it. Starting a grant never
    starts progress; the first real task operation creates it; only successful
    write/action steps increment counters; normal task release clears it while
    keeping the timed grant.
  - Notification shows app/phase/steps/remaining, adds pause/resume/stop actions
    tagged with `grantEpoch`; stale notification actions from an old grant are
    ignored; paused grants still tick toward their original deadline.
  - Optional overlay (`SYSTEM_ALERT_WINDOW`) provides draggable capsule/details/
    collapsed ball, non-touchable edge glow (off while paused/hidden), distinct
    pause vs sensitive takeover copy, short-tap pause/resume, 1 s hold-to-stop,
    no-confirm stop, open-chat, flip-side alternative, and 48dp targets using
    host theme tokens. Without overlay permission, notification + in-app card
    remain the fallback. Stop/pause/resume call the same ControlSession paths.
  - In-app card shows task progress, pause/resume/stop, overlay permission and
    local self-test; sensitive pause explains that reading/input stopped and
    timer continues.

- **A5 local read-only preview, main route only (`ControlPreview.kt`,
  `NodeHostUi.kt`, `ControlOverlayController.kt`)**:
  - Kotlin-only persisted `control_preview_enabled` preference (not projected
    to Rust); separate from screenshot/OCR grants.
  - Single task/grant/screen-bound capture session shared by in-app preview and
    the overlay details card; at most 5 fps; SD 360×800 / HD 540×1200 with
    landscape swap; JPEG re-encode capped at 128 KiB with HD→SD downgrade then
    frame drop; black frames, oversized/failed frames and target loss report
    distinct reasons and clear the image.
  - Capture starts only with a visible outlet and active task, validates
    grant/task/surface/route/foreground identity before exposing a frame, and
    clears immediately on pause (especially sensitive), task release, revoke/
    expiry, losing foreground, rotation orientation change, hiding the last
    outlet, node service destruction, or switching to a background grant.
  - Preview frames stay local and never go through `nativeOnActionResult`.
    Closing preview leaves explicit screenshot permission unchanged and vice
    versa. UI is read-only: no preview gesture is forwarded to the target app;
    in-app view has collapse/expand and close preview, overlay preview is
    inside the draggable details card with visible-frame/fallback text.

- **Desktop D7 settings/revoke follow-up (`settings.rs`, `db.rs`, `chat.rs`,
  `types.ts`, `CapabilitiesSection.tsx`, locales)**:
  - Added persisted optional `cuaShowPreview` / `cuaShowAnimations`, defaulting
    to true for old configs but effective only while CUA is enabled; exposed in
    settings view and Desktop capability UI with zh/en copy.
  - `/api/cua/revoke` now also resets “always” desktop permission to “ask”
    synchronously and persists it; UI confirms before revoking automatic
    approval. Existing session/persistent grants are still cleared.
  - Runtime/status labels updated from legacy “driver” wording in UI.

Verification (this pass):

- Android `gradlew.bat :app:testDebugUnitTest -PxgrassNoNative=true`:
  **491 tests passed, 0 failed** (adds OCR redaction/merge/mapping/timeout/
  cancel/window-change/sensitive-page/share-frame tests, task progress tests,
  and preview sizing/session/pause/revoke/outlet/background-route tests).
- Android full native packaging with actual JNI (cargo-ndk 3.5.4, NDK
  `28.2.13676358`, arm64-v8a + x86_64): `gradlew.bat :app:assembleDebug` and
  `gradlew.bat :app:assembleRelease` both **succeeded** (release used the
  debug-keystore fallback because no release keystore env was configured;
  no production signature was produced).
- Rust targeted Android crate tests: `cargo test -p xgrass-android --lib`:
  **5 passed** (added bridge fixture initializer fields for route/OCR).
  `cargo check -p xgrass-android --lib --target aarch64-linux-android` with
  NDK clang: **passed**.
- Rust `cargo test -p xgrass-core --lib cua`: **29 passed**;
  `cargo test -p xgrass-core --lib mobile_control`: **6 passed**;
  `cargo test -p xgrass-harness --lib cua_mcp`: **6 passed**.
  `cargo check -p xgrass-core -p xgrass-harness -p xgrass-host --lib --tests`:
  **passed** (warnings only).
- Rust targeted settings/revoke tests:
  `settings::tests::auto_approve_policies_and_always_allow_lists_merge_and_round_trip`
  passed; `chat::tests::settings_view_includes_browser_persist_login_and_profile_busy`
  and `chat::tests::settings_view_returns_policies_and_allow_lists` passed.
- Node `node --test scripts/prepare-cua.test.mjs scripts/prepare-sidecar.test.mjs`:
  **14 passed**.
- UI `pnpm install --frozen-lockfile --ignore-scripts` (node_modules was
  absent in the checkout), then `pnpm --dir ui test`: **644 passed**;
  `pnpm --dir ui build`: **succeeded** (re-run after the U2 ApprovalCard
  extraction: same 644 pass and build success).

Still unverified / failure notes:

- `scripts/macos-dev-runner.test.mjs` cannot fully pass on this Windows host:
  shell-runner tests require `sh` (ENOENT, `bash.exe` is WSL stub) and the
  symlink runner test fails on Windows; the changed assertion test
  “package script delegates through the wrapper and prepares the new CUA
  runtime” passes. The test suite's macOS signing paths remain unverified.
- `node_modules` was installed for verification (ignored by git); no lockfiles
  were changed.

## D6 Windows animator follow-up (this pass)

Implemented:

- Added `@deepseek-ai/dsh-cua-animations@0.4.1-alpha.2` (MIT, pinned with
  integrity in `vendor/deepseek-cua/package-lock.json`) to the runtime.
- `adapter/launch.mjs` now always writes the xgrass profile overlay with the
  `cua-animations` plugin row (`timeoutMs: 10000`) in addition to provider
  screenshot caps/system-input policy. The independent `cua-mcp` profile did
  not mount this plugin before.
- `adapter/patch-runtime.mjs` seeds the animator plugin's reduced-motion and
  locale from `XGRASS_CUA_BLOCK_ANIMATIONS` / `XGRASS_CUA_LOCALE`.
- `cua_mcp.rs` passes those sanitized env vars from per-task connection
  settings and `XGRASS_CUA_PREFS_FILE`; `CuaShared` tracks effective
  `cuaShowAnimations` and locale from settings. Desktop task connections pass
  the current values; probe/preload disables animations.
- Live host preference updates: each isolated task home has an atomically
  rewritten `xgrass-cua-prefs.json`; active task connections register their
  file, `apply_settings` updates all registered files, and the patched
  animation plugin polls it every 500 ms and sends `configure` / refreshed
  paused hints to the running animator.
- Approval waits are forwarded to the animator: pending desktop consent sets
  `paused: true` in that task's prefs file (and denial/timeout/interrupt clears
  it); the patched plugin sends paused/restored `hint` instructions for owners
  it has seen, and replays paused hints when a new owner appears while wait is
  active.
- `scripts/prepare-cua.mjs` builds the native animator from the vendored/npm
  source into the staged runtime (`buildAnimator`): Windows uses the .NET SDK
  on `PATH` or `DOTNET=<dotnet.exe>`, macOS uses the Swift toolchain. Missing
  toolchain fails with a clear prerequisite error. The manifest/component
  checks include `cua-animator`.
- Added `scripts/cua-animator-smoke.mjs` and wired it into
  `prepare-cua.mjs --verify`: starts the native animator, exercises
  `configure`/`settle`/`clear` replies with localized hint copy, then verifies
  EOF shutdown. It does not draw on nonexistent window handles.
- `CuaStatus` notes now report preview unavailable and missing animator
  independently from overall desktop-control readiness.

Verification:

- Built animator with isolated .NET SDK `10.0.405` (not committed; downloaded
  to temp) and `node scripts/prepare-cua.mjs --force --verify`: prepared
  `cua-runtime` (win32-x64, 123 packages), three-tool smoke passed (reference
  18,322 chars), animator smoke passed. NuGet emitted upstream
  `System.Text.Json 11.0.0` vulnerability warnings (NU1903, pinned upstream
  dependency); no package-upgrade was applied.
- `node --test scripts/prepare-cua.test.mjs`: 7/7 passed; live runtime test
  asserts patched animation env hooks and manifest animator hash.
- `cargo test -p xgrass-core --lib cua`: 31 passed (includes animation/locale
  prefs and consent-wait pause tests); `cargo test -p xgrass-harness --lib
  cua_mcp`: 6 passed; `cargo check -p xgrass-core --tests` passed.

Still not done / not verified:

- D5 Windows preview follow-up is recorded below; macOS/Linux native preview
  helpers remain unimplemented.
- D6 was not visually verified on an interactive desktop (border/pointer
  drawing, pause/static mode, preview pointer synchronization) and macOS
  Swift build/signing remains unverified. Preview overlay pointer
  synchronization is absent with D5.
- Live preference polling and pause-state rewriting were verified by unit
  tests and runtime smoke; the 500 ms plugin poll and resulting animator
  reconfigure/hint were not visually verified on an interactive desktop.
- U1 full macOS permission-specific UI flows were not completed; existing
  status notes/check/revoke settings work.
- U2 follow-up completed: `ApprovalCard.tsx` is now one shared component used
  by both the chat composer and `TaskPreview` (which receives the single live
  approval, so opening task detail no longer hides a pending card). Remembered
  application approval is an explicit checkbox that changes the allow button
  to “始终允许此应用”; non-rememberable requests show one-time copy. Focus
  returns to the opener when the card unmounts without an answer, and
  `App.tsx` still settles by idempotent request id. Per-tab pending-entry
  placement across unrelated tasks was not introduced because the current
  approval payload carries no task id.
- Real V1–V4 device/installer/UI acceptance remains unverified.

## D5 Windows live-preview follow-up (this pass)

Implemented (Windows x64; macOS/Linux native preview still unavailable):

- **Runtime target events**: the patched animation plugin appends target
  window metadata (`windowId`, `appName`) on `cua/operation-submit` (and after
  `activate`/`show` resolves a window) to the task's isolated
  `xgrass-cua-preview.jsonl`; `XGRASS_CUA_PREVIEW_FILE` is passed through the
  sanitized runtime env. Only authorized operation targets are recorded;
  scripts cannot ask the webview to capture arbitrary windows.
- **Private harness → Tauri pipe**: `cua_preview_bridge.rs` sends target/clear
  metadata over the named pipe (Windows) or unix socket supplied by
  `XGRASS_CUA_PREVIEW_PIPE`; `sidecar.rs` injects the path into the local
  sidecar. Without Tauri (headless/test runs) the bridge is a no-op. Each task
  watcher deduplicates targets; task cleanup sends a `clear` event. The
  `cuaShowPreview` setting gates target emission and turning it off clears
  active previews. Frames never travel over this pipe or JSON.
- **Native WGC helper**: new
  `vendor/deepseek-cua/native/xgrass-preview-helper/PreviewHelper.cpp` uses
  Windows Graphics Capture + D3D11 scaling + WIC JPEG encoding and writes
  length-prefixed binary frames to stdout (`[type][len][payload]`; frame
  payload = width/height + JPEG). It captures only one HWND, excludes the
  cursor, verifies the owning PID/window existence, caps at 15 fps, supports
  resize/visible/quit stdin commands, and exits when the window closes or
  stdin closes. `prepare-cua.mjs` builds it with MSVC/Windows SDK via
  `vcvars64.bat` and adds `cua-preview-helper` to the manifest/checks;
  `cua-preview-helper-smoke.mjs` verifies missing-handle refusal (and one
  JPEG frame when `XGRASS_PREVIEW_SMOKE_HWND` is supplied).
- **Tauri preview manager (`src-tauri/src/cua_preview.rs`)**:
  - listens on a per-process private named pipe, accepts sidecar reconnects,
    and clears all previews on disconnect/restart;
  - creates random short-lived preview IDs (webview never receives HWND/PID),
    keeps at most 3 previews (LRU evict), dismisses a window for the session
    when closed, tracks idle expiry (60 s), and marks errors while keeping the
    task running;
  - starts one WGC helper per preview, stores only the latest JPEG and a
    revision number, and exposes `cua-preview` custom-protocol responses for
    the main window only (no-store, JPEG);
  - Tauri commands: list/close/retry/set_visible/set_size; resize is debounced
    to 120 ms and long edge clamped to 240–720 px.
- **Desktop FloatLayer (`ui/src/components/CuaFloatLayer.tsx`)**:
  - floating read-only previews, drag move, proportional corner resize,
    keyboard arrows and +/- resize, focusable close/retry/smaller/larger
    buttons, hover/focus title chrome, reduced-motion CSS, and small-window
    title-only fallback;
  - consumes only Tauri preview metadata events/commands and fetches JPEG via
    the private protocol; preview gestures never reach the target app;
  - error state shows “预览不可用，任务仍在运行” with retry/close.
- `CuaStatus` notes report a missing preview helper instead of claiming
  preview is unavailable on Windows.

Verification:

- Built the helper from the vendored source with MSVC 14.44 + Windows SDK
  10.0.26100; `cua-preview-helper-smoke.mjs` passed missing-handle refusal and
  captured 1 JPEG frame (360×192) from a real Notepad window with
  `XGRASS_PREVIEW_SMOKE_HWND`; the temporary test window was closed.
- `node scripts/prepare-cua.mjs --force --verify`: rebuilt runtime with
  preview helper; three-tool, animator and preview-helper smoke tests passed.
- `node --test scripts/prepare-cua.test.mjs`: 7/7 passed.
- `cargo check -p xgrass-core --tests` passed; `cargo test -p xgrass-core
  --lib cua`: 31 passed.
- `cargo check -p xgrass-chat` (Tauri shell with staged sidecar) passed.
- `pnpm --dir ui test`: 644 passed; `pnpm --dir ui build` succeeded.

Still not done / not verified for D5/D6:

- Preview was not run inside a live Tauri window against a streaming target
  app; multi-window grouping, window move/resize border follow, cross-DPI
  pointer/capture alignment, idle/turn-end close timing (currently idle 60 s
  only; 10 s after turn end not wired), and preview pointer overlay are not
  visually verified.
- Previews are not yet keyed to the selected chat session in the webview;
  clear currently follows task cleanup, sidecar reset and setting off.
- macOS WGC-equivalent capture helper (ScreenCaptureKit) and Swift animator
  build/signing remain unimplemented/unverified; Linux stays unavailable.
- Android A4 optional background virtual screen is implemented: Shizuku and
  local wireless-debug channels, virtual display occupy, display-filtered
  accessibility, and `ROUTE_UNAVAILABLE` with no main-screen fallback.
  A5 background preview uses the occupied virtual display when the channel is
  ready; otherwise it still reports `route_unavailable` and never falls back
  to main.
- Desktop previews are filtered to the selected chat's task IDs in
  `CuaFloatLayer`; `cua_run_code` schedules a 10s turn-end preview close
  that is cancelled if another program starts. Linux `GET /api/meta`
  `capabilities.cua` is false for non-mobile desktop nodes.

Verification (A4/A5/Linux):

- Android `gradlew.bat :app:testDebugUnitTest -PxgrassNoNative=true`:
  **498 tests passed, 0 failed**.
- `cargo test -p xgrass-core --lib cua::tests`: 27 passed.
- `cargo test -p xgrass-host --lib state::tests::cua_capability_follows_platform`:
  passed.
- Real-device Android OCR/overlay/preview verification and V1–V4 acceptance
  remain unverified. Node on this host remains v24.14.0 below upstream's
  recommended range; production must use a compatible managed Node.
