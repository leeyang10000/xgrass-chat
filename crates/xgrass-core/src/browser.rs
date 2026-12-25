//! Local browser engine resolution (system-installed Chrome/Edge).
//!
//! The built-in Browser app drives the user's own Chrome or Edge through the
//! DevTools protocol; Xgrass never downloads or bundles Chromium anymore.
//! This module only validates executable candidates by path/metadata and never
//! executes a candidate to determine its identity.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

pub const BROWSER_NOT_INSTALLED: &str = "BROWSER_NOT_INSTALLED";
pub const BROWSER_START_TIMEOUT: &str = "BROWSER_START_TIMEOUT";
pub const BROWSER_BUSY: &str = "BROWSER_BUSY";
pub const BROWSER_EXITED: &str = "BROWSER_EXITED";
pub const BROWSER_SANDBOX_FAILED: &str = "BROWSER_SANDBOX_FAILED";
pub const BROWSER_PROFILE_INCOMPATIBLE: &str = "BROWSER_PROFILE_INCOMPATIBLE";
pub const BROWSER_RESTART_REQUIRED: &str = "BROWSER_RESTART_REQUIRED";

/// Fixed Debian system Chromium location accepted only when the container image
/// explicitly opts in through the environment. Runtime-downloaded browsers and
/// arbitrary executables named `chromium` stay rejected.
pub const SYSTEM_CHROMIUM_PATH: &str = "/usr/bin/chromium";
pub const SYSTEM_CHROMIUM_CANONICAL_PREFIX: &str = "/usr/lib/chromium/";
pub const TRUSTED_SYSTEM_CHROMIUM_ENV: &str = "XGRASS_TRUSTED_SYSTEM_CHROMIUM";

pub fn trusted_system_chromium_enabled() -> bool {
    std::env::var(TRUSTED_SYSTEM_CHROMIUM_ENV)
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub fn is_trusted_system_chromium_path(raw: &Path, canonical: &Path) -> bool {
    if raw.to_string_lossy().trim() != SYSTEM_CHROMIUM_PATH {
        return false;
    }
    let canonical_text = canonical.to_string_lossy();
    if canonical_text == "/usr/lib/chromium/chromium"
        || canonical_text.starts_with(SYSTEM_CHROMIUM_CANONICAL_PREFIX)
    {
        return true;
    }
    // Debian ships `/usr/bin/chromium` as a small launcher script, not a
    // symlink, so canonicalize stays on the wrapper. Accept that only when
    // the real engine is present at the pinned layout path.
    canonical_text == SYSTEM_CHROMIUM_PATH && debian_system_chromium_binary_present()
}

fn debian_system_chromium_binary_present() -> bool {
    Path::new("/usr/lib/chromium/chromium").is_file()
}

pub const MAX_LIVE_BROWSERS: usize = 2;
pub const START_TIMEOUT: Duration = Duration::from_secs(20);
pub const STOP_TIMEOUT: Duration = Duration::from_secs(8);

/// One validated local engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserExecutable {
    pub path: PathBuf,
    /// `explicit`, `edge` or `chrome`.
    pub source: &'static str,
    /// `edge` or `chrome` (including Beta/Dev channels).
    pub brand: &'static str,
    pub channel: String,
}

/// One probed candidate for the settings view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserCandidate {
    pub source: &'static str,
    pub path: PathBuf,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BrowserResolution {
    pub executable: Option<BrowserExecutable>,
    pub candidates: Vec<BrowserCandidate>,
    pub reason: Option<String>,
}

/// Headless is mandatory without a display server on Linux.
pub fn has_display() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::env::var_os("DISPLAY")
            .filter(|value| !value.is_empty())
            .is_some()
            || std::env::var_os("WAYLAND_DISPLAY")
                .filter(|value| !value.is_empty())
                .is_some()
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Effective headless mode: requested headless or forced when no display.
pub fn effective_headless(requested_headless: bool) -> (bool, Option<&'static str>) {
    if requested_headless {
        (true, None)
    } else if !has_display() {
        (true, Some("no display server; browser forced headless"))
    } else {
        (false, None)
    }
}

