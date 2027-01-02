//! Narrow host bridge contracts for built-in apps that use host-owned
//! capabilities beyond ordinary services: the local Browser engine and the
//! shared Library knowledge base. `xgrass-app` never depends on the chat core;
//! core implements these traits and attaches them to [`crate::AppManager`].

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;
use tokio::sync::{broadcast, mpsc};

use crate::error::AppError;

/// One host capability declared by a built-in manifest via `host.<kind>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HostKind {
    Pty,
    Browser,
    Library,
    Tasks,
    Knowledge,
    Schedule,
    Tts,
}

impl HostKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pty => "pty",
            Self::Browser => "browser",
            Self::Library => "library",
            Self::Tasks => "tasks",
            Self::Knowledge => "knowledge",
            Self::Schedule => "schedule",
            Self::Tts => "tts",
        }
    }

    /// A host MCP server uses `command: "host"` and its server `name` must
    /// equal one of the capability kinds.
    pub fn from_mcp_name(name: &str) -> Option<Self> {
        match name.trim() {
            "pty" => Some(Self::Pty),
            "browser" => Some(Self::Browser),
            "library" => Some(Self::Library),
            "tasks" => Some(Self::Tasks),
            "knowledge" => Some(Self::Knowledge),
            "schedule" => Some(Self::Schedule),
            "tts" => Some(Self::Tts),
            _ => None,
        }
    }

    /// Access token field bound to one successful app run.
    pub fn access_kind(self) -> Option<AccessKind> {
        match self {
            Self::Pty => None,
            Self::Browser => Some(AccessKind::Browser),
            Self::Library => Some(AccessKind::Library),
            Self::Tasks => Some(AccessKind::Tasks),
            Self::Knowledge => Some(AccessKind::Knowledge),
            Self::Schedule => Some(AccessKind::Schedule),
            Self::Tts => Some(AccessKind::Tts),
        }
    }
}

/// Kinds of per-run host access capability. PTY keeps its existing
/// `ptyAccess` query parameter. Fragment/header capabilities use the
/// capability id:
/// `# {cap}Access` and `x-{cap}-access` on `/apps/release/{id}/{cap}/…`
/// (TTS is `/tts` even when the app id is `local-models`) plus
/// `GET /apps/release/{id}/focus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccessKind {
    Browser,
    Library,
    Tasks,
    Knowledge,
    Schedule,
    Tts,
}

impl AccessKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Library => "library",
            Self::Tasks => "tasks",
            Self::Knowledge => "knowledge",
            Self::Schedule => "schedule",
            Self::Tts => "tts",
        }
    }

    pub fn fragment_key(self) -> &'static str {
        match self {
            Self::Browser => "browserAccess",
            Self::Library => "libraryAccess",
            Self::Tasks => "tasksAccess",
            Self::Knowledge => "knowledgeAccess",
            Self::Schedule => "scheduleAccess",
            Self::Tts => "ttsAccess",
        }
    }

    pub fn header_name(self) -> &'static str {
        match self {
            Self::Browser => "x-browser-access",
            Self::Library => "x-library-access",
            Self::Tasks => "x-tasks-access",
            Self::Knowledge => "x-knowledge-access",
            Self::Schedule => "x-schedule-access",
            Self::Tts => "x-tts-access",
        }
    }

    /// Access token kind for an app id that follows the `{id}/{id}/…`
    /// convention. Unknown ids have no fragment token.
    pub fn from_app_id(id: &str) -> Option<Self> {
        match id.trim() {
            "browser" => Some(Self::Browser),
            "library" => Some(Self::Library),
            "tasks" => Some(Self::Tasks),
            "knowledge" => Some(Self::Knowledge),
            "schedule" => Some(Self::Schedule),
            "tts" => Some(Self::Tts),
            _ => None,
        }
    }
}

#[cfg(test)]
mod access_kind_tests {
    use super::AccessKind;

    #[test]
    fn access_tokens_follow_capability_id_convention() {
        for kind in [
            AccessKind::Browser,
            AccessKind::Library,
            AccessKind::Tasks,
            AccessKind::Knowledge,
            AccessKind::Schedule,
            AccessKind::Tts,
        ] {
            assert_eq!(kind.header_name(), format!("x-{}-access", kind.as_str()));
            assert_eq!(kind.fragment_key(), format!("{}Access", kind.as_str()));
        }
    }
}

/// Library host requests are resolved by core through the one shared
/// `KbService`. `path` carries `<METHOD> <relative path>` for the documented
/// HTTP operation (for example `GET documents`, `POST search`,
/// `PUT schema`) and `body` is the already-parsed JSON input. Errors use
/// stable `AppError` codes that the gateway maps onto the unified
/// `{code,message}` library error body.
pub trait AppLibraryHost: Send + Sync {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>>;
}

#[derive(Debug, Clone)]
pub struct LibraryHostRequest {
    /// Path below the library host prefix, for example `documents`,
    /// `documents/{id}/pages`, `search` or `schema`.
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Value,
}

/// Knowledge host requests are resolved by core through the one shared
/// `KbService` plus managed-copy upload handling. Same request shape as the
/// Library bridge, mounted at `/apps/release/{id}/knowledge/{*path}`.
pub trait AppKnowledgeHost: Send + Sync {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>>;
}

/// Schedule host requests are resolved by core through the shared
/// `ScheduleStore`. JSON operations share the same request shape as the
/// Library/Knowledge bridges, mounted at `/apps/release/{id}/schedule/{*path}`.
/// `subscribe_changes` returns `()` invalidation notifications only.
pub trait AppScheduleHost: Send + Sync {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>>;
    fn subscribe_changes(&self, app_key: &str) -> Result<broadcast::Receiver<()>, AppError>;
}

