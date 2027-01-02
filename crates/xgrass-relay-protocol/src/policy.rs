//! Shared routing policy: only structured single-request business targets from
//! the existing Harness API/Apps allow-list are ever relayed. This is not a
//! proxy for arbitrary `Host`, TCP targets, management routes or paths.

use crate::limits::URI_MAX_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetError {
    BadRequest,
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteClass {
    Api,
    Apps,
}

/// Validate a raw in-site request target (`path` plus optional `?query`).
/// Absolute URIs, authority forms, backslashes, control characters, ambiguous
/// paths, encoded separators/traversal and repeated decoding are rejected while
/// legitimate percent-encoded attachment query parameters remain accepted.
pub fn validate_target(raw: &str) -> Result<(), TargetError> {
    if raw.is_empty() || raw.len() > URI_MAX_BYTES || !raw.starts_with('/') {
        return Err(TargetError::BadRequest);
    }
    if raw.starts_with("//") {
        return Err(TargetError::BadRequest);
    }
    if raw
        .bytes()
        .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b'#')
    {
        return Err(TargetError::BadRequest);
    }
    let (path, query) = match raw.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (raw, None),
    };
    if path.as_bytes().contains(&b'\\') {
        return Err(TargetError::BadRequest);
    }
    validate_path(path)?;
    if let Some(query) = query {
        validate_query(query)?;
    }
    Ok(())
}

fn validate_path(path: &str) -> Result<(), TargetError> {
    if !path.starts_with('/') || path.contains("//") {
        return Err(TargetError::BadRequest);
    }
    // Controlled app roots such as `/apps/release/{id}/service/` and
    // `/apps/dev/{task}/{id}/ui/` legitimately end with one trailing slash.
    // Keep rejecting trailing slashes elsewhere (API and arbitrary paths).
    let trailing_app_slash = path.starts_with("/apps/") && path.ends_with('/');
    let path_core = if trailing_app_slash {
        &path[..path.len() - 1]
    } else {
        path
    };
    if path_core.is_empty() || path_core.ends_with('/') {
        return Err(TargetError::BadRequest);
    }
    for segment in path_core.split('/').skip(1) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(TargetError::BadRequest);
        }
    }
    // Decode percent escapes in the path and reject separators, traversal and
    // nested `%` (which would indicate repeated decoding), plus malformed
    // escapes. Non-path query parameters are checked separately.
    let decoded = decode_once_strict(path_core)?;
    if decoded.contains("//")
        || decoded
            .split('/')
            .skip(1)
            .any(|segment| segment == "." || segment == ".." || segment.is_empty())
        || decoded.contains('\\')
        || decoded.contains('%')
        || decoded.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return Err(TargetError::BadRequest);
    }
    Ok(())
}

fn validate_query(query: &str) -> Result<(), TargetError> {
    // Query values are opaque: Windows attachment paths, @-mention searches
    // and similar may contain `\` (`%5C`, or already decoded by an edge).
    // `/` is percent-encoded in Unix paths. Malformed escapes, controls and
    // double encoding (`%25`) remain rejected. Backslashes in the URL *path*
    // are still forbidden.
    let decoded = decode_once_strict_query(query)?;
    if decoded.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(TargetError::BadRequest);
    }
    if decoded.contains('%') {
        return Err(TargetError::BadRequest);
    }
    Ok(())
}

fn decode_once_strict(input: &str) -> Result<String, TargetError> {
    decode_hex(input, true)
}

fn decode_once_strict_query(input: &str) -> Result<String, TargetError> {
    decode_hex(input, false)
}

fn decode_hex(input: &str, reject_path_escapes: bool) -> Result<String, TargetError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(TargetError::BadRequest);
            }
            let hi = hex_value(bytes[index + 1]).ok_or(TargetError::BadRequest)?;
            let lo = hex_value(bytes[index + 2]).ok_or(TargetError::BadRequest)?;
            let decoded = (hi << 4) | lo;
            if decoded == 0 {
                return Err(TargetError::BadRequest);
            }
            if reject_path_escapes && matches!(decoded, b'/' | b'\\' | b'.' | b'%' | b'?' | b'#') {
                return Err(TargetError::BadRequest);
            }
            out.push(decoded);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| TargetError::BadRequest)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Strips the query and returns the validated path.
pub fn classify_target(raw: &str) -> Result<(RouteClass, &str), TargetError> {
    validate_target(raw)?;
    let path = raw.split('?').next().unwrap_or(raw);
    if path.starts_with("/apps/") {
        validate_app_prefix(path)?;
        Ok((RouteClass::Apps, path))
    } else if path.starts_with("/api/") {
        Ok((RouteClass::Api, path))
    } else {
        Err(TargetError::Forbidden)
    }
}

