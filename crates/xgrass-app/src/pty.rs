//! Host PTY bridge consumed by the loopback gateway. `xgrass-app` stays
//! independent from the harness: core implements [`AppPtyHost`] over the
//! shared `PtyManager` and attaches it at runtime build time.

use std::path::Path;
use std::sync::Arc;

use tokio::sync::mpsc;

/// One raw output chunk forwarded to the terminal UI WebSocket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppPtyOutput {
    Data(Vec<u8>),
    Exit,
}

/// Result of attaching one WebSocket to a user PTY session: the replayable
/// raw snapshot first, then live raw chunks.
pub struct AppPtyAttachment {
    pub snapshot: String,
    pub truncated: bool,
    pub output: mpsc::UnboundedReceiver<AppPtyOutput>,
    /// Aborts the internal forwarding task when the attachment is dropped.
    pub forward_task: Option<tokio::task::AbortHandle>,
}

impl Drop for AppPtyAttachment {
    fn drop(&mut self) {
        if let Some(handle) = self.forward_task.take() {
            handle.abort();
        }
    }
}

/// One live user PTY session. The gateway only reads/writes through this
/// handle; closing the WebSocket never kills the session.
pub trait AppPtySession: Send + Sync {
    fn write_text(&self, text: &str) -> Result<(), String>;
    fn resize(&self, cols: u16, rows: u16) -> Result<(), String>;
    fn attach(&self) -> AppPtyAttachment;
}

/// Per-manager PTY integration supplied by core after the harness runtime is
/// built.
pub trait AppPtyHost: Send + Sync {
    /// Return the live user session for `(app_key, session_id)`, creating it
    /// when missing.
    fn user_session(
        &self,
        app_key: &str,
        session_id: &str,
        cwd: &Path,
    ) -> Result<Arc<dyn AppPtySession>, String>;
    /// List live user session ids for one app, oldest first.
    fn list_user_sessions(&self, app_key: &str) -> Vec<String>;
    /// Close one user session slot. Returns `false` when it does not exist.
    fn close_user_session(&self, app_key: &str, session_id: &str) -> bool;
    /// Close every user and worker session tied to this app key.
    fn close_app(&self, app_key: &str);
}
