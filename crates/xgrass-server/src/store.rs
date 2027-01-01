//! Server MySQL store: accounts, sessions, PATs, enrollment, harness sync and
//! claimed API keys. The MySQL connection settings come from
//! `XGRASS_SERVER_DATABASE_URL`; the file master key is kept separate
//! (`server-master.key`) and is never stored in the database.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
use sqlx::{MySql, MySqlConnection, MySqlPool, Row, Transaction};
use url::Url;

pub const SESSION_TTL_SECS: i64 = 30 * 24 * 60 * 60;
pub const PAT_DEFAULT_TTL_SECS: i64 = 30 * 24 * 60 * 60;

const DATABASE_URL_VAR: &str = "XGRASS_SERVER_DATABASE_URL";
const TX_MAX_ATTEMPTS: u32 = 3;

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

/// Human-friendly invite code, for example `XG-7KQ2M9P4` (no 0/O/1/I/L).
pub fn random_invite_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let bytes = random_bytes(8);
    let mut suffix = String::with_capacity(8);
    for byte in bytes {
        suffix.push(ALPHABET[(byte as usize) % ALPHABET.len()] as char);
    }
    format!("XG-{suffix}")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub email: String,
    pub created_at: String,
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default)]
    pub disabled_at: Option<String>,
}

fn default_role() -> String {
    "user".to_string()
}

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session_id: String,
    pub user_id: String,
    pub email: String,
    pub role: String,
    pub kind: String,
    pub scopes: Vec<String>,
    pub csrf_digest: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    /// Client installation bound to an interactive login session.
    pub client_id: Option<String>,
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
    /// Legacy field: always null for relay nodes (never used as a candidate).
    pub frp_endpoint: Option<String>,
    pub last_seen: Option<String>,
    pub local: bool,
    /// Optional human-readable device name (new servers; absent on old ones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_name: Option<String>,
    /// When this device first joined the account (optional for old servers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
    /// Legacy status: omitted or `disabled`; never carries relay addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frp_status: Option<String>,
    /// Native relay state: disabled/connecting/offline/ready/revoked/unsupported.
    #[serde(default)]
    pub relay_status: Option<String>,
    /// Exact HTTPS node origin; non-null only when `relay_status == ready`.
    #[serde(default)]
    pub relay_endpoint: Option<String>,
    /// DB authorization epoch for optimistic owner policy updates.
    #[serde(default)]
    pub relay_policy_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub platform: String,
    pub device_id: String,
    pub push_provider: String,
    pub last_seen: String,
}

#[derive(Debug)]
pub enum DeviceError {
    Conflict,
    InvalidInput(String),
    Store(String),
}

/// Per-account/device notification switches. All kinds are enabled by default
/// so existing registrations keep their previous delivery behaviour; clients
/// opt out explicitly through the device notification preferences endpoint.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NotificationPrefs {
    pub chat_done: bool,
    pub schedule_reminder: bool,
    pub approval_ask: bool,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            chat_done: true,
            schedule_reminder: true,
            approval_ask: true,
        }
    }
}

impl NotificationPrefs {
    pub fn allows(&self, kind: crate::push::NotifyKind) -> bool {
        match kind {
            crate::push::NotifyKind::ChatDone => self.chat_done,
            crate::push::NotifyKind::ScheduleReminder => self.schedule_reminder,
            crate::push::NotifyKind::ApprovalAsk => self.approval_ask,
        }
    }

    pub fn parse_stored(raw: Option<&str>) -> Self {
        raw.and_then(|text| serde_json::from_str::<Self>(text).ok())
            .unwrap_or_default()
    }

