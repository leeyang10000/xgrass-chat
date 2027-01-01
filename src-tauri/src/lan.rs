//! LAN discovery (mDNS) and certificate verification for the Tauri shell.
//!
//! Discovery is only a candidate hint. TXT carries `id/name/ver`; a candidate
//! is never sent a node key until TLS certificate + hostname verification has
//! succeeded. Self-signed LAN nodes can be trusted per origin by pinning the
//! certificate PEM the user explicitly confirmed.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use serde::Serialize;

pub const SERVICE_TYPE: &str = "_xgrass-harness._tcp.local.";

#[derive(Debug, Clone, Serialize)]
pub struct LanCandidate {
    pub id: String,
    pub name: String,
    pub version: String,
    pub origin: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanVerifyResult {
    pub ok: bool,
    pub kind: String,
    pub message: String,
    /// Peer certificate chain PEM captured on a certificate failure so the
    /// UI can offer per-node pinning.
    pub certificate_pem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanProbeResult {
    pub ok: bool,
    pub status: u16,
    pub body: String,
    pub kind: String,
    pub message: String,
}

/// Prefer a routable IPv4 from mDNS. `.local` hostnames often resolve to
/// link-local IPv6 first; the node typically binds IPv4 only, so connecting
/// via hostname fails while `https://192.168.x.x:port` works.
fn preferred_lan_origin(
    hostname: &str,
    port: u16,
    ipv4s: impl IntoIterator<Item = Ipv4Addr>,
) -> String {
    let ip = ipv4s.into_iter().find(|ip| {
        !ip.is_loopback()
            && !ip.is_unspecified()
            && !ip.is_link_local()
            && !ip.is_multicast()
            && !ip.is_broadcast()
    });
    match ip {
        Some(ip) => format!("https://{ip}:{port}"),
        None => format!("https://{hostname}:{port}"),
    }
}

fn discover_blocking(timeout: Duration) -> Result<Vec<LanCandidate>, String> {
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|error| format!("start mDNS: {error}"))?;
    let receiver = daemon
        .browse(SERVICE_TYPE)
        .map_err(|error| format!("browse mDNS: {error}"))?;
    let deadline = Instant::now() + timeout;
    let mut found: HashMap<String, LanCandidate> = HashMap::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match receiver.recv_timeout(deadline - now) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) => {
                let properties = info.get_properties();
                let id = properties
                    .get_property_val_str("id")
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                let name = properties
                    .get_property_val_str("name")
                    .unwrap_or("Xgrass Node")
                    .to_string();
                let version = properties
                    .get_property_val_str("ver")
                    .unwrap_or("")
                    .to_string();
                let port = info.get_port();
                if port == 0 {
                    continue;
                }
                let hostname = info.get_hostname().trim_end_matches('.').to_string();
                if hostname.is_empty() {
                    continue;
                }
                let origin = preferred_lan_origin(&hostname, port, info.get_addresses_v4());
                found.entry(id.clone()).or_insert(LanCandidate {
                    id,
                    name,
                    version,
                    origin,
                });
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.stop_browse(SERVICE_TYPE);
    let _ = daemon.shutdown();
    Ok(found.into_values().collect())
}

#[tauri::command]
pub async fn lan_discover() -> Result<Vec<LanCandidate>, String> {
    tauri::async_runtime::spawn_blocking(|| discover_blocking(Duration::from_millis(3000)))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn certificate_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("certificate")
        || lower.contains("unknownissuer")
        || lower.contains("unknown issuer")
        || lower.contains("invalid peer")
        || lower.contains("bad signature")
        || lower.contains("not valid for name")
        || lower.contains("not trusted")
        || lower.contains("untrusted")
        || lower.contains("cert")
}

pub(crate) fn error_chain(error: &dyn std::error::Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut current = error.source();
    while let Some(source) = current {
        let text = source.to_string();
        if !text.is_empty() && !parts.iter().any(|part| part.contains(&text)) {
            parts.push(text);
        }
        current = source.source();
    }
    parts.join(": ")
}

fn split_pem_certificates(input: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut in_block = false;
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("-----BEGIN CERTIFICATE-----") {
            current.clear();
            in_block = true;
        }
        if in_block {
            current.push_str(trimmed);
            current.push('\n');
        }
        if trimmed.starts_with("-----END CERTIFICATE-----") {
            in_block = false;
            if !current.is_empty() {
                blocks.push(current.trim_end().to_string());
            }
        }
    }
    blocks
}

