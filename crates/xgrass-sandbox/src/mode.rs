//! The three DSH file-effect modes.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SandboxMode {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    DangerFullAccess,
}

impl SandboxMode {
    /// Missing or invalid values fall back to `workspace-write`, matching the
    /// composer's default.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "read-only" | "readonly" | "read_only" => Self::ReadOnly,
            "danger-full-access" | "full" | "full-access" | "danger" => Self::DangerFullAccess,
            _ => Self::WorkspaceWrite,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::WorkspaceWrite => "workspace-write",
            Self::DangerFullAccess => "danger-full-access",
        }
    }

    pub fn is_confined(self) -> bool {
        self != Self::DangerFullAccess
    }
}

impl fmt::Display for SandboxMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_invalid_values_default_to_workspace_write() {
        assert_eq!(SandboxMode::parse(""), SandboxMode::WorkspaceWrite);
        assert_eq!(SandboxMode::parse("bogus"), SandboxMode::WorkspaceWrite);
        assert_eq!(SandboxMode::parse(" READ-ONLY "), SandboxMode::ReadOnly);
        assert_eq!(
            SandboxMode::parse("danger-full-access"),
            SandboxMode::DangerFullAccess
        );
    }
}
