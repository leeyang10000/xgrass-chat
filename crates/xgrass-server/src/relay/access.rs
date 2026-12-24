//! Short-lived remote access sessions bound to an interactive login session,
//! client installation, target harness/key, origin, generation and policy.
//! Only tokens/digests/dimension keys are held; no request bodies or URLs.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;
use xgrass_relay_protocol::{ErrorCode, PROTOCOL};

use crate::relay::config::RelayConfig;
use crate::relay::registry::RelayRegistry;
use crate::store::{now_utc, random_id, random_token, token_digest, ServerStore};

#[derive(Debug, Clone)]
pub struct AccessError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub extra: Option<Value>,
}

impl AccessError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: None,
        }
    }

    pub fn with_extra(mut self, extra: Value) -> Self {
        self.extra = Some(extra);
        self
    }

    pub fn body(&self) -> Value {
        let mut value = json!({ "code": self.code, "message": self.message });
        if let Some(extra) = &self.extra {
            if let (Some(map), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
                for (key, item) in extra {
                    map.insert(key.clone(), item.clone());
                }
            }
        }
        value
    }

    pub fn to_wire(&self) -> ErrorCode {
        match self.code {
            "user_banned" | "harness_banned" | "client_banned" | "banned" => ErrorCode::Banned,
            "revoked" | "unsupported_protocol" => ErrorCode::Revoked,
            "remote_denied" => ErrorCode::RemoteDenied,
            "offline" | "harness_offline" => ErrorCode::Offline,
            "unauthorized" => ErrorCode::Forbidden,
            "busy" | "rate_limited" => ErrorCode::RateLimited,
            _ => ErrorCode::Forbidden,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AccessSession {
    pub id: String,
    pub token_digest: String,
    pub token_plain: String,
    pub prev_digest: Option<(String, Instant)>,
    pub user_id: String,
    pub client_id: String,
    pub login_session_id: String,
    pub harness_id: String,
    pub key_id: String,
    pub origin: String,
    pub policy_version: i64,
    pub policy_epoch: u64,
    pub generation: u64,
    pub created_at: String,
    pub expires_at: Instant,
    pub renew_after: Instant,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone)]
pub struct AccessCreated {
    pub id: String,
    pub endpoint: String,
    pub access_token: String,
    pub expires_at: String,
    pub renew_after: String,
    pub origin: String,
    pub harness_id: String,
    pub key_id: String,
    pub client_id: String,
    pub generation: u64,
}

#[derive(Debug, Clone)]
pub struct AccessRenewed {
    pub id: String,
    pub access_token: String,
    pub expires_at: String,
    pub renew_after: String,
}

#[derive(Debug, Clone)]
pub struct AccessContext {
    pub access_id: String,
    pub user_id: String,
    pub client_id: String,
    pub login_session_id: String,
    pub harness_id: String,
    pub key_id: String,
    pub owner_account_id: String,
    pub origin: String,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone)]
pub struct AppTicketBinding {
    pub access_id: String,
    pub harness_id: String,
    pub path_prefix: String,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct AppCookieBinding {
    pub access_id: String,
    pub harness_id: String,
    pub path_prefix: String,
    pub expires_at: Instant,
}

#[derive(Default)]
struct AccessTable {
    sessions: HashMap<String, AccessSession>,
    by_token: HashMap<String, String>,
    by_login: HashMap<String, HashSet<String>>,
    by_user: HashMap<String, HashSet<String>>,
    by_client: HashMap<String, HashSet<String>>,
    by_harness: HashMap<String, HashSet<String>>,
    by_key: HashMap<(String, String), HashSet<String>>,
    by_idem: HashMap<String, String>,
    tickets: HashMap<String, AppTicketBinding>,
    cookies: HashMap<String, AppCookieBinding>,
}

#[derive(Default)]
pub struct AccessRegistry {
    table: Mutex<AccessTable>,
    sweeper_started: Mutex<bool>,
}

struct Authorized {
    owner_account_id: String,
    owner_policy_version: i64,
    visitor_policy_version: i64,
    policy_epoch: u64,
    generation: u64,
    label: String,
    public_origin: String,
    remote_limit: Option<i64>,
}

impl AccessRegistry {
    pub fn start(self: &Arc<Self>, registry: Arc<RelayRegistry>, store: Arc<ServerStore>) {
        let should_start = self
            .sweeper_started
            .lock()
            .map(|mut flag| {
                if *flag {
                    false
                } else {
                    *flag = true;
                    true
                }
            })
            .unwrap_or(false);
        if !should_start {
            return;
        }
        let this = self.clone();
        let registry = registry.clone();
        let store = store.clone();
        tokio::spawn(async move {
            let interval = Duration::from_millis(250);
            loop {
                tokio::time::sleep(interval).await;
                let expired: Vec<String> = {
                    let Ok(mut table) = this.table.lock() else {
                        break;
                    };
                    let now = Instant::now();
                    let ids: Vec<String> = table
                        .sessions
                        .iter()
                        .filter(|(_, session)| session.expires_at <= now)
                        .map(|(id, _)| id.clone())
                        .collect();
                    ids
                };
                if expired.is_empty() {
                    continue;
                }
                for id in expired {
                    registry
                        .access
                        .terminate(&store, &id, "expired", "expired")
                        .await;
                }
            }
        });
    }

