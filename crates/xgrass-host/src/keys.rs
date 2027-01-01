//! Harness node identity, API key storage and at-rest encryption.
//!
//! The node database is the existing `xgrass.db`; this module only adds
//! incremental tables and never touches the business tables. The encryption
//! key lives in a separate file (`harness-master.key`) in the data directory
//! (or `XGRASS_HARNESS_MASTER_KEY_FILE`) so a copy of the SQLite file alone
//! does not reveal key plaintext.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const MASTER_KEY_BYTES: usize = 32;
const TOKEN_BYTES: usize = 32;

fn now_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn b64_std(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn b64_std_decode(data: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(data.as_bytes())
        .map_err(|error| format!("invalid base64: {error}"))
}

pub fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

pub fn random_token(prefix: &str) -> String {
    format!("{prefix}{}", b64(&random_bytes(TOKEN_BYTES)))
}

pub fn token_digest(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex_encode(&hasher.finalize())
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn constant_time_eq(left: &str, right: &str) -> bool {
    left.as_bytes().ct_eq(right.as_bytes()).into()
}

fn random_id(prefix: &str) -> String {
    format!("{prefix}{}", hex_encode(&random_bytes(12)))
}

/// A metadata-only view of one node key. Never contains the token or digest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NodeKeyMeta {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub revoked_at: Option<String>,
    pub last_used_at: Option<String>,
    #[serde(rename = "default")]
    pub is_default: bool,
}

/// A row used by the sync snapshot. Active keys carry their plaintext token;
/// revoked tombstones never do.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncKey {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NodeSyncConfig {
    pub server_url: Option<String>,
    pub harness_name: Option<String>,
    pub enrolled_at: Option<String>,
    pub last_synced_revision: Option<i64>,
    pub last_sync_at: Option<String>,
    pub last_sync_error: Option<String>,
    #[serde(default)]
    pub last_health_ok: Option<bool>,
    #[serde(default)]
    pub last_health_at: Option<String>,
    #[serde(default)]
    pub last_health_error: Option<String>,
    #[serde(default)]
    pub relay_enabled: bool,
    #[serde(default)]
    pub relay_pending_enabled: Option<bool>,
    #[serde(default)]
    pub relay_bound_server_url: Option<String>,
    #[serde(default)]
    pub relay_bound_harness_id: Option<String>,
    #[serde(default)]
    pub lan_enabled: bool,
    #[serde(skip)]
    pub device_credential: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CreatedKey {
    pub meta: NodeKeyMeta,
    pub token: String,
    pub revision: i64,
}

#[derive(Debug, Clone)]
pub struct KeyChange {
    pub meta: NodeKeyMeta,
    pub revision: i64,
    pub changed: bool,
}

pub struct HarnessStore {
    conn: Mutex<Connection>,
    master_key: [u8; MASTER_KEY_BYTES],
    harness_id: String,
    master_key_path: PathBuf,
}

fn insert_default_key_tx(
    tx: &rusqlite::Transaction<'_>,
    master_key: &[u8; MASTER_KEY_BYTES],
    configured: Option<&str>,
) -> Result<(), String> {
    // 0 = ordinary (LAN lock + user-created), 1 = generated relay default,
    // 2 = configured relay default. Both non-zero kinds are protected and
    // never lock LAN/loopback access.
    let (kind, name, token) = match configured {
        None => (1, "Default", random_token("xg_")),
        Some(token) => (2, "Configured Default", token.to_owned()),
    };
    let key_id = random_id("key_");
    let digest = token_digest(&token);
    let ciphertext = encrypt_token(master_key, &key_id, &token)?;
    let now = now_utc();
    tx.execute(
        "INSERT INTO node_api_keys (id, token_digest, token_ciphertext, name, created_at, revoked_at, last_used_at, is_default) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6)",
        params![key_id, digest, ciphertext, name, now, kind],
    )
    .map_err(|error| format!("insert default node key: {error}"))?;
    Ok(())
}

/// Older databases may have revoked the default. Preserve its tombstone and
/// issue a fresh key rather than reactivating credentials that were revoked.
fn migrate_node_tables(
    conn: &mut Connection,
    master_key: &[u8; MASTER_KEY_BYTES],
    default_key: Option<&std::ffi::OsStr>,
) -> Result<String, String> {
    let tx = conn
        .transaction()
        .map_err(|error| format!("begin node migration: {error}"))?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS harness_identity (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            harness_id TEXT NOT NULL,
            revision INTEGER NOT NULL DEFAULT 0,
            keys_initialized INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS node_api_keys (
            id TEXT PRIMARY KEY,
            token_digest TEXT NOT NULL UNIQUE,
            token_ciphertext TEXT NOT NULL,
            name TEXT NOT NULL,
            created_at TEXT NOT NULL,
            revoked_at TEXT,
            last_used_at TEXT,
            is_default INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS node_sync_state (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            server_url TEXT,
            device_credential_ciphertext TEXT,
            device_credential_digest TEXT,
            harness_name TEXT,
            enrolled_at TEXT,
            last_synced_revision INTEGER,
            last_sync_at TEXT,
            last_sync_error TEXT,
            last_health_ok INTEGER,
            last_health_at TEXT,
            last_health_error TEXT,
            relay_enabled INTEGER NOT NULL DEFAULT 0,
            relay_pending_enabled INTEGER,
            relay_bound_server_url TEXT,
            relay_bound_harness_id TEXT,
            lan_enabled INTEGER NOT NULL DEFAULT 0
        );
        ",
    )
    .map_err(|error| format!("create node tables: {error}"))?;
    for (column, alter) in [
        (
            "last_health_ok",
            "ALTER TABLE node_sync_state ADD COLUMN last_health_ok INTEGER",
        ),
        (
            "last_health_at",
            "ALTER TABLE node_sync_state ADD COLUMN last_health_at TEXT",
        ),
        (
            "last_health_error",
            "ALTER TABLE node_sync_state ADD COLUMN last_health_error TEXT",
        ),
        (
            "relay_enabled",
            "ALTER TABLE node_sync_state ADD COLUMN relay_enabled INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "relay_pending_enabled",
            "ALTER TABLE node_sync_state ADD COLUMN relay_pending_enabled INTEGER",
        ),
        (
            "relay_bound_server_url",
            "ALTER TABLE node_sync_state ADD COLUMN relay_bound_server_url TEXT",
        ),
        (
            "relay_bound_harness_id",
            "ALTER TABLE node_sync_state ADD COLUMN relay_bound_harness_id TEXT",
        ),
        (
            "lan_enabled",
            "ALTER TABLE node_sync_state ADD COLUMN lan_enabled INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let exists: bool = tx
            .prepare("PRAGMA table_info(node_sync_state)")
            .and_then(|mut stmt| {
                let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
                let mut found = false;
                for name in rows {
                    if name? == column {
                        found = true;
                    }
                }
                Ok(found)
            })
            .map_err(|error| format!("inspect node sync table: {error}"))?;
        if !exists {
            tx.execute(alter, [])
                .map_err(|error| format!("add node relay column {column}: {error}"))?;
        }
    }

    let existing: Option<String> = tx
        .query_row(
            "SELECT harness_id FROM harness_identity WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("read harness identity: {error}"))?;

    if let Some(harness_id) = existing {
        let has_default: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM node_api_keys WHERE is_default = 1 AND revoked_at IS NULL)",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("check default node key: {error}"))?;
        if !has_default {
            insert_default_key_tx(&tx, master_key, None)?;
        }
        let added = seed_configured_key(&tx, master_key, default_key)?;
        if !has_default || added {
            tx.execute(
                "UPDATE harness_identity SET keys_initialized = 1, revision = revision + 1 WHERE singleton = 1",
                [],
            )
            .map_err(|error| format!("finish node key initialization: {error}"))?;
        }
        tx.commit()
            .map_err(|error| format!("commit node migration: {error}"))?;
        return Ok(harness_id);
    }

    let harness_id = random_id("h_");
    let created_at = now_utc();
    tx.execute(
        "INSERT INTO harness_identity (singleton, harness_id, revision, keys_initialized, created_at) VALUES (1, ?1, 1, 1, ?2)",
        params![&harness_id, &created_at],
    )
    .map_err(|error| format!("insert harness identity: {error}"))?;
    insert_default_key_tx(&tx, master_key, None)?;
    seed_configured_key(&tx, master_key, default_key)?;
    tx.commit()
        .map_err(|error| format!("commit node initialization: {error}"))?;
    Ok(harness_id)
}

/// Validate a node API token. Manual keys are 1–128 ASCII letters, digits,
/// `_` or `-` (no `xg_` prefix required). Generated keys still use `xg_`.
/// The error never echoes the rejected input.
pub fn parse_node_api_token(raw: &str) -> Result<String, String> {
    let valid = (1..=128).contains(&raw.len())
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if valid {
        Ok(raw.to_string())
    } else {
        Err("invalid_token: API key must be 1–128 letters, digits, _ or -".into())
    }
}

fn seed_configured_key(
    tx: &rusqlite::Transaction<'_>,
    master_key: &[u8; MASTER_KEY_BYTES],
    default_key: Option<&std::ffi::OsStr>,
) -> Result<bool, String> {
    let Some(key) = default_key.filter(|key| !key.is_empty()) else {
        return Ok(false);
    };
    let seeded: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM node_api_keys WHERE is_default = 2)",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("check configured node key: {error}"))?;
    if seeded {
        return Ok(false);
    }
    let token = key
        .to_str()
        .and_then(|raw| parse_node_api_token(raw).ok())
        .ok_or("XGRASS_DEFAULT_API_KEY must be 1–128 letters, digits, _ or -")?;
    insert_default_key_tx(tx, master_key, Some(&token))?;
    Ok(true)
}

impl HarnessStore {
    /// Open (or initialize) the node tables in `data_dir/xgrass.db`.
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        Self::open_with_default_key(data_dir, None)
    }

    pub(crate) fn open_with_default_key(
        data_dir: &Path,
        default_key: Option<&std::ffi::OsStr>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir)
            .map_err(|error| format!("create data dir {}: {error}", data_dir.display()))?;
        let master_key = load_or_create_master_key(data_dir)?;
        let db_path = data_dir.join("xgrass.db");
        let mut conn = Connection::open(&db_path)
            .map_err(|error| format!("open node database {}: {error}", db_path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|error| format!("configure node database: {error}"))?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;");
        let harness_id = migrate_node_tables(&mut conn, &master_key, default_key)?;
        Ok(Self {
            conn: Mutex::new(conn),
            master_key,
            harness_id,
            master_key_path: master_key_path(data_dir),
        })
    }

    pub fn master_key_path(&self) -> &Path {
        &self.master_key_path
    }

    pub fn harness_id(&self) -> Result<String, String> {
        Ok(self.harness_id.clone())
    }

    /// Whether a node key id still exists and has not been revoked.
    pub fn key_is_active(&self, id: &str) -> bool {
        let Ok(conn) = self.conn.lock() else {
            return false;
        };
        conn.query_row(
            "SELECT revoked_at IS NULL FROM node_api_keys WHERE id = ?1",
            params![id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .ok()
        .flatten()
        .is_some_and(|active| active != 0)
    }

    pub fn revision(&self) -> Result<i64, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.query_row(
            "SELECT revision FROM harness_identity WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("read harness revision: {error}"))
    }

    pub fn list_keys(&self) -> Result<(i64, Vec<NodeKeyMeta>), String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let revision: i64 = conn
            .query_row(
                "SELECT revision FROM harness_identity WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("read harness revision: {error}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, created_at, revoked_at, last_used_at, is_default FROM node_api_keys ORDER BY created_at ASC, id ASC",
            )
            .map_err(|error| format!("prepare key list: {error}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(NodeKeyMeta {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    created_at: row.get(2)?,
                    revoked_at: row.get(3)?,
                    last_used_at: row.get(4)?,
                    is_default: row.get::<_, i64>(5)? != 0,
                })
            })
            .map_err(|error| format!("query key list: {error}"))?;
        let mut keys = Vec::new();
        for row in rows {
            keys.push(row.map_err(|error| format!("read key row: {error}"))?);
        }
        Ok((revision, keys))
    }

    /// Create an ordinary key. A `None` or whitespace-only `token` generates a
    /// random `xg_` token; otherwise the trimmed token must match
    /// [`parse_node_api_token`] and is stored case-sensitively as supplied.
    pub fn create_key(&self, name: &str, token: Option<&str>) -> Result<CreatedKey, String> {
        let name = normalize_key_name(name)?;
        let token = match token.map(str::trim).filter(|value| !value.is_empty()) {
            Some(raw) => parse_node_api_token(raw)?,
            None => random_token("xg_"),
        };
        let digest = token_digest(&token);
        let id = random_id("key_");
        let ciphertext = encrypt_token(&self.master_key, &id, &token)?;
        let now = now_utc();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let tx = conn
            .transaction()
            .map_err(|error| format!("begin create key: {error}"))?;
        tx.execute(
            "INSERT INTO node_api_keys (id, token_digest, token_ciphertext, name, created_at, revoked_at, last_used_at, is_default) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, 0)",
            params![&id, digest, ciphertext, &name, &now],
        )
        .map_err(|error| {
            if matches!(
                &error,
                rusqlite::Error::SqliteFailure(code, _)
                    if code.code == rusqlite::ErrorCode::ConstraintViolation
            ) && error.to_string().contains("UNIQUE")
            {
                "token_conflict: API key already exists".to_string()
            } else {
                format!("insert node key: {error}")
            }
        })?;
        tx.execute(
            "UPDATE harness_identity SET revision = revision + 1 WHERE singleton = 1",
            [],
        )
        .map_err(|error| format!("bump harness revision: {error}"))?;
        let revision: i64 = tx
            .query_row(
                "SELECT revision FROM harness_identity WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("read harness revision: {error}"))?;
        tx.commit()
            .map_err(|error| format!("commit create key: {error}"))?;
        Ok(CreatedKey {
            meta: NodeKeyMeta {
                id,
                name,
                created_at: now,
                revoked_at: None,
                last_used_at: None,
                is_default: false,
            },
            token,
            revision,
        })
    }

    pub fn rename_key(&self, id: &str, name: &str) -> Result<KeyChange, String> {
        let name = normalize_key_name(name)?;
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let tx = conn
            .transaction()
            .map_err(|error| format!("begin rename key: {error}"))?;
        let existing: Option<(String, Option<String>, String, Option<String>, i64)> = tx
            .query_row(
                "SELECT name, revoked_at, created_at, last_used_at, is_default FROM node_api_keys WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("read node key: {error}"))?;
        let Some((old_name, revoked_at, created_at, last_used_at, is_default)) = existing else {
            return Err("key_not_found: node key does not exist".into());
        };
        if revoked_at.is_some() {
            return Err("key_revoked: a revoked node key cannot be renamed".into());
        }
        if is_default != 0 {
            return Err("default_key_protected: the default node key cannot be renamed".into());
        }
        if old_name == name {
            let revision: i64 = tx
                .query_row(
                    "SELECT revision FROM harness_identity WHERE singleton = 1",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| format!("read harness revision: {error}"))?;
            tx.commit()
                .map_err(|error| format!("commit rename key: {error}"))?;
            return Ok(KeyChange {
                meta: NodeKeyMeta {
                    id: id.to_string(),
                    name,
                    created_at,
                    revoked_at,
                    last_used_at,
                    is_default: is_default != 0,
                },
                revision,
                changed: false,
            });
        }
        tx.execute(
            "UPDATE node_api_keys SET name = ?2 WHERE id = ?1",
            params![id, &name],
        )
        .map_err(|error| format!("rename node key: {error}"))?;
        tx.execute(
            "UPDATE harness_identity SET revision = revision + 1 WHERE singleton = 1",
            [],
        )
        .map_err(|error| format!("bump harness revision: {error}"))?;
        let revision: i64 = tx
            .query_row(
                "SELECT revision FROM harness_identity WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("read harness revision: {error}"))?;
        tx.commit()
            .map_err(|error| format!("commit rename key: {error}"))?;
        Ok(KeyChange {
            meta: NodeKeyMeta {
                id: id.to_string(),
                name,
                created_at,
                revoked_at,
                last_used_at,
                is_default: is_default != 0,
            },
            revision,
            changed: true,
        })
    }

    /// Idempotent soft revoke. Revoking an already revoked key returns the
    /// existing tombstone without bumping the revision.
    pub fn revoke_key(&self, id: &str) -> Result<KeyChange, String> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let tx = conn
            .transaction()
            .map_err(|error| format!("begin revoke key: {error}"))?;
        let existing: Option<(String, Option<String>, String, Option<String>, i64)> = tx
            .query_row(
                "SELECT name, revoked_at, created_at, last_used_at, is_default FROM node_api_keys WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("read node key: {error}"))?;
        let Some((name, revoked_at, created_at, last_used_at, is_default)) = existing else {
            return Err("key_not_found: node key does not exist".into());
        };
        if revoked_at.is_some() {
            let revision: i64 = tx
                .query_row(
                    "SELECT revision FROM harness_identity WHERE singleton = 1",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| format!("read harness revision: {error}"))?;
            tx.commit()
                .map_err(|error| format!("commit revoke key: {error}"))?;
            return Ok(KeyChange {
                meta: NodeKeyMeta {
                    id: id.to_string(),
                    name,
                    created_at,
                    revoked_at,
                    last_used_at,
                    is_default: is_default != 0,
                },
                revision,
                changed: false,
            });
        }
        if is_default != 0 {
            return Err("default_key_protected: the default node key cannot be revoked".into());
        }
        let now = now_utc();
        tx.execute(
            "UPDATE node_api_keys SET revoked_at = ?2 WHERE id = ?1",
            params![id, &now],
        )
        .map_err(|error| format!("revoke node key: {error}"))?;
        tx.execute(
            "UPDATE harness_identity SET revision = revision + 1 WHERE singleton = 1",
            [],
        )
        .map_err(|error| format!("bump harness revision: {error}"))?;
        let revision: i64 = tx
            .query_row(
                "SELECT revision FROM harness_identity WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("read harness revision: {error}"))?;
        tx.commit()
            .map_err(|error| format!("commit revoke key: {error}"))?;
        Ok(KeyChange {
            meta: NodeKeyMeta {
                id: id.to_string(),
                name,
                created_at,
                revoked_at: Some(now),
                last_used_at,
                is_default: is_default != 0,
            },
            revision,
            changed: true,
        })
    }

    /// Resolve a bearer token for authentication. Returns `None` when the
    /// digest is unknown or the key has been revoked.
    pub fn authenticate_api_token(&self, token: &str) -> Result<Option<(String, bool)>, String> {
        let digest = token_digest(token);
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let row: Option<(String, Option<String>, i64)> = conn
            .query_row(
                "SELECT id, revoked_at, is_default FROM node_api_keys WHERE token_digest = ?1",
                params![digest],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|error| format!("lookup node key: {error}"))?;
        match row {
            Some((id, revoked_at, is_default)) if revoked_at.is_none() => {
                Ok(Some((id, is_default != 0)))
            }
            _ => Ok(None),
        }
    }

    pub fn touch_key(&self, id: &str) {
        let Ok(conn) = self.conn.lock() else { return };
        let now = now_utc();
        let _ = conn.execute(
            "UPDATE node_api_keys SET last_used_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
            params![id, &now],
        );
    }

    pub fn token_for_ensure_key(&self) -> Result<String, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let (id, ciphertext): (String, String) = conn
            .query_row(
                "SELECT id, token_ciphertext FROM node_api_keys WHERE is_default = 1 AND revoked_at IS NULL",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|error| format!("select default node key: {error}"))?;
        decrypt_token(&self.master_key, &id, &ciphertext)
    }

    pub fn decrypt_key_token(&self, id: &str) -> Result<String, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let ciphertext: Option<String> = conn
            .query_row(
                "SELECT token_ciphertext FROM node_api_keys WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| format!("read node key ciphertext: {error}"))?;
        let Some(ciphertext) = ciphertext else {
            return Err("key_not_found: node key does not exist".into());
        };
        decrypt_token(&self.master_key, id, &ciphertext)
    }

    pub fn active_key_exists(&self) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM node_api_keys WHERE revoked_at IS NULL",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("count active node keys: {error}"))?;
        Ok(count > 0)
    }

    /// User-created keys only. The protected relay default (`is_default != 0`)
    /// is ignored so LAN/loopback stay open until someone adds an ordinary key.
    pub fn ordinary_key_exists(&self) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM node_api_keys WHERE is_default = 0 AND revoked_at IS NULL)",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("count ordinary node keys: {error}"))
    }

    /// Full snapshot for server sync: every key row including tombstones.
    pub fn sync_snapshot(&self) -> Result<(i64, Vec<SyncKey>), String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let revision: i64 = conn
            .query_row(
                "SELECT revision FROM harness_identity WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("read harness revision: {error}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, token_ciphertext, revoked_at FROM node_api_keys ORDER BY created_at ASC, id ASC",
            )
            .map_err(|error| format!("prepare sync snapshot: {error}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|error| format!("query sync snapshot: {error}"))?;
        let mut keys = Vec::new();
        for row in rows {
            let (id, name, ciphertext, revoked_at) =
                row.map_err(|error| format!("read sync key: {error}"))?;
            let token = if revoked_at.is_none() {
                Some(decrypt_token(&self.master_key, &id, &ciphertext)?)
            } else {
                None
            };
            keys.push(SyncKey {
                id,
                name,
                token,
                revoked_at,
            });
        }
        Ok((revision, keys))
    }

    pub fn sync_config(&self) -> Result<NodeSyncConfig, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let row: Option<(
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<String>,
            i64,
            Option<i64>,
            Option<String>,
            Option<String>,
            i64,
        )> = conn
            .query_row(
                "SELECT server_url, device_credential_ciphertext, harness_name, enrolled_at, last_synced_revision, last_sync_at, last_sync_error, last_health_ok, last_health_at, last_health_error, relay_enabled, relay_pending_enabled, relay_bound_server_url, relay_bound_harness_id, lan_enabled FROM node_sync_state WHERE singleton = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                        row.get(10)?,
                        row.get(11)?,
                        row.get(12)?,
                        row.get(13)?,
                        row.get(14)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("read sync config: {error}"))?;
        let Some((
            server_url,
            credential_ciphertext,
            harness_name,
            enrolled_at,
            last_synced_revision,
            last_sync_at,
            last_sync_error,
            last_health_ok,
            last_health_at,
            last_health_error,
            relay_enabled,
            relay_pending_enabled,
            relay_bound_server_url,
            relay_bound_harness_id,
            lan_enabled,
        )) = row
        else {
            return Ok(NodeSyncConfig::default());
        };
        let device_credential = match credential_ciphertext {
            Some(ciphertext) => Some(decrypt_with_aad(
                &self.master_key,
                b"xgrass-device-credential-v1",
                &ciphertext,
            )?),
            None => None,
        };
        Ok(NodeSyncConfig {
            server_url,
            harness_name,
            enrolled_at,
            last_synced_revision,
            last_sync_at,
            last_sync_error,
            last_health_ok: last_health_ok.map(|value| value != 0),
            last_health_at,
            last_health_error,
            relay_enabled: relay_enabled != 0,
            relay_pending_enabled: relay_pending_enabled.map(|value| value != 0),
            relay_bound_server_url,
            relay_bound_harness_id,
            lan_enabled: lan_enabled != 0,
            device_credential,
        })
    }

    /// Persist the local remote-access opt-in bound to the registered Server
    /// origin and harness id, along with a pending explicit toggle intent.
    pub fn set_relay_desired(
        &self,
        enabled: bool,
        server_url: &str,
        harness_id: &str,
        pending: Option<bool>,
    ) -> Result<(), String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "INSERT INTO node_sync_state (singleton, relay_enabled, relay_pending_enabled, relay_bound_server_url, relay_bound_harness_id) VALUES (1, ?1, ?2, ?3, ?4) ON CONFLICT(singleton) DO UPDATE SET relay_enabled = excluded.relay_enabled, relay_pending_enabled = excluded.relay_pending_enabled, relay_bound_server_url = excluded.relay_bound_server_url, relay_bound_harness_id = excluded.relay_bound_harness_id",
            params![
                if enabled { 1 } else { 0 },
                pending.map(|value| if value { 1 } else { 0 }),
                server_url,
                harness_id
            ],
        )
        .map_err(|error| format!("save relay desired state: {error}"))?;
        Ok(())
    }

    /// Persist only the local LAN discovery opt-in. Not synced with the
    /// Server account; survives restart.
    pub fn set_lan_enabled(&self, enabled: bool) -> Result<(), String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "INSERT INTO node_sync_state (singleton, lan_enabled) VALUES (1, ?1) ON CONFLICT(singleton) DO UPDATE SET lan_enabled = excluded.lan_enabled",
            params![if enabled { 1 } else { 0 }],
        )
        .map_err(|error| format!("save lan enabled state: {error}"))?;
        Ok(())
    }

    pub fn set_relay_pending(&self, pending: Option<bool>) -> Result<(), String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "UPDATE node_sync_state SET relay_pending_enabled = ?1 WHERE singleton = 1",
            params![pending.map(|value| if value { 1 } else { 0 })],
        )
        .map_err(|error| format!("save relay pending intent: {error}"))?;
        Ok(())
    }

    /// Legacy FRP flags never authorize the native relay or run old binaries.
    pub fn clear_legacy_frp_enabled(&self) -> Result<(), String> {
        Ok(())
    }

    pub fn save_enrollment(
        &self,
        server_url: &str,
        device_credential: &str,
        harness_name: &str,
    ) -> Result<(), String> {
        let ciphertext = encrypt_with_aad(
            &self.master_key,
            b"xgrass-device-credential-v1",
            device_credential,
        )?;
        let digest = token_digest(device_credential);
        let now = now_utc();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "INSERT INTO node_sync_state (singleton, server_url, device_credential_ciphertext, device_credential_digest, harness_name, enrolled_at, last_synced_revision, last_sync_at, last_sync_error, last_health_ok, last_health_at, last_health_error, relay_enabled, relay_pending_enabled, relay_bound_server_url, relay_bound_harness_id) VALUES (1, ?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, NULL, NULL, NULL, 0, NULL, NULL, NULL) ON CONFLICT(singleton) DO UPDATE SET server_url = excluded.server_url, device_credential_ciphertext = excluded.device_credential_ciphertext, device_credential_digest = excluded.device_credential_digest, harness_name = excluded.harness_name, enrolled_at = excluded.enrolled_at, last_synced_revision = NULL, last_sync_at = NULL, last_sync_error = NULL, last_health_ok = NULL, last_health_at = NULL, last_health_error = NULL, relay_enabled = 0, relay_pending_enabled = NULL, relay_bound_server_url = NULL, relay_bound_harness_id = NULL",
            params![server_url, ciphertext, digest, harness_name, now],
        )
        .map_err(|error| format!("save server enrollment: {error}"))?;
        Ok(())
    }

    /// Update only the friendly machine name reported during sync. Enrollment
    /// credentials and relay state are left untouched. The snapshot digest on
    /// the server includes this name, so a real change must bump `revision`.
    /// Fill an empty or legacy placeholder machine name with the computer name.
    /// Custom names are left untouched.
    pub fn ensure_default_harness_name(&self) -> Result<String, String> {
        let current = self.sync_config()?.harness_name;
        let effective = effective_harness_name(current.as_deref());
        if current.as_deref() == Some(effective.as_str()) {
            return Ok(effective);
        }
        self.set_harness_name(&effective)
    }

    pub fn set_harness_name(&self, name: &str) -> Result<String, String> {
        let name = normalize_harness_name(name)?;
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        let current: Option<String> = conn
            .query_row(
                "SELECT harness_name FROM node_sync_state WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| format!("read harness name: {error}"))?;
        if current.as_deref() == Some(name.as_str()) {
            return Ok(name);
        }
        let tx = conn
            .transaction()
            .map_err(|error| format!("begin rename harness: {error}"))?;
        tx.execute(
            "INSERT INTO node_sync_state (singleton, harness_name) VALUES (1, ?1) ON CONFLICT(singleton) DO UPDATE SET harness_name = excluded.harness_name",
            params![&name],
        )
        .map_err(|error| format!("save harness name: {error}"))?;
        bump_revision_tx(&tx)?;
        tx.commit()
            .map_err(|error| format!("commit rename harness: {error}"))?;
        Ok(name)
    }

    /// Advance the local snapshot revision so a later sync can overwrite a
    /// same-revision conflict on the server (the node is source of truth).
    pub fn bump_revision(&self) -> Result<i64, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        bump_revision_tx(&conn)
    }

    pub fn set_sync_result(
        &self,
        accepted_revision: Option<i64>,
        error: Option<&str>,
    ) -> Result<(), String> {
        let now = now_utc();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "UPDATE node_sync_state SET last_synced_revision = COALESCE(?1, last_synced_revision), last_sync_at = CASE WHEN ?1 IS NULL THEN last_sync_at ELSE ?2 END, last_sync_error = ?3 WHERE singleton = 1",
            params![accepted_revision, &now, error],
        )
        .map_err(|error| format!("save sync result: {error}"))?;
        Ok(())
    }

    pub fn set_health_result(&self, ok: bool, error: Option<&str>) -> Result<(), String> {
        let now = now_utc();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "node database lock poisoned")?;
        conn.execute(
            "UPDATE node_sync_state SET last_health_ok = ?1, last_health_at = ?2, last_health_error = ?3 WHERE singleton = 1",
            params![if ok { 1 } else { 0 }, &now, error],
        )
        .map_err(|error| format!("save health result: {error}"))?;
        Ok(())
    }

    pub fn sync_status_view(&self) -> Result<serde_json::Value, String> {
        let cfg = self.sync_config()?;
        Ok(serde_json::json!({
            "harness_id": self.harness_id()?,
            "revision": self.revision()?,
            "server_url": cfg.server_url,
            "harness_name": effective_harness_name(cfg.harness_name.as_deref()),
            "enrolled_at": cfg.enrolled_at,
            "enrolled": cfg.device_credential.is_some(),
            "last_synced_revision": cfg.last_synced_revision,
            "last_sync_at": cfg.last_sync_at,
            "last_sync_error": cfg.last_sync_error,
            "last_health_ok": cfg.last_health_ok,
            "last_health_at": cfg.last_health_at,
            "last_health_error": cfg.last_health_error,
            "relay_enabled": cfg.relay_enabled,
            "relay_pending_enabled": cfg.relay_pending_enabled,
            "relay_bound_server_url": cfg.relay_bound_server_url,
            "relay_bound_harness_id": cfg.relay_bound_harness_id,
            "lan_enabled": cfg.lan_enabled,
            "protocol_version": 1,
        }))
    }
}

