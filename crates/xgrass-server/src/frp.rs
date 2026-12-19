//! Per-node FRP authorization. A single shared frps token is not sufficient
//! isolation: the frps HTTP plugin calls this handler for Login/NewProxy and we
//! verify the per-node credential and proxy ownership issued during sync.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::ServerStore;

#[derive(Debug, Clone)]
pub struct FrpServerConfig {
    pub enabled: bool,
    pub frps_addr: Option<String>,
    pub node_domain_suffix: Option<String>,
    pub public_scheme: String,
}

impl Default for FrpServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            frps_addr: None,
            node_domain_suffix: None,
            public_scheme: "https".to_string(),
        }
    }
}

impl FrpServerConfig {
    pub fn from_env() -> Self {
        let enabled = env_bool("XGRASS_FRP_ENABLED");
        Self {
            enabled,
            frps_addr: std::env::var("XGRASS_FRP_ADDR")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            node_domain_suffix: std::env::var("XGRASS_FRP_NODE_DOMAIN_SUFFIX")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            public_scheme: std::env::var("XGRASS_FRP_PUBLIC_SCHEME")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "https".to_string()),
        }
    }
}

fn env_bool(name: &str) -> bool {
    std::env::var(name)
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrpIssued {
    pub frps_addr: String,
    pub endpoint: String,
    pub proxy_name: String,
    pub credential: String,
    pub expires_at: String,
}

fn meta_string<'a>(metas: &'a Value, key: &str) -> Option<&'a str> {
    metas
        .as_object()
        .and_then(|object| object.get(key))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

