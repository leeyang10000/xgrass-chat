//! mDNS publication for LAN discovery. Published only after a public LAN bind
//! with TLS is listening. TXT records carry only `id`, `name`, `ver`; discovery
//! is a hint and never a trust decision.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use mdns_sd::{ServiceDaemon, ServiceInfo};

use crate::lan::local_lan_ipv4s;

pub const SERVICE_TYPE: &str = "_xgrass-harness._tcp.local.";

pub struct MdnsPublisher {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsPublisher {
    pub fn stop(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

impl Drop for MdnsPublisher {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
    }
}

/// IPv4 addresses phones can use after NSD resolve. Loopback, unspecified,
/// multicast and link-local are never advertised.
pub fn usable_mdns_ipv4(ip: IpAddr) -> Option<Ipv4Addr> {
    match ip {
        IpAddr::V4(v4)
            if !v4.is_loopback()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_broadcast() =>
        {
            Some(v4)
        }
        _ => None,
    }
}

/// Seed addresses for the mDNS A records: current LAN IPv4s plus an optional
/// non-loopback hint from the caller. Empty means do not publish.
pub fn mdns_advertise_ipv4s(hint: Option<IpAddr>) -> Vec<Ipv4Addr> {
    let mut out = local_lan_ipv4s();
    if let Some(ip) = hint.and_then(usable_mdns_ipv4) {
        if !out.contains(&ip) {
            out.insert(0, ip);
        }
    }
    out
}

/// TXT records are hints only; `id` is always the persisted harness_id that
/// `/api/meta` also returns as `harness_id`.
pub fn service_txt_records(harness_id: &str, name: &str) -> HashMap<String, String> {
    let mut properties = HashMap::new();
    properties.insert("id".to_string(), harness_id.to_string());
    properties.insert("name".to_string(), name.to_string());
    properties.insert("ver".to_string(), env!("CARGO_PKG_VERSION").to_string());
    properties
}

pub fn publish(
    harness_id: &str,
    name: &str,
    port: u16,
    address: IpAddr,
) -> Result<MdnsPublisher, String> {
    let ips = mdns_advertise_ipv4s(Some(address));
    if ips.is_empty() {
        return Err(
            "no LAN IPv4 to advertise; mDNS will not publish loopback or link-local addresses"
                .into(),
        );
    }
    let daemon = ServiceDaemon::new().map_err(|error| format!("start mDNS daemon: {error}"))?;
    let short = harness_id
        .strip_prefix("h_")
        .unwrap_or(harness_id)
        .chars()
        .take(12)
        .collect::<String>();
    let instance = format!("xgrass-{short}");
    let host = format!("xgrass-{short}.local.");
    let properties = service_txt_records(harness_id, name);
    let ip_list: Vec<String> = ips.iter().map(ToString::to_string).collect();
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host,
        ip_list.join(",").as_str(),
        port,
        Some(properties),
    )
    .map_err(|error| format!("build mDNS service: {error}"))?
    .enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon
        .register(info)
        .map_err(|error| format!("register mDNS service: {error}"))?;
    Ok(MdnsPublisher { daemon, fullname })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usable_mdns_ipv4_rejects_loopback_and_unusable() {
        assert_eq!(
            usable_mdns_ipv4(IpAddr::from([192, 168, 1, 8])),
            Some(Ipv4Addr::new(192, 168, 1, 8))
        );
        assert_eq!(
            usable_mdns_ipv4(IpAddr::from([10, 0, 0, 5])),
            Some(Ipv4Addr::new(10, 0, 0, 5))
        );
        assert_eq!(usable_mdns_ipv4(IpAddr::from([127, 0, 0, 1])), None);
        assert_eq!(usable_mdns_ipv4(IpAddr::from([0, 0, 0, 0])), None);
        assert_eq!(usable_mdns_ipv4(IpAddr::from([169, 254, 1, 1])), None);
        assert_eq!(usable_mdns_ipv4(IpAddr::from([224, 0, 0, 251])), None);
        assert_eq!(usable_mdns_ipv4(IpAddr::from([255, 255, 255, 255])), None);
        assert_eq!(
            usable_mdns_ipv4(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)),
            None
        );
    }

    #[test]
    fn mdns_advertise_ipv4s_never_includes_loopback_hint() {
        let ips = mdns_advertise_ipv4s(Some(IpAddr::from([127, 0, 0, 1])));
        assert!(
            ips.iter()
                .all(|ip| usable_mdns_ipv4(IpAddr::V4(*ip)).is_some()),
            "advertised {ips:?}"
        );
        assert!(!ips.contains(&Ipv4Addr::LOCALHOST));
        assert!(!ips.contains(&Ipv4Addr::UNSPECIFIED));
    }

    #[test]
    fn mdns_advertise_ipv4s_keeps_lan_hint_first() {
        let hint = Ipv4Addr::new(10, 20, 30, 40);
        let ips = mdns_advertise_ipv4s(Some(IpAddr::V4(hint)));
        assert_eq!(ips.first().copied(), Some(hint));
        assert!(!ips.contains(&Ipv4Addr::LOCALHOST));
    }

    #[test]
    fn txt_records_use_persisted_harness_id_and_android_contract_keys() {
        let records = service_txt_records("h_01JTEST", "Office");
        assert_eq!(records.get("id").map(String::as_str), Some("h_01JTEST"));
        assert_eq!(records.get("name").map(String::as_str), Some("Office"));
        assert!(records.contains_key("ver"));
        // Android reads TXT `id` and compares it with /api/meta `harness_id`.
        assert_eq!(records.len(), 3);
    }

    #[test]
    fn publish_rejects_when_no_lan_ipv4_and_hint_is_loopback() {
        if !local_lan_ipv4s().is_empty() {
            return;
        }
        let error = publish("h_test", "Office", 3443, IpAddr::from([127, 0, 0, 1]))
            .err()
            .expect("loopback-only publish must fail");
        assert!(error.contains("no LAN IPv4"), "{error}");
    }
}
