//! Admin control plane: policy templates/overrides, blacklists, device
//! management, relay sessions, usage and audit trails. All handlers require a
//! live admin web cookie session (CSRF enforced by `AdminUser`).

use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::auth::{error_response, AdminUser, AuthUser, ServerState};
use crate::policy::{
    exceeded, LimitKind, PermissionOverrides, PermissionValues, PolicyError, PolicyTemplate,
};
use crate::store::{now_utc, random_id, ServerStore};

pub fn admin_routes() -> Router<ServerState> {
    Router::new()
        .route("/v1/admin/relay/overview", get(overview))
        .route(
            "/v1/admin/relay/settings",
            get(relay_settings).put(put_relay_settings),
        )
        .route("/v1/admin/policies", get(list_policies).post(create_policy))
        .route("/v1/admin/policies/preview", post(preview_policy))
        .route("/v1/admin/policies/{id}", patch(update_policy))
        .route(
            "/v1/admin/users/{id}/policy",
            get(get_account_policy).put(set_account_policy),
        )
        .route("/v1/admin/bans", get(list_bans).post(create_ban))
        .route("/v1/admin/bans/{id}", delete(lift_ban))
        .route("/v1/admin/harnesses", get(list_harnesses))
        .route("/v1/admin/harnesses/{id}/owner", put(set_harness_owner))
        .route(
            "/v1/admin/harnesses/{id}/relay-policy",
            put(admin_harness_relay_policy),
        )
        .route("/v1/admin/clients", get(list_clients))
        .route("/v1/admin/clients/{id}", delete(revoke_client))
        .route("/v1/admin/relay-sessions", get(list_relay_sessions))
        .route("/v1/admin/relay-sessions/{id}", delete(force_end_session))
        .route("/v1/admin/usage", get(admin_usage))
        .route("/v1/admin/audit", get(list_audit))
}

fn no_store(value: Value, status: StatusCode) -> Response {
    let mut response = (status, Json(value)).into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::header::HeaderValue::from_static("no-store"),
    );
    response
}

fn ok(value: Value) -> Response {
    no_store(value, StatusCode::OK)
}

fn policy_error(err: PolicyError) -> Response {
    match err {
        PolicyError::NotFound(message) => {
            error_response(StatusCode::NOT_FOUND, "not_found", &message)
        }
        PolicyError::Conflict(message) => {
            error_response(StatusCode::CONFLICT, "policy_conflict", &message)
        }
        PolicyError::InvalidInput(message) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        PolicyError::Store(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "policy persistence failed",
        ),
    }
}

async fn record_audit(
    store: &ServerStore,
    actor: &AdminUser,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    summary: &str,
    outcome: &str,
) {
    let id = random_id("aud_");
    let correlation_id = random_id("cor_");
    let _ = sqlx::query(
        "INSERT INTO admin_audit_logs (id, actor_user_id, action, target_type, target_id, summary, outcome, correlation_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&actor.0.session.user_id)
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(summary.chars().take(480).collect::<String>())
    .bind(outcome)
    .bind(&correlation_id)
    .bind(now_utc())
    .execute(store.pool())
    .await;
}

fn require_reason(raw: &str) -> Result<String, Response> {
    let reason = raw.trim();
    if reason.is_empty() || reason.chars().count() > 500 {
        return Err(error_response(
            StatusCode::BAD_REQUEST,
            "reason_required",
            "a reason of 1-500 characters is required",
        ));
    }
    Ok(reason.to_string())
}

// ------------------------------------------------------------- overview

async fn overview(State(state): State<ServerState>, _admin: AdminUser) -> Response {
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let usage = match state
        .store
        .admin_usage_summary(Some(&today), Some(&today), "day", 10)
        .await
    {
        Ok(value) => value,
        Err(_) => {
            json!({ "today_totals": { "upload_bytes": 0, "download_bytes": 0, "requests": 0 } })
        }
    };
    let online = state.relay.active_count();
    let active_access = state.relay.access.active_count();
    let active_db: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM relay_access_sessions WHERE status = 'active'")
            .fetch_one(state.store.pool())
            .await
            .unwrap_or((0,));
    let policy = state.relay.runtime_policy();
    ok(json!({
        "relay_enabled": policy.enabled,
        "pilot_nodes": policy.pilot_nodes,
        "pilot_node_count": policy.pilot_nodes.len(),
        "online_harnesses": online,
        "active_streams": state.relay.snapshot_metrics()["active_streams"],
        "pending_streams": state.relay.snapshot_metrics()["pending_streams"],
        "active_access_sessions": active_access,
        "db_active_access_sessions": active_db.0,
        "metrics": state.relay.snapshot_metrics(),
        "usage": usage,
        "usage_meter": state.relay.usage.health_snapshot().await,
    }))
}

fn settings_json(settings: &crate::relay::store::RelayRuntimeSettings) -> Value {
    json!({
        "enabled": settings.enabled,
        "pilot_nodes": settings.pilot_nodes,
        "updated_at": settings.updated_at,
        "updated_by": settings.updated_by,
    })
}

async fn relay_settings(State(state): State<ServerState>, _admin: AdminUser) -> Response {
    let stored = match crate::relay::store::load_runtime_settings(&state.store).await {
        Ok(value) => value,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "lookup relay settings failed",
            )
        }
    };
    let policy = state.relay.runtime_policy();
    let settings = stored.unwrap_or(crate::relay::store::RelayRuntimeSettings {
        enabled: policy.enabled,
        pilot_nodes: policy.pilot_nodes.clone(),
        updated_at: String::new(),
        updated_by: None,
    });
    ok(json!({
        "enabled": policy.enabled,
        "pilot_nodes": policy.pilot_nodes,
        "updated_at": settings.updated_at,
        "updated_by": settings.updated_by,
    }))
}

