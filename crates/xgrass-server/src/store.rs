//! Server SQLite store: accounts, sessions, PATs, enrollment, harness sync and
//! claimed API keys. The database file and the encryption key file are kept
//! separate (`server.db` vs `server-master.key`).

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::frp::{FrpIssued, FrpServerConfig};

pub const SESSION_TTL_SECS: i64 = 30 * 24 * 60 * 60;
pub const PAT_DEFAULT_TTL_SECS: i64 = 30 * 24 * 60 * 60;

pub fn now_utc() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; len];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

pub fn random_token(prefix: &str) -> String {
    format!(
        "{prefix}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(32))
    )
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

pub fn random_id(prefix: &str) -> String {
    format!("{prefix}{}", hex_encode(&random_bytes(12)))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub email: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session_id: String,
    pub user_id: String,
    pub email: String,
    pub kind: String,
    pub scopes: Vec<String>,
    pub csrf_digest: Option<String>,
    pub expires_at: String,
    pub created_at: String,
}

impl AuthSession {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|item| item == scope)
    }
}

#[derive(Debug, Clone)]
pub struct HarnessRecord {
    pub id: String,
    pub name: String,
    pub last_revision: i64,
    pub last_seen: Option<String>,
    pub frp_endpoint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimedKey {
    pub id: String,
    pub name: String,
    pub harness_id: String,
    pub token: String,
    pub frp_endpoint: Option<String>,
    pub last_seen: Option<String>,
    pub local: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SyncKeyInput {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub accepted_revision: i64,
    pub idempotent: bool,
}

#[derive(Debug)]
pub enum EnrollError {
    InvalidCode,
    AlreadyEnrolled,
}

#[derive(Debug)]
pub enum SyncError {
    Forbidden,
    StaleRevision,
    RevisionConflict,
    TombstoneRevive,
    InvalidInput(String),
    TokenConflict,
    Store(String),
}

#[derive(Debug)]
pub enum ClaimError {
    NotFound,
    Conflict,
    Store(String),
}

pub struct ServerStore {
    conn: Mutex<Connection>,
    master_key: [u8; 32],
    master_key_path: PathBuf,
}

impl ServerStore {
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir)
            .map_err(|error| format!("create server data dir {}: {error}", data_dir.display()))?;
        let master_key_path = master_key_path(data_dir);
        let master_key = load_or_create_master_key(&master_key_path)?;
        let db_path = data_dir.join("server.db");
        let mut conn = Connection::open(&db_path)
            .map_err(|error| format!("open server database {}: {error}", db_path.display()))?;
        conn.busy_timeout(Duration::from_secs(10))
            .map_err(|error| format!("configure server database: {error}"))?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;");
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            master_key,
            master_key_path,
        })
    }

    pub fn master_key_path(&self) -> &Path {
        &self.master_key_path
    }

    // ------------------------------------------------------------- accounts

    pub fn create_user(&self, email: &str, password_hash: &str) -> Result<User, String> {
        let email = normalize_email(email)?;
        let id = random_id("usr_");
        let created_at = now_utc();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let result = conn.execute(
            "INSERT INTO users (id, email, password_hash, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![&id, &email, password_hash, &created_at],
        );
        match result {
            Ok(_) => Ok(User {
                id,
                email,
                created_at,
            }),
            Err(error) if error.to_string().to_lowercase().contains("unique") => {
                Err("email_taken: an account with this email already exists".into())
            }
            Err(error) => Err(format!("create user: {error}")),
        }
    }

    pub fn find_user_by_email(&self, email: &str) -> Result<Option<(User, String)>, String> {
        let email = email.trim().to_ascii_lowercase();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.query_row(
            "SELECT id, email, password_hash, created_at FROM users WHERE email = ?1 COLLATE NOCASE",
            params![email],
            |row| {
                Ok((
                    User {
                        id: row.get(0)?,
                        email: row.get(1)?,
                        created_at: row.get(3)?,
                    },
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|error| format!("lookup user: {error}"))
    }

    pub fn get_user(&self, id: &str) -> Result<Option<User>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.query_row(
            "SELECT id, email, created_at FROM users WHERE id = ?1",
            params![id],
            |row| {
                Ok(User {
                    id: row.get(0)?,
                    email: row.get(1)?,
                    created_at: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|error| format!("lookup user: {error}"))
    }

    pub fn create_session(
        &self,
        user_id: &str,
        kind: &str,
        name: Option<&str>,
        scopes: &[String],
        ttl_secs: i64,
        csrf_token: Option<&str>,
    ) -> Result<(String, String, String), String> {
        let id = random_id(if kind == "pat" { "pat_" } else { "ses_" });
        let raw = random_token(if kind == "pat" { "xp_" } else { "xs_" });
        let digest = token_digest(&raw);
        let now = chrono::Utc::now();
        let created_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let expires_at = (now + chrono::Duration::seconds(ttl_secs))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let csrf_digest = csrf_token.map(token_digest);
        let scope_text = scopes.join(",");
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.execute(
            "INSERT INTO sessions (id, user_id, token_digest, kind, name, scopes, csrf_digest, created_at, expires_at, revoked_at, last_used_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, NULL)",
            params![
                &id,
                user_id,
                digest,
                kind,
                name,
                scope_text,
                csrf_digest,
                created_at,
                expires_at
            ],
        )
        .map_err(|error| format!("create session: {error}"))?;
        Ok((raw, id, expires_at))
    }

    pub fn find_session(&self, token: &str) -> Result<Option<AuthSession>, String> {
        let digest = token_digest(token);
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let row: Option<AuthSession> = conn
            .query_row(
                "SELECT s.id, s.user_id, u.email, s.kind, s.scopes, s.csrf_digest, s.expires_at, s.created_at FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_digest = ?1 AND s.revoked_at IS NULL AND s.expires_at > ?2",
                params![digest, now_utc()],
                |row| {
                    let scopes_text: String = row.get(4)?;
                    Ok(AuthSession {
                        session_id: row.get(0)?,
                        user_id: row.get(1)?,
                        email: row.get(2)?,
                        kind: row.get(3)?,
                        scopes: scopes_text
                            .split(',')
                            .filter(|item| !item.is_empty())
                            .map(str::to_string)
                            .collect(),
                        csrf_digest: row.get(5)?,
                        expires_at: row.get(6)?,
                        created_at: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|error| format!("lookup session: {error}"))?;
        if let Some(session) = &row {
            let _ = conn.execute(
                "UPDATE sessions SET last_used_at = ?2 WHERE id = ?1",
                params![&session.session_id, now_utc()],
            );
        }
        Ok(row)
    }

    pub fn revoke_session(&self, user_id: &str, session_id: &str) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let changed = conn
            .execute(
                "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?3) WHERE id = ?1 AND user_id = ?2",
                params![session_id, user_id, now_utc()],
            )
            .map_err(|error| format!("revoke session: {error}"))?;
        Ok(changed > 0)
    }

    pub fn revoke_by_id_any_user(&self, session_id: &str) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let changed = conn
            .execute(
                "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?2) WHERE id = ?1",
                params![session_id, now_utc()],
            )
            .map_err(|error| format!("revoke session: {error}"))?;
        Ok(changed > 0)
    }

    pub fn revoke_pat(&self, user_id: &str, pat_id: &str) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let changed = conn
            .execute(
                "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?3) WHERE id = ?1 AND user_id = ?2 AND kind = 'pat'",
                params![pat_id, user_id, now_utc()],
            )
            .map_err(|error| format!("revoke PAT: {error}"))?;
        Ok(changed > 0)
    }

    pub fn list_pats(&self, user_id: &str) -> Result<Vec<serde_json::Value>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, scopes, created_at, expires_at, revoked_at, last_used_at FROM sessions WHERE user_id = ?1 AND kind = 'pat' ORDER BY created_at DESC, id DESC",
            )
            .map_err(|error| format!("list PATs: {error}"))?;
        let rows = stmt
            .query_map(params![user_id], |row| {
                let scopes_text: String = row.get(2)?;
                Ok(serde_json::json!({
                    "id": row.get::<_, String>(0)?,
                    "name": row.get::<_, Option<String>>(1)?,
                    "scopes": scopes_text.split(',').filter(|v| !v.is_empty()).collect::<Vec<_>>(),
                    "created_at": row.get::<_, String>(3)?,
                    "expires_at": row.get::<_, String>(4)?,
                    "revoked_at": row.get::<_, Option<String>>(5)?,
                    "last_used_at": row.get::<_, Option<String>>(6)?,
                }))
            })
            .map_err(|error| format!("list PATs: {error}"))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|error| format!("read PAT: {error}"))?);
        }
        Ok(out)
    }

    // ---------------------------------------------------------- enrollment

    pub fn issue_enroll_code(&self, ttl_secs: i64) -> Result<(String, String), String> {
        let code = random_token("xe_");
        let digest = token_digest(&code);
        let id = random_id("enr_");
        let now = chrono::Utc::now();
        let created_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let expires_at = (now + chrono::Duration::seconds(ttl_secs))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.execute(
            "INSERT INTO enroll_codes (id, code_digest, created_at, expires_at, used_at, harness_id) VALUES (?1, ?2, ?3, ?4, NULL, NULL)",
            params![id, digest, created_at, expires_at],
        )
        .map_err(|error| format!("issue enroll code: {error}"))?;
        Ok((code, expires_at))
    }

    pub fn enroll_harness(
        &self,
        harness_id: &str,
        name: &str,
        enroll_code: &str,
    ) -> Result<(HarnessRecord, String), EnrollError> {
        validate_harness_id(harness_id).map_err(|_| EnrollError::InvalidCode)?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(EnrollError::InvalidCode);
        }
        let digest = token_digest(enroll_code.trim());
        let device_credential = random_token("xgd_");
        let credential_digest = token_digest(&device_credential);
        let now = now_utc();
        let mut conn = self.conn.lock().map_err(|_| EnrollError::InvalidCode)?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| EnrollError::InvalidCode)?;
        let existing_harness: Option<String> = tx
            .query_row(
                "SELECT id FROM harnesses WHERE id = ?1",
                params![harness_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| EnrollError::InvalidCode)?;
        if existing_harness.is_some() {
            return Err(EnrollError::AlreadyEnrolled);
        }
        let code_id: Option<String> = tx
            .query_row(
                "SELECT id FROM enroll_codes WHERE code_digest = ?1 AND used_at IS NULL AND expires_at > ?2",
                params![digest, now],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| EnrollError::InvalidCode)?;
        let Some(code_id) = code_id else {
            return Err(EnrollError::InvalidCode);
        };
        tx.execute(
            "UPDATE enroll_codes SET used_at = ?2, harness_id = ?3 WHERE id = ?1 AND used_at IS NULL",
            params![code_id, now, harness_id],
        )
        .map_err(|_| EnrollError::InvalidCode)?;
        tx.execute(
            "INSERT INTO harnesses (id, name, device_credential_digest, last_revision, last_seen, frp_endpoint, last_snapshot_digest, created_at) VALUES (?1, ?2, ?3, 0, NULL, NULL, NULL, ?4)",
            params![harness_id, name, credential_digest, now],
        )
        .map_err(|_| EnrollError::InvalidCode)?;
        tx.commit().map_err(|_| EnrollError::InvalidCode)?;
        Ok((
            HarnessRecord {
                id: harness_id.to_string(),
                name: name.to_string(),
                last_revision: 0,
                last_seen: None,
                frp_endpoint: None,
            },
            device_credential,
        ))
    }

    pub fn authenticate_harness(
        &self,
        device_credential: &str,
    ) -> Result<Option<HarnessRecord>, String> {
        let digest = token_digest(device_credential);
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.query_row(
            "SELECT id, name, last_revision, last_seen, frp_endpoint FROM harnesses WHERE device_credential_digest = ?1",
            params![digest],
            |row| {
                Ok(HarnessRecord {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    last_revision: row.get(2)?,
                    last_seen: row.get(3)?,
                    frp_endpoint: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|error| format!("lookup harness: {error}"))
    }

    // ---------------------------------------------------------------- sync

    pub fn sync_harness(
        &self,
        credential_harness: &HarnessRecord,
        body_harness_id: &str,
        name: &str,
        revision: i64,
        keys: &[SyncKeyInput],
    ) -> Result<SyncOutcome, SyncError> {
        if credential_harness.id != body_harness_id {
            return Err(SyncError::Forbidden);
        }
        if revision < 0 {
            return Err(SyncError::InvalidInput(
                "revision must be non-negative".into(),
            ));
        }
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(SyncError::InvalidInput("invalid harness name".into()));
        }
        let mut normalized: Vec<SyncKeyInput> = Vec::with_capacity(keys.len());
        let mut seen = std::collections::HashSet::new();
        for key in keys {
            if key.id.trim().is_empty() || key.id.len() > 128 {
                return Err(SyncError::InvalidInput("invalid key id".into()));
            }
            if key.name.trim().is_empty() || key.name.chars().count() > 80 {
                return Err(SyncError::InvalidInput("invalid key name".into()));
            }
            if !seen.insert(key.id.clone()) {
                return Err(SyncError::InvalidInput("duplicate key id".into()));
            }
            if key.revoked_at.is_none() {
                match key.token.as_deref() {
                    Some(token) if !token.trim().is_empty() => {}
                    _ => {
                        return Err(SyncError::InvalidInput(
                            "active keys in a snapshot require a token".into(),
                        ))
                    }
                }
            }
            normalized.push(SyncKeyInput {
                id: key.id.clone(),
                name: key.name.trim().to_string(),
                token: if key.revoked_at.is_none() {
                    key.token.clone()
                } else {
                    None
                },
                revoked_at: key.revoked_at.clone(),
            });
        }
        normalized.sort_by(|a, b| a.id.cmp(&b.id));
        let snapshot_digest = snapshot_digest(name, &normalized);
        let now = now_utc();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| SyncError::Store("db lock".into()))?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| SyncError::Store(format!("begin sync: {error}")))?;
        let current: Option<(i64, Option<String>)> = tx
            .query_row(
                "SELECT last_revision, last_snapshot_digest FROM harnesses WHERE id = ?1",
                params![&credential_harness.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| SyncError::Store(format!("read harness revision: {error}")))?;
        let Some((current_revision, current_digest)) = current else {
            return Err(SyncError::Forbidden);
        };
        if revision < current_revision {
            return Err(SyncError::StaleRevision);
        }
        if revision == current_revision {
            if current_digest.as_deref() == Some(snapshot_digest.as_str()) {
                tx.execute(
                    "UPDATE harnesses SET last_seen = ?2, name = ?3 WHERE id = ?1",
                    params![&credential_harness.id, &now, name],
                )
                .map_err(|error| SyncError::Store(format!("update heartbeat: {error}")))?;
                tx.commit()
                    .map_err(|error| SyncError::Store(format!("commit heartbeat: {error}")))?;
                return Ok(SyncOutcome {
                    accepted_revision: revision,
                    idempotent: true,
                });
            }
            return Err(SyncError::RevisionConflict);
        }

        // Existing rows for this harness.
        let mut existing: HashMap<String, (String, Option<String>, Option<String>)> =
            HashMap::new();
        {
            let mut stmt = tx
                .prepare("SELECT key_id, name, revoked_at, token_digest FROM api_keys WHERE harness_id = ?1")
                .map_err(|error| SyncError::Store(format!("prepare keys: {error}")))?;
            let rows = stmt
                .query_map(params![&credential_harness.id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                })
                .map_err(|error| SyncError::Store(format!("query keys: {error}")))?;
            for row in rows {
                let (id, key_name, revoked_at, token_digest) =
                    row.map_err(|error| SyncError::Store(format!("read key: {error}")))?;
                existing.insert(id, (key_name, revoked_at, token_digest));
            }
        }
        let present: std::collections::HashSet<String> =
            normalized.iter().map(|key| key.id.clone()).collect();

        for key in &normalized {
            let previous = existing.get(&key.id).cloned();
            match (previous, key.revoked_at.clone()) {
                // Tombstones can never be revived.
                (Some((_, Some(_), _)), None) => {
                    return Err(SyncError::TombstoneRevive);
                }
                (Some((_, Some(_), _)), Some(_)) => {
                    // Already revoked: keep the original tombstone, never
                    // accept a new token for it.
                }
                (Some((_, None, _)), Some(revoked_at)) => {
                    tx.execute(
                        "UPDATE api_keys SET name = ?3, revoked_at = ?4, token_ciphertext = NULL, updated_at = ?5 WHERE harness_id = ?1 AND key_id = ?2",
                        params![
                            &credential_harness.id,
                            &key.id,
                            &key.name,
                            revoked_at,
                            &now
                        ],
                    )
                    .map_err(|error| SyncError::Store(format!("revoke key: {error}")))?;
                }
                (Some((_, None, _)), None) => {
                    let token = key
                        .token
                        .as_deref()
                        .ok_or_else(|| SyncError::InvalidInput("missing token".into()))?;
                    let digest = token_digest(token);
                    ensure_token_free(&tx, &digest, &credential_harness.id, &key.id)?;
                    let ciphertext = encrypt_server_secret(
                        &self.master_key,
                        key_aad(&credential_harness.id, &key.id),
                        token,
                    )
                    .map_err(SyncError::Store)?;
                    tx.execute(
                        "UPDATE api_keys SET name = ?3, token_digest = ?4, token_ciphertext = ?5, updated_at = ?6 WHERE harness_id = ?1 AND key_id = ?2",
                        params![
                            &credential_harness.id,
                            &key.id,
                            &key.name,
                            digest,
                            ciphertext,
                            &now
                        ],
                    )
                    .map_err(|error| SyncError::Store(format!("update key: {error}")))?;
                }
                (None, Some(revoked_at)) => {
                    tx.execute(
                        "INSERT INTO api_keys (harness_id, key_id, token_digest, token_ciphertext, name, account_id, revoked_at, updated_at) VALUES (?1, ?2, NULL, NULL, ?3, NULL, ?4, ?5)",
                        params![
                            &credential_harness.id,
                            &key.id,
                            &key.name,
                            revoked_at,
                            &now
                        ],
                    )
                    .map_err(|error| SyncError::Store(format!("insert tombstone: {error}")))?;
                }
                (None, None) => {
                    let token = key
                        .token
                        .as_deref()
                        .ok_or_else(|| SyncError::InvalidInput("missing token".into()))?;
                    let digest = token_digest(token);
                    ensure_token_free(&tx, &digest, &credential_harness.id, &key.id)?;
                    let ciphertext = encrypt_server_secret(
                        &self.master_key,
                        key_aad(&credential_harness.id, &key.id),
                        token,
                    )
                    .map_err(SyncError::Store)?;
                    tx.execute(
                        "INSERT INTO api_keys (harness_id, key_id, token_digest, token_ciphertext, name, account_id, revoked_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6)",
                        params![
                            &credential_harness.id,
                            &key.id,
                            digest,
                            ciphertext,
                            &key.name,
                            &now
                        ],
                    )
                    .map_err(|error| SyncError::Store(format!("insert key: {error}")))?;
                }
            }
        }
        // Missing keys in the full snapshot become revoked.
        for (id, (_name, revoked_at, _digest)) in existing {
            if !present.contains(&id) && revoked_at.is_none() {
                tx.execute(
                    "UPDATE api_keys SET revoked_at = ?3, token_ciphertext = NULL, updated_at = ?3 WHERE harness_id = ?1 AND key_id = ?2",
                    params![&credential_harness.id, &id, &now],
                )
                .map_err(|error| SyncError::Store(format!("revoke missing key: {error}")))?;
            }
        }
        tx.execute(
            "UPDATE harnesses SET name = ?2, last_revision = ?3, last_seen = ?4, last_snapshot_digest = ?5 WHERE id = ?1",
            params![
                &credential_harness.id,
                name,
                revision,
                &now,
                snapshot_digest
            ],
        )
        .map_err(|error| SyncError::Store(format!("update harness: {error}")))?;
        tx.commit()
            .map_err(|error| SyncError::Store(format!("commit sync: {error}")))?;
        Ok(SyncOutcome {
            accepted_revision: revision,
            idempotent: false,
        })
    }

    // --------------------------------------------------------------- claim

    pub fn claim_key(&self, user_id: &str, api_key: &str) -> Result<ClaimedKey, ClaimError> {
        let digest = token_digest(api_key.trim());
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| ClaimError::Store("db lock".into()))?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| ClaimError::Store(format!("begin claim: {error}")))?;
        let row: Option<(String, String, Option<String>, Option<String>, String, String)> = tx
            .query_row(
                "SELECT k.harness_id, k.key_id, k.revoked_at, k.account_id, k.name, h.last_seen FROM api_keys k JOIN harnesses h ON h.id = k.harness_id WHERE k.token_digest = ?1",
                params![digest],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    ))
                },
            )
            .optional()
            .map_err(|error| ClaimError::Store(format!("lookup key: {error}")))?;
        let Some((harness_id, key_id, revoked_at, account_id, _name, _last_seen)) = row else {
            return Err(ClaimError::NotFound);
        };
        if revoked_at.is_some() {
            return Err(ClaimError::NotFound);
        }
        match account_id.as_deref() {
            Some(owner) if owner != user_id => return Err(ClaimError::Conflict),
            Some(_) => {}
            None => {
                let changed = tx
                    .execute(
                        "UPDATE api_keys SET account_id = ?3 WHERE harness_id = ?1 AND key_id = ?2 AND revoked_at IS NULL AND account_id IS NULL",
                        params![&harness_id, &key_id, user_id],
                    )
                    .map_err(|error| ClaimError::Store(format!("claim update: {error}")))?;
                if changed == 0 {
                    return Err(ClaimError::Conflict);
                }
            }
        }
        tx.commit()
            .map_err(|error| ClaimError::Store(format!("commit claim: {error}")))?;
        drop(conn);
        self.load_claimed_key(&harness_id, &key_id, user_id)
            .map_err(ClaimError::Store)?
            .ok_or(ClaimError::NotFound)
    }

    pub fn list_user_keys(&self, user_id: &str) -> Result<Vec<ClaimedKey>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let mut stmt = conn
            .prepare(
                "SELECT k.harness_id, k.key_id FROM api_keys k WHERE k.account_id = ?1 AND k.revoked_at IS NULL ORDER BY k.name COLLATE NOCASE, k.key_id",
            )
            .map_err(|error| format!("list keys: {error}"))?;
        let rows = stmt
            .query_map(params![user_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| format!("list keys: {error}"))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(|error| format!("read key row: {error}"))?);
        }
        drop(stmt);
        drop(conn);
        let mut out = Vec::new();
        for (harness_id, key_id) in ids {
            if let Some(key) = self.load_claimed_key(&harness_id, &key_id, user_id)? {
                out.push(key);
            }
        }
        Ok(out)
    }

    fn load_claimed_key(
        &self,
        harness_id: &str,
        key_id: &str,
        user_id: &str,
    ) -> Result<Option<ClaimedKey>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let row: Option<(
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = conn
            .query_row(
                "SELECT k.name, k.token_ciphertext, k.revoked_at, k.account_id, h.last_seen, h.frp_endpoint FROM api_keys k JOIN harnesses h ON h.id = k.harness_id WHERE k.harness_id = ?1 AND k.key_id = ?2",
                params![harness_id, key_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| format!("load key: {error}"))?;
        let Some((name, ciphertext, revoked_at, account_id, last_seen, frp_endpoint)) = row else {
            return Ok(None);
        };
        if revoked_at.is_some() || account_id.as_deref() != Some(user_id) {
            return Ok(None);
        }
        let Some(ciphertext) = ciphertext else {
            return Ok(None);
        };
        let token =
            decrypt_server_secret(&self.master_key, key_aad(harness_id, key_id), &ciphertext)?;
        Ok(Some(ClaimedKey {
            id: key_id.to_string(),
            name,
            harness_id: harness_id.to_string(),
            token,
            frp_endpoint,
            last_seen,
            local: false,
        }))
    }

    // ----------------------------------------------------------------- FRP

    pub fn issue_frp(
        &self,
        harness_id: &str,
        config: &FrpServerConfig,
    ) -> Result<Option<FrpIssued>, String> {
        if !config.enabled {
            if let Ok(conn) = self.conn.lock() {
                let _ = conn.execute(
                    "UPDATE harnesses SET frp_endpoint = NULL WHERE id = ?1",
                    params![harness_id],
                );
            }
            return Ok(None);
        }
        let Some(addr) = config.frps_addr.as_deref() else {
            return Ok(None);
        };
        let Some(suffix) = config.node_domain_suffix.as_deref() else {
            return Ok(None);
        };
        if addr.trim().is_empty() || suffix.trim().is_empty() {
            return Ok(None);
        }
        let proxy_name = format!(
            "xgrass-{}",
            harness_id
                .strip_prefix("h_")
                .unwrap_or(harness_id)
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .take(24)
                .collect::<String>()
        );
        let endpoint = format!(
            "{}://{}.{}",
            config.public_scheme.trim_end_matches("://"),
            proxy_name,
            suffix.trim().trim_start_matches('.')
        );
        let now = chrono::Utc::now();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let existing: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT proxy_name, expires_at FROM harness_frp WHERE harness_id = ?1",
                params![harness_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| format!("read harness FRP: {error}"))?;
        let reusable = existing.as_ref().is_some_and(|(name, expires)| {
            name == &proxy_name
                && expires
                    .as_deref()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .is_some_and(|dt| {
                        dt.with_timezone(&chrono::Utc) > now + chrono::Duration::hours(1)
                    })
        });
        let (credential, expires_at, ciphertext, digest) = if reusable {
            let (cipher, expires) = conn
                .query_row(
                    "SELECT credential_ciphertext, expires_at FROM harness_frp WHERE harness_id = ?1",
                    params![harness_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .map_err(|error| format!("read FRP credential: {error}"))?;
            let raw =
                decrypt_server_secret(&self.master_key, b"xgrass-frp-credential-v1", &cipher)?;
            let digest = token_digest(&raw);
            (raw, expires, cipher, digest)
        } else {
            let raw = random_token("xfrp_");
            let cipher =
                encrypt_server_secret(&self.master_key, b"xgrass-frp-credential-v1", &raw)?;
            let digest = token_digest(&raw);
            let expires = (now + chrono::Duration::hours(24))
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
            (raw, expires, cipher, digest)
        };
        conn.execute(
            "INSERT INTO harness_frp (harness_id, proxy_name, credential_digest, credential_ciphertext, expires_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(harness_id) DO UPDATE SET proxy_name = excluded.proxy_name, credential_digest = excluded.credential_digest, credential_ciphertext = excluded.credential_ciphertext, expires_at = excluded.expires_at, updated_at = excluded.updated_at",
            params![harness_id, &proxy_name, digest, ciphertext, &expires_at, now_utc()],
        )
        .map_err(|error| format!("save FRP credential: {error}"))?;
        conn.execute(
            "UPDATE harnesses SET frp_endpoint = ?2 WHERE id = ?1",
            params![harness_id, &endpoint],
        )
        .map_err(|error| format!("save FRP endpoint: {error}"))?;
        Ok(Some(FrpIssued {
            frps_addr: addr.to_string(),
            endpoint,
            proxy_name,
            credential,
            expires_at,
        }))
    }

    pub fn frp_login_allowed(&self, proxy_name: &str, credential: &str) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT credential_digest, expires_at FROM harness_frp WHERE proxy_name = ?1",
                params![proxy_name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| format!("lookup FRP credential: {error}"))?;
        let Some((digest, expires_at)) = row else {
            return Ok(false);
        };
        let not_expired = chrono::DateTime::parse_from_rfc3339(&expires_at)
            .map(|dt| dt.with_timezone(&chrono::Utc) > chrono::Utc::now())
            .unwrap_or(false);
        Ok(not_expired && token_digest(credential) == digest)
    }

    pub fn frp_proxy_owner(&self, proxy_name: &str) -> Result<Option<String>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "server database lock poisoned")?;
        conn.query_row(
            "SELECT harness_id FROM harness_frp WHERE proxy_name = ?1",
            params![proxy_name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("lookup FRP proxy owner: {error}"))
    }
}

