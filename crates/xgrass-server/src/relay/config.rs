//! Relay server configuration resolved from environment variables for
//! infrastructure (bind, origins, budgets). The live master switch and
//! optional pilot allow-list are admin-controlled at runtime and default on.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use xgrass_relay_protocol::limits::*;

#[derive(Debug, Clone)]
pub struct RelayConfig {
    pub enabled: bool,
    pub pilot_nodes: Vec<String>,
    pub node_domain_suffix: String,
    pub web_origin: String,
    pub ingress_bind: SocketAddr,
    pub trusted_ingress_cidrs: Vec<String>,
    pub max_active_per_node: usize,
    pub max_long_per_node: usize,
    pub reserved_short_slots: usize,
    pub max_pending_per_node: usize,
    pub max_active_global: usize,
    pub max_pending_global: usize,
    pub open_timeout_ms: u64,
    pub first_response_ms: u64,
    pub heartbeat_ms: u64,
    pub heartbeat_timeout_ms: u64,
    pub policy_revalidate_secs: u64,
    pub access_ttl_secs: i64,
    pub access_renew_after_secs: i64,
    pub usage_flush_secs: u64,
    pub usage_retention_days: i64,
    pub audit_retention_days: i64,
}

/// Live authorization overlay: admin can change this without restarting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayRuntimePolicy {
    pub enabled: bool,
    pub pilot_nodes: Vec<String>,
}

impl RelayRuntimePolicy {
    pub fn from_config(config: &RelayConfig) -> Self {
        Self {
            enabled: config.enabled,
            pilot_nodes: config.pilot_nodes.clone(),
        }
    }

    pub fn allows(&self, harness_id: &str) -> bool {
        if self.pilot_nodes.is_empty() {
            return true;
        }
        self.pilot_nodes.iter().any(|item| item == harness_id)
    }
}

pub fn validate_pilot_nodes(nodes: &[String]) -> Result<(), String> {
    for id in nodes {
        if id.len() < 3
            || id.len() > 128
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("pilot_nodes contains an invalid harness id".into());
        }
    }
    Ok(())
}