#[derive(Debug, Deserialize)]
struct PutRelaySettingsRequest {
    enabled: bool,
    #[serde(default)]
    pilot_nodes: Vec<String>,
    reason: String,
}

async fn put_relay_settings(
    State(state): State<ServerState>,
    admin: AdminUser,
    Json(request): Json<PutRelaySettingsRequest>,
) -> Response {
    let reason = match require_reason(&request.reason) {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let pilot_nodes: Vec<String> = request
        .pilot_nodes
        .iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect();
    if let Err(message) = crate::relay::config::validate_pilot_nodes(&pilot_nodes) {
        return error_response(StatusCode::BAD_REQUEST, "invalid_input", &message);
    }
    let settings = match crate::relay::store::save_runtime_settings(
        &state.store,
        request.enabled,
        &pilot_nodes,
        Some(&admin.0.session.user_id),
    )
    .await
    {
        Ok(settings) => settings,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "save relay settings failed",
            )
        }
    };
    state
        .relay
        .apply_runtime_policy(crate::relay::RelayRuntimePolicy {
            enabled: settings.enabled,
            pilot_nodes: settings.pilot_nodes.clone(),
        });
    crate::relay::revalidate_all(&state).await;
    record_audit(
        &state.store,
        &admin,
        "relay.settings.update",
        "relay",
        None,
        &format!(
            "enabled={} pilots={} reason={}",
            settings.enabled,
            settings.pilot_nodes.len(),
            reason
        ),
        "ok",
    )
    .await;
    ok(settings_json(&settings))
}

// -------------------------------------------------------------- policies

async fn list_policies(State(state): State<ServerState>, _admin: AdminUser) -> Response {
    match state.store.policy_templates().await {
        Ok(templates) => {
            let default_id = templates
                .iter()
                .find(|template| template.is_default)
                .map(|template| template.id.clone());
            ok(json!({ "templates": templates, "default_template_id": default_id }))
        }
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "list policy templates failed",
        ),
    }
}

#[derive(Debug, Deserialize)]
struct CreatePolicyRequest {
    name: String,
    permissions: PermissionValues,
}

async fn create_policy(
    State(state): State<ServerState>,
    admin: AdminUser,
    Json(request): Json<CreatePolicyRequest>,
) -> Response {
    match state
        .store
        .create_policy_template(
            &request.name,
            &request.permissions,
            Some(&admin.0.session.user_id),
        )
        .await
    {
        Ok(template) => {
            record_audit(
                &state.store,
                &admin,
                "policy.create",
                "policy_template",
                Some(&template.id),
                &format!("created policy template {}", template.name),
                "ok",
            )
            .await;
            ok(json!({ "template": template }))
        }
        Err(err) => policy_error(err),
    }
}

#[derive(Debug, Deserialize)]
struct UpdatePolicyRequest {
    expected_version: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    permissions: Option<PermissionValues>,
}

async fn update_policy(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<UpdatePolicyRequest>,
) -> Response {
    match state
        .store
        .update_policy_template(
            &id,
            request.expected_version,
            request.name.as_deref(),
            request.permissions.as_ref(),
            Some(&admin.0.session.user_id),
        )
        .await
    {
        Ok(template) => {
            record_audit(
                &state.store,
                &admin,
                "policy.update",
                "policy_template",
                Some(&template.id),
                &format!(
                    "updated policy template {} v{}",
                    template.name, template.version
                ),
                "ok",
            )
            .await;
            if let Some(permissions) = &request.permissions {
                enforce_template_accounts(&state, &template.id, permissions).await;
            }
            ok(json!({ "template": template }))
        }
        Err(err) => policy_error(err),
    }
}

#[derive(Debug, Deserialize)]
struct PreviewRequest {
    #[serde(default)]
    template_id: Option<String>,
    #[serde(default)]
    overrides: Option<PermissionOverrides>,
    #[serde(default)]
    account_ids: Vec<String>,
}