fn bump_revision_tx(conn: &Connection) -> Result<i64, String> {
    conn.execute(
        "UPDATE harness_identity SET revision = revision + 1 WHERE singleton = 1",
        [],
    )
    .map_err(|error| format!("bump harness revision: {error}"))?;
    conn.query_row(
        "SELECT revision FROM harness_identity WHERE singleton = 1",
        [],
        |row| row.get(0),
    )
    .map_err(|error| format!("read harness revision: {error}"))
}

const LEGACY_DEFAULT_HARNESS_NAME: &str = "Xgrass Node";

/// Computer name used when the user has not set a machine name.
pub fn default_harness_name() -> String {
    match normalize_harness_name(&os_hostname()) {
        Ok(name) => name,
        Err(_) => LEGACY_DEFAULT_HARNESS_NAME.to_string(),
    }
}

pub fn is_placeholder_harness_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case(LEGACY_DEFAULT_HARNESS_NAME)
}

pub fn effective_harness_name(stored: Option<&str>) -> String {
    stored
        .map(str::trim)
        .filter(|value| !is_placeholder_harness_name(value))
        .map(str::to_string)
        .unwrap_or_else(default_harness_name)
}

fn os_hostname() -> String {
    sanitize_os_hostname(&read_os_hostname().unwrap_or_default())
}

