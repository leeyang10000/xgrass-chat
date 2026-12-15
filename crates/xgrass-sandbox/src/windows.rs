//! Windows write-restricted-token sandbox, ported from DSH
//! `sandbox-windows-acl`.
//!
//! A `WRITE_RESTRICTED` token whose restricting SIDs include the logon SID and
//! Everyone (keep-alive), plus a deterministic per-workspace write SID and a
//! per-runtime temp SID under `workspace-write`. Those capability SIDs receive
//! a standing/revocable modify ACE on the workspace/temp directories, and the
//! token is lowered to Low integrity. Every failure is fail-closed: the child
//! is never spawned with the caller's full token.

use std::collections::BTreeMap;
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, HANDLE, HLOCAL, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetNamedSecurityInfoW, SetEntriesInAclW, SetNamedSecurityInfoW,
    DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS,
    SE_FILE_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    AddMandatoryAce, CopySid, CreateRestrictedToken, CreateWellKnownSid, EqualSid, GetLengthSid,
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, InitializeAcl, IsValidSid,
    SetTokenInformation, TokenDefaultDacl, TokenGroups, TokenIntegrityLevel, WinHighLabelSid,
    WinLowLabelSid, WinMediumLabelSid, WinWorldSid, ACL, ACL_REVISION, CONTAINER_INHERIT_ACE,
    DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, LABEL_SECURITY_INFORMATION,
    SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, WRITE_RESTRICTED,
};
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Memory::{LocalAlloc, LMEM_FIXED, LMEM_ZEROINIT};
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, ResumeThread,
    WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    PROCESS_INFORMATION, STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES, STARTUPINFOW,
};

use crate::error::ExecError;
use crate::exec::{CommandSpec, ExecOutput};
use crate::mode::SandboxMode;

const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const SYSTEM_MANDATORY_LABEL_ACE_TYPE: u8 = 0x11;
const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
const SE_GROUP_INTEGRITY: u32 = 0x20;
const TOKEN_MANDATORY_POLICY_NO_WRITE_UP: u32 = 1;
/// Keep cargo's output tree at Medium so the host exe is not inherited down to
/// Low when `grant_write` stamps a Low label on the workspace. A Low host
/// cannot register a notification-area icon (UIPI blocks Explorer).
const PROTECTED_SACL_SECURITY_INFORMATION: u32 = 0x4000_0000;
const FILE_DELETE_CHILD: u32 = 0x40;
const FILE_GENERIC_WRITE: u32 = 0x0012_0116;
const STANDARD_RIGHTS_WRITE: u32 = 0x0002_0000;
const DELETE: u32 = 0x0001_0000;
const GRANT_MASK: u32 = (FILE_GENERIC_WRITE | DELETE | FILE_DELETE_CHILD) & !STANDARD_RIGHTS_WRITE;
const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
const SECURITY_MAX_SID_SIZE: usize = 68;
const INTEGRITY_LEVEL_LOW: u32 = 0x1000;
const INTEGRITY_LEVEL_MEDIUM: u32 = 0x2000;
const INTEGRITY_LEVEL_HIGH: u32 = 0x3000;
/// `STATUS_DLL_INIT_FAILED` as an `i32` exit code.
const STATUS_DLL_INIT_FAILED: i32 = 0xC000_0142u32 as i32;

// ---------------------------------------------------------------------------
// Owned Win32 resources
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Handle(HANDLE);

impl Handle {
    fn new(raw: HANDLE) -> Self {
        Self(raw)
    }

    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

#[derive(Debug)]
struct Sid(*mut c_void);

impl Sid {
    fn raw(&self) -> *mut c_void {
        self.0
    }

    fn from_string(value: &str) -> Result<Self, String> {
        let wide = wide_str(value);
        let mut ptr: *mut c_void = null_mut();
        let ok = unsafe { ConvertStringSidToSidW(wide.as_ptr(), &mut ptr) };
        if ok == 0 || ptr.is_null() {
            return Err(win_fail("ConvertStringSidToSidW"));
        }
        Ok(Self(ptr))
    }

    fn well_known(kind: i32) -> Result<Self, String> {
        let ptr = local_alloc(SECURITY_MAX_SID_SIZE)?;
        let mut size = SECURITY_MAX_SID_SIZE as u32;
        let ok = unsafe { CreateWellKnownSid(kind, null_mut(), ptr, &mut size) };
        if ok == 0 {
            unsafe {
                LocalFree(ptr as HLOCAL);
            }
            return Err(win_fail("CreateWellKnownSid"));
        }
        if unsafe { IsValidSid(ptr) } == 0 {
            unsafe {
                LocalFree(ptr as HLOCAL);
            }
            return Err(win_fail("IsValidSid"));
        }
        Ok(Self(ptr))
    }

    fn copy_from(source: *mut c_void) -> Result<Self, String> {
        let length = unsafe { GetLengthSid(source) };
        if length == 0 {
            return Err(win_fail("GetLengthSid"));
        }
        let ptr = local_alloc(length as usize)?;
        if unsafe { CopySid(length, ptr, source) } == 0 {
            unsafe {
                LocalFree(ptr as HLOCAL);
            }
            return Err(win_fail("CopySid"));
        }
        Ok(Self(ptr))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0 as HLOCAL);
            }
        }
    }
}

unsafe impl Send for Sid {}
unsafe impl Sync for Sid {}

/// Owns a `GetNamedSecurityInfoW` descriptor (which owns its DACL/SACL).
struct Descriptor(*mut c_void);

impl Drop for Descriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0 as HLOCAL);
            }
        }
    }
}

/// Owns a `LocalAlloc`'d ACL from `AddMandatoryAce` or `SetEntriesInAclW`.
struct Acl(*mut ACL);

impl Drop for Acl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0 as HLOCAL);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The prepared sandbox
// ---------------------------------------------------------------------------

pub struct WindowsSandbox {
    mode: SandboxMode,
    /// DSH's write-restricted token. PowerShell and native programs use it.
    strict_token: Handle,
    /// The same restricted list plus the caller's user SID, created only for
    /// `workspace-write`. MSYS2/Cygwin (Git Bash) builds its signal pipe and
    /// shared-memory objects with an SD naming the user SID, which the strict
    /// pass-2 check cannot satisfy. The token keeps the Low-integrity label and
    /// the ACL grants; read-only deliberately has none, so a standing Low label
    /// cannot turn an earlier workspace grant into write access.
    msys_token: Option<Handle>,
    workspace_sid: Option<Sid>,
    temp_sid: Option<Sid>,
    temp_dir: Option<PathBuf>,
}

