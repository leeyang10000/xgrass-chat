//! Persistence helpers for relay authorization, label allocation and policy
//! epochs. Live session state is never stored here.

use std::sync::Arc;

use xgrass_relay_protocol::PROTOCOL;

use crate::relay::config::{RelayConfig, RelayRuntimePolicy};
use crate::relay::registry::RelayRegistry;
use crate::store::{now_utc, token_digest, ServerStore};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRuntimeSettings {
    pub enabled: bool,
    pub pilot_nodes: Vec<String>,
    pub updated_at: String,
    pub updated_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRecord {
    pub harness_id: String,
    pub label: String,
    pub local_enabled: bool,
    pub owner_revoked: bool,
    pub policy_epoch: u64,
    pub protocol: Option<String>,
    pub updated_at: String,
    pub last_status_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RelayView {
    pub protocol: Option<String>,
    pub status: String,
    pub public_origin: Option<String>,
    pub policy_epoch: u64,
    pub reason_code: Option<String>,
    pub local_enabled: bool,
}

impl RelayView {
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("protocol".into(), serde_json::json!(self.protocol));
        map.insert("status".into(), serde_json::json!(self.status));
        map.insert(
            "public_origin".into(),
            serde_json::json!(self.public_origin),
        );
        map.insert("policy_epoch".into(), serde_json::json!(self.policy_epoch));
        map.insert("local_enabled".into(), serde_json::json!(self.local_enabled));
        if let Some(reason) = &self.reason_code {
            map.insert("reason_code".into(), serde_json::json!(reason));
        }
        serde_json::Value::Object(map)
    }
}

pub fn label_for_harness(harness_id: &str, attempt: u32) -> String {
    let digest = token_digest(&format!("xgrass-relay-label:{harness_id}"));
    let base = format!("xgrass-{}", &digest[..10]);
    if attempt == 0 {
        base
    } else {
        format!("{base}-{attempt}")
    }
}

pub fn public_origin(config: &RelayConfig, label: &str) -> String {
    config.public_origin_for_label(label)
}

pub async fn relay_record(
    store: &ServerStore,
    harness_id: &str,
) -> Result<Option<RelayRecord>, String> {
    let row: Option<(
        String,
        String,
        i8,
        i8,
        i64,
        Option<String>,
        String,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(harness_id USING utf8mb4), CONVERT(label USING utf8mb4), local_enabled, owner_revoked, policy_epoch, CONVERT(protocol USING utf8mb4), updated_at, last_status_at FROM harness_relay WHERE harness_id = ?",
    )
    .bind(harness_id)
    .fetch_optional(store.pool())
    .await
    .map_err(|_| "lookup harness relay failed".to_string())?;
    Ok(row.map(
        |(
            harness_id,
            label,
            local_enabled,
            owner_revoked,
            policy_epoch,
            protocol,
            updated_at,
            last_status_at,
        )| RelayRecord {
            harness_id,
            label,
            local_enabled: local_enabled != 0,
            owner_revoked: owner_revoked != 0,
            policy_epoch: policy_epoch.max(0) as u64,
            protocol,
            updated_at,
            last_status_at,
        },
    ))
}

/// Apply sync-reported relay negotiation: allocate a stable non-reusable
/// label once if absent; never override an existing local toggle/revocation.
pub async fn sync_relay_intent(
    store: &ServerStore,
    harness_id: &str,
    protocol: Option<&str>,
    local_enabled: bool,
) -> Result<(), String> {
    let now = now_utc();
    let mut tx = store
        .pool()
        .begin()
        .await
        .map_err(|_| "begin relay sync failed".to_string())?;
    let harness: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT CONVERT(owner_account_id USING utf8mb4) FROM harnesses WHERE id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| "lock harness for relay sync failed".to_string())?;
    let Some((owner,)) = harness else {
        let _ = tx.rollback().await;
        return Ok(());
    };
    let existing: Option<(i8, i8)> = sqlx::query_as(
        "SELECT local_enabled, owner_revoked FROM harness_relay WHERE harness_id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| "load relay record failed".to_string())?;
    if let Some((_, _)) = existing {
        // Only protocol negotiation is updated on existing records; explicit
        // PUT controls local_enabled and owner revocation is never cleared by
        // a device retry.
        sqlx::query(
            "UPDATE harness_relay SET protocol = COALESCE(?, protocol), updated_at = ? WHERE harness_id = ?",
        )
        .bind(protocol)
        .bind(&now)
        .bind(harness_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| "update relay protocol failed".to_string())?;
        tx.commit()
            .await
            .map_err(|_| "commit relay sync failed".to_string())?;
        return Ok(());
    }
    if owner.is_none() || !local_enabled {
        // Unowned legacy node or no local consent: no label allocation.
        tx.commit()
            .await
            .map_err(|_| "commit relay sync failed".to_string())?;
        return Ok(());
    }
    let protocol = if protocol == Some(PROTOCOL) {
        Some(PROTOCOL.to_string())
    } else {
        None
    };
    if protocol.is_none() {
        tx.commit()
            .await
            .map_err(|_| "commit relay sync failed".to_string())?;
        return Ok(());
    }
    for attempt in 0..16u32 {
        let label = label_for_harness(harness_id, attempt);
        let result = sqlx::query(
            "INSERT INTO harness_relay (harness_id, label, local_enabled, owner_revoked, policy_epoch, protocol, created_at, updated_at) VALUES (?, ?, ?, 0, 1, ?, ?, ?)",
        )
        .bind(harness_id)
        .bind(&label)
        .bind(if local_enabled { 1 } else { 0 })
        .bind(&protocol)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await;
        match result {
            Ok(_) => {
                tx.commit()
                    .await
                    .map_err(|_| "commit relay allocation failed".to_string())?;
                return Ok(());
            }
            Err(error) => {
                if crate::store::mysql_error_code_pub(&error) == Some(1062) {
                    // Could be harness_id duplicate from a concurrent sync.
                    let exists: Option<(i8,)> =
                        sqlx::query_as("SELECT 1 FROM harness_relay WHERE harness_id = ?")
                            .bind(harness_id)
                            .fetch_optional(&mut *tx)
                            .await
                            .map_err(|_| "check relay record failed".to_string())?;
                    if exists.is_some() {
                        tx.rollback()
                            .await
                            .map_err(|_| "rollback relay sync failed".to_string())?;
                        return Ok(());
                    }
                    continue;
                }
                let _ = tx.rollback().await;
                return Err("allocate relay label failed".to_string());
            }
        }
    }
    let _ = tx.rollback().await;
    Err("allocate relay label failed: collision retries exhausted".to_string())
}

#[derive(Debug)]
pub enum RelayToggleError {
    NotFound,
    NoOwner,
    ProtocolUnsupported,
    Conflict(u64),
    Store(String),
}

/// Explicit device-credential toggle (`PUT /v1/harness/relay`).
pub async fn toggle_relay_intent(
    store: &ServerStore,
    harness_id: &str,
    enabled: bool,
    expected_epoch: u64,
) -> Result<(RelayRecord, bool), RelayToggleError> {
    let now = now_utc();
    let mut tx = store
        .pool()
        .begin()
        .await
        .map_err(|_| RelayToggleError::Store("begin relay toggle failed".into()))?;
    let harness: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT CONVERT(owner_account_id USING utf8mb4) FROM harnesses WHERE id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| RelayToggleError::Store("lock harness failed".into()))?;
    let Some((owner,)) = harness else {
        let _ = tx.rollback().await;
        return Err(RelayToggleError::NotFound);
    };
    let row: Option<(String, i8, i8, i64, Option<String>)> = sqlx::query_as(
        "SELECT CONVERT(label USING utf8mb4), local_enabled, owner_revoked, policy_epoch, CONVERT(protocol USING utf8mb4) FROM harness_relay WHERE harness_id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| RelayToggleError::Store("load relay failed".into()))?;
    let Some((label, local_enabled, owner_revoked, policy_epoch, protocol)) = row else {
        let _ = tx.rollback().await;
        if owner.is_none() {
            return Err(RelayToggleError::NoOwner);
        }
        return Err(RelayToggleError::NotFound);
    };
    let epoch = policy_epoch.max(0) as u64;
    let local = local_enabled != 0;
    let revoked = owner_revoked != 0;
    if enabled && protocol.as_deref() != Some(PROTOCOL) {
        let _ = tx.rollback().await;
        return Err(RelayToggleError::ProtocolUnsupported);
    }
    if local == enabled {
        // Idempotent repeat (including a stale retry one epoch behind).
        if expected_epoch == epoch || expected_epoch.saturating_add(1) == epoch {
            tx.commit()
                .await
                .map_err(|_| RelayToggleError::Store("commit relay toggle failed".into()))?;
            let record = RelayRecord {
                harness_id: harness_id.to_string(),
                label,
                local_enabled: local,
                owner_revoked: revoked,
                policy_epoch: epoch,
                protocol,
                updated_at: now,
                last_status_at: None,
            };
            return Ok((record, false));
        }
        let _ = tx.rollback().await;
        return Err(RelayToggleError::Conflict(epoch));
    }
    if expected_epoch != epoch {
        let _ = tx.rollback().await;
        return Err(RelayToggleError::Conflict(epoch));
    }
    let next_epoch = epoch.saturating_add(1);
    sqlx::query(
        "UPDATE harness_relay SET local_enabled = ?, policy_epoch = ?, updated_at = ? WHERE harness_id = ? AND policy_epoch = ?",
    )
    .bind(if enabled { 1 } else { 0 })
    .bind(next_epoch as i64)
    .bind(&now)
    .bind(harness_id)
    .bind(epoch as i64)
    .execute(&mut *tx)
    .await
    .map_err(|_| RelayToggleError::Store("update relay toggle failed".into()))?;
    tx.commit()
        .await
        .map_err(|_| RelayToggleError::Store("commit relay toggle failed".into()))?;
    Ok((
        RelayRecord {
            harness_id: harness_id.to_string(),
            label,
            local_enabled: enabled,
            owner_revoked: revoked,
            policy_epoch: next_epoch,
            protocol,
            updated_at: now,
            last_status_at: None,
        },
        true,
    ))
}

#[derive(Debug)]
pub enum OwnerPolicyError {
    NotFound,
    NotOwner,
    Conflict(u64),
    InvalidInput(String),
    Store(String),
}

/// Owner-only revoke/re-approve. Re-approval clears only the owner revocation
/// and never replaces local consent.
pub async fn set_owner_revoked(
    store: &ServerStore,
    harness_id: &str,
    owner_id: &str,
    revoke: bool,
    expected_epoch: u64,
) -> Result<RelayRecord, OwnerPolicyError> {
    let now = now_utc();
    let mut tx = store
        .pool()
        .begin()
        .await
        .map_err(|_| OwnerPolicyError::Store("begin owner policy failed".into()))?;
    let harness: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT CONVERT(owner_account_id USING utf8mb4) FROM harnesses WHERE id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| OwnerPolicyError::Store("lock harness failed".into()))?;
    let Some((owner,)) = harness else {
        let _ = tx.rollback().await;
        return Err(OwnerPolicyError::NotFound);
    };
    if owner.as_deref() != Some(owner_id) {
        let _ = tx.rollback().await;
        return Err(OwnerPolicyError::NotOwner);
    }
    let row: Option<(
        String,
        i8,
        i8,
        i64,
        Option<String>,
        String,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(label USING utf8mb4), local_enabled, owner_revoked, policy_epoch, CONVERT(protocol USING utf8mb4), updated_at, last_status_at FROM harness_relay WHERE harness_id = ? FOR UPDATE",
    )
    .bind(harness_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| OwnerPolicyError::Store("load relay failed".into()))?;
    let Some((
        label,
        local_enabled,
        owner_revoked,
        policy_epoch,
        protocol,
        updated_at,
        last_status_at,
    )) = row
    else {
        let _ = tx.rollback().await;
        return Err(OwnerPolicyError::NotFound);
    };
    let epoch = policy_epoch.max(0) as u64;
    if expected_epoch != epoch {
        let _ = tx.rollback().await;
        return Err(OwnerPolicyError::Conflict(epoch));
    }
    let already = (owner_revoked != 0) == revoke;
    let next_epoch = if already {
        epoch
    } else {
        epoch.saturating_add(1)
    };
    if !already {
        sqlx::query(
            "UPDATE harness_relay SET owner_revoked = ?, policy_epoch = ?, updated_at = ? WHERE harness_id = ? AND policy_epoch = ?",
        )
        .bind(if revoke { 1 } else { 0 })
        .bind(next_epoch as i64)
        .bind(&now)
        .bind(harness_id)
        .bind(epoch as i64)
        .execute(&mut *tx)
        .await
        .map_err(|_| OwnerPolicyError::Store("update owner revocation failed".into()))?;
    }
    tx.commit()
        .await
        .map_err(|_| OwnerPolicyError::Store("commit owner policy failed".into()))?;
    Ok(RelayRecord {
        harness_id: harness_id.to_string(),
        label,
        local_enabled: local_enabled != 0,
        owner_revoked: revoke,
        policy_epoch: next_epoch,
        protocol,
        updated_at: if already { updated_at } else { now },
        last_status_at,
    })
}