async fn preview_policy(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Json(request): Json<PreviewRequest>,
) -> Response {
    let template = match request.template_id.as_deref() {
        Some(id) => match state.store.policy_template(id).await {
            Ok(Some(template)) => template,
            _ => {
                return error_response(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "policy template not found",
                )
            }
        },
        None => match state.store.default_policy_template().await {
            Ok(Some(template)) => template,
            _ => {
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "default policy template missing",
                )
            }
        },
    };
    let permissions = request
        .overrides
        .as_ref()
        .map(|overrides| overrides.apply(&template.permissions))
        .unwrap_or_else(|| template.permissions.clone());
    if let Some(message) = permissions.validation_error() {
        return error_response(StatusCode::BAD_REQUEST, "invalid_input", message);
    }
    let mut impacts = Vec::new();
    for account_id in request.account_ids.iter().take(200) {
        let online = state.relay.active_harness_count_for_owner(account_id, "") as i64;
        let usage = state.store.quota_usage(account_id, online).await.unwrap_or(
            crate::policy::UsageCounts {
                bound_harnesses: 0,
                online_harnesses: online,
                login_clients: 0,
                remote_sessions: 0,
            },
        );
        let mut blocked = Vec::new();
        if exceeded(usage.bound_harnesses, permissions.max_bound_harnesses) {
            blocked.push(LimitKind::BoundHarnesses.code());
        }
        if exceeded(usage.online_harnesses, permissions.max_online_harnesses) {
            blocked.push(LimitKind::OnlineHarnesses.code());
        }
        if exceeded(usage.login_clients, permissions.max_login_clients) {
            blocked.push(LimitKind::LoginClients.code());
        }
        if exceeded(usage.remote_sessions, permissions.max_remote_sessions) {
            blocked.push(LimitKind::RemoteSessions.code());
        }
        impacts.push(json!({
            "account_id": account_id,
            "used": usage,
            "permissions": permissions,
            "would_exceed": blocked,
        }));
    }
    ok(json!({
        "permissions": permissions,
        "source_permissions": template.permissions,
        "impacts": impacts,
    }))
}

async fn get_account_policy(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Response {
    let user: Option<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), CONVERT(email USING utf8mb4), role, disabled_at FROM users WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(state.store.pool())
    .await
    .ok()
    .flatten();
    let Some((id, email, role, disabled_at)) = user else {
        return error_response(StatusCode::NOT_FOUND, "user_not_found", "user not found");
    };
    let policy = match state.store.effective_policy(&id).await {
        Ok(policy) => policy,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "load account policy failed",
            )
        }
    };
    let online = state.relay.active_harness_count_for_owner(&id, "") as i64;
    let usage = state
        .store
        .quota_usage(&id, online)
        .await
        .unwrap_or(crate::policy::UsageCounts {
            bound_harnesses: 0,
            online_harnesses: online,
            login_clients: 0,
            remote_sessions: 0,
        });
    let over = effective_overrides(&state, &id).await;
    ok(json!({
        "user": { "id": id, "email": email, "role": role, "disabled_at": disabled_at },
        "effective": policy,
        "overrides": over,
        "usage": usage,
    }))
}

async fn effective_overrides(state: &ServerState, id: &str) -> (Option<PermissionOverrides>,) {
    let row: Option<(
        Option<String>,
        Option<i8>,
        Option<i8>,
        Option<i8>,
        Option<i8>,
        Option<i8>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    )> = sqlx::query_as(
        "SELECT CONVERT(template_id USING utf8mb4), allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions FROM account_policies WHERE account_id = ?",
    )
    .bind(id)
    .fetch_optional(state.store.pool())
    .await
    .ok()
    .flatten();
    let Some(row) = row else {
        return (None,);
    };
    (Some(PermissionOverrides {
        allow_login: row.1.map(|v| v != 0),
        allow_bind: row.2.map(|v| v != 0),
        allow_host_relay: row.3.map(|v| v != 0),
        allow_remote_access: row.4.map(|v| v != 0),
        allow_shared_access: row.5.map(|v| v != 0),
        max_bound_harnesses: row.6.map(Some),
        max_online_harnesses: row.7.map(Some),
        max_login_clients: row.8.map(Some),
        max_remote_sessions: row.9.map(Some),
    }),)
}

#[derive(Debug, Deserialize)]
struct SetAccountPolicyRequest {
    #[serde(default)]
    template_id: Option<String>,
    #[serde(default)]
    overrides: Option<PermissionOverrides>,
    #[serde(default)]
    expected_version: Option<i64>,
}

async fn set_account_policy(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<SetAccountPolicyRequest>,
) -> Response {
    match state
        .store
        .set_account_policy(
            &id,
            request.template_id.as_deref(),
            request.overrides.as_ref(),
            request.expected_version,
            Some(&admin.0.session.user_id),
        )
        .await
    {
        Ok(policy) => {
            record_audit(
                &state.store,
                &admin,
                "policy.assign",
                "account",
                Some(&id),
                &format!(
                    "assigned policy template {:?} to account",
                    policy.template_id
                ),
                "ok",
            )
            .await;
            enforce_account_permissions(&state, &id, &policy.permissions).await;
            let online = state.relay.active_harness_count_for_owner(&id, "") as i64;
            let usage =
                state
                    .store
                    .quota_usage(&id, online)
                    .await
                    .unwrap_or(crate::policy::UsageCounts {
                        bound_harnesses: 0,
                        online_harnesses: online,
                        login_clients: 0,
                        remote_sessions: 0,
                    });
            ok(json!({ "effective": policy, "usage": usage }))
        }
        Err(err) => policy_error(err),
    }
}

