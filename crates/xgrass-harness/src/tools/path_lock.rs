//! Process-wide per-path locks for read-modify-write file tools.
//!
//! Parallel workers share one workspace, so two `edit` or `apply_patch` calls
//! can target the same file at once. Each call reads the file, changes it in
//! memory and writes it back; without a lock the later write silently drops the
//! earlier change. The table is keyed by the normalized absolute path, so
//! `../a.txt` and `/ws/a.txt` share one lock. It protects only the harness file
//! tools: a shell command editing the same file is not covered.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::OwnedMutexGuard;

type Table = Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lexically normalize `path` (drop `.`, resolve `..`) and, when the file
/// exists, prefer its canonical form so symlinks and case differences map to
/// one key.
fn key_for(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Hold the lock for `path` until the returned guard drops. Callers that need
/// several paths must acquire them through [`lock_many`] so the order is
/// consistent and two patches cannot deadlock each other.
pub async fn lock(path: &Path) -> OwnedMutexGuard<()> {
    let key = key_for(path);
    let mutex = {
        let mut table = table().lock().expect("path lock table");
        // Entries nobody holds or waits on can go; this keeps the table small.
        table.retain(|_, entry| Arc::strong_count(entry) > 1);
        table
            .entry(key)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    };
    mutex.lock_owned().await
}

/// Lock several paths in a fixed (sorted, deduplicated) order.
pub async fn lock_many(paths: &[PathBuf]) -> Vec<OwnedMutexGuard<()>> {
    let mut keys: Vec<PathBuf> = paths.iter().map(|path| key_for(path)).collect();
    keys.sort();
    keys.dedup();
    let mut guards = Vec::with_capacity(keys.len());
    for key in keys {
        guards.push(lock(&key).await);
    }
    guards
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn the_same_path_is_serialized_even_through_dot_dot() {
        let dir = std::env::temp_dir().join(format!("xgrass-path-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let direct = dir.join("a.txt");
        let indirect = dir.join("sub").join("..").join("a.txt");

        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for index in 0..6 {
            let path = if index % 2 == 0 {
                direct.clone()
            } else {
                indirect.clone()
            };
            let running = running.clone();
            let peak = peak.clone();
            tasks.push(tokio::spawn(async move {
                let _guard = lock(&path).await;
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(15)).await;
                running.fetch_sub(1, Ordering::SeqCst);
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(peak.load(Ordering::SeqCst), 1, "two holders overlapped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn different_paths_do_not_block_each_other() {
        let dir = std::env::temp_dir().join(format!("xgrass-path-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = lock(&dir.join("one.txt")).await;
        let second = tokio::time::timeout(
            Duration::from_millis(500),
            lock(&dir.join("two.txt")),
        )
        .await
        .expect("a different path must not wait");
        drop((first, second));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn lock_many_orders_paths_so_opposite_requests_cannot_deadlock() {
        let dir = std::env::temp_dir().join(format!("xgrass-path-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let (left, right) = (vec![a.clone(), b.clone()], vec![b, a]);
        let first = tokio::spawn(async move {
            let _guards = lock_many(&left).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        });
        let second = tokio::spawn(async move {
            let _guards = lock_many(&right).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            first.await.unwrap();
            second.await.unwrap();
        })
        .await
        .expect("opposite lock orders deadlocked");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
