//! MCP client manager, on-demand tool loading, and resource tools.
//!
//! Every configured server initially exposes only
//! `mcp__{server}__load_tools`. Calling it connects the server, lists its
//! tools, and makes them visible on the next request. Resource tools are always
//! stateless and name their server explicitly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
#[cfg(unix)]
use process_wrap::tokio::{CommandWrap, KillOnDrop};
use rmcp::model::{CallToolRequestParams, ReadResourceRequestParams, Tool as McpTool};
use rmcp::service::RunningService;
#[cfg(windows)]
use rmcp::transport::async_rw::AsyncRwTransport;
#[cfg(unix)]
use rmcp::transport::TokioChildProcess;
use rmcp::transport::{StreamableHttpClientTransport, Transport};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Map, Value};

use crate::llm::{AttachmentRef, ContentBlock, ToolSchema};
use crate::mcp_sse::SseClientTransport;
use crate::tool::{DynamicTools, Tool, ToolContext, ToolOutcome, ToolPipeline};

/// One configured MCP server.
#[derive(Clone, Debug)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: McpTransport,
}

/// Transport selected for one server.
#[derive(Clone, Debug)]
pub enum McpTransport {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        /// Environment names to unset before spawning (inherited values that
        /// must not leak into a built-in server).
        remove_env: BTreeSet<String>,
        cwd: Option<PathBuf>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
    /// Legacy HTTP+SSE (2024-11-05): `GET /sse` plus a POST message endpoint.
    Sse {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

/// Which local config file the manager reads.
pub fn config_paths(workdir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(value) = std::env::var_os("XGRASS_MCP_CONFIG") {
        let path = PathBuf::from(value);
        paths.push(if path.is_absolute() {
            path
        } else {
            workdir.join(path)
        });
    }
    paths.push(workdir.join(".xgrass-chat/mcp.json"));
    paths.push(workdir.join(".mcp.json"));
    if let Some(home) = home {
        paths.push(home.join(".xgrass/mcp.json"));
    }
    paths
}

/// Load enabled servers from the first config file that exists.
pub fn load_configs(workdir: &Path) -> Result<Vec<McpServerConfig>, String> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    for path in config_paths(workdir, home.as_deref()) {
        if !path.is_file() {
            continue;
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|error| format!("read {}: {error}", path.display()))?;
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let document: Value = serde_json::from_str(raw)
            .map_err(|error| format!("parse {}: {error}", path.display()))?;
        return Ok(parse_config_document(&document));
    }
    Ok(Vec::new())
}

/// Parse a `{ "mcpServers": { ... } }` document into enabled servers.
pub fn parse_config_document(document: &Value) -> Vec<McpServerConfig> {
    let Some(servers) = document.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut configs = Vec::new();
    for (name, value) in servers {
        // These names are owned by built-in worker capabilities. A manually
        // edited mcp.json must not be able to shadow or duplicate them.
        if name.eq_ignore_ascii_case("playwright") || name.eq_ignore_ascii_case("cua-driver") {
            continue;
        }
        if value.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let declared = value
            .get("type")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|kind| !kind.is_empty());
        let url = value
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|url| !url.is_empty());
        // An explicit `type` decides the transport; files without one keep the
        // old "url means remote" inference.
        let kind = match declared {
            Some("sse") => "sse",
            Some("http" | "streamable-http" | "streamable_http" | "streamableHttp") => "http",
            Some("stdio") => "stdio",
            Some(_) => continue,
            None if url.is_some() => "http",
            None => "stdio",
        };
        match kind {
            "http" | "sse" => {
                let Some(url) = url else {
                    continue;
                };
                let transport = if kind == "sse" {
                    McpTransport::Sse {
                        url: url.to_string(),
                        headers: string_map(value.get("headers")),
                    }
                } else {
                    McpTransport::Http {
                        url: url.to_string(),
                        headers: string_map(value.get("headers")),
                    }
                };
                configs.push(McpServerConfig {
                    name: name.clone(),
                    transport,
                });
            }
            _ => {
                let Some(command) = value.get("command").and_then(Value::as_str) else {
                    continue;
                };
                if command.trim().is_empty() {
                    continue;
                }
                configs.push(McpServerConfig {
                    name: name.clone(),
                    transport: McpTransport::Stdio {
                        command: command.trim().to_string(),
                        args: value
                            .get("args")
                            .and_then(Value::as_array)
                            .map(|args| {
                                args.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_owned)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        env: string_map(value.get("env")),
                        remove_env: BTreeSet::new(),
                        cwd: value
                            .get("cwd")
                            .and_then(Value::as_str)
                            .filter(|cwd| !cwd.is_empty())
                            .map(PathBuf::from),
                    },
                });
            }
        }
    }
    configs
}

fn string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|value| (key.clone(), value.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Spawn one stdio MCP server in its own process tree.
///
/// The browser server is `node`, which spawns Chromium; killing only the direct
/// child leaves `chrome.exe` behind. Both platforms use a whole-tree primitive:
/// - Windows: `CreateProcessW` with `CREATE_NO_WINDOW | CREATE_SUSPENDED` and a
///   hidden `STARTUPINFOEXW`, assigned to a kill-on-close Job Object before the
///   main thread is resumed;
/// - Unix: `process-wrap`'s dedicated process group killed as a unit.
///
/// The Windows path cannot go through `tokio::process::Command` because it does
/// not expose `STARTUPINFO.wShowWindow`; without `STARTF_USESHOWWINDOW` +
/// `SW_HIDE`, Windows 11 may still surface the default Windows Terminal host.
fn spawn_stdio(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    remove_env: &BTreeSet<String>,
    cwd: Option<&Path>,
) -> std::io::Result<StdioChildProcess> {
    #[cfg(windows)]
    {
        let (transport, job, stderr) =
            windows_stdio::spawn_hidden(command, args, env, remove_env, cwd)?;
        drain_stderr(stderr);
        Ok(StdioChildProcess { transport, job })
    }
    #[cfg(unix)]
    {
        let mut wrap = CommandWrap::with_new(command, |process| {
            process.args(args);
            process.envs(env);
            for name in remove_env {
                process.env_remove(name);
            }
            if let Some(cwd) = cwd {
                process.current_dir(cwd);
            }
        });
        wrap.wrap(process_wrap::tokio::ProcessGroup::leader());
        wrap.wrap(KillOnDrop);
        let (transport, stderr) = TokioChildProcess::builder(wrap)
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(stderr) = stderr {
            drain_stderr(stderr);
        }
        Ok(StdioChildProcess { transport })
    }
}

fn drain_stderr(stderr: tokio::process::ChildStderr) {
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::debug!(target: "xgrass::mcp", stderr = %line, "MCP server stderr");
        }
    });
}

/// Stdio transport that owns its child process tree. `RunningService::cancel`
/// closes the transport, and dropping it also kills the whole tree on Windows.
struct StdioChildProcess {
    #[cfg(windows)]
    transport: AsyncRwTransport<
        RoleClient,
        tokio::process::ChildStdout,
        tokio::process::ChildStdin,
    >,
    #[cfg(windows)]
    job: windows_stdio::JobGuard,
    #[cfg(unix)]
    transport: TokioChildProcess,
}