async fn enforce_template_accounts(
    state: &ServerState,
    template_id: &str,
    permissions: &PermissionValues,
) {
    let accounts: Vec<(String,)> = sqlx::query_as(
        "SELECT CONVERT(account_id USING utf8mb4) FROM account_policies WHERE template_id = ?",
    )
    .bind(template_id)
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    for (account_id,) in accounts {
        if let Ok(policy) = state.store.effective_policy(&account_id).await {
            enforce_account_permissions(state, &account_id, &policy.permissions).await;
        }
    }
    let _ = permissions;
}

async fn enforce_account_permissions(
    state: &ServerState,
    account_id: &str,
    permissions: &PermissionValues,
) {
    if !permissions.allow_remote_access || !permissions.allow_login {
        state
            .relay
            .access
            .cancel_user(&state.store, account_id)
            .await;
    }
    if !permissions.allow_host_relay || !permissions.allow_remote_access {
        let harnesses: Vec<(String,)> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4) FROM harnesses WHERE owner_account_id = ?",
        )
        .bind(account_id)
        .fetch_all(state.store.pool())
        .await
        .unwrap_or_default();
        for (harness_id,) in harnesses {
            state.relay.cancel_harness(&harness_id);
            state
                .relay
                .access
                .cancel_harness(&state.store, &harness_id)
                .await;
        }
    }
    if let Some(limit) = permissions.max_online_harnesses {
        enforce_online_quota(state, account_id, limit).await;
    }
    if let Some(limit) = permissions.max_login_clients {
        enforce_login_client_quota(state, account_id, limit).await;
    }
    if !permissions.allow_login {
        let _ = sqlx::query(
            "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL",
        )
        .bind(now_utc())
        .bind(account_id)
        .execute(state.store.pool())
        .await;
    }
}

async fn enforce_online_quota(state: &ServerState, owner_id: &str, limit: i64) {
    if limit < 0 {
        return;
    }
    let mut sessions: Vec<_> = state
        .relay
        .sessions_list()
        .into_iter()
        .filter(|session| session.owner_account_id.as_deref() == Some(owner_id))
        .collect();
    if (sessions.len() as i64) <= limit {
        return;
    }
    // Keep the most recently active sessions up to the limit.
    sessions.sort_by_key(|session| std::cmp::Reverse(session.last_activity()));
    for session in sessions.into_iter().skip(limit.max(0) as usize) {
        state.relay.cancel_harness(&session.harness_id);
        state
            .relay
            .access
            .cancel_harness(&state.store, &session.harness_id)
            .await;
    }
}

async fn enforce_login_client_quota(state: &ServerState, user_id: &str, limit: i64) {
    if limit < 0 {
        return;
    }
    let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), CONVERT(client_id USING utf8mb4), created_at FROM sessions WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ? ORDER BY created_at DESC, id DESC",
    )
    .bind(user_id)
    .bind(now_utc())
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    let mut kept_clients: Vec<String> = Vec::new();
    let mut revoke = Vec::new();
    for (session_id, client_id, _created) in rows {
        let key = client_id.unwrap_or_else(|| format!("legacy:{session_id}"));
        if kept_clients.contains(&key) {
            // Same installation: multiple tabs share one slot.
            if kept_clients.len() as i64 > limit {
                revoke.push(session_id);
            }
            continue;
        }
        if kept_clients.len() as i64 >= limit {
            revoke.push(session_id);
        } else {
            kept_clients.push(key);
        }
    }
    for session_id in revoke {
        let _ =
            sqlx::query("UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE id = ?")
                .bind(now_utc())
                .bind(&session_id)
                .execute(state.store.pool())
                .await;
        state
            .relay
            .access
            .cancel_login_session(&state.store, &session_id)
            .await;
    }
}

// ------------------------------------------------------------------ bans

#[derive(Debug, Deserialize)]
struct BansQuery {
    #[serde(default)]
    subject_type: Option<String>,
    #[serde(default)]
    subject_id: Option<String>,
    #[serde(default)]
    active: Option<bool>,
}

async fn list_bans(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<BansQuery>,
) -> Response {
    match state
        .store
        .list_bans(query.subject_type.as_deref(), query.subject_id.as_deref())
        .await
    {
        Ok(bans) => {
            let now = now_utc();
            let bans: Vec<_> = bans
                .into_iter()
                .filter(|ban| query.active != Some(true) || ban.is_active(&now))
                .collect();
            ok(json!({ "bans": bans, "now": now }))
        }
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "list bans failed",
        ),
    }
}

#[derive(Debug, Deserialize)]
struct CreateBanRequest {
    subject_type: String,
    subject_id: String,
    #[serde(default = "default_scope")]
    scope: String,
    reason: String,
    #[serde(default)]
    expires_at: Option<String>,
}