unsafe impl Send for WindowsSandbox {}
unsafe impl Sync for WindowsSandbox {}

impl WindowsSandbox {
    pub fn new(mode: SandboxMode, workspace: &Path, temp: Option<&Path>) -> Result<Self, String> {
        let current = open_current_token()?;
        let low = Sid::well_known(WinLowLabelSid)?;
        let world = Sid::well_known(WinWorldSid)?;

        let mut workspace_sid = None;
        let mut temp_sid = None;
        let mut temp_granted = false;

        if mode == SandboxMode::WorkspaceWrite {
            let sid = Sid::from_string(&workspace_write_sid(workspace))?;
            grant_write(workspace, &sid, &low, &world)?;
            // `grant_write` propagates an inheritable Low label. Cargo writes
            // the host exe under `workspace/target`; block that inheritance so
            // the host keeps the user's integrity (Explorer rejects tray icons
            // from a lower IL — Medium cannot notify a High explorer).
            let cargo_target = workspace.join("target");
            if cargo_target.exists() {
                let _ = protect_from_inherited_low(&cargo_target);
            }
            workspace_sid = Some(sid);

            if let Some(temp) = temp {
                let sid = Sid::from_string(&temp_write_sid(temp))?;
                grant_write(temp, &sid, &low, &world)?;
                temp_granted = true;
                temp_sid = Some(sid);
            }
        }

        let prepared = (|| -> Result<(Handle, Option<Handle>), String> {
            let logon = find_logon_sid(current.raw())?;
            let build = |with_user_sid: bool| -> Result<Handle, String> {
                let restricted = create_restricted_token(
                    current.raw(),
                    &logon,
                    &world,
                    workspace_sid.as_ref(),
                    temp_sid.as_ref(),
                    mode,
                    with_user_sid,
                )?;
                restrict_integrity(restricted.raw(), &low)?;
                let default_sid = temp_sid
                    .as_ref()
                    .or(workspace_sid.as_ref())
                    .unwrap_or(&world);
                set_default_dacl(restricted.raw(), default_sid)?;
                Ok(restricted)
            };
            let strict = build(false)?;
            let msys = if mode == SandboxMode::WorkspaceWrite {
                Some(build(true)?)
            } else {
                None
            };
            Ok((strict, msys))
        })();

        let (strict_token, msys_token) = match prepared {
            Ok(tokens) => tokens,
            Err(error) => {
                if temp_granted {
                    if let (Some(temp), Some(sid)) = (temp, temp_sid.as_ref()) {
                        let _ = revoke_write(temp, sid);
                    }
                }
                return Err(error);
            }
        };

        Ok(Self {
            mode,
            strict_token,
            msys_token,
            workspace_sid,
            temp_sid,
            temp_dir: temp.map(Path::to_path_buf),
        })
    }

    fn token_raw(&self, msys: bool) -> HANDLE {
        if msys {
            if let Some(token) = self.msys_token.as_ref() {
                return token.raw();
            }
        }
        self.strict_token.raw()
    }

    fn temp_dir(&self) -> Option<&Path> {
        self.temp_dir.as_deref()
    }
}

impl Drop for WindowsSandbox {
    fn drop(&mut self) {
        if let (Some(temp), Some(sid)) = (self.temp_dir.as_deref(), self.temp_sid.as_ref()) {
            let _ = revoke_write(temp, sid);
        }
        let _ = &self.mode;
        let _ = &self.workspace_sid;
    }
}

// ---------------------------------------------------------------------------
// Process execution
// ---------------------------------------------------------------------------

enum Event {
    Out(Vec<u8>),
    Err(Vec<u8>),
    ClosedOut,
    ClosedErr,
    Exit {
        code: i32,
        failure: Option<ExecError>,
    },
}

pub async fn exec<OnOut, OnErr>(
    sandbox: &WindowsSandbox,
    mode: SandboxMode,
    spec: CommandSpec,
    timeout: Option<Duration>,
    cancel: Option<&CancellationToken>,
    on_stdout: &mut OnOut,
    on_stderr: &mut OnErr,
) -> Result<ExecOutput, ExecError>
where
    OnOut: FnMut(&str) + Send,
    OnErr: FnMut(&str) + Send,
{
    let _ = mode;
    if let Some(token) = cancel {
        if token.is_cancelled() {
            return Err(ExecError::aborted());
        }
    }
    let token = sandbox.token_raw(spec.msys) as usize;
    let temp_dir = sandbox.temp_dir().map(Path::to_path_buf);
    let cancel = cancel.cloned();
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let blocking = tokio::task::spawn_blocking(move || {
        spawn_process(token, spec, timeout, cancel, temp_dir, tx);
    });

    let mut stdout_decoder = crate::output_decode::StreamDecoder::new();
    let mut stderr_decoder = crate::output_decode::StreamDecoder::new();
    let mut output = ExecOutput::default();
    let mut failure = None;
    let mut saw_exit = false;

    while let Some(event) = rx.recv().await {
        match event {
            Event::Out(bytes) => {
                let text = stdout_decoder.push(&bytes);
                if !text.is_empty() {
                    output.stdout.push_str(&text);
                    on_stdout(&text);
                }
            }
            Event::Err(bytes) => {
                let text = stderr_decoder.push(&bytes);
                if !text.is_empty() {
                    output.stderr.push_str(&text);
                    on_stderr(&text);
                }
            }
            Event::ClosedOut | Event::ClosedErr => {}
            Event::Exit {
                code,
                failure: error,
            } => {
                output.exit_code = code;
                failure = error;
                saw_exit = true;
                break;
            }
        }
    }

    let trailing_stdout = stdout_decoder.finish();
    if !trailing_stdout.is_empty() {
        output.stdout.push_str(&trailing_stdout);
        on_stdout(&trailing_stdout);
    }
    let trailing_stderr = stderr_decoder.finish();
    if !trailing_stderr.is_empty() {
        output.stderr.push_str(&trailing_stderr);
        on_stderr(&trailing_stderr);
    }

    let blocked = blocking.await;
    if blocked.is_err() {
        return Err(ExecError::spawn("the Windows sandbox spawn task panicked"));
    }
    if let Some(error) = failure {
        return Err(error);
    }
    if !saw_exit {
        return Err(ExecError::spawn(
            "the Windows sandbox exited without reporting a status",
        ));
    }
    if output.exit_code == STATUS_DLL_INIT_FAILED {
        return Err(ExecError::runner_failed(format!(
            "child failed DLL initialization (STATUS_DLL_INIT_FAILED / 0xC0000142); \
             on Windows, MSYS2/Git Bash cannot start under the read-only sandbox token — \
             use PowerShell or switch to danger-full-access{}",
            if output.stderr.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", output.stderr.trim())
            }
        )));
    }
    Ok(output)
}

