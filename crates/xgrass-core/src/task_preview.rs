//! Cached child-session transcript for `GET /api/tasks/{id}/preview`.
//!
//! Metadata (SQLite task/class rows and in-memory questions) is always read
//! live. The overlay's messages/summary come from the child JSONL and are
//! reused while the session log path, length and mtime stay the same.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use serde_json::Value;
use xgrass_harness::session::{log_path, read_session_events, SessionEvent, SessionStoreConfig};

const PREVIEW_CACHE_LIMIT: usize = 32;

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

struct CacheEntry {
    path: PathBuf,
    stamp: Option<FileStamp>,
    /// Outline messages (no tool bodies) for the desktop overlay first paint.
    messages: Value,
    summary: Value,
    /// Full transcript with tool bodies, filled when Android/`view=full` asks.
    full: Option<Value>,
    /// Parsed log kept so expanding a process row does not reread JSONL.
    events: Option<Arc<Vec<SessionEvent>>>,
    turns: HashMap<u64, Value>,
}

struct CacheInner {
    entries: HashMap<String, CacheEntry>,
    order: VecDeque<String>,
    locks: HashMap<String, Arc<Mutex<()>>>,
}

impl CacheInner {
    fn touch(&mut self, key: &str) {
        if !self.entries.contains_key(key) {
            return;
        }
        self.order.retain(|item| item != key);
        self.order.push_back(key.to_string());
    }

    fn insert(&mut self, key: String, entry: CacheEntry) {
        let replacing = self.entries.insert(key.clone(), entry).is_some();
        if replacing {
            self.order.retain(|item| item != &key);
        }
        self.order.push_back(key.clone());
        while self.entries.len() > PREVIEW_CACHE_LIMIT {
            match self.order.pop_front() {
                Some(old) if old != key => {
                    self.entries.remove(&old);
                }
                Some(old) => {
                    self.order.push_back(old);
                    break;
                }
                None => break,
            }
        }
    }
}

pub(crate) struct LoadedPreview {
    pub messages: Value,
    pub summary: Value,
    pub stats: Value,
}

pub(crate) struct TaskPreviewCache {
    inner: Mutex<CacheInner>,
    parse_count: AtomicUsize,
}

