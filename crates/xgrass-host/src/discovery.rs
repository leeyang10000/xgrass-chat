//! mDNS publication for LAN discovery. Published only after a public LAN bind
//! with TLS is listening. TXT records carry only `id`, `name`, `ver`; discovery
//! is a hint and never a trust decision.

use std::collections::HashMap;
use std::net::IpAddr;

use mdns_sd::{ServiceDaemon, ServiceInfo};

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

pub fn publish(
    harness_id: &str,
    name: &str,
    port: u16,
    address: IpAddr,
) -> Result<MdnsPublisher, String> {
    let daemon = ServiceDaemon::new().map_err(|error| format!("start mDNS daemon: {error}"))?;
    let short = harness_id
        .strip_prefix("h_")
        .unwrap_or(harness_id)
        .chars()
        .take(12)
        .collect::<String>();
    let instance = format!("xgrass-{short}");
    let host = format!("xgrass-{short}.local.");
    let mut properties = HashMap::new();
    properties.insert("id".to_string(), harness_id.to_string());
    properties.insert("name".to_string(), name.to_string());
    properties.insert("ver".to_string(), env!("CARGO_PKG_VERSION").to_string());
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host,
        address.to_string().as_str(),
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