fn spawn_process(
    token: usize,
    spec: CommandSpec,
    timeout: Option<Duration>,
    cancel: Option<CancellationToken>,
    temp_dir: Option<PathBuf>,
    tx: mpsc::UnboundedSender<Event>,
) {
    if cancel.as_ref().is_some_and(|token| token.is_cancelled()) {
        let _ = tx.send(Event::Exit {
            code: -1,
            failure: Some(ExecError::aborted()),
        });
        return;
    }

    let job = match create_job() {
        Ok(job) => job,
        Err(error) => {
            let _ = tx.send(Event::Exit {
                code: -1,
                failure: Some(ExecError::unavailable(error)),
            });
            return;
        }
    };

    let mut stdin_read = null_mut();
    let mut stdin_write = null_mut();
    let mut stdout_read = null_mut();
    let mut stdout_write = null_mut();
    let mut stderr_read = null_mut();
    let mut stderr_write = null_mut();
    let inherit = windows_sys::Win32::Security::SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<windows_sys::Win32::Security::SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    for (read, write, label) in [
        (&mut stdin_read, &mut stdin_write, "stdin"),
        (&mut stdout_read, &mut stdout_write, "stdout"),
        (&mut stderr_read, &mut stderr_write, "stderr"),
    ] {
        if unsafe { CreatePipe(read, write, &inherit, 0) } == 0 {
            let _ = tx.send(Event::Exit {
                code: -1,
                failure: Some(ExecError::unavailable(format!(
                    "windows-acl: CreatePipe({label}): {}",
                    last_error()
                ))),
            });
            return;
        }
    }
    // The child inherits its stdin read end and its stdout/stderr write ends;
    // the parent's ends must not leak into it.
    make_non_inheritable(stdin_write);
    make_non_inheritable(stdout_read);
    make_non_inheritable(stderr_read);

    let process = (|| -> Result<(Handle, Handle), String> {
        let environment = build_environment(&spec, temp_dir.as_deref());
        let command_line = build_command_line(&spec.program, &spec.args);
        let mut command_line = wide_os(OsStr::new(&command_line));
        let cwd = wide_os(spec.cwd.as_os_str());
        let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW;
        startup.wShowWindow = 0; // SW_HIDE
        startup.hStdInput = stdin_read;
        startup.hStdOutput = stdout_write;
        startup.hStdError = stderr_write;
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        let created = unsafe {
            CreateProcessAsUserW(
                token as HANDLE,
                null(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_NO_WINDOW | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                environment.as_ptr() as *const c_void,
                cwd.as_ptr(),
                &startup,
                &mut info,
            )
        };
        if created == 0 {
            return Err(format!(
                "windows-acl: CreateProcessAsUserW({}): {}",
                spec.program.display(),
                last_error()
            ));
        }
        let process = Handle::new(info.hProcess);
        let thread = Handle::new(info.hThread);

        if unsafe { AssignProcessToJobObject(job.raw(), process.raw()) } == 0 {
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(process.raw(), 1);
            }
            return Err(format!(
                "windows-acl: AssignProcessToJobObject: {}",
                last_error()
            ));
        }
        if unsafe { ResumeThread(thread.raw()) } == u32::MAX {
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(process.raw(), 1);
            }
            return Err(format!("windows-acl: ResumeThread: {}", last_error()));
        }
        Ok((process, thread))
    })();

    // The child owns the read ends of stdin and the write ends of stdout/stderr
    // now; close the parent copies so stdin sees EOF and the readers see EOF
    // when the child exits.
    unsafe {
        CloseHandle(stdin_read);
        CloseHandle(stdin_write);
        CloseHandle(stdout_write);
        CloseHandle(stderr_write);
    }

    let (process, thread) = match process {
        Ok(pair) => pair,
        Err(error) => {
            drop(job);
            let _ = tx.send(Event::Exit {
                code: -1,
                failure: Some(ExecError::unavailable(error)),
            });
            return;
        }
    };
    drop(thread);

    let exited = Arc::new(AtomicBool::new(false));
    let out_handle = Handle::new(stdout_read);
    let err_handle = Handle::new(stderr_read);
    let out_tx = tx.clone();
    let err_tx = tx.clone();
    let out_flag = exited.clone();
    let err_flag = exited.clone();
    let out_reader = std::thread::spawn(move || drain_pipe(out_handle, out_tx, true, out_flag));
    let err_reader = std::thread::spawn(move || drain_pipe(err_handle, err_tx, false, err_flag));

    let started = Instant::now();
    let mut cancelled = false;
    let mut timed_out = false;
    loop {
        let wait = unsafe { WaitForSingleObject(process.raw(), 50) };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        if wait == u32::MAX {
            break;
        }
        if cancel.as_ref().is_some_and(|token| token.is_cancelled()) {
            cancelled = true;
            break;
        }
        if timeout.is_some_and(|timeout| started.elapsed() >= timeout) {
            timed_out = true;
            break;
        }
    }
    if cancelled || timed_out {
        unsafe {
            TerminateJobObject(job.raw(), 1);
            WaitForSingleObject(process.raw(), 5000);
        }
    }
    exited.store(true, Ordering::SeqCst);

    let _ = out_reader.join();
    let _ = err_reader.join();

    let mut code = -1i32;
    let mut exit_code = 0u32;
    if unsafe { GetExitCodeProcess(process.raw(), &mut exit_code) } != 0 {
        code = exit_code as i32;
    }
    drop(process);
    drop(job);

    let failure = if cancelled {
        Some(ExecError::aborted())
    } else if timed_out {
        Some(ExecError::timeout())
    } else {
        None
    };
    let _ = tx.send(Event::Exit { code, failure });
}

