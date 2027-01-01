//! Self-signed TLS certificates for embedded local and LAN listeners.
//!
//! Local (`https://127.0.0.1:<port>`) and LAN listeners use separate
//! certificate files so rotating the LAN certificate/addresses never disturbs
//! the local SSE connection.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use chrono::Datelike as _;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair,
    KeyUsagePurpose, SanType,
};
use sha2::{Digest, Sha256};

pub const LAN_CERT_DIR: &str = "lan-tls";
pub const LOCAL_CERT_DIR: &str = "local-tls";
pub const LAN_CERT_FILE: &str = "cert.pem";
pub const LAN_KEY_FILE: &str = "key.pem";
/// ~27 months, matching common self-signed LAN certificate lifetimes.
pub const CERT_VALID_DAYS: i64 = 825;

pub fn current_lan_ipv4s() -> Vec<Ipv4Addr> {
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

pub fn coverage_covers_network(
    coverage: &CertCoverage,
    lan_ips: &[Ipv4Addr],
    include_loopback: bool,
) -> bool {
    if include_loopback
        && (!coverage.has_dns("localhost") || !coverage.has_ip(IpAddr::from([127, 0, 0, 1])))
    {
        return false;
    }
    if !include_loopback
        && (!coverage.has_dns("localhost") || !coverage.has_ip(IpAddr::from([127, 0, 0, 1])))
    {
        return false;
    }
    lan_ips.iter().all(|ip| coverage.has_ip(IpAddr::V4(*ip)))
}

fn age_ymd(days: i64) -> (i32, u8, u8) {
    let stamp = chrono::Utc::now() + chrono::Duration::days(days);
    (stamp.year(), stamp.month() as u8, stamp.day() as u8)
}

fn generate_certificate(lan_ips: &[Ipv4Addr]) -> Result<(String, String), String> {
    let mut names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    for ip in lan_ips {
        names.push(ip.to_string());
    }
    let mut params = CertificateParams::new(names)
        .map_err(|error| format!("build TLS certificate params: {error}"))?;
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
    let key_pair = KeyPair::generate().map_err(|error| format!("generate TLS key: {error}"))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|error| format!("sign TLS certificate: {error}"))?;
    Ok((cert.pem(), key_pair.serialize_pem()))
}

fn restrict_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| format!("restrict TLS dir permissions: {error}"))?;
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
            .map_err(|error| format!("restrict TLS key permissions: {error}"))?;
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

/// Ensure `dir/cert.pem` + `dir/key.pem` exist and cover the requested LAN IPs
/// (always including localhost and 127.0.0.1). Re-issues on missing/corrupt or
/// stale SAN coverage.
pub fn ensure_lan_tls(dir: &Path, lan_ips: &[Ipv4Addr]) -> Result<(PathBuf, PathBuf), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("create TLS dir {}: {error}", dir.display()))?;
    restrict_dir(dir)?;
    let cert_path = dir.join(LAN_CERT_FILE);
    let key_path = dir.join(LAN_KEY_FILE);
    if cert_path.is_file() && key_path.is_file() {
        if let Ok(existing) = std::fs::read_to_string(&cert_path) {
            if let Some(coverage) = certificate_coverage(&existing) {
                if coverage_covers_network(&coverage, lan_ips, true) {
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

/// Ensure a loopback-only certificate at `dir` (SAN: localhost, 127.0.0.1).
pub fn ensure_local_tls(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    ensure_lan_tls(dir, &[])
}

/// Hex-encoded SHA-256 fingerprint of the certificate DER bytes.
pub fn certificate_fingerprint(cert_path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(cert_path)
        .map_err(|error| format!("read certificate {}: {error}", cert_path.display()))?;
    Ok(certificate_fingerprint_pem(&bytes))
}

pub fn certificate_fingerprint_pem(pem: &[u8]) -> String {
    let text = String::from_utf8_lossy(pem);
    let mut der = Vec::new();
    let mut in_body = false;
    for line in text.lines() {
        let line = line.trim();
        if line.contains("BEGIN CERTIFICATE") {
            in_body = true;
            continue;
        }
        if line.contains("END CERTIFICATE") {
            break;
        }
        if in_body {
            der.extend(
                base64::engine::general_purpose::STANDARD
                    .decode(line)
                    .unwrap_or_default(),
            );
        }
    }
    let data = if der.is_empty() { pem } else { &der };
    let digest = Sha256::digest(data);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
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
        let ip = Ipv4Addr::new(192, 168, 10, 25);
        let (cert, key) = ensure_lan_tls(&dir, &[ip]).unwrap();
        let pem = std::fs::read_to_string(&cert).unwrap();
        let coverage = certificate_coverage(&pem).unwrap();
        assert!(coverage.has_dns("localhost"));
        assert!(coverage.has_ip(IpAddr::from([127, 0, 0, 1])));
        assert!(coverage.has_ip(IpAddr::V4(ip)));
        assert!(std::fs::read_to_string(&key)
            .unwrap()
            .contains("PRIVATE KEY"));
        assert_eq!(certificate_fingerprint(&cert).unwrap().len(), 64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_certificate_is_reissued_when_lan_ip_changes() {
        let dir = temp_dir("resign");
        let first = Ipv4Addr::new(192, 168, 10, 25);
        let second = Ipv4Addr::new(192, 168, 10, 99);
        let (cert_path, key_path) = ensure_lan_tls(&dir, &[first]).unwrap();
        let first_key = std::fs::read_to_string(&key_path).unwrap();
        let _ = ensure_lan_tls(&dir, &[first]).unwrap();
        assert_eq!(std::fs::read_to_string(&key_path).unwrap(), first_key);
        let _ = ensure_lan_tls(&dir, &[first, second]).unwrap();
        let pem = std::fs::read_to_string(&cert_path).unwrap();
        assert!(certificate_coverage(&pem)
            .unwrap()
            .has_ip(IpAddr::V4(second)));
        assert_ne!(std::fs::read_to_string(&key_path).unwrap(), first_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_certificate_is_separate_from_lan_certificate() {
        let dir = temp_dir("local");
        let local = ensure_local_tls(&dir.join("local-tls")).unwrap();
        let lan = ensure_lan_tls(&dir.join("lan-tls"), &[Ipv4Addr::new(10, 0, 0, 5)]).unwrap();
        assert_ne!(local.0, lan.0);
        let local_pem = std::fs::read_to_string(&local.0).unwrap();
        let coverage = certificate_coverage(&local_pem).unwrap();
        assert!(coverage.has_ip(IpAddr::from([127, 0, 0, 1])));
        assert!(!coverage.has_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