    pub fn encode_stored(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// Internal recipient row for harness notification fan-out. Never serialized
/// to API responses.
#[derive(Debug, Clone)]
pub struct NotifyRecipient {
    pub id: String,
    pub platform: String,
    pub provider: String,
    pub token: Option<String>,
    pub token_ciphertext: Option<String>,
    pub prefs: NotificationPrefs,
}

pub const MAX_DEVICE_ID_LEN: usize = 128;
pub const MAX_PUSH_TOKEN_LEN: usize = 4096;

/// Validate a device registration payload before it reaches the store.
pub fn validate_device_fields(
    platform: &str,
    device_id: &str,
    push_provider: &str,
    push_token: Option<&str>,
) -> Result<(), String> {
    if platform != "android" && platform != "ios" {
        return Err("platform must be android or ios".into());
    }
    if device_id.is_empty()
        || device_id.len() > MAX_DEVICE_ID_LEN
        || !device_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        return Err("invalid device_id".into());
    }
    match push_provider {
        "fcm" => {
            let Some(token) = push_token else {
                return Err("push_token is required when push_provider is fcm".into());
            };
            if token.is_empty()
                || token.len() > MAX_PUSH_TOKEN_LEN
                || !token
                    .chars()
                    .all(|c| c.is_ascii_graphic() && !c.is_ascii_control())
            {
                return Err("invalid push_token".into());
            }
        }
        "none" => {
            if push_token.is_some() {
                return Err("push_token must be omitted when push_provider is none".into());
            }
        }
        _ => return Err("push_provider must be fcm or none".into()),
    }
    Ok(())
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
    Store(String),
}

#[derive(Debug)]
pub enum LoginHarnessError {
    InvalidInput(String),
    AlreadyEnrolled,
    BoundLimit { used: i64, limit: i64 },
    Store(String),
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

#[derive(Debug)]
pub enum RegisterError {
    InviteRequired,
    InviteInvalid,
    InviteExpired,
    InviteExhausted,
    InviteRevoked,
    EmailTaken,
    Store(String),
}

#[derive(Debug)]
pub enum LoginSessionError {
    Unauthorized,
    Disabled,
    Banned(&'static str),
    Denied(&'static str),
    InvalidInstallation,
    Quota {
        code: &'static str,
        used: i64,
        limit: i64,
    },
    Store(String),
}

#[derive(Debug, Clone)]
pub struct LoginSessionCreated {
    pub token: String,
    pub session_id: String,
    pub expires_at: String,
    pub client_id: String,
    pub client_credential: Option<String>,
}

#[derive(Debug)]
pub enum AdminUserError {
    NotFound,
    InvalidRole,
    Store(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InviteCode {
    pub id: String,
    pub code: String,
    pub max_uses: i64,
    pub used_count: i64,
    pub expires_at: Option<String>,
    pub note: Option<String>,
    pub created_by: Option<String>,
    pub created_at: String,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdminUser {
    pub id: String,
    pub email: String,
    pub role: String,
    pub created_at: String,
    pub disabled_at: Option<String>,
    pub invite_code_id: Option<String>,
    pub invite_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdminStats {
    pub users_total: i64,
    pub users_7d: i64,
    pub users_30d: i64,
    pub users_disabled: i64,
    pub sessions_active: i64,
    pub harnesses: i64,
    pub claimed_keys: i64,
    pub invites_issued: i64,
    pub invites_used: i64,
    pub invites_remaining: i64,
}

pub struct ServerStore {
    pool: MySqlPool,
    master_key: [u8; 32],
    master_key_path: PathBuf,
}

impl ServerStore {
    pub(crate) fn pool(&self) -> &MySqlPool {
        &self.pool
    }
}

enum TxErr<D> {
    Domain(D),
    Db(sqlx::Error),
}

impl<D> From<sqlx::Error> for TxErr<D> {
    fn from(value: sqlx::Error) -> Self {
        Self::Db(value)
    }
}

impl ServerStore {
    /// Open the production store using `XGRASS_SERVER_DATABASE_URL` and the
    /// configured master key path (including `XGRASS_SERVER_MASTER_KEY_FILE`).
    pub async fn open(data_dir: &Path) -> Result<Self, String> {
        let raw_url = database_url_from_env().await?;
        let key_path = master_key_path(data_dir);
        Self::open_internal(&raw_url, key_path).await
    }

    /// Open an explicitly supplied database URL for isolated tests. The master
    /// key always lives in `data_dir` and ignores the environment override.
    pub async fn open_url(url: &str, data_dir: &Path) -> Result<Self, String> {
        let key_path = data_dir.join("server-master.key");
        Self::open_internal(url, key_path).await
    }

    /// Lazy test store that never connects to MySQL; only for unit tests that
    /// exercise pure routing/CORS behavior without touching the database.
    #[cfg(test)]
    pub(crate) fn test_lazy_store() -> Self {
        let options = parse_database_url("mysql://test:test@127.0.0.1:1/xgrass_test")
            .expect("parse lazy test database url");
        let pool = MySqlPoolOptions::new()
            .max_connections(1)
            .connect_lazy_with(options);
        Self {
            pool,
            master_key: [0u8; 32],
            master_key_path: PathBuf::from("test-master.key"),
        }
    }

    async fn open_internal(raw_url: &str, master_key_path: PathBuf) -> Result<Self, String> {
        let options = parse_database_url(raw_url)?;
        let pool = MySqlPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await
            .map_err(|_| {
                format!(
                    "connect to MySQL failed while opening {DATABASE_URL_VAR} (connection phase)"
                )
            })?;
        sqlx::query("SELECT 1").execute(&pool).await.map_err(|_| {
            format!("verify MySQL connection failed for {DATABASE_URL_VAR} (connection phase)")
        })?;
        migrate(&pool).await?;
        let has_existing_data = has_existing_data(&pool).await?;
        let key_path_for_blocking = master_key_path.clone();
        let master_key = tokio::task::spawn_blocking(move || {
            load_or_create_master_key(&key_path_for_blocking, has_existing_data)
        })
        .await
        .map_err(|_| "load server master key failed (task join)".to_string())??;
        Ok(Self {
            pool,
            master_key,
            master_key_path,
        })
    }

    pub fn master_key_path(&self) -> &Path {
        &self.master_key_path
    }

    // ------------------------------------------------------------- accounts

    pub async fn create_user(&self, email: &str, password_hash: &str) -> Result<User, String> {
        self.create_user_with_role(email, password_hash, "user")
            .await
    }

    pub async fn create_user_with_role(
        &self,
        email: &str,
        password_hash: &str,
        role: &str,
    ) -> Result<User, String> {
        let email = normalize_email(email)?;
        let role = match role {
            "admin" => "admin",
            _ => "user",
        };
        let id = random_id("usr_");
        let created_at = now_utc();
        let result = sqlx::query(
            "INSERT INTO users (id, email, password_hash, created_at, role, disabled_at, invite_code_id) VALUES (?, ?, ?, ?, ?, NULL, NULL)",
        )
        .bind(&id)
        .bind(&email)
        .bind(password_hash)
        .bind(&created_at)
        .bind(role)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(User {
                id,
                email,
                created_at,
                role: role.to_string(),
                disabled_at: None,
            }),
            Err(error) if is_duplicate_for(&error, "uq_users_email") => {
                Err("email_taken: an account with this email already exists".into())
            }
            Err(_) => Err("create user failed".into()),
        }
    }

    pub async fn register_with_invite(
        &self,
        email: &str,
        password_hash: &str,
        invite_code: &str,
    ) -> Result<User, RegisterError> {
        let code = invite_code.trim().to_ascii_uppercase();
        if code.is_empty() {
            return Err(RegisterError::InviteRequired);
        }
        let email = normalize_email(email).map_err(RegisterError::Store)?;
        let id = random_id("usr_");
        let created_at = now_utc();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => {
                    return Err(RegisterError::Store(
                        "begin registration transaction failed".into(),
                    ))
                }
            };
            match register_with_invite_tx(&mut tx, &id, &email, password_hash, &code, &created_at)
                .await
            {
                Ok(user) => match tx.commit().await {
                    Ok(()) => return Ok(user),
                    Err(_) => {
                        return Err(RegisterError::Store("commit registration failed".into()))
                    }
                },
                Err(TxErr::Domain(error)) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
                Err(TxErr::Db(error))
                    if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS =>
                {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(TxErr::Db(_)) => {
                    let _ = tx.rollback().await;
                    return Err(RegisterError::Store("register user failed".into()));
                }
            }
        }
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<(User, String)>, String> {
        let email = email.trim().to_ascii_lowercase();
        let row: Option<(
            String,
            String,
            String,
            String,
            String,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), CONVERT(email USING utf8mb4), password_hash, created_at, role, disabled_at FROM users WHERE email = ?",
        )
        .bind(&email)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "lookup user failed".to_string())?;
        Ok(row.map(
            |(id, email, password_hash, created_at, role, disabled_at)| {
                (
                    User {
                        id,
                        email,
                        created_at,
                        role,
                        disabled_at,
                    },
                    password_hash,
                )
            },
        ))
    }

    pub async fn get_user(&self, id: &str) -> Result<Option<User>, String> {
        let row: Option<(String, String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), CONVERT(email USING utf8mb4), created_at, role, disabled_at FROM users WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "lookup user failed".to_string())?;
        Ok(row.map(|(id, email, created_at, role, disabled_at)| User {
            id,
            email,
            created_at,
            role,
            disabled_at,
        }))
    }

    pub async fn create_session(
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
        sqlx::query(
            "INSERT INTO sessions (id, user_id, token_digest, kind, name, scopes, csrf_digest, created_at, expires_at, revoked_at, last_used_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL)",
        )
        .bind(&id)
        .bind(user_id)
        .bind(&digest)
        .bind(kind)
        .bind(name)
        .bind(&scope_text)
        .bind(csrf_digest.as_deref())
        .bind(&created_at)
        .bind(&expires_at)
        .execute(&self.pool)
        .await
        .map_err(|_| "create session failed".to_string())?;
        Ok((raw, id, expires_at))
    }

    /// Create an interactive login session with a server-registered client
    /// installation identity. All quota checks and writes happen under one
    /// transaction with the account row locked.
    pub async fn create_login_session(
        &self,
        user_id: &str,
        email: &str,
        client_kind: &str,
        label: Option<&str>,
        provided_install: Option<&str>,
        csrf_token: Option<&str>,
        ttl_secs: i64,
    ) -> Result<LoginSessionCreated, LoginSessionError> {
        let now_dt = chrono::Utc::now();
        let now = now_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let expires_at = (now_dt + chrono::Duration::seconds(ttl_secs))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| LoginSessionError::Store("begin login session failed".into()))?;
        let locked: Option<(Option<String>,)> =
            sqlx::query_as("SELECT disabled_at FROM users WHERE id = ? FOR UPDATE")
                .bind(user_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| LoginSessionError::Store("lock login account failed".into()))?;
        let Some((disabled_at,)) = locked else {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Unauthorized);
        };
        if disabled_at.is_some() {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Disabled);
        }
        if crate::policy::active_ban_in_tx(&mut tx, "user", user_id, "all", &now)
            .await
            .map_err(|_| LoginSessionError::Store("login ban lookup failed".into()))?
            .is_some()
        {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Banned("user_banned"));
        }
        let policy = crate::policy::effective_policy_on(&mut tx, user_id)
            .await
            .map_err(LoginSessionError::Store)?;
        if policy.source == "denied" || !policy.permissions.allow_login {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Denied("remote_denied"));
        }
        let mut client_credential: Option<String> = None;
        let client_id: String;
        let provided = provided_install.map(str::trim).filter(|v| !v.is_empty());
        let existing: Option<(String, String)> = if let Some(credential) = provided {
            sqlx::query_as(
                "SELECT CONVERT(id USING utf8mb4), CONVERT(user_id USING utf8mb4) FROM client_installations WHERE credential_digest = ? AND revoked_at IS NULL",
            )
            .bind(token_digest(credential))
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| LoginSessionError::Store("lookup client installation failed".into()))?
        } else {
            None
        };
        if let Some((found_id, found_user)) = existing {
            if found_user != user_id {
                let _ = tx.rollback().await;
                return Err(LoginSessionError::InvalidInstallation);
            }
            if crate::policy::active_ban_in_tx(&mut tx, "client", &found_id, "all", &now)
                .await
                .map_err(|_| LoginSessionError::Store("client ban lookup failed".into()))?
                .is_some()
            {
                let _ = tx.rollback().await;
                return Err(LoginSessionError::Banned("client_banned"));
            }
            client_id = found_id;
            if let Some(limit) = policy.permissions.max_login_clients {
                let active_for_client: Option<(i64,)> = sqlx::query_as(
                    "SELECT COUNT(*) FROM sessions WHERE user_id = ? AND kind = 'session' AND client_id = ? AND revoked_at IS NULL AND expires_at > ?",
                )
                .bind(user_id)
                .bind(&client_id)
                .bind(&now)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| LoginSessionError::Store("count client sessions failed".into()))?;
                if active_for_client.map(|r| r.0).unwrap_or(0) == 0 {
                    let used: i64 = {
                        let row: (i64,) = sqlx::query_as(
                            "SELECT COUNT(DISTINCT COALESCE(client_id, CONCAT('legacy:', id))) FROM sessions WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ?",
                        )
                        .bind(user_id)
                        .bind(&now)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(|_| LoginSessionError::Store("count login clients failed".into()))?;
                        row.0
                    };
                    if used >= limit {
                        let _ = tx.rollback().await;
                        return Err(LoginSessionError::Quota {
                            code: "login_client_limit",
                            used,
                            limit,
                        });
                    }
                }
            }
            sqlx::query("UPDATE client_installations SET last_seen_at = ? WHERE id = ?")
                .bind(&now)
                .bind(&client_id)
                .execute(&mut *tx)
                .await
                .map_err(|_| LoginSessionError::Store("touch client installation failed".into()))?;
        } else {
            if let Some(limit) = policy.permissions.max_login_clients {
                let used: i64 = {
                    let row: (i64,) = sqlx::query_as(
                        "SELECT COUNT(DISTINCT COALESCE(client_id, CONCAT('legacy:', id))) FROM sessions WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ?",
                    )
                    .bind(user_id)
                    .bind(&now)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|_| LoginSessionError::Store("count login clients failed".into()))?;
                    row.0
                };
                if used >= limit {
                    let _ = tx.rollback().await;
                    return Err(LoginSessionError::Quota {
                        code: "login_client_limit",
                        used,
                        limit,
                    });
                }
            }
            let id = random_id("cli_");
            let credential = random_token("xgc_");
            sqlx::query(
                "INSERT INTO client_installations (id, user_id, credential_digest, client_kind, label, created_at, last_seen_at, revoked_at) VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
            )
            .bind(&id)
            .bind(user_id)
            .bind(token_digest(&credential))
            .bind(client_kind)
            .bind(label)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(|_| LoginSessionError::Store("create client installation failed".into()))?;
            client_id = id;
            client_credential = Some(credential);
        }
        let session_id = random_id("ses_");
        let raw = random_token("xs_");
        let csrf_digest = csrf_token.map(token_digest);
        sqlx::query(
            "INSERT INTO sessions (id, user_id, token_digest, kind, name, scopes, csrf_digest, created_at, expires_at, revoked_at, last_used_at, client_id) VALUES (?, ?, ?, 'session', NULL, '', ?, ?, ?, NULL, NULL, ?)",
        )
        .bind(&session_id)
        .bind(user_id)
        .bind(token_digest(&raw))
        .bind(csrf_digest.as_deref())
        .bind(&now)
        .bind(&expires_at)
        .bind(&client_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| LoginSessionError::Store("create login session failed".into()))?;
        tx.commit()
            .await
            .map_err(|_| LoginSessionError::Store("commit login session failed".into()))?;
        let _ = email;
        Ok(LoginSessionCreated {
            token: raw,
            session_id,
            expires_at,
            client_id,
            client_credential,
        })
    }

    /// Bind a client installation onto an interactive login session that was
    /// issued before installations existed. Does not increase login-client
    /// quota: the live session already counted as a legacy client.
    pub async fn ensure_session_client(
        &self,
        session_id: &str,
        user_id: &str,
        client_kind: &str,
        label: Option<&str>,
    ) -> Result<String, LoginSessionError> {
        let now = now_utc();
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| LoginSessionError::Store("begin session client bind failed".into()))?;
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "SELECT CONVERT(client_id USING utf8mb4) FROM sessions WHERE id = ? AND user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ? FOR UPDATE",
        )
        .bind(session_id)
        .bind(user_id)
        .bind(&now)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| LoginSessionError::Store("lock login session failed".into()))?;
        let Some((existing,)) = row else {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Unauthorized);
        };
        if let Some(client_id) = existing
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        {
            tx.commit()
                .await
                .map_err(|_| LoginSessionError::Store("commit session client bind failed".into()))?;
            return Ok(client_id);
        }
        let id = random_id("cli_");
        let credential = random_token("xgc_");
        sqlx::query(
            "INSERT INTO client_installations (id, user_id, credential_digest, client_kind, label, created_at, last_seen_at, revoked_at) VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
        )
        .bind(&id)
        .bind(user_id)
        .bind(token_digest(&credential))
        .bind(client_kind)
        .bind(label)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|_| LoginSessionError::Store("create client installation failed".into()))?;
        let updated = sqlx::query(
            "UPDATE sessions SET client_id = ? WHERE id = ? AND user_id = ? AND kind = 'session' AND client_id IS NULL AND revoked_at IS NULL",
        )
        .bind(&id)
        .bind(session_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| LoginSessionError::Store("bind client installation failed".into()))?;
        if updated.rows_affected() == 0 {
            let _ = tx.rollback().await;
            return Err(LoginSessionError::Unauthorized);
        }
        tx.commit()
            .await
            .map_err(|_| LoginSessionError::Store("commit session client bind failed".into()))?;
        Ok(id)
    }

    pub async fn find_session(&self, token: &str) -> Result<Option<AuthSession>, String> {
        let digest = token_digest(token);
        let now = now_utc();
        let row: Option<(
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(s.id USING utf8mb4), CONVERT(s.user_id USING utf8mb4), CONVERT(u.email USING utf8mb4), u.role, s.kind, s.scopes, CONVERT(s.csrf_digest USING utf8mb4), s.expires_at, s.created_at, CONVERT(s.client_id USING utf8mb4) FROM sessions s JOIN users u ON u.id = s.user_id LEFT JOIN client_installations ci ON ci.id = s.client_id AND ci.user_id = s.user_id WHERE s.token_digest = ? AND s.revoked_at IS NULL AND s.expires_at > ? AND u.disabled_at IS NULL AND (s.client_id IS NULL OR ci.revoked_at IS NULL) AND NOT EXISTS (SELECT 1 FROM access_bans b WHERE b.lifted_at IS NULL AND b.starts_at <= ? AND (b.expires_at IS NULL OR b.expires_at > ?) AND b.scope = 'all' AND ((b.subject_type = 'user' AND b.subject_id = s.user_id) OR (b.subject_type = 'client' AND b.subject_id = s.client_id)))",
        )
        .bind(&digest)
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "lookup session failed".to_string())?;
        let Some((
            session_id,
            user_id,
            email,
            role,
            kind,
            scopes_text,
            csrf_digest,
            expires_at,
            created_at,
            client_id,
        )) = row
        else {
            return Ok(None);
        };
        let _ = sqlx::query("UPDATE sessions SET last_used_at = ? WHERE id = ?")
            .bind(&now)
            .bind(&session_id)
            .execute(&self.pool)
            .await;
        Ok(Some(AuthSession {
            session_id,
            user_id,
            email,
            role,
            kind,
            scopes: scopes_text
                .split(',')
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect(),
            csrf_digest,
            expires_at,
            created_at,
            client_id,
        }))
    }

    pub async fn revoke_session(&self, user_id: &str, session_id: &str) -> Result<bool, String> {
        revoke_session_matching(
            &self.pool,
            "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ? AND user_id = ?",
            "SELECT id FROM sessions WHERE id = ? AND user_id = ?",
            &now_utc(),
            session_id,
            Some(user_id),
        )
        .await
    }

    pub async fn revoke_by_id_any_user(&self, session_id: &str) -> Result<bool, String> {
        revoke_session_matching(
            &self.pool,
            "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ?",
            "SELECT id FROM sessions WHERE id = ?",
            &now_utc(),
            session_id,
            None,
        )
        .await
    }

    pub async fn revoke_pat(&self, user_id: &str, pat_id: &str) -> Result<bool, String> {
        let changed = sqlx::query(
            "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ? AND user_id = ? AND kind = 'pat'",
        )
        .bind(now_utc())
        .bind(pat_id)
        .bind(user_id)
        .execute(&self.pool)
        .await
        .map_err(|_| "revoke PAT failed".to_string())?
        .rows_affected();
        if changed > 0 {
            return Ok(true);
        }
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT id FROM sessions WHERE id = ? AND user_id = ? AND kind = 'pat'")
                .bind(pat_id)
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| "revoke PAT failed".to_string())?;
        Ok(exists.is_some())
    }

    pub async fn list_pats(&self, user_id: &str) -> Result<Vec<serde_json::Value>, String> {
        let rows: Vec<(
            String,
            Option<String>,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), name, scopes, created_at, expires_at, revoked_at, last_used_at FROM sessions WHERE user_id = ? AND kind = 'pat' ORDER BY created_at DESC, id DESC",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "list PATs failed".to_string())?;
        Ok(rows
            .into_iter()
            .map(
                |(id, name, scopes_text, created_at, expires_at, revoked_at, last_used_at)| {
                    serde_json::json!({
                        "id": id,
                        "name": name,
                        "scopes": scopes_text.split(',').filter(|v| !v.is_empty()).collect::<Vec<_>>(),
                        "created_at": created_at,
                        "expires_at": expires_at,
                        "revoked_at": revoked_at,
                        "last_used_at": last_used_at,
                    })
                },
            )
            .collect())
    }

    // ---------------------------------------------------------- enrollment

    pub async fn issue_enroll_code(&self, ttl_secs: i64) -> Result<(String, String), String> {
        let code = random_token("xe_");
        let digest = token_digest(&code);
        let id = random_id("enr_");
        let now = chrono::Utc::now();
        let created_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let expires_at = (now + chrono::Duration::seconds(ttl_secs))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        sqlx::query(
            "INSERT INTO enroll_codes (id, code_digest, created_at, expires_at, used_at, harness_id) VALUES (?, ?, ?, ?, NULL, NULL)",
        )
        .bind(&id)
        .bind(&digest)
        .bind(&created_at)
        .bind(&expires_at)
        .execute(&self.pool)
        .await
        .map_err(|_| "issue enroll code failed".to_string())?;
        Ok((code, expires_at))
    }

    pub async fn enroll_harness(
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
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => return Err(EnrollError::Store("begin enroll transaction failed".into())),
            };
            match enroll_harness_tx(&mut tx, harness_id, name, &digest, &credential_digest, &now)
                .await
            {
                Ok(record) => match tx.commit().await {
                    Ok(()) => return Ok((record, device_credential)),
                    Err(_) => {
                        return Err(EnrollError::Store("commit enroll failed".into()));
                    }
                },
                Err(TxErr::Domain(error)) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
                Err(TxErr::Db(error))
                    if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS =>
                {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(TxErr::Db(_)) => {
                    let _ = tx.rollback().await;
                    return Err(EnrollError::Store("enroll harness failed".into()));
                }
            }
        }
    }

    pub async fn login_harness(
        &self,
        user_id: &str,
        harness_id: &str,
        name: &str,
    ) -> Result<(HarnessRecord, String), LoginHarnessError> {
        validate_harness_id(harness_id).map_err(LoginHarnessError::InvalidInput)?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(LoginHarnessError::InvalidInput(
                "invalid harness name".into(),
            ));
        }
        let device_credential = random_token("xgd_");
        let credential_digest = token_digest(&device_credential);
        let now = now_utc();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => {
                    return Err(LoginHarnessError::Store(
                        "begin login enroll transaction failed".into(),
                    ))
                }
            };
            match login_harness_tx(&mut tx, user_id, harness_id, name, &credential_digest, &now)
                .await
            {
                Ok(record) => match tx.commit().await {
                    Ok(()) => return Ok((record, device_credential)),
                    Err(_) => {
                        return Err(LoginHarnessError::Store(
                            "commit login enroll failed".into(),
                        ))
                    }
                },
                Err(TxErr::Domain(error)) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
                Err(TxErr::Db(error))
                    if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS =>
                {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(TxErr::Db(_)) => {
                    let _ = tx.rollback().await;
                    return Err(LoginHarnessError::Store(
                        "login enroll harness failed".into(),
                    ));
                }
            }
        }
    }

    pub async fn authenticate_harness(
        &self,
        device_credential: &str,
    ) -> Result<Option<HarnessRecord>, String> {
        let digest = token_digest(device_credential);
        let row: Option<(String, String, i64, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), name, last_revision, last_seen, frp_endpoint FROM harnesses WHERE device_credential_digest = ?",
        )
        .bind(&digest)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "lookup harness failed".to_string())?;
        Ok(row.map(
            |(id, name, last_revision, last_seen, frp_endpoint)| HarnessRecord {
                id,
                name,
                last_revision,
                last_seen,
                frp_endpoint,
            },
        ))
    }

    // ---------------------------------------------------------------- sync

    pub async fn sync_harness(
        &self,
        credential_harness: &HarnessRecord,
        body_harness_id: &str,
        name: &str,
        revision: i64,
        keys: &[SyncKeyInput],
    ) -> Result<SyncOutcome, SyncError> {
        self.sync_harness_with_relay(
            credential_harness,
            body_harness_id,
            name,
            revision,
            keys,
            None,
            false,
        )
        .await
    }

    /// Sync the key snapshot and relay protocol/local intent. Explicit relay
    /// toggles use `toggle_relay_intent`; sync never overrides newer closes or
    /// owner revocations.
    pub async fn sync_harness_with_relay(
        &self,
        credential_harness: &HarnessRecord,
        body_harness_id: &str,
        name: &str,
        revision: i64,
        keys: &[SyncKeyInput],
        relay_protocol: Option<&str>,
        relay_local_enabled: bool,
    ) -> Result<SyncOutcome, SyncError> {
        crate::relay::store::validate_sync_protocol(relay_protocol)
            .map_err(SyncError::InvalidInput)?;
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
        let mut seen = HashSet::new();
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
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => return Err(SyncError::Store("begin sync transaction failed".into())),
            };
            match sync_harness_tx(
                &mut tx,
                &self.master_key,
                &credential_harness.id,
                name,
                revision,
                &normalized,
                &snapshot_digest,
                &now,
            )
            .await
            {
                Ok(outcome) => match tx.commit().await {
                    Ok(()) => {
                        if let Err(error) = crate::relay::store::sync_relay_intent(
                            self,
                            &credential_harness.id,
                            relay_protocol,
                            relay_local_enabled,
                        )
                        .await
                        {
                            tracing::warn!(
                                "relay intent update for {} failed: {error}",
                                credential_harness.id
                            );
                        }
                        if !outcome.idempotent {
                            let _ = crate::relay::store::bump_relay_epoch(
                                self,
                                &credential_harness.id,
                                false,
                            )
                            .await;
                        }
                        return Ok(outcome);
                    }
                    Err(_) => return Err(SyncError::Store("commit sync failed".into())),
                },
                Err(TxErr::Domain(error)) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
                Err(TxErr::Db(error))
                    if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS =>
                {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(TxErr::Db(_)) => {
                    let _ = tx.rollback().await;
                    return Err(SyncError::Store("sync harness failed".into()));
                }
            }
        }
    }

    // --------------------------------------------------------------- claim

    pub async fn claim_key(&self, user_id: &str, api_key: &str) -> Result<ClaimedKey, ClaimError> {
        let digest = token_digest(api_key.trim());
        let mut attempt = 0;
        let (harness_id, key_id) = loop {
            attempt += 1;
            let now = now_utc();
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => return Err(ClaimError::Store("begin claim transaction failed".into())),
            };
            match claim_key_tx(&mut tx, user_id, &digest, &now).await {
                Ok(ids) => match tx.commit().await {
                    Ok(()) => break ids,
                    Err(_) => return Err(ClaimError::Store("commit claim failed".into())),
                },
                Err(TxErr::Domain(error)) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
                Err(TxErr::Db(error))
                    if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS =>
                {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(TxErr::Db(_)) => {
                    let _ = tx.rollback().await;
                    return Err(ClaimError::Store("claim update failed".into()));
                }
            }
        };
        self.load_claimed_key(&harness_id, &key_id, user_id)
            .await
            .map_err(ClaimError::Store)?
            .ok_or(ClaimError::NotFound)
    }

    pub async fn list_user_keys(&self, user_id: &str) -> Result<Vec<ClaimedKey>, String> {
        let rows: Vec<(
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
            Option<i8>,
            Option<i8>,
            Option<String>,
            Option<i64>,
            String,
        )> = sqlx::query_as(
            "SELECT CONVERT(k.harness_id USING utf8mb4), CONVERT(k.key_id USING utf8mb4), k.name, k.token_ciphertext, k.revoked_at, CONVERT(k.account_id USING utf8mb4), h.last_seen, h.name, CONVERT(r.label USING utf8mb4), CONVERT(r.protocol USING utf8mb4), r.local_enabled, r.owner_revoked, r.updated_at, r.policy_epoch, COALESCE(b.added_at, h.created_at) FROM api_keys k JOIN harnesses h ON h.id = k.harness_id LEFT JOIN account_harness_bindings b ON b.harness_id = h.id AND b.account_id = k.account_id LEFT JOIN harness_relay r ON r.harness_id = h.id WHERE k.account_id = ? AND k.revoked_at IS NULL ORDER BY k.name COLLATE utf8mb4_0900_ai_ci, k.key_id",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "list keys failed".to_string())?;
        let mut out = Vec::new();
        for (
            harness_id,
            key_id,
            name,
            ciphertext,
            _revoked_at,
            _account_id,
            last_seen,
            harness_name,
            label,
            protocol,
            local_enabled,
            owner_revoked,
            updated_at,
            policy_epoch,
            added_at,
        ) in rows
        {
            let Some(ciphertext) = ciphertext else {
                continue;
            };
            let token = match decrypt_server_secret(
                &self.master_key,
                key_aad(&harness_id, &key_id),
                &ciphertext,
            ) {
                Ok(token) => token,
                Err(_) => return Err("load claimed key failed".to_string()),
            };
            let record = label.filter(|value| !value.is_empty()).map(|label| {
                crate::relay::store::RelayRecord {
                    harness_id: harness_id.clone(),
                    label,
                    local_enabled: local_enabled.unwrap_or(0) != 0,
                    owner_revoked: owner_revoked.unwrap_or(0) != 0,
                    policy_epoch: policy_epoch.unwrap_or(0).max(0) as u64,
                    protocol,
                    updated_at: updated_at.unwrap_or_default(),
                    last_status_at: None,
                }
            });
            let relay_status = crate::relay::store::claimed_key_base_status(record.as_ref());
            out.push(ClaimedKey {
                id: key_id,
                name,
                harness_id: harness_id.clone(),
                token,
                frp_endpoint: None,
                last_seen,
                local: false,
                harness_name: Some(harness_name),
                added_at: Some(added_at),
                frp_status: Some("disabled".to_string()),
                relay_status: Some(relay_status),
                relay_endpoint: None,
                relay_policy_epoch: record.as_ref().map(|r| r.policy_epoch).unwrap_or(0),
            });
        }
        Ok(out)
    }

    async fn load_claimed_key(
        &self,
        harness_id: &str,
        key_id: &str,
        user_id: &str,
    ) -> Result<Option<ClaimedKey>, String> {
        let row: Option<(
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
            Option<String>,
            Option<i8>,
            Option<i8>,
            Option<String>,
            Option<i64>,
            String,
        )> = sqlx::query_as(
            "SELECT k.name, k.token_ciphertext, k.revoked_at, CONVERT(k.account_id USING utf8mb4), h.last_seen, h.name, CONVERT(r.label USING utf8mb4), CONVERT(r.protocol USING utf8mb4), r.local_enabled, r.owner_revoked, r.updated_at, r.policy_epoch, COALESCE(b.added_at, h.created_at) FROM api_keys k JOIN harnesses h ON h.id = k.harness_id LEFT JOIN account_harness_bindings b ON b.harness_id = h.id AND b.account_id = k.account_id LEFT JOIN harness_relay r ON r.harness_id = h.id WHERE k.harness_id = ? AND k.key_id = ?",
        )
        .bind(harness_id)
        .bind(key_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| "load claimed key failed".to_string())?;
        let Some((
            name,
            ciphertext,
            revoked_at,
            account_id,
            last_seen,
            harness_name,
            label,
            protocol,
            local_enabled,
            owner_revoked,
            updated_at,
            policy_epoch,
            added_at,
        )) = row
        else {
            return Ok(None);
        };
        if revoked_at.is_some() || account_id.as_deref() != Some(user_id) {
            return Ok(None);
        }
        let Some(ciphertext) = ciphertext else {
            return Ok(None);
        };
        let token =
            decrypt_server_secret(&self.master_key, key_aad(harness_id, key_id), &ciphertext)
                .map_err(|_| "load claimed key failed".to_string())?;
        let record =
            label
                .filter(|value| !value.is_empty())
                .map(|label| crate::relay::store::RelayRecord {
                    harness_id: harness_id.to_string(),
                    label,
                    local_enabled: local_enabled.unwrap_or(0) != 0,
                    owner_revoked: owner_revoked.unwrap_or(0) != 0,
                    policy_epoch: policy_epoch.unwrap_or(0).max(0) as u64,
                    protocol,
                    updated_at: updated_at.unwrap_or_default(),
                    last_status_at: None,
                });
        let relay_status = crate::relay::store::claimed_key_base_status(record.as_ref());
        Ok(Some(ClaimedKey {
            id: key_id.to_string(),
            name,
            harness_id: harness_id.to_string(),
            token,
            frp_endpoint: None,
            last_seen,
            local: false,
            harness_name: Some(harness_name),
            added_at: Some(added_at),
            frp_status: Some("disabled".to_string()),
            relay_status: Some(relay_status),
            relay_endpoint: None,
            relay_policy_epoch: record.as_ref().map(|r| r.policy_epoch).unwrap_or(0),
        }))
    }

    // -------------------------------------------------------------- devices

    pub async fn apply_usage_batch(
        &self,
        batch_id: &str,
        batch: &[(
            String,
            String,
            String,
            String,
            crate::relay::usage::UsageDelta,
        )],
        now: &str,
        _retention_days: i64,
    ) -> Result<(), String> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| "begin usage batch failed".to_string())?;
        let inserted = sqlx::query(
            "INSERT IGNORE INTO relay_usage_batches (batch_id, applied_at) VALUES (?, ?)",
        )
        .bind(batch_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|_| "record usage batch failed".to_string())?
        .rows_affected();
        if inserted == 0 {
            let _ = tx.commit().await;
            return Ok(());
        }
        for (day, visitor_id, harness_id, client_id, delta) in batch {
            sqlx::query(
                "INSERT INTO relay_usage_daily (day, visitor_id, harness_id, client_id, upload_bytes, download_bytes, requests, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE upload_bytes = upload_bytes + VALUES(upload_bytes), download_bytes = download_bytes + VALUES(download_bytes), requests = requests + VALUES(requests), updated_at = VALUES(updated_at)",
            )
            .bind(day)
            .bind(visitor_id)
            .bind(harness_id)
            .bind(client_id)
            .bind(delta.upload_bytes as i64)
            .bind(delta.download_bytes as i64)
            .bind(delta.requests as i64)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|_| "write usage row failed".to_string())?;
        }
        tx.commit()
            .await
            .map_err(|_| "commit usage batch failed".to_string())?;
        Ok(())
    }

    pub async fn admin_usage_summary(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        group_by: &str,
        limit: i64,
    ) -> Result<serde_json::Value, String> {
        let now = now_utc();
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
        let month_start = chrono::Utc::now().format("%Y-%m-01").to_string();
        let totals: (Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT CAST(COALESCE(SUM(upload_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(download_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(requests), 0) AS SIGNED) FROM relay_usage_daily WHERE (? IS NULL OR day >= ?) AND (? IS NULL OR day <= ?)",
        )
        .bind(from)
        .bind(from)
        .bind(to)
        .bind(to)
        .fetch_one(self.pool())
        .await
        .map_err(|_| "sum usage totals failed".to_string())?;
        let today_sum: (Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT CAST(COALESCE(SUM(upload_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(download_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(requests), 0) AS SIGNED) FROM relay_usage_daily WHERE day = ?",
        )
        .bind(&today)
        .fetch_one(self.pool())
        .await
        .map_err(|_| "sum today usage failed".to_string())?;
        let month_sum: (Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT CAST(COALESCE(SUM(upload_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(download_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(requests), 0) AS SIGNED) FROM relay_usage_daily WHERE day >= ?",
        )
        .bind(&month_start)
        .fetch_one(self.pool())
        .await
        .map_err(|_| "sum month usage failed".to_string())?;
        let group_col = match group_by {
            "day" => "day",
            "visitor" => "visitor_id",
            "harness" => "harness_id",
            "client" => "client_id",
            _ => "day",
        };
        let sql = format!(
            "SELECT CONVERT({group_col} USING utf8mb4), CAST(COALESCE(SUM(upload_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(download_bytes), 0) AS SIGNED), CAST(COALESCE(SUM(requests), 0) AS SIGNED) FROM relay_usage_daily WHERE (? IS NULL OR day >= ?) AND (? IS NULL OR day <= ?) GROUP BY {group_col} ORDER BY {group_col} DESC LIMIT ?"
        );
        let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(&sql)
            .bind(from)
            .bind(from)
            .bind(to)
            .bind(to)
            .bind(limit.clamp(1, 500))
            .fetch_all(self.pool())
            .await
            .map_err(|_| "query usage groups failed".to_string())?;
        let groups: Vec<serde_json::Value> = rows
            .into_iter()
            .map(|(key, upload, download, requests)| {
                serde_json::json!({
                    "key": key,
                    "upload_bytes": upload,
                    "download_bytes": download,
                    "requests": requests,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "generated_at": now,
            "today": today,
            "totals": {
                "upload_bytes": totals.0.unwrap_or(0),
                "download_bytes": totals.1.unwrap_or(0),
                "requests": totals.2.unwrap_or(0),
            },
            "today_totals": {
                "upload_bytes": today_sum.0.unwrap_or(0),
                "download_bytes": today_sum.1.unwrap_or(0),
                "requests": today_sum.2.unwrap_or(0),
            },
            "month_totals": {
                "upload_bytes": month_sum.0.unwrap_or(0),
                "download_bytes": month_sum.1.unwrap_or(0),
                "requests": month_sum.2.unwrap_or(0),
            },
            "group_by": group_by,
            "groups": groups,
        }))
    }

    // ---------------------------------------------------------- devices

    pub async fn upsert_device(
        &self,
        account_id: &str,
        platform: &str,
        device_id: &str,
        push_provider: &str,
        push_token: Option<&str>,
    ) -> Result<DeviceInfo, DeviceError> {
        validate_device_fields(platform, device_id, push_provider, push_token)
            .map_err(DeviceError::InvalidInput)?;
        let now = now_utc();
        for attempt in 1..=TX_MAX_ATTEMPTS {
            let existing: Option<(String, String)> = sqlx::query_as(
                "SELECT CONVERT(id USING utf8mb4), CONVERT(account_id USING utf8mb4) FROM devices WHERE device_id = ?",
            )
            .bind(device_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| DeviceError::Store("lookup device failed".into()))?;
            if let Some((id, owner)) = existing {
                if owner != account_id {
                    return Err(DeviceError::Conflict);
                }
                let ciphertext = match (push_provider, push_token) {
                    ("fcm", Some(token)) => Some(
                        encrypt_server_secret(&self.master_key, device_aad(account_id, &id), token)
                            .map_err(|_| DeviceError::Store("encrypt push token failed".into()))?,
                    ),
                    _ => None,
                };
                let result = sqlx::query(
                    "UPDATE devices SET platform = ?, provider = ?, token_ciphertext = ?, last_seen = ? WHERE id = ? AND account_id = ?",
                )
                .bind(platform)
                .bind(push_provider)
                .bind(ciphertext.as_deref())
                .bind(&now)
                .bind(&id)
                .bind(account_id)
                .execute(&self.pool)
                .await;
                match result {
                    Ok(_) => {
                        return Ok(DeviceInfo {
                            id,
                            platform: platform.to_string(),
                            device_id: device_id.to_string(),
                            push_provider: push_provider.to_string(),
                            last_seen: now,
                        })
                    }
                    Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                        retry_delay(attempt).await;
                        continue;
                    }
                    Err(_) => return Err(DeviceError::Store("update device failed".into())),
                }
            }
            let id = random_id("dev_");
            let ciphertext = match (push_provider, push_token) {
                ("fcm", Some(token)) => Some(
                    encrypt_server_secret(&self.master_key, device_aad(account_id, &id), token)
                        .map_err(|_| DeviceError::Store("encrypt push token failed".into()))?,
                ),
                _ => None,
            };
            let result = sqlx::query(
                "INSERT INTO devices (id, account_id, platform, device_id, provider, token_ciphertext, last_seen) VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(account_id)
            .bind(platform)
            .bind(device_id)
            .bind(push_provider)
            .bind(ciphertext.as_deref())
            .bind(&now)
            .execute(&self.pool)
            .await;
            match result {
                Ok(_) => {
                    return Ok(DeviceInfo {
                        id,
                        platform: platform.to_string(),
                        device_id: device_id.to_string(),
                        push_provider: push_provider.to_string(),
                        last_seen: now,
                    })
                }
                Err(error) if is_duplicate_for(&error, "uq_devices_device_id") => continue,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => return Err(DeviceError::Store("register device failed".into())),
            }
        }
        Err(DeviceError::Store("register device failed".into()))
    }

    pub async fn list_devices(&self, account_id: &str) -> Result<Vec<DeviceInfo>, String> {
        let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), platform, CONVERT(device_id USING utf8mb4), provider, last_seen FROM devices WHERE account_id = ? ORDER BY last_seen DESC, id DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "list devices failed".to_string())?;
        Ok(rows
            .into_iter()
            .map(
                |(id, platform, device_id, push_provider, last_seen)| DeviceInfo {
                    id,
                    platform,
                    device_id,
                    push_provider,
                    last_seen,
                },
            )
            .collect())
    }

    pub async fn delete_device(&self, account_id: &str, id: &str) -> Result<bool, String> {
        let changed = sqlx::query("DELETE FROM devices WHERE id = ? AND account_id = ?")
            .bind(id)
            .bind(account_id)
            .execute(&self.pool)
            .await
            .map_err(|_| "delete device failed".to_string())?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Read the notification switches for one device owned by `account_id`.
    /// Missing rows return `Ok(None)`; rows without stored prefs (legacy
    /// devices) behave as all notifications enabled.
    pub async fn device_notification_prefs(
        &self,
        account_id: &str,
        id: &str,
    ) -> Result<Option<NotificationPrefs>, String> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT notify_prefs FROM devices WHERE id = ? AND account_id = ?")
                .bind(id)
                .bind(account_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| "read device notification preferences failed".to_string())?;
        Ok(row.map(|(raw,)| NotificationPrefs::parse_stored(raw.as_deref())))
    }

    /// Replace the notification switches for one device owned by
    /// `account_id`. Returns `false` when the device is not owned/exists.
    pub async fn set_device_notification_prefs(
        &self,
        account_id: &str,
        id: &str,
        prefs: &NotificationPrefs,
    ) -> Result<bool, String> {
        let changed =
            sqlx::query("UPDATE devices SET notify_prefs = ? WHERE id = ? AND account_id = ?")
                .bind(prefs.encode_stored())
                .bind(id)
                .bind(account_id)
                .execute(&self.pool)
                .await
                .map_err(|_| "update device notification preferences failed".to_string())?
                .rows_affected();
        Ok(changed > 0)
    }

    /// Devices belonging to accounts that currently own an active (unrevoked)
    /// claimed API key for this harness. The list is ordered for determinism.
    pub async fn harness_notify_recipients(
        &self,
        harness_id: &str,
    ) -> Result<Vec<NotifyRecipient>, String> {
        let rows: Vec<(String, String, String, Option<String>, String, String, Option<String>)> = sqlx::query_as(
            "SELECT CONVERT(d.id USING utf8mb4), d.platform, d.provider, d.token_ciphertext, CONVERT(d.account_id USING utf8mb4), CONVERT(d.device_id USING utf8mb4), d.notify_prefs FROM devices d JOIN users u ON u.id = d.account_id AND u.disabled_at IS NULL WHERE d.platform IN ('android', 'ios') AND EXISTS (SELECT 1 FROM api_keys k WHERE k.harness_id = ? AND k.account_id = d.account_id AND k.revoked_at IS NULL) ORDER BY d.id LIMIT 200",
        )
        .bind(harness_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "list notify recipients failed".to_string())?;
        let mut recipients = Vec::with_capacity(rows.len());
        for (id, platform, provider, token_ciphertext, account_id, device_id, notify_prefs) in rows
        {
            let token = if provider == "fcm" {
                match token_ciphertext.as_deref() {
                    Some(ciphertext) => match decrypt_server_secret(
                        &self.master_key,
                        device_aad(&account_id, &id),
                        ciphertext,
                    ) {
                        Ok(token) => Some(token),
                        Err(_) => {
                            tracing::warn!(
                                device_id = %device_id,
                                "stored push token could not be decrypted"
                            );
                            None
                        }
                    },
                    None => None,
                }
            } else {
                None
            };
            recipients.push(NotifyRecipient {
                id,
                platform,
                provider,
                token,
                token_ciphertext,
                prefs: NotificationPrefs::parse_stored(notify_prefs.as_deref()),
            });
        }
        Ok(recipients)
    }

    /// Record a notify delivery attempt. Returns false for a duplicate
    /// `(harness_id, event_id, kind)` tuple, which is treated idempotently.
    pub async fn record_harness_notify(
        &self,
        harness_id: &str,
        kind: &str,
        event_id: &str,
    ) -> Result<bool, String> {
        let result = sqlx::query(
            "INSERT INTO harness_notify_events (harness_id, kind, event_id, received_at) VALUES (?, ?, ?, ?)",
        )
        .bind(harness_id)
        .bind(kind)
        .bind(event_id)
        .bind(now_utc())
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(true),
            Err(error) if is_duplicate_for(&error, "PRIMARY") => Ok(false),
            Err(_) => Err("record notify event failed".to_string()),
        }
    }

    /// Remove a device registration only if it still holds the exact token
    /// ciphertext that the provider reported invalid.
    pub async fn remove_invalid_device_token(
        &self,
        id: &str,
        token_ciphertext: &str,
    ) -> Result<bool, String> {
        let changed = sqlx::query(
            "DELETE FROM devices WHERE id = ? AND provider = 'fcm' AND token_ciphertext = ?",
        )
        .bind(id)
        .bind(token_ciphertext)
        .execute(&self.pool)
        .await
        .map_err(|_| "remove invalid device token failed".to_string())?
        .rows_affected();
        Ok(changed > 0)
    }

    // --------------------------------------------------------------- admin

    pub async fn admin_stats(&self) -> Result<AdminStats, String> {
        let now = chrono::Utc::now();
        let now_text = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let cutoff_7d = (now - chrono::Duration::days(7))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let cutoff_30d = (now - chrono::Duration::days(30))
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let row: (
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = sqlx::query_as(
            "SELECT
                (SELECT COUNT(*) FROM users),
                (SELECT COUNT(*) FROM users WHERE created_at >= ?),
                (SELECT COUNT(*) FROM users WHERE created_at >= ?),
                (SELECT COUNT(*) FROM users WHERE disabled_at IS NOT NULL),
                (SELECT COUNT(*) FROM sessions WHERE kind = 'session' AND revoked_at IS NULL AND expires_at > ?),
                (SELECT COUNT(*) FROM harnesses),
                (SELECT COUNT(*) FROM api_keys WHERE account_id IS NOT NULL AND revoked_at IS NULL),
                (SELECT COUNT(*) FROM invite_codes),
                (SELECT CAST(COALESCE(SUM(used_count), 0) AS SIGNED) FROM invite_codes),
                (SELECT CAST(COALESCE(SUM(CASE WHEN revoked_at IS NULL AND (expires_at IS NULL OR expires_at > ?) THEN GREATEST(max_uses - used_count, 0) ELSE 0 END), 0) AS SIGNED) FROM invite_codes)",
        )
        .bind(&cutoff_7d)
        .bind(&cutoff_30d)
        .bind(&now_text)
        .bind(&now_text)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| "load admin stats failed".to_string())?;
        Ok(AdminStats {
            users_total: row.0,
            users_7d: row.1,
            users_30d: row.2,
            users_disabled: row.3,
            sessions_active: row.4,
            harnesses: row.5,
            claimed_keys: row.6,
            invites_issued: row.7,
            invites_used: row.8,
            invites_remaining: row.9,
        })
    }

    pub async fn list_invites(&self) -> Result<Vec<InviteCode>, String> {
        let rows: Vec<(
            String,
            String,
            i64,
            i64,
            Option<String>,
            Option<String>,
            Option<String>,
            String,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), CONVERT(code USING utf8mb4), max_uses, used_count, expires_at, note, CONVERT(created_by USING utf8mb4), created_at, revoked_at FROM invite_codes ORDER BY created_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|_| "list invite codes failed".to_string())?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    id,
                    code,
                    max_uses,
                    used_count,
                    expires_at,
                    note,
                    created_by,
                    created_at,
                    revoked_at,
                )| InviteCode {
                    id,
                    code,
                    max_uses,
                    used_count,
                    expires_at,
                    note,
                    created_by,
                    created_at,
                    revoked_at,
                },
            )
            .collect())
    }

    pub async fn create_invite(
        &self,
        created_by: Option<&str>,
        max_uses: i64,
        expires_at: Option<&str>,
        note: Option<&str>,
    ) -> Result<InviteCode, String> {
        let id = random_id("inv_");
        let created_at = now_utc();
        for _ in 0..8 {
            let code = random_invite_code();
            let result = sqlx::query(
                "INSERT INTO invite_codes (id, code, max_uses, used_count, expires_at, note, created_by, created_at, revoked_at) VALUES (?, ?, ?, 0, ?, ?, ?, ?, NULL)",
            )
            .bind(&id)
            .bind(&code)
            .bind(max_uses)
            .bind(expires_at)
            .bind(note)
            .bind(created_by)
            .bind(&created_at)
            .execute(&self.pool)
            .await;
            match result {
                Ok(_) => {
                    return Ok(InviteCode {
                        id,
                        code,
                        max_uses,
                        used_count: 0,
                        expires_at: expires_at.map(str::to_string),
                        note: note.map(str::to_string),
                        created_by: created_by.map(str::to_string),
                        created_at,
                        revoked_at: None,
                    })
                }
                Err(error) if is_duplicate_for(&error, "uq_invite_codes_code") => continue,
                Err(_) => return Err("create invite code failed".to_string()),
            }
        }
        Err("could not allocate a unique invite code".to_string())
    }

    pub async fn revoke_invite(&self, id: &str) -> Result<bool, String> {
        let now = now_utc();
        let changed = sqlx::query(
            "UPDATE invite_codes SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ?",
        )
        .bind(&now)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|_| "revoke invite code failed".to_string())?
        .rows_affected();
        if changed > 0 {
            return Ok(true);
        }
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM invite_codes WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| "revoke invite code failed".to_string())?;
        Ok(exists.is_some())
    }

    pub async fn list_admin_users(
        &self,
        search: &str,
        page: i64,
        page_size: i64,
        status: Option<&str>,
    ) -> Result<(Vec<AdminUser>, i64), String> {
        let search = search.trim();
        let pattern = format!(
            "%{}%",
            search
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let page = page.max(1);
        let page_size = page_size.clamp(1, 100);
        let offset = (page - 1) * page_size;
        let mut where_clause = String::from(
            "FROM users u LEFT JOIN invite_codes i ON i.id = u.invite_code_id WHERE 1 = 1",
        );
        match status {
            Some("active") => where_clause.push_str(" AND u.disabled_at IS NULL"),
            Some("disabled") => where_clause.push_str(" AND u.disabled_at IS NOT NULL"),
            _ => {}
        }
        if !search.is_empty() {
            where_clause
                .push_str(" AND (u.email LIKE ? OR u.id LIKE ? OR COALESCE(i.code, '') LIKE ?)");
        }
        let count_sql = format!("SELECT COUNT(*) {where_clause}");
        let mut count_query = sqlx::query_as::<_, (i64,)>(&count_sql);
        if !search.is_empty() {
            count_query = count_query.bind(&pattern).bind(&pattern).bind(&pattern);
        }
        let total: (i64,) = count_query
            .fetch_one(&self.pool)
            .await
            .map_err(|_| "list admin users failed".to_string())?;
        let rows_sql = format!(
            "SELECT CONVERT(u.id USING utf8mb4), CONVERT(u.email USING utf8mb4), u.role, u.created_at, u.disabled_at, CONVERT(u.invite_code_id USING utf8mb4), CONVERT(i.code USING utf8mb4) {where_clause} ORDER BY u.created_at DESC, u.id DESC LIMIT ? OFFSET ?"
        );
        let mut rows_query = sqlx::query_as::<
            _,
            (
                String,
                String,
                String,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
            ),
        >(&rows_sql);
        if !search.is_empty() {
            rows_query = rows_query.bind(&pattern).bind(&pattern).bind(&pattern);
        }
        let rows = rows_query
            .bind(page_size)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|_| "list admin users failed".to_string())?;
        let users = rows
            .into_iter()
            .map(
                |(id, email, role, created_at, disabled_at, invite_code_id, invite_code)| {
                    AdminUser {
                        id,
                        email,
                        role,
                        created_at,
                        disabled_at,
                        invite_code_id,
                        invite_code,
                    }
                },
            )
            .collect();
        Ok((users, total.0))
    }

    pub async fn update_admin_user(
        &self,
        id: &str,
        role: Option<&str>,
        disabled: Option<bool>,
    ) -> Result<AdminUser, AdminUserError> {
        if let Some(role) = role {
            if role != "user" && role != "admin" {
                return Err(AdminUserError::InvalidRole);
            }
        }
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut tx = match self.pool.begin().await {
                Ok(tx) => tx,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => return Err(AdminUserError::Store("begin update user failed".into())),
            };
            let exists: Option<(String,)> = match sqlx::query_as(
                "SELECT CONVERT(id USING utf8mb4) FROM users WHERE id = ? FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            {
                Ok(row) => row,
                Err(error) if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS => {
                    let _ = tx.rollback().await;
                    retry_delay(attempt).await;
                    continue;
                }
                Err(_) => {
                    let _ = tx.rollback().await;
                    return Err(AdminUserError::Store("update user failed".into()));
                }
            };
            if exists.is_none() {
                let _ = tx.rollback().await;
                return Err(AdminUserError::NotFound);
            }
            let now = now_utc();
            let mut write_result = Ok(());
            if let Some(role) = role {
                write_result = sqlx::query("UPDATE users SET role = ? WHERE id = ?")
                    .bind(role)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map(|_| ());
            }
            if write_result.is_ok() {
                match disabled {
                    Some(true) => {
                        write_result = sqlx::query(
                            "UPDATE users SET disabled_at = COALESCE(disabled_at, ?) WHERE id = ?",
                        )
                        .bind(&now)
                        .bind(id)
                        .execute(&mut *tx)
                        .await
                        .map(|_| ());
                        if write_result.is_ok() {
                            write_result = sqlx::query(
                                "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE user_id = ? AND revoked_at IS NULL",
                            )
                            .bind(&now)
                            .bind(id)
                            .execute(&mut *tx)
                            .await
                            .map(|_| ());
                        }
                    }
                    Some(false) => {
                        write_result =
                            sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ?")
                                .bind(id)
                                .execute(&mut *tx)
                                .await
                                .map(|_| ());
                    }
                    None => {}
                }
            }
            if let Err(error) = write_result {
                let _ = tx.rollback().await;
                if is_retryable_db_error(&error) && attempt < TX_MAX_ATTEMPTS {
                    retry_delay(attempt).await;
                    continue;
                }
                return Err(AdminUserError::Store("update user failed".into()));
            }
            let row: (
                String,
                String,
                String,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
            ) = match sqlx::query_as(
                "SELECT CONVERT(u.id USING utf8mb4), CONVERT(u.email USING utf8mb4), u.role, u.created_at, u.disabled_at, CONVERT(u.invite_code_id USING utf8mb4), CONVERT(i.code USING utf8mb4) FROM users u LEFT JOIN invite_codes i ON i.id = u.invite_code_id WHERE u.id = ?",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            {
                Ok(row) => row,
                Err(_) => {
                    let _ = tx.rollback().await;
                    return Err(AdminUserError::Store("load updated user failed".into()));
                }
            };
            if tx.commit().await.is_err() {
                return Err(AdminUserError::Store("commit update user failed".into()));
            }
            let (id, email, role, created_at, disabled_at, invite_code_id, invite_code) = row;
            return Ok(AdminUser {
                id,
                email,
                role,
                created_at,
                disabled_at,
                invite_code_id,
                invite_code,
            });
        }
    }
}

