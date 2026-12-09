//! The one outbound HTTP client shared by model adapters, web search and the
//! model-list probe.
//!
//! The proxy is process-wide: the app rebuilds this client whenever the saved
//! proxy setting changes. `HTTP_PROXY` / `HTTPS_PROXY` only supply a default
//! when the user has never saved a proxy. Sandboxed shell commands never use
//! this client, so a model command cannot silently inherit the proxy.

use std::sync::RwLock;
use std::time::Duration;

use reqwest::Client;

static CLIENT: RwLock<Option<Client>> = RwLock::new(None);

/// Rebuild the shared client with `proxy` (`None` = direct connection).
pub fn configure_proxy(proxy: Option<&str>) -> Result<(), String> {
    let client = build(proxy)?;
    *CLIENT.write().expect("http client lock") = Some(client);
    Ok(())
}

/// The shared client, built lazily from the environment when no proxy was
/// configured yet.
pub fn client() -> Result<Client, String> {
    if let Some(client) = CLIENT
        .read()
        .expect("http client lock")
        .as_ref()
        .cloned()
    {
        return Ok(client);
    }
    let client = build(env_proxy().as_deref())?;
    let mut slot = CLIENT.write().expect("http client lock");
    if slot.is_none() {
        *slot = Some(client.clone());
    }
    Ok(slot.as_ref().cloned().unwrap_or(client))
}

/// Build one client without installing it. Exposed for the settings probe so a
/// bad address fails before the saved value replaces a working route.
pub fn build(proxy: Option<&str>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // Redirects are followed by hand in `web_fetch` so every hop passes
        // the SSRF guard. Model requests do not need redirects either.
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("xgrass/", env!("CARGO_PKG_VERSION")));
    if let Some(proxy) = proxy.map(str::trim).filter(|value| !value.is_empty()) {
        let proxy = reqwest::Proxy::all(proxy)
            .map_err(|error| format!("代理地址无效：{error}"))?;
        builder = builder.proxy(proxy);
    } else {
        // Without this reqwest would still pick up HTTP_PROXY from the
        // environment, so switching the proxy off would not be direct.
        builder = builder.no_proxy();
    }
    builder.build().map_err(|error| error.to_string())
}

fn env_proxy() -> Option<String> {
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .find_map(|name| {
            std::env::var(name)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_supported_proxy_schemes_build() {
        assert!(build(None).is_ok());
        assert!(build(Some("http://127.0.0.1:7890")).is_ok());
        assert!(build(Some("socks5://127.0.0.1:1080")).is_ok());
        assert!(build(Some("not a proxy")).is_err());
    }
}