fn sanitize_os_hostname(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('.');
    let without_local = trimmed
        .strip_suffix(".local")
        .or_else(|| trimmed.strip_suffix(".LOCAL"))
        .unwrap_or(trimmed);
    without_local.trim().to_string()
}

fn read_os_hostname() -> Option<String> {
    #[cfg(windows)]
    {
        std::env::var("COMPUTERNAME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }
    #[cfg(unix)]
    {
        std::env::var("HOSTNAME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(unix_gethostname)
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

#[cfg(unix)]
fn unix_gethostname() -> Option<String> {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..len].to_vec())
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn normalize_harness_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("invalid_name: machine name must not be empty".into());
    }
    if trimmed.chars().count() > 80 {
        return Err("invalid_name: machine name is limited to 80 characters".into());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("invalid_name: machine name must not contain control characters".into());
    }
    Ok(trimmed.to_string())
}

fn normalize_key_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("invalid_name: key name must not be empty".into());
    }
    if trimmed.chars().count() > 80 {
        return Err("invalid_name: key name is limited to 80 characters".into());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("invalid_name: key name must not contain control characters".into());
    }
    Ok(trimmed.to_string())
}

pub fn master_key_path(data_dir: &Path) -> PathBuf {
    if let Ok(value) = std::env::var("XGRASS_HARNESS_MASTER_KEY_FILE") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    data_dir.join("harness-master.key")
}