/// Bump the policy epoch (used for device rebind, key revocation/rotation and
/// ownership changes) and optionally clear local consent.
pub async fn bump_relay_epoch(
    store: &ServerStore,
    harness_id: &str,
    clear_local_consent: bool,
) -> Result<(), String> {
    let now = now_utc();
    if clear_local_consent {
        sqlx::query(
            "UPDATE harness_relay SET local_enabled = 0, owner_revoked = 0, policy_epoch = policy_epoch + 1, updated_at = ? WHERE harness_id = ?",
        )
        .bind(&now)
        .bind(harness_id)
        .execute(store.pool())
        .await
        .map_err(|_| "bump relay epoch failed".to_string())?;
    } else {
        sqlx::query(
            "UPDATE harness_relay SET policy_epoch = policy_epoch + 1, updated_at = ? WHERE harness_id = ?",
        )
        .bind(&now)
        .bind(harness_id)
        .execute(store.pool())
        .await
        .map_err(|_| "bump relay epoch failed".to_string())?;
    }
    Ok(())
}

/// Compute the authorization-level relay view and overlay live session state.
pub fn relay_view(
    config: &RelayConfig,
    harness_id: &str,
    record: Option<&RelayRecord>,
    registry: &RelayRegistry,
) -> RelayView {
    let Some(record) = record else {
        return RelayView {
            protocol: Some(PROTOCOL.to_string()),
            status: "disabled".to_string(),
            public_origin: None,
            policy_epoch: 0,
            reason_code: if !registry.is_enabled() || !registry.pilot_allows(harness_id) {
                Some("remote_denied".to_string())
            } else {
                None
            },
            local_enabled: false,
        };
    };
    let candidate_origin = Some(config.public_origin_for_label(&record.label));
    if !registry.is_enabled() || !registry.pilot_allows(harness_id) {
        return RelayView {
            protocol: record.protocol.clone(),
            status: "disabled".to_string(),
            public_origin: candidate_origin,
            policy_epoch: record.policy_epoch,
            reason_code: Some("remote_denied".to_string()),
            local_enabled: record.local_enabled,
        };
    }
    if record.owner_revoked {
        return RelayView {
            protocol: record.protocol.clone(),
            status: "revoked".to_string(),
            public_origin: candidate_origin,
            policy_epoch: record.policy_epoch,
            reason_code: Some("revoked".to_string()),
            local_enabled: record.local_enabled,
        };
    }
    if record.protocol.as_deref() != Some(PROTOCOL) {
        return RelayView {
            protocol: record.protocol.clone(),
            status: "unsupported".to_string(),
            public_origin: candidate_origin,
            policy_epoch: record.policy_epoch,
            reason_code: Some("unsupported_protocol".to_string()),
            local_enabled: record.local_enabled,
        };
    }
    if !record.local_enabled {
        return RelayView {
            protocol: record.protocol.clone(),
            status: "disabled".to_string(),
            public_origin: candidate_origin,
            policy_epoch: record.policy_epoch,
            reason_code: None,
            local_enabled: false,
        };
    }
    let session = registry.current_session(harness_id).filter(|session| {
        session.ready.load(std::sync::atomic::Ordering::SeqCst)
            && session.policy_epoch == record.policy_epoch
    });
    match session {
        Some(session) => RelayView {
            protocol: record.protocol.clone(),
            status: "ready".to_string(),
            public_origin: Some(session.public_origin.clone()),
            policy_epoch: record.policy_epoch,
            reason_code: None,
            local_enabled: true,
        },
        None => RelayView {
            protocol: record.protocol.clone(),
            status: if registry.is_connecting(harness_id) {
                "connecting".to_string()
            } else {
                "offline".to_string()
            },
            public_origin: candidate_origin,
            policy_epoch: record.policy_epoch,
            reason_code: None,
            local_enabled: true,
        },
    }
}

