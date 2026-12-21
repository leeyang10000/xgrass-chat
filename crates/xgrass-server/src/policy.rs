//! Account/device policy, blacklists, permission templates and quota
//! primitives. These tables are the persistent source of authorization truth;
//! the in-memory relay registry owns live connection state.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::{now_utc, token_digest, ServerStore};

pub const DEFAULT_TEMPLATE_ID: &str = "tpl_default";
/// Named example template used by tests and operators who want explicit
/// 2/1/3/1 quotas. Never applied as the production default.
pub const STARTER_TEMPLATE_ID: &str = "tpl_starter";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionValues {
    pub allow_login: bool,
    pub allow_bind: bool,
    pub allow_host_relay: bool,
    pub allow_remote_access: bool,
    pub allow_shared_access: bool,
    /// `None` means unlimited; `Some(0)` means forbidden.
    pub max_bound_harnesses: Option<i64>,
    pub max_online_harnesses: Option<i64>,
    pub max_login_clients: Option<i64>,
    pub max_remote_sessions: Option<i64>,
}

impl Default for PermissionValues {
    fn default() -> Self {
        Self {
            allow_login: true,
            allow_bind: true,
            allow_host_relay: true,
            allow_remote_access: true,
            allow_shared_access: true,
            max_bound_harnesses: None,
            max_online_harnesses: None,
            max_login_clients: None,
            max_remote_sessions: None,
        }
    }
}

impl PermissionValues {
    pub fn deny_all() -> Self {
        Self {
            allow_login: false,
            allow_bind: false,
            allow_host_relay: false,
            allow_remote_access: false,
            allow_shared_access: false,
            max_bound_harnesses: Some(0),
            max_online_harnesses: Some(0),
            max_login_clients: Some(0),
            max_remote_sessions: Some(0),
        }
    }