fn load_or_create_master_key(data_dir: &Path) -> Result<[u8; MASTER_KEY_BYTES], String> {
    let path = master_key_path(data_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create master key dir {}: {error}", parent.display()))?;
    }
    let mut file = match OpenOptions::new().read(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let key = random_bytes(MASTER_KEY_BYTES);
            let encoded = b64_std(&key);
            let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
            {
                let mut out = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&temp)
                    .map_err(|error| format!("create master key temp file: {error}"))?;
                out.write_all(encoded.as_bytes())
                    .and_then(|_| out.write_all(b"\n"))
                    .and_then(|_| out.sync_all())
                    .map_err(|error| format!("write master key: {error}"))?;
                restrict_permissions(&temp)?;
            }
            match std::fs::rename(&temp, &path) {
                Ok(()) => {}
                Err(error) => {
                    let _ = std::fs::remove_file(&temp);
                    // Another process could have created it concurrently, but
                    // the data-dir lock makes that a startup error anyway.
                    return Err(format!("install master key {}: {error}", path.display()));
                }
            }
            OpenOptions::new()
                .read(true)
                .open(&path)
                .map_err(|error| format!("open master key: {error}"))?
        }
        Err(error) => return Err(format!("open master key {}: {error}", path.display())),
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|error| format!("read master key: {error}"))?;
    let bytes = b64_std_decode(text.trim())
        .map_err(|error| format!("decode master key {}: {error}", path.display()))?;
    if bytes.len() != MASTER_KEY_BYTES {
        return Err(format!(
            "master key {} has {} bytes; expected {MASTER_KEY_BYTES}",
            path.display(),
            bytes.len()
        ));
    }
    let mut key = [0u8; MASTER_KEY_BYTES];
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn restrict_permissions(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("restrict master key permissions: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn encrypt_token(master_key: &[u8; 32], key_id: &str, token: &str) -> Result<String, String> {
    let aad = format!("xgrass-node-key-v1:{key_id}");
    encrypt_with_aad(master_key, aad.as_bytes(), token)
}

fn decrypt_token(master_key: &[u8; 32], key_id: &str, ciphertext: &str) -> Result<String, String> {
    let aad = format!("xgrass-node-key-v1:{key_id}");
    decrypt_with_aad(master_key, aad.as_bytes(), ciphertext)
}

fn encrypt_with_aad(master_key: &[u8; 32], aad: &[u8], plaintext: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|error| error.to_string())?;
    let nonce_bytes = random_bytes(12);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad,
            },
        )
        .map_err(|_| "encrypt secret failed".to_string())?;
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(b64_std(&out))
}

