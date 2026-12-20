//! Xgrass Web FRP v1 protocol (`frp_http_v1`).
//!
//! FRP v0.72.1 facts frozen by this module (see `docs/deploy-frp.md` and
//! `contracts/v1/` for the complete contract):
//!
//! - `frps` calls the HTTP plugin as `POST <addr><path>?version=..&op=..`
//!   with JSON `{version, op, content}` and expects a plugin `Response`
//!   envelope `{reject, reject_reason, unchange, content}`.
//! - `Login` runs before frps checks the native transport token. Mutating the
//!   authenticated identity requires `unchange: false` plus the complete login
//!   content (including native fields), not a top-level `user`.
//! - `NewProxy` / `NewWorkConn` / `CloseProxy` / `Ping` carry `user` as a
//!   `UserInfo` object `{user, metas, run_id}`, never as a string.
//!
//! Authorisation is layered: the frps transport token is a deployment secret
//! configured out of band and is never issued by Server sync; the per-node
//! `xfrp_` credential sent in `metas` proves node identity to this plugin; the
//! Server global switch, pilot allow-list and node local opt-in are all
//! required before an address can be issued or published.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::store::ServerStore;

pub const FRP_PROTOCOL: &str = "frp_http_v1";
pub const FRP_PROBE_PATH: &str = "/_xgrass/internal/frp-probe";
pub const FRP_DEFAULT_LEASE_SECS: u64 = 60;
pub const FRP_DEFAULT_PROBE_INTERVAL_SECS: u64 = 20;
pub const FRP_DEFAULT_PROBE_ADDR: &str = "http://127.0.0.1:18080";
pub const FRP_CREDENTIAL_TTL_HOURS: i64 = 24;
pub const FRP_RENEW_BEFORE_HOURS: i64 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrpServerConfig {
    pub enabled: bool,
    pub frps_addr: Option<String>,
    pub node_domain_suffix: Option<String>,
    pub public_scheme: String,
    /// Explicit pilot harness ids. The FRP feature never auto-enrols old
    /// registrations: an empty list means "nobody".
    pub pilot_nodes: Vec<String>,
    /// Expected control (frps) DNS name. When set, `frps_addr` must use it.
    pub control_domain: Option<String>,
    /// Fixed internal vhost address used by Server-side readiness probes.
    pub probe_addr: Option<String>,
    pub lease_secs: u64,
    pub probe_interval_secs: u64,
}

impl Default for FrpServerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            frps_addr: None,
            node_domain_suffix: None,
            public_scheme: "https".to_string(),
            pilot_nodes: Vec::new(),
            control_domain: None,
            probe_addr: None,
            lease_secs: FRP_DEFAULT_LEASE_SECS,
            probe_interval_secs: FRP_DEFAULT_PROBE_INTERVAL_SECS,
        }
    }
}

