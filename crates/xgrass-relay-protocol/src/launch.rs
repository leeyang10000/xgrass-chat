//! Shared static Web app launch bootstrap assets. Both the direct Host proxy
//! and the Server relay ingress must serve the exact same page and script so a
//! first-time launch can exchange its one-time ticket for an app session cookie
//! before any app cookie exists.

pub const LAUNCH_PAGE_PATH: &str = "/apps/__launch";
pub const LAUNCH_SCRIPT_PATH: &str = "/apps/__launch.js";
pub const LAUNCH_EXCHANGE_PATH: &str = "/apps/__launch/exchange";

pub const LAUNCH_HTML_CONTENT_TYPE: &str = "text/html; charset=utf-8";
pub const LAUNCH_SCRIPT_CONTENT_TYPE: &str = "application/javascript; charset=utf-8";
pub const LAUNCH_CACHE_CONTROL: &str = "no-store";
pub const LAUNCH_CONTENT_TYPE_OPTIONS: &str = "nosniff";
pub const LAUNCH_HTML_CSP: &str =
    "default-src 'none'; script-src 'self' 'unsafe-inline'; connect-src 'self'; style-src 'unsafe-inline'";

macro_rules! launch_js_src {
    () => {
        r##"(function () {
  var launched = false;
  var msg = document.getElementById("msg");
  // Keep in sync with Rust `launch_apps_prefix`: relayed launch pages keep
  // the path prefix before the first `/apps/` (`/n/<label>`); direct pages
  // at `/apps/__launch` use an empty prefix.
  function appsPrefix(pathname) {
    var value = typeof pathname === "string" ? pathname : "";
    var index = value.indexOf("/apps/");
    return index > 0 ? value.slice(0, index) : "";
  }
  function withAppearanceQuery(url, appearance) {
    if (!appearance || typeof appearance !== "object") return url;
    var theme = appearance.theme;
    if (theme !== "light" && theme !== "dark" && theme !== "system") return url;
    var hash = "";
    var hashAt = url.indexOf("#");
    if (hashAt !== -1) {
      hash = url.slice(hashAt);
      url = url.slice(0, hashAt);
    }
    var parts = ["xgTheme=" + encodeURIComponent(theme)];
    var palette = appearance.palette;
    if (typeof palette === "string" && palette && palette !== "neutral") {
      parts.push("xgPalette=" + encodeURIComponent(palette));
    }
    var locale = appearance.locale;
    if (locale === "zh" || locale === "en") {
      parts.push("xgLocale=" + encodeURIComponent(locale));
    }
    var size = Number(appearance.fontSize);
    if (size === 12 || size === 13 || size === 14 || size === 15 || size === 16 || size === 18) {
      parts.push("xgFontSize=" + String(size));
    }
    var join = url.indexOf("?") === -1 ? "?" : "&";
    return url + join + parts.join("&") + hash;
  }
  function appearanceFromSearch() {
    try {
      var params = new URLSearchParams(window.location.search);
      var theme = params.get("xgTheme");
      if (theme !== "light" && theme !== "dark" && theme !== "system") return null;
      var out = { theme: theme, palette: params.get("xgPalette"), locale: params.get("xgLocale"), fontSize: params.get("xgFontSize") };
      return out;
    } catch (error) {
      return null;
    }
  }
  var prefix = appsPrefix(window.location.pathname);
  var readyStarted = Date.now();
  var readyTimer = null;
  function announceReady() {
    if (launched) return;
    try { window.parent.postMessage({ type: "xgrass.launch.ready" }, "*"); } catch (e) {}
    // Keep pinging until the parent posts a ticket or the native handshake
    // timeout (~20s) elapses. A short retry budget used to go silent after
    // ~4s if the first postMessage was dropped.
    if (Date.now() - readyStarted < 20000) {
      readyTimer = window.setTimeout(announceReady, 400);
    }
  }
  function fail(code, message) {
    msg.textContent = message || code;
    try { window.parent.postMessage({ type: "xgrass.launch.error", code: code, message: message || "" }, "*"); } catch (e) {}
  }
  window.addEventListener("message", function (event) {
    if (launched) return;
    if (event.source !== window.parent) return;
    var data = event.data;
    if (!data || data.type !== "xgrass.launch.ticket" || typeof data.ticket !== "string") return;
    launched = true;
    if (readyTimer !== null) {
      window.clearTimeout(readyTimer);
      readyTimer = null;
    }
    fetch(prefix + "/apps/__launch/exchange", {
      method: "POST",
      headers: { "content-type": "application/json" },
      // Same-origin iframe: "omit" neither sends nor stores cookies, so the
      // HttpOnly app session Set-Cookie from this exchange would be dropped.
      credentials: "same-origin",
      body: JSON.stringify({ ticket: data.ticket, parent_origin: event.origin })
    }).then(function (response) {
      return response.json().catch(function () { return {}; }).then(function (body) {
        if (!response.ok) {
          fail(body.code || "launch_failed", body.message || "");
          return;
        }
        if (
          typeof body.redirect_url !== "string" ||
          body.redirect_url.indexOf("/apps/") !== 0 ||
          body.redirect_url.indexOf("..") !== -1
        ) {
          fail("invalid_launch", "Invalid app redirect");
          return;
        }
        var appearance = data.appearance && typeof data.appearance === "object" ? data.appearance : appearanceFromSearch();
        var entry = new URL(prefix + withAppearanceQuery(body.redirect_url, appearance), window.location.href);
        if (entry.origin !== window.location.origin) {
          fail("invalid_launch", "Invalid app origin");
          return;
        }
        window.location.replace(entry.href);
      });
    }).catch(function (error) {
      fail("network_error", String(error));
    });
  });
  announceReady();
})();"##
    };
}

