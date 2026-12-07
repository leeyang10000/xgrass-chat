//! The command a confined shell runs.

use std::collections::HashMap;
use std::path::PathBuf;

/// One already-resolved shell invocation. The sandbox wraps this argv; it does
/// not reinterpret the user's command.
#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Explicit environment entries for the child.
    pub env: HashMap<String, String>,
    /// When false, only `env` reaches the child (no inherited process env).
    pub inherit_env: bool,
    /// The program is an MSYS2/Cygwin binary (Git Bash). Windows uses the
    /// compatibility token for it; the Low label and ACL grants still apply.
    pub msys: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}
