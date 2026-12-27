//! Per-app UI state persisted on the harness host.
//!
//! Every app owns one small JSON document at `<install root>/data/ui-state.json`
//! (the `XGRASS_APP_DATA` directory). The gateway exposes it through
//! `GET`/`PUT .../host/state`; clients never choose a file path, the app key in
//! the route decides which document is touched. Writes use optimistic
//! concurrency (`expectedRevision`), an in-process mutex around the
//! read-modify-write, and an atomic temp-file + rename commit. `data/` is never
//! part of an export zip.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// File name under the app's `data/` directory.
pub(crate) const STATE_FILE: &str = "ui-state.json";
/// Largest accepted `PUT` request body.
pub(crate) const MAX_REQUEST_BYTES: usize = 64 * 1024;
/// Largest serialized value of one key.
pub(crate) const MAX_VALUE_BYTES: usize = 4 * 1024;
/// Largest serialized `state` object.
pub(crate) const MAX_STATE_BYTES: usize = 32 * 1024;
/// Most keys one document may hold.
pub(crate) const MAX_KEYS: usize = 128;
const MAX_KEY_LEN: usize = 64;
/// A file larger than this can only be corrupt or foreign; treat it as empty.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

/// The persisted and wire document: `{"revision": n, "state": {...}}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UiStateDoc {
    pub revision: u64,
    pub state: BTreeMap<String, Value>,
}

/// `PUT` request body.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct UiStatePut {
    pub expected_revision: u64,
    #[serde(default)]
    pub set: Option<BTreeMap<String, Value>>,
    #[serde(default)]
    pub remove: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UpdateError {
    /// Malformed request (`400 invalid_input`).
    Invalid(String),
    /// A documented size limit was exceeded (`413 payload_too_large`).
    TooLarge(String),
    /// `expectedRevision` is stale (`409 conflict`); carries the current doc.
    Conflict(UiStateDoc),
    /// The document could not be persisted (`500 io`, no path in the message).
    Io,
}

/// `^[A-Za-z0-9._-]{1,64}$`.
pub(crate) fn valid_key(key: &str) -> bool {
    (1..=MAX_KEY_LEN).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn validate(put: &UiStatePut) -> Result<(), UpdateError> {
    let set_len = put.set.as_ref().map_or(0, BTreeMap::len);
    let remove_len = put.remove.as_ref().map_or(0, Vec::len);
    if set_len == 0 && remove_len == 0 {
        return Err(UpdateError::Invalid(
            "request must set or remove at least one key".into(),
        ));
    }
    if set_len > MAX_KEYS || remove_len > MAX_KEYS {
        return Err(UpdateError::TooLarge(format!(
            "a request may touch at most {MAX_KEYS} keys"
        )));
    }
    if let Some(set) = &put.set {
        for (key, value) in set {
            if !valid_key(key) {
                return Err(UpdateError::Invalid(
                    "state keys must match [A-Za-z0-9._-]{1,64}".into(),
                ));
            }
            let size = serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len());
            if size > MAX_VALUE_BYTES {
                return Err(UpdateError::TooLarge(format!(
                    "a state value may be at most {MAX_VALUE_BYTES} bytes serialized"
                )));
            }
        }
    }
    if let Some(remove) = &put.remove {
        for key in remove {
            if !valid_key(key) {
                return Err(UpdateError::Invalid(
                    "state keys must match [A-Za-z0-9._-]{1,64}".into(),
                ));
            }
            if put.set.as_ref().is_some_and(|set| set.contains_key(key)) {
                return Err(UpdateError::Invalid(
                    "a key cannot be both set and removed in one request".into(),
                ));
            }
        }
    }
    Ok(())
}

fn locks() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One mutex per data directory (so per app install root).
fn lock_for(data_dir: &Path) -> Arc<Mutex<()>> {
    let mut map = locks().lock().unwrap_or_else(|error| error.into_inner());
    map.entry(data_dir.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Read the document. A missing file is the empty document; an unreadable,
/// oversized, non-regular or corrupt file is also treated as empty and logged
/// (without the path) so neither the app nor the endpoint ever fails on it.
fn read_doc(data_dir: &Path, label: &str) -> UiStateDoc {
    let path = data_dir.join(STATE_FILE);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return UiStateDoc::default(),
        Err(error) => {
            tracing::warn!(
                app = label,
                kind = ?error.kind(),
                "app ui state is not readable; treating as empty"
            );
            return UiStateDoc::default();
        }
    };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        tracing::warn!(
            app = label,
            "app ui state is not a regular file within the size cap; treating as empty"
        );
        return UiStateDoc::default();
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(
                app = label,
                kind = ?error.kind(),
                "app ui state is not readable; treating as empty"
            );
            return UiStateDoc::default();
        }
    };
    // Only a JSON object is a document; serde would also accept a positional
    // array such as `[1]` for a struct, which must count as corrupt.
    let parsed = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .and_then(|value| serde_json::from_value::<UiStateDoc>(value).ok());
    match parsed {
        Some(doc) => doc,
        None => {
            tracing::warn!(app = label, "app ui state is corrupt; treating as empty");
            UiStateDoc::default()
        }
    }
}