    pub fn validation_error(&self) -> Option<&'static str> {
        for limit in [
            self.max_bound_harnesses,
            self.max_online_harnesses,
            self.max_login_clients,
            self.max_remote_sessions,
        ] {
            if limit.is_some_and(|value| value < 0) {
                return Some("limits must be non-negative or null for unlimited");
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PermissionOverrides {
    #[serde(default)]
    pub allow_login: Option<bool>,
    #[serde(default)]
    pub allow_bind: Option<bool>,
    #[serde(default)]
    pub allow_host_relay: Option<bool>,
    #[serde(default)]
    pub allow_remote_access: Option<bool>,
    #[serde(default)]
    pub allow_shared_access: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_bound_harnesses: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_online_harnesses: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_login_clients: Option<Option<i64>>,
    #[serde(default, deserialize_with = "double_option")]
    pub max_remote_sessions: Option<Option<i64>>,
}

/// Distinguish missing field from explicit JSON `null` (unlimited override).
fn double_option<'de, D>(deserializer: D) -> Result<Option<Option<i64>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Option::<i64>::deserialize(deserializer)?))
}

impl Default for PermissionOverrides {
    fn default() -> Self {
        Self {
            allow_login: None,
            allow_bind: None,
            allow_host_relay: None,
            allow_remote_access: None,
            allow_shared_access: None,
            max_bound_harnesses: None,
            max_online_harnesses: None,
            max_login_clients: None,
            max_remote_sessions: None,
        }
    }
}

impl PermissionOverrides {
    pub fn apply(&self, base: &PermissionValues) -> PermissionValues {
        PermissionValues {
            allow_login: self.allow_login.unwrap_or(base.allow_login),
            allow_bind: self.allow_bind.unwrap_or(base.allow_bind),
            allow_host_relay: self.allow_host_relay.unwrap_or(base.allow_host_relay),
            allow_remote_access: self.allow_remote_access.unwrap_or(base.allow_remote_access),
            allow_shared_access: self.allow_shared_access.unwrap_or(base.allow_shared_access),
            max_bound_harnesses: self.max_bound_harnesses.unwrap_or(base.max_bound_harnesses),
            max_online_harnesses: self
                .max_online_harnesses
                .unwrap_or(base.max_online_harnesses),
            max_login_clients: self.max_login_clients.unwrap_or(base.max_login_clients),
            max_remote_sessions: self.max_remote_sessions.unwrap_or(base.max_remote_sessions),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyTemplate {
    pub id: String,
    pub name: String,
    pub permissions: PermissionValues,
    pub is_builtin: bool,
    pub is_default: bool,
    pub version: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub account_id: String,
    /// `template`, `override`, or `denied` (no valid template matched).
    pub source: String,
    pub template_id: Option<String>,
    pub template_name: Option<String>,
    pub version: i64,
    pub permissions: PermissionValues,
    pub overrides: PermissionOverrides,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageCounts {
    pub bound_harnesses: i64,
    pub online_harnesses: i64,
    pub login_clients: i64,
    pub remote_sessions: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BanRecord {
    pub id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub scope: String,
    pub reason: String,
    pub created_by: Option<String>,
    pub created_at: String,
    pub starts_at: String,
    pub expires_at: Option<String>,
    pub lifted_by: Option<String>,
    pub lifted_at: Option<String>,
    pub lift_reason: Option<String>,
}

impl BanRecord {
    pub fn is_active(&self, now: &str) -> bool {
        self.lifted_at.is_none()
            && self.starts_at.as_str() <= now
            && self.expires_at.as_deref().is_none_or(|at| at > now)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    NotFound(String),
    Conflict(String),
    InvalidInput(String),
    Store(String),
}

fn validate_limit(name: &str, value: Option<i64>) -> Result<(), PolicyError> {
    if value.is_some_and(|limit| limit < 0) {
        Err(PolicyError::InvalidInput(format!(
            "{name} must be non-negative or null for unlimited"
        )))
    } else {
        Ok(())
    }
}

fn permissions_from_row(
    allow_login: bool,
    allow_bind: bool,
    allow_host_relay: bool,
    allow_remote_access: bool,
    allow_shared_access: bool,
    max_bound_harnesses: Option<i64>,
    max_online_harnesses: Option<i64>,
    max_login_clients: Option<i64>,
    max_remote_sessions: Option<i64>,
) -> PermissionValues {
    PermissionValues {
        allow_login,
        allow_bind,
        allow_host_relay,
        allow_remote_access,
        allow_shared_access,
        max_bound_harnesses,
        max_online_harnesses,
        max_login_clients,
        max_remote_sessions,
    }
}

#[derive(Clone)]
struct TemplateRow {
    id: String,
    name: String,
    allow_login: i8,
    allow_bind: i8,
    allow_host_relay: i8,
    allow_remote_access: i8,
    allow_shared_access: i8,
    max_bound_harnesses: Option<i64>,
    max_online_harnesses: Option<i64>,
    max_login_clients: Option<i64>,
    max_remote_sessions: Option<i64>,
    is_builtin: i8,
    is_default: i8,
    version: i64,
    created_at: String,
    updated_at: String,
}

impl<'r> sqlx::FromRow<'r, sqlx::mysql::MySqlRow> for TemplateRow {
    fn from_row(row: &'r sqlx::mysql::MySqlRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row as _;
        Ok(Self {
            id: row.try_get("id")?,
            name: row.try_get("name")?,
            allow_login: row.try_get("allow_login")?,
            allow_bind: row.try_get("allow_bind")?,
            allow_host_relay: row.try_get("allow_host_relay")?,
            allow_remote_access: row.try_get("allow_remote_access")?,
            allow_shared_access: row.try_get("allow_shared_access")?,
            max_bound_harnesses: row.try_get("max_bound_harnesses")?,
            max_online_harnesses: row.try_get("max_online_harnesses")?,
            max_login_clients: row.try_get("max_login_clients")?,
            max_remote_sessions: row.try_get("max_remote_sessions")?,
            is_builtin: row.try_get("is_builtin")?,
            is_default: row.try_get("is_default")?,
            version: row.try_get("version")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }
}

impl From<TemplateRow> for PolicyTemplate {
    fn from(row: TemplateRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            permissions: permissions_from_row(
                row.allow_login != 0,
                row.allow_bind != 0,
                row.allow_host_relay != 0,
                row.allow_remote_access != 0,
                row.allow_shared_access != 0,
                row.max_bound_harnesses,
                row.max_online_harnesses,
                row.max_login_clients,
                row.max_remote_sessions,
            ),
            is_builtin: row.is_builtin != 0,
            is_default: row.is_default != 0,
            version: row.version,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

const TEMPLATE_COLUMNS: &str = "CONVERT(id USING utf8mb4) AS id, name, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, is_builtin, is_default, version, created_at, updated_at";

pub async fn effective_policy_on(
    conn: &mut sqlx::MySqlConnection,
    account_id: &str,
) -> Result<EffectivePolicy, String> {
    let row: Option<AccountPolicyRow> = sqlx::query_as(
        "SELECT CONVERT(ap.template_id USING utf8mb4) AS template_id, ap.allow_login, ap.allow_bind, ap.allow_host_relay, ap.allow_remote_access, ap.allow_shared_access, ap.max_bound_harnesses, ap.max_online_harnesses, ap.max_login_clients, ap.max_remote_sessions, ap.version FROM account_policies ap WHERE ap.account_id = ?",
    )
    .bind(account_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|_| "load account policy failed".to_string())?;
    let overrides = row
        .as_ref()
        .map(|row| PermissionOverrides {
            allow_login: row.allow_login.map(|v| v != 0),
            allow_bind: row.allow_bind.map(|v| v != 0),
            allow_host_relay: row.allow_host_relay.map(|v| v != 0),
            allow_remote_access: row.allow_remote_access.map(|v| v != 0),
            allow_shared_access: row.allow_shared_access.map(|v| v != 0),
            max_bound_harnesses: row.max_bound_harnesses.map(Some),
            max_online_harnesses: row.max_online_harnesses.map(Some),
            max_login_clients: row.max_login_clients.map(Some),
            max_remote_sessions: row.max_remote_sessions.map(Some),
        })
        .unwrap_or_default();
    let template_id = row.as_ref().and_then(|row| row.template_id.clone());
    let template: Option<TemplateRow> = match template_id.as_deref() {
        Some(requested) => sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates WHERE id = ?"
        ))
        .bind(requested)
        .fetch_optional(&mut *conn)
        .await
        .map_err(|_| "load policy template failed".to_string())?,
        None => sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates WHERE is_default = 1 LIMIT 1"
        ))
        .fetch_optional(&mut *conn)
        .await
        .map_err(|_| "load default policy template failed".to_string())?,
    };
    if let Some(template) = template {
        let template = PolicyTemplate::from(template);
        let permissions = overrides.apply(&template.permissions);
        Ok(EffectivePolicy {
            account_id: account_id.to_string(),
            source: "resolved".into(),
            template_id: Some(template.id),
            template_name: Some(template.name),
            version: row
                .as_ref()
                .map(|r| r.version + template.version)
                .unwrap_or(template.version),
            permissions,
            overrides,
        })
    } else {
        Ok(EffectivePolicy {
            account_id: account_id.to_string(),
            source: "denied".into(),
            template_id,
            template_name: None,
            version: row.as_ref().map(|r| r.version).unwrap_or(0),
            permissions: PermissionValues::deny_all(),
            overrides,
        })
    }
}

pub async fn active_ban_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
    subject_type: &str,
    subject_id: &str,
    scope: &str,
    now: &str,
) -> Result<Option<BanRecord>, sqlx::Error> {
    let rows: Vec<(
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT CONVERT(id USING utf8mb4), subject_type, CONVERT(subject_id USING utf8mb4), scope, reason, CONVERT(created_by USING utf8mb4), created_at, starts_at, expires_at, CONVERT(lifted_by USING utf8mb4), lifted_at, lift_reason FROM access_bans WHERE subject_type = ? AND subject_id = ? AND lifted_at IS NULL AND starts_at <= ? AND (expires_at IS NULL OR expires_at > ?) AND (scope = 'all' OR scope = ?) ORDER BY created_at DESC, id DESC",
    )
    .bind(subject_type)
    .bind(subject_id)
    .bind(now)
    .bind(now)
    .bind(scope)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().next().map(
        |(
            id,
            subject_type,
            subject_id,
            scope,
            reason,
            created_by,
            created_at,
            starts_at,
            expires_at,
            lifted_by,
            lifted_at,
            lift_reason,
        )| BanRecord {
            id,
            subject_type,
            subject_id,
            scope,
            reason,
            created_by,
            created_at,
            starts_at,
            expires_at,
            lifted_by,
            lifted_at,
            lift_reason,
        },
    ))
}

#[derive(Clone)]
struct AccountPolicyRow {
    template_id: Option<String>,
    allow_login: Option<i8>,
    allow_bind: Option<i8>,
    allow_host_relay: Option<i8>,
    allow_remote_access: Option<i8>,
    allow_shared_access: Option<i8>,
    max_bound_harnesses: Option<i64>,
    max_online_harnesses: Option<i64>,
    max_login_clients: Option<i64>,
    max_remote_sessions: Option<i64>,
    version: i64,
}

impl<'r> sqlx::FromRow<'r, sqlx::mysql::MySqlRow> for AccountPolicyRow {
    fn from_row(row: &'r sqlx::mysql::MySqlRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row as _;
        Ok(Self {
            template_id: row.try_get("template_id")?,
            allow_login: row.try_get("allow_login")?,
            allow_bind: row.try_get("allow_bind")?,
            allow_host_relay: row.try_get("allow_host_relay")?,
            allow_remote_access: row.try_get("allow_remote_access")?,
            allow_shared_access: row.try_get("allow_shared_access")?,
            max_bound_harnesses: row.try_get("max_bound_harnesses")?,
            max_online_harnesses: row.try_get("max_online_harnesses")?,
            max_login_clients: row.try_get("max_login_clients")?,
            max_remote_sessions: row.try_get("max_remote_sessions")?,
            version: row.try_get("version")?,
        })
    }
}

impl ServerStore {
    pub async fn policy_templates(&self) -> Result<Vec<PolicyTemplate>, String> {
        let rows: Vec<TemplateRow> = sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates ORDER BY is_default DESC, created_at ASC, id ASC"
        ))
        .fetch_all(self.pool())
        .await
        .map_err(|_| "list policy templates failed".to_string())?;
        Ok(rows.into_iter().map(PolicyTemplate::from).collect())
    }

    pub async fn policy_template(&self, id: &str) -> Result<Option<PolicyTemplate>, String> {
        let row: Option<TemplateRow> = sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates WHERE id = ?"
        ))
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(|_| "load policy template failed".to_string())?;
        Ok(row.map(PolicyTemplate::from))
    }

    pub async fn create_policy_template(
        &self,
        name: &str,
        permissions: &PermissionValues,
        actor: Option<&str>,
    ) -> Result<PolicyTemplate, PolicyError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(PolicyError::InvalidInput(
                "template name must be 1-80 characters".into(),
            ));
        }
        if let Some(message) = permissions.validation_error() {
            return Err(PolicyError::InvalidInput(message.to_string()));
        }
        let id = crate::store::random_id("tpl_");
        let now = now_utc();
        sqlx::query(
            "INSERT INTO policy_templates (id, name, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, is_builtin, is_default, version, created_at, updated_at, updated_by) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, 0, 1, ?, ?, ?)",
        )
        .bind(&id)
        .bind(name)
        .bind(permissions.allow_login)
        .bind(permissions.allow_bind)
        .bind(permissions.allow_host_relay)
        .bind(permissions.allow_remote_access)
        .bind(permissions.allow_shared_access)
        .bind(permissions.max_bound_harnesses)
        .bind(permissions.max_online_harnesses)
        .bind(permissions.max_login_clients)
        .bind(permissions.max_remote_sessions)
        .bind(&now)
        .bind(&now)
        .bind(actor)
        .execute(self.pool())
        .await
        .map_err(|error| {
            if crate::store::mysql_error_code_pub(&error) == Some(1062) {
                PolicyError::Conflict("a template with this name already exists".into())
            } else {
                PolicyError::Store("create policy template failed".into())
            }
        })?;
        self.policy_template(&id)
            .await
            .map_err(PolicyError::Store)?
            .ok_or_else(|| PolicyError::Store("created template missing".into()))
    }

