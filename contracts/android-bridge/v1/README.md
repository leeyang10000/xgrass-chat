# Android internal node bridge · v1

Internal contract between `libxgrass_android.so` (Rust host) and
`com.xgrass.chat.node` (Kotlin). This is **not** the public HTTP protocol
(`contracts/v1`). It never crosses the network and identifiers (`hostEpoch`,
`grantEpoch`, `taskId`, `requestId`) are filled by trusted runtimes, never by
the model.

- `request`: version, hostEpoch, grantEpoch, taskId, requestId, op, args, timeoutMs.
- `result`: version, requestId, ok, code?, message?, data?.
- Screenshot bytes travel through a separate binary JNI callback argument.

Shared redacted fixtures (decoded by both Rust and Kotlin tests):

| Fixture | Meaning |
|---|---|
| `success.json` | allowed `get_window_state` returns a capped tree |
| `expired.json` | grant expired before an action |
| `window_changed.json` | window/snapshot changed during an action |
| `task_cancelled.json` | task cancellation settled a delayed request |
