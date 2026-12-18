//! Bounded, per-run app activity stream shared by the worker tool wrapper and
//! the gateway SSE endpoint. Every event carries only public metadata plus an
//! explicitly allow-listed `detail` (for example the built-in Terminal's
//! verified worker session id and line range). Tokens, command text, output
//! and arbitrary tool arguments never enter this store.

use std::collections::{BTreeMap, VecDeque};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::catalog::ManagerInner;
use crate::error::{codes, AppError};
use crate::types::{AppActivityEvent, AppKey};

pub const SNAPSHOT_LIMIT: usize = 64;
pub const LOG_LIMIT: usize = 128;
const BROADCAST_CAPACITY: usize = 256;

#[derive(Debug, Clone)]
struct ActivityEntry {
    seq: u64,
    event: AppActivityEvent,
}

struct ActivityData {
    next_seq: u64,
    log: VecDeque<ActivityEntry>,
    active: BTreeMap<String, ActivityEntry>,
    completed: VecDeque<ActivityEntry>,
}

impl ActivityData {
    fn new() -> Self {
        Self {
            next_seq: 0,
            log: VecDeque::new(),
            active: BTreeMap::new(),
            completed: VecDeque::new(),
        }
    }

    fn push_log(&mut self, entry: ActivityEntry) {
        self.log.push_back(entry);
        while self.log.len() > LOG_LIMIT {
            self.log.pop_front();
        }
    }

    fn snapshot_entries(&self) -> Vec<ActivityEntry> {
        let mut entries: Vec<ActivityEntry> = Vec::new();
        // Active calls first (newest kept if there are unusually many), then
        // the newest completed records until the 64-record cap is reached.
        let active: Vec<ActivityEntry> = self.active.values().cloned().collect();
        let skip = active.len().saturating_sub(SNAPSHOT_LIMIT);
        entries.extend(active.into_iter().skip(skip));
        for completed in self.completed.iter().rev() {
            if entries.len() >= SNAPSHOT_LIMIT {
                break;
            }
            entries.push(completed.clone());
        }
        entries.sort_by_key(|entry| entry.seq);
        entries
    }
}

#[derive(Debug, Clone)]
enum ActivityBroadcast {
    Event(ActivityEntry),
    Closed,
}

pub(crate) struct ActivityStream {
    pub generation: u64,
    data: Mutex<ActivityData>,
    tx: broadcast::Sender<ActivityBroadcast>,
}

impl ActivityStream {
    fn new(generation: u64) -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            generation,
            data: Mutex::new(ActivityData::new()),
            tx,
        }
    }
}

/// Token returned when a wrapped worker tool call starts. Finishing checks the
/// generation so a call from a stopped app can never leak into a new run.
#[derive(Debug, Clone)]
pub struct AppActivityCall {
    pub key: AppKey,
    pub generation: u64,
    pub call_id: String,
    pub seq: u64,
}

impl ManagerInner {
    pub(crate) fn activity_stream(&self, key: &AppKey) -> Option<Arc<ActivityStream>> {
        self.activity
            .lock()
            .expect("activity lock")
            .get(key)
            .cloned()
    }
}

pub(crate) fn begin_run(inner: &Arc<ManagerInner>, key: &AppKey) {
    let generation = inner
        .activity_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    let stream = Arc::new(ActivityStream::new(generation));
    if let Some(old) = inner
        .activity
        .lock()
        .expect("activity lock")
        .insert(key.clone(), stream)
    {
        let _ = old.tx.send(ActivityBroadcast::Closed);
    }
}

pub(crate) fn end_run(inner: &Arc<ManagerInner>, key: &AppKey) {
    if let Some(stream) = inner.activity.lock().expect("activity lock").remove(key) {
        let _ = stream.tx.send(ActivityBroadcast::Closed);
    }
}

pub(crate) fn clear_all(inner: &Arc<ManagerInner>) {
    let streams: Vec<Arc<ActivityStream>> = inner
        .activity
        .lock()
        .expect("activity lock")
        .drain()
        .map(|(_, stream)| stream)
        .collect();
    for stream in streams {
        let _ = stream.tx.send(ActivityBroadcast::Closed);
    }
}