fn default_scope() -> String {
    "all".to_string()
}

async fn create_ban(
    State(state): State<ServerState>,
    admin: AdminUser,
    Json(request): Json<CreateBanRequest>,
) -> Response {
    let reason = match require_reason(&request.reason) {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    match state
        .store
        .create_ban(
            &request.subject_type,
            &request.subject_id,
            &request.scope,
            &reason,
            request.expires_at.as_deref(),
            &admin.0.session.user_id,
        )
        .await
    {
        Ok(ban) => {
            record_audit(
                &state.store,
                &admin,
                "ban.create",
                &format!("{}:{}", ban.subject_type, ban.subject_id),
                Some(&ban.id),
                &format!("banned {} ({})", ban.subject_type, ban.scope),
                "ok",
            )
            .await;
            enforce_ban(&state, &ban).await;
            ok(json!({ "ban": ban }))
        }
        Err(err) => policy_error(err),
    }
}

async fn enforce_ban(state: &ServerState, ban: &crate::policy::BanRecord) {
    match ban.subject_type.as_str() {
        "user" => {
            state
                .relay
                .access
                .cancel_user(&state.store, &ban.subject_id)
                .await;
            let harnesses: Vec<(String,)> = sqlx::query_as(
                "SELECT CONVERT(id USING utf8mb4) FROM harnesses WHERE owner_account_id = ?",
            )
            .bind(&ban.subject_id)
            .fetch_all(state.store.pool())
            .await
            .unwrap_or_default();
            for (harness_id,) in harnesses {
                state.relay.cancel_harness(&harness_id);
                state
                    .relay
                    .access
                    .cancel_harness(&state.store, &harness_id)
                    .await;
            }
            if ban.scope == "all" {
                let _ = sqlx::query(
                    "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE user_id = ? AND revoked_at IS NULL",
                )
                .bind(now_utc())
                .bind(&ban.subject_id)
                .execute(state.store.pool())
                .await;
            }
        }
        "harness" => {
            state.relay.cancel_harness(&ban.subject_id);
            state
                .relay
                .access
                .cancel_harness(&state.store, &ban.subject_id)
                .await;
        }
        "client" => {
            state
                .relay
                .access
                .cancel_client(&state.store, &ban.subject_id)
                .await;
            let owner: Option<(String,)> = sqlx::query_as(
                "SELECT CONVERT(user_id USING utf8mb4) FROM client_installations WHERE id = ?",
            )
            .bind(&ban.subject_id)
            .fetch_optional(state.store.pool())
            .await
            .ok()
            .flatten();
            if let Some((owner_id,)) = owner {
                let _ = state
                    .store
                    .revoke_client_installation(&owner_id, &ban.subject_id)
                    .await;
            }
        }
        _ => {}
    }
}

#[derive(Debug, Deserialize)]
struct LiftBanRequest {
    reason: String,
}

async fn lift_ban(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    body: Option<Json<LiftBanRequest>>,
) -> Response {
    let reason = match body {
        Some(Json(request)) => match require_reason(&request.reason) {
            Ok(reason) => reason,
            Err(response) => return response,
        },
        None => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "reason_required",
                "a reason is required to lift a ban",
            )
        }
    };
    match state
        .store
        .lift_ban(&id, &reason, &admin.0.session.user_id)
        .await
    {
        Ok(ban) => {
            record_audit(
                &state.store,
                &admin,
                "ban.lift",
                &format!("{}:{}", ban.subject_type, ban.subject_id),
                Some(&ban.id),
                &format!("lifted {} ban", ban.subject_type),
                "ok",
            )
            .await;
            ok(json!({ "ban": ban }))
        }
        Err(err) => policy_error(err),
    }
}

// ------------------------------------------------------------ harnesses