fn validate_app_prefix(path: &str) -> Result<(), TargetError> {
    if matches!(
        path,
        "/apps/__launch" | "/apps/__launch.js" | "/apps/__launch/exchange"
    ) || path.starts_with("/apps/release/")
        || path.starts_with("/apps/dev/")
    {
        if path == "/apps/release/" || path == "/apps/dev/" {
            return Err(TargetError::Forbidden);
        }
        Ok(())
    } else {
        Err(TargetError::Forbidden)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ApiMethod {
    Get,
    Post,
    Delete,
}

/// Route/method allow-list mirrored from `relay_api_routes` in
/// `xgrass-host/src/router.rs`. Keep these in sync; consistency tests assert
/// every route registered there is represented here.
pub fn api_route_methods(path: &str) -> Option<&'static [ApiMethod]> {
    const GET: &[ApiMethod] = &[ApiMethod::Get];
    const POST: &[ApiMethod] = &[ApiMethod::Post];
    const GET_POST: &[ApiMethod] = &[ApiMethod::Get, ApiMethod::Post];
    const DELETE: &[ApiMethod] = &[ApiMethod::Delete];
    match path {
        "/api/chat"
        | "/api/steer"
        | "/api/abort"
        | "/api/compact"
        | "/api/approval"
        | "/api/question"
        | "/api/mode"
        | "/api/plan-review"
        | "/api/tasks/new"
        | "/api/apps/get"
        | "/api/apps/start"
        | "/api/apps/stop"
        | "/api/apps/open"
        | "/api/apps/close"
        | "/api/apps/send-message"
        | "/api/providers/select"
        | "/api/providers/worker-models"
        | "/api/models/list"
        | "/api/env-status"
        | "/api/appearance"
        | "/api/open-url"
        | "/api/browser-profile/clear"
        | "/api/cua/check"
        | "/api/cua/revoke"
        | "/api/mcp"
        | "/api/mcp/toggle"
        | "/api/skills"
        | "/api/skills/import"
        | "/api/skills/toggle"
        | "/api/apps/install-zip"
        | "/api/apps/export-zip"
        | "/api/apps/uninstall"
        | "/api/keys"
        | "/api/attachment/danmaku/sync" => Some(POST),
        "/api/workspace-entries"
        | "/api/history"
        | "/api/tasks"
        | "/api/kb/page"
        | "/api/attachment"
        | "/api/attachment/archive"
        | "/api/attachment/hls"
        | "/api/attachment/hls/seg"
        | "/api/attachment/cues"
        | "/api/attachment/cues/file"
        | "/api/attachment/danmaku/search"
        | "/api/meta"
        | "/api/schedules"
        | "/api/apps"
        | "/api/apps/logo"
        | "/api/events" => Some(GET),
        "/api/settings" | "/api/providers" => Some(GET_POST),
        _ if dynamic_api_route(path, "/api/tasks/", "/preview", true) => Some(GET),
        _ if dynamic_api_route(path, "/api/tasks/", "/message", true)
            || dynamic_api_route(path, "/api/tasks/", "/mode", true)
            || dynamic_api_route(path, "/api/tasks/", "/compact", true) =>
        {
            Some(POST)
        }
        _ if dynamic_api_route(path, "/api/sub-agents/", "/interrupt", false) => Some(POST),
        _ if dynamic_api_route(path, "/api/providers/", "", false)
            || dynamic_api_route(path, "/api/mcp/", "", false) =>
        {
            Some(DELETE)
        }
        _ => None,
    }
}

fn dynamic_api_route(path: &str, prefix: &str, suffix: &str, numeric: bool) -> bool {
    let Some(rest) = path.strip_prefix(prefix) else {
        return false;
    };
    let Some(id) = rest.strip_suffix(suffix) else {
        return false;
    };
    if id.is_empty() || id.contains('/') {
        return false;
    }
    if numeric {
        id.bytes().all(|b| b.is_ascii_digit())
    } else {
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    }
}

/// Longest accepted percent-decoded `key` of `GET /api/apps/logo`.
pub const LOGO_QUERY_KEY_MAX_BYTES: usize = 160;
/// Longest accepted `rev` of `GET /api/apps/logo`.
pub const LOGO_QUERY_REV_MAX_BYTES: usize = 64;
const LOGO_QUERY_MAX_BYTES: usize = 512;

/// Parsed query of `GET /api/apps/logo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoQuery {
    /// Percent-decoded app key candidate (`[A-Za-z0-9:_-]{1,160}`). Only the
    /// character set is checked here; the Harness validates the key shape and
    /// answers a malformed key with `400 invalid_input`.
    pub key: String,
    /// Optional opaque revision (`[A-Za-z0-9._-]{1,64}`); an empty `rev=` is
    /// treated as absent.
    pub rev: Option<String>,
}

/// Strict parser shared by the relay policy and the Harness handler: exactly
/// one `key` and at most one `rev`, no other parameter, no duplicates, no
/// separators or traversal characters after one percent-decoding pass.
pub fn parse_logo_query(query: Option<&str>) -> Option<LogoQuery> {
    let query = query?;
    if query.is_empty() || query.len() > LOGO_QUERY_MAX_BYTES {
        return None;
    }
    let mut key: Option<String> = None;
    let mut rev: Option<String> = None;
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=')?;
        match name {
            "key" => {
                if key.is_some() {
                    return None;
                }
                let decoded = decode_hex(value, false).ok()?;
                let valid = !decoded.is_empty()
                    && decoded.len() <= LOGO_QUERY_KEY_MAX_BYTES
                    && decoded
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'));
                if !valid {
                    return None;
                }
                key = Some(decoded);
            }
            "rev" => {
                if rev.is_some() {
                    return None;
                }
                let valid = value.len() <= LOGO_QUERY_REV_MAX_BYTES
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
                if !valid {
                    return None;
                }
                rev = Some(value.to_string());
            }
            _ => return None,
        }
    }
    Some(LogoQuery {
        key: key?,
        rev: rev.filter(|value| !value.is_empty()),
    })
}

/// Check method + target against the strict allow-list.
pub fn is_allowed_api_request(method: &str, raw_target: &str) -> bool {
    let Ok((RouteClass::Api, path)) = classify_target(raw_target) else {
        return false;
    };
    let Some(methods) = api_route_methods(path) else {
        return false;
    };
    // The logo route carries its whole input in the query; refuse anything but
    // the exact `key` / optional `rev` shape before it reaches the Harness.
    if path == "/api/apps/logo"
        && parse_logo_query(raw_target.split_once('?').map(|(_, query)| query)).is_none()
    {
        return false;
    }
    match method {
        "GET" => methods.contains(&ApiMethod::Get),
        "HEAD" => methods.contains(&ApiMethod::Get),
        "POST" => methods.contains(&ApiMethod::Post),
        "DELETE" => methods.contains(&ApiMethod::Delete),
        "OPTIONS" => true,
        _ => false,
    }
}

