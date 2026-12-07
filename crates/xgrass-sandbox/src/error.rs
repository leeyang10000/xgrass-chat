//! Fail-closed confinement errors.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecErrorKind {
    /// No usable runner (or runner preparation failed). The command never ran.
    Unavailable,
    /// The runner started but reported its own fatal failure. The command never ran.
    RunnerFailed,
    Aborted,
    Timeout,
    Spawn,
}

#[derive(Debug, Clone)]
pub struct ExecError {
    pub kind: ExecErrorKind,
    pub message: String,
}

impl ExecError {
    pub fn new(kind: ExecErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(
            ExecErrorKind::Unavailable,
            format!("SANDBOX_UNAVAILABLE: {}", message.into()),
        )
    }

    pub fn runner_failed(message: impl Into<String>) -> Self {
        Self::new(
            ExecErrorKind::RunnerFailed,
            format!("SANDBOX_UNAVAILABLE: {}", message.into()),
        )
    }

    pub fn aborted() -> Self {
        Self::new(ExecErrorKind::Aborted, "operation aborted")
    }

    pub fn timeout() -> Self {
        Self::new(ExecErrorKind::Timeout, "command timed out")
    }

    pub fn spawn(message: impl Into<String>) -> Self {
        Self::new(ExecErrorKind::Spawn, message)
    }
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExecError {}
