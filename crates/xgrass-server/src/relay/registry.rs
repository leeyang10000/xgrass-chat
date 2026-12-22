//! In-memory single-instance relay registry: online control sessions, pending
//! one-time grants and live stream permits. MySQL is never used for live state.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::{
    ControlMessage, DataMessage, ErrorCode, RequestKind, DEFAULT_GRANT_TTL_MS,
};

use crate::relay::config::{RelayConfig, RelayRuntimePolicy};
use crate::relay::usage::UsageMeter;

#[derive(Debug, Clone)]
pub enum ControlWire {
    Message(ControlMessage),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close(u16, String),
}

#[derive(Debug, Clone)]
pub enum DataWire {
    Text(String),
    Binary(Vec<u8>),
    Pong(Vec<u8>),
    Close(u16, String),
}

#[derive(Debug)]
pub enum DataEvent {
    Text(DataMessage),
    Binary(Bytes),
    Closed,
}

/// Paired data WebSocket endpoints. Text JSON is framed as `DataEvent::Text`
/// (validated by `DataMessage::decode`) and binary chunks as `DataEvent::Binary`.
pub struct DataLink {
    pub tx: mpsc::Sender<DataWire>,
    pub rx: mpsc::Receiver<DataEvent>,
    pub cancel: CancellationToken,
}

impl DataLink {
    pub fn child_cancel(&self) -> CancellationToken {
        self.cancel.child_token()
    }

    pub async fn send_message(&self, message: &DataMessage) -> Result<(), ErrorCode> {
        let text = message.encode()?;
        self.tx
            .send(DataWire::Text(text))
            .await
            .map_err(|_| ErrorCode::Cancelled)
    }

    pub async fn send_text_raw(&self, text: String) -> Result<(), ErrorCode> {
        self.tx
            .send(DataWire::Text(text))
            .await
            .map_err(|_| ErrorCode::Cancelled)
    }

    pub async fn send_binary(&self, bytes: Vec<u8>) -> Result<(), ErrorCode> {
        self.tx
            .send(DataWire::Binary(bytes))
            .await
            .map_err(|_| ErrorCode::Cancelled)
    }

    pub async fn recv(&mut self) -> Option<DataEvent> {
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => None,
            event = self.rx.recv() => event,
        }
    }
}

pub struct GrantEntry {
    pub harness_id: String,
    pub session_id: String,
    pub generation: u64,
    pub request_id: String,
    pub kind: RequestKind,
    pub expires_at: Instant,
    pub link_tx: Option<oneshot::Sender<DataLink>>,
    pub reject_tx: Option<oneshot::Sender<ErrorCode>>,
}

pub(crate) struct PermitCounts {
    pub(crate) active: usize,
    pub(crate) long: usize,
    pub(crate) pending: usize,
}

pub(crate) fn default_session_limits() -> PermitCounts {
    PermitCounts {
        active: 0,
        long: 0,
        pending: 0,
    }
}

struct GlobalCounts {
    active: usize,
    pending: usize,
}

pub struct ControlSession {
    pub session_id: String,
    pub harness_id: String,
    pub label: String,
    pub public_origin: String,
    pub generation: u64,
    pub policy_epoch: u64,
    pub owner_account_id: Option<String>,
    pub tx: mpsc::Sender<ControlWire>,
    pub cancel: CancellationToken,
    pub last_activity_ms: AtomicU64,
    pub ready: std::sync::atomic::AtomicBool,
    pub(crate) limits: Mutex<PermitCounts>,
    pub active_requests: Mutex<HashMap<String, CancellationToken>>,
}

impl ControlSession {
    pub fn try_reserve_pending(
        self: &Arc<Self>,
        registry: &Arc<RelayRegistry>,
    ) -> Option<PendingPermit> {
        let mut global = registry.global_limits.lock().ok()?;
        if global.pending >= registry.config.max_pending_global {
            return None;
        }
        let mut local = self.limits.lock().ok()?;
        if local.pending >= registry.config.max_pending_per_node {
            return None;
        }
        global.pending += 1;
        local.pending += 1;
        Some(PendingPermit {
            registry: registry.clone(),
            session: self.clone(),
        })
    }