fn drain_pipe(
    handle: Handle,
    tx: mpsc::UnboundedSender<Event>,
    is_stdout: bool,
    exited: Arc<AtomicBool>,
) {
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        let mut available = 0u32;
        let peeked = unsafe {
            PeekNamedPipe(
                handle.raw(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        };
        if peeked == 0 {
            break;
        }
        if available > 0 {
            let size = available.min(buffer.len() as u32);
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    handle.raw(),
                    buffer.as_mut_ptr(),
                    size,
                    &mut read,
                    null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                break;
            }
            let chunk = buffer[..read as usize].to_vec();
            let event = if is_stdout {
                Event::Out(chunk)
            } else {
                Event::Err(chunk)
            };
            if tx.send(event).is_err() {
                return;
            }
        } else if exited.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
            let mut again = 0u32;
            let peeked = unsafe {
                PeekNamedPipe(
                    handle.raw(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut again,
                    null_mut(),
                )
            };
            if peeked == 0 || again == 0 {
                break;
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let _ = tx.send(if is_stdout {
        Event::ClosedOut
    } else {
        Event::ClosedErr
    });
}

// ---------------------------------------------------------------------------
// Token construction
// ---------------------------------------------------------------------------

fn open_current_token() -> Result<Handle, String> {
    let mut token: HANDLE = null_mut();
    let rights = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY;
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), rights, &mut token) };
    if ok == 0 || token.is_null() {
        return Err(format!("windows-acl: OpenProcessToken: {}", last_error()));
    }
    Ok(Handle::new(token))
}

fn find_logon_sid(token: HANDLE) -> Result<Sid, String> {
    let buffer = token_information(token, TokenGroups)?;
    let base = std::mem::offset_of!(windows_sys::Win32::Security::TOKEN_GROUPS, Groups);
    let stride = std::mem::size_of::<SID_AND_ATTRIBUTES>();
    let count = u32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
    for index in 0..count as usize {
        let offset = base + index * stride;
        if offset + stride > buffer.len() {
            break;
        }
        let sid =
            unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(offset) as *const *mut c_void) };
        let attributes =
            unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(offset + 8) as *const u32) };
        if attribute_is_logon_id(attributes) && !sid.is_null() {
            return Sid::copy_from(sid);
        }
    }
    Err(format!(
        "windows-acl: no logon SID was found among {count} token groups"
    ))
}

fn attribute_is_logon_id(attributes: u32) -> bool {
    attributes & SE_GROUP_LOGON_ID == SE_GROUP_LOGON_ID
}

fn user_sid(token: HANDLE) -> Result<Sid, String> {
    let buffer = token_information(token, windows_sys::Win32::Security::TokenUser)?;
    let sid = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const *mut c_void) };
    if sid.is_null() {
        return Err("windows-acl: TokenUser carries no SID".into());
    }
    Sid::copy_from(sid)
}

fn create_restricted_token(
    current: HANDLE,
    logon: &Sid,
    world: &Sid,
    workspace: Option<&Sid>,
    temp: Option<&Sid>,
    mode: SandboxMode,
    with_user_sid: bool,
) -> Result<Handle, String> {
    let user = if with_user_sid {
        Some(user_sid(current)?)
    } else {
        None
    };
    let mut sids: Vec<SID_AND_ATTRIBUTES> = vec![
        SID_AND_ATTRIBUTES {
            Sid: logon.raw(),
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: world.raw(),
            Attributes: 0,
        },
    ];
    if let Some(user) = user.as_ref() {
        sids.push(SID_AND_ATTRIBUTES {
            Sid: user.raw(),
            Attributes: 0,
        });
    }
    if mode == SandboxMode::WorkspaceWrite {
        if let Some(workspace) = workspace {
            sids.push(SID_AND_ATTRIBUTES {
                Sid: workspace.raw(),
                Attributes: 0,
            });
        }
        if let Some(temp) = temp {
            sids.push(SID_AND_ATTRIBUTES {
                Sid: temp.raw(),
                Attributes: 0,
            });
        }
        if workspace.is_none() && temp.is_none() {
            return Err("windows-acl: workspace-write requires at least one write SID".into());
        }
    }
    let mut token: HANDLE = null_mut();
    let ok = unsafe {
        CreateRestrictedToken(
            current,
            DISABLE_MAX_PRIVILEGE | WRITE_RESTRICTED,
            0,
            null(),
            0,
            null(),
            sids.len() as u32,
            sids.as_ptr(),
            &mut token,
        )
    };
    if ok == 0 || token.is_null() {
        return Err(format!(
            "windows-acl: CreateRestrictedToken: {}",
            last_error()
        ));
    }
    Ok(Handle::new(token))
}

fn restrict_integrity(token: HANDLE, low: &Sid) -> Result<(), String> {
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: low.raw(),
            Attributes: SE_GROUP_INTEGRITY,
        },
    };
    let ok = unsafe {
        SetTokenInformation(
            token,
            TokenIntegrityLevel,
            &label as *const TOKEN_MANDATORY_LABEL as *const c_void,
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        )
    };
    if ok == 0 {
        return Err(format!(
            "windows-acl: SetTokenInformation(TokenIntegrityLevel): {}",
            last_error()
        ));
    }
    Ok(())
}

fn set_default_dacl(token: HANDLE, sid: &Sid) -> Result<(), String> {
    let buffer = token_information(token, TokenDefaultDacl)?;
    let current = unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const *mut ACL) };
    if current.is_null() {
        return Err("windows-acl: the token carries no default DACL".into());
    }
    let entry = explicit_access(
        sid.raw(),
        GRANT_ACCESS,
        FILE_ALL_ACCESS,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    );
    let mut merged: *mut ACL = null_mut();
    let result = unsafe { SetEntriesInAclW(1, &entry, current, &mut merged) };
    if result != 0 || merged.is_null() {
        return Err(format!(
            "windows-acl: SetEntriesInAclW(default DACL) failed with {result}"
        ));
    }
    let merged_acl = Acl(merged);
    let ok = unsafe {
        SetTokenInformation(
            token,
            TokenDefaultDacl,
            &merged_acl.0 as *const *mut ACL as *const c_void,
            std::mem::size_of::<*mut ACL>() as u32,
        )
    };
    if ok == 0 {
        return Err(format!(
            "windows-acl: SetTokenInformation(TokenDefaultDacl): {}",
            last_error()
        ));
    }
    Ok(())
}

