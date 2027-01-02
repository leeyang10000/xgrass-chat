# Live gateway contract · v1

Independent of `/api/chat` and the existing relay whitelist. The gateway
decrypts media; it is **not** end-to-end encrypted toward the operator of the
gateway.

## HTTP

| Method | Path | Auth | Purpose |
|---|---|---|---|
| `GET` | `/health` | none | Empty 204. No version, build, or session data. |
| `POST` | `/v1/live/sessions` | admin Bearer | Create a short-lived, single-use session ticket. Body: `{ "model", "liveEpoch" }`. Response: `{ "id", "ticket", "protocol_version": 1, "expires_in_s" }`. Tickets are not placed in URLs. |
| `GET` | `/v1/live/sessions/{id}/signal` | session ticket Bearer | Authenticated WebSocket. Messages: `offer`, `answer`, `ice`, `cancel`, `closed`. |
| `DELETE` | `/v1/live/sessions/{id}` | admin Bearer | Idempotent revoke. Closes signaling and forbids later tool execution from that session. |

Upstream model endpoints are administrator-provisioned on the gateway. The
phone selects a published configuration id (`model`) and never supplies an
arbitrary proxy URL.

## Media

Phone uplink: video track (initial 720p, 5–10 fps, VP8 preferred) plus Opus
microphone. Downlink: synthesized speech. The reliable data channel carries
restricted tool proposals, results, cancel, status, and frame association
(`frameSeq` / `windowVersion`). The gateway keeps only the latest admitted
frame. Stale, reordered, or post-revoke frames must not execute tools.

Linux GStreamer `webrtcbin` is an optional crate feature. Default desktop,
Windows CI, and Android builds do not link Linux media libraries.

## TURN / TLS

Deploy HTTPS/WSS, a controlled STUN server, short-lived TURN credentials, a
bounded UDP port range, concurrent session and bandwidth limits, and idle
timeouts. Health checks must remain empty.