/// Parse a `PUT` body. Must be a JSON object (not a positional array) with
/// exactly the documented fields.
pub(crate) fn parse_put(bytes: &[u8]) -> Result<UiStatePut, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if !value.is_object() {
        return Err("request body must be a JSON object".into());
    }
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Current document for `GET`.
pub(crate) fn load(data_dir: &Path, label: &str) -> UiStateDoc {
    read_doc(data_dir, label)
}

fn write_atomic(data_dir: &Path, doc: &UiStateDoc, label: &str) -> Result<(), UpdateError> {
    let log = |stage: &str, error: &std::io::Error| {
        tracing::warn!(app = label, stage, kind = ?error.kind(), "app ui state write failed");
    };
    if let Err(error) = std::fs::create_dir_all(data_dir) {
        log("create data dir", &error);
        return Err(UpdateError::Io);
    }
    let bytes = serde_json::to_vec(doc).map_err(|_| UpdateError::Io)?;
    let target = data_dir.join(STATE_FILE);
    let temp = data_dir.join(format!(
        ".{STATE_FILE}.tmp-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, &target)
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temp);
        log("commit", &error);
        return Err(UpdateError::Io);
    }
    Ok(())
}

/// Apply one `PUT`: validate, then (under the per-app mutex) compare the
/// revision, merge `set`/`remove`, enforce the document limits and commit.
pub(crate) fn update(
    data_dir: &Path,
    label: &str,
    put: &UiStatePut,
) -> Result<UiStateDoc, UpdateError> {
    validate(put)?;
    let lock = lock_for(data_dir);
    let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
    let current = read_doc(data_dir, label);
    if put.expected_revision != current.revision {
        return Err(UpdateError::Conflict(current));
    }
    let mut next = current.state.clone();
    if let Some(set) = &put.set {
        for (key, value) in set {
            next.insert(key.clone(), value.clone());
        }
    }
    if let Some(remove) = &put.remove {
        for key in remove {
            next.remove(key);
        }
    }
    if next.len() > MAX_KEYS {
        return Err(UpdateError::TooLarge(format!(
            "state may hold at most {MAX_KEYS} keys"
        )));
    }
    let size = serde_json::to_vec(&next).map_or(usize::MAX, |bytes| bytes.len());
    if size > MAX_STATE_BYTES {
        return Err(UpdateError::TooLarge(format!(
            "state may be at most {MAX_STATE_BYTES} bytes serialized"
        )));
    }
    let revision = current.revision.checked_add(1).ok_or(UpdateError::Io)?;
    let doc = UiStateDoc {
        revision,
        state: next,
    };
    write_atomic(data_dir, &doc, label)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-ui-state-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(revision: u64, set: Value, remove: &[&str]) -> UiStatePut {
        let set: BTreeMap<String, Value> = serde_json::from_value(set).unwrap();
        UiStatePut {
            expected_revision: revision,
            set: (!set.is_empty()).then_some(set),
            remove: (!remove.is_empty()).then(|| remove.iter().map(|k| k.to_string()).collect()),
        }
    }

    #[test]
    fn missing_file_is_the_empty_document() {
        let dir = temp_dir("empty");
        let doc = load(&dir, "t");
        assert_eq!(doc, UiStateDoc::default());
        assert_eq!(
            serde_json::to_value(&doc).unwrap(),
            json!({ "revision": 0, "state": {} })
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_and_remove_merge_and_bump_the_revision() {
        let dir = temp_dir("merge");
        let first = update(
            &dir,
            "t",
            &put(0, json!({ "a": 1, "b": { "x": [1, 2] } }), &[]),
        )
        .unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(first.state.len(), 2);

        let second = update(&dir, "t", &put(1, json!({ "b": "two", "c": null }), &["a"])).unwrap();
        assert_eq!(second.revision, 2);
        assert_eq!(second.state.get("a"), None);
        assert_eq!(second.state.get("b"), Some(&json!("two")));
        assert_eq!(second.state.get("c"), Some(&Value::Null));

        // Removing an absent key is allowed and still counts as a write.
        let third = update(&dir, "t", &put(2, json!({}), &["missing"])).unwrap();
        assert_eq!(third.revision, 3);
        assert_eq!(third.state, second.state);

        // The committed file is what GET returns.
        assert_eq!(load(&dir, "t"), third);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec![STATE_FILE.to_string()]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stale_revision_conflicts_with_the_current_document() {
        let dir = temp_dir("conflict");
        update(&dir, "t", &put(0, json!({ "a": 1 }), &[])).unwrap();
        let error = update(&dir, "t", &put(0, json!({ "a": 2 }), &[])).unwrap_err();
        let UpdateError::Conflict(current) = error else {
            panic!("expected conflict, got {error:?}");
        };
        assert_eq!(current.revision, 1);
        assert_eq!(current.state.get("a"), Some(&json!(1)));
        // A revision from the future conflicts too.
        assert!(matches!(
            update(&dir, "t", &put(9, json!({ "a": 3 }), &[])),
            Err(UpdateError::Conflict(_))
        ));
        assert_eq!(load(&dir, "t").state.get("a"), Some(&json!(1)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_shape_is_validated() {
        for good in ["a", "view.mode", "A_b-9", &"k".repeat(64)] {
            assert!(valid_key(good), "{good}");
        }
        for bad in [
            "",
            "a b",
            "a/b",
            "a\\b",
            "../x",
            "a:b",
            "键",
            "a\n",
            &"k".repeat(65),
        ] {
            assert!(!valid_key(bad), "{bad:?}");
        }
        let dir = temp_dir("keys");
        assert!(matches!(
            update(&dir, "t", &put(0, json!({ "bad key": 1 }), &[])),
            Err(UpdateError::Invalid(_))
        ));
        assert!(matches!(
            update(&dir, "t", &put(0, json!({}), &["bad/key"])),
            Err(UpdateError::Invalid(_))
        ));
        assert!(!dir.join(STATE_FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_and_ambiguous_requests_are_invalid() {
        let dir = temp_dir("invalid");
        let empty = UiStatePut {
            expected_revision: 0,
            set: None,
            remove: None,
        };
        assert!(matches!(
            update(&dir, "t", &empty),
            Err(UpdateError::Invalid(_))
        ));
        let empty_collections = UiStatePut {
            expected_revision: 0,
            set: Some(BTreeMap::new()),
            remove: Some(Vec::new()),
        };
        assert!(matches!(
            update(&dir, "t", &empty_collections),
            Err(UpdateError::Invalid(_))
        ));
        assert!(matches!(
            update(&dir, "t", &put(0, json!({ "a": 1 }), &["a"])),
            Err(UpdateError::Invalid(_))
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn value_state_and_key_count_limits_are_enforced() {
        let dir = temp_dir("limits");
        // One value: 4 KiB serialized is the ceiling (the quotes count).
        let at_limit = "x".repeat(MAX_VALUE_BYTES - 2);
        update(&dir, "t", &put(0, json!({ "v": at_limit }), &[])).unwrap();
        let over = "x".repeat(MAX_VALUE_BYTES - 1);
        assert!(matches!(
            update(&dir, "t", &put(1, json!({ "v": over }), &[])),
            Err(UpdateError::TooLarge(_))
        ));

        // Whole state: `v` plus six more 4 KiB values is ~28.7 KiB and fits;
        // one more 4 KiB value would be ~32.8 KiB, over the 32 KiB cap.
        let big = "y".repeat(MAX_VALUE_BYTES - 2);
        let mut revision = 1;
        for index in 0..6 {
            let key = format!("big{index}");
            update(&dir, "t", &put(revision, json!({ key: big.clone() }), &[])).unwrap();
            revision += 1;
        }
        assert!(matches!(
            update(
                &dir,
                "t",
                &put(revision, json!({ "big6": big.clone() }), &[])
            ),
            Err(UpdateError::TooLarge(_))
        ));
        // The failed write left the document untouched.
        assert_eq!(load(&dir, "t").revision, revision);
        let _ = std::fs::remove_dir_all(dir);

        // Key count: 128 keys fit, 129 do not.
        let dir = temp_dir("keycount");
        let many: BTreeMap<String, Value> =
            (0..MAX_KEYS).map(|i| (format!("k{i}"), json!(i))).collect();
        let ok = UiStatePut {
            expected_revision: 0,
            set: Some(many),
            remove: None,
        };
        update(&dir, "t", &ok).unwrap();
        assert!(matches!(
            update(&dir, "t", &put(1, json!({ "one-more": 1 }), &[])),
            Err(UpdateError::TooLarge(_))
        ));
        // Replacing an existing key at the cap still works.
        update(&dir, "t", &put(1, json!({ "k0": "new" }), &[])).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_unreadable_or_foreign_files_read_as_empty_and_are_replaced() {
        let dir = temp_dir("corrupt");
        let path = dir.join(STATE_FILE);
        for garbage in [
            b"not json at all".as_slice(),
            b"[1,2,3]".as_slice(),
            b"{\"revision\":\"x\"}".as_slice(),
            b"[1]".as_slice(),
            b"[3,{\"a\":1}]".as_slice(),
            b"{\"revision\":2,\"state\":[1]}".as_slice(),
            b"\xff\xfe\x00".as_slice(),
            b"".as_slice(),
        ] {
            std::fs::write(&path, garbage).unwrap();
            assert_eq!(load(&dir, "t"), UiStateDoc::default(), "{garbage:?}");
        }
        // A corrupt file reads as revision 0, so the next write starts fresh.
        std::fs::write(&path, b"{broken").unwrap();
        let doc = update(&dir, "t", &put(0, json!({ "a": 1 }), &[])).unwrap();
        assert_eq!(doc.revision, 1);
        assert_eq!(load(&dir, "t"), doc);

        // A directory squatting on the file name is also read as empty.
        let dir2 = temp_dir("squat");
        std::fs::create_dir(dir2.join(STATE_FILE)).unwrap();
        assert_eq!(load(&dir2, "t"), UiStateDoc::default());

        // An oversized file is treated as corrupt.
        let dir3 = temp_dir("huge");
        let huge = vec![b' '; (MAX_FILE_BYTES as usize) + 1];
        std::fs::write(dir3.join(STATE_FILE), huge).unwrap();
        assert_eq!(load(&dir3, "t"), UiStateDoc::default());
        for d in [dir, dir2, dir3] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn concurrent_puts_with_one_revision_have_exactly_one_winner() {
        let dir = temp_dir("race");
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let dir = dir.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    update(&dir, "t", &put(0, json!({ "winner": index }), &[]))
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let wins = results.iter().filter(|r| r.is_ok()).count();
        let conflicts = results
            .iter()
            .filter(|r| matches!(r, Err(UpdateError::Conflict(_))))
            .count();
        assert_eq!(wins, 1, "{results:?}");
        assert_eq!(conflicts, 7);
        assert_eq!(load(&dir, "t").revision, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn documents_in_different_data_dirs_are_isolated() {
        let a = temp_dir("iso-a");
        let b = temp_dir("iso-b");
        update(&a, "a", &put(0, json!({ "k": "a" }), &[])).unwrap();
        assert_eq!(load(&b, "b"), UiStateDoc::default());
        update(&b, "b", &put(0, json!({ "k": "b" }), &[])).unwrap();
        assert_eq!(load(&a, "a").state.get("k"), Some(&json!("a")));
        for d in [a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn put_body_rejects_unknown_fields_and_bad_revisions() {
        assert!(
            serde_json::from_str::<UiStatePut>(r#"{"expectedRevision":0,"set":{"a":1}}"#).is_ok()
        );
        assert!(serde_json::from_str::<UiStatePut>(r#"{"set":{"a":1}}"#).is_err());
        assert!(
            serde_json::from_str::<UiStatePut>(r#"{"expectedRevision":-1,"set":{"a":1}}"#).is_err()
        );
        assert!(
            serde_json::from_str::<UiStatePut>(r#"{"expectedRevision":1.5,"set":{"a":1}}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<UiStatePut>(r#"{"expectedRevision":"1","set":{"a":1}}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<UiStatePut>(
            r#"{"expectedRevision":0,"set":{"a":1},"path":"/etc"}"#
        )
        .is_err());
        assert!(serde_json::from_str::<UiStatePut>(r#"{"expectedRevision":0,"set":[1]}"#).is_err());
    }

    #[test]
    fn parse_put_requires_a_json_object() {
        assert!(parse_put(br#"{"expectedRevision":0,"remove":["a"]}"#).is_ok());
        for bad in [
            &b"[]"[..],
            b"[0]",
            br#"[0,{"a":1}]"#,
            b"null",
            b"\"x\"",
            b"7",
            b"",
            b"{",
        ] {
            assert!(parse_put(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }
}