fn decrypt_with_aad(master_key: &[u8; 32], aad: &[u8], encoded: &str) -> Result<String, String> {
    let bytes = b64_std_decode(encoded)?;
    if bytes.len() < 12 + 16 {
        return Err("encrypted secret is truncated".into());
    }
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|error| error.to_string())?;
    let nonce = Nonce::from_slice(&bytes[..12]);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &bytes[12..],
                aad,
            },
        )
        .map_err(|_| "decrypt secret failed (master key mismatch?)".to_string())?;
    String::from_utf8(plaintext).map_err(|error| format!("decrypted secret is not UTF-8: {error}"))
}

/// Exclusive data-directory lock. The file handle is held for the process
/// lifetime and dropped on graceful shutdown; OS file locks release on crash.
pub struct DataDirLock {
    file: File,
    path: PathBuf,
}

impl DataDirLock {
    pub fn acquire(data_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir)
            .map_err(|error| format!("create data dir {}: {error}", data_dir.display()))?;
        let normalized = data_dir
            .canonicalize()
            .unwrap_or_else(|_| data_dir.to_path_buf());
        let path = normalized.join(".harness.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|error| format!("open data dir lock {}: {error}", path.display()))?;
        use fs4::fs_std::FileExt;
        match file.try_lock_exclusive() {
            Ok(true) => {
                let _ = file.set_len(0);
                let mut writer = &file;
                let _ = writeln!(writer, "pid={}", std::process::id());
                Ok(Self { file, path })
            }
            Ok(false) | Err(_) => Err(format!(
                "already_running: another xgrass-harness instance holds {}",
                normalized.display()
            )),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for DataDirLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        let _ = &self.path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_high_entropy_and_distinct() {
        let one = random_token("xg_");
        let two = random_token("xg_");
        assert!(one.starts_with("xg_"));
        assert_ne!(one, two);
        assert!(one.len() > 40);
        assert_ne!(token_digest(&one), token_digest(&two));
    }

    #[test]
    fn create_key_generates_when_token_is_omitted_or_blank() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        for token in [None, Some(""), Some("   \t\n")] {
            let created = store.create_key("Auto", token).unwrap();
            assert!(created.token.starts_with("xg_"));
            assert!(created.token.len() > 40);
            let (id, is_default) = store
                .authenticate_api_token(&created.token)
                .unwrap()
                .unwrap();
            assert_eq!(id, created.meta.id);
            assert!(!is_default);
        }
    }

    #[test]
    fn create_key_accepts_valid_custom_token_case_sensitively() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let token = format!("xg_{}AbC_-", "x".repeat(36));
        let created = store.create_key("Office", Some(&token)).unwrap();
        assert_eq!(created.token, token);
        assert_eq!(created.meta.name, "Office");
        assert!(!created.meta.is_default);
        let (id, is_default) = store.authenticate_api_token(&token).unwrap().unwrap();
        assert_eq!(id, created.meta.id);
        assert!(!is_default);
        let lower = token.to_ascii_lowercase();
        assert!(store.authenticate_api_token(&lower).unwrap().is_none());

        // Surrounding whitespace is trimmed before validation/storage.
        let trimmed = store.create_key("Trimmed", Some(&format!("  {token}\n")));
        assert!(matches!(trimmed, Err(error) if error.starts_with("token_conflict")));

        let short = store.create_key("Short", Some("Newline1")).unwrap();
        assert_eq!(short.token, "Newline1");
        assert_eq!(
            store
                .authenticate_api_token("Newline1")
                .unwrap()
                .unwrap()
                .0,
            short.meta.id
        );
    }