fn add_pem_certificates(
    mut builder: reqwest::ClientBuilder,
    bytes: &[u8],
) -> reqwest::ClientBuilder {
    let text = String::from_utf8_lossy(bytes);
    let blocks = split_pem_certificates(&text);
    if blocks.is_empty() {
        if let Ok(cert) = reqwest::Certificate::from_pem(bytes) {
            builder = builder.add_root_certificate(cert);
        }
        return builder;
    }
    for block in blocks {
        if let Ok(cert) = reqwest::Certificate::from_pem(block.as_bytes()) {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder
}

fn pem_to_ders(pem: &str) -> Vec<Vec<u8>> {
    use base64::Engine as _;
    split_pem_certificates(pem)
        .into_iter()
        .filter_map(|block| {
            let b64: String = block
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.contains("-----"))
                .collect();
            base64::engine::general_purpose::STANDARD.decode(b64).ok()
        })
        .filter(|der| !der.is_empty())
        .collect()
}

fn cert_is_pinned(
    end_entity: &[u8],
    intermediates: &[rustls::pki_types::CertificateDer<'_>],
    pins: &[Vec<u8>],
) -> bool {
    pins.iter().any(|pin| pin.as_slice() == end_entity)
        || intermediates
            .iter()
            .any(|cert| pins.iter().any(|pin| pin.as_slice() == cert.as_ref()))
}

fn ensure_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

fn supported_verify_schemes() -> Vec<rustls::SignatureScheme> {
    rustls::crypto::aws_lc_rs::default_provider()
        .signature_verification_algorithms
        .supported_schemes()
}

/// SSE over HTTP/2 holds the last DATA frame until the next write (the
/// harness 15s heartbeat), so the UI sits on "正在思考" after the answer
/// already arrived. Force HTTP/1.1 so each event is a flushed chunk.
fn http1_alpn() -> Vec<Vec<u8>> {
    vec![b"http/1.1".to_vec()]
}

fn apply_timeouts(
    mut builder: reqwest::ClientBuilder,
    timeout: Option<Duration>,
    connect_timeout: Duration,
) -> reqwest::ClientBuilder {
    builder = builder
        .no_proxy()
        .http1_only()
        .tcp_nodelay(true)
        .connect_timeout(connect_timeout)
        .redirect(reqwest::redirect::Policy::none());
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder
}

pub(crate) fn build_client(
    ca_pem: Option<&str>,
    timeout: Option<Duration>,
    connect_timeout: Duration,
) -> Result<reqwest::Client, String> {
    if let Some(pem) = ca_pem.map(str::trim).filter(|value| !value.is_empty()) {
        return build_pinned_client(pem, timeout, connect_timeout);
    }
    let mut builder = apply_timeouts(reqwest::Client::builder(), timeout, connect_timeout);
    if let Ok(path) = std::env::var("XGRASS_TRUSTED_CA") {
        let trimmed_path = path.trim();
        if !trimmed_path.is_empty() {
            if let Ok(bytes) = std::fs::read(trimmed_path) {
                builder = add_pem_certificates(builder, &bytes);
            }
        }
    }
    builder.build().map_err(|error| error.to_string())
}

fn build_pinned_client(
    ca_pem: &str,
    timeout: Option<Duration>,
    connect_timeout: Duration,
) -> Result<reqwest::Client, String> {
    ensure_crypto_provider();
    let pins = pem_to_ders(ca_pem);
    if pins.is_empty() {
        return Err("pinned certificate is empty".into());
    }
    let mut config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedCertVerifier { pins }))
        .with_no_client_auth();
    // `use_preconfigured_tls` keeps this rustls ALPN list; `http1_only()` on
    // the reqwest builder is not enough by itself.
    config.alpn_protocols = http1_alpn();
    apply_timeouts(
        reqwest::Client::builder().use_preconfigured_tls(config),
        timeout,
        connect_timeout,
    )
    .build()
    .map_err(|error| error.to_string())
}