impl Transport<RoleClient> for StdioChildProcess {
    type Error = std::io::Error;

    fn send(
        &mut self,
        item: rmcp::service::TxJsonRpcMessage<RoleClient>,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send + 'static {
        Transport::send(&mut self.transport, item)
    }

    fn receive(
        &mut self,
    ) -> impl std::future::Future<Output = Option<rmcp::service::RxJsonRpcMessage<RoleClient>>> + Send
    {
        Transport::receive(&mut self.transport)
    }

    fn close(&mut self) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send {
        async move {
            Transport::close(&mut self.transport).await?;
            #[cfg(windows)]
            self.job.terminate();
            Ok(())
        }
    }
}

/// Hidden, console-less stdio spawn on Windows.
///
/// `rmcp`'s `TokioChildProcess` calls `CommandWrap::spawn()` (we verified the
/// wrapper hooks run), but `tokio::process::Command` on stable Rust has no way
/// to set `STARTUPINFO.wShowWindow`. `process-wrap`'s `JobObject` wrapper also
/// rewrites creation flags from its own `CreationFlags` wrapper, so a flag set
/// outside it can be dropped. Creating the process directly with
/// `CreateProcessW` lets us pass the exact flags and `STARTUPINFOEXW` below,
/// and assign the still-suspended child to the Job Object before resuming it.
#[cfg(windows)]
mod windows_stdio {
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::{c_void, OsStr, OsString};
    use std::io;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::ptr::null_mut;