fn token_information(
    token: HANDLE,
    class: windows_sys::Win32::Security::TOKEN_INFORMATION_CLASS,
) -> Result<Vec<u8>, String> {
    let mut needed = 0u32;
    unsafe {
        GetTokenInformation(token, class, null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        return Err(format!(
            "windows-acl: GetTokenInformation(size): {}",
            last_error()
        ));
    }
    let mut buffer = vec![0u8; needed as usize];
    let ok = unsafe {
        GetTokenInformation(
            token,
            class,
            buffer.as_mut_ptr() as *mut c_void,
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(format!(
            "windows-acl: GetTokenInformation: {}",
            last_error()
        ));
    }
    Ok(buffer)
}

// ---------------------------------------------------------------------------
// Mandatory integrity labels
// ---------------------------------------------------------------------------

/// Read the integrity level RID of the current process token (0x2000 Medium,
/// 0x3000 High on the systems this app runs on).
pub fn process_integrity_rid() -> Result<u32, String> {
    let mut token: HANDLE = null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 || token.is_null() {
        return Err(format!(
            "windows-acl: OpenProcessToken(query integrity): {}",
            last_error()
        ));
    }
    let token = Handle::new(token);
    let buffer = token_information(token.raw(), TokenIntegrityLevel)?;
    if buffer.len() < std::mem::size_of::<TOKEN_MANDATORY_LABEL>() {
        return Err("windows-acl: TokenIntegrityLevel buffer is too small".into());
    }
    let label =
        unsafe { std::ptr::read_unaligned(buffer.as_ptr() as *const TOKEN_MANDATORY_LABEL) };
    sid_integrity_rid(label.Label.Sid)
        .ok_or_else(|| "windows-acl: the process token has no integrity SID".into())
}

/// Read the explicit mandatory-label RID on `path`, if it has one. An unlabeled
/// object is effectively Medium on Windows.
pub fn file_integrity_rid(path: &Path) -> Result<Option<u32>, String> {
    let wide = wide_os(path.as_os_str());
    let mut owner: *mut c_void = null_mut();
    let mut group: *mut c_void = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut sacl: *mut ACL = null_mut();
    let mut descriptor: *mut c_void = null_mut();
    let read = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            &mut owner,
            &mut group,
            &mut dacl,
            &mut sacl,
            &mut descriptor,
        )
    };
    if read != 0 {
        return Err(format!(
            "windows-acl: GetNamedSecurityInfoW(label {}): {read}",
            path.display()
        ));
    }
    let _descriptor = Descriptor(descriptor);
    Ok(label_rid_from_acl(sacl))
}

/// Match `path`'s mandatory integrity label to the current process so a child
/// spawned from a High host does not silently drop to Medium (UIPI would then
/// block desktop control against the High host itself).
pub fn match_file_integrity_to_process(path: &Path) -> Result<(), String> {
    let process_rid = process_integrity_rid()?;
    let file_rid = file_integrity_rid(path)?.unwrap_or(INTEGRITY_LEVEL_MEDIUM);
    if file_rid == process_rid {
        return Ok(());
    }
    let Some(sid_type) = label_sid_type_for_rid(process_rid)? else {
        // Never stamp Low onto the sidecar; a lower host already yields a
        // matching (or lower) child integrity.
        return Ok(());
    };
    let label = Sid::well_known(sid_type)?;
    let label_acl = Acl(build_file_mandatory_label_acl(&label)?);
    let wide = wide_os(path.as_os_str());
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION | PROTECTED_SACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            label_acl.0,
        )
    };
    if applied != 0 {
        return Err(format!(
            "windows-acl: SetNamedSecurityInfoW(match integrity {}): {applied}",
            path.display()
        ));
    }
    Ok(())
}

fn label_sid_type_for_rid(rid: u32) -> Result<Option<i32>, String> {
    match rid {
        INTEGRITY_LEVEL_MEDIUM => Ok(Some(WinMediumLabelSid)),
        INTEGRITY_LEVEL_HIGH => Ok(Some(WinHighLabelSid)),
        rid if rid <= INTEGRITY_LEVEL_LOW => Ok(None),
        other => Err(format!(
            "windows-acl: unsupported process integrity level 0x{other:x}"
        )),
    }
}

fn sid_integrity_rid(sid: *mut c_void) -> Option<u32> {
    if sid.is_null() || unsafe { IsValidSid(sid) } == 0 {
        return None;
    }
    unsafe {
        let count_ptr = GetSidSubAuthorityCount(sid);
        if count_ptr.is_null() {
            return None;
        }
        let count = *count_ptr as u32;
        if count == 0 {
            return None;
        }
        let rid_ptr = GetSidSubAuthority(sid, count - 1);
        if rid_ptr.is_null() {
            return None;
        }
        Some(*rid_ptr)
    }
}

fn label_rid_from_acl(acl: *const ACL) -> Option<u32> {
    if acl.is_null() {
        return None;
    }
    let header = unsafe { std::ptr::read_unaligned(acl) };
    let acl_size = header.AclSize as usize;
    let ace_count = header.AceCount as usize;
    if !(8..=1_048_576).contains(&acl_size) {
        return None;
    }
    let base = acl as *const u8;
    let mut offset = 8usize;
    for _ in 0..ace_count {
        if offset + 4 > acl_size {
            return None;
        }
        let ace_size =
            unsafe { std::ptr::read_unaligned(base.add(offset + 2) as *const u16) } as usize;
        if ace_size < 8 || offset + ace_size > acl_size {
            return None;
        }
        let ace_type = unsafe { *base.add(offset) };
        // ACE header (8 bytes) + at least a 12-byte label SID.
        if ace_type == SYSTEM_MANDATORY_LABEL_ACE_TYPE && ace_size >= 8 + 12 {
            let sid = unsafe { base.add(offset + 8) as *mut c_void };
            if let Some(rid) = sid_integrity_rid(sid) {
                return Some(rid);
            }
        }
        offset += ace_size;
    }
    None
}