    pub fn try_reserve_active(
        self: &Arc<Self>,
        registry: &Arc<RelayRegistry>,
        request_id: &str,
        long_stream: bool,
        cancel: CancellationToken,
    ) -> Option<(ActivePermit, CancellationToken)> {
        let mut global = registry.global_limits.lock().ok()?;
        if global.active >= registry.config.max_active_global {
            return None;
        }
        let mut local = self.limits.lock().ok()?;
        let cfg = &registry.config;
        if local.active >= cfg.max_active_per_node {
            return None;
        }
        if long_stream
            && (local.long >= cfg.max_long_per_node
                || local.active
                    >= cfg
                        .max_active_per_node
                        .saturating_sub(cfg.reserved_short_slots))
        {
            return None;
        }
        global.active += 1;
        local.active += 1;
        if long_stream {
            local.long += 1;
        }
        let request_cancel = self.cancel.child_token();
        // Link request cancellation to the supplied access/session token.
        let linked = request_cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = cancel.cancelled() => linked.cancel(),
                _ = linked.cancelled() => {}
            }
        });
        if let Ok(mut active) = self.active_requests.lock() {
            active.insert(request_id.to_string(), request_cancel.clone());
        }
        Some((
            ActivePermit {
                registry: registry.clone(),
                session: self.clone(),
                request_id: request_id.to_string(),
                long_stream,
            },
            request_cancel,
        ))
    }

    pub fn touch(&self) {
        self.last_activity_ms
            .store(unix_millis(), Ordering::Relaxed);
    }

    pub fn last_activity(&self) -> Instant {
        let ms = self.last_activity_ms.load(Ordering::Relaxed);
        let now = unix_millis();
        let elapsed = now.saturating_sub(ms);
        Instant::now()
            .checked_sub(Duration::from_millis(elapsed))
            .unwrap_or_else(Instant::now)
    }
}

pub struct PendingPermit {
    registry: Arc<RelayRegistry>,
    session: Arc<ControlSession>,
}

impl Drop for PendingPermit {
    fn drop(&mut self) {
        if let Ok(mut global) = self.registry.global_limits.lock() {
            global.pending = global.pending.saturating_sub(1);
        }
        if let Ok(mut local) = self.session.limits.lock() {
            local.pending = local.pending.saturating_sub(1);
        }
    }
}

pub struct ActivePermit {
    registry: Arc<RelayRegistry>,
    session: Arc<ControlSession>,
    request_id: String,
    long_stream: bool,
}

impl Drop for ActivePermit {
    fn drop(&mut self) {
        if let Ok(mut global) = self.registry.global_limits.lock() {
            global.active = global.active.saturating_sub(1);
        }
        if let Ok(mut local) = self.session.limits.lock() {
            local.active = local.active.saturating_sub(1);
            if self.long_stream {
                local.long = local.long.saturating_sub(1);
            }
        }
        if let Ok(mut active) = self.session.active_requests.lock() {
            active.remove(&self.request_id);
        }
        self.registry.metrics.active_streams.store(
            self.registry
                .global_limits
                .lock()
                .map(|g| g.active)
                .unwrap_or(0),
            Ordering::Relaxed,
        );
    }
}

#[derive(Default)]
pub struct Metrics {
    pub total_control_connections: AtomicU64,
    pub rejected_control_connections: AtomicU64,
    pub total_data_connections: AtomicU64,
    pub rejected_data_connections: AtomicU64,
    pub open_requests: AtomicU64,
    pub open_timeouts: AtomicU64,
    pub cancelled_requests: AtomicU64,
    pub heartbeat_timeouts: AtomicU64,
    pub active_streams: AtomicUsize,
    pub pending_grants: AtomicUsize,
    pub reconnects: AtomicU64,
    pub grant_consumed: AtomicU64,
    pub grant_rejected: AtomicU64,
}

pub struct RelayRegistry {
    pub config: RelayConfig,
    policy: RwLock<RelayRuntimePolicy>,
    sessions: RwLock<HashMap<String, Arc<ControlSession>>>,
    by_session: RwLock<HashMap<String, Arc<ControlSession>>>,
    by_label: RwLock<HashMap<String, String>>,
    connecting: Mutex<HashMap<String, Instant>>,
    grants: Mutex<HashMap<String, GrantEntry>>,
    global_limits: Mutex<GlobalCounts>,
    next_generation: AtomicU64,
    pub metrics: Metrics,
    pub usage: Arc<UsageMeter>,
    pub access: Arc<crate::relay::access::AccessRegistry>,
}