    use rmcp::transport::async_rw::AsyncRwTransport;
    use rmcp::RoleClient;
    use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
    };
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Pipes::CreatePipe;
    use windows::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
        ResumeThread, TerminateProcess, UpdateProcThreadAttribute, CREATE_NO_WINDOW,
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
        LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_CREATION_FLAGS,
        PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        STARTUPINFOW, STARTUPINFOW_FLAGS,
    };

    /// `CREATE_NO_WINDOW` must survive process creation: the suspended child is
    /// associated with the kill-on-close Job Object and then resumed by us, so
    /// no wrapper can rewrite these flags afterwards.
    pub(super) const HIDDEN_CREATION_FLAGS: PROCESS_CREATION_FLAGS = PROCESS_CREATION_FLAGS(
        CREATE_NO_WINDOW.0
            | CREATE_SUSPENDED.0
            | CREATE_UNICODE_ENVIRONMENT.0
            | EXTENDED_STARTUPINFO_PRESENT.0,
    );

    /// `STARTF_USESHOWWINDOW` + `SW_HIDE` (0), matching the sandbox exec path.
    pub(super) const HIDDEN_SHOW_WINDOW: u16 = 0;
    pub(super) const HIDDEN_STARTUP_FLAGS: STARTUPINFOW_FLAGS =
        STARTUPINFOW_FLAGS(STARTF_USESHOWWINDOW.0 | STARTF_USESTDHANDLES.0);

    fn owned_handle(handle: HANDLE) -> OwnedHandle {
        // SAFETY: the Win32 call returned a valid owned handle.
        unsafe { OwnedHandle::from_raw_handle(handle.0) }
    }

    fn win_handle(handle: &OwnedHandle) -> HANDLE {
        HANDLE(handle.as_raw_handle())
    }

    /// A Job Object whose last handle closing terminates every process in it.
    pub(super) struct JobGuard {
        job: OwnedHandle,
    }

    impl JobGuard {
        pub(super) fn terminate(&self) {
            // SAFETY: `job` is a live Job Object handle we own.
            let _ = unsafe { TerminateJobObject(win_handle(&self.job), 1) };
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            self.terminate();
        }
    }

    struct AttributeList {
        list: LPPROC_THREAD_ATTRIBUTE_LIST,
        // Backing storage must stay alive for as long as `list` is used.
        _buffer: Vec<usize>,
    }

    impl Drop for AttributeList {
        fn drop(&mut self) {
            // SAFETY: initialized by `InitializeProcThreadAttributeList`.
            unsafe { DeleteProcThreadAttributeList(self.list) };
        }
    }

    fn create_pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let mut read = HANDLE::default();
        let mut write = HANDLE::default();
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: windows::core::BOOL(1),
        };
        // SAFETY: all pointers are valid for the duration of the call.
        unsafe { CreatePipe(&mut read, &mut write, Some(&attributes), 0) }
            .map_err(io::Error::other)?;
        Ok((owned_handle(read), owned_handle(write)))
    }

    fn clear_inherit(handle: &OwnedHandle) -> io::Result<()> {
        // SAFETY: `handle` is a valid handle we own.
        unsafe {
            SetHandleInformation(
                win_handle(handle),
                HANDLE_FLAG_INHERIT.0,
                HANDLE_FLAGS(0),
            )
        }
        .map_err(io::Error::other)
    }

    /// Build a full Unicode environment block from the parent environment plus
    /// the per-server overrides/removals.
    fn environment_block(
        env: &BTreeMap<String, String>,
        remove_env: &BTreeSet<String>,
    ) -> Vec<u16> {
        let removed = |name: &OsStr| {
            remove_env
                .iter()
                .any(|removed| name.to_string_lossy().eq_ignore_ascii_case(removed))
        };
        let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter(|(name, _)| !removed(name))
            .collect();
        for (name, value) in env {
            vars.retain(|(existing, _)| {
                !existing.to_string_lossy().eq_ignore_ascii_case(name)
            });
            vars.push((OsString::from(name), OsString::from(value)));
        }
        vars.sort_by(|left, right| {
            left.0
                .to_string_lossy()
                .to_uppercase()
                .cmp(&right.0.to_string_lossy().to_uppercase())
        });
        let mut block = Vec::new();
        for (name, value) in vars {
            block.extend(name.encode_wide());
            block.push('=' as u16);
            block.extend(value.encode_wide());
            block.push(0);
        }
        block.push(0);
        block
    }

    fn append_quoted(arg: &OsStr, output: &mut Vec<u16>) {
        let text = arg.to_string_lossy();
        let needs_quotes = text.is_empty()
            || text
                .chars()
                .any(|ch| matches!(ch, ' ' | '\t' | '"'));
        if !needs_quotes {
            output.extend(text.encode_utf16());
            return;
        }
        output.push('"' as u16);
        let mut backslashes = 0usize;
        for ch in text.chars() {
            match ch {
                '\\' => {
                    backslashes += 1;
                    output.push('\\' as u16);
                }
                '"' => {
                    for _ in 0..=backslashes {
                        output.push('\\' as u16);
                    }
                    backslashes = 0;
                    output.push('"' as u16);
                }
                other => {
                    backslashes = 0;
                    let mut buffer = [0u16; 2];
                    output.extend_from_slice(other.encode_utf16(&mut buffer));
                }
            }
        }
        for _ in 0..backslashes {
            output.push('\\' as u16);
        }
        output.push('"' as u16);
    }

    fn command_line(command: &str, args: &[String]) -> Vec<u16> {
        let mut line = Vec::new();
        append_quoted(OsStr::new(command), &mut line);
        for arg in args {
            line.push(' ' as u16);
            append_quoted(OsStr::new(arg), &mut line);
        }
        line.push(0);
        line
    }

    pub(super) fn spawn_hidden(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        remove_env: &BTreeSet<String>,
        cwd: Option<&Path>,
    ) -> io::Result<(
        AsyncRwTransport<RoleClient, ChildStdout, ChildStdin>,
        JobGuard,
        ChildStderr,
    )> {
        // SAFETY: null name/attributes create an anonymous job.
        let job_raw = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
            .map_err(io::Error::other)?;
        let job = owned_handle(job_raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
        unsafe {
            SetInformationJobObject(
                win_handle(&job),
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const c_void,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(io::Error::other)?;

        // Child ends stay inheritable; parent ends must not leak into the child.
        let (child_stdin, parent_stdin) = create_pipe()?;
        let (parent_stdout, child_stdout) = create_pipe()?;
        let (parent_stderr, child_stderr) = create_pipe()?;
        clear_inherit(&parent_stdin)?;
        clear_inherit(&parent_stdout)?;
        clear_inherit(&parent_stderr)?;

        let mut line = command_line(command, args);
        let mut environment = environment_block(env, remove_env);
        let cwd_wide = cwd.map(|path| {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        });
        let cwd_ptr = cwd_wide
            .as_ref()
            .map_or(PCWSTR::null(), |wide| PCWSTR(wide.as_ptr()));

        let child_handles = [
            win_handle(&child_stdin),
            win_handle(&child_stdout),
            win_handle(&child_stderr),
        ];
        let mut attribute_size = 0usize;
        // First call sizes the opaque attribute list and is expected to fail.
        let _ = unsafe {
            InitializeProcThreadAttributeList(None, 1, None, &mut attribute_size)
        };
        if attribute_size == 0 {
            return Err(io::Error::other(
                "InitializeProcThreadAttributeList failed to report a size",
            ));
        }
        let mut attribute_buffer =
            vec![0usize; attribute_size.div_ceil(size_of::<usize>())];
        let attribute_list =
            LPPROC_THREAD_ATTRIBUTE_LIST(attribute_buffer.as_mut_ptr() as *mut c_void);
        // SAFETY: buffer is sized from the first call and suitably aligned.
        unsafe {
            InitializeProcThreadAttributeList(
                Some(attribute_list),
                1,
                None,
                &mut attribute_size,
            )
        }
        .map_err(io::Error::other)?;
        let attributes = AttributeList {
            list: attribute_list,
            _buffer: attribute_buffer,
        };
        // Only our three stdio handles are inherited, never the host console or
        // another MCP server's pipes.
        unsafe {
            UpdateProcThreadAttribute(
                attributes.list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(child_handles.as_ptr() as *const c_void),
                size_of::<[HANDLE; 3]>(),
                None,
                None,
            )
        }
        .map_err(io::Error::other)?;

        let mut startup = STARTUPINFOW::default();
        startup.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.dwFlags = HIDDEN_STARTUP_FLAGS;
        startup.wShowWindow = HIDDEN_SHOW_WINDOW;
        startup.hStdInput = child_handles[0];
        startup.hStdOutput = child_handles[1];
        startup.hStdError = child_handles[2];
        let startup_ex = STARTUPINFOEXW {
            StartupInfo: startup,
            lpAttributeList: attributes.list,
        };
        let mut process_info = unsafe { std::mem::zeroed::<PROCESS_INFORMATION>() };
        // SAFETY: all pointers reference live buffers for the duration of the
        // call; the child starts suspended so it can join the job first.
        unsafe {
            CreateProcessW(
                None,
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                HIDDEN_CREATION_FLAGS,
                Some(environment.as_mut_ptr() as *const c_void),
                cwd_ptr,
                &startup_ex as *const STARTUPINFOEXW as *const STARTUPINFOW,
                &mut process_info,
            )
        }
        .map_err(io::Error::other)?;

        let process = owned_handle(process_info.hProcess);
        let thread = owned_handle(process_info.hThread);
        // The child now owns its pipe ends; close our copies.
        drop(child_stdin);
        drop(child_stdout);
        drop(child_stderr);

        if let Err(error) =
            unsafe { AssignProcessToJobObject(win_handle(&job), win_handle(&process)) }
        {
            let _ = unsafe { TerminateProcess(win_handle(&process), 1) };
            return Err(io::Error::other(error));
        }
        if unsafe { ResumeThread(win_handle(&thread)) } == u32::MAX {
            let error = io::Error::last_os_error();
            let _ = unsafe { TerminateJobObject(win_handle(&job), 1) };
            return Err(error);
        }
        drop(thread);
        drop(process);

        let stdin = ChildStdin::from_std(std::process::ChildStdin::from(parent_stdin))?;
        let stdout = ChildStdout::from_std(std::process::ChildStdout::from(parent_stdout))?;
        let stderr = ChildStderr::from_std(std::process::ChildStderr::from(parent_stderr))?;
        let transport = AsyncRwTransport::new(stdout, stdin);
        Ok((transport, JobGuard { job }, stderr))
    }
}

/// Event reported when a server's tool set changes.
#[derive(Clone, Debug)]
pub enum McpEvent {
    ToolsLoaded { server: String, tools: Vec<String> },
    Failed { server: String, message: String },
}

/// Event sink the shells adapt to their wire events.
pub type McpEventSink = Arc<dyn Fn(McpEvent) + Send + Sync>;

/// One remote tool discovered from a server.
#[derive(Clone, Debug)]
struct RemoteTool {
    raw_name: String,
    schema: ToolSchema,
    read_only: bool,
}

/// Raw tool-name filter applied by one dynamic provider. Both sides use the
/// server's own tool names (without the `mcp__{server}__` prefix).
#[derive(Clone, Debug, Default)]
pub struct McpToolFilter {
    /// When set, only these raw names are exposed.
    pub allow: Option<BTreeSet<String>>,
    /// Always hidden, evaluated after `allow`.
    pub deny: BTreeSet<String>,
    /// Raw-name prefixes always hidden (for families such as `history_`).
    pub deny_prefixes: Vec<String>,
}

impl McpToolFilter {
    /// Allow every tool except the named ones.
    pub fn deny_only(names: impl IntoIterator<Item = String>) -> Self {
        Self {
            allow: None,
            deny: names.into_iter().collect(),
            deny_prefixes: Vec::new(),
        }
    }

    /// Allow only the named tools.
    pub fn allow_only(names: impl IntoIterator<Item = String>) -> Self {
        Self {
            allow: Some(names.into_iter().collect()),
            deny: BTreeSet::new(),
            deny_prefixes: Vec::new(),
        }
    }

    pub fn permits(&self, raw_name: &str) -> bool {
        self.allow
            .as_ref()
            .is_none_or(|allowed| allowed.contains(raw_name))
            && !self.deny.contains(raw_name)
            && !self
                .deny_prefixes
                .iter()
                .any(|prefix| raw_name.starts_with(prefix))
    }
}

/// Per-provider behavior beyond the server allowlist.
#[derive(Clone, Debug)]
pub struct McpDynamicOptions {
    /// Whether MCP image blocks become model-facing image blocks. When false
    /// the image is written to the task directory and replaced by a text note.
    pub supports_images: bool,
    /// Raw tool-name filter.
    pub filter: McpToolFilter,
}

impl Default for McpDynamicOptions {
    fn default() -> Self {
        Self {
            supports_images: false,
            filter: McpToolFilter::default(),
        }
    }
}

struct Connected {
    service: RunningService<RoleClient, ()>,
}

impl Connected {
    fn peer(&self) -> &rmcp::Peer<RoleClient> {
        self.service.peer()
    }
}

/// MCP connections and loaded tool sets.
pub struct McpManager {
    configs: Vec<McpServerConfig>,
    connected: tokio::sync::Mutex<BTreeMap<String, Connected>>,
    loaded: RwLock<BTreeMap<String, Vec<RemoteTool>>>,
    events: McpEventSink,
    timeout: Duration,
}

impl McpManager {
    /// Build a manager over explicit configs.
    pub fn new(configs: Vec<McpServerConfig>, events: McpEventSink) -> Self {
        Self {
            configs,
            connected: tokio::sync::Mutex::new(BTreeMap::new()),
            loaded: RwLock::new(BTreeMap::new()),
            events,
            timeout: Duration::from_secs(20),
        }
    }

    /// Override the per-connect/list timeout (default 20s; the browser manager
    /// uses 60s because the first Chromium launch is slower).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Disconnect every server and terminate its child process tree. Idempotent;
    /// failures only log. `loaded` schemas are kept so a re-open sees the same
    /// names until the manager itself is dropped.
    pub async fn shutdown(&self) {
        let services: Vec<Connected> = {
            let mut connected = self.connected.lock().await;
            std::mem::take(&mut *connected).into_values().collect()
        };
        for Connected { service } in services {
            if let Err(error) = service.cancel().await {
                tracing::warn!("MCP server shutdown: {error}");
            }
        }
    }

    /// Build from the workdir's config file. Config errors are reported, not fatal.
    pub fn from_workdir(workdir: &Path, events: McpEventSink) -> Self {
        match load_configs(workdir) {
            Ok(configs) => Self::new(configs, events),
            Err(message) => {
                events(McpEvent::Failed {
                    server: "<config>".into(),
                    message,
                });
                Self::new(Vec::new(), events)
            }
        }
    }

    /// Configured server names.
    pub fn server_names(&self) -> Vec<String> {
        self.configs
            .iter()
            .map(|config| config.name.clone())
            .collect()
    }

    /// Build the provider that makes load/call tools appear in a pipeline.
    pub fn dynamic_provider(self: &Arc<Self>) -> Arc<dyn DynamicTools> {
        self.dynamic_provider_with_options(None, McpDynamicOptions::default())
    }

    /// Provider restricted to the named servers (a class blueprint's `mcp`).
    pub fn dynamic_provider_for(self: &Arc<Self>, servers: Vec<String>) -> Arc<dyn DynamicTools> {
        self.dynamic_provider_with_options(Some(servers), McpDynamicOptions::default())
    }

    /// Provider restricted to the named servers and raw tool names. Used by the
    /// desktop (CUA) capability to hide management/history tools.
    pub fn dynamic_provider_for_tools(
        self: &Arc<Self>,
        servers: Vec<String>,
        filter: McpToolFilter,
    ) -> Arc<dyn DynamicTools> {
        self.dynamic_provider_with_options(
            Some(servers),
            McpDynamicOptions {
                supports_images: true,
                filter,
            },
        )
    }

    /// Full-control constructor used by the built-in capabilities.
    pub fn dynamic_provider_with_options(
        self: &Arc<Self>,
        servers: Option<Vec<String>>,
        options: McpDynamicOptions,
    ) -> Arc<dyn DynamicTools> {
        Arc::new(McpDynamic {
            manager: self.clone(),
            allowed: servers.map(|servers| Arc::new(servers.into_iter().collect())),
            options: Arc::new(options),
        })
    }

    /// Whether a configured server name is available in the current class.
    pub fn has_server(&self, server: &str) -> bool {
        self.configs.iter().any(|config| config.name == server)
    }

    fn config(&self, server: &str) -> Option<&McpServerConfig> {
        self.configs.iter().find(|config| config.name == server)
    }

    async fn ensure_connected(&self, server: &str) -> Result<(), String> {
        {
            let connected = self.connected.lock().await;
            if connected.contains_key(server) {
                return Ok(());
            }
        }
        let config = self
            .config(server)
            .ok_or_else(|| format!("unknown MCP server {server:?}"))?;
        let service = tokio::time::timeout(self.timeout, async {
            match &config.transport {
                McpTransport::Stdio {
                    command,
                    args,
                    env,
                    remove_env,
                    cwd,
                } => {
                    let transport = spawn_stdio(command, args, env, remove_env, cwd.as_deref())
                        .map_err(|error| format!("spawn MCP server {server:?}: {error}"))?;
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("initialize MCP server {server:?}: {error}"))
                }
                McpTransport::Http { url, headers } => {
                    let mut config =
                        rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig::with_uri(
                            url.clone(),
                        );
                    for (name, value) in headers {
                        if name.eq_ignore_ascii_case("authorization") {
                            config.auth_header = Some(
                                value
                                    .strip_prefix("Bearer ")
                                    .unwrap_or(value)
                                    .to_string(),
                            );
                        } else if let (Ok(name), Ok(value)) = (
                            name.parse::<reqwest::header::HeaderName>(),
                            value.parse::<reqwest::header::HeaderValue>(),
                        ) {
                            config.custom_headers.insert(name, value);
                        }
                    }
                    let transport = StreamableHttpClientTransport::from_config(config);
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("connect MCP server {server:?}: {error}"))
                }
                McpTransport::Sse { url, headers } => {
                    let transport = SseClientTransport::connect(url, headers)
                        .await
                        .map_err(|error| format!("connect MCP server {server:?}: {error}"))?;
                    ().serve(transport)
                        .await
                        .map_err(|error| format!("initialize MCP server {server:?}: {error}"))
                }
            }
        })
        .await
        .map_err(|_| format!("MCP server {server:?} timed out"))??;
        self.connected
            .lock()
            .await
            .insert(server.to_string(), Connected { service });
        Ok(())
    }

    /// Connect a server and list its tools, replacing any previous set.
    pub async fn load_tools(&self, server: &str) -> Result<Vec<String>, String> {
        self.ensure_connected(server).await?;
        let tools = {
            let connected = self.connected.lock().await;
            let service = connected
                .get(server)
                .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
            service
                .peer()
                .list_all_tools()
                .await
                .map_err(|error| format!("list tools for {server:?}: {error}"))?
        };
        let remote: Vec<RemoteTool> = tools
            .iter()
            .map(|tool| convert_tool(server, tool))
            .collect();
        let names = remote
            .iter()
            .map(|tool| tool.schema.name.clone())
            .collect::<Vec<_>>();
        self.loaded
            .write()
            .expect("loaded lock")
            .insert(server.to_string(), remote);
        (self.events)(McpEvent::ToolsLoaded {
            server: server.to_string(),
            tools: names.clone(),
        });
        Ok(names)
    }

    pub async fn call_tool(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<String, String> {
        let blocks = self.call_tool_blocks(server, tool, arguments).await?;
        Ok(blocks
            .iter()
            .map(|block| match block {
                ContentBlock::Text { text } => text.clone(),
                ContentBlock::Image { .. } => "[image]".into(),
                other => serde_json::to_string(other).unwrap_or_default(),
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Call one tool and preserve image blocks instead of flattening them to
    /// text. `is_error` still becomes `Err`.
    pub async fn call_tool_blocks(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<Vec<ContentBlock>, String> {
        self.ensure_connected(server).await?;
        let arguments: Option<Map<String, Value>> = match arguments {
            Value::Object(map) => Some(map),
            Value::Null => None,
            _ => return Err("tool arguments must be an object".into()),
        };
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let mut params = CallToolRequestParams::new(tool.to_string());
        params.arguments = arguments;
        let result = service
            .peer()
            .call_tool(params)
            .await
            .map_err(|error| format!("call {server}/{tool}: {error}"))?;
        let mut blocks = Vec::new();
        let mut error_text = Vec::new();
        for block in &result.content {
            let value = serde_json::to_value(block).unwrap_or(Value::Null);
            match value.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = value.get("text").and_then(Value::as_str) {
                        blocks.push(ContentBlock::text(text));
                        error_text.push(text.to_string());
                    }
                }
                Some("image") => {
                    let media_type = value
                        .get("mimeType")
                        .and_then(Value::as_str)
                        .unwrap_or("image/png")
                        .to_string();
                    let data = value
                        .get("data")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(&data)
                        .ok()
                        .map(|decoded| decoded.len() as u64);
                    blocks.push(ContentBlock::Image {
                        attachment: AttachmentRef {
                            id: uuid::Uuid::new_v4().to_string(),
                            media_type: Some(media_type),
                            bytes,
                            path: None,
                            width: None,
                            height: None,
                            data: (!data.is_empty()).then_some(data),
                            extra: Default::default(),
                        },
                        offloaded: None,
                    });
                    error_text.push("[image]".into());
                }
                Some("resource") => {
                    let text = serde_json::to_string(value.get("resource").unwrap_or(&value))
                        .unwrap_or_default();
                    blocks.push(ContentBlock::text(text.clone()));
                    error_text.push(text);
                }
                _ => {
                    let text = value.to_string();
                    blocks.push(ContentBlock::text(text.clone()));
                    error_text.push(text);
                }
            }
        }
        if let Some(structured) = result.structured_content {
            // cua-driver's snapshot tools already put the snapshot_id, element
            // tokens and tree/diff text in the text block; the structured copy
            // is the same payload again as pretty JSON.
            let duplicate_cua_snapshot = server == "cua-driver"
                && result.is_error != Some(true)
                && matches!(
                    tool,
                    "get_window_state" | "get_desktop_state" | "run_steps"
                )
                && blocks
                    .iter()
                    .any(|block| matches!(block, ContentBlock::Text { .. }));
            if !duplicate_cua_snapshot {
                let text = serde_json::to_string_pretty(&structured)
                    .unwrap_or_else(|_| structured.to_string());
                blocks.push(ContentBlock::text(text.clone()));
                error_text.push(text);
            }
        }
        if result.is_error == Some(true) {
            return Err(if error_text.is_empty() {
                format!("MCP tool {tool} failed")
            } else {
                error_text.join("\n")
            });
        }
        Ok(blocks)
    }

    pub async fn list_resources(&self, server: &str) -> Result<Value, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let resources = service
            .peer()
            .list_all_resources()
            .await
            .map_err(|error| format!("list resources for {server:?}: {error}"))?;
        Ok(serde_json::to_value(resources).unwrap_or(Value::Array(Vec::new())))
    }

    pub async fn list_resource_templates(&self, server: &str) -> Result<Value, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let templates = service
            .peer()
            .list_all_resource_templates()
            .await
            .map_err(|error| format!("list resource templates for {server:?}: {error}"))?;
        Ok(serde_json::to_value(templates).unwrap_or(Value::Array(Vec::new())))
    }

    pub async fn read_resource(&self, server: &str, uri: &str) -> Result<String, String> {
        self.ensure_connected(server).await?;
        let connected = self.connected.lock().await;
        let service = connected
            .get(server)
            .ok_or_else(|| format!("MCP server {server:?} is not connected"))?;
        let result = service
            .peer()
            .read_resource(ReadResourceRequestParams::new(uri.to_string()))
            .await
            .map_err(|error| format!("read {uri} from {server:?}: {error}"))?;
        let mut text = Vec::new();
        for content in result.contents {
            match content {
                rmcp::model::ResourceContents::TextResourceContents { text: value, .. } => {
                    text.push(value)
                }
                rmcp::model::ResourceContents::BlobResourceContents { blob, .. } => {
                    text.push(format!("[blob base64: {blob}]"))
                }
                _ => {}
            }
        }
        Ok(text.join("\n"))
    }

    fn build_tools(
        self: &Arc<Self>,
        servers: Option<&BTreeSet<String>>,
        options: &McpDynamicOptions,
    ) -> Vec<Arc<dyn Tool>> {
        let server_permitted = |server: &str| {
            servers.is_none_or(|names| names.contains(server)) && self.config(server).is_some()
        };
        let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
        for config in &self.configs {
            if !server_permitted(&config.name) {
                continue;
            }
            tools.push(Arc::new(McpLoadToolsTool {
                manager: self.clone(),
                server: config.name.clone(),
            }));
        }
        let loaded = self.loaded.read().expect("loaded lock").clone();
        for (server, remote_tools) in loaded {
            if !server_permitted(&server) {
                continue;
            }
            for remote in remote_tools {
                if !options.filter.permits(&remote.raw_name) {
                    continue;
                }
                tools.push(Arc::new(McpCallTool {
                    manager: self.clone(),
                    server: server.clone(),
                    raw_name: remote.raw_name.clone(),
                    schema: remote.schema.clone(),
                    supports_images: options.supports_images,
                }));
            }
        }
        tools
    }

    /// Namespaced tools whose server annotations mark them read-only.
    pub fn read_only_tool_names(&self) -> std::collections::BTreeSet<String> {
        self.loaded
            .read()
            .expect("loaded lock")
            .values()
            .flatten()
            .filter(|tool| tool.read_only)
            .map(|tool| tool.schema.name.clone())
            .collect()
    }

    /// Every currently registered schema, for UI/event consumers.
    pub fn loaded_schemas(&self) -> BTreeMap<String, Vec<ToolSchema>> {
        self.loaded
            .read()
            .expect("loaded lock")
            .iter()
            .map(|(server, tools)| {
                (
                    server.clone(),
                    tools.iter().map(|tool| tool.schema.clone()).collect(),
                )
            })
            .collect()
    }
}

fn convert_tool(server: &str, tool: &McpTool) -> RemoteTool {
    let raw_name = tool.name.to_string();
    let read_only = tool
        .annotations
        .as_ref()
        .and_then(|annotations| annotations.read_only_hint)
        .unwrap_or(false);
    RemoteTool {
        schema: ToolSchema::new(
            format!("mcp__{server}__{raw_name}"),
            tool.description
                .as_deref()
                .unwrap_or("MCP tool")
                .to_string(),
            Value::Object((*tool.input_schema).clone()),
        ),
        raw_name,
        read_only,
    }
}

struct McpDynamic {
    manager: Arc<McpManager>,
    allowed: Option<Arc<BTreeSet<String>>>,
    options: Arc<McpDynamicOptions>,
}

impl DynamicTools for McpDynamic {
    fn tools(&self) -> Vec<Arc<dyn Tool>> {
        self.manager
            .build_tools(self.allowed.as_deref(), &self.options)
    }
}

/// Reject MCP calls that name a server outside a class allowlist. Dynamic
/// schemas are filtered too; this gate also covers explicit resource reads.
pub struct McpServerAllowlistGate {
    allowed: Arc<BTreeSet<String>>,
}

impl McpServerAllowlistGate {
    pub fn new(servers: Vec<String>) -> Self {
        Self {
            allowed: Arc::new(servers.into_iter().collect()),
        }
    }

    fn server_from_tool(name: &str) -> Option<&str> {
        let rest = name.strip_prefix("mcp__")?;
        let (server, _) = rest.split_once("__")?;
        Some(server)
    }
}

#[async_trait]
impl crate::tool::ToolGate for McpServerAllowlistGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &crate::tool::ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let server = if matches!(
            call.name.as_str(),
            "list_mcp_resources" | "list_mcp_resource_templates" | "read_mcp_resource"
        ) {
            arguments
                .get("server")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            Self::server_from_tool(&call.name).map(str::to_string)
        };
        let Some(server) = server else {
            return Ok(());
        };
        if self.allowed.contains(&server) {
            return Ok(());
        }
        Err(ToolOutcome::failure(
            &call.name,
            "MCP_SERVER_DENIED",
            format!("MCP server {server:?} is not enabled for this worker class"),
        ))
    }
}