fn build_file_mandatory_label_acl(sid: &Sid) -> Result<*mut ACL, String> {
    build_mandatory_label_acl_with(sid, 0)
}

// ---------------------------------------------------------------------------
// ACL materialization
// ---------------------------------------------------------------------------

fn grant_write(path: &Path, sid: &Sid, low: &Sid, world: &Sid) -> Result<(), String> {
    let wide = wide_os(path.as_os_str());
    let mut owner: *mut c_void = null_mut();
    let mut group: *mut c_void = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut sacl: *mut ACL = null_mut();
    let mut descriptor: *mut c_void = null_mut();
    let read = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
            &mut owner,
            &mut group,
            &mut dacl,
            &mut sacl,
            &mut descriptor,
        )
    };
    if read != 0 {
        return Err(format!(
            "windows-acl: GetNamedSecurityInfoW({}): {read}",
            path.display()
        ));
    }
    let _descriptor = Descriptor(descriptor);

    if !dacl.is_null()
        && !sacl.is_null()
        && has_exact_entry(
            dacl,
            ACCESS_ALLOWED_ACE_TYPE,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            GRANT_MASK,
            sid.raw(),
        )
        && has_exact_entry(
            dacl,
            ACCESS_DENIED_ACE_TYPE,
            CONTAINER_INHERIT_ACE,
            FILE_DELETE_CHILD,
            world.raw(),
        )
        && has_exact_entry(
            sacl,
            SYSTEM_MANDATORY_LABEL_ACE_TYPE,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            TOKEN_MANDATORY_POLICY_NO_WRITE_UP,
            low.raw(),
        )
    {
        return Ok(());
    }

    let label = build_low_label_acl(low)?;
    let label_acl = Acl(label);
    let entries = [
        explicit_access(
            world.raw(),
            DENY_ACCESS,
            FILE_DELETE_CHILD,
            CONTAINER_INHERIT_ACE,
        ),
        explicit_access(
            sid.raw(),
            GRANT_ACCESS,
            GRANT_MASK,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        ),
    ];
    let mut merged: *mut ACL = null_mut();
    let result = unsafe { SetEntriesInAclW(2, entries.as_ptr(), dacl, &mut merged) };
    if result != 0 || merged.is_null() {
        return Err(format!(
            "windows-acl: SetEntriesInAclW({}) failed with {result}",
            path.display()
        ));
    }
    let merged_acl = Acl(merged);
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            merged_acl.0,
            label_acl.0,
        )
    };
    if applied != 0 {
        return Err(format!(
            "windows-acl: SetNamedSecurityInfoW({}): {applied}",
            path.display()
        ));
    }
    Ok(())
}

fn revoke_write(path: &Path, sid: &Sid) -> Result<(), String> {
    let wide = wide_os(path.as_os_str());
    let mut owner: *mut c_void = null_mut();
    let mut group: *mut c_void = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut sacl: *mut ACL = null_mut();
    let mut descriptor: *mut c_void = null_mut();
    let read = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            &mut owner,
            &mut group,
            &mut dacl,
            &mut sacl,
            &mut descriptor,
        )
    };
    if read != 0 {
        return Err(format!(
            "windows-acl: GetNamedSecurityInfoW({}): {read}",
            path.display()
        ));
    }
    let _descriptor = Descriptor(descriptor);
    if dacl.is_null() {
        return Ok(());
    }
    let entry = explicit_access(sid.raw(), REVOKE_ACCESS, 0, 0);
    let mut merged: *mut ACL = null_mut();
    let result = unsafe { SetEntriesInAclW(1, &entry, dacl, &mut merged) };
    if result != 0 || merged.is_null() {
        return Err(format!(
            "windows-acl: SetEntriesInAclW(revoke {}) failed with {result}",
            path.display()
        ));
    }
    let merged_acl = Acl(merged);
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            merged_acl.0,
            null(),
        )
    };
    if applied != 0 {
        return Err(format!(
            "windows-acl: SetNamedSecurityInfoW(revoke {}): {applied}",
            path.display()
        ));
    }
    Ok(())
}

fn build_low_label_acl(low: &Sid) -> Result<*mut ACL, String> {
    build_mandatory_label_acl(low)
}

fn build_mandatory_label_acl(sid: &Sid) -> Result<*mut ACL, String> {
    build_mandatory_label_acl_with(sid, SUB_CONTAINERS_AND_OBJECTS_INHERIT)
}

fn build_mandatory_label_acl_with(sid: &Sid, ace_flags: u32) -> Result<*mut ACL, String> {
    let sid_length = unsafe { GetLengthSid(sid.raw()) };
    if sid_length == 0 {
        return Err(win_fail("GetLengthSid"));
    }
    let acl_length = 8 + 8 + sid_length as usize;
    let ptr = local_alloc(acl_length)?;
    let acl = ptr as *mut ACL;
    if unsafe { InitializeAcl(acl, acl_length as u32, ACL_REVISION) } == 0 {
        unsafe {
            LocalFree(ptr as HLOCAL);
        }
        return Err(win_fail("InitializeAcl"));
    }
    if unsafe {
        AddMandatoryAce(
            acl,
            ACL_REVISION,
            ace_flags,
            TOKEN_MANDATORY_POLICY_NO_WRITE_UP,
            sid.raw(),
        )
    } == 0
    {
        unsafe {
            LocalFree(ptr as HLOCAL);
        }
        return Err(win_fail("AddMandatoryAce"));
    }
    Ok(acl)
}

fn empty_acl() -> Result<*mut ACL, String> {
    let acl_length = 64usize;
    let ptr = local_alloc(acl_length)?;
    if unsafe { InitializeAcl(ptr as *mut ACL, acl_length as u32, ACL_REVISION) } == 0 {
        unsafe {
            LocalFree(ptr as HLOCAL);
        }
        return Err(win_fail("InitializeAcl"));
    }
    Ok(ptr as *mut ACL)
}

fn protect_from_inherited_low(path: &Path) -> Result<(), String> {
    // Empty protected SACL: do not inherit the workspace Low label, and do
    // not stamp Medium either. The host must match Explorer's IL (High on an
    // elevated desktop, Medium under UAC).
    let label_acl = Acl(empty_acl()?);
    let wide = wide_os(path.as_os_str());
    let applied = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION | PROTECTED_SACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            label_acl.0,
        )
    };
    if applied != 0 {
        return Err(format!(
            "windows-acl: protect from inherited low {}: {applied}",
            path.display()
        ));
    }
    Ok(())
}