impl RelayRegistry {
    pub fn new(config: RelayConfig, usage: Arc<UsageMeter>) -> Arc<Self> {
        let policy = RelayRuntimePolicy::from_config(&config);
        Arc::new(Self {
            config,
            policy: RwLock::new(policy),
            sessions: RwLock::new(HashMap::new()),
            by_session: RwLock::new(HashMap::new()),
            by_label: RwLock::new(HashMap::new()),
            connecting: Mutex::new(HashMap::new()),
            grants: Mutex::new(HashMap::new()),
            global_limits: Mutex::new(GlobalCounts {
                active: 0,
                pending: 0,
            }),
            next_generation: AtomicU64::new(1),
            metrics: Metrics::default(),
            usage,
            access: Arc::new(crate::relay::access::AccessRegistry::default()),
        })
    }

    pub fn next_generation(&self) -> u64 {
        self.next_generation.fetch_add(1, Ordering::SeqCst)
    }

    pub fn is_enabled(&self) -> bool {
        self.policy
            .read()
            .map(|policy| policy.enabled)
            .unwrap_or(false)
    }

    pub fn pilot_allows(&self, harness_id: &str) -> bool {
        self.policy
            .read()
            .map(|policy| policy.allows(harness_id))
            .unwrap_or(false)
    }

    pub fn runtime_policy(&self) -> RelayRuntimePolicy {
        self.policy
            .read()
            .map(|policy| policy.clone())
            .unwrap_or_else(|_| RelayRuntimePolicy::from_config(&self.config))
    }

    pub fn apply_runtime_policy(&self, policy: RelayRuntimePolicy) {
        if let Ok(mut slot) = self.policy.write() {
            *slot = policy;
        }
    }

    pub fn mark_connecting(&self, harness_id: &str) {
        if let Ok(mut map) = self.connecting.lock() {
            map.insert(harness_id.to_string(), Instant::now());
        }
    }

    pub fn clear_connecting(&self, harness_id: &str) {
        if let Ok(mut map) = self.connecting.lock() {
            map.remove(harness_id);
        }
    }

    pub fn current_session(&self, harness_id: &str) -> Option<Arc<ControlSession>> {
        self.sessions
            .read()
            .ok()
            .and_then(|map| map.get(harness_id).cloned())
    }

    pub fn session_by_id(&self, session_id: &str) -> Option<Arc<ControlSession>> {
        self.by_session
            .read()
            .ok()
            .and_then(|map| map.get(session_id).cloned())
    }

    pub fn harness_for_label(&self, label: &str) -> Option<String> {
        self.by_label
            .read()
            .ok()
            .and_then(|map| map.get(label).cloned())
    }

    pub fn is_connecting(&self, harness_id: &str) -> bool {
        self.connecting.lock().ok().is_some_and(|map| {
            map.get(harness_id)
                .is_some_and(|started| started.elapsed() < Duration::from_secs(15))
        })
    }