    #[test]
    fn create_key_rejects_invalid_custom_token_without_echoing_input() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let invalid_tokens = [
            "has space".to_string(),
            "密钥abc".to_string(),
            "abc@123".to_string(),
            "a".repeat(129),
        ];
        for raw in invalid_tokens {
            let error = store.create_key("Bad", Some(&raw)).err().unwrap();
            assert!(error.starts_with("invalid_token: "), "{error}");
            assert!(
                error.contains("1–128 letters, digits, _ or -"),
                "{error}"
            );
            assert!(!error.contains(&raw), "error echoed token: {error}");
        }
    }

    #[test]
    fn create_key_rejects_duplicate_token_and_keeps_original() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let token = format!("xg_{}", "z".repeat(43));
        let first = store.create_key("First", Some(&token)).unwrap();
        let revision = store.revision().unwrap();
        let error = store.create_key("Second", Some(&token)).unwrap_err();
        assert!(error.starts_with("token_conflict"));
        assert!(!error.contains(&token));
        assert_eq!(store.revision().unwrap(), revision);
        let (id, _) = store.authenticate_api_token(&token).unwrap().unwrap();
        assert_eq!(id, first.meta.id);
    }

    #[test]
    fn ordinary_key_exists_ignores_the_protected_relay_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        assert!(store.active_key_exists().unwrap());
        assert!(!store.ordinary_key_exists().unwrap());
        let created = store.create_key("Phone", None).unwrap();
        assert!(store.ordinary_key_exists().unwrap());
        store.revoke_key(&created.meta.id).unwrap();
        assert!(!store.ordinary_key_exists().unwrap());
        assert!(store.active_key_exists().unwrap());
    }

    #[test]
    fn create_key_keeps_name_validation_rules() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let token = format!("xg_{}", "n".repeat(43));
        for name in ["", "   ", "bad\nname", &"a".repeat(81)] {
            let error = store.create_key(name, Some(&token)).err().unwrap();
            assert!(error.starts_with("invalid_name"), "{error}");
        }
        let created = store
            .create_key(&format!("  {}  ", "a".repeat(80)), Some(&token))
            .unwrap();
        assert_eq!(created.meta.name.chars().count(), 80);
    }

    #[test]
    fn master_key_file_is_separate_and_ciphertext_is_reversible() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let key = [7u8; 32];
        let ciphertext = encrypt_token(&key, "key_demo", "xg_secret").unwrap();
        assert_ne!(ciphertext, "xg_secret");
        assert_eq!(
            decrypt_token(&key, "key_demo", &ciphertext).unwrap(),
            "xg_secret"
        );
        assert!(decrypt_token(&key, "key_other", &ciphertext).is_err());
        assert!(dir.path().join("harness-master.key").exists());
        let id = store.harness_id().unwrap();
        assert!(id.starts_with("h_"));
    }

    #[test]
    fn default_key_rename_is_protected_by_flag_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let token = store.token_for_ensure_key().unwrap();
        let (default_id, is_default) = store.authenticate_api_token(&token).unwrap().unwrap();
        assert!(is_default);
        let revision = store.revision().unwrap();
        assert!(store
            .rename_key(&default_id, "Renamed default")
            .unwrap_err()
            .starts_with("default_key_protected"));
        assert_eq!(store.revision().unwrap(), revision);
        let (_, keys) = store.list_keys().unwrap();
        let default_key = keys.iter().find(|key| key.id == default_id).unwrap();
        assert_ne!(default_key.name, "Renamed default");

        // An ordinary key called "Default" is unaffected by the protection.
        let ordinary = store.create_key("Default", None).unwrap();
        assert!(!ordinary.meta.is_default);
        let renamed = store.rename_key(&ordinary.meta.id, "Office").unwrap();
        assert!(renamed.changed);
        assert_eq!(renamed.meta.name, "Office");
        assert!(!renamed.meta.is_default);
    }

    #[test]
    fn default_key_is_seeded_only_on_first_successful_initialization() {
        let dir = tempfile::tempdir().unwrap();
        let open = |key: &str| HarnessStore::open_with_default_key(dir.path(), Some(key.as_ref()));
        for invalid in [
            "has space",
            "密钥abc",
            "abc@123",
            "xg_01234567890123456789012345678901 ",
        ] {
            let error = open(invalid).err().unwrap();
            assert!(error.contains("XGRASS_DEFAULT_API_KEY"));
            assert!(!error.contains(invalid));
        }
        let token = random_token("xg_");
        let store = open(&token).unwrap();
        let generated = store.token_for_ensure_key().unwrap();
        assert_ne!(generated, token);
        for key in [&generated, &token] {
            let (id, default) = store.authenticate_api_token(key).unwrap().unwrap();
            assert!(default);
            assert_eq!(&store.decrypt_key_token(&id).unwrap(), key);
            assert!(store
                .revoke_key(&id)
                .unwrap_err()
                .starts_with("default_key_protected"));
        }
        drop(store);

        let replacement = random_token("xg_");
        for key in [replacement.as_str(), "invalid", ""] {
            let store = open(key).unwrap();
            assert_eq!(store.token_for_ensure_key().unwrap(), generated);
            assert!(store.authenticate_api_token(&token).unwrap().is_some());
            let (_, keys) = store.list_keys().unwrap();
            assert_eq!(keys.len(), 2);
            assert!(keys.iter().all(|key| key.is_default));
            assert!(store
                .authenticate_api_token(&replacement)
                .unwrap()
                .is_none());
            assert_eq!(store.revision().unwrap(), 1);
        }
    }

    #[test]
    fn set_harness_name_rejects_empty_and_preserves_enrollment() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        store
            .save_enrollment("http://127.0.0.1:3100", "xgd_test_credential", "Old Name")
            .unwrap();
        store
            .set_relay_desired(true, "http://127.0.0.1:3100", "h_test", Some(true))
            .unwrap();

        for invalid in ["", "   ", "bad\nname"] {
            assert!(store
                .set_harness_name(invalid)
                .unwrap_err()
                .starts_with("invalid_name"));
        }
        let revision_before = store.revision().unwrap();
        assert_eq!(store.set_harness_name("  New Name  ").unwrap(), "New Name");
        assert_eq!(store.revision().unwrap(), revision_before + 1);
        assert_eq!(store.set_harness_name("New Name").unwrap(), "New Name");
        assert_eq!(store.revision().unwrap(), revision_before + 1);

        let config = store.sync_config().unwrap();
        assert_eq!(config.harness_name.as_deref(), Some("New Name"));
        assert_eq!(config.server_url.as_deref(), Some("http://127.0.0.1:3100"));
        assert_eq!(
            config.device_credential.as_deref(),
            Some("xgd_test_credential")
        );
        assert!(config.relay_enabled);
        assert_eq!(config.relay_pending_enabled, Some(true));
        assert_eq!(
            store.sync_status_view().unwrap()["harness_name"],
            "New Name"
        );
    }

    #[test]
    fn lan_enabled_persists_independently_of_enrollment() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        assert!(!store.sync_config().unwrap().lan_enabled);

        store.set_lan_enabled(true).unwrap();
        assert!(store.sync_config().unwrap().lan_enabled);

        store
            .save_enrollment("http://127.0.0.1:3100", "xgd_test_credential", "Office")
            .unwrap();
        let after_enroll = store.sync_config().unwrap();
        assert!(after_enroll.lan_enabled);
        assert_eq!(after_enroll.harness_name.as_deref(), Some("Office"));

        store.set_lan_enabled(false).unwrap();
        assert!(!store.sync_config().unwrap().lan_enabled);
    }

    #[test]
    fn default_harness_name_uses_computer_name() {
        let name = default_harness_name();
        assert!(!name.is_empty());
        assert!(name.chars().count() <= 80);
        assert!(!is_placeholder_harness_name("Office"));
        assert!(is_placeholder_harness_name(""));
        assert!(is_placeholder_harness_name("  Xgrass Node  "));
        assert_eq!(effective_harness_name(Some("Office")), "Office");
        assert_eq!(effective_harness_name(Some("Xgrass Node")), name);
        assert_eq!(sanitize_os_hostname(" MacBook-Pro.local. "), "MacBook-Pro");
    }

    #[test]
    fn ensure_default_harness_name_fills_placeholder_and_keeps_custom() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let hostname = default_harness_name();
        assert_eq!(store.ensure_default_harness_name().unwrap(), hostname);
        assert_eq!(
            store.sync_config().unwrap().harness_name.as_deref(),
            Some(hostname.as_str())
        );

        store.set_harness_name("Xgrass Node").unwrap();
        assert_eq!(store.ensure_default_harness_name().unwrap(), hostname);
        assert_eq!(
            store.sync_config().unwrap().harness_name.as_deref(),
            Some(hostname.as_str())
        );

        assert_eq!(store.set_harness_name("Office").unwrap(), "Office");
        assert_eq!(store.ensure_default_harness_name().unwrap(), "Office");
        assert_eq!(
            store.sync_config().unwrap().harness_name.as_deref(),
            Some("Office")
        );
    }

    #[test]
    fn existing_node_adds_configured_key_once_without_rotating_generated_key() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open(dir.path()).unwrap();
        let original = store.token_for_ensure_key().unwrap();
        let revision = store.revision().unwrap();
        let id = store.harness_id().unwrap();
        drop(store);
        let token = random_token("xg_");
        for _ in 0..2 {
            let store =
                HarnessStore::open_with_default_key(dir.path(), Some(token.as_ref())).unwrap();
            assert_eq!(store.harness_id().unwrap(), id);
            assert_eq!(store.revision().unwrap(), revision + 1);
            assert_eq!(store.token_for_ensure_key().unwrap(), original);
            let (key_id, default) = store.authenticate_api_token(&token).unwrap().unwrap();
            assert!(default);
            assert!(store
                .revoke_key(&key_id)
                .unwrap_err()
                .starts_with("default_key_protected"));
        }
    }

    #[test]
    fn empty_default_key_generates_a_random_token() {
        let dir = tempfile::tempdir().unwrap();
        let store = HarnessStore::open_with_default_key(dir.path(), Some("".as_ref())).unwrap();
        assert!(store.token_for_ensure_key().unwrap().starts_with("xg_"));
    }

    #[test]
    fn default_key_is_protected_and_legacy_revocations_get_a_fresh_key_once() {
        for with_device in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = HarnessStore::open(dir.path()).unwrap();
            let old = store.token_for_ensure_key().unwrap();
            let (id, default) = store.authenticate_api_token(&old).unwrap().unwrap();
            assert!(default);
            assert!(store
                .revoke_key(&id)
                .unwrap_err()
                .starts_with("default_key_protected"));
            assert_eq!(store.revision().unwrap(), 1);
            if with_device {
                store.create_key("Default", None).unwrap();
            }
            let revision = store.revision().unwrap();
            store
                .conn
                .lock()
                .unwrap()
                .execute(
                    "UPDATE node_api_keys SET revoked_at = ?1 WHERE id = ?2",
                    params![now_utc(), id],
                )
                .unwrap();
            drop(store);

            let store = HarnessStore::open(dir.path()).unwrap();
            let fresh = store.token_for_ensure_key().unwrap();
            assert!(store.authenticate_api_token(&old).unwrap().is_none());
            let (new_id, default) = store.authenticate_api_token(&fresh).unwrap().unwrap();
            assert!(default);
            assert_ne!(new_id, id);
            assert!(!store.revoke_key(&id).unwrap().changed);
            drop(store);

            let store = HarnessStore::open(dir.path()).unwrap();
            assert!(store.token_for_ensure_key().unwrap() == fresh);
            let (current, keys) = store.list_keys().unwrap();
            assert_eq!(current, revision + 1);
            assert_eq!(
                keys.iter()
                    .filter(|k| k.is_default && k.revoked_at.is_none())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn node_migration_preserves_existing_business_tables_across_two_upgrades() {
        let dir = tempfile::tempdir().unwrap();
        // Simulate an existing pre-host xgrass.db with settings, providers,
        // schedules and launch flags.
        {
            let conn = Connection::open(dir.path().join("xgrass.db")).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE schedules (id TEXT PRIMARY KEY, data TEXT NOT NULL);
                CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO settings VALUES ('provider', 'deepseek');
                INSERT INTO settings VALUES ('theme', 'dark');
                INSERT INTO settings VALUES ('providers', '[{\"id\":\"deepseek\"}]');
                INSERT INTO schedules VALUES ('sched-1', '{\"id\":\"sched-1\"}');
                INSERT INTO meta VALUES ('session_id', 'session-old');
                ",
            )
            .unwrap();
        }
        let first_id;
        {
            let store = HarnessStore::open(dir.path()).unwrap();
            first_id = store.harness_id().unwrap();
            let (revision, keys) = store.list_keys().unwrap();
            assert_eq!(revision, 1);
            assert_eq!(keys.len(), 1);
        }
        // Second open (second upgrade/start) keeps the same identity and
        // revision, and never duplicates business data.
        let store = HarnessStore::open(dir.path()).unwrap();
        assert_eq!(store.harness_id().unwrap(), first_id);
        let (revision, keys) = store.list_keys().unwrap();
        assert_eq!(revision, 1);
        assert_eq!(keys.len(), 1);
        assert_eq!(store.sync_config().unwrap().server_url, None);
        drop(store);
        let conn = Connection::open(dir.path().join("xgrass.db")).unwrap();
        let settings: Vec<(String, String)> = conn
            .prepare("SELECT key, value FROM settings ORDER BY key")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert_eq!(settings.len(), 3);
        assert!(settings
            .iter()
            .any(|(k, v)| k == "provider" && v == "deepseek"));
        assert!(settings.iter().any(|(k, v)| k == "theme" && v == "dark"));
        assert!(settings.iter().any(|(k, _)| k == "providers"));
        let schedule_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM schedules", [], |row| row.get(0))
            .unwrap();
        assert_eq!(schedule_count, 1);
        let session_id: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'session_id'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(session_id, "session-old");
    }

    #[test]
    fn data_dir_lock_rejects_second_instance() {
        let dir = tempfile::tempdir().unwrap();
        let first = DataDirLock::acquire(dir.path()).unwrap();
        let error = DataDirLock::acquire(dir.path()).err().unwrap();
        assert!(error.contains("already_running"));
        drop(first);
        let second = DataDirLock::acquire(dir.path()).unwrap();
        assert!(second.path().ends_with(".harness.lock"));
    }
}