    pub async fn update_policy_template(
        &self,
        id: &str,
        expected_version: i64,
        name: Option<&str>,
        permissions: Option<&PermissionValues>,
        actor: Option<&str>,
    ) -> Result<PolicyTemplate, PolicyError> {
        if let Some(permissions) = permissions {
            if let Some(message) = permissions.validation_error() {
                return Err(PolicyError::InvalidInput(message.to_string()));
            }
        }
        if let Some(name) = name {
            if name.trim().is_empty() || name.trim().chars().count() > 80 {
                return Err(PolicyError::InvalidInput(
                    "template name must be 1-80 characters".into(),
                ));
            }
        }
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|_| PolicyError::Store("begin template update failed".into()))?;
        let current: Option<TemplateRow> = sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates WHERE id = ? FOR UPDATE"
        ))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| PolicyError::Store("load template failed".into()))?;
        let Some(current) = current else {
            let _ = tx.rollback().await;
            return Err(PolicyError::NotFound("policy template not found".into()));
        };
        if current.version != expected_version {
            let _ = tx.rollback().await;
            return Err(PolicyError::Conflict(
                "policy_conflict: template version changed".into(),
            ));
        }
        if current.is_builtin != 0 && permissions.is_some_and(|p| p.allow_login == false) {
            // Allow tightening builtins except the default template must keep
            // a usable base? Explicit admin confirmation is allowed, but the
            // default template is the compatibility base.
            if current.is_default != 0 {
                let _ = tx.rollback().await;
                return Err(PolicyError::InvalidInput(
                    "the default template must keep allow_login enabled; assign an account template instead"
                        .into(),
                ));
            }
        }
        let current_perms = PolicyTemplate::from(current.clone()).permissions;
        let next = permissions.unwrap_or(&current_perms);
        let name = name.map(str::trim).unwrap_or(current.name.as_str());
        let now = now_utc();
        let result = sqlx::query(
            "UPDATE policy_templates SET name = ?, allow_login = ?, allow_bind = ?, allow_host_relay = ?, allow_remote_access = ?, allow_shared_access = ?, max_bound_harnesses = ?, max_online_harnesses = ?, max_login_clients = ?, max_remote_sessions = ?, version = version + 1, updated_at = ?, updated_by = ? WHERE id = ? AND version = ?",
        )
        .bind(name)
        .bind(next.allow_login)
        .bind(next.allow_bind)
        .bind(next.allow_host_relay)
        .bind(next.allow_remote_access)
        .bind(next.allow_shared_access)
        .bind(next.max_bound_harnesses)
        .bind(next.max_online_harnesses)
        .bind(next.max_login_clients)
        .bind(next.max_remote_sessions)
        .bind(&now)
        .bind(actor)
        .bind(id)
        .bind(expected_version)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            if crate::store::mysql_error_code_pub(&error) == Some(1062) {
                PolicyError::Conflict("a template with this name already exists".into())
            } else {
                PolicyError::Store("update policy template failed".into())
            }
        })?;
        if result.rows_affected() == 0 {
            let _ = tx.rollback().await;
            return Err(PolicyError::Conflict(
                "policy_conflict: template version changed".into(),
            ));
        }
        tx.commit()
            .await
            .map_err(|_| PolicyError::Store("commit template update failed".into()))?;
        self.policy_template(id)
            .await
            .map_err(PolicyError::Store)?
            .ok_or_else(|| PolicyError::Store("updated template missing".into()))
    }

    pub async fn effective_policy(&self, account_id: &str) -> Result<EffectivePolicy, String> {
        let mut conn = self
            .pool()
            .acquire()
            .await
            .map_err(|_| "acquire policy connection failed".to_string())?;
        effective_policy_on(&mut conn, account_id).await
    }

    pub async fn default_policy_template(&self) -> Result<Option<PolicyTemplate>, String> {
        let row: Option<TemplateRow> = sqlx::query_as(&format!(
            "SELECT {TEMPLATE_COLUMNS} FROM policy_templates WHERE is_default = 1 LIMIT 1"
        ))
        .fetch_optional(self.pool())
        .await
        .map_err(|_| "load default policy template failed".to_string())?;
        Ok(row.map(PolicyTemplate::from))
    }

    /// Assign a template and/or per-account overrides. `template_id = Some`
    /// assigns, `overrides = Some` replaces overrides as supplied.
    pub async fn set_account_policy(
        &self,
        account_id: &str,
        template_id: Option<&str>,
        overrides: Option<&PermissionOverrides>,
        expected_version: Option<i64>,
        actor: Option<&str>,
    ) -> Result<EffectivePolicy, PolicyError> {
        let user_exists: Option<(String,)> =
            sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM users WHERE id = ?")
                .bind(account_id)
                .fetch_optional(self.pool())
                .await
                .map_err(|_| PolicyError::Store("lookup account failed".into()))?;
        if user_exists.is_none() {
            return Err(PolicyError::NotFound("account not found".into()));
        }
        if let Some(template_id) = template_id {
            if self
                .policy_template(template_id)
                .await
                .map_err(PolicyError::Store)?
                .is_none()
            {
                return Err(PolicyError::NotFound("policy template not found".into()));
            }
        }
        if let Some(overrides) = overrides {
            if let Some(message) = overrides
                .apply(&PermissionValues::default())
                .validation_error()
            {
                return Err(PolicyError::InvalidInput(message.to_string()));
            }
        }
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|_| PolicyError::Store("begin account policy failed".into()))?;
        // Serialize quota/policy writes per account.
        let _lock: Option<(String,)> =
            sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM users WHERE id = ? FOR UPDATE")
                .bind(account_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| PolicyError::Store("lock account failed".into()))?;
        let current: Option<AccountPolicyRow> = sqlx::query_as(
            "SELECT CONVERT(template_id USING utf8mb4) AS template_id, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, version FROM account_policies WHERE account_id = ? FOR UPDATE",
        )
        .bind(account_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| PolicyError::Store("load account policy failed".into()))?;
        if let Some(expected) = expected_version {
            let current_version = current.as_ref().map(|row| row.version).unwrap_or(0);
            if current_version != expected {
                let _ = tx.rollback().await;
                return Err(PolicyError::Conflict(
                    "policy_conflict: account policy version changed".into(),
                ));
            }
        }
        let next_template = template_id
            .map(str::to_string)
            .or_else(|| current.as_ref().and_then(|row| row.template_id.clone()));
        let next_overrides = overrides.cloned().unwrap_or_else(|| {
            current
                .as_ref()
                .map(|row| PermissionOverrides {
                    allow_login: row.allow_login.map(|v| v != 0),
                    allow_bind: row.allow_bind.map(|v| v != 0),
                    allow_host_relay: row.allow_host_relay.map(|v| v != 0),
                    allow_remote_access: row.allow_remote_access.map(|v| v != 0),
                    allow_shared_access: row.allow_shared_access.map(|v| v != 0),
                    max_bound_harnesses: row.max_bound_harnesses.map(Some),
                    max_online_harnesses: row.max_online_harnesses.map(Some),
                    max_login_clients: row.max_login_clients.map(Some),
                    max_remote_sessions: row.max_remote_sessions.map(Some),
                })
                .unwrap_or_default()
        });
        let now = now_utc();
        sqlx::query(
            "INSERT INTO account_policies (account_id, template_id, allow_login, allow_bind, allow_host_relay, allow_remote_access, allow_shared_access, max_bound_harnesses, max_online_harnesses, max_login_clients, max_remote_sessions, version, created_at, updated_at, updated_by) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?) ON DUPLICATE KEY UPDATE template_id = VALUES(template_id), allow_login = VALUES(allow_login), allow_bind = VALUES(allow_bind), allow_host_relay = VALUES(allow_host_relay), allow_remote_access = VALUES(allow_remote_access), allow_shared_access = VALUES(allow_shared_access), max_bound_harnesses = VALUES(max_bound_harnesses), max_online_harnesses = VALUES(max_online_harnesses), max_login_clients = VALUES(max_login_clients), max_remote_sessions = VALUES(max_remote_sessions), version = version + 1, updated_at = VALUES(updated_at), updated_by = VALUES(updated_by)",
        )
        .bind(account_id)
        .bind(next_template.as_deref())
        .bind(next_overrides.allow_login)
        .bind(next_overrides.allow_bind)
        .bind(next_overrides.allow_host_relay)
        .bind(next_overrides.allow_remote_access)
        .bind(next_overrides.allow_shared_access)
        .bind(next_overrides.max_bound_harnesses.flatten())
        .bind(next_overrides.max_online_harnesses.flatten())
        .bind(next_overrides.max_login_clients.flatten())
        .bind(next_overrides.max_remote_sessions.flatten())
        .bind(&now)
        .bind(&now)
        .bind(actor)
        .execute(&mut *tx)
        .await
        .map_err(|_| PolicyError::Store("write account policy failed".into()))?;
        tx.commit()
            .await
            .map_err(|_| PolicyError::Store("commit account policy failed".into()))?;
        self.effective_policy(account_id)
            .await
            .map_err(PolicyError::Store)
    }

    pub async fn quota_usage(
        &self,
        account_id: &str,
        online_harnesses: i64,
    ) -> Result<UsageCounts, String> {
        let now = now_utc();
        let bound: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM harnesses WHERE owner_account_id = ?")
                .bind(account_id)
                .fetch_one(self.pool())
                .await
                .map_err(|_| "count bound harnesses failed".to_string())?;
        let clients: (i64,) = sqlx::query_as(
            "SELECT COUNT(DISTINCT COALESCE(client_id, CONCAT('legacy:', id))) FROM sessions WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ?",
        )
        .bind(account_id)
        .bind(&now)
        .fetch_one(self.pool())
        .await
        .map_err(|_| "count login clients failed".to_string())?;
        let remote: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM relay_access_sessions WHERE user_id = ? AND status = 'active' AND expires_at > ?",
        )
        .bind(account_id)
        .bind(&now)
        .fetch_one(self.pool())
        .await
        .map_err(|_| "count remote sessions failed".to_string())?;
        Ok(UsageCounts {
            bound_harnesses: bound.0,
            online_harnesses,
            login_clients: clients.0,
            remote_sessions: remote.0,
        })
    }

    pub async fn login_client_count_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        account_id: &str,
        now: &str,
    ) -> Result<i64, sqlx::Error> {
        let row: (i64,) = sqlx::query_as(
            "SELECT COUNT(DISTINCT COALESCE(client_id, CONCAT('legacy:', id))) FROM sessions WHERE user_id = ? AND kind = 'session' AND revoked_at IS NULL AND expires_at > ?",
        )
        .bind(account_id)
        .bind(now)
        .fetch_one(&mut **tx)
        .await?;
        Ok(row.0)
    }

    pub async fn bound_harness_count_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        account_id: &str,
    ) -> Result<i64, sqlx::Error> {
        let row: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM harnesses WHERE owner_account_id = ?")
                .bind(account_id)
                .fetch_one(&mut **tx)
                .await?;
        Ok(row.0)
    }

    // ------------------------------------------------------------- bans

    pub async fn active_ban(
        &self,
        subject_type: &str,
        subject_id: &str,
        scope: &str,
    ) -> Result<Option<BanRecord>, String> {
        let now = now_utc();
        let rows = self.list_bans(Some(subject_type), Some(subject_id)).await?;
        Ok(rows
            .into_iter()
            .find(|ban| ban.is_active(&now) && (ban.scope == "all" || ban.scope == scope)))
    }

    pub async fn list_bans(
        &self,
        subject_type: Option<&str>,
        subject_id: Option<&str>,
    ) -> Result<Vec<BanRecord>, String> {
        let rows: Vec<(
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), subject_type, CONVERT(subject_id USING utf8mb4), scope, reason, CONVERT(created_by USING utf8mb4), created_at, starts_at, expires_at, CONVERT(lifted_by USING utf8mb4), lifted_at, lift_reason FROM access_bans WHERE (? IS NULL OR subject_type = ?) AND (? IS NULL OR subject_id = ?) ORDER BY created_at DESC, id DESC",
        )
        .bind(subject_type)
        .bind(subject_type)
        .bind(subject_id)
        .bind(subject_id)
        .fetch_all(self.pool())
        .await
        .map_err(|_| "list access bans failed".to_string())?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    id,
                    subject_type,
                    subject_id,
                    scope,
                    reason,
                    created_by,
                    created_at,
                    starts_at,
                    expires_at,
                    lifted_by,
                    lifted_at,
                    lift_reason,
                )| BanRecord {
                    id,
                    subject_type,
                    subject_id,
                    scope,
                    reason,
                    created_by,
                    created_at,
                    starts_at,
                    expires_at,
                    lifted_by,
                    lifted_at,
                    lift_reason,
                },
            )
            .collect())
    }

    pub async fn create_ban(
        &self,
        subject_type: &str,
        subject_id: &str,
        scope: &str,
        reason: &str,
        expires_at: Option<&str>,
        actor: &str,
    ) -> Result<BanRecord, PolicyError> {
        if !matches!(subject_type, "user" | "harness" | "client") {
            return Err(PolicyError::InvalidInput(
                "subject_type must be user, harness or client".into(),
            ));
        }
        if !matches!(scope, "all" | "remote") {
            return Err(PolicyError::InvalidInput(
                "scope must be all or remote".into(),
            ));
        }
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > 500 {
            return Err(PolicyError::InvalidInput(
                "reason is required (max 500 characters)".into(),
            ));
        }
        let expires_at = match expires_at.map(str::trim).filter(|v| !v.is_empty()) {
            Some(raw) => Some(
                chrono::DateTime::parse_from_rfc3339(raw)
                    .map_err(|_| {
                        PolicyError::InvalidInput("expires_at must be an RFC 3339 timestamp".into())
                    })?
                    .with_timezone(&chrono::Utc)
                    .format("%Y-%m-%dT%H:%M:%SZ")
                    .to_string(),
            ),
            None => None,
        };
        let now = now_utc();
        if subject_type == "user" && subject_id == actor && scope == "all" {
            return Err(PolicyError::InvalidInput(
                "you cannot fully ban your own admin account".into(),
            ));
        }
        // Validate subject exists.
        let exists: Option<(String,)> = match subject_type {
            "user" => sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM users WHERE id = ?")
                .bind(subject_id)
                .fetch_optional(self.pool())
                .await
                .map_err(|_| PolicyError::Store("lookup ban subject failed".into()))?,
            "harness" => {
                sqlx::query_as("SELECT CONVERT(id USING utf8mb4) FROM harnesses WHERE id = ?")
                    .bind(subject_id)
                    .fetch_optional(self.pool())
                    .await
                    .map_err(|_| PolicyError::Store("lookup ban subject failed".into()))?
            }
            _ => sqlx::query_as(
                "SELECT CONVERT(id USING utf8mb4) FROM client_installations WHERE id = ?",
            )
            .bind(subject_id)
            .fetch_optional(self.pool())
            .await
            .map_err(|_| PolicyError::Store("lookup ban subject failed".into()))?,
        };
        if exists.is_none() {
            return Err(PolicyError::NotFound("ban subject not found".into()));
        }
        let id = crate::store::random_id("ban_");
        sqlx::query(
            "INSERT INTO access_bans (id, subject_type, subject_id, scope, reason, created_by, created_at, starts_at, expires_at, lifted_by, lifted_at, lift_reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, NULL)",
        )
        .bind(&id)
        .bind(subject_type)
        .bind(subject_id)
        .bind(scope)
        .bind(reason)
        .bind(actor)
        .bind(&now)
        .bind(&now)
        .bind(expires_at.as_deref())
        .execute(self.pool())
        .await
        .map_err(|_| PolicyError::Store("create access ban failed".into()))?;
        self.list_bans(Some(subject_type), Some(subject_id))
            .await
            .map_err(PolicyError::Store)?
            .into_iter()
            .find(|ban| ban.id == id)
            .ok_or_else(|| PolicyError::Store("created ban missing".into()))
    }

    pub async fn lift_ban(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BanRecord, PolicyError> {
        let reason = reason.trim();
        if reason.is_empty() || reason.chars().count() > 500 {
            return Err(PolicyError::InvalidInput(
                "reason is required (max 500 characters)".into(),
            ));
        }
        let now = now_utc();
        let changed = sqlx::query(
            "UPDATE access_bans SET lifted_by = ?, lifted_at = ?, lift_reason = ? WHERE id = ? AND lifted_at IS NULL",
        )
        .bind(actor)
        .bind(&now)
        .bind(reason)
        .bind(id)
        .execute(self.pool())
        .await
        .map_err(|_| PolicyError::Store("lift access ban failed".into()))?
        .rows_affected();
        let ban: Option<(
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), subject_type, CONVERT(subject_id USING utf8mb4), scope, reason, CONVERT(created_by USING utf8mb4), created_at, starts_at, expires_at, CONVERT(lifted_by USING utf8mb4), lifted_at, lift_reason FROM access_bans WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await
        .map_err(|_| PolicyError::Store("load access ban failed".into()))?;
        let Some((
            id,
            subject_type,
            subject_id,
            scope,
            reason,
            created_by,
            created_at,
            starts_at,
            expires_at,
            lifted_by,
            lifted_at,
            lift_reason,
        )) = ban
        else {
            return Err(PolicyError::NotFound("access ban not found".into()));
        };
        if changed == 0 && lifted_at.is_none() {
            return Err(PolicyError::Store("lift access ban failed".into()));
        }
        Ok(BanRecord {
            id,
            subject_type,
            subject_id,
            scope,
            reason,
            created_by,
            created_at,
            starts_at,
            expires_at,
            lifted_by,
            lifted_at,
            lift_reason,
        })
    }

    // ------------------------------------------------------- client installs

    pub async fn find_client_installation(
        &self,
        credential: &str,
    ) -> Result<Option<ClientInstallation>, String> {
        let digest = token_digest(credential.trim());
        let row: Option<(String, String, String, Option<String>, String, String)> = sqlx::query_as(
            "SELECT CONVERT(id USING utf8mb4), CONVERT(user_id USING utf8mb4), client_kind, label, created_at, last_seen_at FROM client_installations WHERE credential_digest = ? AND revoked_at IS NULL",
        )
        .bind(&digest)
        .fetch_optional(self.pool())
        .await
        .map_err(|_| "lookup client installation failed".to_string())?;
        Ok(row.map(
            |(id, user_id, client_kind, label, created_at, last_seen_at)| ClientInstallation {
                id,
                user_id,
                client_kind,
                label,
                created_at,
                last_seen_at,
            },
        ))
    }

    pub async fn revoke_client_installation(
        &self,
        account_id: &str,
        client_id: &str,
    ) -> Result<bool, String> {
        let now = now_utc();
        let changed = sqlx::query(
            "UPDATE client_installations SET revoked_at = ? WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
        )
        .bind(&now)
        .bind(client_id)
        .bind(account_id)
        .execute(self.pool())
        .await
        .map_err(|_| "revoke client installation failed".to_string())?
        .rows_affected();
        sqlx::query(
            "UPDATE sessions SET revoked_at = COALESCE(revoked_at, ?) WHERE user_id = ? AND client_id = ? AND revoked_at IS NULL",
        )
        .bind(&now)
        .bind(account_id)
        .bind(client_id)
        .execute(self.pool())
        .await
        .map_err(|_| "revoke client sessions failed".to_string())?;
        Ok(changed > 0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClientInstallation {
    pub id: String,
    pub user_id: String,
    pub client_kind: String,
    pub label: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
}

/// Check a limit, returning the unified `409` code when exceeded.
pub fn exceeded(used: i64, limit: Option<i64>) -> bool {
    limit.is_some_and(|limit| used >= limit)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    BoundHarnesses,
    OnlineHarnesses,
    LoginClients,
    RemoteSessions,
}

impl LimitKind {
    pub fn code(self) -> &'static str {
        match self {
            Self::BoundHarnesses => "bound_limit",
            Self::OnlineHarnesses => "online_limit",
            Self::LoginClients => "login_client_limit",
            Self::RemoteSessions => "remote_session_limit",
        }
    }

    pub fn limit_field(self) -> &'static str {
        match self {
            Self::BoundHarnesses => "max_bound_harnesses",
            Self::OnlineHarnesses => "max_online_harnesses",
            Self::LoginClients => "max_login_clients",
            Self::RemoteSessions => "max_remote_sessions",
        }
    }
}

pub fn quota_error_json(kind: LimitKind, used: i64, limit: i64) -> Value {
    json!({
        "code": kind.code(),
        "message": format!("quota exceeded for {}", kind.limit_field()),
        "quota": {
            "kind": kind.limit_field(),
            "used": used,
            "limit": limit,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_apply_and_validation_rejects_negatives() {
        let base = PermissionValues {
            allow_shared_access: false,
            max_bound_harnesses: Some(2),
            max_online_harnesses: Some(1),
            max_login_clients: Some(3),
            max_remote_sessions: Some(1),
            ..PermissionValues::default()
        };
        let overrides = PermissionOverrides {
            allow_shared_access: Some(true),
            max_bound_harnesses: Some(None),
            max_remote_sessions: Some(Some(0)),
            ..PermissionOverrides::default()
        };
        let applied = overrides.apply(&base);
        assert!(applied.allow_shared_access);
        assert_eq!(applied.max_bound_harnesses, None);
        assert_eq!(applied.max_online_harnesses, Some(1));
        assert_eq!(applied.max_remote_sessions, Some(0));
        assert_eq!(
            PermissionValues {
                max_login_clients: Some(-1),
                ..PermissionValues::default()
            }
            .validation_error(),
            Some("limits must be non-negative or null for unlimited")
        );
        assert!(exceeded(2, Some(2)));
        assert!(!exceeded(1, Some(2)));
        assert!(!exceeded(100, None));
        assert!(exceeded(0, Some(0)));
        assert_eq!(LimitKind::BoundHarnesses.code(), "bound_limit");
        assert_eq!(LimitKind::LoginClients.code(), "login_client_limit");
        assert_eq!(LimitKind::OnlineHarnesses.code(), "online_limit");
        assert_eq!(LimitKind::RemoteSessions.code(), "remote_session_limit");
    }
}
