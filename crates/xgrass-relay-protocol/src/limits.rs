//! Shared resource budgets and timing defaults for the relay.

/// Maximum control message size (UTF-8 JSON bytes).
pub const CONTROL_MAX_BYTES: usize = 16 * 1024;
/// Maximum data head JSON (request/response/ws_open) bytes.
pub const HEAD_MAX_BYTES: usize = 32 * 1024;
/// Maximum raw request target (path + query) bytes.
pub const URI_MAX_BYTES: usize = 8 * 1024;
/// Maximum outbound HTTP body chunk bytes.
pub const HTTP_CHUNK_MAX: usize = 64 * 1024;
/// Maximum queued chunks per direction before applying backpressure.
pub const MAX_QUEUED_CHUNKS: usize = 4;
/// Maximum single Apps WebSocket message payload bytes.
pub const WS_MESSAGE_MAX: usize = 1024 * 1024;
/// Maximum concurrently active data streams per node.
pub const DEFAULT_MAX_ACTIVE_PER_NODE: usize = 32;
/// Of the per-node budget, at most this many may be long-lived SSE/WS streams.
pub const DEFAULT_MAX_LONG_STREAMS_PER_NODE: usize = 16;
/// Short operations always retain at least this many per-node slots.
pub const DEFAULT_RESERVED_SHORT_SLOTS: usize = 4;
/// Maximum pending (open sent, data not yet paired) per node.
pub const DEFAULT_MAX_PENDING_PER_NODE: usize = 16;
/// Maximum active data streams across all nodes.
pub const DEFAULT_MAX_ACTIVE_GLOBAL: usize = 256;
/// Maximum pending opens across all nodes.
pub const DEFAULT_MAX_PENDING_GLOBAL: usize = 128;
/// Open -> data connection pairing budget.
pub const DEFAULT_OPEN_TIMEOUT_MS: u64 = 10_000;
/// Deadline sent to Host for a grant / pairing window.
pub const DEFAULT_GRANT_TTL_MS: u64 = 10_000;
/// First response head budget for ordinary requests.
pub const DEFAULT_FIRST_RESPONSE_MS: u64 = 30_000;
/// Control heartbeat interval.
pub const DEFAULT_HEARTBEAT_MS: u64 = 15_000;
/// Control heartbeat timeout (three missed heartbeats).
pub const DEFAULT_HEARTBEAT_TIMEOUT_MS: u64 = 45_000;
/// Database policy revalidation interval.
pub const POLICY_REVALIDATE_INTERVAL_SECS: u64 = 5;
/// Request body upload idle timeout per chunk (non-SSE requests).
pub const BODY_IDLE_TIMEOUT_MS: u64 = 30_000;
/// SSE / stream write stall timeout.
pub const STREAM_WRITE_TIMEOUT_MS: u64 = 30_000;
/// Maximum business body size accepted by relay uploads (matches Host routes).
pub const MAX_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;