/// Resolve the local Chrome/Edge engine. A non-empty explicit setting is
/// authoritative: an invalid explicit path reports an error and never falls
/// back to auto-detection. Empty/unset probes the platform default order.
pub fn resolve_browser_executable(
    data_dir: Option<&Path>,
    configured: Option<&str>,
) -> BrowserResolution {
    let explicit = configured.map(str::trim).filter(|value| !value.is_empty());
    if let Some(explicit) = explicit {
        let raw = PathBuf::from(strip_wrapping_quotes(explicit));
        let candidate = validate_candidate(&raw, "explicit", data_dir);
        let reason = candidate.reason.clone();
        let executable = candidate.available.then(|| BrowserExecutable {
            path: candidate.path.clone(),
            source: "explicit",
            brand: brand_for(&candidate.path),
            channel: channel_for(&candidate.path),
        });
        return BrowserResolution {
            executable,
            candidates: vec![candidate],
            reason,
        };
    }
    let candidates: Vec<BrowserCandidate> = default_candidates()
        .into_iter()
        .map(|(source, path)| validate_candidate(&path, source, data_dir))
        .collect();
    let executable = candidates
        .iter()
        .find(|candidate| candidate.available)
        .map(|candidate| BrowserExecutable {
            path: candidate.path.clone(),
            source: candidate.source,
            brand: brand_for(&candidate.path),
            channel: channel_for(&candidate.path),
        });
    let reason = if executable.is_some() {
        None
    } else {
        Some(format!(
            "{BROWSER_NOT_INSTALLED}: no supported local Microsoft Edge or Google Chrome was found"
        ))
    };
    BrowserResolution {
        executable,
        candidates,
        reason,
    }
}