/// TTS host requests: status, model download, speak, and voice selection.
/// Mounted at `/apps/release/{id}/tts/{*path}`.
pub trait AppTtsHost: Send + Sync {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: LibraryHostRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send + 'a>>;
}

pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One versioned outbound Host API request made by an app service. The
/// gateway has already authenticated the service token, verified that the app
/// is running in its current generation and that the manifest declared the
/// capability. Implementations must still validate body shape and authorize
/// the specific action.
#[derive(Debug, Clone)]
pub struct HostApiRequest {
    /// Declared capability name, for example `tasks.snapshot` or `browser.tabs`.
    pub capability: String,
    pub method: String,
    pub query: Vec<(String, String)>,
    pub body: Value,
}

/// Generic Host API dispatcher attached by core. `xgrass-app` handles the
/// protocol built-ins (`identity.read`, `settings.read`, `messages.deliver`)
/// itself and forwards every other declared capability here.
pub trait AppHostApi: Send + Sync {
    fn handle<'a>(
        &'a self,
        app_key: &'a str,
        request: HostApiRequest,
    ) -> HostFuture<'a, Result<Value, AppError>>;
}

/// Tasks host bridge. The built-in Tasks app is a read-only projection of the
/// chat core's task tables and child-session checklists; it can never mutate
/// tasks through this bridge. `board` returns the already-whitelisted snapshot
/// JSON (directly, without a `data` wrapper). `subscribe_changes` returns a
/// receiver that emits `()` invalidation notifications only — never chat
/// content, task text, tokens or paths.
pub trait AppTasksHost: Send + Sync {
    fn board<'a>(&'a self, app_key: &'a str) -> HostFuture<'a, Result<Value, AppError>>;
    fn subscribe_changes(&self, app_key: &str) -> Result<broadcast::Receiver<()>, AppError>;
}

/// One outbound browser-stream payload. Control messages stay ordered JSON;
/// JPEG previews may use the versioned binary envelope when the client
/// negotiated it, or the legacy JSON `frame` message otherwise.
#[derive(Debug, Clone)]
pub enum BrowserStreamMessage {
    Json(Value),
    Binary(Vec<u8>),
}

/// Receiver-side channels for one browser stream subscription. Control and
/// replaceable preview frames are split so a slow preview connection can never
/// delay or reorder control messages (and vice versa).
#[derive(Debug, Clone)]
pub struct BrowserStreamOutbound {
    pub control: mpsc::Sender<Value>,
    pub frames: mpsc::Sender<BrowserStreamMessage>,
}

/// Negotiated stream behavior supplied by the authenticated gateway.
#[derive(Debug, Clone, Default)]
pub struct BrowserStreamOptions {
    /// Send JPEG frames in the versioned binary envelope and require draw
    /// acknowledgements (default adaptive pause/restart and visibility controls).
    pub binary_frames: bool,
    /// The connection traverses the shared relay tunnel, so outbound preview
    /// bytes must stay inside the relay media budget.
    pub relay: bool,
}

/// Browser host control surface. All tabs are opaque host-issued ids; the
/// gateway never exposes CDP endpoints, targets or raw session identifiers.
pub trait AppBrowserHost: Send + Sync {
    /// `GET tabs` - tabs visible to the user UI.
    fn list_tabs<'a>(&'a self, app_key: &'a str) -> HostFuture<'a, Result<Value, AppError>>;
    /// `POST tabs` - create a new user tab (optionally with an initial URL).
    fn create_tab<'a>(
        &'a self,
        app_key: &'a str,
        body: Value,
    ) -> HostFuture<'a, Result<Value, AppError>>;
    /// `DELETE tabs/:id` - close one user-visible tab.
    fn delete_tab<'a>(
        &'a self,
        app_key: &'a str,
        tab_id: &'a str,
    ) -> HostFuture<'a, Result<Value, AppError>>;
    /// Open one stream subscription after gateway authentication. Returns the
    /// sender the gateway uses to forward whitelisted client messages. The
    /// host spawns its own task that writes server events into `outbound`;
    /// slow consumers keep only the newest pending frame while still
    /// acknowledging CDP frames. The task ends when the sender or `outbound`
    /// is dropped or the run revoked.
    fn subscribe(
        &self,
        app_key: &str,
        outbound: BrowserStreamOutbound,
        options: BrowserStreamOptions,
    ) -> Result<mpsc::Sender<Value>, AppError>;
    /// Stop/restart/failure cleanup: disconnect streams and release tabs tied
    /// to this app run.
    fn close_app(&self, app_key: &str);
    /// Process exit cleanup: gracefully close browsers, wait for profile flush.
    fn shutdown(&self);
    /// Capabilities declared in `auth_ok`. Unknown values are ignored by old
    /// clients; WebRTC is omitted unless this node both allows and can encode.
    fn stream_capabilities(&self) -> Vec<String> {
        vec!["binary-jpeg-v1".into(), "visibility-v1".into()]
    }
}

/// Shared helper for parsing simple host access headers and query values.
pub fn match_access_token(expected: Option<&str>, provided: Option<&str>) -> bool {
    match (expected, provided) {
        (Some(expected), Some(provided)) if !expected.is_empty() => {
            // Constant-time comparison is overkill for a random per-run token
            // on loopback, but avoid early-exit differences cheaply.
            let a = expected.as_bytes();
            let b = provided.trim().as_bytes();
            if a.len() != b.len() {
                return false;
            }
            let mut diff = 0u8;
            for (x, y) in a.iter().zip(b) {
                diff |= x ^ y;
            }
            diff == 0
        }
        _ => false,
    }
}