fn env_trimmed(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_bool(name: &str) -> bool {
    env_trimmed(name)
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn env_u64(name: &str, default: u64) -> u64 {
    env_trimmed(name)
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

impl FrpServerConfig {
    pub fn from_env() -> Self {
        let pilot_nodes = env_trimmed("XGRASS_FRP_PILOT_NODES")
            .map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Self {
            enabled: env_bool("XGRASS_FRP_ENABLED"),
            frps_addr: env_trimmed("XGRASS_FRP_ADDR"),
            node_domain_suffix: env_trimmed("XGRASS_FRP_NODE_DOMAIN_SUFFIX"),
            public_scheme: env_trimmed("XGRASS_FRP_PUBLIC_SCHEME")
                .unwrap_or_else(|| "https".to_string()),
            pilot_nodes,
            control_domain: env_trimmed("XGRASS_FRP_CONTROL_DOMAIN"),
            probe_addr: env_trimmed("XGRASS_FRP_PROBE_ADDR"),
            lease_secs: env_u64("XGRASS_FRP_LEASE_SECS", FRP_DEFAULT_LEASE_SECS),
            probe_interval_secs: env_u64(
                "XGRASS_FRP_PROBE_INTERVAL_SECS",
                FRP_DEFAULT_PROBE_INTERVAL_SECS,
            ),
        }
    }

    pub fn pilot_allows(&self, harness_id: &str) -> bool {
        self.pilot_nodes.iter().any(|item| item == harness_id)
    }

    pub fn effective_probe_addr(&self) -> String {
        self.probe_addr
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(FRP_DEFAULT_PROBE_ADDR)
            .trim_end_matches('/')
            .to_string()
    }

    /// Validate an enabled configuration. A disabled server accepts anything
    /// and never issues credentials or publishes an address.
    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        let Some(addr) = self
            .frps_addr
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err("FRP enabled but XGRASS_FRP_ADDR is missing".into());
        };
        let Some((host, port)) = addr.rsplit_once(':') else {
            return Err("XGRASS_FRP_ADDR must be host:port".into());
        };
        let host = host.trim().to_ascii_lowercase();
        if !is_valid_dns_name(&host)
            || !host.contains('.')
            || host.starts_with('.')
            || host.ends_with('.')
        {
            return Err(
                "XGRASS_FRP_ADDR host must be a valid DNS name without scheme or path".into(),
            );
        }
        if port.parse::<u16>().ok().filter(|p| *p > 0).is_none() {
            return Err("XGRASS_FRP_ADDR port must be 1-65535".into());
        }
        let Some(control) = self
            .control_domain
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err("FRP enabled but XGRASS_FRP_CONTROL_DOMAIN is missing".into());
        };
        let control = control.trim_end_matches('.').to_ascii_lowercase();
        if !is_valid_dns_name(&control) || control != host {
            return Err(
                "XGRASS_FRP_CONTROL_DOMAIN must be a valid DNS name equal to XGRASS_FRP_ADDR host"
                    .into(),
            );
        }
        if self.public_scheme.trim().to_ascii_lowercase() != "https" {
            return Err("XGRASS_FRP_PUBLIC_SCHEME must be https when FRP is enabled".into());
        }
        let Some(suffix) = self
            .node_domain_suffix
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err("FRP enabled but XGRASS_FRP_NODE_DOMAIN_SUFFIX is missing".into());
        };
        let suffix = suffix.trim_matches('.').to_ascii_lowercase();
        if !is_valid_dns_name(&suffix) || !suffix.contains('.') {
            return Err(
                "XGRASS_FRP_NODE_DOMAIN_SUFFIX must be a valid lowercase DNS suffix without scheme, port or wildcard"
                    .into(),
            );
        }
        if host == suffix || host.ends_with(&format!(".{suffix}")) {
            return Err("the FRP control host must not be inside the node domain suffix".into());
        }
        if self.pilot_nodes.is_empty() {
            return Err("FRP enabled but XGRASS_FRP_PILOT_NODES is empty".into());
        }
        for id in &self.pilot_nodes {
            if id.len() < 3
                || id.len() > 128
                || !id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err("XGRASS_FRP_PILOT_NODES contains an invalid harness id".into());
            }
        }
        let probe = self.effective_probe_addr();
        let parsed = url::Url::parse(&probe)
            .map_err(|_| "XGRASS_FRP_PROBE_ADDR must be an http(s) URL".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || parsed.username() != ""
            || parsed.password().is_some()
            || !matches!(parsed.path(), "" | "/")
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(
                "XGRASS_FRP_PROBE_ADDR must be a fixed http(s) origin without credentials, path or query"
                    .into(),
            );
        }
        if self.lease_secs == 0 || self.probe_interval_secs == 0 {
            return Err("FRP lease and probe intervals must be positive".into());
        }
        Ok(())
    }
}

/// Validate a lowercase DNS name (labels 1..=63, total <=253, no wildcard).
pub fn is_valid_dns_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 253 || !name.is_ascii() {
        return false;
    }
    if name.chars().any(|c| c.is_ascii_uppercase()) {
        return false;
    }
    name.split('.').all(is_valid_dns_label)
}