struct McpLoadToolsTool {
    manager: Arc<McpManager>,
    server: String,
}

#[async_trait]
impl Tool for McpLoadToolsTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            format!("mcp__{}__load_tools", self.server),
            format!(
                "Load the tools exposed by MCP server \"{}\" into this session. Call this before using that server's tools.",
                self.server
            ),
            json!({
                "type": "object",
                "properties": {},
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        match self.manager.load_tools(&self.server).await {
            Ok(names) => {
                if names.is_empty() {
                    ToolOutcome::success(format!("MCP server \"{}\" exposes no tools", self.server))
                } else {
                    ToolOutcome::success(format!(
                        "Loaded {} tools from MCP server \"{}\":\n{}",
                        names.len(),
                        self.server,
                        names.join("\n")
                    ))
                }
            }
            Err(message) => {
                let name = format!("mcp__{}__load_tools", self.server);
                ToolOutcome::failure(&name, "MCP_LOAD_FAILED", message)
            }
        }
    }
}

struct McpCallTool {
    manager: Arc<McpManager>,
    server: String,
    raw_name: String,
    schema: ToolSchema,
    supports_images: bool,
}

#[async_trait]
impl Tool for McpCallTool {
    fn schema(&self) -> ToolSchema {
        self.schema.clone()
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let blocks = match self
            .manager
            .call_tool_blocks(&self.server, &self.raw_name, args)
            .await
        {
            Ok(blocks) => blocks,
            Err(message) => {
                return ToolOutcome::failure(&self.schema.name, "MCP_CALL_FAILED", message)
            }
        };
        if self.supports_images {
            return ToolOutcome::blocks(blocks);
        }
        let mut content = Vec::with_capacity(blocks.len());
        for block in blocks {
            let ContentBlock::Image { attachment, .. } = block else {
                content.push(block);
                continue;
            };
            let Some(data) = attachment.data.as_deref() else {
                content.push(ContentBlock::text("[image omitted]"));
                continue;
            };
            let dir = match self.server.as_str() {
                "cua-driver" => "cua",
                "playwright" => "browser",
                _ => "mcp",
            };
            let path = format!("{dir}/screenshot-{}.png", uuid::Uuid::new_v4());
            let decoded = base64::engine::general_purpose::STANDARD.decode(data);
            let note = match decoded {
                Ok(bytes) => match ctx.host.write_file(&path, &bytes).await {
                    Ok(()) => format!(
                        "[screenshot omitted: this model cannot view images; saved to {path}{}]",
                        if self.server == "playwright" {
                            "; use browser_snapshot for the page text"
                        } else {
                            ""
                        }
                    ),
                    Err(error) => format!(
                        "[screenshot omitted: this model cannot view images; saving it failed: {error}]"
                    ),
                },
                Err(error) => format!(
                    "[screenshot omitted: this model cannot view images; decoding it failed: {error}]"
                ),
            };
            content.push(ContentBlock::text(note));
        }
        ToolOutcome::blocks(content)
    }
}