pub async fn handle_frp_plugin(store: &ServerStore, request: &Value) -> Value {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    let content = request.get("content").cloned().unwrap_or(Value::Null);
    match op {
        "Login" => {
            let metas = content
                .get("metas")
                .cloned()
                .unwrap_or_else(|| content.clone());
            let proxy_name = meta_string(&metas, "xgrass_proxy");
            let credential = meta_string(&metas, "xgrass_credential");
            let allowed = match (proxy_name, credential) {
                (Some(proxy_name), Some(credential)) => store
                    .frp_login_allowed(proxy_name, credential)
                    .await
                    .unwrap_or(false),
                _ => false,
            };
            if allowed {
                json!({
                    "reject": false,
                    "unchange": true,
                    "user": proxy_name.unwrap_or(""),
                })
            } else {
                json!({
                    "reject": true,
                    "reject_reason": "invalid or expired xgrass node FRP credential",
                })
            }
        }
        "NewProxy" => {
            let user = content.get("user").and_then(Value::as_str).unwrap_or("");
            let proxy_name = content
                .get("proxy_name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let owner_ok = !user.is_empty()
                && proxy_name == user
                && store
                    .frp_proxy_owner(proxy_name)
                    .await
                    .ok()
                    .flatten()
                    .is_some();
            if owner_ok {
                json!({ "reject": false })
            } else {
                json!({
                    "reject": true,
                    "reject_reason": "proxy name is not owned by this authenticated node",
                })
            }
        }
        _ => json!({ "reject": false }),
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;

#[cfg(test)]
mod tests {
    use super::test_support::{with_mysql_database, TestDatabase};
    use super::*;
    use crate::store::{ServerStore, SyncKeyInput};

    async fn open_store(db: &TestDatabase, dir: &std::path::Path) -> ServerStore {
        ServerStore::open_url(db.url(), dir)
            .await
            .expect("open isolated MySQL server store")
    }

    async fn enroll(store: &ServerStore, id: &str) -> (crate::store::HarnessRecord, String) {
        let (code, _) = store.issue_enroll_code(120).await.unwrap();
        store.enroll_harness(id, "Node", &code).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_frp_plugin_binds_each_node_to_its_own_proxy_and_credential() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_store(&db, &temp.path().join("data")).await;
            let (harness_a, _) = enroll(&store, "h_frp_a").await;
            let (harness_b, _) = enroll(&store, "h_frp_b").await;
            for harness in [&harness_a, &harness_b] {
                store
                    .sync_harness(
                        harness,
                        &harness.id,
                        &harness.name,
                        1,
                        &[SyncKeyInput {
                            id: "key_1".into(),
                            name: "Default".into(),
                            token: Some(format!("xg_{}", harness.id)),
                            revoked_at: None,
                        }],
                    )
                    .await
                    .unwrap();
            }
            let config = FrpServerConfig {
                enabled: true,
                frps_addr: Some("frps.example.com:7000".into()),
                node_domain_suffix: Some("nodes.example.com".into()),
                public_scheme: "https".into(),
            };
            let issued_a = store.issue_frp("h_frp_a", &config).await.unwrap().unwrap();
            let issued_b = store.issue_frp("h_frp_b", &config).await.unwrap().unwrap();
            assert_ne!(issued_a.proxy_name, issued_b.proxy_name);
            assert_ne!(issued_a.credential, issued_b.credential);
            assert!(issued_a.endpoint.starts_with("https://"));

            let ok_login = handle_frp_plugin(
                &store,
                &json!({
                    "op": "Login",
                    "content": {
                        "metas": {
                            "xgrass_proxy": issued_a.proxy_name,
                            "xgrass_credential": issued_a.credential,
                        }
                    }
                }),
            )
            .await;
            assert_eq!(ok_login["reject"], false);
            assert_eq!(ok_login["user"], issued_a.proxy_name.as_str());

            // Node B cannot log in with node A's credential, nor take A's proxy name.
            let crossed = handle_frp_plugin(
                &store,
                &json!({
                    "op": "Login",
                    "content": {
                        "metas": {
                            "xgrass_proxy": issued_a.proxy_name,
                            "xgrass_credential": issued_b.credential,
                        }
                    }
                }),
            )
            .await;
            assert_eq!(crossed["reject"], true);
            let hijack = handle_frp_plugin(
                &store,
                &json!({
                    "op": "NewProxy",
                    "content": { "user": issued_b.proxy_name, "proxy_name": issued_a.proxy_name }
                }),
            )
            .await;
            assert_eq!(hijack["reject"], true);
            let own = handle_frp_plugin(
                &store,
                &json!({
                    "op": "NewProxy",
                    "content": { "user": issued_b.proxy_name, "proxy_name": issued_b.proxy_name }
                }),
            )
            .await;
            assert_eq!(own["reject"], false);

            // Reuse keeps the same credential until the renewal window; an
            // expired credential rotates.
            let reused = store.issue_frp("h_frp_a", &config).await.unwrap().unwrap();
            assert_eq!(reused.credential, issued_a.credential);
            assert_eq!(reused.expires_at, issued_a.expires_at);
            let admin = db.admin_pool().await.unwrap();
            let table = format!("`{}`.harness_frp", db.name());
            sqlx::query(&format!(
                "UPDATE {table} SET expires_at = ? WHERE harness_id = ?"
            ))
            .bind("2000-01-01T00:00:00Z")
            .bind("h_frp_a")
            .execute(&admin)
            .await
            .unwrap();
            let rotated = store.issue_frp("h_frp_a", &config).await.unwrap().unwrap();
            assert_ne!(rotated.credential, issued_a.credential);
            assert_eq!(rotated.proxy_name, issued_a.proxy_name);
            assert!(store
                .frp_login_allowed(&rotated.proxy_name, &rotated.credential)
                .await
                .unwrap());
            assert!(!store
                .frp_login_allowed(&issued_a.proxy_name, &issued_a.credential)
                .await
                .unwrap());
            admin.close().await;

            // Disabled FRP returns no issued endpoint and clears stored endpoints.
            let disabled = FrpServerConfig::default();
            assert!(store
                .issue_frp("h_frp_a", &disabled)
                .await
                .unwrap()
                .is_none());
            let admin = db.admin_pool().await.unwrap();
            let harnesses = format!("`{}`.harnesses", db.name());
            let endpoint: Option<(Option<String>,)> = sqlx::query_as(&format!(
                "SELECT frp_endpoint FROM {harnesses} WHERE id = ?"
            ))
            .bind("h_frp_a")
            .fetch_optional(&admin)
            .await
            .unwrap();
            assert_eq!(endpoint.unwrap().0, None);
            admin.close().await;
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_frp_proxy_collision_does_not_overwrite_other_node_and_query_errors_reject() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_store(&db, &temp.path().join("data")).await;
            // Both ids derive the same xgrass- prefix after filtering and
            // truncating to 24 characters.
            let (first, _) = enroll(&store, "h_abcdefghijklmnopqrstuvwx").await;
            let (second, _) = enroll(&store, "h_abcdefghijklmnopqrstuvwx_extra").await;
            let config = FrpServerConfig {
                enabled: true,
                frps_addr: Some("frps.example.com:7000".into()),
                node_domain_suffix: Some("nodes.example.com".into()),
                public_scheme: "https".into(),
            };
            let issued_first = store.issue_frp(&first.id, &config).await.unwrap().unwrap();
            assert_eq!(issued_first.proxy_name, "xgrass-abcdefghijklmnopqrstuvwx");
            let collision = store.issue_frp(&second.id, &config).await.unwrap_err();
            assert!(collision.contains("FRP"), "{collision}");
            assert_eq!(
                store
                    .frp_proxy_owner(&issued_first.proxy_name)
                    .await
                    .unwrap()
                    .as_deref(),
                Some(first.id.as_str())
            );
            assert!(store
                .frp_login_allowed(&issued_first.proxy_name, &issued_first.credential)
                .await
                .unwrap());
            let admin = db.admin_pool().await.unwrap();
            let harnesses = format!("`{}`.harnesses", db.name());
            let endpoint: Option<(Option<String>,)> = sqlx::query_as(&format!(
                "SELECT frp_endpoint FROM {harnesses} WHERE id = ?"
            ))
            .bind(&second.id)
            .fetch_optional(&admin)
            .await
            .unwrap();
            assert_eq!(endpoint.unwrap().0, None);
            let frp_rows: (i64,) = sqlx::query_as(&format!(
                "SELECT COUNT(*) FROM `{}`.harness_frp WHERE harness_id = ?",
                db.name()
            ))
            .bind(&second.id)
            .fetch_one(&admin)
            .await
            .unwrap();
            assert_eq!(frp_rows.0, 0);

            // Case-sensitive proxy names: a differently cased id does not
            // collide with the lowercase proxy name.
            let (uppercase, _) = enroll(&store, "h_ABCDEFGHIJKLMNOPQRSTUVWX").await;
            let issued_upper = store
                .issue_frp(&uppercase.id, &config)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(issued_upper.proxy_name, "xgrass-ABCDEFGHIJKLMNOPQRSTUVWX");
            assert_ne!(issued_upper.proxy_name, issued_first.proxy_name);

            // A failing plugin query must reject Login/NewProxy authorization.
            sqlx::query(&format!("DROP TABLE `{}`.harness_frp", db.name()))
                .execute(&admin)
                .await
                .unwrap();
            admin.close().await;
            let login_after_error = handle_frp_plugin(
                &store,
                &json!({
                    "op": "Login",
                    "content": {
                        "metas": {
                            "xgrass_proxy": issued_first.proxy_name,
                            "xgrass_credential": issued_first.credential,
                        }
                    }
                }),
            )
            .await;
            assert_eq!(login_after_error["reject"], true);
            let proxy_after_error = handle_frp_plugin(
                &store,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": issued_first.proxy_name,
                        "proxy_name": issued_first.proxy_name
                    }
                }),
            )
            .await;
            assert_eq!(proxy_after_error["reject"], true);
        })
        .await;
    }
}
