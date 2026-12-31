"""Engine process trees: minimal environment, Job Object containment, bounded logs."""

from __future__ import annotations

import os
import signal
import subprocess
import threading
from pathlib import Path

_ENV_ALLOWLIST = (
    "SystemRoot",
    "SystemDrive",
    "WINDIR",
    "windir",
    "PATH",
    "Path",
    "TEMP",
    "TMP",
    "TMPDIR",
    "PATHEXT",
    "COMSPEC",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "APPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "CUDA_PATH",
    "CUDA_PATH_V12_4",
    "CUDA_VISIBLE_DEVICES",
    "HIP_PATH",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
)

MAX_LOG_BYTES = 512 * 1024
KEEP_LOG_BYTES = 128 * 1024
TAIL_BYTES = 16 * 1024


def minimal_env(extra: dict | None = None) -> dict:
    env = {}
    for key in _ENV_ALLOWLIST:
        value = os.environ.get(key)
        if value is not None:
            env[key] = value
    if "PATH" not in env and "Path" not in env:
        env["PATH"] = os.defpath
    if extra:
        for key, value in extra.items():
            if key.startswith("XGRASS_") or any(
                token in key.upper() for token in ("TOKEN", "SECRET", "PASSWORD", "KEY", "PROXY")
            ):
                continue
            env[key] = value
    return env


def trim_log(path: Path) -> None:
    try:
        if path.exists() and path.stat().st_size > MAX_LOG_BYTES:
            with open(path, "rb") as handle:
                handle.seek(-KEEP_LOG_BYTES, os.SEEK_END)
                tail = handle.read(KEEP_LOG_BYTES)
            with open(path, "wb") as handle:
                handle.write(tail)
    except OSError:
        pass


def read_tail(path: Path, max_bytes: int = TAIL_BYTES) -> str:
    try:
        if not path.is_file():
            return ""
        with open(path, "rb") as handle:
            size = handle.seek(0, os.SEEK_END)
            handle.seek(max(0, size - max_bytes))
            data = handle.read(max_bytes)
        text = data.decode("utf-8", errors="replace")
    except OSError:
        return ""
    return text[-max_bytes:]


def sanitize_log(text: str, data_root: Path | None = None) -> str:
    if not text:
        return ""
    if data_root is not None:
        for variant in {str(data_root), str(data_root.resolve())}:
            if variant:
                text = text.replace(variant, "<data>")
                text = text.replace(variant.replace("\\", "/"), "<data>")
    lines = []
    for line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n"):
        upper = line.upper()
        if any(token in upper for token in ("XGRASS_APP_TOKEN", "BEARER ", "API_KEY", "SECRET")):
            lines.append("[redacted]")
        else:
            lines.append(line)
    return "\n".join(lines[-200:])[-TAIL_BYTES:]


if os.name == "nt":
    import ctypes
    from ctypes import wintypes

    _kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

    class _IoCounters(ctypes.Structure):
        _fields_ = [
            ("ReadOperationCount", ctypes.c_uint64),
            ("WriteOperationCount", ctypes.c_uint64),
            ("OtherOperationCount", ctypes.c_uint64),
            ("ReadTransferCount", ctypes.c_uint64),
            ("WriteTransferCount", ctypes.c_uint64),
            ("OtherTransferCount", ctypes.c_uint64),
        ]

    class _BasicLimitInformation(ctypes.Structure):
        _fields_ = [
            ("PerProcessUserTimeLimit", ctypes.c_int64),
            ("PerJobUserTimeLimit", ctypes.c_int64),
            ("LimitFlags", ctypes.c_uint32),
            ("MinimumWorkingSetSize", ctypes.c_size_t),
            ("MaximumWorkingSetSize", ctypes.c_size_t),
            ("ActiveProcessLimit", ctypes.c_uint32),
            ("Affinity", ctypes.c_size_t),
            ("PriorityClass", ctypes.c_uint32),
            ("SchedulingClass", ctypes.c_uint32),
        ]

    class _ExtendedLimitInformation(ctypes.Structure):
        _fields_ = [
            ("BasicLimitInformation", _BasicLimitInformation),
            ("IoInfo", _IoCounters),
            ("ProcessMemoryLimit", ctypes.c_size_t),
            ("JobMemoryLimit", ctypes.c_size_t),
            ("PeakProcessMemoryUsed", ctypes.c_size_t),
            ("PeakJobMemoryUsed", ctypes.c_size_t),
        ]

    _kernel32.CreateJobObjectW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p]
    _kernel32.CreateJobObjectW.restype = ctypes.c_void_p
    _kernel32.SetInformationJobObject.argtypes = [
        ctypes.c_void_p,
        ctypes.c_int,
        ctypes.c_void_p,
        ctypes.c_uint32,
    ]
    _kernel32.SetInformationJobObject.restype = wintypes.BOOL
    _kernel32.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    _kernel32.AssignProcessToJobObject.restype = wintypes.BOOL
    _kernel32.TerminateJobObject.argtypes = [ctypes.c_void_p, ctypes.c_uint]
    _kernel32.TerminateJobObject.restype = wintypes.BOOL
    _kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    _kernel32.CloseHandle.restype = wintypes.BOOL
    _kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    _kernel32.OpenProcess.restype = ctypes.c_void_p

JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000
CREATE_NO_WINDOW = 0x08000000


class ProcessTree:
    """One engine process with a kill-on-close Windows Job Object."""

    def __init__(self, command: list[str], cwd: Path, env: dict | None = None, log_path: Path | None = None):
        if not isinstance(command, list) or not command or not all(isinstance(part, str) for part in command):
            raise ValueError("command must be a non-empty argument array")
        self.command = list(command)
        self.cwd = Path(cwd)
        self.env = minimal_env(env)
        self.log_path = Path(log_path) if log_path else None
        self.proc: subprocess.Popen | None = None
        self._job = None
        self._lock = threading.Lock()

    def start(self) -> "ProcessTree":
        if self.proc is not None:
            raise RuntimeError("process already started")
        self.cwd.mkdir(parents=True, exist_ok=True)
        log_handle = None
        if self.log_path:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            trim_log(self.log_path)
            log_handle = open(self.log_path, "ab")
        try:
            if os.name == "nt":
                self.proc = subprocess.Popen(
                    self.command,
                    cwd=str(self.cwd),
                    env=self.env,
                    stdin=subprocess.DEVNULL,
                    stdout=log_handle if log_handle else subprocess.DEVNULL,
                    stderr=subprocess.STDOUT if log_handle else subprocess.DEVNULL,
                    shell=False,
                    creationflags=CREATE_NO_WINDOW,
                )
                job = _kernel32.CreateJobObjectW(None, None)
                if not job:
                    raise OSError("CreateJobObjectW failed")
                info = _ExtendedLimitInformation()
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                if not _kernel32.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)):
                    _kernel32.CloseHandle(job)
                    raise OSError("SetInformationJobObject failed")
                handle = int(self.proc._handle)  # type: ignore[attr-defined]
                if not _kernel32.AssignProcessToJobObject(job, ctypes.c_void_p(handle)):
                    _kernel32.CloseHandle(job)
                    self._kill_fallback()
                    raise OSError("AssignProcessToJobObject failed")
                self._job = job
            else:
                self.proc = subprocess.Popen(
                    self.command,
                    cwd=str(self.cwd),
                    env=self.env,
                    stdin=subprocess.DEVNULL,
                    stdout=log_handle if log_handle else subprocess.DEVNULL,
                    stderr=subprocess.STDOUT if log_handle else subprocess.DEVNULL,
                    shell=False,
                    start_new_session=True,
                )
            return self
        except OSError:
            self._close_job()
            self.proc = None
            raise
        finally:
            if log_handle is not None:
                try:
                    log_handle.close()
                except OSError:
                    pass

    def _kill_fallback(self) -> None:
        proc = self.proc
        if proc is None:
            return
        try:
            proc.kill()
        except OSError:
            pass
        try:
            proc.wait(timeout=2)
        except Exception:
            pass

    def poll(self):
        if self.proc is None:
            return -1
        return self.proc.poll()

    def is_alive(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    @property
    def pid(self) -> int | None:
        return self.proc.pid if self.proc else None

    def terminate(self, timeout: float = 3.0) -> None:
        proc = self.proc
        if proc is None:
            self._close_job()
            return
        if os.name == "nt":
            with self._lock:
                job = self._job
            if job:
                _kernel32.TerminateJobObject(job, 1)
            elif proc.poll() is None:
                try:
                    proc.kill()
                except OSError:
                    pass
        else:
            if proc.poll() is None:
                try:
                    os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
                except OSError:
                    pass
                try:
                    proc.wait(timeout=min(1.0, timeout))
                except Exception:
                    try:
                        os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
                    except OSError:
                        pass
        try:
            proc.wait(timeout=timeout)
        except Exception:
            try:
                proc.kill()
            except OSError:
                pass
            try:
                proc.wait(timeout=1)
            except Exception:
                pass
        self._close_job()

    def _close_job(self) -> None:
        if os.name == "nt":
            with self._lock:
                job = self._job
                self._job = None
            if job:
                _kernel32.CloseHandle(job)

    def wait(self, timeout: float | None = None):
        if self.proc is None:
            return -1
        return self.proc.wait(timeout=timeout)