pub fn is_valid_dns_label(label: &str) -> bool {
    if label.is_empty() || label.len() > 63 || !label.is_ascii() {
        return false;
    }
    if label.starts_with('-') || label.ends_with('-') {
        return false;
    }
    label
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrpIssued {
    pub protocol: String,
    pub frps_addr: String,
    pub endpoint: String,
    pub proxy_name: String,
    pub credential: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_challenge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renew_after: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FrpProbeTarget {
    pub harness_id: String,
    pub proxy_name: String,
    pub domain: String,
    pub endpoint: String,
    pub probe_challenge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrpLoginInfo {
    pub harness_id: String,
    pub proxy_name: String,
    pub domain: String,
    pub run_id: String,
}

fn meta_string<'a>(metas: &'a Value, key: &str) -> Option<&'a str> {
    metas
        .as_object()
        .and_then(|object| object.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn reject(reason: &str) -> Value {
    json!({
        "reject": true,
        "reject_reason": reason,
        "unchange": true,
    })
}

fn accept_unchanged() -> Value {
    json!({
        "reject": false,
        "unchange": true,
    })
}

fn new_run_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    crate::store::random_bytes(20)
        .into_iter()
        .map(|byte| ALPHABET[(byte as usize) % ALPHABET.len()] as char)
        .collect()
}

fn login_request_meta(content: &Value) -> Option<(&Value, &str, &str)> {
    let metas = content.get("metas")?;
    let proxy_name = meta_string(metas, "xgrass_proxy")?;
    let credential = meta_string(metas, "xgrass_credential")?;
    if let Some(protocol) = meta_string(metas, "xgrass_protocol") {
        if protocol != FRP_PROTOCOL {
            return None;
        }
    }
    Some((metas, proxy_name, credential))
}

fn user_info<'a>(content: &'a Value) -> Option<(&'a Value, &'a str, &'a str, &'a str)> {
    let user = content.get("user")?;
    let object = user.as_object()?;
    let name = object
        .get("user")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let run_id = object
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let metas = object.get("metas")?;
    let credential = meta_string(metas, "xgrass_credential")?;
    Some((user, name, run_id, credential))
}

/// Handle one FRP server plugin HTTP request using the pinned v0.72.1 wire
/// contract. Any malformed request, unsupported operation, disabled config,
/// missing pilot entry or database error rejects.
pub async fn handle_frp_plugin(
    store: &ServerStore,
    config: &FrpServerConfig,
    request: &Value,
) -> Value {
    let Some(object) = request.as_object() else {
        return reject("malformed plugin request");
    };
    if object
        .get("version")
        .is_some_and(|value| !value.is_string())
    {
        return reject("malformed plugin version");
    }
    let Some(op) = object.get("op").and_then(Value::as_str) else {
        return reject("missing plugin operation");
    };
    let Some(content) = object.get("content").filter(|value| value.is_object()) else {
        return reject("malformed plugin content");
    };
    if !config.enabled {
        return reject("xgrass FRP is disabled");
    }
    if config.validate().is_err() {
        return reject("xgrass FRP configuration is invalid");
    }
    match op {
        "Login" => {
            let Some((_, proxy_name, credential)) = login_request_meta(content) else {
                return reject("malformed xgrass FRP login metadata");
            };
            let run_id = new_run_id();
            match store
                .frp_begin_login(proxy_name, credential, &run_id, config)
                .await
            {
                Ok(Some(info)) => {
                    let mut updated = content.clone();
                    if let Some(map) = updated.as_object_mut() {
                        map.insert("user".into(), Value::String(info.proxy_name));
                        map.insert("run_id".into(), Value::String(info.run_id));
                    }
                    json!({
                        "reject": false,
                        "unchange": false,
                        "content": updated,
                    })
                }
                Ok(None) => {
                    reject("invalid, expired, revoked or unauthorised xgrass node credential")
                }
                Err(_) => reject("xgrass FRP authorisation unavailable"),
            }
        }
        "NewProxy" => {
            let Some((_, user_name, run_id, credential)) = user_info(content) else {
                return reject("malformed FRP NewProxy user identity");
            };
            let Some(proxy_name) = content
                .get("proxy_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return reject("missing proxy name");
            };
            if proxy_name != user_name {
                return reject("proxy name is not owned by this authenticated node");
            }
            if content.get("proxy_type").and_then(Value::as_str) != Some("http") {
                return reject("only http vhost proxies are allowed");
            }
            if let Some(protocol) = content
                .get("user")
                .and_then(|user| user.get("metas"))
                .and_then(|metas| meta_string(metas, "xgrass_protocol"))
            {
                if protocol != FRP_PROTOCOL {
                    return reject("unsupported xgrass FRP protocol");
                }
            }
            // Reject path/domain/port/route shenanigans explicitly.
            let subdomain = content
                .get("subdomain")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !subdomain.is_empty() {
                return reject("subdomain proxies are not allowed");
            }
            let locations = content
                .get("locations")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| item.as_str().is_some_and(|s| !s.is_empty()))
                        .count()
                })
                .unwrap_or(0);
            if locations > 0 {
                return reject("path locations are not allowed");
            }
            for key in [
                "group",
                "group_key",
                "http_user",
                "http_pwd",
                "host_header_rewrite",
                "route_by_http_user",
                "multiplexer",
                "plugin",
                "load_balancer",
                "proxy_protocol_version",
            ] {
                if content
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.is_empty())
                {
                    return reject("unexpected proxy routing options");
                }
            }
            if content
                .get("remote_port")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                > 0
            {
                return reject("remote port forwarding is not allowed");
            }
            for key in ["headers", "response_headers", "plugin_params", "health_check"] {
                if content
                    .get(key)
                    .and_then(Value::as_object)
                    .is_some_and(|map| !map.is_empty())
                {
                    return reject("unexpected proxy header overrides");
                }
            }
            if content
                .get("allow_users")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty())
            {
                return reject("unexpected proxy allow_users");
            }
            let domains = content.get("custom_domains").and_then(Value::as_array);
            let Some(domains) = domains else {
                return reject("proxy must declare exactly one assigned custom domain");
            };
            if domains.len() != 1 {
                return reject("proxy must declare exactly one assigned custom domain");
            }
            let Some(domain) = domains[0]
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return reject("proxy custom domain is invalid");
            };
            match store
                .frp_new_proxy_allowed(proxy_name, run_id, credential, domain, config)
                .await
            {
                Ok(true) => accept_unchanged(),
                Ok(false) => reject(
                    "proxy is not owned by this authenticated node or domain is not assigned",
                ),
                Err(_) => reject("xgrass FRP authorisation unavailable"),
            }
        }
        "NewWorkConn" => {
            let Some((_, user_name, user_run_id, credential)) = user_info(content) else {
                return reject("malformed FRP work connection identity");
            };
            let work_run_id = content
                .get("run_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if let Some(work_run_id) = work_run_id {
                if work_run_id != user_run_id {
                    return reject("work connection run id mismatch");
                }
            }
            match store
                .frp_work_conn_allowed(user_name, user_run_id, credential, config)
                .await
            {
                Ok(true) => accept_unchanged(),
                Ok(false) => reject("work connection identity is not authorised"),
                Err(_) => reject("xgrass FRP authorisation unavailable"),
            }
        }
        "CloseProxy" => {
            if let Some((_, user_name, run_id, credential)) = user_info(content) {
                if let Some(proxy_name) = content.get("proxy_name").and_then(Value::as_str) {
                    let _ = store
                        .frp_close_proxy(proxy_name, user_name, run_id, credential, config)
                        .await;
                }
            }
            // CloseProxy is a notification; failures are logged by frps only.
            accept_unchanged()
        }
        _ => reject("unsupported plugin operation"),
    }
}