/// Platform default candidates in priority order.
pub fn default_candidates() -> Vec<(&'static str, PathBuf)> {
    let mut out: Vec<(&'static str, PathBuf)> = Vec::new();
    #[cfg(windows)]
    {
        let mut push = |source: &'static str, path: PathBuf| {
            if !out.iter().any(|(_, existing)| existing == &path) {
                out.push((source, path));
            }
        };
        let program_files = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        let program_files_x86 = std::env::var_os("ProgramFiles(x86)")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default();
        // Edge (stable, then Beta/Dev channels).
        push(
            "edge",
            program_files_x86.join(r"Microsoft\Edge\Application\msedge.exe"),
        );
        push(
            "edge",
            program_files.join(r"Microsoft\Edge\Application\msedge.exe"),
        );
        if !local_app_data.as_os_str().is_empty() {
            push(
                "edge",
                local_app_data.join(r"Microsoft\Edge\Application\msedge.exe"),
            );
            push(
                "edge",
                local_app_data.join(r"Microsoft\Edge Beta\Application\msedge.exe"),
            );
            push(
                "edge",
                local_app_data.join(r"Microsoft\Edge Dev\Application\msedge.exe"),
            );
        }
        push(
            "edge",
            program_files_x86.join(r"Microsoft\Edge Beta\Application\msedge.exe"),
        );
        push(
            "edge",
            program_files.join(r"Microsoft\Edge Beta\Application\msedge.exe"),
        );
        push(
            "edge",
            program_files_x86.join(r"Microsoft\Edge Dev\Application\msedge.exe"),
        );
        push(
            "edge",
            program_files.join(r"Microsoft\Edge Dev\Application\msedge.exe"),
        );
        if !local_app_data.as_os_str().is_empty() {
            push(
                "edge",
                local_app_data.join(r"Microsoft\Edge SxS\Application\msedge.exe"),
            );
        }
        // Chrome (stable then Beta/Dev/Canary).
        push(
            "chrome",
            program_files.join(r"Google\Chrome\Application\chrome.exe"),
        );
        push(
            "chrome",
            program_files_x86.join(r"Google\Chrome\Application\chrome.exe"),
        );
        if !local_app_data.as_os_str().is_empty() {
            push(
                "chrome",
                local_app_data.join(r"Google\Chrome\Application\chrome.exe"),
            );
            push(
                "chrome",
                local_app_data.join(r"Google\Chrome Beta\Application\chrome.exe"),
            );
            push(
                "chrome",
                local_app_data.join(r"Google\Chrome Dev\Application\chrome.exe"),
            );
            push(
                "chrome",
                local_app_data.join(r"Google\Chrome SxS\Application\chrome.exe"),
            );
        }
        push(
            "chrome",
            program_files.join(r"Google\Chrome Dev\Application\chrome.exe"),
        );
        push(
            "chrome",
            program_files_x86.join(r"Google\Chrome Dev\Application\chrome.exe"),
        );
    }
    #[cfg(target_os = "macos")]
    {
        out.push((
            "edge",
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
        ));
        out.push((
            "edge",
            PathBuf::from(
                "/Applications/Microsoft Edge Beta.app/Contents/MacOS/Microsoft Edge Beta",
            ),
        ));
        out.push((
            "edge",
            PathBuf::from("/Applications/Microsoft Edge Dev.app/Contents/MacOS/Microsoft Edge Dev"),
        ));
        out.push((
            "edge",
            PathBuf::from(
                "/Applications/Microsoft Edge Canary.app/Contents/MacOS/Microsoft Edge Canary",
            ),
        ));
        out.push((
            "chrome",
            PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        ));
        out.push((
            "chrome",
            PathBuf::from("/Applications/Google Chrome Beta.app/Contents/MacOS/Google Chrome Beta"),
        ));
        out.push((
            "chrome",
            PathBuf::from("/Applications/Google Chrome Dev.app/Contents/MacOS/Google Chrome Dev"),
        ));
        out.push((
            "chrome",
            PathBuf::from(
                "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
            ),
        ));
    }
    #[cfg(target_os = "linux")]
    {
        for (source, name) in [
            ("edge", "microsoft-edge"),
            ("edge", "microsoft-edge-stable"),
            ("edge", "microsoft-edge-beta"),
            ("edge", "microsoft-edge-dev"),
            ("chrome", "google-chrome-stable"),
            ("chrome", "google-chrome"),
            ("chrome", "google-chrome-beta"),
            ("chrome", "google-chrome-unstable"),
            ("chrome", "google-chrome-dev"),
        ] {
            for dir in [
                "/usr/bin",
                "/usr/local/bin",
                "/snap/bin",
                "/opt/google/chrome",
            ] {
                let candidate = PathBuf::from(dir).join(name);
                if !out.iter().any(|(_, existing)| existing == &candidate) {
                    out.push((source, candidate));
                }
            }
            if let Some(found) = find_in_path(name) {
                if !out.iter().any(|(_, existing)| existing == &found) {
                    out.push((source, found));
                }
            }
        }
        if trusted_system_chromium_enabled() {
            let system = PathBuf::from(SYSTEM_CHROMIUM_PATH);
            if !out.iter().any(|(_, existing)| existing == &system) {
                out.push(("system", system));
            }
        }
    }
    out
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Settings fields may wrap a path in quotes; extra arguments are not a path.
fn strip_wrapping_quotes(value: &str) -> &str {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn brand_for(path: &Path) -> &'static str {
    let lowered = path.to_string_lossy().to_lowercase().replace('\\', "/");
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if file.starts_with("msedge")
        || file.starts_with("microsoft edge")
        || lowered.contains("microsoft-edge")
    {
        "edge"
    } else {
        "chrome"
    }
}

fn channel_for(path: &Path) -> String {
    let lowered = path.to_string_lossy().to_lowercase();
    if lowered.contains("beta") {
        "beta".into()
    } else if lowered.contains("dev") && !lowered.contains("developer") {
        "dev".into()
    } else if lowered.contains("canary") {
        "canary".into()
    } else {
        "stable".into()
    }
}

/// Validate one candidate path without executing it.
pub fn validate_candidate(
    raw: &Path,
    source: &'static str,
    data_dir: Option<&Path>,
) -> BrowserCandidate {
    let reject = |reason: String| BrowserCandidate {
        source,
        path: raw.to_path_buf(),
        available: false,
        reason: Some(reason),
    };
    let raw_str = raw.to_string_lossy();
    let stripped = strip_wrapping_quotes(raw_str.as_ref());
    if stripped.trim().is_empty() {
        return reject("path is empty".into());
    }
    if stripped.contains('\0')
        || stripped.contains('\n')
        || stripped.contains('\r')
        || stripped.contains('"')
        || stripped.contains('\'')
        || stripped.contains(" --")
        || stripped.starts_with('-')
    {
        return reject("path is not a command line; pass only the executable path".into());
    }
    let path = Path::new(stripped);
    let canonical = match std::fs::canonicalize(path) {
        Ok(path) => path,
        Err(_) => return reject("executable path does not exist".into()),
    };
    let meta = match std::fs::metadata(&canonical) {
        Ok(meta) => meta,
        Err(_) => return reject("executable path is not readable".into()),
    };
    if meta.is_dir() || !meta.is_file() {
        return reject("path is not a file".into());
    }
    let link_meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => return reject("executable path is not readable".into()),
    };
    if link_meta.file_type().is_symlink()
        && !cfg!(target_os = "linux")
        && !cfg!(target_os = "macos")
    {
        return reject("symlinked executables are not accepted".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return reject("path is not executable".into());
        }
    }
    // Reject the legacy bundled/downloaded Chromium tree outright.
    if let Some(data_dir) = data_dir {
        let runtime = data_dir.join("runtime");
        let browsers = runtime.join("browsers");
        let browsers_canon = std::fs::canonicalize(&browsers).unwrap_or(browsers);
        let runtime_canon = std::fs::canonicalize(&runtime).unwrap_or(runtime);
        if canonical.starts_with(&browsers_canon) {
            return reject("bundled runtime/browsers engines are not supported".into());
        }
        let lowered = canonical
            .to_string_lossy()
            .to_lowercase()
            .replace('\\', "/");
        let runtime_lower = runtime_canon
            .to_string_lossy()
            .to_lowercase()
            .replace('\\', "/");
        if lowered.starts_with(&format!("{runtime_lower}/browsers"))
            || lowered.contains("/ms-playwright/")
            || lowered.contains("\\ms-playwright\\")
        {
            return reject("downloaded Chromium/Playwright browsers are not supported".into());
        }
    }
    let file = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let normalized = canonical
        .to_string_lossy()
        .to_ascii_lowercase()
        .replace('\\', "/");
    let is_edge_file = matches!(
        file.as_str(),
        "msedge.exe"
            | "msedge"
            | "microsoft edge"
            | "microsoft edge beta"
            | "microsoft edge dev"
            | "microsoft edge canary"
            | "microsoft-edge"
            | "microsoft-edge-stable"
            | "microsoft-edge-beta"
            | "microsoft-edge-dev"
    );
    let trusted_system_chromium = trusted_system_chromium_enabled()
        && is_trusted_system_chromium_path(path, &canonical);
    let is_chrome_file = matches!(
        file.as_str(),
        "chrome.exe"
            | "chrome"
            | "google chrome"
            | "google chrome beta"
            | "google chrome dev"
            | "google chrome canary"
            | "google-chrome"
            | "google-chrome-stable"
            | "google-chrome-beta"
            | "google-chrome-unstable"
            | "google-chrome-dev"
    ) || (trusted_system_chromium && file == "chromium");
    if !is_edge_file && !is_chrome_file {
        return reject(format!(
            "unsupported browser executable {file:?}; only Microsoft Edge or Google Chrome are supported"
        ));
    }
    if normalized.contains("webview") || normalized.contains("msedge_proxy") {
        return reject("WebView/helper executables are not accepted".into());
    }
    // Auto-detect still requires a vendor install layout. An explicit path
    // may be a portable Chrome/Edge as long as the file name is supported.
    if source != "explicit" {
        if is_edge_file {
            let valid_location = if cfg!(target_os = "windows") {
                normalized.contains("/microsoft/edge") && normalized.contains("/application/")
            } else if cfg!(target_os = "macos") {
                normalized.contains("/microsoft edge")
            } else {
                (file.starts_with("microsoft-edge")
                    && (normalized.starts_with("/usr/")
                        || normalized.starts_with("/opt/")
                        || normalized.starts_with("/snap/")))
                    || normalized.contains("/microsoft/msedge")
            };
            if !valid_location {
                return reject("path is not a Microsoft Edge installation executable".into());
            }
        } else {
            let valid_location = trusted_system_chromium
                || if cfg!(target_os = "windows") {
                    normalized.contains("/google/chrome") && normalized.contains("/application/")
                } else if cfg!(target_os = "macos") {
                    normalized.contains("/google chrome")
                } else {
                    (file.starts_with("google-chrome")
                        && (normalized.starts_with("/usr/")
                            || normalized.starts_with("/opt/")
                            || normalized.starts_with("/snap/")))
                        || normalized.contains("/google/chrome")
                        || normalized.contains("/opt/google/chrome")
                };
            if !valid_location {
                return reject("path is not a Google Chrome installation executable".into());
            }
        }
    }
    BrowserCandidate {
        source,
        path: canonical,
        available: true,
        reason: None,
    }
}