async fn register_with_invite_tx(
    tx: &mut Transaction<'_, MySql>,
    id: &str,
    email: &str,
    password_hash: &str,
    invite_code: &str,
    created_at: &str,
) -> Result<User, TxErr<RegisterError>> {
    let invite: Option<(String, i64, i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), max_uses, used_count, expires_at, revoked_at FROM invite_codes WHERE code = ? FOR UPDATE",
    )
    .bind(invite_code)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((invite_id, max_uses, used_count, expires_at, revoked_at)) = invite else {
        return Err(TxErr::Domain(RegisterError::InviteInvalid));
    };
    if revoked_at.is_some() {
        return Err(TxErr::Domain(RegisterError::InviteRevoked));
    }
    if let Some(expires_at) = expires_at.as_deref() {
        let expired = chrono::DateTime::parse_from_rfc3339(expires_at)
            .map(|dt| dt.with_timezone(&chrono::Utc) <= chrono::Utc::now())
            .unwrap_or(true);
        if expired {
            return Err(TxErr::Domain(RegisterError::InviteExpired));
        }
    }
    if used_count >= max_uses {
        return Err(TxErr::Domain(RegisterError::InviteExhausted));
    }
    let inserted = sqlx::query(
        "INSERT INTO users (id, email, password_hash, created_at, role, disabled_at, invite_code_id) VALUES (?, ?, ?, ?, 'user', NULL, ?)",
    )
    .bind(id)
    .bind(email)
    .bind(password_hash)
    .bind(created_at)
    .bind(&invite_id)
    .execute(&mut **tx)
    .await;
    if let Err(error) = inserted {
        if is_duplicate_for(&error, "uq_users_email") {
            return Err(TxErr::Domain(RegisterError::EmailTaken));
        }
        return Err(TxErr::Db(error));
    }
    let updated = sqlx::query(
        "UPDATE invite_codes SET used_count = used_count + 1 WHERE id = ? AND revoked_at IS NULL AND used_count < max_uses",
    )
    .bind(&invite_id)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(TxErr::Domain(RegisterError::InviteExhausted));
    }
    Ok(User {
        id: id.to_string(),
        email: email.to_string(),
        created_at: created_at.to_string(),
        role: "user".to_string(),
        disabled_at: None,
    })
}