#[derive(Debug, Deserialize)]
struct HarnessesQuery {
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

async fn list_harnesses(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<HarnessesQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let search = query.search.unwrap_or_default().trim().to_ascii_lowercase();
    let rows: Vec<(
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i8>,
        Option<i8>,
        Option<i64>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(h.id USING utf8mb4), h.name, CONVERT(h.owner_account_id USING utf8mb4), h.last_seen, CONVERT(u.email USING utf8mb4), CONVERT(r.label USING utf8mb4), CONVERT(r.protocol USING utf8mb4), r.local_enabled, r.owner_revoked, r.policy_epoch, r.updated_at FROM harnesses h LEFT JOIN users u ON u.id = h.owner_account_id LEFT JOIN harness_relay r ON r.harness_id = h.id ORDER BY h.created_at DESC, h.id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    let mut out = Vec::new();
    for (
        id,
        name,
        owner_id,
        last_seen,
        owner_email,
        label,
        protocol,
        local_enabled,
        owner_revoked,
        policy_epoch,
        updated_at,
    ) in rows
    {
        if !search.is_empty()
            && !id.to_ascii_lowercase().contains(&search)
            && !name.to_ascii_lowercase().contains(&search)
            && !owner_email
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains(&search)
        {
            continue;
        }
        let record =
            label
                .filter(|v| !v.is_empty())
                .map(|label| crate::relay::store::RelayRecord {
                    harness_id: id.clone(),
                    label,
                    local_enabled: local_enabled.unwrap_or(0) != 0,
                    owner_revoked: owner_revoked.unwrap_or(0) != 0,
                    policy_epoch: policy_epoch.unwrap_or(0).max(0) as u64,
                    protocol,
                    updated_at: updated_at.unwrap_or_default(),
                    last_status_at: None,
                });
        let view = crate::relay::store::relay_view(
            &state.relay.config,
            &id,
            record.as_ref(),
            &state.relay,
        );
        out.push(json!({
            "id": id,
            "name": name,
            "owner_account_id": owner_id,
            "owner_email": owner_email,
            "last_seen": last_seen,
            "relay": view.to_json(),
            "relay_label": record.as_ref().map(|r| r.label.clone()),
            "relay_policy_epoch": view.policy_epoch,
            "online": state.relay.current_session(&id).is_some(),
        }));
    }
    ok(json!({ "harnesses": out }))
}

#[derive(Debug, Deserialize)]
struct SetOwnerRequest {
    owner_account_id: Option<String>,
    reason: String,
}

async fn set_harness_owner(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<SetOwnerRequest>,
) -> Response {
    let reason = match require_reason(&request.reason) {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let current: Option<(Option<String>, String)> = sqlx::query_as(
        "SELECT CONVERT(owner_account_id USING utf8mb4), CONCAT('h:', name) FROM harnesses WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(state.store.pool())
    .await
    .ok()
    .flatten();
    let Some((current_owner, _label)) = current else {
        return error_response(StatusCode::NOT_FOUND, "not_found", "harness not found");
    };
    if current_owner == request.owner_account_id {
        return ok(json!({ "ok": true, "unchanged": true }));
    }
    if let Some(new_owner) = request.owner_account_id.as_deref() {
        let exists: Option<(String,)> =
            sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM users WHERE id = ?")
                .bind(new_owner)
                .fetch_optional(state.store.pool())
                .await
                .ok()
                .flatten();
        if exists.is_none() {
            return error_response(
                StatusCode::NOT_FOUND,
                "user_not_found",
                "owner account not found",
            );
        }
        let policy = match state.store.effective_policy(new_owner).await {
            Ok(policy) => policy,
            Err(_) => {
                return error_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_error",
                    "policy lookup failed",
                )
            }
        };
        if policy.source == "denied" || !policy.permissions.allow_bind {
            return error_response(
                StatusCode::FORBIDDEN,
                "remote_denied",
                "new owner is not allowed to bind harnesses",
            );
        }
        let bound: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM harnesses WHERE owner_account_id = ?")
                .bind(new_owner)
                .fetch_one(state.store.pool())
                .await
                .unwrap_or((0,));
        if exceeded(bound.0, policy.permissions.max_bound_harnesses) {
            return no_store(
                json!({
                    "code": "bound_limit",
                    "message": "bound harness quota exceeded for the new owner",
                    "quota": {
                        "kind": "max_bound_harnesses",
                        "used": bound.0,
                        "limit": policy.permissions.max_bound_harnesses,
                    }
                }),
                StatusCode::CONFLICT,
            );
        }
    }
    let mut tx = match state.store.pool().begin().await {
        Ok(tx) => tx,
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "begin owner update failed",
            )
        }
    };
    let update = sqlx::query("UPDATE harnesses SET owner_account_id = ? WHERE id = ?")
        .bind(request.owner_account_id.as_deref())
        .bind(&id)
        .execute(&mut *tx)
        .await;
    if update.is_err() {
        let _ = tx.rollback().await;
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "update harness owner failed",
        );
    }
    if let Some(new_owner) = request.owner_account_id.as_deref() {
        let bind_result = sqlx::query(
            "INSERT IGNORE INTO account_harness_bindings (account_id, harness_id, added_at) VALUES (?, ?, ?)",
        )
        .bind(new_owner)
        .bind(&id)
        .bind(crate::store::now_utc())
        .execute(&mut *tx)
        .await;
        if bind_result.is_err() {
            let _ = tx.rollback().await;
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "record harness account binding failed",
            );
        }
    }
    if tx.commit().await.is_err() {
        return error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "commit owner update failed",
        );
    }
    let _ = crate::relay::store::bump_relay_epoch(&state.store, &id, true).await;
    state.relay.cancel_harness(&id);
    state.relay.access.cancel_harness(&state.store, &id).await;
    record_audit(
        &state.store,
        &admin,
        "harness.owner",
        "harness",
        Some(&id),
        &format!("changed harness owner ({reason})"),
        "ok",
    )
    .await;
    ok(json!({ "ok": true }))
}

#[derive(Debug, Deserialize)]
struct AdminRelayPolicyRequest {
    action: String,
    reason: String,
    #[serde(default)]
    expected_epoch: Option<u64>,
}