fn explicit_access(
    sid: *mut c_void,
    mode: i32,
    permissions: u32,
    inheritance: u32,
) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: permissions,
        grfAccessMode: mode,
        grfInheritance: inheritance,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid as windows_sys::core::PWSTR,
        },
    }
}

fn has_exact_entry(
    acl: *const ACL,
    ace_type: u8,
    inheritance: u32,
    mask: u32,
    sid: *mut c_void,
) -> bool {
    let header = unsafe { std::ptr::read_unaligned(acl) };
    let acl_size = header.AclSize as usize;
    let ace_count = header.AceCount as usize;
    if !(8..=1_048_576).contains(&acl_size) {
        return false;
    }
    let base = acl as *const u8;
    let mut offset = 8usize;
    for _ in 0..ace_count {
        let ace_size =
            unsafe { std::ptr::read_unaligned(base.add(offset + 2) as *const u16) } as usize;
        if ace_size < 8 || offset + ace_size > acl_size {
            return false;
        }
        let found_type = unsafe { *base.add(offset) };
        let found_inheritance = unsafe { *base.add(offset + 1) };
        let found_mask = unsafe { std::ptr::read_unaligned(base.add(offset + 4) as *const u32) };
        if found_type == ace_type && found_inheritance == inheritance as u8 && found_mask == mask {
            let found_sid = unsafe { base.add(offset + 8) as *mut c_void };
            if unsafe { EqualSid(found_sid, sid) } != 0 {
                return true;
            }
        }
        offset += ace_size;
    }
    false
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub fn workspace_write_sid(workspace: &Path) -> String {
    derive_sid(sid_seed(workspace).as_bytes(), false)
}

pub fn temp_write_sid(temp: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"temp\0");
    hasher.update(sid_seed(temp).as_bytes());
    sid_from_digest(&hasher.finalize(), true)
}

fn derive_sid(seed: &[u8], domain_separated: bool) -> String {
    let digest = Sha256::digest(seed);
    sid_from_digest(&digest, domain_separated)
}

fn sid_from_digest(digest: &[u8], domain_separated: bool) -> String {
    let first =
        (u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) % (2u32.pow(30) - 1)) + 1;
    let second =
        (u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) % (2u32.pow(30) - 1)) + 1;
    if domain_separated {
        format!("S-1-4-{first}-{second}-1")
    } else {
        format!("S-1-4-{first}-{second}")
    }
}

fn sid_seed(path: &Path) -> String {
    let value = path.to_string_lossy().to_string();
    value
        .strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or(value)
}

fn create_job() -> Result<Handle, String> {
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(format!("windows-acl: CreateJobObjectW: {}", last_error()));
    }
    let job = Handle::new(job);
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let ok = unsafe {
        SetInformationJobObject(
            job.raw(),
            JobObjectExtendedLimitInformation,
            &limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(format!(
            "windows-acl: SetInformationJobObject: {}",
            last_error()
        ));
    }
    Ok(job)
}

fn make_non_inheritable(handle: HANDLE) {
    unsafe {
        windows_sys::Win32::Foundation::SetHandleInformation(
            handle,
            windows_sys::Win32::Foundation::HANDLE_FLAG_INHERIT,
            0,
        );
    }
}

fn local_alloc(bytes: usize) -> Result<*mut c_void, String> {
    let ptr = unsafe { LocalAlloc(LMEM_FIXED | LMEM_ZEROINIT, bytes.max(1)) };
    if ptr.is_null() {
        return Err(format!("windows-acl: LocalAlloc: {}", last_error()));
    }
    Ok(ptr)
}