pub const LAUNCH_JS: &str = launch_js_src!();

pub const LAUNCH_HTML: &str = concat!(
    r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Opening app…</title>
<style>html,body{margin:0;height:100%;background:transparent;color:#696969;font:13px system-ui;display:flex;align-items:center;justify-content:center}</style>
<script>(function(){try{var t=new URLSearchParams(location.search).get("xgTheme");var d=t==="dark"||(t==="system"&&matchMedia("(prefers-color-scheme: dark)").matches);if(t==="light")d=false;if(t!=="light"&&t!=="dark"&&t!=="system")return;var s=document.documentElement.style;s.colorScheme=d?"dark":"light";s.background="Canvas";s.color="CanvasText";}catch(e){}})();</script>
</head><body><div id="msg">Opening app…</div><script>"#,
    launch_js_src!(),
    "</script></body></html>"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchAsset {
    Page,
    Script,
}

impl LaunchAsset {
    pub fn path(self) -> &'static str {
        match self {
            LaunchAsset::Page => LAUNCH_PAGE_PATH,
            LaunchAsset::Script => LAUNCH_SCRIPT_PATH,
        }
    }

    pub fn body(self) -> &'static str {
        match self {
            LaunchAsset::Page => LAUNCH_HTML,
            LaunchAsset::Script => LAUNCH_JS,
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            LaunchAsset::Page => LAUNCH_HTML_CONTENT_TYPE,
            LaunchAsset::Script => LAUNCH_SCRIPT_CONTENT_TYPE,
        }
    }

    pub fn content_security_policy(self) -> Option<&'static str> {
        match self {
            LaunchAsset::Page => Some(LAUNCH_HTML_CSP),
            LaunchAsset::Script => None,
        }
    }
}

/// Exact static launch route lookup. Similar paths, trailing slashes and
/// nested paths are not static launch assets.
pub fn launch_asset_for_path(path: &str) -> Option<LaunchAsset> {
    match path {
        LAUNCH_PAGE_PATH => Some(LaunchAsset::Page),
        LAUNCH_SCRIPT_PATH => Some(LaunchAsset::Script),
        _ => None,
    }
}