fn ensure_token_free(
    tx: &rusqlite::Transaction<'_>,
    digest: &str,
    harness_id: &str,
    key_id: &str,
) -> Result<(), SyncError> {
    let owner: Option<(String, String)> = tx
        .query_row(
            "SELECT harness_id, key_id FROM api_keys WHERE token_digest = ?1",
            params![digest],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|error| SyncError::Store(format!("check token digest: {error}")))?;
    match owner {
        Some((owner_harness, owner_key)) if owner_harness != harness_id || owner_key != key_id => {
            Err(SyncError::TokenConflict)
        }
        _ => Ok(()),
    }
}

fn snapshot_digest(name: &str, keys: &[SyncKeyInput]) -> String {
    let normalized: Vec<serde_json::Value> = keys
        .iter()
        .map(|key| {
            let token_hash = key.token.as_deref().map(token_digest).unwrap_or_default();
            serde_json::json!([key.id, key.name, key.revoked_at, token_hash])
        })
        .collect();
    let text = serde_json::json!([name, normalized]).to_string();
    token_digest(&text)
}

pub fn normalize_email_public(email: &str) -> Result<String, String> {
    normalize_email(email)
}

fn normalize_email(email: &str) -> Result<String, String> {
    let email = email.trim().to_ascii_lowercase();
    let mut parts = email.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some()
        || local.is_empty()
        || domain.is_empty()
        || !domain.contains('.')
        || email.len() > 254
        || email.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("invalid_email: enter a valid email address".into());
    }
    Ok(email)
}

