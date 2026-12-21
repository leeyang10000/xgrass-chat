//! Business payload traffic accounting: in-memory bounded increments flushed
//! at most every 10 seconds (or on graceful shutdown) in idempotent batches.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;

use crate::store::{now_utc, ServerStore};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct UsageKey {
    day: String,
    visitor_id: String,
    harness_id: String,
    client_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageDelta {
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub requests: u64,
}

impl UsageDelta {
    fn add(&mut self, other: &UsageDelta) {
        self.upload_bytes = self.upload_bytes.saturating_add(other.upload_bytes);
        self.download_bytes = self.download_bytes.saturating_add(other.download_bytes);
        self.requests = self.requests.saturating_add(other.requests);
    }

    fn is_zero(&self) -> bool {
        self.upload_bytes == 0 && self.download_bytes == 0 && self.requests == 0
    }
}

pub type UsageBatch = Vec<(String, String, String, String, UsageDelta)>;

const MAX_PENDING_BUCKETS: usize = 4096;
const MAX_LOST_BATCHES: usize = 64;

struct Inner {
    pending: BTreeMap<UsageKey, UsageDelta>,
    in_flight: Option<(String, UsageBatch)>,
    failed_batches: Vec<(String, UsageBatch)>,
    dropped_increments: u64,
    lost_batches: u64,
    last_flush_at: Option<String>,
    last_error: Option<String>,
}

pub struct UsageMeter {
    inner: Mutex<Inner>,
    flush_notify: Notify,
}

impl Default for UsageMeter {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner {
                pending: BTreeMap::new(),
                in_flight: None,
                failed_batches: Vec::new(),
                dropped_increments: 0,
                lost_batches: 0,
                last_flush_at: None,
                last_error: None,
            }),
            flush_notify: Notify::new(),
        }
    }
}

impl UsageMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn utc_day() -> String {
        chrono::Utc::now().format("%Y-%m-%d").to_string()
    }

    /// Record delivered business payload bytes; never persists request bodies,
    /// URLs or content, only low-cardinality dimension keys and counters.
    pub async fn record(
        &self,
        visitor_id: &str,
        harness_id: &str,
        client_id: Option<&str>,
        upload_bytes: u64,
        download_bytes: u64,
        requests: u64,
    ) {
        if upload_bytes == 0 && download_bytes == 0 && requests == 0 {
            return;
        }
        let key = UsageKey {
            day: Self::utc_day(),
            visitor_id: visitor_id.to_string(),
            harness_id: harness_id.to_string(),
            client_id: client_id.unwrap_or("unknown").to_string(),
        };
        let mut guard = self.inner.lock().await;
        if guard.pending.len() >= MAX_PENDING_BUCKETS && !guard.pending.contains_key(&key) {
            // Keep memory bounded; account the gap instead of growing forever.
            guard.dropped_increments = guard.dropped_increments.saturating_add(1);
            return;
        }
        let entry = guard.pending.entry(key).or_default();
        entry.upload_bytes = entry.upload_bytes.saturating_add(upload_bytes);
        entry.download_bytes = entry.download_bytes.saturating_add(download_bytes);
        entry.requests = entry.requests.saturating_add(requests);
        if guard.pending.len() >= 512 {
            self.flush_notify.notify_one();
        }
    }

    pub async fn pending_len(&self) -> usize {
        self.inner.lock().await.pending.len()
    }

    /// Flush pending increments. Returns true when all pending batches
    /// (including previously failed ones) are drained.
    pub async fn flush(&self, store: &ServerStore) -> Result<(), String> {
        loop {
            let (batch_id, batch) = {
                let mut guard = self.inner.lock().await;
                if let Some((id, tuples)) = guard.failed_batches.first().cloned() {
                    guard.failed_batches.remove(0);
                    (id, tuples)
                } else if let Some((id, batch)) = guard.in_flight.take() {
                    // Retry a previously interrupted batch.
                    guard.failed_batches.insert(0, (id.clone(), batch.clone()));
                    (id, batch)
                } else {
                    if guard.pending.is_empty() {
                        return Ok(());
                    }
                    let batch_id = format!("ub_{}", crate::store::random_id("")[..24].to_string());
                    let pending = std::mem::take(&mut guard.pending);
                    let tuples: UsageBatch = pending
                        .into_iter()
                        .filter(|(_, delta)| !delta.is_zero())
                        .map(|(key, delta)| {
                            (
                                key.day,
                                key.visitor_id,
                                key.harness_id,
                                key.client_id,
                                delta,
                            )
                        })
                        .collect();
                    if tuples.is_empty() {
                        return Ok(());
                    }
                    guard.in_flight = Some((batch_id.clone(), tuples.clone()));
                    (batch_id, tuples)
                }
            };
            match store
                .apply_usage_batch(&batch_id, &batch, &now_utc(), self.retention_days())
                .await
            {
                Ok(()) => {
                    let mut guard = self.inner.lock().await;
                    guard.in_flight = None;
                    guard.last_flush_at = Some(now_utc());
                    guard.last_error = None;
                }
                Err(error) => {
                    let mut guard = self.inner.lock().await;
                    guard.in_flight = None;
                    if guard.failed_batches.len() < MAX_LOST_BATCHES {
                        guard.failed_batches.push((batch_id, batch));
                    } else {
                        guard.lost_batches = guard.lost_batches.saturating_add(1);
                    }
                    guard.last_error = Some(error.clone());
                    return Err(error);
                }
            }
        }
    }

    fn retention_days(&self) -> i64 {
        std::env::var("XGRASS_RELAY_USAGE_RETENTION_DAYS")
            .ok()
            .and_then(|value| value.trim().parse::<i64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(400)
    }

    pub async fn health_snapshot(&self) -> serde_json::Value {
        let guard = self.inner.lock().await;
        serde_json::json!({
            "pending_buckets": guard.pending.len(),
            "failed_batches": guard.failed_batches.len(),
            "dropped_increments": guard.dropped_increments,
            "lost_batches": guard.lost_batches,
            "last_flush_at": guard.last_flush_at,
            "last_error": guard.last_error,
        })
    }
}

/// Spawn the periodic flush task and a final graceful shutdown flush.
pub fn spawn_flush_loop(
    meter: Arc<UsageMeter>,
    store: Arc<ServerStore>,
    flush_interval: Duration,
    shutdown: CancellationToken,
) {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = tokio::time::sleep(flush_interval) => {}
                _ = meter.flush_notify.notified() => {}
                _ = shutdown.cancelled() => {
                    let _ = meter.flush(&store).await;
                    break;
                }
            }
            if let Err(error) = meter.flush(&store).await {
                tracing::warn!("relay usage flush deferred: {error}");
            }
        }
    });
}