async fn revoke_session_matching(
    pool: &MySqlPool,
    update_sql: &str,
    exists_sql: &str,
    now: &str,
    session_id: &str,
    user_id: Option<&str>,
) -> Result<bool, String> {
    let mut update = sqlx::query(update_sql).bind(now).bind(session_id);
    if let Some(user_id) = user_id {
        update = update.bind(user_id);
    }
    let changed = update
        .execute(pool)
        .await
        .map_err(|_| "revoke session failed".to_string())?
        .rows_affected();
    if changed > 0 {
        return Ok(true);
    }
    let mut exists = sqlx::query_as::<_, (String,)>(exists_sql).bind(session_id);
    if let Some(user_id) = user_id {
        exists = exists.bind(user_id);
    }
    let row = exists
        .fetch_optional(pool)
        .await
        .map_err(|_| "revoke session failed".to_string())?;
    Ok(row.is_some())
}

async fn enroll_harness_tx(
    tx: &mut Transaction<'_, MySql>,
    harness_id: &str,
    name: &str,
    digest: &str,
    credential_digest: &str,
    now: &str,
) -> Result<HarnessRecord, TxErr<EnrollError>> {
    let existing: Option<(String,)> =
        sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM harnesses WHERE id = ?")
            .bind(harness_id)
            .fetch_optional(&mut **tx)
            .await?;
    if existing.is_some() {
        return Err(TxErr::Domain(EnrollError::AlreadyEnrolled));
    }
    let code_id: Option<(String,)> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4) FROM enroll_codes WHERE code_digest = ? AND used_at IS NULL AND expires_at > ? FOR UPDATE",
    )
    .bind(digest)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((code_id,)) = code_id else {
        // Preserve the original error priority: an existing harness id is
        // reported as AlreadyEnrolled even when the supplied code is invalid.
        let existing_after_lock: Option<(String,)> =
            sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM harnesses WHERE id = ?")
                .bind(harness_id)
                .fetch_optional(&mut **tx)
                .await?;
        if existing_after_lock.is_some() {
            return Err(TxErr::Domain(EnrollError::AlreadyEnrolled));
        }
        return Err(TxErr::Domain(EnrollError::InvalidCode));
    };
    let updated = sqlx::query(
        "UPDATE enroll_codes SET used_at = ?, harness_id = ? WHERE id = ? AND used_at IS NULL",
    )
    .bind(now)
    .bind(harness_id)
    .bind(&code_id)
    .execute(&mut **tx)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(TxErr::Domain(EnrollError::InvalidCode));
    }
    let inserted = sqlx::query(
        "INSERT INTO harnesses (id, name, device_credential_digest, last_revision, last_seen, frp_endpoint, last_snapshot_digest, created_at) VALUES (?, ?, ?, 0, NULL, NULL, NULL, ?)",
    )
    .bind(harness_id)
    .bind(name)
    .bind(credential_digest)
    .bind(now)
    .execute(&mut **tx)
    .await;
    if let Err(error) = inserted {
        if is_duplicate_for(&error, "PRIMARY") {
            return Err(TxErr::Domain(EnrollError::AlreadyEnrolled));
        }
        return Err(TxErr::Db(error));
    }
    Ok(HarnessRecord {
        id: harness_id.to_string(),
        name: name.to_string(),
        last_revision: 0,
        last_seen: None,
        frp_endpoint: None,
    })
}

async fn login_harness_tx(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    harness_id: &str,
    name: &str,
    credential_digest: &str,
    now: &str,
) -> Result<HarnessRecord, TxErr<LoginHarnessError>> {
    let locked_user: Option<(Option<String>,)> =
        sqlx::query_as("SELECT disabled_at FROM users WHERE id = ? FOR UPDATE")
            .bind(user_id)
            .fetch_optional(&mut **tx)
            .await?;
    if locked_user.is_none() {
        return Err(TxErr::Domain(LoginHarnessError::InvalidInput(
            "account not found".into(),
        )));
    }
    let existing: Option<(
        String,
        Option<String>,
        String,
        i64,
        Option<String>,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), CONVERT(owner_account_id USING utf8mb4), name, last_revision, last_seen, frp_endpoint, created_at FROM harnesses WHERE id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((
        id,
        owner_account_id,
        existing_name,
        last_revision,
        last_seen,
        frp_endpoint,
        created_at,
    )) = existing
    {
        if owner_account_id.as_deref() != Some(user_id) {
            return Err(TxErr::Domain(LoginHarnessError::AlreadyEnrolled));
        }
        sqlx::query("UPDATE harnesses SET device_credential_digest = ? WHERE id = ?")
            .bind(credential_digest)
            .bind(harness_id)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT IGNORE INTO account_harness_bindings (account_id, harness_id, added_at) VALUES (?, ?, ?)",
        )
        .bind(user_id)
        .bind(harness_id)
        .bind(&created_at)
        .execute(&mut **tx)
        .await?;
        return Ok(HarnessRecord {
            id,
            name: existing_name,
            last_revision,
            last_seen,
            frp_endpoint,
        });
    }
    let policy = crate::policy::effective_policy_on(tx, user_id)
        .await
        .map_err(|error| TxErr::Domain(LoginHarnessError::Store(error)))?;
    if !policy.permissions.allow_bind {
        return Err(TxErr::Domain(LoginHarnessError::InvalidInput(
            "binding harnesses is not allowed by account policy".into(),
        )));
    }
    let bound: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM harnesses WHERE owner_account_id = ?")
        .bind(user_id)
        .fetch_one(&mut **tx)
        .await?;
    if crate::policy::exceeded(bound.0, policy.permissions.max_bound_harnesses) {
        return Err(TxErr::Domain(LoginHarnessError::BoundLimit {
            used: bound.0,
            limit: policy.permissions.max_bound_harnesses.unwrap_or(0),
        }));
    }
    let inserted = sqlx::query(
        "INSERT INTO harnesses (id, name, device_credential_digest, last_revision, last_seen, frp_endpoint, last_snapshot_digest, created_at, owner_account_id) VALUES (?, ?, ?, 0, NULL, NULL, NULL, ?, ?)",
    )
    .bind(harness_id)
    .bind(name)
    .bind(credential_digest)
    .bind(now)
    .bind(user_id)
    .execute(&mut **tx)
    .await;
    if let Err(error) = inserted {
        if is_duplicate_for(&error, "PRIMARY") {
            return Err(TxErr::Domain(LoginHarnessError::AlreadyEnrolled));
        }
        return Err(TxErr::Db(error));
    }
    sqlx::query(
        "INSERT IGNORE INTO account_harness_bindings (account_id, harness_id, added_at) VALUES (?, ?, ?)",
    )
    .bind(user_id)
    .bind(harness_id)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(HarnessRecord {
        id: harness_id.to_string(),
        name: name.to_string(),
        last_revision: 0,
        last_seen: None,
        frp_endpoint: None,
    })
}