/// `list_mcp_resources` tool.
pub struct ListMcpResourcesTool {
    manager: Arc<McpManager>,
}

/// `list_mcp_resource_templates` tool.
pub struct ListMcpResourceTemplatesTool {
    manager: Arc<McpManager>,
}

/// `read_mcp_resource` tool.
pub struct ReadMcpResourceTool {
    manager: Arc<McpManager>,
}

impl ListMcpResourcesTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}
impl ListMcpResourceTemplatesTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}
impl ReadMcpResourceTool {
    pub fn new(manager: Arc<McpManager>) -> Self {
        Self { manager }
    }
}

#[async_trait]
impl Tool for ListMcpResourcesTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "list_mcp_resources",
            "List resources available from an MCP server.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "cursor": { "type": "string", "description": "Continuation cursor returned by this server." }
                },
                "required": ["server"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "list_mcp_resources",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        match self.manager.list_resources(server).await {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => ToolOutcome::failure("list_mcp_resources", "MCP_FAILED", message),
        }
    }
}

#[async_trait]
impl Tool for ListMcpResourceTemplatesTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "list_mcp_resource_templates",
            "List parameterized resource URI templates from an MCP server.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "cursor": { "type": "string", "description": "Continuation cursor returned by this server." }
                },
                "required": ["server"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "list_mcp_resource_templates",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        match self.manager.list_resource_templates(server).await {
            Ok(value) => {
                ToolOutcome::success(serde_json::to_string_pretty(&value).unwrap_or_default())
            }
            Err(message) => {
                ToolOutcome::failure("list_mcp_resource_templates", "MCP_FAILED", message)
            }
        }
    }
}