pub fn is_allowed_app_request(method: &str, raw_target: &str) -> bool {
    let Ok((RouteClass::Apps, path)) = classify_target(raw_target) else {
        return false;
    };
    // The per-app UI state document is read with GET and replaced with PUT; it
    // takes no query and no other write method (POST/PATCH/DELETE).
    if is_host_state_path(path) {
        return !raw_target.contains('?') && matches!(method, "GET" | "HEAD" | "PUT" | "OPTIONS");
    }
    match (method, path) {
        ("GET" | "HEAD", "/apps/__launch" | "/apps/__launch.js") => true,
        ("POST", "/apps/__launch/exchange") => true,
        ("GET" | "HEAD" | "POST" | "OPTIONS", _) if is_app_subtree(path) => true,
        ("PUT" | "PATCH" | "DELETE", _) if is_controlled_app_write(method, path) => true,
        _ => false,
    }
}

/// `/apps/release/{id}/host/state` or `/apps/dev/{numeric task}/{id}/host/state`
/// (exact path; the Harness gateway serves `GET`/`PUT` there).
fn is_host_state_path(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("/apps/release/") {
        return rest
            .strip_suffix("/host/state")
            .is_some_and(|id| !id.is_empty() && !id.contains('/'));
    }
    if let Some(rest) = path.strip_prefix("/apps/dev/") {
        return rest.strip_suffix("/host/state").is_some_and(|ids| {
            let mut parts = ids.split('/');
            matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(task), Some(id), None)
                    if !task.is_empty()
                        && task.bytes().all(|b| b.is_ascii_digit())
                        && !id.is_empty()
            )
        });
    }
    false
}

fn is_app_subtree(path: &str) -> bool {
    path.starts_with("/apps/release/") || path.starts_with("/apps/dev/")
}

/// Split `/apps/{channel}/...` into `(channel-tail, app-id, remainder)` where
/// remainder has no leading slash. Release ids use one segment; dev apps use
/// `{taskId}/{id}`. Empty/traversal segments were already rejected by
/// `validate_target`.
fn app_route_parts(path: &str) -> Option<(&'static str, &str, &str)> {
    if let Some(rest) = path.strip_prefix("/apps/release/") {
        let (id, remainder) = rest.split_once('/').unwrap_or((rest, ""));
        if id.is_empty() || remainder.is_empty() {
            return None;
        }
        return Some(("release", id, remainder));
    }
    if let Some(rest) = path.strip_prefix("/apps/dev/") {
        let (task, rest) = rest.split_once('/')?;
        let (id, remainder) = rest.split_once('/')?;
        if task.is_empty() || id.is_empty() || remainder.is_empty() {
            return None;
        }
        return Some(("dev", id, remainder));
    }
    None
}