/// Start one observed worker tool call. Returns `None` when the app is not in
/// a recorded running generation (for example it was stopped mid-turn).
pub(crate) fn start_call(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    call_id: &str,
    server: &str,
    tool: &str,
    ts: i64,
    detail: Option<Value>,
) -> Option<AppActivityCall> {
    let stream = inner.activity_stream(key)?;
    let mut data = stream.data.lock().expect("activity data lock");
    if data.active.contains_key(call_id) {
        return None;
    }
    data.next_seq += 1;
    let seq = data.next_seq;
    let event = AppActivityEvent {
        call_id: call_id.to_string(),
        source: "worker".into(),
        server: server.to_string(),
        tool: tool.to_string(),
        phase: "started".into(),
        ts,
        detail: sanitize_detail(detail),
    };
    let entry = ActivityEntry {
        seq,
        event: event.clone(),
    };
    data.active.insert(call_id.to_string(), entry.clone());
    data.push_log(entry.clone());
    let _ = stream.tx.send(ActivityBroadcast::Event(entry.clone()));
    let _ = inner.events.send(crate::types::AppEvent::Activity {
        key: key.clone(),
        event: entry.event,
    });
    Some(AppActivityCall {
        key: key.clone(),
        generation: stream.generation,
        call_id: call_id.to_string(),
        seq,
    })
}

/// Publish the single terminal event of one observed call. A stale generation,
/// unknown call or already-finished call is ignored.
pub(crate) fn finish_call(
    inner: &Arc<ManagerInner>,
    call: &AppActivityCall,
    phase: &str,
    ts: i64,
    detail: Option<Value>,
) {
    let Some(stream) = inner.activity_stream(&call.key) else {
        return;
    };
    if stream.generation != call.generation {
        return;
    }
    let mut data = stream.data.lock().expect("activity data lock");
    let Some(active) = data.active.get(&call.call_id).cloned() else {
        return;
    };
    if active.seq != call.seq {
        return;
    }
    data.active.remove(&call.call_id);
    data.next_seq += 1;
    let seq = data.next_seq;
    let event = AppActivityEvent {
        call_id: call.call_id.clone(),
        source: "worker".into(),
        server: active.event.server.clone(),
        tool: active.event.tool.clone(),
        phase: phase.to_string(),
        ts,
        detail: sanitize_detail(detail),
    };
    let entry = ActivityEntry { seq, event };
    data.completed.push_back(entry.clone());
    while data.completed.len() > SNAPSHOT_LIMIT {
        data.completed.pop_front();
    }
    data.push_log(entry.clone());
    let _ = stream.tx.send(ActivityBroadcast::Event(entry.clone()));
    let _ = inner.events.send(crate::types::AppEvent::Activity {
        key: call.key.clone(),
        event: entry.event,
    });
}

fn sanitize_detail(detail: Option<Value>) -> Option<Value> {
    let detail = detail?;
    let object = detail.as_object()?;
    if object.is_empty() {
        return None;
    }
    let mut clean = serde_json::Map::new();
    for (key, value) in object {
        let allowed = matches!(
            key.as_str(),
            "sessionId"
                | "submitted"
                | "alive"
                | "lineBegin"
                | "lineEnd"
                | "totalLines"
                | "truncated"
                | "code"
        );
        if !allowed {
            continue;
        }
        let valid = match key.as_str() {
            "sessionId" => value.as_str().is_some_and(|text| {
                !text.is_empty()
                    && text.len() <= 128
                    && text
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            }),
            "submitted" | "alive" | "truncated" => value.is_boolean(),
            "lineBegin" | "lineEnd" | "totalLines" => value.as_u64().is_some(),
            "code" => value.as_str().is_some_and(|text| {
                !text.is_empty()
                    && text.len() <= 64
                    && text
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            }),
            _ => false,
        };
        if valid {
            clean.insert(key.clone(), value.clone());
        }
    }
    if clean.is_empty() {
        None
    } else {
        Some(Value::Object(clean))
    }
}

/// Parse `Last-Event-ID` in the `<generation>:<seq>` form.
pub(crate) fn parse_event_id(raw: &str) -> Option<(u64, u64)> {
    let mut parts = raw.trim().split(':');
    let generation = parts.next()?.parse().ok()?;
    let seq = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((generation, seq))
}

fn event_id(generation: u64, seq: u64) -> String {
    format!("{generation}:{seq}")
}

fn activity_sse_event(generation: u64, entry: &ActivityEntry) -> axum::response::sse::Event {
    let data = serde_json::to_string(&entry.event).unwrap_or_else(|_| "{}".into());
    axum::response::sse::Event::default()
        .event("activity")
        .id(event_id(generation, entry.seq))
        .data(data)
}

fn snapshot_sse_event(
    generation: u64,
    seq: u64,
    entries: &[ActivityEntry],
) -> axum::response::sse::Event {
    let events: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut value = serde_json::to_value(&entry.event).unwrap_or(Value::Null);
            if let Some(object) = value.as_object_mut() {
                object.insert("seq".into(), json!(entry.seq));
            }
            value
        })
        .collect();
    let data = json!({
        "generation": generation,
        "seq": seq,
        "events": events,
    });
    axum::response::sse::Event::default()
        .event("snapshot")
        .id(event_id(generation, seq))
        .data(data.to_string())
}