fn env_trimmed(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_bool_or(name: &str, default: bool) -> bool {
    env_trimmed(name)
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    env_trimmed(name)
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

fn env_i64(name: &str, default: i64) -> i64 {
    env_trimmed(name)
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

fn env_usize(name: &str, default: usize) -> usize {
    env_trimmed(name)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

impl RelayConfig {
    pub fn from_env() -> Self {
        let pilot_nodes = env_trimmed("XGRASS_RELAY_PILOT_NODES")
            .map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let ingress_bind = env_trimmed("XGRASS_RELAY_INGRESS_BIND")
            .and_then(|value| value.parse::<SocketAddr>().ok())
            .unwrap_or_else(|| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 3101));
        let trusted = env_trimmed("XGRASS_RELAY_INGRESS_TRUSTED_CIDRS")
            .map(|value| {
                value
                    .split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| {
                vec![
                    "127.0.0.1/32".to_string(),
                    "::1/128".to_string(),
                    "172.16.0.0/12".to_string(),
                ]
            });
        Self {
            enabled: env_bool_or("XGRASS_RELAY_ENABLED", true),
            pilot_nodes,
            node_domain_suffix: env_trimmed("XGRASS_RELAY_NODE_DOMAIN_SUFFIX")
                .unwrap_or_else(|| "chat-nodes.example.com".to_string())
                .trim_matches('.')
                .to_ascii_lowercase(),
            web_origin: env_trimmed("XGRASS_RELAY_WEB_ORIGIN")
                .unwrap_or_else(|| "https://chat.example.com".to_string())
                .trim_end_matches('/')
                .to_string(),
            ingress_bind,
            trusted_ingress_cidrs: trusted,
            max_active_per_node: env_usize(
                "XGRASS_RELAY_MAX_ACTIVE_PER_NODE",
                DEFAULT_MAX_ACTIVE_PER_NODE,
            ),
            max_long_per_node: env_usize(
                "XGRASS_RELAY_MAX_LONG_PER_NODE",
                DEFAULT_MAX_LONG_STREAMS_PER_NODE,
            ),
            reserved_short_slots: env_usize(
                "XGRASS_RELAY_RESERVED_SHORT_SLOTS",
                DEFAULT_RESERVED_SHORT_SLOTS,
            ),
            max_pending_per_node: env_usize(
                "XGRASS_RELAY_MAX_PENDING_PER_NODE",
                DEFAULT_MAX_PENDING_PER_NODE,
            ),
            max_active_global: env_usize(
                "XGRASS_RELAY_MAX_ACTIVE_GLOBAL",
                DEFAULT_MAX_ACTIVE_GLOBAL,
            ),
            max_pending_global: env_usize(
                "XGRASS_RELAY_MAX_PENDING_GLOBAL",
                DEFAULT_MAX_PENDING_GLOBAL,
            ),
            open_timeout_ms: env_u64("XGRASS_RELAY_OPEN_TIMEOUT_MS", DEFAULT_OPEN_TIMEOUT_MS),
            first_response_ms: env_u64("XGRASS_RELAY_FIRST_RESPONSE_MS", DEFAULT_FIRST_RESPONSE_MS),
            heartbeat_ms: env_u64("XGRASS_RELAY_HEARTBEAT_MS", DEFAULT_HEARTBEAT_MS).max(1000),
            heartbeat_timeout_ms: env_u64(
                "XGRASS_RELAY_HEARTBEAT_TIMEOUT_MS",
                DEFAULT_HEARTBEAT_TIMEOUT_MS,
            )
            .max(3000),
            policy_revalidate_secs: env_u64(
                "XGRASS_RELAY_POLICY_REVALIDATE_SECS",
                POLICY_REVALIDATE_INTERVAL_SECS,
            ),
            access_ttl_secs: env_i64("XGRASS_RELAY_ACCESS_TTL_SECS", 300),
            access_renew_after_secs: env_i64("XGRASS_RELAY_ACCESS_RENEW_AFTER_SECS", 240),
            usage_flush_secs: env_u64("XGRASS_RELAY_USAGE_FLUSH_SECS", 10),
            usage_retention_days: env_i64("XGRASS_RELAY_USAGE_RETENTION_DAYS", 400),
            audit_retention_days: env_i64("XGRASS_RELAY_AUDIT_RETENTION_DAYS", 365),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_pilot_nodes(&self.pilot_nodes)?;
        if !dns_suffix_valid(&self.node_domain_suffix) {
            return Err(
                "XGRASS_RELAY_NODE_DOMAIN_SUFFIX must be a valid lowercase DNS suffix without scheme, port or wildcard"
                    .into(),
            );
        }
        if !is_exact_https_origin(&self.web_origin) {
            return Err("XGRASS_RELAY_WEB_ORIGIN must be an exact https origin".into());
        }
        if self.heartbeat_timeout_ms <= self.heartbeat_ms {
            return Err("relay heartbeat timeout must exceed heartbeat interval".into());
        }
        if self.reserved_short_slots >= self.max_active_per_node {
            return Err("reserved short slots must be less than max active streams".into());
        }
        if self.max_long_per_node > self.max_active_per_node {
            return Err("max long streams cannot exceed max active streams".into());
        }
        if self.trusted_ingress_cidrs.is_empty() {
            return Err("XGRASS_RELAY_INGRESS_TRUSTED_CIDRS must not be empty".into());
        }
        Ok(())
    }

    pub fn pilot_allows(&self, harness_id: &str) -> bool {
        RelayRuntimePolicy::from_config(self).allows(harness_id)
    }

    pub fn public_origin_for_label(&self, label: &str) -> String {
        xgrass_relay_protocol::public_node_base(&self.node_domain_suffix, label)
    }
}

pub fn is_exact_https_origin(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.port().is_none()
        && parsed.path() == "/"
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        && parsed.host_str().is_some_and(|host| {
            host.contains('.')
                && !host.starts_with('.')
                && !host.ends_with('.')
                && host
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        })
}

pub fn dns_suffix_valid(raw: &str) -> bool {
    let suffix = raw.trim_matches('.');
    if suffix.is_empty() || suffix.len() > 200 || !suffix.contains('.') {
        return false;
    }
    suffix.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

pub fn label_valid(label: &str) -> bool {
    xgrass_relay_protocol::node_label_valid(label)
}

pub fn parse_cidr(raw: &str) -> Option<(u32, u8)> {
    let (ip, prefix) = raw.split_once('/')?;
    let ip: Ipv4Addr = ip.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    Some((u32::from(ip), prefix))
}

pub fn ip_in_cidrs(ip: IpAddr, cidrs: &[String]) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let target = u32::from(v4);
            cidrs.iter().any(|raw| {
                parse_cidr(raw).is_some_and(|(network, prefix)| {
                    let mask = if prefix == 0 {
                        0
                    } else {
                        u32::MAX << (32 - prefix)
                    };
                    target & mask == network & mask
                })
            })
        }
        IpAddr::V6(v6) => cidrs
            .iter()
            .any(|raw| raw == "::1/128" && v6 == std::net::Ipv6Addr::LOCALHOST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(enabled: bool, pilots: &[&str]) -> RelayConfig {
        RelayConfig {
            enabled,
            pilot_nodes: pilots.iter().map(|id| id.to_string()).collect(),
            node_domain_suffix: "nodes.example.com".to_string(),
            web_origin: "https://chat.example.com".to_string(),
            ingress_bind: "127.0.0.1:3101".parse().unwrap(),
            trusted_ingress_cidrs: vec!["127.0.0.1/32".into()],
            max_active_per_node: 32,
            max_long_per_node: 16,
            reserved_short_slots: 4,
            max_pending_per_node: 16,
            max_active_global: 256,
            max_pending_global: 128,
            open_timeout_ms: 10_000,
            first_response_ms: 30_000,
            heartbeat_ms: 15_000,
            heartbeat_timeout_ms: 45_000,
            policy_revalidate_secs: 5,
            access_ttl_secs: 300,
            access_renew_after_secs: 240,
            usage_flush_secs: 10,
            usage_retention_days: 400,
            audit_retention_days: 365,
        }
    }

    #[test]
    fn enabled_with_empty_pilot_allows_every_harness() {
        let config = test_config(true, &[]);
        assert!(config.validate().is_ok());
        assert!(config.pilot_allows("h_any"));
        assert!(config.pilot_allows("h_other"));
    }

    #[test]
    fn non_empty_pilot_is_an_exact_allowlist() {
        let config = test_config(true, &["h_a"]);
        assert!(config.validate().is_ok());
        assert!(config.pilot_allows("h_a"));
        assert!(!config.pilot_allows("h_b"));
        assert!(!config.pilot_allows(""));
    }

    #[test]
    fn invalid_pilot_ids_still_fail_validation() {
        for invalid in ["ab", "h bad", "h/bad", "h.bad"] {
            let config = test_config(true, &[invalid]);
            assert!(config.validate().is_err(), "{invalid}");
        }
        let too_long = "h".repeat(129);
        let config = test_config(true, &[&too_long]);
        assert!(config.validate().is_err());
    }

    #[test]
    fn disabled_relay_accepts_empty_pilot() {
        let config = test_config(false, &[]);
        assert!(config.validate().is_ok());
    }

    #[test]
    fn runtime_policy_empty_pilot_allows_every_harness() {
        let policy = RelayRuntimePolicy {
            enabled: true,
            pilot_nodes: Vec::new(),
        };
        assert!(policy.allows("h_any"));
        assert!(policy.enabled);
    }

    #[test]
    fn public_origin_for_label_is_the_shared_host_path_base() {
        let config = test_config(true, &[]);
        assert_eq!(
            config.public_origin_for_label("xgrass-abc"),
            "https://nodes.example.com/n/xgrass-abc"
        );
        assert_eq!(
            xgrass_relay_protocol::public_browser_origin(&config.node_domain_suffix),
            "https://nodes.example.com"
        );
    }
}