/// Overlay live online state onto a claimed key before API serialization.
pub fn overlay_claimed_key(state: &crate::ServerState, key: &mut crate::store::ClaimedKey) {
    let base = key
        .relay_status
        .clone()
        .unwrap_or_else(|| "disabled".to_string());
    let (status, endpoint) = if !state.relay.is_enabled() || !state.relay.pilot_allows(&key.harness_id)
    {
        ("disabled".to_string(), None)
    } else if base != "offline" {
        (base, None)
    } else if let Some(session) = state
        .relay
        .current_session(&key.harness_id)
        .filter(|session| {
            session.ready.load(std::sync::atomic::Ordering::SeqCst)
                && session.policy_epoch == key.relay_policy_epoch
        })
    {
        ("ready".to_string(), Some(session.public_origin.clone()))
    } else if state.relay.is_connecting(&key.harness_id) {
        ("connecting".to_string(), None)
    } else {
        ("offline".to_string(), None)
    };
    key.relay_status = Some(status.clone());
    key.relay_endpoint = if status == "ready" { endpoint } else { None };
    // Legacy FRP fields never carry relay data.
    key.frp_endpoint = None;
    key.frp_status = Some("disabled".to_string());
}

pub fn claimed_key_base_status(record: Option<&RelayRecord>) -> String {
    match record {
        None => "disabled".to_string(),
        Some(record) if record.owner_revoked => "revoked".to_string(),
        Some(record) if record.protocol.as_deref() != Some(PROTOCOL) => "unsupported".to_string(),
        Some(record) if !record.local_enabled => "disabled".to_string(),
        Some(_) => "offline".to_string(),
    }
}