/// Build a rustls connector that shares the same pinned-certificate and
/// trusted-CA rules as the HTTP client. `None` uses the default webpki roots
/// connector from tokio-tungstenite.
pub(crate) fn build_tls_connector(
    ca_pem: Option<&str>,
) -> Result<Option<tokio_tungstenite::Connector>, String> {
    let pinned = ca_pem.map(str::trim).filter(|value| !value.is_empty());
    let trusted_ca_env = std::env::var("XGRASS_TRUSTED_CA")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .and_then(|path| std::fs::read(path).ok());
    if pinned.is_none() && trusted_ca_env.is_none() {
        return Ok(None);
    }
    ensure_crypto_provider();
    let config = if let Some(pem) = pinned {
        let pins = pem_to_ders(pem);
        if pins.is_empty() {
            return Err("pinned certificate is empty".into());
        }
        rustls::ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedCertVerifier { pins }))
            .with_no_client_auth()
    } else {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(bytes) = trusted_ca_env.as_deref() {
            let text = String::from_utf8_lossy(bytes);
            for der in pem_to_ders(&text) {
                let _ = roots.add(rustls::pki_types::CertificateDer::from(der));
            }
        }
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth()
    };
    Ok(Some(tokio_tungstenite::Connector::Rustls(Arc::new(config))))
}

fn der_to_pem(der: &[u8]) -> String {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in encoded.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

#[derive(Debug)]
struct CaptureCertVerifier;

#[derive(Debug)]
struct PinnedCertVerifier {
    pins: Vec<Vec<u8>>,
}

fn accept_any_signature() -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error>
{
    Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
}

impl rustls::client::danger::ServerCertVerifier for CaptureCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        accept_any_signature()
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        accept_any_signature()
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        supported_verify_schemes()
    }
}

impl rustls::client::danger::ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if cert_is_pinned(end_entity.as_ref(), intermediates, &self.pins) {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        accept_any_signature()
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        accept_any_signature()
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        supported_verify_schemes()
    }
}

/// Fetch the peer certificate chain PEM without validating it. Only invoked
/// after a failed verification so the user can explicitly pin this node.
async fn fetch_peer_certificate_pem(parsed: &url::Url) -> Option<String> {
    ensure_crypto_provider();
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(CaptureCertVerifier))
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let server_name = rustls::pki_types::ServerName::try_from(host.clone()).ok()?;
    let host_for_connect = host.clone();
    let connect = async move {
        let tcp = tokio::net::TcpStream::connect((host_for_connect.as_str(), port)).await?;
        let stream = connector.connect(server_name, tcp).await?;
        let chain = stream.get_ref().1.peer_certificates().map(|certs| {
            certs
                .iter()
                .map(|cert| cert.as_ref().to_vec())
                .collect::<Vec<_>>()
        });
        Ok::<_, std::io::Error>(chain)
    };
    let chain = tokio::time::timeout(Duration::from_millis(2500), connect)
        .await
        .ok()?
        .ok()??;
    if chain.is_empty() {
        return None;
    }
    let mut pem = String::new();
    for der in chain {
        pem.push_str(&der_to_pem(&der));
    }
    Some(pem)
}

/// Verify TLS certificate + hostname for a LAN candidate WITHOUT sending any
/// node credential. Returns a structured error kind so callers surface cert
/// problems explicitly instead of silently falling back. `ca_pem` is the
/// per-origin pinned certificate configured by the user, if any.
#[tauri::command]
pub async fn lan_verify(origin: String, ca_pem: Option<String>) -> LanVerifyResult {
    let trimmed = origin.trim().trim_end_matches('/');
    let parsed = match url::Url::parse(trimmed) {
        Ok(parsed) if parsed.scheme() == "https" => parsed,
        Ok(_) => {
            return LanVerifyResult {
                ok: false,
                kind: "insecure".into(),
                message: "LAN 节点必须使用 HTTPS".into(),
                certificate_pem: None,
            }
        }
        Err(error) => {
            return LanVerifyResult {
                ok: false,
                kind: "invalid".into(),
                message: format!("节点地址无效: {error}"),
                certificate_pem: None,
            }
        }
    };
    let client = match build_client(
        ca_pem.as_deref(),
        Some(Duration::from_millis(1800)),
        Duration::from_millis(1200),
    ) {
        Ok(client) => client,
        Err(error) => {
            return LanVerifyResult {
                ok: false,
                kind: "internal".into(),
                message: error,
                certificate_pem: None,
            }
        }
    };
    match client.get(parsed.clone()).send().await {
        Ok(_response) => LanVerifyResult {
            ok: true,
            kind: "ok".into(),
            message: String::new(),
            certificate_pem: None,
        },
        Err(error) => {
            let message = error_chain(&error);
            let kind = if certificate_error(&message) {
                "certificate"
            } else {
                "unreachable"
            };
            let certificate_pem = if kind == "certificate" {
                fetch_peer_certificate_pem(&parsed).await
            } else {
                None
            };
            LanVerifyResult {
                ok: false,
                kind: kind.into(),
                message,
                certificate_pem,
            }
        }
    }
}

