# Android internal node bridge · v1

Internal contract between `libxgrass_android.so` (Rust host) and
`com.xgrass.chat.node` (Kotlin). This is **not** the public HTTP protocol
(`contracts/v1`). It never crosses the network and identifiers (`hostEpoch`,
`grantEpoch`, `taskId`, `requestId`) are filled by trusted runtimes, never by
the model.

- `request`: version, hostEpoch, grantEpoch, taskId, requestId, op, args, timeoutMs,
  plus trusted `route` (`main` | `background`) and `surfaceEpoch` outside
  model-controlled `args`. Old requests omitting both fields are accepted only
  for a main-screen grant and default to `main` / `0`.
- `result`: version, requestId, ok, code?, message?, data?.
- Projection adds `scope` (`selected` allowlist or `system` for every eligible package; `packages` is `["*"]` for system grants), `route`, `surfaceEpoch`, `allowLocalOcr`, `backend`
  (`accessibility` | `shizuku` | `wireless_adb`), `backendEpoch`, `ready`,
  `owner` (`worker` | `live`) and `capabilities`
  (`observe/launchApp/click/typeText/scroll/swipe/back/windowFrame/localOcr`).
  These dimensions are independent: backend says who executes, route says
  which screen, owner says who holds the task lease. Local preview preference
  stays Kotlin-only and is never projected.
- Compatibility: old projections/requests omitting `backend`, `owner` and
  `backendEpoch` are parsed only as legacy accessibility + worker + main
  semantics (`effective_ready` falls back to real `accessibilityBound` for old
  projections; missing capabilities use legacy accessibility defaults). They
  can never reach a privileged backend or a Live owner. New grants require
  requests to include all three matching binding fields; partial/mismatched
  values return `BACKEND_MISMATCH` / `OWNER_MISMATCH`, except legacy
  accessibility worker requests that omit all three. Readiness loss for the
  selected backend returns `BACKEND_UNAVAILABLE`; other backends/accessibility
  bind/unbind events never disturb the active grant.
- Snapshots/element tokens bind `hostEpoch/grantEpoch/taskId/route/surfaceEpoch/windowId`.
  Background grants reject missing/mismatched route/surface without main-screen fallback.
  A background grant also requires a ready Shizuku or local wireless-debug
  channel plus an occupied virtual display; otherwise Kotlin returns
  `ROUTE_UNAVAILABLE` / `API_UNSUPPORTED` and never uses the main display.
- Cancellation travels out-of-band from Rust JNI to Kotlin `onControlCancel`
  keyed by `requestId` and settles exactly once.
- Screenshot bytes travel through a separate binary JNI callback argument.
- `get_window_state` result elements now carry `source` (`accessibility` or
  `ocr`). OCR entries are read-only text with mapped bounds, redacted common
  phone/email/card/OTP identifiers, and **no `elementToken` or actions**.
  `data.ocr` reports `{ used, source?, count?, reason? }`. Local OCR requires
  `allowLocalOcr`, API 34+, no password field, an accessibility tree without
  text, and one capture shared with an explicitly allowed screenshot request.
  OTP/payment pages pause the grant and return `SENSITIVE_UI`.

Shared redacted fixtures (decoded by both Rust and Kotlin tests):

| Fixture | Meaning |
|---|---|
| `success.json` | allowed `get_window_state` returns a capped tree |
| `expired.json` | grant expired before an action |
| `window_changed.json` | window/snapshot changed during an action |
| `task_cancelled.json` | task cancellation settled a delayed request |
| `live_projection.json` | shizuku + Live owner projection with capabilities |
| `live_write.json` | explicit backend/owner/epoch Live write request |
| `backend_unavailable.json` | selected backend unavailable refusal |