#[async_trait]
impl Tool for ReadMcpResourceTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "read_mcp_resource",
            "Read an MCP resource by URI from the named server. Use a listed URI or an expanded resource template.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string", "description": "Configured MCP server name." },
                    "uri": { "type": "string", "description": "Resource URI to read." }
                },
                "required": ["server", "uri"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(server) = args.get("server").and_then(Value::as_str) else {
            return ToolOutcome::failure(
                "read_mcp_resource",
                "INVALID_ARGUMENTS",
                "missing server",
            );
        };
        let Some(uri) = args.get("uri").and_then(Value::as_str) else {
            return ToolOutcome::failure("read_mcp_resource", "INVALID_ARGUMENTS", "missing uri");
        };
        match self.manager.read_resource(server, uri).await {
            Ok(text) => ToolOutcome::success(text),
            Err(message) => ToolOutcome::failure("read_mcp_resource", "MCP_FAILED", message),
        }
    }
}

/// Register the resource tools over one manager.
pub fn register_resource_tools(pipeline: &mut ToolPipeline, manager: Arc<McpManager>) {
    pipeline.register(Arc::new(ListMcpResourcesTool::new(manager.clone())));
    pipeline.register(Arc::new(ListMcpResourceTemplatesTool::new(manager.clone())));
    pipeline.register(Arc::new(ReadMcpResourceTool::new(manager)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_skips_reserved_builtin_servers() {
        let document = json!({
            "mcpServers": {
                "playwright": { "command": "node", "args": ["pw.js"] },
                "CUA-Driver": { "command": "cua-driver", "args": ["mcp"] },
                "docs": { "command": "node", "args": ["docs.js"] }
            }
        });
        let configs = parse_config_document(&document);
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].name, "docs");
    }

    #[test]
    fn config_parses_stdio_and_http_and_skips_disabled() {
        let document = json!({
            "mcpServers": {
                "local": { "command": "node", "args": ["s.js"], "env": { "A": "b" } },
                "remote": { "url": "https://example.test/mcp", "headers": { "Authorization": "Bearer x" } },
                "sse": { "type": "sse", "url": "https://example.test/sse" },
                "explicit": { "type": "stdio", "command": "node", "args": ["e.js"] },
                "off": { "command": "x", "enabled": false }
            }
        });
        let configs = parse_config_document(&document);
        assert_eq!(configs.len(), 4);
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Stdio { command, .. } if command == "node"
        )));
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Http { url, .. } if url.contains("example.test/mcp")
        )));
        assert!(configs.iter().any(|config| matches!(
            &config.transport,
            McpTransport::Sse { url, .. } if url.contains("example.test/sse")
        )));
        assert!(configs.iter().any(|config| config.name == "explicit"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_mcp_spawn_keeps_no_window_and_hides_startup() {
        use windows::Win32::System::Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES,
        };
        let flags = windows_stdio::HIDDEN_CREATION_FLAGS;
        assert!(flags.contains(CREATE_NO_WINDOW));
        assert!(flags.contains(CREATE_SUSPENDED));
        // JobObject must not be able to clear CREATE_NO_WINDOW (0x08000000).
        assert_eq!(flags.0 & 0x0800_0000, 0x0800_0000);
        let startup = windows_stdio::HIDDEN_STARTUP_FLAGS;
        assert!(startup.contains(STARTF_USESHOWWINDOW));
        assert!(startup.contains(STARTF_USESTDHANDLES));
        assert_eq!(windows_stdio::HIDDEN_SHOW_WINDOW, 0);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_mcp_spawn_hidden_runs_a_console_child() {
        use std::collections::{BTreeMap, BTreeSet};
        let (transport, job, stderr) = windows_stdio::spawn_hidden(
            "cmd.exe",
            &["/d".into(), "/c".into(), "exit 0".into()],
            &BTreeMap::new(),
            &BTreeSet::new(),
            None,
        )
        .expect("spawn hidden cmd");
        drop(stderr);
        drop(transport);
        drop(job);
    }

    #[test]
    fn config_search_ignores_retired_paths() {
        let workdir = Path::new("D:/work");
        let paths = config_paths(workdir, None);
        assert!(paths
            .iter()
            .any(|path| path.ends_with(".xgrass-chat/mcp.json")));
        assert!(paths.iter().any(|path| path.ends_with(".mcp.json")));
        assert!(!paths
            .iter()
            .any(|path| path.to_string_lossy().contains(".rpi")));
    }

    #[tokio::test]
    async fn allowlist_gate_admits_the_builtin_browser_server() {
        use crate::tool::{ToolCallRequest, ToolGate};
        let gate = McpServerAllowlistGate::new(vec!["playwright".into()]);
        let root = std::env::temp_dir();
        let ctx = ToolContext {
            call_id: "c1".into(),
            cwd: root.clone(),
            host: Arc::new(crate::host::StdHostFs::new(&root)),
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };
        let mut args = json!({});
        gate.before(
            &ctx,
            &ToolCallRequest {
                id: "c1".into(),
                name: "mcp__playwright__browser_navigate".into(),
                arguments: "{}".into(),
            },
            &mut args,
        )
        .await
        .unwrap();
        let error = gate
            .before(
                &ctx,
                &ToolCallRequest {
                    id: "c2".into(),
                    name: "mcp__docs__read".into(),
                    arguments: "{}".into(),
                },
                &mut args,
            )
            .await
            .unwrap_err();
        assert!(error.content.iter().any(|block| block
            .as_text()
            .is_some_and(|text| text.contains("not enabled"))));
    }

    #[tokio::test]
    async fn shutdown_is_idempotent_with_no_connections() {
        let events: McpEventSink = Arc::new(|_| {});
        let manager = McpManager::new(Vec::new(), events);
        manager.shutdown().await;
        manager.shutdown().await;
    }

    #[tokio::test]
    async fn tool_filters_hide_denied_and_unlisted_names() {
        let events: McpEventSink = Arc::new(|_| {});
        let manager = Arc::new(McpManager::new(
            vec![McpServerConfig {
                name: "desk".into(),
                transport: McpTransport::Stdio {
                    command: "true".into(),
                    args: vec![],
                    env: BTreeMap::new(),
                    remove_env: BTreeSet::new(),
                    cwd: None,
                },
            }],
            events,
        ));
        let remote = |name: &str| RemoteTool {
            raw_name: name.into(),
            schema: ToolSchema::new(format!("mcp__desk__{name}"), "tool", json!({})),
            read_only: false,
        };
        manager.loaded.write().expect("loaded lock").insert(
            "desk".into(),
            vec![remote("click"), remote("history_query")],
        );
        let options = McpDynamicOptions {
            supports_images: false,
            filter: McpToolFilter {
                allow: None,
                deny: ["history_query".to_string()].into_iter().collect(),
                deny_prefixes: Vec::new(),
            },
        };
        let names: Vec<String> = manager
            .build_tools(None, &options)
            .iter()
            .map(|tool| tool.schema().name)
            .collect();
        assert!(names.contains(&"mcp__desk__load_tools".into()));
        assert!(names.contains(&"mcp__desk__click".into()));
        assert!(!names.contains(&"mcp__desk__history_query".into()));

        let options = McpDynamicOptions {
            supports_images: false,
            filter: McpToolFilter::allow_only(["click".to_string()]),
        };
        let names: Vec<String> = manager
            .build_tools(None, &options)
            .iter()
            .map(|tool| tool.schema().name)
            .collect();
        assert!(names.contains(&"mcp__desk__click".into()));
        assert!(!names.contains(&"mcp__desk__history_query".into()));
    }

    #[tokio::test]
    async fn call_tool_blocks_preserves_images_and_text_models_save_them() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("xgrass-mcp-image-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = dir.join("image-mcp.js");
        std::fs::write(
            &server,
            r#"
const readline = require('readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const id = request.id;
  if (request.method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: {
      protocolVersion: '2025-06-18', capabilities: { tools: {} },
      serverInfo: { name: 'image', version: '1.0.0' }
    }});
  } else if (request.method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools: [{
      name: 'shot', description: 'Screenshot', inputSchema: { type: 'object', properties: {} }
    }]}});
  } else if (request.method === 'tools/call') {
    send({ jsonrpc: '2.0', id, result: { content: [
      { type: 'text', text: 'page text' },
      { type: 'image', data: Buffer.from([1,2,3,4]).toString('base64'), mimeType: 'image/png' }
    ]}});
  } else if (id !== undefined) {
    send({ jsonrpc: '2.0', id, result: {} });
  }
});
"#,
        )
        .unwrap();
        let events: McpEventSink = Arc::new(|_| {});
        let manager = Arc::new(McpManager::new(
            vec![McpServerConfig {
                name: "playwright".into(),
                transport: McpTransport::Stdio {
                    command: "node".into(),
                    args: vec![server.to_string_lossy().into_owned()],
                    env: BTreeMap::new(),
                    remove_env: BTreeSet::new(),
                    cwd: Some(dir.clone()),
                },
            }],
            events,
        ));
        manager.load_tools("playwright").await.unwrap();
        let blocks = manager
            .call_tool_blocks("playwright", "shot", json!({}))
            .await
            .unwrap();
        assert!(blocks.iter().any(|block| matches!(
            block,
            ContentBlock::Image { attachment, .. } if attachment.media_type.as_deref() == Some("image/png")
        )));

        let call = McpCallTool {
            manager: manager.clone(),
            server: "playwright".into(),
            raw_name: "shot".into(),
            schema: ToolSchema::new("mcp__playwright__shot", "shot", json!({})),
            supports_images: false,
        };
        let host = Arc::new(crate::host::StdHostFs::new(&dir));
        let ctx = ToolContext {
            call_id: "c1".into(),
            cwd: dir.clone(),
            host,
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        };
        let outcome = call.execute(&ctx, json!({})).await;
        assert!(!outcome.is_error);
        let text = outcome
            .content
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("screenshot omitted"), "{text}");
        assert!(text.contains("browser_snapshot"), "{text}");
        assert!(dir.join("browser").is_dir());
        let saved = std::fs::read_dir(dir.join("browser"))
            .unwrap()
            .flatten()
            .count();
        assert_eq!(saved, 1);
        manager.shutdown().await;
        drop(manager);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn call_tool_blocks_dedups_cua_snapshot_structured_content() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("xgrass-mcp-cua-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = dir.join("cua-mcp.js");
        std::fs::write(
            &server,
            r#"
const readline = require('readline');
const rl = readline.createInterface({ input: process.stdin });
const send = (value) => process.stdout.write(JSON.stringify(value) + '\n');
rl.on('line', (line) => {
  let request;
  try { request = JSON.parse(line); } catch { return; }
  const id = request.id;
  if (request.method === 'initialize') {
    send({ jsonrpc: '2.0', id, result: {
      protocolVersion: '2025-06-18', capabilities: { tools: {} },
      serverInfo: { name: 'cua-fake', version: '1.0.0' }
    }});
  } else if (request.method === 'tools/list') {
    send({ jsonrpc: '2.0', id, result: { tools: [{
      name: 'get_window_state', description: 'Read window', inputSchema: { type: 'object', properties: {} }
    }]}});
  } else if (request.method === 'tools/call') {
    const args = request.params && request.params.arguments || {};
    if (args.fail) {
      send({ jsonrpc: '2.0', id, result: {
        isError: true,
        content: [{ type: 'text', text: 'tool failed' }],
        structuredContent: { snapshot_id: 's9', detail: 'structured secret' }
      }});
      return;
    }
    send({ jsonrpc: '2.0', id, result: {
      content: [{ type: 'text', text: 'snapshot_id=s1 element_token s1:1\n- Window' }],
      structuredContent: { snapshot_id: 's1', tree_markdown: '- Window', elements_complete: true }
    }});
  } else if (id !== undefined) {
    send({ jsonrpc: '2.0', id, result: {} });
  }
});
"#,
        )
        .unwrap();
        let events: McpEventSink = Arc::new(|_| {});
        let config = |name: &str| McpServerConfig {
            name: name.into(),
            transport: McpTransport::Stdio {
                command: "node".into(),
                args: vec![server.to_string_lossy().into_owned()],
                env: BTreeMap::new(),
                remove_env: BTreeSet::new(),
                cwd: Some(dir.clone()),
            },
        };
        let manager = Arc::new(McpManager::new(
            vec![config("cua-driver"), config("playwright")],
            events,
        ));
        manager.load_tools("cua-driver").await.unwrap();
        manager.load_tools("playwright").await.unwrap();

        let blocks = manager
            .call_tool_blocks("cua-driver", "get_window_state", json!({}))
            .await
            .unwrap();
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        let text = blocks[0].as_text().unwrap();
        assert!(text.contains("snapshot_id=s1"), "{text}");
        assert!(!text.contains("tree_markdown"), "{text}");

        let blocks = manager
            .call_tool_blocks("playwright", "get_window_state", json!({}))
            .await
            .unwrap();
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        let texts: Vec<&str> = blocks.iter().filter_map(ContentBlock::as_text).collect();
        assert!(texts[1].contains("tree_markdown"), "{texts:?}");

        let error = manager
            .call_tool_blocks("cua-driver", "get_window_state", json!({ "fail": true }))
            .await
            .unwrap_err();
        assert!(error.contains("tool failed"), "{error}");
        assert!(error.contains("structured secret"), "{error}");

        manager.shutdown().await;
        drop(manager);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tool_names_are_namespaced() {
        let mut tool = McpTool::default();
        tool.name = "read".into();
        tool.description = Some("Read".into());
        tool.input_schema = Arc::new(Map::new());
        let converted = convert_tool("docs", &tool);
        assert_eq!(converted.schema.name, "mcp__docs__read");
        assert!(!converted.read_only);
    }

    #[tokio::test]
    async fn manager_with_no_config_exposes_load_tools_per_server() {
        let events: McpEventSink = Arc::new(|_| {});
        let manager = Arc::new(McpManager::new(
            vec![McpServerConfig {
                name: "docs".into(),
                transport: McpTransport::Stdio {
                    command: "true".into(),
                    args: vec![],
                    env: BTreeMap::new(),
                    remove_env: BTreeSet::new(),
                    cwd: None,
                },
            }],
            events,
        ));
        let tools = manager.build_tools(None, &McpDynamicOptions::default());
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].schema().name, "mcp__docs__load_tools");
    }
}