async fn sync_harness_tx(
    tx: &mut Transaction<'_, MySql>,
    master_key: &[u8; 32],
    harness_id: &str,
    name: &str,
    revision: i64,
    normalized: &[SyncKeyInput],
    snapshot_digest: &str,
    now: &str,
) -> Result<SyncOutcome, TxErr<SyncError>> {
    let current: Option<(i64, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT last_revision, CONVERT(last_snapshot_digest USING utf8mb4), CONVERT(owner_account_id USING utf8mb4), created_at FROM harnesses WHERE id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((current_revision, current_digest, owner_account_id, created_at)) = current else {
        return Err(TxErr::Domain(SyncError::Forbidden));
    };
    if revision < current_revision {
        return Err(TxErr::Domain(SyncError::StaleRevision));
    }
    if revision == current_revision {
        if current_digest.as_deref() == Some(snapshot_digest) {
            sqlx::query("UPDATE harnesses SET last_seen = ?, name = ? WHERE id = ?")
                .bind(now)
                .bind(name)
                .bind(harness_id)
                .execute(&mut **tx)
                .await?;
            return Ok(SyncOutcome {
                accepted_revision: revision,
                idempotent: true,
            });
        }
        return Err(TxErr::Domain(SyncError::RevisionConflict));
    }

    // Existing rows for this harness.
    let rows: Vec<(String, String, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT CONVERT(key_id USING utf8mb4), name, revoked_at, CONVERT(token_digest USING utf8mb4), CONVERT(account_id USING utf8mb4) FROM api_keys WHERE harness_id = ?",
        )
        .bind(harness_id)
        .fetch_all(&mut **tx)
        .await?;
    let mut existing: HashMap<String, (String, Option<String>, Option<String>, Option<String>)> =
        HashMap::new();
    for (id, key_name, revoked_at, token_digest, account_id) in rows {
        existing.insert(id, (key_name, revoked_at, token_digest, account_id));
    }
    let present: HashSet<String> = normalized.iter().map(|key| key.id.clone()).collect();

    for key in normalized {
        let previous = existing.get(&key.id).cloned();
        match (previous, key.revoked_at.clone()) {
            // Tombstones can never be revived.
            (Some((_, Some(_), _, _)), None) => {
                return Err(TxErr::Domain(SyncError::TombstoneRevive));
            }
            (Some((_, Some(_), _, _)), Some(_)) => {
                // Already revoked: keep the original tombstone, never
                // accept a new token for it.
            }
            (Some((_, None, _, _)), Some(revoked_at)) => {
                sqlx::query(
                    "UPDATE api_keys SET name = ?, revoked_at = ?, token_ciphertext = NULL, updated_at = ? WHERE harness_id = ? AND key_id = ?",
                )
                .bind(&key.name)
                .bind(&revoked_at)
                .bind(now)
                .bind(harness_id)
                .bind(&key.id)
                .execute(&mut **tx)
                .await?;
            }
            (Some((_, None, _, _)), None) => {
                let token = key.token.as_deref().ok_or_else(|| {
                    TxErr::Domain(SyncError::InvalidInput("missing token".into()))
                })?;
                let digest = token_digest(token);
                ensure_token_free(&mut **tx, &digest, harness_id, &key.id).await?;
                let ciphertext =
                    encrypt_server_secret(master_key, key_aad(harness_id, &key.id), token)
                        .map_err(|_| {
                            TxErr::Domain(SyncError::Store("encrypt key failed".into()))
                        })?;
                let result = sqlx::query(
                    "UPDATE api_keys SET name = ?, token_digest = ?, token_ciphertext = ?, updated_at = ?, account_id = COALESCE(account_id, ?) WHERE harness_id = ? AND key_id = ?",
                )
                .bind(&key.name)
                .bind(&digest)
                .bind(&ciphertext)
                .bind(now)
                .bind(owner_account_id.as_deref())
                .bind(harness_id)
                .bind(&key.id)
                .execute(&mut **tx)
                .await;
                if let Err(error) = result {
                    return Err(map_api_key_write_error(error));
                }
            }
            (None, Some(revoked_at)) => {
                let result = sqlx::query(
                    "INSERT INTO api_keys (harness_id, key_id, token_digest, token_ciphertext, name, account_id, revoked_at, updated_at) VALUES (?, ?, NULL, NULL, ?, NULL, ?, ?)",
                )
                .bind(harness_id)
                .bind(&key.id)
                .bind(&key.name)
                .bind(&revoked_at)
                .bind(now)
                .execute(&mut **tx)
                .await;
                if let Err(error) = result {
                    return Err(map_api_key_write_error(error));
                }
            }
            (None, None) => {
                let token = key.token.as_deref().ok_or_else(|| {
                    TxErr::Domain(SyncError::InvalidInput("missing token".into()))
                })?;
                let digest = token_digest(token);
                ensure_token_free(&mut **tx, &digest, harness_id, &key.id).await?;
                let ciphertext =
                    encrypt_server_secret(master_key, key_aad(harness_id, &key.id), token)
                        .map_err(|_| {
                            TxErr::Domain(SyncError::Store("encrypt key failed".into()))
                        })?;
                let result = sqlx::query(
                    "INSERT INTO api_keys (harness_id, key_id, token_digest, token_ciphertext, name, account_id, revoked_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, NULL, ?)",
                )
                .bind(harness_id)
                .bind(&key.id)
                .bind(&digest)
                .bind(&ciphertext)
                .bind(&key.name)
                .bind(owner_account_id.as_deref())
                .bind(now)
                .execute(&mut **tx)
                .await;
                if let Err(error) = result {
                    return Err(map_api_key_write_error(error));
                }
            }
        }
    }
    // Missing keys in the full snapshot become revoked, processed in stable
    // key-id order.
    let mut missing_ids: Vec<String> = existing
        .iter()
        .filter(|(id, (_, revoked_at, _, _))| revoked_at.is_none() && !present.contains(*id))
        .map(|(id, _)| id.clone())
        .collect();
    missing_ids.sort();
    for id in missing_ids {
        sqlx::query(
            "UPDATE api_keys SET revoked_at = ?, token_ciphertext = NULL, updated_at = ? WHERE harness_id = ? AND key_id = ?",
        )
        .bind(now)
        .bind(now)
        .bind(harness_id)
        .bind(&id)
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query(
        "UPDATE harnesses SET name = ?, last_revision = ?, last_seen = ?, last_snapshot_digest = ? WHERE id = ?",
    )
    .bind(name)
    .bind(revision)
    .bind(now)
    .bind(snapshot_digest)
    .bind(harness_id)
    .execute(&mut **tx)
    .await?;
    if let Some(owner) = owner_account_id.as_deref() {
        sqlx::query(
            "INSERT IGNORE INTO account_harness_bindings (account_id, harness_id, added_at) VALUES (?, ?, ?)",
        )
        .bind(owner)
        .bind(harness_id)
        .bind(&created_at)
        .execute(&mut **tx)
        .await?;
    }
    Ok(SyncOutcome {
        accepted_revision: revision,
        idempotent: false,
    })
}

async fn claim_key_tx(
    tx: &mut Transaction<'_, MySql>,
    user_id: &str,
    digest: &str,
    now: &str,
) -> Result<(String, String), TxErr<ClaimError>> {
    let row: Option<(String, String, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT CONVERT(k.harness_id USING utf8mb4), CONVERT(k.key_id USING utf8mb4), k.revoked_at, CONVERT(k.account_id USING utf8mb4), h.created_at FROM api_keys k JOIN harnesses h ON h.id = k.harness_id WHERE k.token_digest = ? FOR UPDATE",
    )
    .bind(digest)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((harness_id, key_id, revoked_at, account_id, harness_created_at)) = row else {
        return Err(TxErr::Domain(ClaimError::NotFound));
    };
    if revoked_at.is_some() {
        return Err(TxErr::Domain(ClaimError::NotFound));
    }
    let already_bound = match account_id.as_deref() {
        Some(owner) if owner != user_id => {
            return Err(TxErr::Domain(ClaimError::Conflict));
        }
        Some(_) => true,
        None => {
            let held: (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM api_keys WHERE harness_id = ? AND account_id = ? AND revoked_at IS NULL",
            )
            .bind(&harness_id)
            .bind(user_id)
            .fetch_one(&mut **tx)
            .await?;
            let changed = sqlx::query(
                "UPDATE api_keys SET account_id = ? WHERE harness_id = ? AND key_id = ? AND revoked_at IS NULL AND account_id IS NULL",
            )
            .bind(user_id)
            .bind(&harness_id)
            .bind(&key_id)
            .execute(&mut **tx)
            .await?
            .rows_affected();
            if changed == 0 {
                return Err(TxErr::Domain(ClaimError::Conflict));
            }
            held.0 > 0
        }
    };
    // First time this device joins the account: record now. Historical rows
    // without a binding fall back to registration time.
    let added_at = if already_bound {
        &harness_created_at
    } else {
        now
    };
    sqlx::query(
        "INSERT IGNORE INTO account_harness_bindings (account_id, harness_id, added_at) VALUES (?, ?, ?)",
    )
    .bind(user_id)
    .bind(&harness_id)
    .bind(added_at)
    .execute(&mut **tx)
    .await?;
    Ok((harness_id, key_id))
}

async fn ensure_token_free(
    conn: &mut MySqlConnection,
    digest: &str,
    harness_id: &str,
    key_id: &str,
) -> Result<(), TxErr<SyncError>> {
    let owner: Option<(String, String)> =
        sqlx::query_as(
        "SELECT CONVERT(harness_id USING utf8mb4), CONVERT(key_id USING utf8mb4) FROM api_keys WHERE token_digest = ?",
    )
            .bind(digest)
            .fetch_optional(conn)
            .await?;
    match owner {
        Some((owner_harness, owner_key)) if owner_harness != harness_id || owner_key != key_id => {
            Err(TxErr::Domain(SyncError::TokenConflict))
        }
        _ => Ok(()),
    }
}

fn map_api_key_write_error(error: sqlx::Error) -> TxErr<SyncError> {
    if is_duplicate_for(&error, "uq_api_keys_token_digest") {
        TxErr::Domain(SyncError::TokenConflict)
    } else {
        TxErr::Db(error)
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

fn device_aad(account_id: &str, device_row_id: &str) -> String {
    format!("xgrass-server-device-v1:{account_id}:{device_row_id}")
}

fn master_key_path(data_dir: &Path) -> PathBuf {
    if let Ok(value) = std::env::var("XGRASS_SERVER_MASTER_KEY_FILE") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    data_dir.join("server-master.key")
}

async fn database_url_from_env() -> Result<String, String> {
    match std::env::var(DATABASE_URL_VAR) {
        Ok(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                Err(format!(
                    "{DATABASE_URL_VAR} is required and must not be blank (database configuration phase)"
                ))
            } else {
                Ok(trimmed.to_string())
            }
        }
        Err(_) => Err(format!(
            "{DATABASE_URL_VAR} is required (database configuration phase)"
        )),
    }
}

fn parse_database_url(raw: &str) -> Result<MySqlConnectOptions, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "{DATABASE_URL_VAR} is required and must not be blank (database configuration phase)"
        ));
    }
    let parsed = Url::parse(trimmed).map_err(|_| {
        format!("invalid {DATABASE_URL_VAR}: expected mysql:// URL (database configuration phase)")
    })?;
    if parsed.scheme() != "mysql" {
        return Err(format!(
            "invalid {DATABASE_URL_VAR}: scheme must be mysql:// (database configuration phase)"
        ));
    }
    if parsed
        .host_str()
        .map(|host| host.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(format!(
            "invalid {DATABASE_URL_VAR}: host is required (database configuration phase)"
        ));
    }
    let database = parsed.path().trim_matches('/');
    if database.is_empty() {
        return Err(format!(
            "invalid {DATABASE_URL_VAR}: database name is required (database configuration phase)"
        ));
    }
    trimmed.parse::<MySqlConnectOptions>().map_err(|_| {
        format!("invalid {DATABASE_URL_VAR}: unsupported MySQL URL (database configuration phase)")
    })
}

async fn has_existing_data(pool: &MySqlPool) -> Result<bool, String> {
    let row = sqlx::query(
        "SELECT (SELECT COUNT(*) FROM users) + (SELECT COUNT(*) FROM sessions) + (SELECT COUNT(*) FROM harnesses) + (SELECT COUNT(*) FROM api_keys) + (SELECT COUNT(*) FROM enroll_codes) + (SELECT COUNT(*) FROM harness_frp) + (SELECT COUNT(*) FROM invite_codes) AS total",
    )
    .fetch_one(pool)
    .await
    .map_err(|_| {
        format!("inspect existing server data failed for {DATABASE_URL_VAR} (schema phase)")
    })?;
    let total: i64 = row.try_get("total").map_err(|_| {
        format!("inspect existing server data failed for {DATABASE_URL_VAR} (schema phase)")
    })?;
    Ok(total > 0)
}