// ----------------------------------------------------------------- LAN relay
//
// WebView fetch enforces the OS trust store, so a pinned self-signed node
// still fails for normal API/SSE requests. A loopback HTTP relay applies the
// pinned CA in Rust and only forwards to origins present in `lan_trusted`.

static RELAY_ORIGIN: OnceLock<String> = OnceLock::new();

fn pinned_ca_for(app: &tauri::AppHandle, origin: &str) -> Option<String> {
    let raw = crate::desktop_prefs::get_pref(app, "lan_trusted")?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let map = value.as_object()?;
    map.get(origin)
        .and_then(|pem| pem.as_str())
        .map(|pem| pem.trim().to_string())
        .filter(|pem| !pem.is_empty())
}

fn webview_origin_allowed(origin: &str) -> bool {
    matches!(
        origin,
        "http://tauri.localhost"
            | "https://tauri.localhost"
            | "tauri://localhost"
            | "http://127.0.0.1:1420"
            | "http://localhost:1420"
    )
}

fn request_webview_origin(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && webview_origin_allowed(value))
        .map(str::to_string)
}

fn apply_lan_proxy_cors(headers: &mut axum::http::HeaderMap, webview_origin: Option<&str>) {
    let Some(origin) = webview_origin else {
        return;
    };
    let Ok(value) = axum::http::HeaderValue::from_str(origin) else {
        return;
    };
    headers.insert(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
    headers.insert(
        axum::http::header::VARY,
        axum::http::HeaderValue::from_static("Origin"),
    );
    headers.insert(
        axum::http::header::ACCESS_CONTROL_EXPOSE_HEADERS,
        axum::http::HeaderValue::from_static(
            "content-range, content-length, content-disposition, accept-ranges",
        ),
    );
}

fn lan_proxy_preflight(origin: &str) -> axum::response::Response {
    let mut response = axum::response::Response::new(axum::body::Body::empty());
    *response.status_mut() = axum::http::StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    if let Ok(value) = axum::http::HeaderValue::from_str(origin) {
        headers.insert(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, value);
    }
    headers.insert(
        axum::http::header::VARY,
        axum::http::HeaderValue::from_static("Origin"),
    );
    headers.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_METHODS,
        axum::http::HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        axum::http::header::ACCESS_CONTROL_ALLOW_HEADERS,
        axum::http::HeaderValue::from_static(
            "authorization, content-type, accept, cache-control, last-event-id",
        ),
    );
    headers.insert(
        axum::http::header::ACCESS_CONTROL_MAX_AGE,
        axum::http::HeaderValue::from_static("600"),
    );
    response
}

fn relay_error(
    status: u16,
    message: &str,
    webview_origin: Option<&str>,
) -> axum::response::Response {
    let code = if status == 403 {
        if message.contains("not pinned") {
            "lan_unpinned"
        } else {
            "forbidden"
        }
    } else {
        "lan_proxy_error"
    };
    let body = serde_json::json!({ "code": code, "message": message }).to_string();
    let mut response = axum::response::Response::new(axum::body::Body::from(body));
    *response.status_mut() =
        axum::http::StatusCode::from_u16(status).unwrap_or(axum::http::StatusCode::BAD_REQUEST);
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
    );
    apply_lan_proxy_cors(response.headers_mut(), webview_origin);
    response
}