/// Perform one passive readiness probe cycle. NewProxy / sync only wake this
/// loop; a successful authenticated probe is what grants a short lease.
pub async fn run_probe_cycle(store: &ServerStore, config: &FrpServerConfig) {
    if !config.enabled || config.validate().is_err() {
        return;
    }
    if let Err(error) = store.frp_sweep(config).await {
        tracing::warn!("FRP lease sweep failed: {error}");
    }
    let targets = match store.frp_probe_targets(config).await {
        Ok(targets) => targets,
        Err(error) => {
            tracing::warn!("FRP probe target lookup failed: {error}");
            return;
        }
    };
    if targets.is_empty() {
        return;
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return;
    };
    let base = config.effective_probe_addr();
    let url = format!("{base}{FRP_PROBE_PATH}");
    for target in targets {
        let (ok, error) = match probe_target(&client, &url, &target).await {
            Ok(()) => (true, None),
            Err(message) => (false, Some(message)),
        };
        if let Err(error) = store
            .frp_record_probe(
                &target.harness_id,
                &target.proxy_name,
                &target.domain,
                &target.probe_challenge,
                ok,
                error.as_deref(),
                config,
            )
            .await
        {
            tracing::warn!("FRP probe result update failed: {error}");
        }
    }
}

async fn probe_target(
    client: &reqwest::Client,
    url: &str,
    target: &FrpProbeTarget,
) -> Result<(), String> {
    let response = client
        .get(url)
        .header(reqwest::header::HOST, target.domain.as_str())
        .header("x-xgrass-frp-challenge", target.probe_challenge.as_str())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| "probe request failed".to_string())?;
    let status = response.status();
    if status != reqwest::StatusCode::OK {
        return Err(format!("probe returned HTTP {}", status.as_u16()));
    }
    let text = response
        .text()
        .await
        .map_err(|_| "probe body unreadable".to_string())?;
    if text.len() > 4096 {
        return Err("probe response too large".to_string());
    }
    let parsed: Value =
        serde_json::from_str(&text).map_err(|_| "probe response is not JSON".to_string())?;
    if parsed.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err("probe did not confirm readiness".to_string());
    }
    if parsed.get("harness_id").and_then(Value::as_str) != Some(target.harness_id.as_str()) {
        return Err("probe harness identity mismatch".to_string());
    }
    if parsed.get("probe").and_then(Value::as_str) != Some(target.probe_challenge.as_str()) {
        return Err("probe challenge mismatch".to_string());
    }
    Ok(())
}