    fn remove_locked(
        table: &mut AccessTable,
        id: &str,
        status_reason: &str,
    ) -> Option<AccessSession> {
        let session = table.sessions.remove(id)?;
        session.cancel.cancel();
        if table
            .by_token
            .get(&session.token_digest)
            .is_some_and(|current| current == id)
        {
            table.by_token.remove(&session.token_digest);
        }
        if let Some((prev, _)) = &session.prev_digest {
            if table
                .by_token
                .get(prev)
                .is_some_and(|current| current == id)
            {
                table.by_token.remove(prev);
            }
        }
        if let Some(set) = table.by_login.get_mut(&session.login_session_id) {
            set.remove(id);
            if set.is_empty() {
                table.by_login.remove(&session.login_session_id);
            }
        }
        if let Some(set) = table.by_user.get_mut(&session.user_id) {
            set.remove(id);
            if set.is_empty() {
                table.by_user.remove(&session.user_id);
            }
        }
        if let Some(set) = table.by_client.get_mut(&session.client_id) {
            set.remove(id);
            if set.is_empty() {
                table.by_client.remove(&session.client_id);
            }
        }
        if let Some(set) = table.by_harness.get_mut(&session.harness_id) {
            set.remove(id);
            if set.is_empty() {
                table.by_harness.remove(&session.harness_id);
            }
        }
        let key = (session.harness_id.clone(), session.key_id.clone());
        if let Some(set) = table.by_key.get_mut(&key) {
            set.remove(id);
            if set.is_empty() {
                table.by_key.remove(&key);
            }
        }
        table.by_idem.retain(|_, session_id| session_id != id);
        table.tickets.retain(|_, binding| binding.access_id != id);
        table.cookies.retain(|_, binding| binding.access_id != id);
        let _ = status_reason;
        Some(session)
    }

    pub async fn terminate(&self, store: &ServerStore, id: &str, status: &str, reason: &str) {
        let removed = self
            .table
            .lock()
            .ok()
            .and_then(|mut table| Self::remove_locked(&mut table, id, reason));
        if removed.is_some() {
            let now = now_utc();
            let _ = sqlx::query(
                "UPDATE relay_access_sessions SET status = ?, ended_at = ?, end_reason = ? WHERE id = ? AND status = 'active'",
            )
            .bind(status)
            .bind(&now)
            .bind(reason)
            .bind(id)
            .execute(store.pool())
            .await;
        }
    }

    async fn cancel_scope<F>(&self, store: &ServerStore, select: F, reason: &str) -> usize
    where
        F: Fn(&AccessTable) -> Vec<String>,
    {
        let ids: Vec<String> = {
            let Ok(mut table) = self.table.lock() else {
                return 0;
            };
            let ids = select(&table);
            let mut removed = Vec::new();
            for id in &ids {
                if Self::remove_locked(&mut table, id, reason).is_some() {
                    removed.push(id.clone());
                }
            }
            removed
        };
        let now = now_utc();
        for id in &ids {
            let _ = sqlx::query(
                "UPDATE relay_access_sessions SET status = 'ended', ended_at = ?, end_reason = ? WHERE id = ? AND status = 'active'",
            )
            .bind(&now)
            .bind(reason)
            .bind(id)
            .execute(store.pool())
            .await;
        }
        ids.len()
    }

    pub async fn cancel_login_session(&self, store: &ServerStore, login_session_id: &str) {
        self.cancel_scope(
            store,
            |table| {
                table
                    .by_login
                    .get(login_session_id)
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default()
            },
            "logout",
        )
        .await;
    }

    pub async fn cancel_user(&self, store: &ServerStore, user_id: &str) {
        self.cancel_scope(
            store,
            |table| {
                table
                    .by_user
                    .get(user_id)
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default()
            },
            "revoked",
        )
        .await;
    }

    pub async fn cancel_client(&self, store: &ServerStore, client_id: &str) {
        self.cancel_scope(
            store,
            |table| {
                table
                    .by_client
                    .get(client_id)
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default()
            },
            "revoked",
        )
        .await;
    }

    pub async fn cancel_harness(&self, store: &ServerStore, harness_id: &str) -> usize {
        self.cancel_scope(
            store,
            |table| {
                table
                    .by_harness
                    .get(harness_id)
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default()
            },
            "revoked",
        )
        .await
    }

    pub async fn cancel_key(&self, store: &ServerStore, harness_id: &str, key_id: &str) {
        self.cancel_scope(
            store,
            |table| {
                table
                    .by_key
                    .get(&(harness_id.to_string(), key_id.to_string()))
                    .map(|set| set.iter().cloned().collect())
                    .unwrap_or_default()
            },
            "key_revoked",
        )
        .await;
    }