/// Settings-facing engine status. Readiness is only about a valid local
/// engine; enabled/running state is reported separately by the host.
pub fn engine_status_view(resolution: &BrowserResolution, requested_headless: bool) -> Value {
    let (headless, note) = effective_headless(requested_headless);
    let ready = resolution.executable.is_some();
    json!({
        "state": if ready { "ready" } else { "not-installed" },
        "ready": ready,
        "reason": resolution.reason,
        "executablePath": resolution.executable.as_ref().map(|exe| exe.path.to_string_lossy().into_owned()),
        "source": resolution.executable.as_ref().map(|exe| exe.source),
        "brand": resolution.executable.as_ref().map(|exe| exe.brand),
        "channel": resolution.executable.as_ref().map(|exe| exe.channel.clone()),
        "headless": headless,
        "displayAvailable": has_display(),
        "headlessNote": note,
        "candidates": resolution.candidates.iter().map(|candidate| json!({
            "source": candidate.source,
            "path": candidate.path.to_string_lossy(),
            "available": candidate.available,
            "reason": candidate.reason,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xgrass-browser-resolve-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    fn make_fake_browser(root: &Path, brand_dir: &str, exe: &str) -> PathBuf {
        let dir = root.join(brand_dir).join("Application");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(exe);
        std::fs::write(&path, b"fake").unwrap();
        path
    }

    #[cfg(unix)]
    fn make_unix_exe(root: &Path, name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(root).unwrap();
        let path = root.join(name);
        std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[cfg(windows)]
    #[test]
    fn explicit_invalid_path_errors_without_fallback() {
        let root = temp_root("invalid");
        let missing = root.join("nope.exe");
        let resolution = resolve_browser_executable(None, Some(&missing.to_string_lossy()));
        assert!(resolution.executable.is_none());
        assert!(resolution.candidates.len() == 1);
        assert!(resolution.reason.is_some());
        // An explicit portable chrome.exe outside the vendor layout is accepted.
        let portable = make_fake_browser(&root, "PortableChrome", "chrome.exe");
        let resolution = resolve_browser_executable(None, Some(&portable.to_string_lossy()));
        let exe = resolution.executable.expect("portable chrome.exe");
        assert_eq!(exe.source, "explicit");
        assert_eq!(exe.brand, "chrome");
        // Wrapping quotes from a settings field are stripped.
        let quoted = format!("\"{}\"", portable.display());
        let resolution = resolve_browser_executable(None, Some(&quoted));
        assert!(resolution.executable.is_some());
        // Other browsers and extra command-line arguments are rejected.
        let firefox = make_fake_browser(&root, "Mozilla\\Firefox", "firefox.exe");
        let resolution = resolve_browser_executable(None, Some(&firefox.to_string_lossy()));
        assert!(resolution.executable.is_none());
        // Bundled runtime/browsers engines are rejected.
        let data = root.join("data");
        let bundled = make_fake_browser(
            &data.join("runtime").join("browsers").join("chromium-123"),
            "Google\\Chrome",
            "chrome.exe",
        );
        let resolution = resolve_browser_executable(Some(&data), Some(&bundled.to_string_lossy()));
        assert!(resolution.executable.is_none());
        // A command line string is not accepted as a path.
        let good = make_fake_browser(&root, "Microsoft\\Edge", "msedge.exe");
        let with_args = format!("\"{}\" --headless", good.display());
        let resolution = resolve_browser_executable(None, Some(&with_args));
        assert!(resolution.executable.is_none());
        let bare_args = format!("{} --remote-debugging-port=0", good.display());
        let resolution = resolve_browser_executable(None, Some(&bare_args));
        assert!(resolution.executable.is_none());
        // A genuine-shaped Edge installation path is accepted without execution.
        let resolution = resolve_browser_executable(None, Some(&good.to_string_lossy()));
        let exe = resolution.executable.unwrap();
        assert_eq!(exe.source, "explicit");
        assert_eq!(exe.brand, "edge");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn effective_headless_honors_request_and_missing_display() {
        assert!(effective_headless(true).0);
        assert!(effective_headless(true).1.is_none());
        #[cfg(not(target_os = "linux"))]
        {
            assert!(!effective_headless(false).0);
            assert!(effective_headless(false).1.is_none());
        }
        #[cfg(target_os = "linux")]
        {
            let (forced, note) = effective_headless(false);
            if has_display() {
                assert!(!forced);
                assert!(note.is_none());
            } else {
                assert!(forced);
                assert_eq!(
                    note,
                    Some("no display server; browser forced headless")
                );
            }
        }
    }

    #[test]
    fn trusted_system_chromium_requires_exact_debian_paths() {
        assert!(is_trusted_system_chromium_path(
            Path::new("/usr/bin/chromium"),
            Path::new("/usr/lib/chromium/chromium")
        ));
        assert!(!is_trusted_system_chromium_path(
            Path::new("/usr/local/bin/chromium"),
            Path::new("/usr/lib/chromium/chromium")
        ));
        assert!(!is_trusted_system_chromium_path(
            Path::new("/usr/bin/chromium"),
            Path::new("/tmp/chromium")
        ));
        assert!(!is_trusted_system_chromium_path(
            Path::new("/usr/bin/google-chrome"),
            Path::new("/usr/lib/chromium/chromium")
        ));
        let wrapper = Path::new("/usr/bin/chromium");
        assert_eq!(
            is_trusted_system_chromium_path(wrapper, wrapper),
            Path::new("/usr/lib/chromium/chromium").is_file()
        );
    }

    #[cfg(unix)]
    #[test]
    fn explicit_unix_paths_reject_extra_args_and_accept_quoted_chrome() {
        let root = temp_root("unix-explicit");
        let chrome = make_unix_exe(&root, "google-chrome");
        let resolution = resolve_browser_executable(None, Some(&chrome.to_string_lossy()));
        let exe = resolution.executable.expect("explicit google-chrome");
        assert_eq!(exe.source, "explicit");
        assert_eq!(exe.brand, "chrome");
        let quoted = format!("'{}'", chrome.display());
        let resolution = resolve_browser_executable(None, Some(&quoted));
        assert!(resolution.executable.is_some());
        let with_args = format!("{} --headless=new", chrome.display());
        let resolution = resolve_browser_executable(None, Some(&with_args));
        assert!(resolution.executable.is_none());
        let firefox = make_unix_exe(&root, "firefox");
        let resolution = resolve_browser_executable(None, Some(&firefox.to_string_lossy()));
        assert!(resolution.executable.is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}