/// Helper for tests / callers: build the JSON content map used in Login.
pub fn login_content_with_metas(proxy_name: &str, credential: &str) -> Value {
    let mut metas = Map::new();
    metas.insert("xgrass_proxy".into(), json!(proxy_name));
    metas.insert("xgrass_credential".into(), json!(credential));
    metas.insert("xgrass_protocol".into(), json!(FRP_PROTOCOL));
    json!({
        "version": "0.72.1",
        "hostname": "node",
        "os": "linux",
        "arch": "amd64",
        "metas": metas,
    })
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;

#[cfg(test)]
mod tests {
    use super::test_support::{with_mysql_database, TestDatabase};
    use super::*;
    use crate::store::{ServerStore, SyncKeyInput};
    use serde_json::json;

    async fn open_store(db: &TestDatabase, dir: &std::path::Path) -> ServerStore {
        ServerStore::open_url(db.url(), dir)
            .await
            .expect("open isolated MySQL server store")
    }

    async fn enroll(store: &ServerStore, id: &str) -> (crate::store::HarnessRecord, String) {
        let (code, _) = store.issue_enroll_code(120).await.unwrap();
        store.enroll_harness(id, "Node", &code).await.unwrap()
    }

    fn test_config(pilots: &[&str]) -> FrpServerConfig {
        FrpServerConfig {
            enabled: true,
            frps_addr: Some("frps.example.com:7000".into()),
            node_domain_suffix: Some("nodes.example.com".into()),
            public_scheme: "https".into(),
            pilot_nodes: pilots.iter().map(|id| id.to_string()).collect(),
            control_domain: Some("frps.example.com".into()),
            probe_addr: Some("http://127.0.0.1:18080".into()),
            lease_secs: 60,
            probe_interval_secs: 20,
        }
    }

    async fn sync_node(store: &ServerStore, harness: &crate::store::HarnessRecord, local: bool) {
        store
            .sync_harness_with_frp(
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
                &crate::store::FrpSyncState {
                    protocol: Some(FRP_PROTOCOL.into()),
                    local_enabled: local,
                },
            )
            .await
            .unwrap();
    }

    #[test]
    fn config_validation_requires_explicit_pilot_https_suffix_and_control_domain() {
        let mut config = test_config(&["h_pilot"]);
        assert!(config.validate().is_ok());
        config.pilot_nodes.clear();
        assert!(config.validate().unwrap_err().contains("PILOT"));
        let mut config = test_config(&["h_pilot"]);
        config.public_scheme = "http".into();
        assert!(config.validate().unwrap_err().contains("https"));
        let mut config = test_config(&["h_pilot"]);
        config.control_domain = Some("other.example.com".into());
        assert!(config.validate().unwrap_err().contains("CONTROL_DOMAIN"));
        let mut config = test_config(&["h_pilot"]);
        config.control_domain = None;
        assert!(config.validate().unwrap_err().contains("CONTROL_DOMAIN"));
        let mut config = test_config(&["h_pilot"]);
        config.node_domain_suffix = Some("bad/suffix".into());
        assert!(config.validate().is_err());
        let mut config = test_config(&["h_pilot"]);
        config.frps_addr = Some("frps.example.com".into());
        assert!(config.validate().is_err());
        let disabled = FrpServerConfig::default();
        assert!(disabled.validate().is_ok());
    }

    #[test]
    fn dns_labels_are_lowercase_and_collision_safe() {
        assert!(is_valid_dns_label("xgrass-abc-123"));
        assert!(!is_valid_dns_label("Xgrass"));
        assert!(!is_valid_dns_label("-bad"));
        let a = crate::store::frp_label_base("h_ABC_def");
        assert_eq!(a, "xgrass-abcdef");
        let first = crate::store::frp_domain_for_label(
            "xgrass-abcdefghijklmnopqrstuvwx",
            "nodes.example.com",
        );
        assert_eq!(first, "xgrass-abcdefghijklmnopqrstuvwx.nodes.example.com");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_frp_plugin_binds_identity_and_only_publishes_after_probe() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_store(&db, &temp.path().join("data")).await;
            let (harness_a, _) = enroll(&store, "h_frp_a").await;
            let (harness_b, _) = enroll(&store, "h_frp_b").await;
            let config = test_config(&["h_frp_a", "h_frp_b"]);
            sync_node(&store, &harness_a, true).await;
            sync_node(&store, &harness_b, true).await;
            let issued_a = store.issue_frp("h_frp_a", &config).await.unwrap().unwrap();
            let issued_b = store.issue_frp("h_frp_b", &config).await.unwrap().unwrap();
            assert_ne!(issued_a.proxy_name, issued_b.proxy_name);
            assert_ne!(issued_a.credential, issued_b.credential);
            assert_eq!(issued_a.protocol, FRP_PROTOCOL);
            assert!(issued_a.endpoint.starts_with("https://"));
            assert!(issued_a.endpoint.ends_with(".nodes.example.com"));
            assert!(issued_a.probe_challenge.is_some());

            // Before a successful probe, accounts do not receive an endpoint.
            let keys = store.list_user_keys("nobody").await.unwrap();
            assert!(keys.is_empty());

            // Real v0.72.1 Login shape: identity is propagated through
            // unchange:false + complete content.
            let login = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "version": "0.1.0",
                    "op": "Login",
                    "content": login_content_with_metas(&issued_a.proxy_name, &issued_a.credential),
                }),
            )
            .await;
            assert_eq!(login["reject"], false);
            assert_eq!(login["unchange"], false);
            assert_eq!(login["content"]["user"], issued_a.proxy_name);
            let run_id = login["content"]["run_id"].as_str().unwrap().to_string();
            assert!(!run_id.is_empty());
            assert_eq!(
                login["content"]["metas"]["xgrass_proxy"],
                issued_a.proxy_name
            );
            assert!(login.get("user").is_none());

            // NewProxy uses the UserInfo object and exact assigned domain.
            let new_proxy = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "version": "0.1.0",
                    "op": "NewProxy",
                    "content": {
                        "user": {
                            "user": issued_a.proxy_name,
                            "metas": {
                                "xgrass_proxy": issued_a.proxy_name,
                                "xgrass_credential": issued_a.credential,
                                "xgrass_protocol": FRP_PROTOCOL,
                            },
                            "run_id": run_id,
                        },
                        "proxy_name": issued_a.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [issued_a.endpoint.trim_start_matches("https://")],
                    },
                }),
            )
            .await;
            assert_eq!(new_proxy["reject"], false);

            // Extra domain / path / cross-node proxy are rejected.
            let extra_domain = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": {
                            "user": issued_a.proxy_name,
                            "metas": {"xgrass_credential": issued_a.credential},
                            "run_id": run_id,
                        },
                        "proxy_name": issued_a.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [
                            issued_a.endpoint.trim_start_matches("https://"),
                            "evil.example.com",
                        ],
                    },
                }),
            )
            .await;
            assert_eq!(extra_domain["reject"], true);
            let hijack = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": {
                            "user": issued_b.proxy_name,
                            "metas": {"xgrass_credential": issued_b.credential},
                            "run_id": run_id,
                        },
                        "proxy_name": issued_a.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [issued_a.endpoint.trim_start_matches("https://")],
                    },
                }),
            )
            .await;
            assert_eq!(hijack["reject"], true);
            let path_attack = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": {
                            "user": issued_a.proxy_name,
                            "metas": {"xgrass_credential": issued_a.credential},
                            "run_id": run_id,
                        },
                        "proxy_name": issued_a.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [issued_a.endpoint.trim_start_matches("https://")],
                        "locations": ["/admin"],
                    },
                }),
            )
            .await;
            assert_eq!(path_attack["reject"], true);

            // Work connection must match the active authenticated run.
            let work = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewWorkConn",
                    "content": {
                        "user": {
                            "user": issued_a.proxy_name,
                            "metas": {"xgrass_credential": issued_a.credential},
                            "run_id": run_id,
                        },
                        "run_id": run_id,
                    },
                }),
            )
            .await;
            assert_eq!(work["reject"], false);
            let stale_work = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewWorkConn",
                    "content": {
                        "user": {
                            "user": issued_a.proxy_name,
                            "metas": {"xgrass_credential": issued_a.credential},
                            "run_id": "other-run",
                        },
                        "run_id": "other-run",
                    },
                }),
            )
            .await;
            assert_eq!(stale_work["reject"], true);

            // Old top-level/string NewProxy shape and unexpected ops reject.
            let legacy_shape = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": issued_a.proxy_name,
                        "proxy_name": issued_a.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [issued_a.endpoint.trim_start_matches("https://")],
                    },
                }),
            )
            .await;
            assert_eq!(legacy_shape["reject"], true);
            let unknown_op =
                handle_frp_plugin(&store, &config, &json!({"op": "Explode", "content": {}})).await;
            assert_eq!(unknown_op["reject"], true);
            let malformed =
                handle_frp_plugin(&store, &config, &json!({"op": "Login", "content": "x"})).await;
            assert_eq!(malformed["reject"], true);

            // Readiness requires a matching authenticated probe challenge.
            let target = store
                .frp_probe_targets(&config)
                .await
                .unwrap()
                .into_iter()
                .find(|target| target.harness_id == "h_frp_a")
                .unwrap();
            store
                .frp_record_probe(
                    &target.harness_id,
                    &target.proxy_name,
                    &target.domain,
                    &target.probe_challenge,
                    false,
                    Some("timeout"),
                    &config,
                )
                .await
                .unwrap();
            assert!(store
                .frp_route_active(&target.domain, &config)
                .await
                .unwrap()
                .is_none());
            store
                .frp_record_probe(
                    &target.harness_id,
                    &target.proxy_name,
                    &target.domain,
                    &target.probe_challenge,
                    true,
                    None,
                    &config,
                )
                .await
                .unwrap();
            assert!(store
                .frp_route_active(&target.domain, &config)
                .await
                .unwrap()
                .is_some());
            let harness_id = harness_a.id.clone();
            let key = store
                .sync_harness_with_frp(
                    &harness_a,
                    &harness_id,
                    "Node",
                    2,
                    &[SyncKeyInput {
                        id: "key_1".into(),
                        name: "Default".into(),
                        token: Some(format!("xg_{harness_id}")),
                        revoked_at: None,
                    }],
                    &crate::store::FrpSyncState {
                        protocol: Some(FRP_PROTOCOL.into()),
                        local_enabled: true,
                    },
                )
                .await
                .unwrap();
            let _ = key;
            // Claim the key so it shows up for an account.
            let user = store.create_user("frp@example.com", "hash").await.unwrap();
            store
                .claim_key(&user.id, &format!("xg_{harness_id}"))
                .await
                .unwrap();
            let listed = store.list_user_keys(&user.id).await.unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].frp_endpoint.as_deref(),
                Some(issued_a.endpoint.as_str())
            );
            assert_eq!(listed[0].frp_status.as_deref(), Some("ready"));

            // Revocation blocks the known domain immediately.
            store.revoke_frp("h_frp_a").await.unwrap();
            assert!(store
                .frp_route_active(&target.domain, &config)
                .await
                .unwrap()
                .is_none());
            assert!(store
                .frp_cert_allowed(&target.domain, &config)
                .await
                .unwrap()
                .is_none());
            let after_revoke = store.list_user_keys(&user.id).await.unwrap();
            assert_eq!(after_revoke[0].frp_endpoint, None);
            assert_eq!(after_revoke[0].frp_status.as_deref(), Some("revoked"));
            let revoked_login = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "Login",
                    "content": login_content_with_metas(&issued_a.proxy_name, &issued_a.credential),
                }),
            )
            .await;
            assert_eq!(revoked_login["reject"], true);

            // Disabled FRP returns no issued endpoint and clears stored endpoints.
            let disabled = FrpServerConfig::default();
            assert!(store
                .issue_frp("h_frp_b", &disabled)
                .await
                .unwrap()
                .is_none());
        })
        .await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "requires isolated MySQL 8.4"]
    async fn mysql_frp_collisions_require_local_opt_in_pilot_and_rotation() {
        with_mysql_database(|db| async move {
            let temp = tempfile::tempdir().unwrap();
            let store = open_store(&db, &temp.path().join("data")).await;
            let config = test_config(&[
                "h_abcdefghijklmnopqrstuvwx",
                "h_abcdefghijklmnopqrstuvwx_extra",
                "h_frp_c",
            ]);
            // Sanitisation/truncation collision: both derive the same base label.
            let (first, _) = enroll(&store, "h_abcdefghijklmnopqrstuvwx").await;
            let (second, _) = enroll(&store, "h_abcdefghijklmnopqrstuvwx_extra").await;
            sync_node(&store, &first, true).await;
            sync_node(&store, &second, true).await;
            let issued_first = store.issue_frp(&first.id, &config).await.unwrap().unwrap();
            let issued_second = store.issue_frp(&second.id, &config).await.unwrap().unwrap();
            assert_ne!(issued_first.proxy_name, issued_second.proxy_name);
            assert_ne!(issued_first.endpoint, issued_second.endpoint);
            for issued in [&issued_first, &issued_second] {
                let label = issued
                    .endpoint
                    .trim_start_matches("https://")
                    .split('.')
                    .next()
                    .unwrap();
                assert!(is_valid_dns_label(label), "{label}");
                assert_eq!(label, issued.proxy_name);
            }
            // Legacy uppercase proxy names are replaced by DNS-legal lowercase names.
            let (upper, _) = enroll(&store, "h_UPPER").await;
            sync_node(&store, &upper, true).await;
            let issued_upper = store.issue_frp(&upper.id, &config).await.unwrap().unwrap();
            assert_eq!(issued_upper.proxy_name, "xgrass-upper");

            // Local opt-in is required: registered but not opted-in gets nothing.
            let (third, _) = enroll(&store, "h_frp_c").await;
            sync_node(&store, &third, false).await;
            assert!(store.issue_frp("h_frp_c", &config).await.unwrap().is_none());

            // Pilot allow-list is required even with local opt-in.
            let non_pilot = test_config(&["h_abcdefghijklmnopqrstuvwx"]);
            sync_node(&store, &third, true).await;
            assert!(store
                .issue_frp("h_frp_c", &non_pilot)
                .await
                .unwrap()
                .is_none());

            // Reuse keeps the same credential until the renewal window; an
            // expired credential rotates and invalidates the old one.
            sync_node(&store, &first, true).await;
            let reused = store.issue_frp(&first.id, &config).await.unwrap().unwrap();
            assert_eq!(reused.credential, issued_first.credential);
            assert_eq!(reused.expires_at, issued_first.expires_at);
            let admin = db.admin_pool().await.unwrap();
            let table = format!("`{}`.harness_frp", db.name());
            sqlx::query(&format!(
                "UPDATE {table} SET expires_at = ? WHERE harness_id = ?"
            ))
            .bind("2000-01-01T00:00:00Z")
            .bind(&first.id)
            .execute(&admin)
            .await
            .unwrap();
            let rotated = store.issue_frp(&first.id, &config).await.unwrap().unwrap();
            assert_ne!(rotated.credential, issued_first.credential);
            assert_eq!(rotated.proxy_name, issued_first.proxy_name);
            assert!(store
                .frp_login_allowed(&rotated.proxy_name, &rotated.credential)
                .await
                .unwrap());
            assert!(!store
                .frp_login_allowed(&issued_first.proxy_name, &issued_first.credential)
                .await
                .unwrap());
            admin.close().await;

            // A failing plugin query must reject Login/NewProxy authorization.
            let admin = db.admin_pool().await.unwrap();
            sqlx::query(&format!("DROP TABLE `{}`.harness_frp", db.name()))
                .execute(&admin)
                .await
                .unwrap();
            admin.close().await;
            let login_after_error = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "Login",
                    "content": login_content_with_metas(&rotated.proxy_name, &rotated.credential),
                }),
            )
            .await;
            assert_eq!(login_after_error["reject"], true);
            let proxy_after_error = handle_frp_plugin(
                &store,
                &config,
                &json!({
                    "op": "NewProxy",
                    "content": {
                        "user": {
                            "user": rotated.proxy_name,
                            "metas": {"xgrass_credential": rotated.credential},
                            "run_id": "r",
                        },
                        "proxy_name": rotated.proxy_name,
                        "proxy_type": "http",
                        "custom_domains": [rotated.endpoint.trim_start_matches("https://")],
                    },
                }),
            )
            .await;
            assert_eq!(proxy_after_error["reject"], true);
        })
        .await;
    }
}