/// One SSE subscription prepared atomically with respect to publishes.
pub(crate) type ActivitySubscription =
    tokio_stream::wrappers::UnboundedReceiverStream<Result<axum::response::sse::Event, Infallible>>;

fn enqueue_from_state(
    generation: u64,
    stream: &Arc<ActivityStream>,
    last_sent_seq: &mut u64,
    pending: &mut VecDeque<axum::response::sse::Event>,
    entry: ActivityEntry,
) {
    if entry.seq <= *last_sent_seq {
        return;
    }
    if entry.seq > *last_sent_seq + 1 {
        let data = stream.data.lock().expect("activity data lock");
        let oldest = data.log.front().map(|item| item.seq);
        if oldest.is_some_and(|oldest| oldest <= *last_sent_seq + 1) {
            let from = *last_sent_seq;
            for missing in data
                .log
                .iter()
                .filter(|item| item.seq > from && item.seq <= entry.seq)
            {
                pending.push_back(activity_sse_event(generation, missing));
                *last_sent_seq = missing.seq;
            }
        } else {
            pending.push_back(snapshot_sse_event(
                generation,
                data.next_seq,
                &data.snapshot_entries(),
            ));
            *last_sent_seq = data.next_seq;
        }
        return;
    }
    pending.push_back(activity_sse_event(generation, &entry));
    *last_sent_seq = entry.seq;
}

fn enqueue_resync(
    generation: u64,
    stream: &Arc<ActivityStream>,
    last_sent_seq: &mut u64,
    pending: &mut VecDeque<axum::response::sse::Event>,
) {
    let data = stream.data.lock().expect("activity data lock");
    let oldest = data.log.front().map(|item| item.seq);
    if oldest.is_some_and(|oldest| oldest <= *last_sent_seq + 1) {
        let from = *last_sent_seq;
        for missing in data.log.iter().filter(|item| item.seq > from) {
            pending.push_back(activity_sse_event(generation, missing));
            *last_sent_seq = missing.seq;
        }
    } else {
        pending.push_back(snapshot_sse_event(
            generation,
            data.next_seq,
            &data.snapshot_entries(),
        ));
        *last_sent_seq = data.next_seq;
    }
}

pub(crate) fn subscribe(
    inner: &Arc<ManagerInner>,
    key: &AppKey,
    last_event_id: Option<&str>,
) -> Result<ActivitySubscription, AppError> {
    let stream = inner
        .activity_stream(key)
        .ok_or_else(|| AppError::new(codes::APP_STOPPED, format!("app {key} is not running")))?;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let mut pending = VecDeque::new();
    let mut last_sent_seq;
    {
        let mut receiver = stream.tx.subscribe();
        let data = stream.data.lock().expect("activity data lock");
        let replay = last_event_id
            .and_then(parse_event_id)
            .filter(|(generation, seq)| {
                *generation == stream.generation
                    && *seq <= data.next_seq
                    && (*seq == data.next_seq
                        || data
                            .log
                            .front()
                            .is_some_and(|oldest| *seq + 1 >= oldest.seq))
            });
        match replay {
            Some((generation, seq)) => {
                last_sent_seq = seq;
                for entry in data.log.iter().filter(|entry| entry.seq > seq) {
                    pending.push_back(activity_sse_event(generation, entry));
                    last_sent_seq = entry.seq;
                }
            }
            None => {
                pending.push_back(snapshot_sse_event(
                    stream.generation,
                    data.next_seq,
                    &data.snapshot_entries(),
                ));
                last_sent_seq = data.next_seq;
            }
        }
        drop(data);
        for event in pending.drain(..) {
            let _ = tx.send(Ok(event));
        }
        let generation = stream.generation;
        let stream_for_task = stream.clone();
        tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(ActivityBroadcast::Event(entry)) => {
                        let mut batch = VecDeque::new();
                        enqueue_from_state(
                            generation,
                            &stream_for_task,
                            &mut last_sent_seq,
                            &mut batch,
                            entry,
                        );
                        for event in batch {
                            if tx.send(Ok(event)).is_err() {
                                return;
                            }
                        }
                    }
                    Ok(ActivityBroadcast::Closed) => return,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let mut batch = VecDeque::new();
                        enqueue_resync(
                            generation,
                            &stream_for_task,
                            &mut last_sent_seq,
                            &mut batch,
                        );
                        for event in batch {
                            if tx.send(Ok(event)).is_err() {
                                return;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }
    Ok(tokio_stream::wrappers::UnboundedReceiverStream::new(rx))
}
