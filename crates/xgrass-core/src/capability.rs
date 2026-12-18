//! Worker-only capabilities (browser + computer use).
//!
//! These names are reserved across the whole app:
//! - the pseudo tool names `browser` / `cua` switch a capability on for a
//!   worker class (`class.tools`);
//! - the MCP server names `app-browser-browser` (host Browser) / `cua-driver`
//!   are built in and must never be written to the user's `mcp.json`.
//!
//! The lead pipeline never registers them. `promote` must not be able to grant
//! them either: a worker that reads a hostile page could otherwise give itself
//! permanent desktop control.

/// Pseudo tool that opts a worker class into the built-in Browser app's host
/// MCP tools. The actual tools are exposed under `app-browser-browser`.
pub const BROWSER_TOOL: &str = "browser";
/// Pseudo tool that enables the desktop (CUA) tools.
pub const CUA_TOOL: &str = "cua";
/// Reserved MCP server name for the built-in Browser app's host MCP server.
pub const BROWSER_SERVER: &str = "app-browser-browser";
/// Reserved MCP server name for the CUA driver sidecar.
pub const CUA_SERVER: &str = "cua-driver";

/// Every pseudo tool name owned by the capability layer.
pub const CAPABILITY_TOOLS: [&str; 2] = [BROWSER_TOOL, CUA_TOOL];
/// Every built-in MCP server name.
pub const CAPABILITY_SERVERS: [&str; 2] = [BROWSER_SERVER, CUA_SERVER];

/// Whether `name` is one of the built-in MCP server names.
pub fn is_reserved_server(name: &str) -> bool {
    CAPABILITY_SERVERS
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name.trim()))
}

/// Whether `name` is one of the capability pseudo tools.
pub fn is_capability_tool(name: &str) -> bool {
    CAPABILITY_TOOLS
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(name.trim()))
}

/// Whether a public MCP tool name belongs to a built-in server.
pub fn is_capability_mcp_tool(name: &str) -> bool {
    CAPABILITY_SERVERS.iter().any(|server| {
        name.strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__"))
            .map(|(candidate, _)| candidate.eq_ignore_ascii_case(server))
            .unwrap_or(false)
    })
}

/// Reject a `promote` payload that tries to grant a reserved capability.
///
/// `tools` and `mcp` are optional: `None` means "not part of this patch". The
/// error names the exact offending entry so the model can correct itself.
pub fn validate_promotion(tools: Option<&[String]>, mcp: Option<&[String]>) -> Result<(), String> {
    if let Some(tools) = tools {
        if let Some(name) = tools.iter().find(|name| is_capability_tool(name)) {
            return Err(format!(
                "promote cannot grant the reserved capability tool {name:?}; \
                 only the user can enable browser or desktop control in Settings"
            ));
        }
    }
    if let Some(mcp) = mcp {
        if let Some(name) = mcp.iter().find(|name| is_reserved_server(name)) {
            return Err(format!(
                "promote cannot add the built-in MCP server {name:?}; \
                 only the user can enable browser or desktop control in Settings"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_names_are_case_insensitive() {
        assert!(is_reserved_server("app-browser-browser"));
        assert!(is_reserved_server(" CUA-Driver "));
        assert!(!is_reserved_server("custom-browser"));
        // The legacy Playwright server is retired; only the host browser
        // server name is reserved now.
        assert!(!is_reserved_server("playwright"));
        assert!(is_capability_tool("browser"));
        assert!(is_capability_tool("CUA"));
        assert!(!is_capability_tool("browser_navigate"));
    }

    #[test]
    fn builtin_mcp_tool_prefixes_are_detected() {
        assert!(is_capability_mcp_tool("mcp__app-browser-browser__navigate"));
        assert!(is_capability_mcp_tool("mcp__cua-driver__click"));
        assert!(!is_capability_mcp_tool("mcp__docs__read"));
        assert!(!is_capability_mcp_tool("browser_navigate"));
    }

    #[test]
    fn promotion_rejects_capability_grants() {
        let tools = vec!["read".to_string(), "browser".to_string()];
        let error = validate_promotion(Some(&tools), None).unwrap_err();
        assert!(error.contains("browser"), "{error}");

        let mcp = vec!["cua-driver".to_string()];
        let error = validate_promotion(None, Some(&mcp)).unwrap_err();
        assert!(error.contains("cua-driver"), "{error}");

        let tools = vec!["read".to_string()];
        let mcp = vec!["docs".to_string()];
        assert!(validate_promotion(Some(&tools), Some(&mcp)).is_ok());
    }
}