fn parse_pilot_nodes_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw)
        .ok()
        .map(|nodes| {
            nodes
                .into_iter()
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub async fn load_runtime_settings(
    store: &ServerStore,
) -> Result<Option<RelayRuntimeSettings>, String> {
    let row: Option<(i8, String, String, Option<String>)> = sqlx::query_as(
        "SELECT enabled, CONVERT(pilot_nodes USING utf8mb4), updated_at, CONVERT(updated_by USING utf8mb4) FROM relay_runtime_settings WHERE singleton = 1",
    )
    .fetch_optional(store.pool())
    .await
    .map_err(|_| "lookup relay runtime settings failed".to_string())?;
    Ok(row.map(|(enabled, pilot_nodes, updated_at, updated_by)| {
        RelayRuntimeSettings {
            enabled: enabled != 0,
            pilot_nodes: parse_pilot_nodes_json(&pilot_nodes),
            updated_at,
            updated_by,
        }
    }))
}

pub async fn save_runtime_settings(
    store: &ServerStore,
    enabled: bool,
    pilot_nodes: &[String],
    updated_by: Option<&str>,
) -> Result<RelayRuntimeSettings, String> {
    let now = now_utc();
    let encoded = serde_json::to_string(pilot_nodes).unwrap_or_else(|_| "[]".to_string());
    sqlx::query(
        "INSERT INTO relay_runtime_settings (singleton, enabled, pilot_nodes, updated_at, updated_by) VALUES (1, ?, ?, ?, ?) ON DUPLICATE KEY UPDATE enabled = VALUES(enabled), pilot_nodes = VALUES(pilot_nodes), updated_at = VALUES(updated_at), updated_by = VALUES(updated_by)",
    )
    .bind(if enabled { 1 } else { 0 })
    .bind(&encoded)
    .bind(&now)
    .bind(updated_by)
    .execute(store.pool())
    .await
    .map_err(|_| "save relay runtime settings failed".to_string())?;
    Ok(RelayRuntimeSettings {
        enabled,
        pilot_nodes: pilot_nodes.to_vec(),
        updated_at: now,
        updated_by: updated_by.map(str::to_string),
    })
}

pub async fn hydrate_runtime_policy(state: &crate::ServerState) -> Result<(), String> {
    match load_runtime_settings(&state.store).await? {
        Some(settings) => {
            crate::relay::config::validate_pilot_nodes(&settings.pilot_nodes)?;
            state.relay.apply_runtime_policy(RelayRuntimePolicy {
                enabled: settings.enabled,
                pilot_nodes: settings.pilot_nodes,
            });
        }
        None => {
            let policy = state.relay.runtime_policy();
            let _ = save_runtime_settings(
                &state.store,
                policy.enabled,
                &policy.pilot_nodes,
                None,
            )
            .await?;
        }
    }
    Ok(())
}

pub fn validate_sync_protocol(protocol: Option<&str>) -> Result<(), String> {
    if let Some(protocol) = protocol {
        if protocol.is_empty()
            || protocol.len() > 64
            || !protocol
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("invalid relay protocol identifier".into());
        }
    }
    Ok(())
}

pub fn _assert_send_sync(_: &RelayRegistry) {}
pub fn _arc_send_sync(_: &Arc<ServerStore>) {}