    pub async fn cancel_owner(&self, store: &ServerStore, owner_account_id: &str) -> usize {
        let harness_ids: Vec<String> = {
            let Ok(table) = self.table.lock() else {
                return 0;
            };
            table.by_harness.keys().cloned().collect()
        };
        let mut total = 0;
        for harness_id in harness_ids {
            if let Ok(Some(info)) = relay_harness_info(store, &harness_id).await {
                if info.owner_account_id.as_deref() == Some(owner_account_id) {
                    total += self.cancel_harness(store, &harness_id).await;
                }
            }
        }
        total
    }

    async fn validate_conditions(
        registry: &RelayRegistry,
        store: &ServerStore,
        config: &RelayConfig,
        visitor_id: &str,
        login_session_id: &str,
        client_id: &str,
        harness_id: &str,
        key_id: &str,
    ) -> Result<Authorized, AccessError> {
        if !registry.is_enabled() {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "relay is disabled on this server",
            ));
        }
        let now = now_utc();
        // 1. Upper login session still valid, belongs to this user/client and
        // has no full user/client ban.
        let login_row: Option<(String, Option<String>, String)> = sqlx::query_as(
            "SELECT CONVERT(s.user_id USING utf8mb4), CONVERT(s.client_id USING utf8mb4), s.kind FROM sessions s JOIN users u ON u.id = s.user_id LEFT JOIN client_installations ci ON ci.id = s.client_id AND ci.user_id = s.user_id WHERE s.id = ? AND s.kind = 'session' AND s.revoked_at IS NULL AND s.expires_at > ? AND u.disabled_at IS NULL AND (s.client_id IS NULL OR ci.revoked_at IS NULL) AND NOT EXISTS (SELECT 1 FROM access_bans b WHERE b.lifted_at IS NULL AND b.starts_at <= ? AND (b.expires_at IS NULL OR b.expires_at > ?) AND b.scope = 'all' AND ((b.subject_type = 'user' AND b.subject_id = s.user_id) OR (b.subject_type = 'client' AND b.subject_id = s.client_id)))",
        )
        .bind(login_session_id)
        .bind(&now)
        .bind(&now)
        .bind(&now)
        .fetch_optional(store.pool())
        .await
        .map_err(|_| AccessError::new(StatusCode::INTERNAL_SERVER_ERROR, "store_error", "login session lookup failed"))?;
        let Some((user_id, session_client, kind)) = login_row else {
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "login session is no longer valid",
            ));
        };
        if kind != "session" || user_id != visitor_id {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "interactive login session required",
            ));
        }
        let Some(session_client) = session_client else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "trusted client installation is required before issuing relay access",
            ));
        };
        if session_client != client_id {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "client installation is not bound to this login session",
            ));
        }
        // 2. Real-time bans.
        if let Some(ban) = store
            .active_ban("user", visitor_id, "remote")
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "ban lookup failed",
                )
            })?
        {
            let code = if ban.scope == "all" {
                "user_banned"
            } else {
                "remote_denied"
            };
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                code,
                "account is banned from remote access",
            ));
        }
        if store
            .active_ban("client", client_id, "remote")
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "ban lookup failed",
                )
            })?
            .is_some()
        {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "client_banned",
                "client installation is banned",
            ));
        }
        if store
            .active_ban("harness", harness_id, "remote")
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "ban lookup failed",
                )
            })?
            .is_some()
        {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "harness_banned",
                "harness is banned",
            ));
        }
        // 3. Policies.
        let visitor_policy = store.effective_policy(visitor_id).await.map_err(|_| {
            AccessError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "policy lookup failed",
            )
        })?;
        if visitor_policy.source == "denied" || !visitor_policy.permissions.allow_remote_access {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "remote access is not allowed for this account",
            ));
        }
        let info = relay_harness_info(store, harness_id)
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "harness lookup failed",
                )
            })?
            .ok_or_else(|| {
                AccessError::new(StatusCode::NOT_FOUND, "not_found", "harness not found")
            })?;
        let Some(owner_account_id) = info.owner_account_id.clone() else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "harness has no bound owner account",
            ));
        };
        let Some(label) = info.label.clone() else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "harness has no relay allocation",
            ));
        };
        if !registry.pilot_allows(harness_id) || !crate::relay::config::label_valid(&label) {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "harness is not in the relay pilot",
            ));
        }
        if info.owner_revoked {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "revoked",
                "relay authorisation was revoked by the owner",
            ));
        }
        if info.protocol.as_deref() != Some(PROTOCOL) {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "unsupported_protocol",
                "harness does not speak xgrass_relay_v1",
            ));
        }
        if !info.local_enabled {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "relay is disabled on the harness",
            ));
        }
        let owner_policy = store
            .effective_policy(&owner_account_id)
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "policy lookup failed",
                )
            })?;
        if owner_policy.source == "denied"
            || !owner_policy.permissions.allow_host_relay
            || !owner_policy.permissions.allow_remote_access
        {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "relay is not allowed for the harness owner",
            ));
        }
        if visitor_id != owner_account_id
            && (!owner_policy.permissions.allow_shared_access
                || !visitor_policy.permissions.allow_shared_access)
        {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "cross-account shared access is not allowed",
            ));
        }
        // 4. Claimed key belongs to this visitor and is not revoked.
        let key_row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT CONVERT(account_id USING utf8mb4), revoked_at FROM api_keys WHERE harness_id = ? AND key_id = ?",
        )
        .bind(harness_id)
        .bind(key_id)
        .fetch_optional(store.pool())
        .await
        .map_err(|_| AccessError::new(StatusCode::INTERNAL_SERVER_ERROR, "store_error", "key lookup failed"))?;
        let Some((account_id, revoked_at)) = key_row else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "node key is not available to this account",
            ));
        };
        if revoked_at.is_some() || account_id.as_deref() != Some(visitor_id) {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "node key is not claimed by this account",
            ));
        }
        // 5. Active node session and matching policy epoch.
        let session = registry.current_session(harness_id).ok_or_else(|| {
            AccessError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "offline",
                "harness is offline",
            )
        })?;
        if !session.ready.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AccessError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "offline",
                "harness is not ready",
            ));
        }
        if session.policy_epoch != info.policy_epoch {
            return Err(AccessError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "offline",
                "harness session must revalidate policy",
            ));
        }
        let public_origin = config.public_origin_for_label(&label);
        Ok(Authorized {
            owner_account_id,
            owner_policy_version: owner_policy.version,
            visitor_policy_version: visitor_policy.version,
            policy_epoch: info.policy_epoch,
            generation: session.generation,
            label,
            public_origin,
            remote_limit: visitor_policy.permissions.max_remote_sessions,
        })
    }

    pub async fn issue(
        self: &Arc<Self>,
        registry: &Arc<RelayRegistry>,
        store: &Arc<ServerStore>,
        config: &RelayConfig,
        visitor_id: &str,
        login_session_id: &str,
        client_id: Option<&str>,
        harness_id: &str,
        key_id: &str,
        origin: Option<&str>,
    ) -> Result<AccessCreated, AccessError> {
        let Some(client_id) = client_id else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "trusted client installation is required before issuing relay access",
            ));
        };
        let origin_bound = origin
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("native")
            .to_string();
        let authorized = Self::validate_conditions(
            registry,
            store,
            config,
            visitor_id,
            login_session_id,
            client_id,
            harness_id,
            key_id,
        )
        .await?;
        let idem_key = format!("{login_session_id}|{client_id}|{harness_id}|{key_id}");
        // Reuse an existing active logical session for the same identity tuple.
        let existing: Option<AccessSession> = {
            let Ok(table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            let now = Instant::now();
            table
                .sessions
                .values()
                .find(|session| {
                    session.login_session_id == login_session_id
                        && session.client_id == client_id
                        && session.harness_id == harness_id
                        && session.key_id == key_id
                        && session.expires_at > now
                })
                .cloned()
        };
        if let Some(existing) = existing {
            if existing.origin != origin_bound {
                return Err(AccessError::new(
                    StatusCode::FORBIDDEN,
                    "remote_denied",
                    "origin does not match the open relay session",
                ));
            }
            if let Ok(mut table) = self.table.lock() {
                if let Some(current) = table.sessions.get_mut(&existing.id) {
                    current.generation = authorized.generation;
                    current.policy_epoch = authorized.policy_epoch;
                    current.policy_version =
                        authorized.visitor_policy_version + authorized.owner_policy_version;
                }
            }
            return Ok(AccessCreated {
                id: existing.id,
                endpoint: authorized.public_origin,
                access_token: existing.token_plain,
                expires_at: format_epoch_ms(existing.expires_at),
                renew_after: format_epoch_ms(existing.renew_after),
                origin: existing.origin,
                harness_id: existing.harness_id,
                key_id: existing.key_id,
                client_id: existing.client_id,
                generation: authorized.generation,
            });
        }
        let now = Instant::now();
        let ttl = Duration::from_secs(config.access_ttl_secs.max(10) as u64);
        let renew_after = Duration::from_secs(
            config
                .access_renew_after_secs
                .clamp(1, (config.access_ttl_secs - 1).max(1)) as u64,
        );
        let id = random_id("rls_");
        let token = random_token("xra_");
        let digest = token_digest(&token);
        let expires = now + ttl;
        let renew_at = now + renew_after;
        let created_at = now_utc();
        {
            let Ok(mut table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            if let Some(limit) = authorized.remote_limit {
                let used = table
                    .sessions
                    .values()
                    .filter(|session| session.user_id == visitor_id && session.expires_at > now)
                    .count() as i64;
                if used >= limit {
                    return Err(AccessError::new(
                        StatusCode::CONFLICT,
                        "remote_session_limit",
                        "remote session quota exceeded",
                    )
                    .with_extra(json!({
                        "quota": {
                            "kind": "max_remote_sessions",
                            "used": used,
                            "limit": limit,
                        }
                    })));
                }
            }
            let session = AccessSession {
                id: id.clone(),
                token_digest: digest.clone(),
                token_plain: token.clone(),
                prev_digest: None,
                user_id: visitor_id.to_string(),
                client_id: client_id.to_string(),
                login_session_id: login_session_id.to_string(),
                harness_id: harness_id.to_string(),
                key_id: key_id.to_string(),
                origin: origin_bound.clone(),
                policy_version: authorized.visitor_policy_version + authorized.owner_policy_version,
                policy_epoch: authorized.policy_epoch,
                generation: authorized.generation,
                created_at: created_at.clone(),
                expires_at: expires,
                renew_after: renew_at,
                cancel: CancellationToken::new(),
            };
            table.by_token.insert(digest.clone(), id.clone());
            insert_index(&mut table.by_login, &session.login_session_id, &id);
            insert_index(&mut table.by_user, &session.user_id, &id);
            insert_index(&mut table.by_client, &session.client_id, &id);
            insert_index(&mut table.by_harness, &session.harness_id, &id);
            insert_key_index(&mut table.by_key, &session.harness_id, &session.key_id, &id);
            table.by_idem.insert(idem_key, id.clone());
            table.sessions.insert(id.clone(), session);
        }
        let result = sqlx::query(
            "INSERT INTO relay_access_sessions (id, access_token_digest, user_id, client_id, login_session_id, harness_id, key_id, origin, policy_version, generation, status, created_at, expires_at, renew_after, ended_at, end_reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, ?, ?, NULL, NULL)",
        )
        .bind(&id)
        .bind(&digest)
        .bind(visitor_id)
        .bind(client_id)
        .bind(login_session_id)
        .bind(harness_id)
        .bind(key_id)
        .bind(&origin_bound)
        .bind(authorized.visitor_policy_version + authorized.owner_policy_version)
        .bind(authorized.generation as i64)
        .bind(&created_at)
        .bind(format_epoch_ms(expires))
        .bind(format_epoch_ms(renew_at))
        .execute(store.pool())
        .await;
        if result.is_err() {
            if let Ok(mut table) = self.table.lock() {
                Self::remove_locked(&mut table, &id, "store_error");
            }
            return Err(AccessError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "persist relay access session failed",
            ));
        }
        Ok(AccessCreated {
            id,
            endpoint: authorized.public_origin,
            access_token: token,
            expires_at: format_epoch_ms(expires),
            renew_after: format_epoch_ms(renew_at),
            origin: origin_bound,
            harness_id: harness_id.to_string(),
            key_id: key_id.to_string(),
            client_id: client_id.to_string(),
            generation: authorized.generation,
        })
    }

    async fn lookup_by_token(&self, token: &str) -> Option<AccessSession> {
        let digest = token_digest(token);
        let table = self.table.lock().ok()?;
        let id = table.by_token.get(&digest)?;
        table.sessions.get(id).cloned()
    }

    pub async fn validate_token(
        &self,
        registry: &Arc<RelayRegistry>,
        store: &Arc<ServerStore>,
        token: &str,
        harness_id: &str,
        key_id: Option<&str>,
        origin: Option<&str>,
    ) -> Result<AccessContext, AccessError> {
        let config = &registry.config;
        let Some(session) = self.lookup_by_token(token).await else {
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or invalid relay access token",
            ));
        };
        let now = Instant::now();
        if session.expires_at <= now {
            self.terminate(store, &session.id, "expired", "expired")
                .await;
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "relay access session expired",
            ));
        }
        if session.harness_id != harness_id {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "relay access session is bound to another harness",
            ));
        }
        if let Some(key_id) = key_id {
            if session.key_id != key_id {
                return Err(AccessError::new(
                    StatusCode::FORBIDDEN,
                    "remote_denied",
                    "relay access session is bound to another key",
                ));
            }
        }
        let origin_ok = if session.origin == "native" {
            origin.is_none()
        } else {
            origin == Some(session.origin.as_str())
        };
        if !origin_ok {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "origin does not match the relay access session",
            ));
        }
        let authorized = match Self::validate_conditions(
            registry,
            store,
            config,
            &session.user_id,
            &session.login_session_id,
            &session.client_id,
            &session.harness_id,
            &session.key_id,
        )
        .await
        {
            Ok(value) => value,
            Err(error) => {
                let status = if error.status == StatusCode::SERVICE_UNAVAILABLE {
                    "interrupted"
                } else {
                    "revoked"
                };
                self.terminate(store, &session.id, status, error.code).await;
                return Err(error);
            }
        };
        if authorized.generation != session.generation
            || authorized.policy_epoch != session.policy_epoch
            || authorized.visitor_policy_version + authorized.owner_policy_version
                != session.policy_version
        {
            self.terminate(store, &session.id, "revoked", "policy_changed")
                .await;
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "revoked",
                "relay authorisation changed; open a new session",
            ));
        }
        if let Ok(mut table) = self.table.lock() {
            if let Some(current) = table.sessions.get_mut(&session.id) {
                if let Some((_, until)) = current.prev_digest.clone() {
                    if until <= now {
                        current.prev_digest = None;
                    }
                }
            }
        }
        Ok(AccessContext {
            access_id: session.id,
            user_id: session.user_id,
            client_id: session.client_id,
            login_session_id: session.login_session_id,
            harness_id: session.harness_id,
            key_id: session.key_id,
            owner_account_id: authorized.owner_account_id,
            origin: session.origin,
            cancel: session.cancel,
        })
    }

    pub async fn validate_by_id(
        &self,
        registry: &Arc<RelayRegistry>,
        store: &Arc<ServerStore>,
        access_id: &str,
    ) -> Result<AccessContext, AccessError> {
        let session = {
            let Ok(table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            table.sessions.get(access_id).cloned()
        };
        let Some(session) = session else {
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "relay access session is no longer active",
            ));
        };
        if session.expires_at <= Instant::now() {
            self.terminate(store, access_id, "expired", "expired").await;
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "relay access session expired",
            ));
        }
        let authorized = match Self::validate_conditions(
            registry,
            store,
            &registry.config,
            &session.user_id,
            &session.login_session_id,
            &session.client_id,
            &session.harness_id,
            &session.key_id,
        )
        .await
        {
            Ok(value) => value,
            Err(error) => {
                self.terminate(store, access_id, "revoked", error.code)
                    .await;
                return Err(error);
            }
        };
        if authorized.generation != session.generation
            || authorized.policy_epoch != session.policy_epoch
            || authorized.visitor_policy_version + authorized.owner_policy_version
                != session.policy_version
        {
            self.terminate(store, access_id, "revoked", "policy_changed")
                .await;
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "revoked",
                "relay authorisation changed; open a new session",
            ));
        }
        Ok(AccessContext {
            access_id: session.id,
            user_id: session.user_id,
            client_id: session.client_id,
            login_session_id: session.login_session_id,
            harness_id: session.harness_id,
            key_id: session.key_id,
            owner_account_id: authorized.owner_account_id,
            origin: session.origin,
            cancel: session.cancel,
        })
    }

    pub async fn renew(
        &self,
        registry: &Arc<RelayRegistry>,
        store: &Arc<ServerStore>,
        visitor_id: &str,
        login_session_id: &str,
        client_id: Option<&str>,
        id: &str,
        origin: Option<&str>,
    ) -> Result<AccessRenewed, AccessError> {
        let Some(client_id) = client_id else {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "trusted client installation is required",
            ));
        };
        let existing = {
            let Ok(table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            table.sessions.get(id).cloned()
        };
        let Some(existing) = existing else {
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "relay access session not found or ended",
            ));
        };
        if existing.user_id != visitor_id
            || existing.login_session_id != login_session_id
            || existing.client_id != client_id
        {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "relay access session belongs to another login",
            ));
        }
        let origin_bound = origin
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("native");
        if existing.origin != origin_bound {
            return Err(AccessError::new(
                StatusCode::FORBIDDEN,
                "forbidden_origin",
                "origin does not match the relay access session",
            ));
        }
        if existing.expires_at <= Instant::now() {
            self.terminate(store, id, "expired", "expired").await;
            return Err(AccessError::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "relay access session expired",
            ));
        }
        let authorized = match Self::validate_conditions(
            registry,
            store,
            &registry.config,
            &existing.user_id,
            &existing.login_session_id,
            &existing.client_id,
            &existing.harness_id,
            &existing.key_id,
        )
        .await
        {
            Ok(value) => value,
            Err(error) => {
                self.terminate(store, id, "revoked", error.code).await;
                return Err(error);
            }
        };
        if authorized.generation != existing.generation
            || authorized.policy_epoch != existing.policy_epoch
            || authorized.visitor_policy_version + authorized.owner_policy_version
                != existing.policy_version
        {
            self.terminate(store, id, "revoked", "policy_changed").await;
            return Err(AccessError::new(
                StatusCode::CONFLICT,
                "policy_conflict",
                "relay authorisation changed; open a new session",
            ));
        }
        let now = Instant::now();
        let ttl = Duration::from_secs(registry.config.access_ttl_secs.max(10) as u64);
        let renew_after = Duration::from_secs(
            registry
                .config
                .access_renew_after_secs
                .clamp(1, (registry.config.access_ttl_secs - 1).max(1)) as u64,
        );
        let expires = now + ttl;
        let renew_at = now + renew_after;
        let new_token = random_token("xra_");
        let new_digest = token_digest(&new_token);
        {
            let Ok(mut table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            let Some(current) = table.sessions.get(id) else {
                return Err(AccessError::new(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "relay access session not found or ended",
                ));
            };
            let old_digest = current.token_digest.clone();
            if table
                .by_token
                .get(&old_digest)
                .is_some_and(|current| current == id)
            {
                table.by_token.remove(&old_digest);
            }
            table.by_token.insert(new_digest.clone(), id.to_string());
            if let Some(session) = table.sessions.get_mut(id) {
                session.prev_digest = Some((old_digest, now + Duration::from_secs(5)));
                session.token_digest = new_digest.clone();
                session.token_plain = new_token.clone();
                session.expires_at = expires;
                session.renew_after = renew_at;
                session.generation = authorized.generation;
                session.policy_epoch = authorized.policy_epoch;
                session.policy_version =
                    authorized.visitor_policy_version + authorized.owner_policy_version;
            }
        }
        let update = sqlx::query(
            "UPDATE relay_access_sessions SET access_token_digest = ?, expires_at = ?, renew_after = ?, generation = ?, policy_version = ? WHERE id = ? AND status = 'active'",
        )
        .bind(&new_digest)
        .bind(format_epoch_ms(expires))
        .bind(format_epoch_ms(renew_at))
        .bind(authorized.generation as i64)
        .bind(authorized.visitor_policy_version + authorized.owner_policy_version)
        .bind(id)
        .execute(store.pool())
        .await;
        if update.is_err() {
            return Err(AccessError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "persist relay access renewal failed",
            ));
        }
        Ok(AccessRenewed {
            id: id.to_string(),
            access_token: new_token,
            expires_at: format_epoch_ms(expires),
            renew_after: format_epoch_ms(renew_at),
        })
    }

    pub async fn end(
        &self,
        store: &ServerStore,
        visitor_id: &str,
        id: &str,
    ) -> Result<bool, AccessError> {
        let exists = {
            let Ok(table) = self.table.lock() else {
                return Err(AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "access registry unavailable",
                ));
            };
            table
                .sessions
                .get(id)
                .filter(|session| session.user_id == visitor_id)
                .is_some()
        };
        if !exists {
            let row: Option<(String,)> = sqlx::query_as(
                "SELECT CONVERT(user_id USING utf8mb4) FROM relay_access_sessions WHERE id = ?",
            )
            .bind(id)
            .fetch_optional(store.pool())
            .await
            .map_err(|_| {
                AccessError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "lookup relay session failed",
                )
            })?;
            if row.is_none() {
                return Err(AccessError::new(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "relay access session not found",
                ));
            }
            let Some((owner,)) = row else { return Ok(true) };
            if owner != visitor_id {
                return Err(AccessError::new(
                    StatusCode::FORBIDDEN,
                    "remote_denied",
                    "relay access session belongs to another account",
                ));
            }
            return Ok(true);
        }
        self.terminate(store, id, "ended", "closed").await;
        Ok(true)
    }

    pub fn bind_app_ticket(
        &self,
        access_id: &str,
        ticket: &str,
        harness_id: &str,
        path_prefix: &str,
        ttl: Duration,
    ) -> Result<(), &'static str> {
        let mut table = self
            .table
            .lock()
            .map_err(|_| "ticket table lock poisoned")?;
        let now = Instant::now();
        table.tickets.retain(|_, binding| binding.expires_at > now);
        let digest = token_digest(ticket);
        // Refreshing an existing binding must not fail just because the table
        // is at capacity; only a new ticket is refused.
        if table.tickets.len() >= 2048 && !table.tickets.contains_key(&digest) {
            return Err("ticket table is full");
        }
        table.tickets.insert(
            digest,
            AppTicketBinding {
                access_id: access_id.to_string(),
                harness_id: harness_id.to_string(),
                path_prefix: path_prefix.to_string(),
                expires_at: now + ttl,
            },
        );
        Ok(())
    }

    pub fn consume_app_ticket(&self, ticket: &str) -> Option<AppTicketBinding> {
        let digest = token_digest(ticket);
        let binding = self.table.lock().ok()?.tickets.remove(&digest)?;
        (binding.expires_at > Instant::now()).then_some(binding)
    }

    pub fn bind_app_cookie(
        &self,
        access_id: &str,
        cookie_value: &str,
        harness_id: &str,
        path_prefix: &str,
    ) -> bool {
        let Ok(mut table) = self.table.lock() else {
            return false;
        };
        let now = Instant::now();
        table.cookies.retain(|_, binding| binding.expires_at > now);
        let digest = token_digest(cookie_value);
        // Refreshing an existing binding must not fail just because the table
        // is at capacity; only a new cookie is refused.
        if table.cookies.len() >= 4096 && !table.cookies.contains_key(&digest) {
            return false;
        }
        table.cookies.insert(
            digest,
            AppCookieBinding {
                access_id: access_id.to_string(),
                harness_id: harness_id.to_string(),
                path_prefix: path_prefix.to_string(),
                expires_at: now + Duration::from_secs(2 * 60 * 60),
            },
        );
        true
    }

    pub fn lookup_app_cookie(&self, cookie_value: &str) -> Option<AppCookieBinding> {
        let digest = token_digest(cookie_value);
        let table = self.table.lock().ok()?;
        let binding = table.cookies.get(&digest)?;
        (binding.expires_at > Instant::now()).then(|| binding.clone())
    }

    pub fn active_count(&self) -> usize {
        self.table.lock().map(|t| t.sessions.len()).unwrap_or(0)
    }

    pub fn snapshot_active(&self) -> Vec<Value> {
        let Ok(table) = self.table.lock() else {
            return Vec::new();
        };
        table
            .sessions
            .values()
            .map(|session| {
                json!({
                    "id": session.id,
                    "user_id": session.user_id,
                    "client_id": session.client_id,
                    "login_session_id": session.login_session_id,
                    "harness_id": session.harness_id,
                    "key_id": session.key_id,
                    "origin": session.origin,
                    "generation": session.generation,
                    "policy_epoch": session.policy_epoch,
                    "created_at": session.created_at,
                    "expires_at": format_epoch_ms(session.expires_at),
                    "renew_after": format_epoch_ms(session.renew_after),
                })
            })
            .collect()
    }

    pub fn snapshot_ids_for_harness(&self, harness_id: &str) -> Vec<String> {
        self.table
            .lock()
            .ok()
            .and_then(|table| table.by_harness.get(harness_id).cloned())
            .map(|set| set.into_iter().collect())
            .unwrap_or_default()
    }

    pub fn snapshot_all_active(&self) -> Vec<AccessSession> {
        self.table
            .lock()
            .map(|table| table.sessions.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Periodic fail-closed revalidation of every active logical session.
    pub async fn revalidate_all(&self, registry: &Arc<RelayRegistry>, store: &Arc<ServerStore>) {
        let sessions = self.snapshot_all_active();
        for session in sessions {
            let result = Self::validate_conditions(
                registry,
                store,
                &registry.config,
                &session.user_id,
                &session.login_session_id,
                &session.client_id,
                &session.harness_id,
                &session.key_id,
            )
            .await;
            match result {
                Ok(authorized)
                    if authorized.generation == session.generation
                        && authorized.policy_epoch == session.policy_epoch
                        && authorized.visitor_policy_version + authorized.owner_policy_version
                            == session.policy_version => {}
                Ok(_) => {
                    self.terminate(store, &session.id, "revoked", "policy_changed")
                        .await;
                }
                Err(error) => {
                    let status = if error.status == StatusCode::SERVICE_UNAVAILABLE {
                        "interrupted"
                    } else {
                        "revoked"
                    };
                    self.terminate(store, &session.id, status, error.code).await;
                }
            }
        }
    }
}

fn insert_index(map: &mut HashMap<String, HashSet<String>>, key: &str, id: &str) {
    map.entry(key.to_string())
        .or_default()
        .insert(id.to_string());
}

fn insert_key_index(
    map: &mut HashMap<(String, String), HashSet<String>>,
    harness_id: &str,
    key_id: &str,
    id: &str,
) {
    map.entry((harness_id.to_string(), key_id.to_string()))
        .or_default()
        .insert(id.to_string());
}

pub fn format_epoch_ms(instant: Instant) -> String {
    let now_instant = Instant::now();
    let delta = instant.saturating_duration_since(now_instant);
    (chrono::Utc::now() + chrono::Duration::milliseconds(delta.as_millis() as i64))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

#[derive(Debug, Clone)]
pub struct RelayHarnessInfo {
    pub owner_account_id: Option<String>,
    pub label: Option<String>,
    pub local_enabled: bool,
    pub owner_revoked: bool,
    pub policy_epoch: u64,
    pub protocol: Option<String>,
}

pub async fn relay_harness_info(
    store: &ServerStore,
    harness_id: &str,
) -> Result<Option<RelayHarnessInfo>, String> {
    let row: Option<(
        Option<String>,
        Option<String>,
        Option<i8>,
        Option<i8>,
        Option<i64>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(h.owner_account_id USING utf8mb4), CONVERT(r.label USING utf8mb4), r.local_enabled, r.owner_revoked, r.policy_epoch, CONVERT(r.protocol USING utf8mb4) FROM harnesses h LEFT JOIN harness_relay r ON r.harness_id = h.id WHERE h.id = ?",
    )
    .bind(harness_id)
    .fetch_optional(store.pool())
    .await
    .map_err(|_| "lookup relay harness failed".to_string())?;
    Ok(row.map(
        |(owner, label, local, revoked, epoch, protocol)| RelayHarnessInfo {
            owner_account_id: owner,
            label,
            local_enabled: local.unwrap_or(0) != 0,
            owner_revoked: revoked.unwrap_or(0) != 0,
            policy_epoch: epoch.unwrap_or(0).max(0) as u64,
            protocol,
        },
    ))
}