async fn relay_handler(
    axum::extract::State(app): axum::extract::State<tauri::AppHandle>,
    request: axum::extract::Request,
) -> axum::response::Response {
    let webview_origin = request_webview_origin(request.headers());
    let is_preflight = request.method() == axum::http::Method::OPTIONS
        && request
            .headers()
            .contains_key(axum::http::header::ACCESS_CONTROL_REQUEST_METHOD);
    if is_preflight {
        return match webview_origin.as_deref() {
            Some(origin) => lan_proxy_preflight(origin),
            None => relay_error(403, "CORS preflight requires a configured Origin", None),
        };
    }
    let query = request.uri().query().unwrap_or("").to_string();
    let mut origin = String::new();
    let mut path = String::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "origin" => origin = value.trim().trim_end_matches('/').to_string(),
            "path" => path = value.to_string(),
            _ => {}
        }
    }
    let parsed = match url::Url::parse(&origin) {
        Ok(parsed)
            if parsed.scheme() == "https"
                && parsed.path() == "/"
                && parsed.query().is_none()
                && parsed.fragment().is_none() =>
        {
            parsed
        }
        _ => return relay_error(400, "invalid LAN origin", webview_origin.as_deref()),
    };
    if !path.starts_with('/') || path.starts_with("//") || path.contains('\\') {
        return relay_error(400, "invalid LAN path", webview_origin.as_deref());
    }
    let Some(ca_pem) = pinned_ca_for(&app, &origin) else {
        return relay_error(403, "LAN origin is not pinned", webview_origin.as_deref());
    };
    let target = match url::Url::parse(&format!("{origin}{path}")) {
        Ok(target) if target.origin() == parsed.origin() => target,
        _ => return relay_error(400, "invalid LAN target", webview_origin.as_deref()),
    };
    let client = match build_client(Some(&ca_pem), None, Duration::from_secs(3)) {
        Ok(client) => client,
        Err(error) => return relay_error(502, &error, webview_origin.as_deref()),
    };

    let (parts, body) = request.into_parts();
    let body_bytes = match axum::body::to_bytes(body, 128 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(_) => return relay_error(413, "request body too large", webview_origin.as_deref()),
    };
    let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let mut upstream = client.request(method, target);
    for (name, value) in parts.headers.iter() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host"
                | "content-length"
                | "connection"
                | "keep-alive"
                | "transfer-encoding"
                | "upgrade"
                | "proxy-connection"
                | "te"
                | "trailer"
                | "origin"
                | "referer"
        ) {
            continue;
        }
        if let Ok(value) = value.to_str() {
            upstream = upstream.header(name.as_str(), value);
        }
    }
    if !body_bytes.is_empty() {
        upstream = upstream.body(body_bytes.to_vec());
    }
    let response = match upstream.send().await {
        Ok(response) => response,
        Err(error) => {
            let message = error_chain(&error);
            let status = if certificate_error(&message) {
                495
            } else {
                502
            };
            return relay_error(status, &message, webview_origin.as_deref());
        }
    };

    let status = axum::http::StatusCode::from_u16(response.status().as_u16())
        .unwrap_or(axum::http::StatusCode::BAD_GATEWAY);
    let mut headers = axum::http::HeaderMap::new();
    for (name, value) in response.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "connection"
                | "keep-alive"
                | "transfer-encoding"
                | "upgrade"
                | "proxy-connection"
                | "te"
                | "trailer"
                | "content-length"
                | "access-control-allow-origin"
                | "access-control-allow-methods"
                | "access-control-allow-headers"
                | "access-control-expose-headers"
                | "access-control-max-age"
        ) {
            continue;
        }
        if let (Ok(header_name), Ok(header_value)) = (
            axum::http::HeaderName::from_bytes(name.as_str().as_bytes()),
            axum::http::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            headers.insert(header_name, header_value);
        }
    }
    let stream = response
        .bytes_stream()
        .map(|item| item.map_err(std::io::Error::other));
    let mut output = axum::response::Response::new(axum::body::Body::from_stream(stream));
    *output.status_mut() = status;
    apply_lan_proxy_cors(&mut headers, webview_origin.as_deref());
    *output.headers_mut() = headers;
    output
}

/// Start the loopback relay once during Tauri setup. Only origins with a
/// pinned certificate are forwarded by the handler.
pub fn start_relay(app: tauri::AppHandle) -> Result<String, String> {
    if let Some(origin) = RELAY_ORIGIN.get() {
        return Ok(origin.clone());
    }
    let listener =
        std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|error| error.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    let origin = format!("http://127.0.0.1:{port}");
    let _ = RELAY_ORIGIN.set(origin.clone());
    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => {
                eprintln!("lan relay listener failed: {error}");
                return;
            }
        };
        let router = axum::Router::new().fallback(relay_handler).with_state(app);
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("lan relay stopped: {error}");
        }
    });
    Ok(origin)
}

#[tauri::command]
pub fn lan_relay_origin() -> String {
    RELAY_ORIGIN.get().cloned().unwrap_or_default()
}