async fn admin_harness_relay_policy(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Json(request): Json<AdminRelayPolicyRequest>,
) -> Response {
    let reason = match require_reason(&request.reason) {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let revoke = match request.action.as_str() {
        "revoke" => true,
        "approve" => false,
        _ => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_action",
                "action must be revoke or approve",
            )
        }
    };
    let record = match crate::relay::store::relay_record(&state.store, &id).await {
        Ok(Some(record)) => record,
        Ok(None) => {
            return error_response(
                StatusCode::NOT_FOUND,
                "not_found",
                "harness relay record not found",
            )
        }
        Err(_) => {
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_error",
                "relay lookup failed",
            )
        }
    };
    let owner: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT CONVERT(owner_account_id USING utf8mb4) FROM harnesses WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(state.store.pool())
    .await
    .ok()
    .flatten();
    let Some(Some(owner_id)) = owner.map(|row| row.0) else {
        return error_response(
            StatusCode::FORBIDDEN,
            "remote_denied",
            "harness has no bound owner account",
        );
    };
    let expected_epoch = request.expected_epoch.unwrap_or(record.policy_epoch);
    match crate::relay::store::set_owner_revoked(
        &state.store,
        &id,
        &owner_id,
        revoke,
        expected_epoch,
    )
    .await
    {
        Ok(_) => {
            state.relay.cancel_harness(&id);
            state.relay.access.cancel_harness(&state.store, &id).await;
            record_audit(
                &state.store,
                &admin,
                "relay.policy",
                "harness",
                Some(&id),
                &format!(
                    "admin {} relay ({reason})",
                    if revoke { "revoked" } else { "re-approved" }
                ),
                "ok",
            )
            .await;
            let record = crate::relay::store::relay_record(&state.store, &id)
                .await
                .ok()
                .flatten();
            let view = crate::relay::store::relay_view(
                &state.relay.config,
                &id,
                record.as_ref(),
                &state.relay,
            );
            ok(json!({ "relay": view.to_json() }))
        }
        Err(crate::relay::store::OwnerPolicyError::NotFound) => error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "harness relay record not found",
        ),
        Err(crate::relay::store::OwnerPolicyError::NotOwner) => {
            error_response(StatusCode::FORBIDDEN, "forbidden", "owner mismatch")
        }
        Err(crate::relay::store::OwnerPolicyError::Conflict(current)) => no_store(
            json!({
                "code": "policy_conflict",
                "message": "relay policy epoch changed; refresh and retry",
                "policy_epoch": current,
            }),
            StatusCode::CONFLICT,
        ),
        Err(crate::relay::store::OwnerPolicyError::InvalidInput(message)) => {
            error_response(StatusCode::BAD_REQUEST, "invalid_input", &message)
        }
        Err(crate::relay::store::OwnerPolicyError::Store(_)) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "relay policy update failed",
        ),
    }
}

// -------------------------------------------------------------- clients

#[derive(Debug, Deserialize)]
struct ClientsQuery {
    #[serde(default)]
    user_id: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

async fn list_clients(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<ClientsQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<(
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
    )> = sqlx::query_as(
        "SELECT CONVERT(ci.id USING utf8mb4), CONVERT(ci.user_id USING utf8mb4), CONVERT(u.email USING utf8mb4), ci.label, ci.client_kind, ci.created_at, ci.revoked_at, ci.last_seen_at FROM client_installations ci JOIN users u ON u.id = ci.user_id WHERE (? IS NULL OR ci.user_id = ?) ORDER BY ci.last_seen_at DESC, ci.id DESC LIMIT ?",
    )
    .bind(query.user_id.as_deref())
    .bind(query.user_id.as_deref())
    .bind(limit)
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    let mut clients = Vec::new();
    for (id, user_id, email, label, kind, created_at, revoked_at, last_seen_at) in rows {
        let active_sessions: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM sessions WHERE client_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ?",
        )
        .bind(&id)
        .bind(now_utc())
        .fetch_one(state.store.pool())
        .await
        .unwrap_or((0,));
        let banned = state
            .store
            .active_ban("client", &id, "remote")
            .await
            .ok()
            .flatten()
            .is_some();
        clients.push(json!({
            "id": id,
            "user_id": user_id,
            "email": email,
            "label": label,
            "client_kind": kind,
            "created_at": created_at,
            "revoked_at": revoked_at,
            "last_seen_at": last_seen_at,
            "active_sessions": active_sessions.0,
            "banned": banned,
        }));
    }
    ok(json!({ "clients": clients }))
}

#[derive(Debug, Deserialize)]
struct ReasonQuery {
    #[serde(default)]
    reason: Option<String>,
}

