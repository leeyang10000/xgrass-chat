//! Self-signed LAN TLS certificate generation for the desktop sidecar.
//!
//! Files live under the per-user app config directory (`lan-tls/cert.pem` and
//! `lan-tls/key.pem`). The certificate covers `localhost`, `127.0.0.1` and all
//! current non-loopback IPv4 addresses; when the machine's LAN IP changes the
//! certificate is re-issued so real phones can verify the hostname.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use chrono::Datelike as _;
use rcgen::{CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SanType};

pub const LAN_CERT_DIR: &str = "lan-tls";
pub const LAN_CERT_FILE: &str = "cert.pem";
pub const LAN_KEY_FILE: &str = "key.pem";
/// ~27 months, matching common self-signed LAN certificate lifetimes.
pub const CERT_VALID_DAYS: i64 = 825;

pub fn current_lan_ipv4s() -> Vec<std::net::Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() {
                continue;
            }
            if let IpAddr::V4(ip) = iface.ip() {
                if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                    if !out.contains(&ip) {
                        out.push(ip);
                    }
                }
            }
        }
    }
    out
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CertCoverage {
    pub dns_names: Vec<String>,
    pub ip_addresses: Vec<IpAddr>,
}

impl CertCoverage {
    pub fn has_dns(&self, name: &str) -> bool {
        self.dns_names.iter().any(|item| item == name)
    }

    pub fn has_ip(&self, ip: IpAddr) -> bool {
        self.ip_addresses.iter().any(|item| *item == ip)
    }
}

/// Parse an existing PEM certificate and report the SANs rcgen understands.
pub fn certificate_coverage(cert_pem: &str) -> Option<CertCoverage> {
    let params = CertificateParams::from_ca_cert_pem(cert_pem).ok()?;
    let mut coverage = CertCoverage::default();
    for san in params.subject_alt_names {
        match san {
            SanType::DnsName(name) => coverage.dns_names.push(name.to_string()),
            SanType::IpAddress(ip) => coverage.ip_addresses.push(ip),
            _ => {}
        }
    }
    Some(coverage)
}

pub fn coverage_covers_current_network(
    coverage: &CertCoverage,
    lan_ips: &[std::net::Ipv4Addr],
) -> bool {
    coverage.has_dns("localhost")
        && coverage.has_ip(IpAddr::from([127, 0, 0, 1]))
        && lan_ips
            .iter()
            .all(|ip| coverage.has_ip(IpAddr::V4(*ip)))
}

fn age_ymd(days: i64) -> (i32, u8, u8) {
    let stamp = chrono::Utc::now() + chrono::Duration::days(days);
    (stamp.year(), stamp.month() as u8, stamp.day() as u8)
}

fn generate_certificate(lan_ips: &[std::net::Ipv4Addr]) -> Result<(String, String), String> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    for ip in lan_ips {
        names.push(ip.to_string());
    }
    let mut params = CertificateParams::new(names)
        .map_err(|error| format!("build LAN certificate params: {error}"))?;
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, "xgrass-lan");
    params.distinguished_name = name;
    params.is_ca = IsCa::NoCa;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let (before_y, before_m, before_d) = age_ymd(-1);
    let (after_y, after_m, after_d) = age_ymd(CERT_VALID_DAYS);
    params.not_before = rcgen::date_time_ymd(before_y, before_m, before_d);
    params.not_after = rcgen::date_time_ymd(after_y, after_m, after_d);
    let key_pair = KeyPair::generate().map_err(|error| format!("generate LAN TLS key: {error}"))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|error| format!("sign LAN TLS certificate: {error}"))?;
    Ok((cert.pem(), key_pair.serialize_pem()))
}

fn restrict_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("restrict LAN TLS dir permissions: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn restrict_key(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("restrict LAN TLS key permissions: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn write_atomic(path: &Path, content: &str, private: bool) -> Result<(), String> {
    let temp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    std::fs::write(&temp, content).map_err(|error| format!("write {}: {error}", path.display()))?;
    if private {
        restrict_key(&temp)?;
    }
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(format!("install {}: {error}", path.display()))
        }
    }
}

/// Ensure `dir/cert.pem` + `dir/key.pem` exist and cover the current LAN IPs.
/// Re-issues the pair when files are missing/corrupt or the SAN is stale.
pub fn ensure_lan_tls(
    dir: &Path,
    lan_ips: &[std::net::Ipv4Addr],
) -> Result<(PathBuf, PathBuf), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("create LAN TLS dir {}: {error}", dir.display()))?;
    restrict_dir(dir)?;
    let cert_path = dir.join(LAN_CERT_FILE);
    let key_path = dir.join(LAN_KEY_FILE);
    if cert_path.is_file() && key_path.is_file() {
        if let Ok(existing) = std::fs::read_to_string(&cert_path) {
            if let Some(coverage) = certificate_coverage(&existing) {
                if coverage_covers_current_network(&coverage, lan_ips) {
                    return Ok((cert_path, key_path));
                }
            }
        }
    }
    let (cert_pem, key_pem) = generate_certificate(lan_ips)?;
    write_atomic(&cert_path, &cert_pem, false)?;
    write_atomic(&key_path, &key_pem, true)?;
    Ok((cert_path, key_path))
}

pub fn app_lan_tls_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager as _;
    app.path()
        .app_config_dir()
        .map(|dir| dir.join(LAN_CERT_DIR))
        .map_err(|error| format!("resolve app config dir for LAN TLS: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-lan-cert-{name}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn generated_certificate_includes_lan_ip_san_and_cn() {
        let dir = temp_dir("san");
        let ip = std::net::Ipv4Addr::new(192, 168, 10, 25);
        let (cert, key) = ensure_lan_tls(&dir, &[ip]).unwrap();
        assert!(cert.is_file());
        assert!(key.is_file());
        let pem = std::fs::read_to_string(&cert).unwrap();
        let coverage = certificate_coverage(&pem).unwrap();
        assert!(coverage.has_dns("localhost"));
        assert!(coverage.has_ip(IpAddr::from([127, 0, 0, 1])));
        assert!(coverage.has_ip(IpAddr::V4(ip)));
        let params = CertificateParams::from_ca_cert_pem(&pem).unwrap();
        match params.distinguished_name.get(&DnType::CommonName) {
            Some(rcgen::DnValue::Utf8String(value)) => assert_eq!(value, "xgrass-lan"),
            other => panic!("unexpected CN: {other:?}"),
        }
        let key_pem = std::fs::read_to_string(&key).unwrap();
        assert!(key_pem.contains("PRIVATE KEY"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_certificate_is_reissued_when_lan_ip_changes() {
        let dir = temp_dir("resign");
        let first = std::net::Ipv4Addr::new(192, 168, 10, 25);
        let second = std::net::Ipv4Addr::new(192, 168, 10, 99);
        let (cert_path, key_path) = ensure_lan_tls(&dir, &[first]).unwrap();
        let first_key = std::fs::read_to_string(&key_path).unwrap();
        // Same IP keeps the existing pair.
        let (same_cert, _) = ensure_lan_tls(&dir, &[first]).unwrap();
        assert_eq!(same_cert, cert_path);
        assert_eq!(std::fs::read_to_string(&key_path).unwrap(), first_key);
        // New LAN IP forces a re-issue that includes the new address.
        let _ = ensure_lan_tls(&dir, &[first, second]).unwrap();
        let pem = std::fs::read_to_string(&cert_path).unwrap();
        let coverage = certificate_coverage(&pem).unwrap();
        assert!(coverage.has_ip(IpAddr::V4(second)));
        assert_ne!(std::fs::read_to_string(&key_path).unwrap(), first_key);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