fn is_controlled_app_write(method: &str, path: &str) -> bool {
    let Some((channel, id, rest)) = app_route_parts(path) else {
        return false;
    };
    // Service-type applications may only write under their controlled
    // `/service/...` subtree; root paths are never part of the relay policy.
    if rest == "service" || rest.starts_with("service/") {
        return true;
    }
    if channel != "release" {
        return false;
    }
    // Host-capability release tree convention: `{METHOD} /apps/release/{id}/{id}/...`.
    if rest == id || rest.starts_with(&format!("{id}/")) {
        return true;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    match segments.as_slice() {
        ["browser", "tabs", tab] if !tab.is_empty() => method == "DELETE",
        ["pty", "sessions", session] if !session.is_empty() => method == "DELETE",
        _ => false,
    }
}

fn classified_apps_path(raw_target: &str) -> Option<&str> {
    match classify_target(raw_target) {
        Ok((RouteClass::Apps, path)) => Some(path),
        _ => None,
    }
}

/// Gateway prefixes under `/apps/release/{id}/` that are never a host-capability
/// API. Tokens must not be forwarded onto static UI, PTY, host settings, or
/// the inbox. PTY keeps the `ptyAccess` query parameter instead.
const RESERVED_RELEASE_SEGMENTS: &[&str] = &["ui", "pty", "host", "messages", "focus"];

fn is_capability_id(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes
            .first()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
        && !RESERVED_RELEASE_SEGMENTS.contains(&raw)
}

/// Parse `x-{capability}-access`. Capability ids match builtin app ids:
/// lowercase `[a-z0-9][a-z0-9_-]{0,63}`, excluding reserved gateway segments.
pub fn host_access_capability(header: &str) -> Option<&str> {
    let header = header.trim();
    if header.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let rest = header.strip_prefix("x-")?.strip_suffix("-access")?;
    is_capability_id(rest).then_some(rest)
}

/// Relayed `x-{id}-access` may only accompany the matching host-capability
/// tree. Callers pass a validated target with any node path prefix already
/// removed.
///
/// Convention (builtin app id == capability name):
/// - `GET /apps/release/{id}/focus`
/// - `{METHOD} /apps/release/{id}/{id}/{+rest}`
///
/// New host-capability apps follow this layout. The relay does not keep a
/// per-app route or method list. Dev apps, UI, PTY, host settings and inbox
/// never receive the header. Host still validates the token for that run.
pub fn allows_host_access_header(header: &str, method: &str, raw_target: &str) -> bool {
    let Some(cap) = host_access_capability(header) else {
        return false;
    };
    let Some(path) = classified_apps_path(raw_target) else {
        return false;
    };
    let Some(rest) = path.strip_prefix("/apps/release/") else {
        return false;
    };
    let mut parts = rest.split('/');
    let Some(app_id) = parts.next() else {
        return false;
    };
    if app_id != cap {
        return false;
    }
    match parts.next() {
        Some("focus") => method == "GET" && parts.next().is_none(),
        Some(segment) if segment == cap => {
            // The capability root (`/apps/release/{id}/{id}`) is the API base
            // for apps whose list/create endpoint lives at `/`; nested paths
            // must not contain empty segments.
            let tail: Vec<&str> = parts.collect();
            tail.iter().all(|part| !part.is_empty())
        }
        _ => false,
    }
}

pub fn allows_tasks_access_header(method: &str, raw_target: &str) -> bool {
    allows_host_access_header("x-tasks-access", method, raw_target)
}

pub fn allows_library_access_header(method: &str, raw_target: &str) -> bool {
    allows_host_access_header("x-library-access", method, raw_target)
}

pub fn allows_knowledge_access_header(method: &str, raw_target: &str) -> bool {
    allows_host_access_header("x-knowledge-access", method, raw_target)
}

pub fn allows_browser_access_header(method: &str, raw_target: &str) -> bool {
    allows_host_access_header("x-browser-access", method, raw_target)
}

pub fn path_allows_head(raw_target: &str) -> bool {
    let Ok((_, path)) = classify_target(raw_target) else {
        return false;
    };
    if path.starts_with("/apps/") {
        return true;
    }
    api_route_methods(path).is_some_and(|methods| methods.contains(&ApiMethod::Get))
}

pub fn path_allows_options(raw_target: &str) -> bool {
    let Ok((_, path)) = classify_target(raw_target) else {
        return false;
    };
    if path.starts_with("/apps/") {
        return true;
    }
    api_route_methods(path).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_list_matches_methods_and_rejects_management_or_unknown() {
        assert!(is_allowed_api_request("POST", "/api/chat"));
        assert!(!is_allowed_api_request("GET", "/api/chat"));
        assert!(is_allowed_api_request("GET", "/api/meta"));
        assert!(is_allowed_api_request("HEAD", "/api/meta"));
        assert!(is_allowed_api_request("OPTIONS", "/api/meta"));
        assert!(is_allowed_api_request("GET", "/api/events?since=12"));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment?path=%2Ftmp%2Fa%20b.png"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/archive?path=C%3A%5CUsers%5CAdministrator%5Cuploads%5Cbundle.zip"
        ));
        assert!(is_allowed_api_request(
            "OPTIONS",
            "/api/attachment/archive?path=C%3A%5CUsers%5CAdministrator%5Cuploads%5Cbundle.zip"
        ));
        assert!(!is_allowed_api_request("POST", "/api/attachment/archive"));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/hls?path=%2Ftmp%2Fclip.mp4"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/hls/seg?path=%2Ftmp%2Fclip.mp4&name=seg_00000.ts"
        ));
        assert!(!is_allowed_api_request("POST", "/api/attachment/hls"));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/cues?path=%2Ftmp%2Fclip.mp4"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/cues/file?path=%2Ftmp%2Fclip.mp4&id=sidecar%3Alrc"
        ));
        assert!(!is_allowed_api_request("POST", "/api/attachment/cues"));
        assert!(is_allowed_api_request(
            "GET",
            "/api/attachment/danmaku/search?path=%2Ftmp%2Fclip.mp4&q=%E5%B7%A8%E4%BA%BA"
        ));
        assert!(!is_allowed_api_request(
            "POST",
            "/api/attachment/danmaku/search"
        ));
        assert!(is_allowed_api_request(
            "POST",
            "/api/attachment/danmaku/sync"
        ));
        assert!(!is_allowed_api_request(
            "GET",
            "/api/attachment/danmaku/sync"
        ));
        for name in [
            "file.jpg",
            "file.png",
            "file.pdf",
            "file.docx",
            "file.xlsx",
            "file.pptx",
            "file.mp4",
            "file.mp3",
            "file.md",
            "file.zip",
        ] {
            let target =
                format!("/api/attachment?path=C%3A%5CUsers%5CAdministrator%5Cuploads%5C{name}");
            assert!(is_allowed_api_request("GET", &target), "{target}");
            assert!(is_allowed_api_request("OPTIONS", &target), "{target}");
        }
        assert!(is_allowed_api_request(
            "GET",
            "/api/workspace-entries?q=C%3A%5CUsers%5Cfoo&limit=20"
        ));
        assert!(is_allowed_api_request("GET", "/api/tasks"));
        assert!(is_allowed_api_request("GET", "/api/tasks?beforeId=12"));
        assert!(!is_allowed_api_request("POST", "/api/tasks"));
        assert!(is_allowed_api_request("GET", "/api/tasks/42/preview"));
        assert!(is_allowed_api_request(
            "GET",
            "/api/tasks/42/preview?view=meta"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/tasks/42/preview?view=outline"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/tasks/42/preview?view=full"
        ));
        assert!(is_allowed_api_request(
            "GET",
            "/api/tasks/42/preview?view=turn&seq=2"
        ));
        assert!(!is_allowed_api_request("GET", "/api/tasks/abc/preview"));
        assert!(is_allowed_api_request("POST", "/api/tasks/42/message"));
        assert!(is_allowed_api_request("POST", "/api/tasks/42/mode"));
        assert!(is_allowed_api_request("POST", "/api/tasks/42/compact"));
        assert!(!is_allowed_api_request("GET", "/api/tasks/42/message"));
        assert!(!is_allowed_api_request("GET", "/api/tasks/42/mode"));
        assert!(!is_allowed_api_request("GET", "/api/tasks/42/compact"));
        assert!(!is_allowed_api_request("POST", "/api/tasks/abc/message"));
        assert!(!is_allowed_api_request("POST", "/api/tasks/abc/mode"));
        assert!(!is_allowed_api_request("POST", "/api/tasks/abc/compact"));
        assert!(!is_allowed_api_request(
            "POST",
            "/api/tasks/42/message/extra"
        ));
        assert!(is_allowed_api_request(
            "POST",
            "/api/sub-agents/agent-1/interrupt"
        ));
        assert!(is_allowed_api_request("POST", "/api/keys"));
        for (method, path) in [
            ("POST", "/api/providers"),
            ("POST", "/api/providers/select"),
            ("OPTIONS", "/api/providers/select"),
            ("POST", "/api/providers/worker-models"),
            ("DELETE", "/api/providers/opencode-go"),
            ("POST", "/api/settings"),
            ("POST", "/api/models/list"),
            ("POST", "/api/env-status"),
            ("POST", "/api/appearance"),
            ("POST", "/api/open-url"),
            ("POST", "/api/browser-profile/clear"),
            ("POST", "/api/cua/check"),
            ("POST", "/api/cua/revoke"),
            ("POST", "/api/mcp"),
            ("POST", "/api/mcp/toggle"),
            ("DELETE", "/api/mcp/my-server"),
            ("POST", "/api/skills"),
            ("POST", "/api/skills/import"),
            ("POST", "/api/skills/toggle"),
            ("POST", "/api/apps/install-zip"),
            ("POST", "/api/apps/export-zip"),
            ("POST", "/api/apps/uninstall"),
        ] {
            assert!(is_allowed_api_request(method, path), "{method} {path}");
        }
        for (method, path) in [
            ("GET", "/api/keys"),
            ("GET", "/api/mcp"),
            ("POST", "/api/mcp/my-server"),
            ("GET", "/api/mcp/my-server"),
            ("GET", "/api/skills"),
            ("GET", "/api/skills/import"),
            ("POST", "/api/apps/uninstall/extra"),
            ("POST", "/api/node/keys"),
            ("GET", "/api/node"),
            ("GET", "/api/node/keys"),
            ("POST", "/api/node/shutdown"),
            ("GET", "/api/cua/check"),
            ("POST", "/api/skills/open-dir"),
            ("GET", "/internal/caddy/ask"),
            ("GET", "/health"),
            ("GET", "/v1/keys"),
            ("GET", "/_xgrass/internal/frp-probe"),
            ("GET", "/api/unknown"),
            ("CONNECT", "/api/meta"),
            ("PUT", "/api/meta"),
            ("DELETE", "/api/providers"),
            ("GET", "/api/providers/select"),
        ] {
            assert!(!is_allowed_api_request(method, path), "{method} {path}");
        }
    }

    #[test]
    fn new_draft_task_route_is_post_only() {
        assert!(is_allowed_api_request("POST", "/api/tasks/new"));
        assert!(is_allowed_api_request("OPTIONS", "/api/tasks/new"));
        for (method, path) in [
            ("GET", "/api/tasks/new"),
            ("DELETE", "/api/tasks/new"),
            ("PUT", "/api/tasks/new"),
            ("POST", "/api/tasks"),
            ("POST", "/api/tasks/start"),
            ("POST", "/api/tasks/new/"),
            ("POST", "/api/tasks/new/extra"),
            ("POST", "/api/tasks/new/message"),
        ] {
            assert!(!is_allowed_api_request(method, path), "{method} {path}");
        }
    }

    #[test]
    fn new_remote_writes_are_allowed_only_for_their_methods() {
        // Remote-allowed write surface used by mobile settings and Launchpad.
        for (method, path) in [
            ("POST", "/api/mcp"),
            ("POST", "/api/mcp/toggle"),
            ("DELETE", "/api/mcp/example"),
            ("POST", "/api/skills"),
            ("POST", "/api/skills/toggle"),
            ("POST", "/api/skills/import"),
            ("POST", "/api/apps/install-zip"),
            ("POST", "/api/apps/export-zip"),
            ("POST", "/api/apps/uninstall"),
            ("POST", "/api/browser-profile/clear"),
            ("POST", "/api/cua/check"),
            ("POST", "/api/cua/revoke"),
        ] {
            assert!(is_allowed_api_request(method, path), "{method} {path}");
        }
        // Local-only management and removed desktop helpers stay unreachable.
        for (method, path) in [
            ("GET", "/api/node/keys"),
            ("POST", "/api/node/keys"),
            ("POST", "/api/node/keys/k1/reveal"),
            ("GET", "/api/node/status"),
            ("PATCH", "/api/node/name"),
            ("POST", "/api/node/shutdown"),
            ("POST", "/api/skills/open-dir"),
            ("GET", "/api/skills/open-dir"),
        ] {
            assert!(!is_allowed_api_request(method, path), "{method} {path}");
        }
    }

    #[test]
    fn target_validation_rejects_smuggling_but_keeps_attachment_query() {
        for bad in [
            "",
            "api/meta",
            "//evil.example/api/meta",
            "http://evil.example/api/meta",
            "/api/../api/meta",
            "/api/%2e%2e/api/meta",
            "/api/%2Fmeta",
            "/api/a%5cb",
            "/api/a\\b",
            "/api/%252e%252e/x",
            "/api/meta#frag",
            "/api/a//b",
            "/api/meta?x=%00",
            "/api/meta?x=%zz",
            "/api/meta?x=%252e%252e",
            "/api/meta\r\nX: y",
        ] {
            assert!(validate_target(bad).is_err(), "{bad:?}");
        }
        assert!(validate_target("/api/attachment?path=%2Ftmp%2Fa%20b.png").is_ok());
        for name in ["file.jpg", "notes.pdf", "deck.pptx", "clip.mp4"] {
            let encoded = format!(
                "/api/attachment?path=C%3A%5CUsers%5CAdministrator%5C.xgrass-chat%5Cuploads%5C{name}"
            );
            assert!(validate_target(&encoded).is_ok(), "{encoded}");
        }
        assert!(validate_target(
            "/api/attachment?path=C:\\Users\\Administrator\\uploads\\file.pdf"
        )
        .is_ok());
        assert!(validate_target(
            "/api/attachment/archive?path=C%3A%5CUsers%5CAdministrator%5Cuploads%5Cbundle.zip"
        )
        .is_ok());
        assert!(validate_target("/api/workspace-entries?q=src%5Cmain.rs&limit=8").is_ok());
        assert!(validate_target("/api/meta?x=a%5cb").is_ok());
        assert!(validate_target("/apps/release/demo/index.html?access=abc%20def").is_ok());
        assert!(validate_target("/apps/release/demo/service/").is_ok());
        assert!(validate_target("/apps/dev/7/demo/service/api/x").is_ok());
        assert!(is_allowed_app_request("PUT", "/apps/release/demo/service/"));
        assert!(validate_target("/api/meta/").is_err());
        assert!(classify_target("/apps/release/").is_err());
        assert!(classify_target("/apps/other/x").is_err());
        assert!(is_allowed_app_request("POST", "/apps/__launch/exchange"));
        assert!(!is_allowed_app_request("POST", "/apps/__launch"));
        assert!(is_allowed_app_request("GET", "/apps/__launch"));
        assert!(is_allowed_app_request("HEAD", "/apps/__launch"));
        assert!(is_allowed_app_request("GET", "/apps/__launch.js"));
        assert!(is_allowed_app_request("HEAD", "/apps/__launch.js"));
        assert!(is_allowed_app_request("GET", "/apps/__launch?ready=1"));
        assert!(!is_allowed_app_request(
            "GET",
            "/n/xgrass-test/apps/__launch"
        ));
        assert!(!is_allowed_app_request("GET", "/apps/__launch/"));
        assert!(!is_allowed_app_request("GET", "/apps/__launch/exchange"));

        // Controlled app writes: library schema/metadata/delete, PTY/browser
        // close, host capability trees and service subtrees only.
        assert!(is_allowed_app_request(
            "PUT",
            "/apps/release/library/library/schema"
        ));
        assert!(is_allowed_app_request(
            "PATCH",
            "/apps/release/library/library/documents/doc-1/metadata"
        ));
        assert!(is_allowed_app_request(
            "DELETE",
            "/apps/release/library/library/documents/doc-1"
        ));
        assert!(is_allowed_app_request(
            "DELETE",
            "/apps/release/terminal/pty/sessions/session-1"
        ));
        assert!(is_allowed_app_request(
            "DELETE",
            "/apps/release/browser/browser/tabs/tab-1"
        ));
        assert!(is_allowed_app_request(
            "PUT",
            "/apps/release/demo/service/api/items/1"
        ));
        assert!(is_allowed_app_request(
            "PATCH",
            "/apps/dev/7/demo/service/api/items/1"
        ));
        assert!(is_allowed_app_request(
            "DELETE",
            "/apps/dev/7/demo/service/x"
        ));
        for (method, target) in [
            ("PUT", "/apps/release/library/schema"),
            ("PATCH", "/apps/release/library/documents/doc-1/metadata"),
            ("DELETE", "/apps/release/library/documents/doc-1"),
            ("PUT", "/apps/dev/7/demo/ui/index.html"),
            ("DELETE", "/apps/release/terminal/pty/sessions"),
            ("PUT", "/apps/release/terminal/pty/sessions/session-1"),
            ("DELETE", "/apps/release/browser/tabs/tab-1"),
            ("POST", "/apps/release__launch/exchange"),
        ] {
            assert!(!is_allowed_app_request(method, target), "{method} {target}");
        }
    }

    #[test]
    fn host_state_route_allows_only_get_head_put_options_without_a_query() {
        for target in [
            "/apps/release/notes/host/state",
            "/apps/dev/7/notes/host/state",
            "/apps/release/my_app-1/host/state",
        ] {
            for method in ["GET", "HEAD", "PUT", "OPTIONS"] {
                assert!(is_allowed_app_request(method, target), "{method} {target}");
            }
            for method in ["POST", "DELETE", "PATCH", "CONNECT", "TRACE", "get"] {
                assert!(!is_allowed_app_request(method, target), "{method} {target}");
            }
            // Any query is refused for every method.
            for method in ["GET", "PUT", "OPTIONS"] {
                for suffix in ["?x=1", "?", "?revision=2", "?path=%2Fetc%2Fpasswd"] {
                    let with_query = format!("{target}{suffix}");
                    assert!(
                        !is_allowed_app_request(method, &with_query),
                        "{method} {with_query}"
                    );
                }
            }
        }
        // Not the exact state path: no PUT, whatever the shape.
        for target in [
            "/apps/release/notes/host/state/",
            "/apps/release/notes/host/state/extra",
            "/apps/release/notes/host/states",
            "/apps/release/notes/host",
            "/apps/release/notes/host/settings",
            "/apps/release/host/state",
            "/apps/release//host/state",
            "/apps/release/a/b/host/state",
            "/apps/dev/abc/notes/host/state",
            "/apps/dev/7/host/state",
            "/apps/dev//notes/host/state",
            "/apps/dev/7/a/b/host/state",
            "/apps/release/notes/%68ost/state",
        ] {
            assert!(!is_allowed_app_request("PUT", target), "PUT {target}");
        }
        // Traversal and encoded separators never reach the Harness.
        for target in [
            "/apps/release/notes/../other/host/state",
            "/apps/release/../host/state",
            "/apps/release/%2e%2e/host/state",
            "/apps/release/notes%2f..%2fother/host/state",
            "/apps/release/notes\\..\\other/host/state",
            "/apps/dev/7/../8/notes/host/state",
            "/n/xgrass-test/apps/release/notes/host/state",
        ] {
            for method in ["GET", "PUT"] {
                assert!(!is_allowed_app_request(method, target), "{method} {target}");
            }
        }
        // The capability header is never forwarded onto host routes.
        assert!(!allows_host_access_header(
            "x-notes-access",
            "PUT",
            "/apps/release/notes/host/state"
        ));
    }

    #[test]
    fn host_access_header_follows_release_capability_tree() {
        assert_eq!(host_access_capability("x-notes-access"), Some("notes"));
        assert_eq!(host_access_capability("x-my_app-access"), Some("my_app"));
        assert!(host_access_capability("x-pty-access").is_none());
        assert!(host_access_capability("x-ui-access").is_none());
        assert!(host_access_capability("x-host-access").is_none());
        assert!(host_access_capability("x-Library-access").is_none());
        assert!(host_access_capability("x-access").is_none());

        for (header, method, target) in [
            (
                "x-tasks-access",
                "GET",
                "/apps/release/tasks/tasks/board?limit=20",
            ),
            ("x-tasks-access", "HEAD", "/apps/release/tasks/tasks/events"),
            ("x-tasks-access", "GET", "/apps/release/tasks/focus?after=1"),
            (
                "x-library-access",
                "POST",
                "/apps/release/library/library/search",
            ),
            (
                "x-library-access",
                "PATCH",
                "/apps/release/library/library/documents/doc-1/metadata",
            ),
            (
                "x-browser-access",
                "DELETE",
                "/apps/release/browser/browser/tabs/tab-1",
            ),
            (
                "x-browser-access",
                "GET",
                "/apps/release/browser/browser/stream",
            ),
            ("x-notes-access", "PUT", "/apps/release/notes/notes/items/a"),
        ] {
            assert!(
                allows_host_access_header(header, method, target),
                "{header} {method} {target}"
            );
        }
        for (header, method, target) in [
            ("x-tasks-access", "POST", "/apps/release/tasks/focus"),
            (
                "x-tasks-access",
                "GET",
                "/apps/release/tasks/ui/ui/index.html",
            ),
            ("x-tasks-access", "GET", "/apps/release/other/tasks/board"),
            (
                "x-library-access",
                "GET",
                "/apps/release/library/ui/ui/index.html",
            ),
            ("x-library-access", "GET", "/apps/release/tasks/tasks/board"),
            ("x-pty-access", "GET", "/apps/release/terminal/pty/sessions"),
            ("x-notes-access", "GET", "/apps/release/notes/host/settings"),
            ("x-notes-access", "GET", "/apps/dev/7/notes/notes/items"),
            ("x-tasks-access", "GET", "/apps/release/tasks/tasks/"),
            ("x-tasks-access", "GET", "/apps/release/tasks/tasks/board/"),
            (
                "x-notes-access",
                "GET",
                "/n/xgrass-test/apps/release/notes/notes/items",
            ),
            ("x-browser-access", "GET", "/apps/__launch"),
            ("x-tasks-access", "GET", "/api/tasks/12/preview"),
        ] {
            assert!(
                !allows_host_access_header(header, method, target),
                "{header} {method} {target}"
            );
        }
    }

    #[test]
    fn tasks_library_browser_headers_keep_existing_capability_paths() {
        assert!(allows_tasks_access_header(
            "GET",
            "/apps/release/tasks/tasks/board"
        ));
        assert!(allows_library_access_header(
            "GET",
            "/apps/release/library/focus"
        ));
        assert!(allows_browser_access_header(
            "POST",
            "/apps/release/browser/browser/tabs"
        ));
        assert!(!allows_tasks_access_header(
            "GET",
            "/apps/release/tasks/focus/extra"
        ));
        assert!(!allows_library_access_header(
            "GET",
            "/apps/dev/7/library/library/documents"
        ));
        assert!(allows_host_access_header(
            "x-library-access",
            "GET",
            "/apps/release/library/library"
        ));
        assert!(!allows_browser_access_header(
            "GET",
            "/apps/release/browser/ui/ui/index.html"
        ));
        assert!(allows_knowledge_access_header(
            "POST",
            "/apps/release/knowledge/knowledge/uploads"
        ));
        assert!(allows_knowledge_access_header(
            "GET",
            "/apps/release/knowledge/focus"
        ));
        assert!(!allows_knowledge_access_header(
            "POST",
            "/apps/release/library/library/documents"
        ));
        assert!(!allows_knowledge_access_header(
            "GET",
            "/apps/dev/1/knowledge/knowledge/collections"
        ));
        // Schedule host API follows the same release capability convention,
        // including its root endpoint.
        assert!(allows_host_access_header(
            "x-schedule-access",
            "GET",
            "/apps/release/schedule/schedule"
        ));
        assert!(allows_host_access_header(
            "x-schedule-access",
            "PATCH",
            "/apps/release/schedule/schedule/abc"
        ));
        assert!(allows_host_access_header(
            "x-schedule-access",
            "GET",
            "/apps/release/schedule/focus"
        ));
        assert!(allows_host_access_header(
            "x-schedule-access",
            "DELETE",
            "/apps/release/schedule/schedule/abc"
        ));
        assert!(!allows_host_access_header(
            "x-schedule-access",
            "GET",
            "/apps/release/schedule/ui/ui/index.html"
        ));
        assert!(!allows_host_access_header(
            "x-schedule-access",
            "GET",
            "/apps/dev/7/schedule/schedule"
        ));
        assert!(!allows_host_access_header(
            "x-schedule-access",
            "GET",
            "/apps/release/tasks/tasks/board"
        ));
        assert!(is_allowed_app_request(
            "POST",
            "/apps/release/knowledge/knowledge/uploads/abc/complete"
        ));
        assert!(is_allowed_app_request(
            "DELETE",
            "/apps/release/knowledge/knowledge/documents/kb-1"
        ));
        assert!(!is_allowed_app_request(
            "PUT",
            "/apps/release/knowledge/ui/ui/app.js"
        ));
    }

    #[test]
    fn app_logo_route_allows_only_get_with_a_strict_query() {
        let ok_rev64 = format!("/api/apps/logo?key=release%3Ax&rev={}", "a".repeat(64));
        for target in [
            "/api/apps/logo?key=release%3Aterminal",
            "/api/apps/logo?key=release:terminal",
            "/api/apps/logo?key=release%3Aterminal&rev=0123456789ab",
            "/api/apps/logo?rev=a.B_c-9&key=dev%3A7%3Ademo_app",
            "/api/apps/logo?key=release%3Aterminal&rev=",
            // A malformed key shape is the Harness's `400 invalid_input`, not a relay deny.
            "/api/apps/logo?key=nonsense",
            ok_rev64.as_str(),
        ] {
            assert!(is_allowed_api_request("GET", target), "{target}");
            assert!(is_allowed_api_request("HEAD", target), "HEAD {target}");
            assert!(
                is_allowed_api_request("OPTIONS", target),
                "OPTIONS {target}"
            );
            assert!(path_allows_head(target), "{target}");
            assert!(path_allows_options(target), "{target}");
        }
        assert_eq!(
            classify_target("/api/apps/logo?key=release%3Aterminal").unwrap(),
            (RouteClass::Api, "/api/apps/logo")
        );
        assert!(matches!(
            api_route_methods("/api/apps/logo"),
            Some([ApiMethod::Get])
        ));

        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            assert!(
                !is_allowed_api_request(method, "/api/apps/logo?key=release%3Aterminal"),
                "{method}"
            );
        }

        let long_rev = format!("/api/apps/logo?key=release%3Ax&rev={}", "a".repeat(65));
        let long_key = format!("/api/apps/logo?key=release%3A{}", "a".repeat(160));
        let long_query = format!("/api/apps/logo?key=release%3Ax&rev={}", "a".repeat(600));
        for target in [
            // Missing or empty required input.
            "/api/apps/logo",
            "/api/apps/logo?",
            "/api/apps/logo?key=",
            "/api/apps/logo?key",
            "/api/apps/logo?rev=0123456789ab",
            "/api/apps/logo?key=release%3Ax&",
            // Unknown, differently-cased or duplicated parameters.
            "/api/apps/logo?key=release%3Ax&foo=1",
            "/api/apps/logo?key=release%3Ax&path=assets%2Flogo.png",
            "/api/apps/logo?Key=release%3Ax",
            "/api/apps/logo?key=release%3Ax&key=release%3Ay",
            "/api/apps/logo?key=release%3Ax&rev=a&rev=b",
            // Over-long values.
            long_rev.as_str(),
            long_key.as_str(),
            long_query.as_str(),
            // Traversal, separators, controls, double or space encoding.
            "/api/apps/logo?key=release%3A..%2F..%2Fx",
            "/api/apps/logo?key=..%2F..%2Fetc%2Fpasswd",
            "/api/apps/logo?key=release%3Ax%5C..",
            "/api/apps/logo?key=release%3Ax%00",
            "/api/apps/logo?key=release%253Ax",
            "/api/apps/logo?key=release%3Ax%20",
            "/api/apps/logo?key=release%3Ax+",
            "/api/apps/logo?key=release%3Ax#frag",
            "/api/apps/logo?key=release%3Ax&rev=a%2Fb",
            "/api/apps/logo?key=release%3Ax&rev=%2e%2e",
            "/api/apps/logo?key=release%3Ax&rev=a+b",
            "/api/apps/logo?key=release%3Ax&rev=..%2F..",
            // Only the exact path is routed.
            "/api/apps/logo/?key=release%3Ax",
            "/api/apps/logo/x?key=release%3Ax",
            "/api/apps/logos?key=release%3Ax",
        ] {
            assert!(!is_allowed_api_request("GET", target), "{target}");
            assert!(
                !is_allowed_api_request("OPTIONS", target),
                "OPTIONS {target}"
            );
        }
    }

    #[test]
    fn parse_logo_query_decodes_the_key_once_and_normalizes_rev() {
        let parsed = parse_logo_query(Some("key=release%3Aterminal&rev=abc")).unwrap();
        assert_eq!(parsed.key, "release:terminal");
        assert_eq!(parsed.rev.as_deref(), Some("abc"));
        let parsed = parse_logo_query(Some("rev=&key=dev%3A7%3Ademo")).unwrap();
        assert_eq!(parsed.key, "dev:7:demo");
        assert_eq!(parsed.rev, None);
        assert!(parse_logo_query(None).is_none());
        assert!(parse_logo_query(Some("key=a%3")).is_none());
        assert!(parse_logo_query(Some("key=a%zz")).is_none());
    }
}