impl TaskPreviewCache {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(CacheInner {
                entries: HashMap::new(),
                order: VecDeque::new(),
                locks: HashMap::new(),
            }),
            parse_count: AtomicUsize::new(0),
        }
    }

    #[cfg(test)]
    pub(crate) fn parse_count(&self) -> usize {
        self.parse_count.load(Ordering::SeqCst)
    }

    pub(crate) fn load(
        &self,
        store: &SessionStoreConfig,
        cwd: &str,
        session_id: &str,
    ) -> LoadedPreview {
        let path = log_path(store, Some(cwd), session_id);
        let session_lock = {
            let mut guard = self.inner.lock().expect("preview cache lock");
            guard
                .locks
                .entry(session_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _session_guard = session_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let stamp = file_stamp(&path);
        {
            let mut guard = self.inner.lock().expect("preview cache lock");
            let hit = guard.entries.get(session_id).and_then(|entry| {
                if entry.path == path && entry.stamp == stamp {
                    Some(LoadedPreview {
                        messages: entry.messages.clone(),
                        summary: entry.summary.clone(),
                        stats: entry
                            .events
                            .as_ref()
                            .map(|events| crate::history::child_session_stats(events))
                            .unwrap_or(Value::Null),
                    })
                } else {
                    None
                }
            });
            if let Some(loaded) = hit {
                guard.touch(session_id);
                return loaded;
            }
        }
        // Never hold the cache lock across session file I/O.
        let (loaded, events) = match read_session_events(store, Some(cwd), session_id) {
            Ok((_header, events)) => {
                self.parse_count.fetch_add(1, Ordering::SeqCst);
                let (messages, summary) = crate::history::build_task_preview(&events);
                let stats = crate::history::child_session_stats(&events);
                (
                    LoadedPreview {
                        messages,
                        summary,
                        stats,
                    },
                    Some(Arc::new(events)),
                )
            }
            Err(_) => (
                LoadedPreview {
                    messages: Value::Array(Vec::new()),
                    summary: Value::Null,
                    stats: Value::Null,
                },
                None,
            ),
        };
        let stamp_after = file_stamp(&path);
        if stamp.is_some() && stamp_after == stamp {
            let mut guard = self.inner.lock().expect("preview cache lock");
            let turns = guard
                .entries
                .get(session_id)
                .filter(|entry| entry.path == path && entry.stamp == stamp_after)
                .map(|entry| entry.turns.clone())
                .unwrap_or_default();
            guard.insert(
                session_id.to_string(),
                CacheEntry {
                    path,
                    stamp: stamp_after,
                    messages: loaded.messages.clone(),
                    summary: loaded.summary.clone(),
                    full: None,
                    events,
                    turns,
                },
            );
        }
        loaded
    }

    pub(crate) fn load_full(
        &self,
        store: &SessionStoreConfig,
        cwd: &str,
        session_id: &str,
    ) -> LoadedPreview {
        let path = log_path(store, Some(cwd), session_id);
        let session_lock = {
            let mut guard = self.inner.lock().expect("preview cache lock");
            guard
                .locks
                .entry(session_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _session_guard = session_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let stamp = file_stamp(&path);
        {
            let mut guard = self.inner.lock().expect("preview cache lock");
            let hit = guard.entries.get(session_id).and_then(|entry| {
                if entry.path == path && entry.stamp == stamp {
                    entry.full.clone().map(|messages| LoadedPreview {
                        messages,
                        summary: entry.summary.clone(),
                        stats: entry
                            .events
                            .as_ref()
                            .map(|events| crate::history::child_session_stats(events))
                            .unwrap_or(Value::Null),
                    })
                } else {
                    None
                }
            });
            if let Some(loaded) = hit {
                guard.touch(session_id);
                return loaded;
            }
        }
        let events = match read_session_events(store, Some(cwd), session_id) {
            Ok((_header, events)) => {
                self.parse_count.fetch_add(1, Ordering::SeqCst);
                events
            }
            Err(_) => {
                return LoadedPreview {
                    messages: Value::Array(Vec::new()),
                    summary: Value::Null,
                    stats: Value::Null,
                };
            }
        };
        let (full_messages, summary) = crate::history::build_task_preview_full(&events);
        let (outline, _) = crate::history::build_task_preview(&events);
        let stats = crate::history::child_session_stats(&events);
        let stamp_after = file_stamp(&path);
        if stamp.is_some() && stamp_after == stamp {
            let mut guard = self.inner.lock().expect("preview cache lock");
            let turns = guard
                .entries
                .get(session_id)
                .filter(|entry| entry.path == path && entry.stamp == stamp_after)
                .map(|entry| entry.turns.clone())
                .unwrap_or_default();
            guard.insert(
                session_id.to_string(),
                CacheEntry {
                    path,
                    stamp: stamp_after,
                    messages: outline,
                    summary: summary.clone(),
                    full: Some(full_messages.clone()),
                    events: Some(Arc::new(events)),
                    turns,
                },
            );
        }
        LoadedPreview {
            messages: full_messages,
            summary,
            stats,
        }
    }

    /// See [`crate::history::adapt_manual_preview`].
    pub(crate) fn adapt_manual(
        &self,
        store: &SessionStoreConfig,
        cwd: &str,
        session_id: &str,
        messages: &mut Value,
        summary: &mut Value,
    ) {
        let cached = self
            .inner
            .lock()
            .expect("preview cache lock")
            .entries
            .get(session_id)
            .and_then(|entry| entry.events.clone());
        let events = match cached {
            Some(events) => events,
            None => match read_session_events(store, Some(cwd), session_id) {
                Ok((_header, events)) => Arc::new(events),
                Err(_) => return,
            },
        };
        crate::history::adapt_manual_preview(&events, messages, summary);
    }

    pub(crate) fn load_turn(
        &self,
        store: &SessionStoreConfig,
        cwd: &str,
        session_id: &str,
        seq: u64,
    ) -> Option<Value> {
        let path = log_path(store, Some(cwd), session_id);
        let session_lock = {
            let mut guard = self.inner.lock().expect("preview cache lock");
            guard
                .locks
                .entry(session_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _session_guard = session_lock
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let stamp = file_stamp(&path);
        let cached_events = {
            let mut guard = self.inner.lock().expect("preview cache lock");
            if let Some(entry) = guard.entries.get(session_id) {
                if entry.path == path && entry.stamp == stamp {
                    if let Some(turn) = entry.turns.get(&seq).cloned() {
                        guard.touch(session_id);
                        return Some(turn);
                    }
                    entry.events.clone()
                } else {
                    None
                }
            } else {
                None
            }
        };
        let events = if let Some(events) = cached_events {
            events
        } else {
            match read_session_events(store, Some(cwd), session_id) {
                Ok((_header, events)) => {
                    self.parse_count.fetch_add(1, Ordering::SeqCst);
                    Arc::new(events)
                }
                Err(_) => return None,
            }
        };
        let turn = crate::history::build_task_preview_turn(&events, seq)?;
        let stamp_after = file_stamp(&path);
        if stamp.is_some() && stamp_after == stamp {
            let mut guard = self.inner.lock().expect("preview cache lock");
            let cached = if let Some(entry) = guard.entries.get_mut(session_id) {
                if entry.path == path && entry.stamp == stamp_after {
                    entry.events = Some(Arc::clone(&events));
                    entry.turns.insert(seq, turn.clone());
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if cached {
                guard.touch(session_id);
            }
        }
        Some(turn)
    }
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(FileStamp {
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_evicts_oldest_entry_without_dropping_the_newest() {
        let mut inner = CacheInner {
            entries: HashMap::new(),
            order: VecDeque::new(),
            locks: HashMap::new(),
        };
        for index in 0..=PREVIEW_CACHE_LIMIT {
            let key = format!("s{index}");
            inner.insert(
                key,
                CacheEntry {
                    path: PathBuf::from(format!("s{index}")),
                    stamp: None,
                    messages: Value::Array(Vec::new()),
                    summary: Value::Null,
                    full: None,
                    events: None,
                    turns: HashMap::new(),
                },
            );
        }
        assert_eq!(inner.entries.len(), PREVIEW_CACHE_LIMIT);
        assert!(!inner.entries.contains_key("s0"));
        assert!(inner
            .entries
            .contains_key(&format!("s{PREVIEW_CACHE_LIMIT}")));
    }
}