    pub fn active_harness_count_for_owner(
        &self,
        owner_account_id: &str,
        exclude_harness: &str,
    ) -> usize {
        self.sessions
            .read()
            .ok()
            .map(|map| {
                map.values()
                    .filter(|session| {
                        session.harness_id != exclude_harness
                            && session.owner_account_id.as_deref() == Some(owner_account_id)
                            && session.ready.load(Ordering::Relaxed)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    pub fn sessions_list(&self) -> Vec<Arc<ControlSession>> {
        self.sessions
            .read()
            .map(|map| map.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn active_count(&self) -> usize {
        self.sessions.read().map(|map| map.len()).unwrap_or(0)
    }

    /// Atomically install a fully handshaken session, replacing any previous
    /// generation for the same harness. Old tasks may only remove their own
    /// generation.
    pub fn install_session(
        &self,
        session: Arc<ControlSession>,
    ) -> Result<Option<Arc<ControlSession>>, ErrorCode> {
        let previous = {
            let mut sessions = self.sessions.write().map_err(|_| ErrorCode::Internal)?;
            let previous = sessions.insert(session.harness_id.clone(), session.clone());
            if let Ok(mut by_label) = self.by_label.write() {
                by_label.insert(session.label.clone(), session.harness_id.clone());
            }
            if let Ok(mut by_session) = self.by_session.write() {
                if let Some(old) = &previous {
                    by_session.remove(&old.session_id);
                }
                by_session.insert(session.session_id.clone(), session.clone());
            }
            previous
        };
        if let Some(old) = &previous {
            old.ready.store(false, Ordering::SeqCst);
            old.cancel.cancel();
            self.fail_grants_for_session(&old.session_id, ErrorCode::Offline);
        }
        Ok(previous)
    }

    /// Remove a session only if it is still the current generation.
    pub fn remove_session_if_current(&self, session: &Arc<ControlSession>) -> bool {
        let removed = {
            let Ok(mut sessions) = self.sessions.write() else {
                return false;
            };
            let is_current = sessions.get(&session.harness_id).is_some_and(|current| {
                current.session_id == session.session_id && current.generation == session.generation
            });
            if is_current {
                sessions.remove(&session.harness_id);
            }
            is_current
        };
        if let Ok(mut by_session) = self.by_session.write() {
            if by_session
                .get(&session.session_id)
                .is_some_and(|current| current.generation == session.generation)
            {
                by_session.remove(&session.session_id);
            }
        }
        if removed {
            if let Ok(mut by_label) = self.by_label.write() {
                if by_label
                    .get(&session.label)
                    .is_some_and(|harness_id| harness_id == &session.harness_id)
                {
                    by_label.remove(&session.label);
                }
            }
            session.ready.store(false, Ordering::SeqCst);
            session.cancel.cancel();
            self.fail_grants_for_session(&session.session_id, ErrorCode::Offline);
            if let Ok(mut active) = session.active_requests.lock() {
                for (_, token) in active.drain() {
                    token.cancel();
                }
            }
        }
        removed
    }

    pub fn cancel_harness(&self, harness_id: &str) {
        let session = self.current_session(harness_id);
        if let Some(session) = session {
            session.ready.store(false, Ordering::SeqCst);
            session.cancel.cancel();
            let _ = self.remove_session_if_current(&session);
            self.fail_grants_for_session(&session.session_id, ErrorCode::Revoked);
        }
    }

    /// Register a pending request grant. Returns `(grant, request_id)` or a
    /// busy/open-timeout error. The caller awaits the returned receivers.
    pub fn open_request(
        self: &Arc<Self>,
        session: &Arc<ControlSession>,
        kind: RequestKind,
        deadline_ms: u64,
        long_stream: bool,
        cancel: CancellationToken,
    ) -> Result<PendingOpen, ErrorCode> {
        let request_id = format!("req_{}", crate::store::random_id(""));
        let (active_permit, active_cancel) = session
            .try_reserve_active(self, &request_id, long_stream, cancel)
            .ok_or(ErrorCode::Busy)?;
        let permit = match session.try_reserve_pending(self) {
            Some(permit) => permit,
            None => return Err(ErrorCode::Busy),
        };
        let grant = format!(
            "gra_{}{}",
            crate::store::random_id(""),
            crate::store::random_id("")
        );
        let grant_digest = crate::store::token_digest(&grant);
        let (link_tx, link_rx) = oneshot::channel();
        let (reject_tx, reject_rx) = oneshot::channel();
        let entry = GrantEntry {
            harness_id: session.harness_id.clone(),
            session_id: session.session_id.clone(),
            generation: session.generation,
            request_id: request_id.clone(),
            kind,
            expires_at: Instant::now() + Duration::from_millis(deadline_ms.max(1000)),
            link_tx: Some(link_tx),
            reject_tx: Some(reject_tx),
        };
        {
            let mut grants = self.grants.lock().map_err(|_| ErrorCode::Internal)?;
            grants.insert(grant_digest.clone(), entry);
        }
        self.metrics.pending_grants.store(
            self.grants.lock().map(|g| g.len()).unwrap_or(0),
            Ordering::Relaxed,
        );
        self.metrics.open_requests.fetch_add(1, Ordering::Relaxed);
        let message = ControlMessage::Open {
            request_id: request_id.clone(),
            kind,
            grant: grant.clone(),
            deadline_ms: deadline_ms.max(1000),
        };
        if session.tx.try_send(ControlWire::Message(message)).is_err() {
            self.remove_grant(&grant_digest);
            return Err(ErrorCode::Busy);
        }
        Ok(PendingOpen {
            request_id,
            grant_digest,
            deadline_ms,
            link_rx,
            reject_rx,
            registry: Some(self.clone()),
            permit: Some(permit),
            active_permit: Some(active_permit),
            active_cancel,
            session: session.clone(),
        })
    }

    pub fn remove_grant(&self, grant_digest: &str) -> Option<GrantEntry> {
        let removed = self
            .grants
            .lock()
            .ok()
            .and_then(|mut map| map.remove(grant_digest));
        if removed.is_some() {
            self.metrics.pending_grants.store(
                self.grants.lock().map(|g| g.len()).unwrap_or(0),
                Ordering::Relaxed,
            );
        }
        removed
    }

    pub fn on_host_reject(&self, session_id: &str, request_id: &str, code: ErrorCode) {
        let grants = self.grants.lock();
        let Ok(mut grants) = grants else { return };
        let keys: Vec<String> = grants
            .iter()
            .filter(|(_, entry)| entry.session_id == session_id && entry.request_id == request_id)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(mut entry) = grants.remove(&key) {
                if let Some(tx) = entry.reject_tx.take() {
                    let _ = tx.send(code);
                }
            }
        }
    }

    pub fn cancel_pending_request(&self, harness_id: &str, request_id: &str) {
        let grants = self.grants.lock();
        let Ok(mut grants) = grants else { return };
        let keys: Vec<String> = grants
            .iter()
            .filter(|(_, entry)| entry.harness_id == harness_id && entry.request_id == request_id)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(mut entry) = grants.remove(&key) {
                if let Some(tx) = entry.reject_tx.take() {
                    let _ = tx.send(ErrorCode::Cancelled);
                }
            }
        }
        self.metrics
            .cancelled_requests
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn fail_grants_for_session(&self, session_id: &str, code: ErrorCode) {
        let grants = self.grants.lock();
        let Ok(mut grants) = grants else { return };
        let keys: Vec<String> = grants
            .iter()
            .filter(|(_, entry)| entry.session_id == session_id)
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(mut entry) = grants.remove(&key) {
                if let Some(tx) = entry.reject_tx.take() {
                    let _ = tx.send(code);
                }
            }
        }
        self.metrics.pending_grants.store(
            self.grants.lock().map(|g| g.len()).unwrap_or(0),
            Ordering::Relaxed,
        );
    }

    /// Consume a one-time grant for the data WSS handshake. Returns the
    /// pre-bound request identity; the caller pairs `link` with the pending
    /// request only after the WebSocket upgrade succeeds.
    pub fn consume_grant(&self, grant: &str) -> Result<GrantEntry, ErrorCode> {
        let digest = crate::store::token_digest(grant);
        let mut grants = self.grants.lock().map_err(|_| ErrorCode::Internal)?;
        let Some(entry) = grants.get(&digest) else {
            self.metrics.grant_rejected.fetch_add(1, Ordering::Relaxed);
            return Err(ErrorCode::Forbidden);
        };
        if entry.expires_at <= Instant::now() {
            grants.remove(&digest);
            self.metrics.grant_rejected.fetch_add(1, Ordering::Relaxed);
            return Err(ErrorCode::Forbidden);
        }
        let session = self.current_session(&entry.harness_id).filter(|session| {
            session.session_id == entry.session_id
                && session.generation == entry.generation
                && session.ready.load(Ordering::Relaxed)
        });
        if session.is_none() {
            grants.remove(&digest);
            self.metrics.grant_rejected.fetch_add(1, Ordering::Relaxed);
            return Err(ErrorCode::Revoked);
        }
        let entry = grants.remove(&digest).ok_or(ErrorCode::Forbidden)?;
        self.metrics.grant_consumed.fetch_add(1, Ordering::Relaxed);
        self.metrics
            .pending_grants
            .store(grants.len(), Ordering::Relaxed);
        Ok(entry)
    }

    /// Complete pairing: deliver the established data link to the pending
    /// request. Returns false if the request was already cancelled/timed out.
    pub fn pair_grant(mut entry: GrantEntry, link: DataLink) -> bool {
        entry.link_tx.take().is_some_and(|tx| tx.send(link).is_ok())
    }

    pub fn sweep_expired_grants(&self) {
        let now = Instant::now();
        let mut grants = match self.grants.lock() {
            Ok(grants) => grants,
            Err(_) => return,
        };
        let expired: Vec<String> = grants
            .iter()
            .filter(|(_, entry)| entry.expires_at <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired {
            if let Some(mut entry) = grants.remove(&key) {
                if let Some(tx) = entry.reject_tx.take() {
                    let _ = tx.send(ErrorCode::OpenTimeout);
                }
            }
        }
        self.metrics
            .pending_grants
            .store(grants.len(), Ordering::Relaxed);
    }

    pub fn snapshot_metrics(&self) -> serde_json::Value {
        let active = self.global_limits.lock().map(|g| g.active).unwrap_or(0);
        let pending = self.global_limits.lock().map(|g| g.pending).unwrap_or(0);
        serde_json::json!({
            "online_harnesses": self.active_count(),
            "active_streams": active,
            "pending_streams": pending,
            "control_connections_total": self.metrics.total_control_connections.load(Ordering::Relaxed),
            "control_rejected_total": self.metrics.rejected_control_connections.load(Ordering::Relaxed),
            "data_connections_total": self.metrics.total_data_connections.load(Ordering::Relaxed),
            "data_rejected_total": self.metrics.rejected_data_connections.load(Ordering::Relaxed),
            "open_requests_total": self.metrics.open_requests.load(Ordering::Relaxed),
            "open_timeouts_total": self.metrics.open_timeouts.load(Ordering::Relaxed),
            "cancelled_requests_total": self.metrics.cancelled_requests.load(Ordering::Relaxed),
            "heartbeat_timeouts_total": self.metrics.heartbeat_timeouts.load(Ordering::Relaxed),
            "grant_consumed_total": self.metrics.grant_consumed.load(Ordering::Relaxed),
            "grant_rejected_total": self.metrics.grant_rejected.load(Ordering::Relaxed),
            "reconnects_total": self.metrics.reconnects.load(Ordering::Relaxed),
        })
    }
}

pub struct ActiveStream {
    _permit: ActivePermit,
    pub cancel: CancellationToken,
}

/// One pending request open; releases its pending permit when dropped.
pub struct PendingOpen {
    pub request_id: String,
    pub grant_digest: String,
    pub deadline_ms: u64,
    pub link_rx: oneshot::Receiver<DataLink>,
    pub reject_rx: oneshot::Receiver<ErrorCode>,
    registry: Option<Arc<RelayRegistry>>,
    permit: Option<PendingPermit>,
    active_permit: Option<ActivePermit>,
    active_cancel: CancellationToken,
    session: Arc<ControlSession>,
}

impl PendingOpen {
    pub fn session(&self) -> &Arc<ControlSession> {
        &self.session
    }

    /// Wait for Host pairing; resolve with a linked data channel or error.
    pub async fn wait(mut self) -> Result<(DataLink, ActiveStream), ErrorCode> {
        let timeout = Duration::from_millis(self.deadline_ms.max(1000));
        let result = tokio::time::timeout(timeout, async {
            tokio::select! {
                biased;
                rejected = &mut self.reject_rx => {
                    Err(rejected.unwrap_or(ErrorCode::Offline))
                }
                link = &mut self.link_rx => {
                    link.map_err(|_| ErrorCode::Offline)
                }
            }
        })
        .await;
        match result {
            Ok(Ok(link)) => {
                // Pairing completed: the pending slot is released now; the
                // active stream permit travels with the response stream.
                self.permit.take();
                let active = ActiveStream {
                    _permit: self.active_permit.take().ok_or(ErrorCode::Internal)?,
                    cancel: self.active_cancel.clone(),
                };
                Ok((link, active))
            }
            Ok(Err(code)) => {
                if let Some(registry) = &self.registry {
                    registry.remove_grant(&self.grant_digest);
                }
                Err(code)
            }
            Err(_) => {
                if let Some(registry) = &self.registry {
                    registry.remove_grant(&self.grant_digest);
                    registry
                        .metrics
                        .open_timeouts
                        .fetch_add(1, Ordering::Relaxed);
                    let _ =
                        self.session
                            .tx
                            .try_send(ControlWire::Message(ControlMessage::Cancel {
                                request_id: self.request_id.clone(),
                            }));
                }
                Err(ErrorCode::OpenTimeout)
            }
        }
    }
}

impl Drop for PendingOpen {
    fn drop(&mut self) {
        if self.permit.is_some() {
            if let Some(registry) = &self.registry {
                registry.remove_grant(&self.grant_digest);
            }
        }
    }
}

pub struct PendingGuard {
    _permit: Option<PendingPermit>,
}

impl PendingOpen {
    pub fn default_deadline() -> u64 {
        DEFAULT_GRANT_TTL_MS
    }
}

pub fn unix_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Small helper used by tests: collect session ids for a harness.
pub fn session_ids(sessions: &HashMap<String, Arc<ControlSession>>) -> HashSet<String> {
    sessions.values().map(|s| s.session_id.clone()).collect()
}