fn validate_harness_id(id: &str) -> Result<(), String> {
    if id.len() < 3
        || id.len() > 128
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("invalid harness id".into());
    }
    Ok(())
}

fn key_aad(harness_id: &str, key_id: &str) -> String {
    format!("xgrass-server-key-v1:{harness_id}:{key_id}")
}

fn master_key_path(data_dir: &Path) -> PathBuf {
    if let Ok(value) = std::env::var("XGRASS_SERVER_MASTER_KEY_FILE") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    data_dir.join("server-master.key")
}

fn load_or_create_master_key(path: &Path) -> Result<[u8; 32], String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create master key dir {}: {error}", parent.display()))?;
    }
    if path.exists() {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("read server master key: {error}"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim().as_bytes())
            .map_err(|error| format!("decode server master key: {error}"))?;
        if bytes.len() != 32 {
            return Err(format!(
                "server master key {} has {} bytes; expected 32",
                path.display(),
                bytes.len()
            ));
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return Ok(key);
    }
    let key = random_bytes(32);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&key);
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .map_err(|error| format!("create server master key temp: {error}"))?;
        file.write_all(encoded.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|error| format!("write server master key: {error}"))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&temp, path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("install server master key: {error}")
    })?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&key);
    Ok(out)
}

fn encrypt_server_secret(
    master_key: &[u8; 32],
    aad: impl AsRef<[u8]>,
    plaintext: &str,
) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|error| error.to_string())?;
    let nonce_bytes = random_bytes(12);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad: aad.as_ref(),
            },
        )
        .map_err(|_| "encrypt server secret failed".to_string())?;
    let mut out = Vec::with_capacity(12 + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(base64::engine::general_purpose::STANDARD.encode(out))
}

