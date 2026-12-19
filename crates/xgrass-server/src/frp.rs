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

pub fn handle_frp_plugin(store: &ServerStore, request: &Value) -> Value {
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
                && store.frp_proxy_owner(proxy_name).ok().flatten().is_some();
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
mod tests {
    use super::*;
    use crate::store::{ServerStore, SyncKeyInput};

    #[test]
    fn frp_plugin_binds_each_node_to_its_own_proxy_and_credential() {
        let dir = tempfile::tempdir().unwrap();
        let store = ServerStore::open(dir.path()).unwrap();
        let (code_a, _) = store.issue_enroll_code(60).unwrap();
        let (harness_a, _) = store.enroll_harness("h_frp_a", "A", &code_a).unwrap();
        let (code_b, _) = store.issue_enroll_code(60).unwrap();
        let (harness_b, _) = store.enroll_harness("h_frp_b", "B", &code_b).unwrap();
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
                .unwrap();
        }
        let config = FrpServerConfig {
            enabled: true,
            frps_addr: Some("frps.example.com:7000".into()),
            node_domain_suffix: Some("nodes.example.com".into()),
            public_scheme: "https".into(),
        };
        let issued_a = store.issue_frp("h_frp_a", &config).unwrap().unwrap();
        let issued_b = store.issue_frp("h_frp_b", &config).unwrap().unwrap();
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
        );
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
        );
        assert_eq!(crossed["reject"], true);
        let hijack = handle_frp_plugin(
            &store,
            &json!({
                "op": "NewProxy",
                "content": { "user": issued_b.proxy_name, "proxy_name": issued_a.proxy_name }
            }),
        );
        assert_eq!(hijack["reject"], true);
        let own = handle_frp_plugin(
            &store,
            &json!({
                "op": "NewProxy",
                "content": { "user": issued_b.proxy_name, "proxy_name": issued_b.proxy_name }
            }),
        );
        assert_eq!(own["reject"], false);

        // Disabled FRP returns no issued endpoint.
        let disabled = FrpServerConfig::default();
        assert!(store.issue_frp("h_frp_a", &disabled).unwrap().is_none());
        assert!(store.authenticate_harness(&"x").is_ok());
    }
}