/// Probe `/api/meta` with the supplied node key from the Rust side, optionally
/// trusting a pinned per-origin certificate. Used by the LAN key probe so a
/// pinned self-signed node is reachable before any key is persisted.
#[tauri::command]
pub async fn lan_probe(origin: String, token: String, ca_pem: Option<String>) -> LanProbeResult {
    let trimmed = origin.trim().trim_end_matches('/');
    match url::Url::parse(trimmed) {
        Ok(parsed) if parsed.scheme() == "https" || parsed.scheme() == "http" => {}
        Ok(_) => {
            return LanProbeResult {
                ok: false,
                status: 0,
                body: String::new(),
                kind: "insecure".into(),
                message: "LAN 节点必须使用 HTTPS".into(),
            }
        }
        Err(error) => {
            return LanProbeResult {
                ok: false,
                status: 0,
                body: String::new(),
                kind: "invalid".into(),
                message: format!("节点地址无效: {error}"),
            }
        }
    };
    let client = match build_client(
        ca_pem.as_deref(),
        Some(Duration::from_secs(5)),
        Duration::from_secs(3),
    ) {
        Ok(client) => client,
        Err(error) => {
            return LanProbeResult {
                ok: false,
                status: 0,
                body: String::new(),
                kind: "internal".into(),
                message: error,
            }
        }
    };
    let mut request = client
        .get(format!("{trimmed}/api/meta"))
        .header("Accept", "application/json");
    let token = token.trim();
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    match request.send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let ok = response.status().is_success();
            match response.text().await {
                Ok(body) => LanProbeResult {
                    ok,
                    status,
                    body,
                    kind: if ok { "ok".into() } else { "http".into() },
                    message: String::new(),
                },
                Err(error) => LanProbeResult {
                    ok: false,
                    status,
                    body: String::new(),
                    kind: "read_failed".into(),
                    message: error_chain(&error),
                },
            }
        }
        Err(error) => {
            let message = error_chain(&error);
            let kind = if certificate_error(&message) {
                "certificate"
            } else {
                "unreachable"
            };
            LanProbeResult {
                ok: false,
                status: 0,
                body: String::new(),
                kind: kind.into(),
                message,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pem_extracts_multiple_blocks() {
        let pem = concat!(
            "-----BEGIN CERTIFICATE-----\n",
            "AAA=\n",
            "-----END CERTIFICATE-----\n",
            "-----BEGIN CERTIFICATE-----\n",
            "BBB=\n",
            "-----END CERTIFICATE-----\n",
        );
        let blocks = split_pem_certificates(pem);
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].contains("AAA="));
        assert!(blocks[1].contains("BBB="));
    }

    #[test]
    fn preferred_origin_uses_routable_ipv4_not_hostname() {
        let origin = preferred_lan_origin(
            "xgrass-ffdc2a1347bb.local",
            3443,
            [
                Ipv4Addr::LOCALHOST,
                Ipv4Addr::new(169, 254, 1, 1),
                Ipv4Addr::new(192, 168, 1, 2),
            ],
        );
        assert_eq!(origin, "https://192.168.1.2:3443");
    }

    #[test]
    fn preferred_origin_falls_back_to_hostname_without_ipv4() {
        let origin = preferred_lan_origin("xgrass-ffdc2a1347bb.local", 3443, []);
        assert_eq!(origin, "https://xgrass-ffdc2a1347bb.local:3443");
    }

    #[test]
    fn lan_tls_alpn_is_http1_only() {
        assert_eq!(http1_alpn(), vec![b"http/1.1".to_vec()]);
    }

    #[test]
    fn webview_origin_allows_tauri_and_vite_only() {
        assert!(webview_origin_allowed("http://tauri.localhost"));
        assert!(webview_origin_allowed("http://127.0.0.1:1420"));
        assert!(!webview_origin_allowed("https://evil.example"));
        assert!(!webview_origin_allowed("http://192.168.1.3:3443"));
    }

    #[test]
    fn lan_proxy_error_includes_cors_for_webview_origin() {
        let response = relay_error(
            403,
            "LAN origin is not pinned",
            Some("http://tauri.localhost"),
        );
        assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|value| value.to_str().ok()),
            Some("http://tauri.localhost")
        );
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok()),
            Some("application/json")
        );
    }

    #[test]
    fn pem_roundtrip_pins_the_same_der() {
        let der = vec![1, 2, 3, 4, 5, 6, 7, 8];
        let pem = der_to_pem(&der);
        let parsed = pem_to_ders(&pem);
        assert_eq!(parsed, vec![der.clone()]);
        assert!(cert_is_pinned(&der, &[], &parsed));
        assert!(!cert_is_pinned(&[9, 9, 9], &[], &parsed));
    }
}