fn load_or_create_master_key(path: &Path, has_existing_data: bool) -> Result<[u8; 32], String> {
    if path.exists() {
        return read_master_key(path);
    }
    if has_existing_data {
        return Err(format!(
            "server master key {} is missing but the database already contains server data or encrypted credentials; restore the original key file before starting",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|_| format!("create server master key dir {} failed", parent.display()))?;
        }
    }
    let mut lock_name: OsString = path.as_os_str().to_os_string();
    lock_name.push(".lock");
    let lock_path = PathBuf::from(lock_name);
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|_| format!("open server master key lock {} failed", lock_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o600));
    }
    {
        use fs4::fs_std::FileExt;
        lock_file
            .lock_exclusive()
            .map_err(|_| format!("lock server master key {} failed", path.display()))?;
    }
    if path.exists() {
        return read_master_key(path);
    }
    let key = random_bytes(32);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&key);
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let write_result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .map_err(|_| format!("create server master key temp {} failed", temp.display()))?;
        file.write_all(encoded.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|_| format!("write server master key {} failed", temp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(_) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!(
            "install server master key {} failed",
            path.display()
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&key);
    Ok(out)
}

fn read_master_key(path: &Path) -> Result<[u8; 32], String> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| format!("read server master key {} failed", path.display()))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text.trim().as_bytes())
        .map_err(|_| format!("decode server master key {} failed", path.display()))?;
    if bytes.len() != 32 {
        return Err(format!(
            "server master key {} has {} bytes; expected 32",
            path.display(),
            bytes.len()
        ));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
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

fn mysql_error_code(error: &sqlx::Error) -> Option<u16> {
    match error {
        sqlx::Error::Database(db) => db
            .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
            .map(sqlx::mysql::MySqlDatabaseError::number),
        _ => None,
    }
}

pub(crate) fn mysql_error_code_pub(error: &sqlx::Error) -> Option<u16> {
    mysql_error_code(error)
}

fn mysql_error_mentions(error: &sqlx::Error, needle: &str) -> bool {
    match error {
        sqlx::Error::Database(db) => db.message().contains(needle),
        _ => false,
    }
}

fn is_duplicate_for(error: &sqlx::Error, constraint: &str) -> bool {
    mysql_error_code(error) == Some(1062) && mysql_error_mentions(error, constraint)
}

fn is_retryable_db_error(error: &sqlx::Error) -> bool {
    matches!(mysql_error_code(error), Some(1205) | Some(1213))
}

async fn retry_delay(attempt: u32) {
    tokio::time::sleep(Duration::from_millis(20 * u64::from(attempt))).await;
}

const CREATE_TABLES: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS users (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        email VARCHAR(254) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        password_hash TEXT NOT NULL,
        created_at VARCHAR(32) NOT NULL,
        role VARCHAR(16) NOT NULL DEFAULT 'user',
        disabled_at VARCHAR(32) NULL,
        invite_code_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_users_email (email),
        KEY idx_users_invite_code (invite_code_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS invite_codes (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        code VARCHAR(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        max_uses INT NOT NULL DEFAULT 1,
        used_count INT NOT NULL DEFAULT 0,
        expires_at VARCHAR(32) NULL,
        note VARCHAR(255) NULL,
        created_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        created_at VARCHAR(32) NOT NULL,
        revoked_at VARCHAR(32) NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_invite_codes_code (code),
        KEY idx_invite_codes_created (created_at)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS sessions (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        user_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        token_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        kind VARCHAR(32) NOT NULL DEFAULT 'session',
        name VARCHAR(255) NULL,
        scopes TEXT NOT NULL,
        csrf_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
        created_at VARCHAR(32) NOT NULL,
        expires_at VARCHAR(32) NOT NULL,
        revoked_at VARCHAR(64) NULL,
        last_used_at VARCHAR(32) NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_sessions_token_digest (token_digest),
        KEY idx_sessions_user_kind_created (user_id, kind, created_at, id),
        CONSTRAINT fk_sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS harnesses (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        name VARCHAR(255) NOT NULL,
        device_credential_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        last_revision BIGINT NOT NULL DEFAULT 0,
        last_seen VARCHAR(32) NULL,
        frp_endpoint TEXT NULL,
        frp_protocol VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
        frp_local_enabled TINYINT NOT NULL DEFAULT 0,
        last_snapshot_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
        created_at VARCHAR(32) NOT NULL,
        owner_account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_harnesses_device_credential_digest (device_credential_digest)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS api_keys (
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        key_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        token_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
        token_ciphertext MEDIUMTEXT NULL,
        name VARCHAR(255) NOT NULL,
        account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        revoked_at VARCHAR(512) NULL,
        updated_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (harness_id, key_id),
        UNIQUE KEY uq_api_keys_token_digest (token_digest),
        KEY idx_api_keys_account_revoked (account_id, revoked_at),
        CONSTRAINT fk_api_keys_harness FOREIGN KEY (harness_id) REFERENCES harnesses (id) ON DELETE CASCADE,
        CONSTRAINT fk_api_keys_account FOREIGN KEY (account_id) REFERENCES users (id) ON DELETE SET NULL
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS account_harness_bindings (
        account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        added_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (account_id, harness_id),
        KEY idx_account_harness_bindings_harness (harness_id),
        CONSTRAINT fk_account_harness_bindings_account FOREIGN KEY (account_id) REFERENCES users (id) ON DELETE CASCADE,
        CONSTRAINT fk_account_harness_bindings_harness FOREIGN KEY (harness_id) REFERENCES harnesses (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS enroll_codes (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        code_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        created_at VARCHAR(32) NOT NULL,
        expires_at VARCHAR(32) NOT NULL,
        used_at VARCHAR(32) NULL,
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_enroll_codes_code_digest (code_digest)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS harness_frp (
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        proxy_name VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        domain VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NULL,
        credential_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        credential_ciphertext MEDIUMTEXT NOT NULL,
        expires_at VARCHAR(32) NOT NULL,
        probe_challenge VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NULL,
        ready_at VARCHAR(32) NULL,
        lease_expires_at VARCHAR(32) NULL,
        last_probe_at VARCHAR(32) NULL,
        last_probe_error VARCHAR(255) NULL,
        revoked_at VARCHAR(32) NULL,
        session_generation BIGINT NOT NULL DEFAULT 0,
        last_run_id VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NULL,
        updated_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (harness_id),
        UNIQUE KEY uq_harness_frp_proxy_name (proxy_name),
        UNIQUE KEY uq_harness_frp_domain (domain),
        CONSTRAINT fk_harness_frp_harness FOREIGN KEY (harness_id) REFERENCES harnesses (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS devices (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        platform VARCHAR(32) NOT NULL,
        device_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        provider VARCHAR(16) NOT NULL,
        token_ciphertext MEDIUMTEXT NULL,
        notify_prefs VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NULL,
        last_seen VARCHAR(32) NOT NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_devices_device_id (device_id),
        KEY idx_devices_account (account_id, id),
        CONSTRAINT fk_devices_account FOREIGN KEY (account_id) REFERENCES users (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS harness_notify_events (
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        kind VARCHAR(32) NOT NULL,
        event_id VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        received_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (harness_id, event_id, kind),
        CONSTRAINT fk_harness_notify_harness FOREIGN KEY (harness_id) REFERENCES harnesses (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS harness_relay (
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        label VARCHAR(63) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        local_enabled TINYINT NOT NULL DEFAULT 0,
        owner_revoked TINYINT NOT NULL DEFAULT 0,
        policy_epoch BIGINT NOT NULL DEFAULT 0,
        protocol VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL,
        last_status_at VARCHAR(32) NULL,
        created_at VARCHAR(32) NOT NULL,
        updated_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (harness_id),
        UNIQUE KEY uq_harness_relay_label (label),
        CONSTRAINT fk_harness_relay_harness FOREIGN KEY (harness_id) REFERENCES harnesses (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS relay_runtime_settings (
        singleton TINYINT NOT NULL,
        enabled TINYINT NOT NULL DEFAULT 1,
        pilot_nodes TEXT NOT NULL,
        updated_at VARCHAR(32) NOT NULL,
        updated_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (singleton)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS client_installations (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        user_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        credential_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        client_kind VARCHAR(32) NOT NULL,
        label VARCHAR(160) NULL,
        created_at VARCHAR(32) NOT NULL,
        last_seen_at VARCHAR(32) NOT NULL,
        revoked_at VARCHAR(32) NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_client_installations_credential (credential_digest),
        KEY idx_client_installations_user (user_id, revoked_at),
        CONSTRAINT fk_client_installations_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS policy_templates (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        name VARCHAR(128) NOT NULL,
        allow_login TINYINT NOT NULL DEFAULT 1,
        allow_bind TINYINT NOT NULL DEFAULT 1,
        allow_host_relay TINYINT NOT NULL DEFAULT 1,
        allow_remote_access TINYINT NOT NULL DEFAULT 1,
        allow_shared_access TINYINT NOT NULL DEFAULT 1,
        max_bound_harnesses BIGINT NULL,
        max_online_harnesses BIGINT NULL,
        max_login_clients BIGINT NULL,
        max_remote_sessions BIGINT NULL,
        is_builtin TINYINT NOT NULL DEFAULT 0,
        is_default TINYINT NOT NULL DEFAULT 0,
        version BIGINT NOT NULL DEFAULT 1,
        created_at VARCHAR(32) NOT NULL,
        updated_at VARCHAR(32) NOT NULL,
        updated_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_policy_templates_name (name),
        KEY idx_policy_templates_default (is_default)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS account_policies (
        account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        template_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        allow_login TINYINT NULL,
        allow_bind TINYINT NULL,
        allow_host_relay TINYINT NULL,
        allow_remote_access TINYINT NULL,
        allow_shared_access TINYINT NULL,
        max_bound_harnesses BIGINT NULL,
        max_online_harnesses BIGINT NULL,
        max_login_clients BIGINT NULL,
        max_remote_sessions BIGINT NULL,
        version BIGINT NOT NULL DEFAULT 1,
        created_at VARCHAR(32) NOT NULL,
        updated_at VARCHAR(32) NOT NULL,
        updated_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        PRIMARY KEY (account_id),
        KEY idx_account_policies_template (template_id),
        CONSTRAINT fk_account_policies_account FOREIGN KEY (account_id) REFERENCES users (id) ON DELETE CASCADE
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS access_bans (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        subject_type VARCHAR(16) NOT NULL,
        subject_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        scope VARCHAR(16) NOT NULL DEFAULT 'all',
        reason VARCHAR(512) NOT NULL,
        created_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        created_at VARCHAR(32) NOT NULL,
        starts_at VARCHAR(32) NOT NULL,
        expires_at VARCHAR(32) NULL,
        lifted_by VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        lifted_at VARCHAR(32) NULL,
        lift_reason VARCHAR(512) NULL,
        PRIMARY KEY (id),
        KEY idx_access_bans_subject (subject_type, subject_id, lifted_at),
        KEY idx_access_bans_expiry (expires_at)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS relay_access_sessions (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        access_token_digest CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        user_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        client_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        login_session_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        key_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        origin VARCHAR(255) NOT NULL,
        policy_version BIGINT NOT NULL DEFAULT 0,
        generation BIGINT NOT NULL DEFAULT 0,
        status VARCHAR(16) NOT NULL DEFAULT 'active',
        created_at VARCHAR(32) NOT NULL,
        expires_at VARCHAR(32) NOT NULL,
        renew_after VARCHAR(32) NOT NULL,
        ended_at VARCHAR(32) NULL,
        end_reason VARCHAR(64) NULL,
        PRIMARY KEY (id),
        UNIQUE KEY uq_relay_access_token (access_token_digest),
        KEY idx_relay_access_user_status (user_id, status, expires_at),
        KEY idx_relay_access_harness (harness_id, status),
        KEY idx_relay_access_login (login_session_id, status),
        KEY idx_relay_access_client (client_id, status),
        KEY idx_relay_access_key (harness_id, key_id, status)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS relay_usage_daily (
        day CHAR(10) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        visitor_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        harness_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        client_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        upload_bytes BIGINT NOT NULL DEFAULT 0,
        download_bytes BIGINT NOT NULL DEFAULT 0,
        requests BIGINT NOT NULL DEFAULT 0,
        updated_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (day, visitor_id, harness_id, client_id),
        KEY idx_relay_usage_harness (day, harness_id),
        KEY idx_relay_usage_visitor (visitor_id, day)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS relay_usage_batches (
        batch_id VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,
        applied_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (batch_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
    "CREATE TABLE IF NOT EXISTS admin_audit_logs (
        id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NOT NULL,
        actor_user_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        action VARCHAR(64) NOT NULL,
        target_type VARCHAR(32) NOT NULL,
        target_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL,
        summary VARCHAR(512) NOT NULL,
        outcome VARCHAR(32) NOT NULL,
        correlation_id VARCHAR(64) NOT NULL,
        created_at VARCHAR(32) NOT NULL,
        PRIMARY KEY (id),
        KEY idx_admin_audit_created (created_at, id),
        KEY idx_admin_audit_actor (actor_user_id, created_at),
        KEY idx_admin_audit_target (target_type, target_id)
    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci",
];

async fn migrate(pool: &MySqlPool) -> Result<(), String> {
    for statement in CREATE_TABLES {
        sqlx::query(statement).execute(pool).await.map_err(|_| {
            format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (schema phase)")
        })?;
    }
    ensure_column(
        pool,
        "users",
        "role",
        "ALTER TABLE users ADD COLUMN role VARCHAR(16) NOT NULL DEFAULT 'user'",
    )
    .await?;
    ensure_column(
        pool,
        "users",
        "disabled_at",
        "ALTER TABLE users ADD COLUMN disabled_at VARCHAR(32) NULL",
    )
    .await?;
    ensure_column(
        pool,
        "users",
        "invite_code_id",
        "ALTER TABLE users ADD COLUMN invite_code_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL",
    )
    .await?;
    ensure_column(
        pool,
        "harnesses",
        "owner_account_id",
        "ALTER TABLE harnesses ADD COLUMN owner_account_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL",
    )
    .await?;
    ensure_column(
        pool,
        "harnesses",
        "frp_protocol",
        "ALTER TABLE harnesses ADD COLUMN frp_protocol VARCHAR(64) CHARACTER SET ascii COLLATE ascii_bin NULL",
    )
    .await?;
    ensure_column(
        pool,
        "harnesses",
        "frp_local_enabled",
        "ALTER TABLE harnesses ADD COLUMN frp_local_enabled TINYINT NOT NULL DEFAULT 0",
    )
    .await?;
    for (column, alter) in [
        (
            "domain",
            "ALTER TABLE harness_frp ADD COLUMN domain VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NULL",
        ),
        (
            "probe_challenge",
            "ALTER TABLE harness_frp ADD COLUMN probe_challenge VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NULL",
        ),
        (
            "ready_at",
            "ALTER TABLE harness_frp ADD COLUMN ready_at VARCHAR(32) NULL",
        ),
        (
            "lease_expires_at",
            "ALTER TABLE harness_frp ADD COLUMN lease_expires_at VARCHAR(32) NULL",
        ),
        (
            "last_probe_at",
            "ALTER TABLE harness_frp ADD COLUMN last_probe_at VARCHAR(32) NULL",
        ),
        (
            "last_probe_error",
            "ALTER TABLE harness_frp ADD COLUMN last_probe_error VARCHAR(255) NULL",
        ),
        (
            "revoked_at",
            "ALTER TABLE harness_frp ADD COLUMN revoked_at VARCHAR(32) NULL",
        ),
        (
            "session_generation",
            "ALTER TABLE harness_frp ADD COLUMN session_generation BIGINT NOT NULL DEFAULT 0",
        ),
        (
            "last_run_id",
            "ALTER TABLE harness_frp ADD COLUMN last_run_id VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NULL",
        ),
    ] {
        ensure_column(pool, "harness_frp", column, alter).await?;
    }
    ensure_index(
        pool,
        "harness_frp",
        "uq_harness_frp_domain",
        "ALTER TABLE harness_frp ADD UNIQUE KEY uq_harness_frp_domain (domain)",
    )
    .await?;
    // A control-plane restart never publishes addresses from memory/DB state:
    // every endpoint must be re-established by an authenticated probe.
    sqlx::query("UPDATE harnesses SET frp_endpoint = NULL WHERE frp_endpoint IS NOT NULL")
        .execute(pool)
        .await
        .map_err(|_| {
            format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (frp reset)")
        })?;
    // Seed the built-in default template once. It preserves existing local
    // capabilities; operators must explicitly confirm/tighten limits before
    // enabling public relay.
    let now = now_utc();
    sqlx::query(
        "INSERT IGNORE INTO policy_templates (id, name, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, is_builtin, is_default, version, created_at, updated_at, updated_by) VALUES (?, 'Default', 1, 1, 1, 1, 1, NULL, NULL, NULL, NULL, 1, 1, 1, ?, ?, NULL)",
    )
    .bind(crate::policy::DEFAULT_TEMPLATE_ID)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|_| {
        format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (policy default)")
    })?;
    sqlx::query(
        "INSERT IGNORE INTO policy_templates (id, name, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, is_builtin, is_default, version, created_at, updated_at, updated_by) VALUES (?, 'Starter', 1, 1, 1, 1, 0, 2, 1, 3, 1, 1, 0, 1, ?, ?, NULL)",
    )
    .bind(crate::policy::STARTER_TEMPLATE_ID)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|_| {
        format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (policy starter)")
    })?;
    ensure_column(
        pool,
        "devices",
        "notify_prefs",
        "ALTER TABLE devices ADD COLUMN notify_prefs VARCHAR(255) CHARACTER SET ascii COLLATE ascii_bin NULL",
    )
    .await?;
    ensure_column(
        pool,
        "sessions",
        "client_id",
        "ALTER TABLE sessions ADD COLUMN client_id VARCHAR(128) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_bin NULL",
    )
    .await?;
    sqlx::query(
        "UPDATE harness_relay SET local_enabled = 0, owner_revoked = 0, policy_epoch = policy_epoch + 1 WHERE local_enabled <> 0 OR owner_revoked <> 0",
    )
    .execute(pool)
    .await
    .map_err(|_| {
        format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (relay reset)")
    })?;
    sqlx::query(
        "UPDATE relay_access_sessions SET status = 'interrupted', ended_at = COALESCE(ended_at, ?), end_reason = COALESCE(end_reason, 'server_restart') WHERE status = 'active'",
    )
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|_| {
        format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (relay sessions reset)")
    })?;
    sqlx::query(
        "UPDATE harness_frp SET ready_at = NULL, lease_expires_at = NULL WHERE ready_at IS NOT NULL OR lease_expires_at IS NOT NULL",
    )
    .execute(pool)
    .await
    .map_err(|_| format!("initialize MySQL schema failed for {DATABASE_URL_VAR} (frp reset)"))?;
    Ok(())
}

async fn ensure_index(
    pool: &MySqlPool,
    table: &str,
    index: &str,
    alter_sql: &str,
) -> Result<(), String> {
    let exists: Option<(i64,)> = sqlx::query_as(
        "SELECT COUNT(*) FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? AND INDEX_NAME = ?",
    )
    .bind(table)
    .bind(index)
    .fetch_optional(pool)
    .await
    .map_err(|_| format!("inspect MySQL schema failed for {DATABASE_URL_VAR} (schema phase)"))?;
    if exists.map(|(count,)| count > 0).unwrap_or(false) {
        return Ok(());
    }
    match sqlx::query(alter_sql).execute(pool).await {
        Ok(_) => Ok(()),
        Err(error) if mysql_error_code(&error) == Some(1061) => Ok(()),
        Err(_) => Err(format!(
            "migrate MySQL schema failed for {DATABASE_URL_VAR} (schema phase)"
        )),
    }
}

async fn ensure_column(
    pool: &MySqlPool,
    table: &str,
    column: &str,
    alter_sql: &str,
) -> Result<(), String> {
    let exists: Option<(i64,)> = sqlx::query_as(
        "SELECT COUNT(*) FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? AND COLUMN_NAME = ?",
    )
    .bind(table)
    .bind(column)
    .fetch_optional(pool)
    .await
    .map_err(|_| format!("inspect MySQL schema failed for {DATABASE_URL_VAR} (schema phase)"))?;
    if exists.map(|(count,)| count > 0).unwrap_or(false) {
        return Ok(());
    }
    let result = sqlx::query(alter_sql).execute(pool).await;
    match result {
        Ok(_) => Ok(()),
        Err(error) if mysql_error_code(&error) == Some(1060) => Ok(()),
        Err(_) => Err(format!(
            "migrate MySQL schema failed for {DATABASE_URL_VAR} (schema phase)"
        )),
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;

#[cfg(test)]
mod tests {
    use super::test_support::{with_mysql_database, TestDatabase};
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Barrier;

    async fn open_test_store(db: &TestDatabase, dir: &Path) -> ServerStore {
        ServerStore::open_url(db.url(), dir)
            .await
            .expect("open isolated MySQL server store")
    }

    async fn enroll(
        store: &ServerStore,
        id: &str,
        name: &str,
    ) -> Result<(HarnessRecord, String), EnrollError> {
        let (code, _) = store.issue_enroll_code(120).await.unwrap();
        store.enroll_harness(id, name, &code).await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_user_login_enrolls_and_auto_claims_keys() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_test_store(&db, &temp.path().join("data")).await;
            let user_a = store
                .create_user("login-a@example.com", "hash")
                .await
                .unwrap();
            let user_b = store
                .create_user("login-b@example.com", "hash")
                .await
                .unwrap();

            let (harness, credential_a) = store
                .login_harness(&user_a.id, "h_login_node", "Login Node")
                .await
                .unwrap();
            assert_eq!(harness.id, "h_login_node");
            assert!(credential_a.starts_with("xgd_"));
            let synced = store
                .sync_harness(
                    &harness,
                    "h_login_node",
                    "Login Node",
                    1,
                    &[SyncKeyInput {
                        id: "key_login_default".into(),
                        name: "Default".into(),
                        token: Some("xg_login_node_default_token".into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            assert_eq!(synced.accepted_revision, 1);
            let keys_a = store.list_user_keys(&user_a.id).await.unwrap();
            assert_eq!(keys_a.len(), 1);
            assert_eq!(keys_a[0].token, "xg_login_node_default_token");
            assert_eq!(keys_a[0].harness_id, "h_login_node");
            let login_created_at: (String,) =
                sqlx::query_as("SELECT created_at FROM harnesses WHERE id = ?")
                    .bind("h_login_node")
                    .fetch_one(store.pool())
                    .await
                    .unwrap();
            assert_eq!(
                keys_a[0].added_at.as_deref(),
                Some(login_created_at.0.as_str())
            );
            let login_added_at = keys_a[0].added_at.clone();

            // Another account cannot claim the same harness id.
            assert!(matches!(
                store
                    .login_harness(&user_b.id, "h_login_node", "Hijack")
                    .await,
                Err(LoginHarnessError::AlreadyEnrolled)
            ));

            // enroll-code nodes keep no owner: synced keys need manual claim,
            // and account login cannot take the harness id over.
            let (code_harness, _) = enroll(&store, "h_enroll_code_node", "Code Node")
                .await
                .unwrap();
            store
                .sync_harness(
                    &code_harness,
                    "h_enroll_code_node",
                    "Code Node",
                    1,
                    &[SyncKeyInput {
                        id: "key_code_default".into(),
                        name: "Code Default".into(),
                        token: Some("xg_enroll_code_default_token".into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            let keys_a = store.list_user_keys(&user_a.id).await.unwrap();
            assert!(!keys_a
                .iter()
                .any(|key| key.token == "xg_enroll_code_default_token"));
            assert!(matches!(
                store
                    .login_harness(&user_a.id, "h_enroll_code_node", "Takeover")
                    .await,
                Err(LoginHarnessError::AlreadyEnrolled)
            ));
            // Make registration time old so the later claim time is distinct.
            sqlx::query("UPDATE harnesses SET created_at = ? WHERE id = ?")
                .bind("2001-01-01T00:00:00Z")
                .bind("h_enroll_code_node")
                .execute(store.pool())
                .await
                .unwrap();
            let claimed = store
                .claim_key(&user_a.id, "xg_enroll_code_default_token")
                .await
                .unwrap();
            assert_eq!(claimed.token, "xg_enroll_code_default_token");
            let claimed_added_at = claimed.added_at.clone().expect("claim added_at");
            assert_ne!(claimed_added_at, "2001-01-01T00:00:00Z");
            let keys_a = store.list_user_keys(&user_a.id).await.unwrap();
            assert_eq!(keys_a.len(), 2);
            assert!(keys_a
                .iter()
                .any(|key| key.token == "xg_enroll_code_default_token"));
            // Historical rows without a binding fall back to registration time.
            sqlx::query(
                "DELETE FROM account_harness_bindings WHERE account_id = ? AND harness_id = ?",
            )
            .bind(&user_a.id)
            .bind("h_enroll_code_node")
            .execute(store.pool())
            .await
            .unwrap();
            let history = store.list_user_keys(&user_a.id).await.unwrap();
            let historical = history
                .iter()
                .find(|key| key.token == "xg_enroll_code_default_token")
                .unwrap();
            assert_eq!(historical.added_at.as_deref(), Some("2001-01-01T00:00:00Z"));

            // Same-account login rotates the device credential and invalidates
            // the previous one immediately.
            let (relogin, credential_b) = store
                .login_harness(&user_a.id, "h_login_node", "Login Node")
                .await
                .unwrap();
            assert_eq!(relogin.id, "h_login_node");
            assert!(credential_b.starts_with("xgd_"));
            assert_ne!(credential_a, credential_b);
            assert!(store
                .authenticate_harness(&credential_a)
                .await
                .unwrap()
                .is_none());
            assert!(store
                .authenticate_harness(&credential_b)
                .await
                .unwrap()
                .is_some());
            assert_eq!(store.list_user_keys(&user_a.id).await.unwrap().len(), 2);
            let relogin_keys = store.list_user_keys(&user_a.id).await.unwrap();
            assert_eq!(
                relogin_keys
                    .iter()
                    .find(|key| key.harness_id == "h_login_node")
                    .and_then(|key| key.added_at.clone()),
                login_added_at
            );
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_master_key_lifecycle_empty_db_reopen_and_missing_key_refusal() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let data_dir = temp.path().join("server-data");
            std::fs::create_dir_all(&data_dir).unwrap();
            let old_db = data_dir.join("server.db");
            let old_wal = data_dir.join("server.db-wal");
            let sentinel = b"old-sqlite-sentinel-must-remain-untouched";
            let wal_sentinel = b"old-wal-sentinel";
            std::fs::write(&old_db, sentinel).unwrap();
            std::fs::write(&old_wal, wal_sentinel).unwrap();

            let barrier = Arc::new(Barrier::new(2));
            let url_a = db.url().to_string();
            let url_b = db.url().to_string();
            let dir_a = data_dir.clone();
            let dir_b = data_dir.clone();
            let barrier_a = barrier.clone();
            let barrier_b = barrier.clone();
            let first = tokio::spawn(async move {
                barrier_a.wait().await;
                ServerStore::open_url(&url_a, &dir_a).await
            });
            let second = tokio::spawn(async move {
                barrier_b.wait().await;
                ServerStore::open_url(&url_b, &dir_b).await
            });
            let (first, second) = tokio::time::timeout(Duration::from_secs(20), async {
                (first.await.unwrap(), second.await.unwrap())
            })
            .await
            .expect("concurrent empty database open timed out");
            let store = first.expect("first open succeeds");
            let second = second.expect("second open succeeds");
            drop(second);

            let key_path = data_dir.join("server-master.key");
            assert_eq!(store.master_key_path(), key_path);
            assert!(key_path.exists());
            assert!(!data_dir.join("server.db-shm").exists());
            let key_text = std::fs::read_to_string(&key_path).unwrap();
            let key_bytes = base64::engine::general_purpose::STANDARD
                .decode(key_text.trim().as_bytes())
                .unwrap();
            assert_eq!(key_bytes.len(), 32);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = std::fs::metadata(&key_path).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
            assert_eq!(std::fs::read(&old_db).unwrap(), sentinel);
            assert_eq!(std::fs::read(&old_wal).unwrap(), wal_sentinel);

            let user = store
                .create_user("owner@example.com", "hash")
                .await
                .unwrap();
            let (harness, _) = enroll(&store, "h_key_reopen", "Node").await.unwrap();
            let token = "xg_reopen_token_123";
            store
                .sync_harness(
                    &harness,
                    "h_key_reopen",
                    "Node",
                    1,
                    &[SyncKeyInput {
                        id: "key_1".into(),
                        name: "Default".into(),
                        token: Some(token.into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            let claimed = store.claim_key(&user.id, token).await.unwrap();
            assert_eq!(claimed.token, token);
            drop(store);

            // Re-opening the same database and key directory accepts the empty
            // schema and still decrypts previously stored keys.
            let reopened = open_test_store(&db, &data_dir).await;
            assert_eq!(reopened.master_key_path(), key_path);
            assert_eq!(std::fs::read_to_string(&key_path).unwrap(), key_text);
            let keys = reopened.list_user_keys(&user.id).await.unwrap();
            assert_eq!(keys.len(), 1);
            assert_eq!(keys[0].token, token);
            drop(reopened);

            // Existing ciphertext with a missing key refuses to start and does
            // not create a replacement key.
            let missing_dir = temp.path().join("missing-key-dir");
            let error = ServerStore::open_url(db.url(), &missing_dir)
                .await
                .err()
                .expect("missing key must be rejected when ciphertext exists");
            assert!(error.contains("master key"), "{error}");
            assert!(error.to_lowercase().contains("restore"), "{error}");
            assert!(!missing_dir.join("server-master.key").exists());

            // A damaged key file is never overwritten.
            let bad_dir = temp.path().join("bad-key-dir");
            std::fs::create_dir_all(&bad_dir).unwrap();
            let bad_key = bad_dir.join("server-master.key");
            std::fs::write(&bad_key, "not-valid-base64!!!").unwrap();
            let error = ServerStore::open_url(db.url(), &bad_dir)
                .await
                .err()
                .expect("corrupt key must be rejected");
            assert!(error.contains("master key"), "{error}");
            assert_eq!(
                std::fs::read_to_string(&bad_key).unwrap(),
                "not-valid-base64!!!"
            );

            assert_eq!(std::fs::read(&old_db).unwrap(), sentinel);
            assert_eq!(std::fs::read(&old_wal).unwrap(), wal_sentinel);
            assert!(!data_dir.join("server.db-shm").exists());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_email_identity_and_case_sensitive_ids() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_test_store(&db, &temp.path().join("data")).await;

            let user = store
                .create_user("Owner@Example.COM", "hash")
                .await
                .unwrap();
            assert_eq!(user.email, "owner@example.com");
            let duplicate = store
                .create_user("  OWNER@example.com  ", "hash")
                .await
                .unwrap_err();
            assert!(duplicate.starts_with("email_taken"), "{duplicate}");

            // Default ai_ci collation would merge accented addresses; the
            // normalized binary comparison must keep them distinct.
            let plain = store.create_user("user@example.com", "hash").await.unwrap();
            let accented = store.create_user("User@exämple.com", "hash").await.unwrap();
            assert_ne!(plain.id, accented.id);
            assert_eq!(accented.email, "user@exämple.com");
            let found = store
                .find_user_by_email("USER@exämple.COM")
                .await
                .unwrap()
                .expect("accented user found");
            assert_eq!(found.0.id, accented.id);
            assert!(store
                .find_user_by_email("user@example.com")
                .await
                .unwrap()
                .is_some());

            // Harness ids and key ids preserve case (and key ids allow Unicode).
            let (upper, cred_upper) = enroll(&store, "h_CaseNode", "Upper").await.unwrap();
            let (lower, cred_lower) = enroll(&store, "h_casenode", "Lower").await.unwrap();
            assert_ne!(upper.id, lower.id);
            assert!(store
                .authenticate_harness(&cred_upper)
                .await
                .unwrap()
                .is_some());
            assert!(store
                .authenticate_harness(&cred_lower)
                .await
                .unwrap()
                .is_some());

            let (key_harness, _) = enroll(&store, "h_key_case", "Keys").await.unwrap();
            store
                .sync_harness(
                    &key_harness,
                    "h_key_case",
                    "Keys",
                    1,
                    &[
                        SyncKeyInput {
                            id: "Key_A".into(),
                            name: "Upper".into(),
                            token: Some("xg_case_upper_123".into()),
                            revoked_at: None,
                        },
                        SyncKeyInput {
                            id: "key_a".into(),
                            name: "Lower".into(),
                            token: Some("xg_case_lower_123".into()),
                            revoked_at: None,
                        },
                        SyncKeyInput {
                            id: "密钥_A".into(),
                            name: "Unicode".into(),
                            token: Some("xg_case_unicode_123".into()),
                            revoked_at: None,
                        },
                    ],
                )
                .await
                .unwrap();
            assert_eq!(
                store
                    .claim_key(&user.id, "xg_case_upper_123")
                    .await
                    .unwrap()
                    .id,
                "Key_A"
            );
            assert_eq!(
                store
                    .claim_key(&user.id, "xg_case_lower_123")
                    .await
                    .unwrap()
                    .id,
                "key_a"
            );
            assert_eq!(
                store
                    .claim_key(&user.id, "xg_case_unicode_123")
                    .await
                    .unwrap()
                    .id,
                "密钥_A"
            );
            assert_eq!(store.list_user_keys(&user.id).await.unwrap().len(), 3);
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_enroll_expiry_replay_and_concurrent_code_races() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = Arc::new(open_test_store(&db, &temp.path().join("data")).await);

            let (expired, _) = store.issue_enroll_code(-60).await.unwrap();
            assert!(matches!(
                store.enroll_harness("h_expired", "Node", &expired).await,
                Err(EnrollError::InvalidCode)
            ));

            let (code, _) = store.issue_enroll_code(120).await.unwrap();
            let barrier = Arc::new(Barrier::new(2));
            let spawn_race = |id: &'static str, code: String, barrier: Arc<Barrier>| {
                let store = store.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    store.enroll_harness(id, "Node", &code).await
                })
            };
            let first = spawn_race("h_code_race_a", code.clone(), barrier.clone());
            let second = spawn_race("h_code_race_b", code.clone(), barrier);
            let (first, second) = tokio::time::timeout(Duration::from_secs(15), async {
                (first.await.unwrap(), second.await.unwrap())
            })
            .await
            .expect("enroll code race timed out");
            assert_eq!(
                [first.is_ok(), second.is_ok()]
                    .into_iter()
                    .filter(|ok| *ok)
                    .count(),
                1,
                "exactly one harness consumes the code"
            );
            assert!(
                matches!(first, Err(EnrollError::InvalidCode))
                    || matches!(second, Err(EnrollError::InvalidCode))
            );
            // Replay of the consumed code fails.
            assert!(matches!(
                store.enroll_harness("h_replay", "Node", &code).await,
                Err(EnrollError::InvalidCode)
            ));

            let (code_a, _) = store.issue_enroll_code(120).await.unwrap();
            let (code_b, _) = store.issue_enroll_code(120).await.unwrap();
            let barrier = Arc::new(Barrier::new(2));
            let spawn_same_id = |code: String, barrier: Arc<Barrier>| {
                let store = store.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    store.enroll_harness("h_same_id_race", "Same", &code).await
                })
            };
            let first = spawn_same_id(code_a.clone(), barrier.clone());
            let second = spawn_same_id(code_b.clone(), barrier);
            let (first, second) = tokio::time::timeout(Duration::from_secs(15), async {
                (first.await.unwrap(), second.await.unwrap())
            })
            .await
            .expect("same harness id race timed out");
            let first_won = first.is_ok();
            assert_ne!(first_won, second.is_ok());
            if first_won {
                assert!(matches!(second, Err(EnrollError::AlreadyEnrolled)));
                store
                    .enroll_harness("h_loser_code", "Other", &code_b)
                    .await
                    .unwrap();
            } else {
                assert!(matches!(first, Err(EnrollError::AlreadyEnrolled)));
                store
                    .enroll_harness("h_loser_code", "Other", &code_a)
                    .await
                    .unwrap();
            }
            // Existing harness id wins over an invalid code error priority.
            assert!(matches!(
                store
                    .enroll_harness("h_same_id_race", "Hijack", "xe_invalid")
                    .await,
                Err(EnrollError::AlreadyEnrolled)
            ));
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_claim_race_retry_revoke_and_pat_repeated_revoke() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = Arc::new(open_test_store(&db, &temp.path().join("data")).await);
            let user_a = store.create_user("a@example.com", "hash").await.unwrap();
            let user_b = store.create_user("b@example.com", "hash").await.unwrap();
            let (harness, _) = enroll(&store, "h_claim_race", "Node").await.unwrap();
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
                .await
                .unwrap();

            let barrier = Arc::new(Barrier::new(2));
            let claim_with = |user_id: String, barrier: Arc<Barrier>| {
                let store = store.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    store.claim_key(&user_id, token).await
                })
            };
            let first = claim_with(user_a.id.clone(), barrier.clone());
            let second = claim_with(user_b.id.clone(), barrier);
            let (first, second) = tokio::time::timeout(
                Duration::from_secs(15),
                async { (first.await.unwrap(), second.await.unwrap()) },
            )
            .await
            .expect("claim race timed out");
            assert_eq!(first.is_ok() as u8 + second.is_ok() as u8, 1);
            let (winner_id, loser_id) = if first.is_ok() {
                assert!(matches!(second, Err(ClaimError::Conflict)));
                (user_a.id.clone(), user_b.id.clone())
            } else {
                assert!(matches!(first, Err(ClaimError::Conflict)));
                (user_b.id.clone(), user_a.id.clone())
            };
            assert_eq!(store.claim_key(&winner_id, token).await.unwrap().id, "key_race");
            assert!(matches!(
                store.claim_key(&loser_id, token).await,
                Err(ClaimError::Conflict)
            ));
            assert_eq!(store.list_user_keys(&winner_id).await.unwrap().len(), 1);
            assert!(store.list_user_keys(&loser_id).await.unwrap().is_empty());

            // Revoke with a long node-provided timestamp: preserved without truncation.
            let long_revoked = "2026-01-01T00:00:00Z-long-node-revocation-reason-kept-intact";
            store
                .sync_harness(
                    &harness,
                    "h_claim_race",
                    "Node",
                    2,
                    &[SyncKeyInput {
                        id: "key_race".into(),
                        name: "Race".into(),
                        token: None,
                        revoked_at: Some(long_revoked.into()),
                    }],
                )
                .await
                .unwrap();
            assert!(matches!(
                store.claim_key(&winner_id, token).await,
                Err(ClaimError::NotFound)
            ));
            assert!(store.list_user_keys(&winner_id).await.unwrap().is_empty());
            let admin = db.admin_pool().await.unwrap();
            let table = format!("`{}`.api_keys", db.name());
            let row: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
                &format!(
                    "SELECT CONVERT(account_id USING utf8mb4), revoked_at, CONVERT(token_digest USING utf8mb4) FROM {table} WHERE harness_id = ? AND key_id = ?"
                ),
            )
            .bind("h_claim_race")
            .bind("key_race")
            .fetch_optional(&admin)
            .await
            .unwrap();
            let (owner, revoked_at, digest) = row.expect("revoked key row exists");
            assert_eq!(owner.as_deref(), Some(winner_id.as_str()));
            assert_eq!(revoked_at.as_deref(), Some(long_revoked));
            assert!(digest.is_some(), "revocation keeps the original digest");
            admin.close().await;

            // PAT/session repeated revocation remains true and preserves the
            // first revocation timestamp.
            let (pat_token, pat_id, _) = store
                .create_session(
                    &user_a.id,
                    "pat",
                    Some("CI"),
                    &["keys:read".to_string()],
                    3600,
                    None,
                )
                .await
                .unwrap();
            assert!(store.revoke_pat(&user_a.id, &pat_id).await.unwrap());
            let after_first = store
                .list_pats(&user_a.id)
                .await
                .unwrap()
                .into_iter()
                .find(|pat| pat["id"] == pat_id.as_str())
                .expect("PAT listed");
            let revoked_first = after_first["revoked_at"].as_str().map(str::to_string);
            assert!(revoked_first.is_some());
            assert!(store.revoke_pat(&user_a.id, &pat_id).await.unwrap());
            let after_second = store
                .list_pats(&user_a.id)
                .await
                .unwrap()
                .into_iter()
                .find(|pat| pat["id"] == pat_id.as_str())
                .expect("PAT listed");
            assert_eq!(
                after_second["revoked_at"].as_str().map(str::to_string),
                revoked_first
            );
            assert!(!store.revoke_pat(&user_b.id, &pat_id).await.unwrap());
            assert!(store.find_session(&pat_token).await.unwrap().is_none());

            let (_, session_id, _) = store
                .create_session(&user_a.id, "session", None, &[], 3600, Some("csrf"))
                .await
                .unwrap();
            assert!(store.revoke_session(&user_a.id, &session_id).await.unwrap());
            assert!(store.revoke_session(&user_a.id, &session_id).await.unwrap());
            assert!(store.revoke_by_id_any_user(&session_id).await.unwrap());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_sync_revisions_tombstones_owner_and_cross_node_token_conflicts() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = Arc::new(open_test_store(&db, &temp.path().join("data")).await);
            let user = store.create_user("owner@example.com", "hash").await.unwrap();
            let (harness, credential) = enroll(&store, "h_sync_test", "Node").await.unwrap();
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
                .await
                .unwrap();
            assert_eq!(out.accepted_revision, 1);
            let claimed = store.claim_key(&user.id, token).await.unwrap();
            assert_eq!(claimed.id, "key_1");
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
                .await
                .unwrap();
            assert!(out.idempotent);
            assert!(matches!(
                store
                    .sync_harness(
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
                    )
                    .await,
                Err(SyncError::RevisionConflict)
            ));
            assert!(matches!(
                store.sync_harness(&harness, "h_sync_test", "Node", 0, &[]).await,
                Err(SyncError::StaleRevision)
            ));
            store
                .sync_harness(&harness, "h_sync_test", "Node", 2, &[])
                .await
                .unwrap();
            assert!(matches!(
                store.claim_key(&user.id, token).await,
                Err(ClaimError::NotFound)
            ));
            let admin = db.admin_pool().await.unwrap();
            let api_keys = format!("`{}`.api_keys", db.name());
            let row: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
                &format!(
                    "SELECT CONVERT(account_id USING utf8mb4), token_ciphertext, CONVERT(token_digest USING utf8mb4) FROM {api_keys} WHERE harness_id = ? AND key_id = ?"
                ),
            )
            .bind("h_sync_test")
            .bind("key_1")
            .fetch_optional(&admin)
            .await
            .unwrap();
            let (owner, ciphertext, digest) = row.expect("revoked key row");
            assert_eq!(owner.as_deref(), Some(user.id.as_str()));
            assert!(ciphertext.is_none());
            assert!(digest.is_some());
            assert!(matches!(
                store
                    .sync_harness(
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
                    )
                    .await,
                Err(SyncError::TombstoneRevive)
            ));
            let authenticated = store
                .authenticate_harness(&credential)
                .await
                .unwrap()
                .expect("harness still exists");
            assert_eq!(authenticated.last_revision, 2);
            assert!(store.authenticate_harness("x").await.unwrap().is_none());

            let long_revoked = "2026-01-02T03:04:05Z-node-revoked-note-longer-than-twenty";
            store
                .sync_harness(
                    &harness,
                    "h_sync_test",
                    "Node",
                    3,
                    &[SyncKeyInput {
                        id: "key_long".into(),
                        name: "Long tombstone".into(),
                        token: None,
                        revoked_at: Some(long_revoked.into()),
                    }],
                )
                .await
                .unwrap();
            let stored_revoked: Option<(Option<String>,)> = sqlx::query_as(&format!(
                "SELECT revoked_at FROM {api_keys} WHERE harness_id = ? AND key_id = ?"
            ))
            .bind("h_sync_test")
            .bind("key_long")
            .fetch_optional(&admin)
            .await
            .unwrap();
            assert_eq!(stored_revoked.unwrap().0.as_deref(), Some(long_revoked));

            // Sequential cross-node token conflict rolls back everything.
            let (node_a, _) = enroll(&store, "h_node_a", "A").await.unwrap();
            let (node_b, node_b_credential) = enroll(&store, "h_node_b", "B").await.unwrap();
            store
                .sync_harness(
                    &node_a,
                    "h_node_a",
                    "A",
                    1,
                    &[SyncKeyInput {
                        id: "key_shared".into(),
                        name: "Shared".into(),
                        token: Some("xg_shared_token_123".into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            assert!(matches!(
                store
                    .sync_harness(
                        &node_b,
                        "h_node_b",
                        "B",
                        1,
                        &[
                            SyncKeyInput {
                                id: "key_a".into(),
                                name: "A".into(),
                                token: Some("xg_node_b_only".into()),
                                revoked_at: None,
                            },
                            SyncKeyInput {
                                id: "key_b".into(),
                                name: "B".into(),
                                token: Some("xg_shared_token_123".into()),
                                revoked_at: None,
                            },
                        ],
                    )
                    .await,
                Err(SyncError::TokenConflict)
            ));
            let harnesses = format!("`{}`.harnesses", db.name());
            let failed_b: Option<(i64, Option<String>)> = sqlx::query_as(&format!(
                "SELECT last_revision, CONVERT(last_snapshot_digest USING utf8mb4) FROM {harnesses} WHERE id = ?"
            ))
            .bind("h_node_b")
            .fetch_optional(&admin)
            .await
            .unwrap();
            assert_eq!(failed_b, Some((0, None)));
            let failed_keys: (i64,) = sqlx::query_as(&format!(
                "SELECT COUNT(*) FROM {api_keys} WHERE harness_id = ?"
            ))
            .bind("h_node_b")
            .fetch_one(&admin)
            .await
            .unwrap();
            assert_eq!(failed_keys.0, 0);

            // The failed node can retry cleanly with a non-conflicting snapshot.
            store
                .sync_harness(
                    &node_b,
                    "h_node_b",
                    "B",
                    1,
                    &[SyncKeyInput {
                        id: "key_a".into(),
                        name: "A".into(),
                        token: Some("xg_node_b_only".into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            assert_eq!(
                store.claim_key(&user.id, "xg_node_b_only").await.unwrap().id,
                "key_a"
            );

            // Updating an existing key to another node's token also rolls back.
            assert!(matches!(
                store
                    .sync_harness(
                        &node_b,
                        "h_node_b",
                        "B",
                        2,
                        &[
                            SyncKeyInput {
                                id: "key_a".into(),
                                name: "A changed".into(),
                                token: Some("xg_shared_token_123".into()),
                                revoked_at: None,
                            },
                            SyncKeyInput {
                                id: "key_new".into(),
                                name: "New".into(),
                                token: Some("xg_node_b_new".into()),
                                revoked_at: None,
                            },
                        ],
                    )
                    .await,
                Err(SyncError::TokenConflict)
            ));
            let still_b = store
                .authenticate_harness(&node_b_credential)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(still_b.last_revision, 1);
            assert!(matches!(
                store.claim_key(&user.id, "xg_node_b_new").await,
                Err(ClaimError::NotFound)
            ));
            assert_eq!(
                store.claim_key(&user.id, "xg_node_b_only").await.unwrap().id,
                "key_a"
            );

            // Concurrent cross-node sync with the same token: one wins, the
            // loser has no partial writes and can retry.
            let (node_c, node_c_credential) = enroll(&store, "h_node_c", "C").await.unwrap();
            let (node_d, node_d_credential) = enroll(&store, "h_node_d", "D").await.unwrap();
            let barrier = Arc::new(Barrier::new(2));
            let sync_node = |harness: HarnessRecord, barrier: Arc<Barrier>| {
                let store = store.clone();
                tokio::spawn(async move {
                    barrier.wait().await;
                    store
                        .sync_harness(
                            &harness,
                            &harness.id,
                            &harness.name,
                            1,
                            &[SyncKeyInput {
                                id: "key_1".into(),
                                name: "One".into(),
                                token: Some("xg_concurrent_shared".into()),
                                revoked_at: None,
                            }],
                        )
                        .await
                })
            };
            let first = sync_node(node_c, barrier.clone());
            let second = sync_node(node_d, barrier);
            let (first, second) = tokio::time::timeout(
                Duration::from_secs(15),
                async { (first.await.unwrap(), second.await.unwrap()) },
            )
            .await
            .expect("concurrent token sync timed out");
            assert_eq!(first.is_ok() as u8 + second.is_ok() as u8, 1);
            let (winner_id, loser_id, loser_credential) = if first.is_ok() {
                assert!(matches!(second, Err(SyncError::TokenConflict)));
                ("h_node_c", "h_node_d", node_d_credential)
            } else {
                assert!(matches!(first, Err(SyncError::TokenConflict)));
                ("h_node_d", "h_node_c", node_c_credential)
            };
            assert_eq!(
                store
                    .claim_key(&user.id, "xg_concurrent_shared")
                    .await
                    .unwrap()
                    .harness_id,
                winner_id
            );
            let loser = store
                .authenticate_harness(&loser_credential)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(loser.last_revision, 0);
            let loser_keys: (i64,) = sqlx::query_as(&format!(
                "SELECT COUNT(*) FROM {api_keys} WHERE harness_id = ?"
            ))
            .bind(loser_id)
            .fetch_one(&admin)
            .await
            .unwrap();
            assert_eq!(loser_keys.0, 0);
            admin.close().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_devices_upsert_rotation_isolation_notify_and_cleanup() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_test_store(&db, &temp.path().join("data")).await;
            let owner = store
                .create_user("device-owner@example.com", "hash")
                .await
                .unwrap();
            let other = store
                .create_user("device-other@example.com", "hash")
                .await
                .unwrap();

            assert!(validate_device_fields("ios", "d1", "none", None).is_ok());
            assert!(validate_device_fields("ios", "d1", "fcm", Some("t")).is_ok());
            assert!(validate_device_fields("windows", "d1", "none", None).is_err());
            assert!(validate_device_fields("android", "d1", "fcm", None).is_err());
            assert!(validate_device_fields("android", "d1", "none", Some("t")).is_err());

            let first = store
                .upsert_device(
                    &owner.id,
                    "android",
                    "android-1",
                    "fcm",
                    Some("fcm-token-1"),
                )
                .await
                .unwrap();
            assert!(first.id.starts_with("dev_"));
            assert_eq!(first.push_provider, "fcm");
            // Upsert for the same owner rotates provider/token and keeps the row id.
            let rotated = store
                .upsert_device(
                    &owner.id,
                    "android",
                    "android-1",
                    "fcm",
                    Some("fcm-token-2"),
                )
                .await
                .unwrap();
            assert_eq!(rotated.id, first.id);
            // Another account cannot take over the same device_id.
            assert!(matches!(
                store
                    .upsert_device(&other.id, "android", "android-1", "none", None)
                    .await,
                Err(DeviceError::Conflict)
            ));
            let other_device = store
                .upsert_device(&other.id, "android", "android-2", "none", None)
                .await
                .unwrap();
            assert_eq!(store.list_devices(&owner.id).await.unwrap().len(), 1);
            assert_eq!(store.list_devices(&other.id).await.unwrap().len(), 1);
            assert!(!store.delete_device(&other.id, &first.id).await.unwrap());
            assert_eq!(store.list_devices(&owner.id).await.unwrap().len(), 1);

            // Stored token ciphertext decrypts for authorized notify recipients
            // only after the account claims an active key for the harness.
            let (harness, _credential) = enroll(&store, "h_notify_node", "Notify").await.unwrap();
            store
                .sync_harness(
                    &harness,
                    "h_notify_node",
                    "Notify",
                    1,
                    &[SyncKeyInput {
                        id: "key_notify".into(),
                        name: "Notify".into(),
                        token: Some("xg_notify_token_123".into()),
                        revoked_at: None,
                    }],
                )
                .await
                .unwrap();
            assert!(store
                .harness_notify_recipients("h_notify_node")
                .await
                .unwrap()
                .is_empty());
            store
                .claim_key(&owner.id, "xg_notify_token_123")
                .await
                .unwrap();
            let recipients = store
                .harness_notify_recipients("h_notify_node")
                .await
                .unwrap();
            assert_eq!(recipients.len(), 1);
            assert_eq!(recipients[0].id, first.id);
            assert_eq!(recipients[0].token.as_deref(), Some("fcm-token-2"));
            assert_eq!(recipients[0].prefs, NotificationPrefs::default());
            let ciphertext = recipients[0].token_ciphertext.clone().unwrap();

            // Device notification switches default to all-enabled for legacy
            // rows and are isolated per account + device row.
            assert_eq!(
                store
                    .device_notification_prefs(&owner.id, &first.id)
                    .await
                    .unwrap(),
                Some(NotificationPrefs::default())
            );
            assert_eq!(
                store
                    .device_notification_prefs(&other.id, &first.id)
                    .await
                    .unwrap(),
                None
            );
            let off = NotificationPrefs {
                chat_done: false,
                schedule_reminder: true,
                approval_ask: false,
            };
            assert!(!store
                .set_device_notification_prefs(&other.id, &first.id, &off)
                .await
                .unwrap());
            assert!(store
                .set_device_notification_prefs(&owner.id, &first.id, &off)
                .await
                .unwrap());
            assert_eq!(
                store
                    .device_notification_prefs(&owner.id, &first.id)
                    .await
                    .unwrap(),
                Some(off)
            );
            assert_eq!(
                store
                    .device_notification_prefs(&other.id, &other_device.id)
                    .await
                    .unwrap(),
                Some(NotificationPrefs::default())
            );
            let filtered = store
                .harness_notify_recipients("h_notify_node")
                .await
                .unwrap();
            assert_eq!(filtered[0].prefs, off);
            assert!(!filtered[0].prefs.allows(crate::push::NotifyKind::ChatDone));
            assert!(filtered[0]
                .prefs
                .allows(crate::push::NotifyKind::ScheduleReminder));

            // Duplicate (harness, kind, event) is detected; a different kind is distinct.
            assert!(store
                .record_harness_notify("h_notify_node", "chat_done", "evt_1")
                .await
                .unwrap());
            assert!(!store
                .record_harness_notify("h_notify_node", "chat_done", "evt_1")
                .await
                .unwrap());
            assert!(store
                .record_harness_notify("h_notify_node", "approval_ask", "evt_1")
                .await
                .unwrap());

            // Invalid-token cleanup only removes when the ciphertext still matches.
            assert!(!store
                .remove_invalid_device_token(&first.id, "stale-ciphertext")
                .await
                .unwrap());
            assert!(store
                .remove_invalid_device_token(&first.id, &ciphertext)
                .await
                .unwrap());
            assert!(store
                .harness_notify_recipients("h_notify_node")
                .await
                .unwrap()
                .is_empty());

            // Owner can delete only their own remaining rows.
            assert!(!store.delete_device(&other.id, &first.id).await.unwrap());
            assert!(store
                .delete_device(&other.id, &other_device.id)
                .await
                .unwrap());
            assert!(!store
                .delete_device(&other.id, &other_device.id)
                .await
                .unwrap());
        })
        .await;
    }
}