fn win_fail(api: &str) -> String {
    format!("windows-acl: {api}: {}", last_error())
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

fn wide_str(value: &str) -> Vec<u16> {
    wide_os(OsStr::new(value))
}

fn wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn build_environment(spec: &CommandSpec, temp_dir: Option<&Path>) -> Vec<u16> {
    let mut values: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    if spec.inherit_env {
        for (key, value) in std::env::vars_os() {
            values.insert(key.to_string_lossy().to_uppercase(), (key, value));
        }
    }
    for (key, value) in &spec.env {
        values.insert(
            key.to_uppercase(),
            (OsString::from(key), OsString::from(value)),
        );
    }
    // The runner rewrites the temp variables to the private directory, so
    // tools that use TMP/TEMP write into the one granted temp capability.
    if let Some(temp_dir) = temp_dir {
        let value = temp_dir.as_os_str().to_os_string();
        for key in ["TMP", "TEMP", "TMPDIR"] {
            values.insert(key.to_string(), (OsString::from(key), value.clone()));
        }
    }
    if !values.contains_key("LANG") && !values.contains_key("LC_ALL") {
        values.insert(
            "LANG".to_string(),
            (OsString::from("LANG"), OsString::from("C.UTF-8")),
        );
    }
    let mut block = Vec::new();
    for (_, (key, value)) in values {
        block.extend(
            format!("{}={}", key.to_string_lossy(), value.to_string_lossy()).encode_utf16(),
        );
        block.push(0);
    }
    block.push(0);
    block
}

fn build_command_line(program: &Path, args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push(quote_arg(&program.to_string_lossy()));
    for arg in args {
        parts.push(quote_arg(arg));
    }
    parts.join(" ")
}

fn quote_arg(argument: &str) -> String {
    if argument.is_empty() {
        return "\"\"".into();
    }
    if !argument.chars().any(|ch| ch.is_whitespace() || ch == '"') {
        return argument.to_string();
    }
    let mut quoted = String::from("\"");
    let chars: Vec<char> = argument.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let mut backslashes = 0;
        while index < chars.len() && chars[index] == '\\' {
            backslashes += 1;
            index += 1;
        }
        if index == chars.len() {
            quoted.push_str(&"\\".repeat(backslashes * 2));
        } else if chars[index] == '"' {
            quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
            quoted.push('"');
            index += 1;
        } else {
            quoted.push_str(&"\\".repeat(backslashes));
            quoted.push(chars[index]);
            index += 1;
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_sid_is_deterministic() {
        let first = workspace_write_sid(Path::new(r"C:\Work\Agents\Workspace"));
        let second = workspace_write_sid(Path::new(r"C:\Work\Agents\Workspace"));
        assert_eq!(first, second);
        assert!(first.starts_with("S-1-4-"));
        assert_eq!(first.split('-').count(), 5);
    }

    #[test]
    fn temp_sid_is_domain_separated() {
        let temp = temp_write_sid(Path::new(r"C:\Temp\xgrass"));
        assert!(temp.starts_with("S-1-4-"));
        assert_eq!(temp.split('-').count(), 6);
        assert!(temp.ends_with("-1"));
    }

    #[test]
    fn command_line_quotes_spaces_and_quotes() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("with space"), "\"with space\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(
            build_command_line(Path::new("bash.exe"), &["-c".into(), "echo hi".into()]),
            "bash.exe -c \"echo hi\""
        );
    }

    #[test]
    fn integrity_rid_mapping_and_noop_match() {
        let medium = Sid::well_known(WinMediumLabelSid).unwrap();
        let high = Sid::well_known(WinHighLabelSid).unwrap();
        assert_eq!(
            sid_integrity_rid(medium.raw()),
            Some(INTEGRITY_LEVEL_MEDIUM)
        );
        assert_eq!(sid_integrity_rid(high.raw()), Some(INTEGRITY_LEVEL_HIGH));
        assert_eq!(
            label_sid_type_for_rid(INTEGRITY_LEVEL_MEDIUM).unwrap(),
            Some(WinMediumLabelSid)
        );
        assert_eq!(
            label_sid_type_for_rid(INTEGRITY_LEVEL_HIGH).unwrap(),
            Some(WinHighLabelSid)
        );
        // Low hosts must never stamp Low onto the sidecar.
        assert_eq!(label_sid_type_for_rid(INTEGRITY_LEVEL_LOW).unwrap(), None);

        let process_rid = process_integrity_rid().unwrap();
        let base = std::env::temp_dir().join(format!("xgrass-il-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join("cua-driver.exe");
        std::fs::write(&path, b"not-a-real-exe").unwrap();
        match_file_integrity_to_process(&path).unwrap();
        let effective = file_integrity_rid(&path)
            .unwrap()
            .unwrap_or(INTEGRITY_LEVEL_MEDIUM);
        if matches!(process_rid, INTEGRITY_LEVEL_MEDIUM | INTEGRITY_LEVEL_HIGH) {
            assert_eq!(effective, process_rid);
        }
        // A second call at the matching level is a no-op.
        match_file_integrity_to_process(&path).unwrap();
        assert_eq!(
            file_integrity_rid(&path)
                .unwrap()
                .unwrap_or(INTEGRITY_LEVEL_MEDIUM),
            effective
        );
        if process_rid == INTEGRITY_LEVEL_HIGH {
            assert_eq!(
                file_integrity_rid(&path).unwrap(),
                Some(INTEGRITY_LEVEL_HIGH),
                "a High host must stamp the target to High"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    fn cmd_spec(workspace: &Path, args: &[&str]) -> CommandSpec {
        CommandSpec {
            program: std::env::var_os("ComSpec")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("cmd.exe")),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            cwd: workspace.to_path_buf(),
            env: Default::default(),
            inherit_env: true,
            msys: false,
        }
    }

    #[tokio::test]
    async fn workspace_write_lets_the_child_write_the_workspace_and_denies_the_sibling() {
        let base = std::env::temp_dir().join(format!("xgrass-win-acl-{}", uuid::Uuid::new_v4()));
        let workspace = base.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let outside = base.join("outside.txt");
        let sandbox = crate::Sandbox::new(crate::SandboxMode::WorkspaceWrite, &workspace).unwrap();

        let inside = sandbox
            .exec(
                cmd_spec(&workspace, &["/d", "/c", "echo hi> inside.txt"]),
                Some(Duration::from_secs(30)),
                None,
                &mut |_| {},
                &mut |_| {},
            )
            .await
            .expect("inside write runs");
        assert!(
            workspace.join("inside.txt").exists(),
            "stdout={:?} stderr={:?} code={}",
            inside.stdout,
            inside.stderr,
            inside.exit_code
        );

        let denied = sandbox
            .exec(
                cmd_spec(
                    &workspace,
                    &["/d", "/c", &format!("echo hi> {}", outside.display())],
                ),
                Some(Duration::from_secs(30)),
                None,
                &mut |_| {},
                &mut |_| {},
            )
            .await
            .expect("outside command still runs");
        assert!(
            !outside.exists(),
            "the restricted token wrote outside the workspace: stdout={:?} stderr={:?} code={}",
            denied.stdout,
            denied.stderr,
            denied.exit_code
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn workspace_grant_is_reused_across_runtimes() {
        let base = std::env::temp_dir().join(format!("xgrass-win-reuse-{}", uuid::Uuid::new_v4()));
        let workspace = base.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();

        let first = crate::Sandbox::new(crate::SandboxMode::WorkspaceWrite, &workspace).unwrap();
        drop(first);
        let second = crate::Sandbox::new(crate::SandboxMode::WorkspaceWrite, &workspace).unwrap();
        let output = second
            .exec(
                cmd_spec(&workspace, &["/d", "/c", "echo hi> again.txt"]),
                Some(Duration::from_secs(30)),
                None,
                &mut |_| {},
                &mut |_| {},
            )
            .await
            .expect("the reused grant still lets the child write");
        assert!(
            workspace.join("again.txt").exists(),
            "stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn read_only_denies_the_workspace_write() {
        let base = std::env::temp_dir().join(format!("xgrass-win-ro-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let sandbox = crate::Sandbox::new(crate::SandboxMode::ReadOnly, &base).unwrap();
        let output = sandbox
            .exec(
                cmd_spec(&base, &["/d", "/c", "echo hi> blocked.txt"]),
                Some(Duration::from_secs(30)),
                None,
                &mut |_| {},
                &mut |_| {},
            )
            .await
            .expect("the read-only command still starts");
        assert!(
            !base.join("blocked.txt").exists(),
            "read-only wrote a file: stdout={:?} stderr={:?} code={}",
            output.stdout,
            output.stderr,
            output.exit_code
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