fn decrypt_server_secret(
    master_key: &[u8; 32],
    aad: impl AsRef<[u8]>,
    encoded: &str,
) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .map_err(|error| format!("decode server secret: {error}"))?;
    if bytes.len() < 28 {
        return Err("encrypted server secret is truncated".into());
    }
    let cipher = Aes256Gcm::new_from_slice(master_key).map_err(|error| error.to_string())?;
    let nonce = Nonce::from_slice(&bytes[..12]);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &bytes[12..],
                aad: aad.as_ref(),
            },
        )
        .map_err(|_| "decrypt server secret failed".to_string())?;
    String::from_utf8(plaintext).map_err(|error| error.to_string())
}

fn migrate(conn: &mut Connection) -> Result<(), String> {
    let tx = conn
        .transaction()
        .map_err(|error| format!("begin server migration: {error}"))?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            email TEXT NOT NULL UNIQUE COLLATE NOCASE,
            password_hash TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            token_digest TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL DEFAULT 'session',
            name TEXT,
            scopes TEXT NOT NULL DEFAULT '',
            csrf_digest TEXT,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            revoked_at TEXT,
            last_used_at TEXT
        );
        CREATE TABLE IF NOT EXISTS harnesses (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            device_credential_digest TEXT NOT NULL UNIQUE,
            last_revision INTEGER NOT NULL DEFAULT 0,
            last_seen TEXT,
            frp_endpoint TEXT,
            last_snapshot_digest TEXT,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS api_keys (
            harness_id TEXT NOT NULL REFERENCES harnesses(id) ON DELETE CASCADE,
            key_id TEXT NOT NULL,
            token_digest TEXT UNIQUE,
            token_ciphertext TEXT,
            name TEXT NOT NULL,
            account_id TEXT REFERENCES users(id) ON DELETE SET NULL,
            revoked_at TEXT,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (harness_id, key_id)
        );
        CREATE TABLE IF NOT EXISTS enroll_codes (
            id TEXT PRIMARY KEY,
            code_digest TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            used_at TEXT,
            harness_id TEXT
        );
        CREATE TABLE IF NOT EXISTS harness_frp (
            harness_id TEXT PRIMARY KEY REFERENCES harnesses(id) ON DELETE CASCADE,
            proxy_name TEXT NOT NULL UNIQUE,
            credential_digest TEXT NOT NULL,
            credential_ciphertext TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        ",
    )
    .map_err(|error| format!("create server tables: {error}"))?;
    tx.commit()
        .map_err(|error| format!("commit server migration: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_master_key_and_db_are_separate_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::open(dir.path()).unwrap();
        assert!(dir.path().join("server.db").exists());
        assert!(dir.path().join("server-master.key").exists());
        assert_eq!(
            store.master_key_path(),
            dir.path().join("server-master.key")
        );
    }

    #[test]
    fn enroll_code_is_one_time_and_expired_or_reused_codes_fail() {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::open(dir.path()).unwrap();
        let (code, _expires) = store.issue_enroll_code(60).unwrap();
        let (harness, credential) = store
            .enroll_harness("h_test_enroll_1", "Node", &code)
            .unwrap();
        assert_eq!(harness.id, "h_test_enroll_1");
        assert!(credential.starts_with("xgd_"));
        // Reusing the same code (even with a fresh harness id) fails.
        assert!(matches!(
            store.enroll_harness("h_test_enroll_2", "Node2", &code),
            Err(EnrollError::InvalidCode)
        ));
        // Re-binding an existing harness id with a fresh code fails.
        let (code2, _) = store.issue_enroll_code(60).unwrap();
        assert!(matches!(
            store.enroll_harness("h_test_enroll_1", "Node", &code2),
            Err(EnrollError::AlreadyEnrolled)
        ));
    }

    #[test]
    fn sync_enforces_revisions_tombstones_and_preserves_claim_owner() {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::open(dir.path()).unwrap();
        let user = store.create_user("owner@example.com", "hash").unwrap();
        let (code, _) = store.issue_enroll_code(60).unwrap();
        let (harness, credential) = store.enroll_harness("h_sync_test", "Node", &code).unwrap();
        let token = "xg_sync_token_one";
        let out = store
            .sync_harness(
                &harness,
                "h_sync_test",
                "Node",
                1,
                &[SyncKeyInput {
                    id: "key_1".into(),
                    name: "Default".into(),
                    token: Some(token.into()),
                    revoked_at: None,
                }],
            )
            .unwrap();
        assert_eq!(out.accepted_revision, 1);
        let claimed = store.claim_key(&user.id, token).unwrap();
        assert_eq!(claimed.id, "key_1");
        // Same revision same content is idempotent.
        let out = store
            .sync_harness(
                &harness,
                "h_sync_test",
                "Node",
                1,
                &[SyncKeyInput {
                    id: "key_1".into(),
                    name: "Default".into(),
                    token: Some(token.into()),
                    revoked_at: None,
                }],
            )
            .unwrap();
        assert!(out.idempotent);
        // Same revision different content conflicts.
        assert!(matches!(
            store.sync_harness(
                &harness,
                "h_sync_test",
                "Node",
                1,
                &[SyncKeyInput {
                    id: "key_1".into(),
                    name: "Changed".into(),
                    token: Some(token.into()),
                    revoked_at: None,
                }],
            ),
            Err(SyncError::RevisionConflict)
        ));
        // Older revision rejected.
        assert!(matches!(
            store.sync_harness(&harness, "h_sync_test", "Node", 0, &[]),
            Err(SyncError::StaleRevision)
        ));
        // New revision removes the key -> revoked, claim ownership preserved.
        store
            .sync_harness(&harness, "h_sync_test", "Node", 2, &[])
            .unwrap();
        assert!(matches!(
            store.claim_key(&user.id, token),
            Err(ClaimError::NotFound)
        ));
        // Tombstone cannot be revived at a newer revision.
        assert!(matches!(
            store.sync_harness(
                &harness,
                "h_sync_test",
                "Node",
                3,
                &[SyncKeyInput {
                    id: "key_1".into(),
                    name: "Default".into(),
                    token: Some(token.into()),
                    revoked_at: None,
                }],
            ),
            Err(SyncError::TombstoneRevive)
        ));
        assert!(store.authenticate_harness(&credential).unwrap().is_some());
    }

    #[test]
    fn two_accounts_claiming_one_key_serialize_and_only_one_wins() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(ServerStore::open(dir.path()).unwrap());
        let user_a = store.create_user("a@example.com", "hash").unwrap();
        let user_b = store.create_user("b@example.com", "hash").unwrap();
        let (code, _) = store.issue_enroll_code(60).unwrap();
        let (harness, _) = store.enroll_harness("h_claim_race", "Node", &code).unwrap();
        let token = "xg_claim_race_token";
        store
            .sync_harness(
                &harness,
                "h_claim_race",
                "Node",
                1,
                &[SyncKeyInput {
                    id: "key_race".into(),
                    name: "Race".into(),
                    token: Some(token.into()),
                    revoked_at: None,
                }],
            )
            .unwrap();
        let mut handles = Vec::new();
        for (store, user_id) in [
            (store.clone(), user_a.id.clone()),
            (store.clone(), user_b.id.clone()),
        ] {
            handles.push(std::thread::spawn(move || store.claim_key(&user_id, token)));
        }
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let successes = results.iter().filter(|r| r.is_ok()).count();
        let conflicts = results
            .iter()
            .filter(|r| matches!(r, Err(ClaimError::Conflict)))
            .count();
        assert_eq!(successes, 1, "exactly one account claims the key");
        assert_eq!(conflicts, 1, "the other account gets a conflict");
    }
}