async fn revoke_client(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    Query(query): Query<ReasonQuery>,
) -> Response {
    let reason = match require_reason(query.reason.as_deref().unwrap_or("")) {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    let owner: Option<(String,)> = sqlx::query_as(
        "SELECT CONVERT(user_id USING utf8mb4) FROM client_installations WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(state.store.pool())
    .await
    .ok()
    .flatten();
    let Some((owner_id,)) = owner else {
        return error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "client installation not found",
        );
    };
    match state.store.revoke_client_installation(&owner_id, &id).await {
        Ok(_) => {
            state.relay.access.cancel_client(&state.store, &id).await;
            record_audit(
                &state.store,
                &admin,
                "client.revoke",
                "client",
                Some(&id),
                &format!("revoked client installation ({reason})"),
                "ok",
            )
            .await;
            ok(json!({ "ok": true }))
        }
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "revoke client failed",
        ),
    }
}

// ------------------------------------------------------ relay sessions

#[derive(Debug, Deserialize)]
struct RelaySessionsQuery {
    #[serde(default)]
    limit: Option<i64>,
}

async fn list_relay_sessions(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<RelaySessionsQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let recent: Vec<(
        String,
        String,
        Option<String>,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), CONVERT(user_id USING utf8mb4), CONVERT(client_id USING utf8mb4), CONVERT(harness_id USING utf8mb4), CONVERT(key_id USING utf8mb4), origin, status, created_at, ended_at FROM relay_access_sessions ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    let recent: Vec<Value> = recent
        .into_iter()
        .map(
            |(id, user_id, client_id, harness_id, key_id, origin, status, created_at, ended_at)| {
                json!({
                    "id": id,
                    "user_id": user_id,
                    "client_id": client_id,
                    "harness_id": harness_id,
                    "key_id": key_id,
                    "origin": origin,
                    "status": status,
                    "created_at": created_at,
                    "ended_at": ended_at,
                })
            },
        )
        .collect();
    ok(json!({
        "active": state.relay.access.snapshot_active(),
        "recent": recent,
    }))
}

#[derive(Debug, Deserialize)]
struct AdminReasonBody {
    #[serde(default)]
    reason: Option<String>,
}

async fn force_end_session(
    State(state): State<ServerState>,
    admin: AdminUser,
    Path(id): Path<String>,
    body: Option<Json<AdminReasonBody>>,
) -> Response {
    let reason = body
        .and_then(|Json(value)| value.reason)
        .unwrap_or_else(|| "admin_forced".to_string());
    state
        .relay
        .access
        .terminate(
            &state.store,
            &id,
            "ended",
            &reason.chars().take(64).collect::<String>(),
        )
        .await;
    record_audit(
        &state.store,
        &admin,
        "relay_session.end",
        "relay_session",
        Some(&id),
        "force ended relay access session",
        "ok",
    )
    .await;
    ok(json!({ "ok": true }))
}

// -------------------------------------------------------------- usage

#[derive(Debug, Deserialize)]
struct UsageQuery {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    group_by: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

async fn admin_usage(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<UsageQuery>,
) -> Response {
    let group_by = query.group_by.unwrap_or_else(|| "day".to_string());
    if !matches!(group_by.as_str(), "day" | "visitor" | "harness" | "client") {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "group_by must be day, visitor, harness or client",
        );
    }
    match state
        .store
        .admin_usage_summary(
            query.from.as_deref(),
            query.to.as_deref(),
            &group_by,
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(mut value) => {
            if let Some(object) = value.as_object_mut() {
                object.insert("meter".into(), state.relay.usage.health_snapshot().await);
                object.insert("metrics".into(), state.relay.snapshot_metrics());
            }
            ok(value)
        }
        Err(_) => error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_error",
            "usage query failed",
        ),
    }
}

// -------------------------------------------------------------- audit

#[derive(Debug, Deserialize)]
struct AuditQuery {
    #[serde(default)]
    actor: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    target_type: Option<String>,
    #[serde(default)]
    limit: Option<i64>,
}

async fn list_audit(
    State(state): State<ServerState>,
    _admin: AdminUser,
    Query(query): Query<AuditQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<(
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        String,
        String,
        String,
    )> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), CONVERT(actor_user_id USING utf8mb4), action, target_type, CONVERT(target_id USING utf8mb4), summary, outcome, correlation_id, created_at FROM admin_audit_logs WHERE (? IS NULL OR actor_user_id = ?) AND (? IS NULL OR action = ?) AND (? IS NULL OR target_type = ?) ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(query.actor.as_deref())
    .bind(query.actor.as_deref())
    .bind(query.action.as_deref())
    .bind(query.action.as_deref())
    .bind(query.target_type.as_deref())
    .bind(query.target_type.as_deref())
    .bind(limit)
    .fetch_all(state.store.pool())
    .await
    .unwrap_or_default();
    let logs: Vec<Value> = rows
        .into_iter()
        .map(
            |(
                id,
                actor_user_id,
                action,
                target_type,
                target_id,
                summary,
                outcome,
                correlation_id,
                created_at,
            )| {
                json!({
                    "id": id,
                    "actor_user_id": actor_user_id,
                    "action": action,
                    "target_type": target_type,
                    "target_id": target_id,
                    "summary": summary,
                    "outcome": outcome,
                    "correlation_id": correlation_id,
                    "created_at": created_at,
                })
            },
        )
        .collect();
    ok(json!({ "logs": logs }))
}