/// Extract the relay path prefix ahead of the first `/apps/` in a launch page
/// pathname. Keep in sync with `appsPrefix` in `LAUNCH_JS`.
pub fn launch_apps_prefix(pathname: &str) -> &str {
    match pathname.find("/apps/") {
        Some(index) if index > 0 => &pathname[..index],
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_script_keeps_cookies_when_exchanging_the_ticket() {
        assert!(LAUNCH_JS.contains("credentials: \"same-origin\""));
        assert!(!LAUNCH_JS.contains("credentials: \"omit\""));
        assert!(LAUNCH_JS.contains("prefix + \"/apps/__launch/exchange\""));
        assert!(LAUNCH_JS
            .contains("JSON.stringify({ ticket: data.ticket, parent_origin: event.origin })"));
        assert!(!LAUNCH_JS.contains("application/x-www-form-urlencoded"));
        assert!(!LAUNCH_JS.contains("form.method"));
        assert!(LAUNCH_JS.contains(
            "new URL(prefix + withAppearanceQuery(body.redirect_url, appearance), window.location.href)"
        ));
        assert!(LAUNCH_JS.contains("entry.origin !== window.location.origin"));
        assert!(LAUNCH_JS.contains("window.location.replace(entry.href)"));
        assert!(LAUNCH_JS.contains("function withAppearanceQuery("));
        assert!(LAUNCH_JS.contains("function appearanceFromSearch("));
        assert!(!LAUNCH_HTML.contains("background:#111"));
        assert!(LAUNCH_HTML.contains("background:transparent"));
        assert!(LAUNCH_HTML.contains("location.search"));
        assert!(LAUNCH_HTML.contains("xgTheme"));
        assert!(LAUNCH_JS.contains("announceReady()"));
        assert!(LAUNCH_JS.contains("Date.now() - readyStarted < 20000"));
        assert!(LAUNCH_JS.contains("window.clearTimeout(readyTimer)"));
        assert!(LAUNCH_HTML.contains(LAUNCH_JS));
        assert!(!LAUNCH_HTML.contains("src=\"__launch.js\""));
        assert!(!LAUNCH_HTML.contains("/apps/__launch.js"));
        assert!(LAUNCH_HTML_CSP.contains("unsafe-inline"));
    }

    #[test]
    fn launch_apps_prefix_matches_relay_and_direct_paths() {
        assert_eq!(launch_apps_prefix("/apps/__launch"), "");
        assert_eq!(launch_apps_prefix("/n/4060ti/apps/__launch"), "/n/4060ti");
        assert_eq!(launch_apps_prefix("/other/path"), "");
        assert_eq!(launch_apps_prefix("/n/label/apps/__launch/"), "/n/label");
        assert_eq!(launch_apps_prefix("/n/first/apps/x/apps/y"), "/n/first");
    }

    #[test]
    fn launch_static_routes_match_exact_paths_only() {
        assert_eq!(
            launch_asset_for_path("/apps/__launch"),
            Some(LaunchAsset::Page)
        );
        assert_eq!(
            launch_asset_for_path("/apps/__launch.js"),
            Some(LaunchAsset::Script)
        );
        for path in [
            "/apps/__launch/",
            "/apps/__launch.js/",
            "/apps/__launch-extra",
            "/apps/__launch.js.map",
            "/n/label/apps/__launch",
            "/apps/__launch/exchange",
        ] {
            assert_eq!(launch_asset_for_path(path), None, "{path}");
        }
        assert_eq!(LaunchAsset::Page.content_type(), "text/html; charset=utf-8");
        assert_eq!(
            LaunchAsset::Page.content_security_policy(),
            Some(LAUNCH_HTML_CSP)
        );
        assert_eq!(
            LaunchAsset::Script.content_type(),
            "application/javascript; charset=utf-8"
        );
        assert_eq!(LaunchAsset::Script.content_security_policy(), None);
    }
}
