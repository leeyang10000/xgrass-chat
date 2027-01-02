"""Managed resource storage for the Local Models app (stdlib only).

Everything lives under the app data root provided by the host:
  models/<model-id>/{manifest.json,files/,.work/,.lock}
  runtime/<runtime-id>/{manifest.json,bin/,instances/,.work/,.lock}

No path outside the data root is ever created, scanned or deleted. All names
are validated before they touch the filesystem.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import stat
import sys
import tempfile
import time
import uuid
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

ID_RE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,63}$")
BUILTIN_ONNX_RUNTIME_ID = "host-onnxruntime"
BUILTIN_MILI_TTS_RUNTIME_ID = "host-mili-tts"
BUILTIN_ZHIMA_TTS_RUNTIME_ID = "host-zhima-tts"
BUILTIN_LVDOU_TTS_RUNTIME_ID = "host-lvdou-tts"
BUILTIN_RUNTIME_IDS = (
    BUILTIN_ONNX_RUNTIME_ID,
    BUILTIN_MILI_TTS_RUNTIME_ID,
    BUILTIN_ZHIMA_TTS_RUNTIME_ID,
    BUILTIN_LVDOU_TTS_RUNTIME_ID,
)


def host_onnx_backend() -> str:
    return "coreml" if sys.platform == "darwin" else "cpu"


def _builtin_runtime_manifest(runtime_id: str, engine: str, identity: str, backend: str = "cpu") -> dict:
    return {
        "schema_version": 1,
        "kind": "runtime",
        "id": runtime_id,
        "engine": engine,
        "backend": backend,
        "tag": "host",
        "variant": "builtin",
        "entry": None,
        "builtin": True,
        "identity_hash": identity,
        "dependencies": [],
        "assets": [],
        "total_bytes": 0,
        "installed_bytes": 0,
        "created_at": "1970-01-01T00:00:00Z",
        "updated_at": "1970-01-01T00:00:00Z",
    }


def builtin_onnx_runtime_manifest() -> dict:
    return _builtin_runtime_manifest(
        BUILTIN_ONNX_RUNTIME_ID, "onnxruntime", "builtin-onnxruntime", host_onnx_backend()
    )


def builtin_mili_tts_runtime_manifest() -> dict:
    return _builtin_runtime_manifest(BUILTIN_MILI_TTS_RUNTIME_ID, "mili-tts", "builtin-mili-tts")


def builtin_zhima_tts_runtime_manifest() -> dict:
    return _builtin_runtime_manifest(BUILTIN_ZHIMA_TTS_RUNTIME_ID, "zhima-tts", "builtin-zhima-tts")


def builtin_lvdou_tts_runtime_manifest() -> dict:
    return _builtin_runtime_manifest(BUILTIN_LVDOU_TTS_RUNTIME_ID, "lvdou-tts", "builtin-lvdou-tts")


def builtin_runtime_manifest(runtime_id: str) -> dict | None:
    if runtime_id == BUILTIN_ONNX_RUNTIME_ID:
        return builtin_onnx_runtime_manifest()
    if runtime_id == BUILTIN_MILI_TTS_RUNTIME_ID:
        return builtin_mili_tts_runtime_manifest()
    if runtime_id == BUILTIN_ZHIMA_TTS_RUNTIME_ID:
        return builtin_zhima_tts_runtime_manifest()
    if runtime_id == BUILTIN_LVDOU_TTS_RUNTIME_ID:
        return builtin_lvdou_tts_runtime_manifest()
    return None
SAFE_SEGMENT_RE = re.compile(r"^[^<>:\"/\\|?*\x00-\x1f]+$")
RESERVED_NAMES = {
    "con", "prn", "aux", "nul",
    *[f"com{i}" for i in range(1, 10)],
    *[f"lpt{i}" for i in range(1, 10)],
}
WINDOWS_REPARSE_POINT = 0x400


class StoreError(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message


def now_iso() -> str:
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def canonical_json(value) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def stable_hash(value) -> str:
    return sha256_hex(canonical_json(value).encode("utf-8"))


def slugify(name: str, max_len: int = 24, fallback: str = "model") -> str:
    text = re.sub(r"[^a-z0-9]+", "-", str(name or "").lower()).strip("-")
    text = text[:max_len].strip("-")
    return text or fallback


def stable_id(prefix: str, label: str, identity) -> str:
    digest = stable_hash(identity)[:10]
    slug = slugify(label)
    base = f"{prefix}-{slug}" if prefix else slug
    return f"{base[:48].rstrip('-')}-{digest}"[:64]


def validate_id(value: str, label: str = "id") -> str:
    if not isinstance(value, str) or not ID_RE.match(value):
        raise StoreError("INVALID_ARGUMENTS", f"{label} is not a valid managed identifier")
    return value


def _validate_segment(segment: str) -> str:
    if not segment or segment in (".", ".."):
        raise StoreError("INVALID_ARGUMENTS", "path contains an empty or relative segment")
    if not SAFE_SEGMENT_RE.match(segment):
        raise StoreError("INVALID_ARGUMENTS", "path contains an illegal character")
    if segment.endswith((" ", ".")):
        raise StoreError("INVALID_ARGUMENTS", "path segment ends with space or dot")
    if segment.split(".")[0].lower() in RESERVED_NAMES:
        raise StoreError("INVALID_ARGUMENTS", "path contains a reserved device name")
    if ":" in segment:
        raise StoreError("INVALID_ARGUMENTS", "path contains a drive or alternate data stream")
    if len(segment) > 128:
        raise StoreError("INVALID_ARGUMENTS", "path segment is too long")
    return segment


def validate_relative(path: str, label: str = "path") -> tuple[str, ...]:
    """Validate one archive/content relative path and return its segments."""
    if not isinstance(path, str) or not path:
        raise StoreError("INVALID_ARGUMENTS", f"{label} must be a non-empty relative path")
    if "\x00" in path or "\\" in path:
        raise StoreError("INVALID_ARGUMENTS", f"{label} contains an illegal character")
    if path.startswith("/") or re.match(r"^[A-Za-z]:", path):
        raise StoreError("INVALID_ARGUMENTS", f"{label} must be relative")
    if len(path) > 240:
        raise StoreError("INVALID_ARGUMENTS", f"{label} is too long")
    raw = path
    segments = tuple(_validate_segment(seg) for seg in raw.split("/"))
    return segments


def safe_relative(path: str, label: str = "path") -> str:
    return "/".join(validate_relative(path, label))


def ensure_no_link_components(root: Path, relative_segments: tuple[str, ...]) -> None:
    """Reject symlinks, junctions and other reparse points below `root`."""
    cursor = root
    for segment in relative_segments:
        cursor = cursor / segment
        try:
            info = os.lstat(cursor)
        except FileNotFoundError:
            continue
        except OSError as exc:
            raise StoreError("PATH_ESCAPE", f"cannot inspect managed path: {exc}") from None
        if stat.S_ISLNK(info.st_mode):
            raise StoreError("PATH_ESCAPE", "managed path contains a symbolic link")
        attrs = getattr(info, "st_file_attributes", 0)
        if attrs & WINDOWS_REPARSE_POINT:
            raise StoreError("PATH_ESCAPE", "managed path contains a reparse point")
    if cursor.exists() and cursor.resolve() != cursor:
        # Resolve check catches unusual drive tricks even when lstat is clean.
        if not str(cursor.resolve()).startswith(str(root.resolve())):
            raise StoreError("PATH_ESCAPE", "managed path escapes the data root")


def safe_join(root: Path, relative: str, label: str = "path") -> Path:
    segments = validate_relative(relative, label)
    ensure_no_link_components(root, segments)
    target = root.joinpath(*segments)
    root_resolved = root.resolve()
    # Resolve the deepest existing ancestor without following an existing link.
    probe = target
    while not probe.exists() and probe != root and probe.parent != probe:
        probe = probe.parent
    try:
        resolved_parent = probe.resolve()
    except OSError as exc:
        raise StoreError("PATH_ESCAPE", f"cannot resolve path: {exc}") from None
    if probe == root:
        resolved_parent = root_resolved
    if resolved_parent != root_resolved and root_resolved not in resolved_parent.parents:
        raise StoreError("PATH_ESCAPE", "path escapes the managed directory")
    return target


def atomic_write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    data = json.dumps(value, ensure_ascii=False, indent=2).encode("utf-8")
    fd, temp_name = tempfile.mkstemp(prefix=".tmp-", dir=str(path.parent))
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temp_name, path)
    except Exception:
        try:
            os.unlink(temp_name)
        except OSError:
            pass
        raise


def read_json(path: Path):
    with open(path, "rb") as handle:
        return json.loads(handle.read().decode("utf-8"))


class ResourceBusy(StoreError):
    def __init__(self, message: str = "resource is busy"):
        super().__init__("RESOURCE_BUSY", message)


class FileLock:
    """Cross-process advisory lock backed by one byte of a `.lock` file."""

    def __init__(self, path: Path):
        self.path = path
        self._handle = None
        self._locked = False

    def acquire(self, timeout: float = 0.0) -> "FileLock":
        self.path.parent.mkdir(parents=True, exist_ok=True)
        handle = open(self.path, "a+b")
        try:
            handle.seek(0, os.SEEK_END)
            if handle.tell() == 0:
                handle.write(b"\0")
                handle.flush()
            deadline = time.monotonic() + max(0.0, timeout)
            while True:
                handle.seek(0)
                try:
                    if os.name == "nt":
                        import msvcrt

                        msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                    else:
                        import fcntl

                        fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                    self._handle = handle
                    self._locked = True
                    return self
                except OSError:
                    if time.monotonic() >= deadline:
                        raise ResourceBusy("another operation is using this resource") from None
                    time.sleep(0.05)
        except Exception:
            try:
                handle.close()
            except OSError:
                pass
            raise

    def release(self) -> None:
        handle = self._handle
        if handle is None:
            return
        self._handle = None
        try:
            if self._locked:
                handle.seek(0)
                if os.name == "nt":
                    import msvcrt

                    try:
                        msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
                    except OSError:
                        pass
                else:
                    import fcntl

                    try:
                        fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
                    except OSError:
                        pass
                self._locked = False
        finally:
            try:
                handle.close()
            except OSError:
                pass

    def __enter__(self) -> "FileLock":
        return self

    def __exit__(self, *_exc) -> None:
        self.release()

    def __del__(self) -> None:
        try:
            self.release()
        except Exception:
            pass


def safe_rmtree(path: Path) -> None:
    """Remove a managed directory without following links or reparse points."""
    if not path.exists() and not path.is_symlink():
        return
    info = os.lstat(path)
    if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & WINDOWS_REPARSE_POINT:
        raise StoreError("PATH_ESCAPE", "refusing to remove a link or reparse point")
    if not stat.S_ISDIR(info.st_mode):
        os.unlink(path)
        return
    with os.scandir(path) as entries:
        children = [Path(entry.path) for entry in entries]
    for child in children:
        child_info = os.lstat(child)
        if stat.S_ISLNK(child_info.st_mode) or getattr(child_info, "st_file_attributes", 0) & WINDOWS_REPARSE_POINT:
            raise StoreError("PATH_ESCAPE", "refusing to remove a directory containing links")
        if stat.S_ISDIR(child_info.st_mode):
            safe_rmtree(child)
        else:
            # Clear read-only bit if present before unlinking.
            try:
                os.chmod(child, stat.S_IWRITE | stat.S_IREAD)
            except OSError:
                pass
            os.unlink(child)
    os.rmdir(path)


class AppStore:
    def __init__(self, data_root: Path | str):
        self.root = Path(data_root).resolve()
        self.root.mkdir(parents=True, exist_ok=True)
        self.models_dir = self.root / "models"
        self.runtime_dir = self.root / "runtime"
        self.models_dir.mkdir(parents=True, exist_ok=True)
        self.runtime_dir.mkdir(parents=True, exist_ok=True)

    # Directory and lock helpers -------------------------------------------------
    def model_dir(self, model_id: str) -> Path:
        validate_id(model_id, "model id")
        return self.models_dir / model_id

    def runtime_dir_for(self, runtime_id: str) -> Path:
        validate_id(runtime_id, "runtime id")
        return self.runtime_dir / runtime_id

    def model_lock(self, model_id: str) -> FileLock:
        return FileLock(self.model_dir(model_id) / ".lock")

    def runtime_lock(self, runtime_id: str) -> FileLock:
        return FileLock(self.runtime_dir_for(runtime_id) / ".lock")

    def model_files_dir(self, model_id: str) -> Path:
        return self.model_dir(model_id) / "files"

    def model_work_dir(self, model_id: str) -> Path:
        return self.model_dir(model_id) / ".work"

    def runtime_bin_dir(self, runtime_id: str) -> Path:
        return self.runtime_dir_for(runtime_id) / "bin"

    def runtime_work_dir(self, runtime_id: str) -> Path:
        return self.runtime_dir_for(runtime_id) / ".work"

    def runtime_instances_dir(self, runtime_id: str) -> Path:
        return self.runtime_dir_for(runtime_id) / "instances"

    # Model manifests ------------------------------------------------------------
    def write_model_manifest(self, model_id: str, manifest: dict) -> None:
        manifest = dict(manifest)
        manifest.setdefault("schema_version", 1)
        manifest["kind"] = "model"
        manifest["id"] = validate_id(model_id, "model id")
        manifest["updated_at"] = now_iso()
        atomic_write_json(self.model_dir(model_id) / "manifest.json", manifest)

    def read_model_manifest(self, model_id: str) -> dict:
        path = self.model_dir(model_id) / "manifest.json"
        if not path.is_file():
            raise StoreError("NOT_FOUND", "model manifest not found")
        try:
            data = read_json(path)
        except (OSError, ValueError):
            raise StoreError("NOT_FOUND", "model manifest is unreadable") from None
        if not isinstance(data, dict) or data.get("kind") != "model":
            raise StoreError("NOT_FOUND", "model manifest is invalid")
        return data

    # Runtime manifests ----------------------------------------------------------
    def write_runtime_manifest(self, runtime_id: str, manifest: dict) -> None:
        manifest = dict(manifest)
        manifest.setdefault("schema_version", 1)
        manifest["kind"] = "runtime"
        manifest["id"] = validate_id(runtime_id, "runtime id")
        manifest["updated_at"] = now_iso()
        atomic_write_json(self.runtime_dir_for(runtime_id) / "manifest.json", manifest)

    def read_runtime_manifest(self, runtime_id: str) -> dict:
        builtin = builtin_runtime_manifest(runtime_id)
        if builtin is not None:
            return builtin
        path = self.runtime_dir_for(runtime_id) / "manifest.json"
        if not path.is_file():
            raise StoreError("NOT_FOUND", "runtime manifest not found")
        try:
            data = read_json(path)
        except (OSError, ValueError):
            raise StoreError("NOT_FOUND", "runtime manifest is unreadable") from None
        if not isinstance(data, dict) or data.get("kind") != "runtime":
            raise StoreError("NOT_FOUND", "runtime manifest is invalid")
        return data

    # Scanning -------------------------------------------------------------------
    def _validate_model_manifest_files(self, model_id: str, manifest: dict) -> tuple[bool, str]:
        files = manifest.get("files")
        if not isinstance(files, list) or not files:
            return False, "manifest lists no files"
        base = self.model_files_dir(model_id)
        for entry in files:
            if not isinstance(entry, dict):
                return False, "manifest file entry is invalid"
            rel = entry.get("path")
            try:
                target = safe_join(base, rel, "file path")
            except StoreError:
                return False, "manifest file path is unsafe"
            if not target.is_file():
                return False, "a listed model file is missing"
            expected = entry.get("size")
            if isinstance(expected, int) and expected >= 0 and target.stat().st_size != expected:
                return False, "a listed model file has an unexpected size"
        return True, ""

    def _validate_runtime_manifest_files(self, runtime_id: str, manifest: dict) -> tuple[bool, str]:
        entry = manifest.get("entry")
        try:
            exe = safe_join(self.runtime_bin_dir(runtime_id), entry, "runtime entry")
        except StoreError:
            return False, "runtime entry is unsafe"
        if not exe.is_file():
            return False, "runtime entry is missing"
        return True, ""

    def scan_models(self) -> list[dict]:
        results = []
        if not self.models_dir.is_dir():
            return results
        for child in sorted(self.models_dir.iterdir(), key=lambda p: p.name):
            if not child.is_dir() or not ID_RE.match(child.name):
                continue
            manifest_path = child / "manifest.json"
            status = "ready"
            problem = ""
            manifest = None
            if manifest_path.is_file():
                try:
                    manifest = read_json(manifest_path)
                    if not isinstance(manifest, dict) or manifest.get("kind") != "model":
                        raise ValueError("wrong kind")
                    if manifest.get("id") != child.name:
                        raise ValueError("id mismatch")
                    validated, problem = self._validate_model_manifest_files(child.name, manifest)
                    if not validated:
                        status = "broken"
                except (OSError, ValueError):
                    manifest = None
                    status = "broken"
                    problem = "manifest is unreadable or invalid"
            else:
                status = "partial"
                problem = "model is not installed yet"
            if status == "ready" and (child / ".work").exists():
                # Leftover staging metadata does not invalidate a committed manifest.
                pass
            results.append(
                {
                    "dir": child.name,
                    "status": status,
                    "problem": problem,
                    "manifest": manifest,
                }
            )
        return results

    def scan_runtimes(self) -> list[dict]:
        results = [
            {
                "dir": runtime_id,
                "status": "ready",
                "problem": "",
                "manifest": builtin_runtime_manifest(runtime_id),
            }
            for runtime_id in BUILTIN_RUNTIME_IDS
        ]
        if not self.runtime_dir.is_dir():
            return results
        for child in sorted(self.runtime_dir.iterdir(), key=lambda p: p.name):
            if not child.is_dir() or not ID_RE.match(child.name):
                continue
            if child.name in BUILTIN_RUNTIME_IDS:
                continue
            manifest_path = child / "manifest.json"
            status = "ready"
            problem = ""
            manifest = None
            if manifest_path.is_file():
                try:
                    manifest = read_json(manifest_path)
                    if not isinstance(manifest, dict) or manifest.get("kind") != "runtime":
                        raise ValueError("wrong kind")
                    if manifest.get("id") != child.name:
                        raise ValueError("id mismatch")
                    validated, problem = self._validate_runtime_manifest_files(child.name, manifest)
                    if not validated:
                        status = "broken"
                except (OSError, ValueError):
                    manifest = None
                    status = "broken"
                    problem = "manifest is unreadable or invalid"
            else:
                status = "partial"
                problem = "runtime is not installed yet"
            results.append(
                {
                    "dir": child.name,
                    "status": status,
                    "problem": problem,
                    "manifest": manifest,
                }
            )
        return results

    def path_size(self, path: Path) -> int:
        total = 0
        if not path.exists():
            return total
        for dirpath, _dirnames, filenames in os.walk(path):
            for name in filenames:
                try:
                    total += os.path.getsize(os.path.join(dirpath, name))
                except OSError:
                    pass
        return total

    def disk_free(self, path: Path) -> int:
        try:
            return shutil.disk_usage(path).free
        except OSError:
            return 0

    def prefs_path(self) -> Path:
        return self.root / "prefs.json"

    def read_prefs(self) -> dict:
        path = self.prefs_path()
        if not path.is_file():
            return {}
        try:
            data = read_json(path)
        except (OSError, ValueError, UnicodeDecodeError):
            return {}
        return data if isinstance(data, dict) else {}

    def write_prefs(self, prefs: dict) -> None:
        atomic_write_json(self.prefs_path(), prefs if isinstance(prefs, dict) else {})


def sanitize_error(message: str, root: Path | None = None) -> str:
    text = str(message or "operation failed")
    if root is not None:
        try:
            text = text.replace(str(root.resolve()), "<data>").replace(str(root), "<data>")
        except OSError:
            pass
    text = re.sub(r"[A-Za-z]:[\\/][^\s\"']+", "<path>", text)
    text = re.sub(r"/(?:home|Users|root|tmp)/[^\s\"']+", "<path>", text)
    text = text.replace("\r", " ").replace("\n", " ")
    return text[:400]


if __name__ == "__main__":  # pragma: no cover - manual helper
    store = AppStore(Path(sys.argv[1] if len(sys.argv) > 1 else os.environ["XGRASS_APP_DATA"]))
    print(canonical_json({"models": len(store.scan_models()), "runtimes": len(store.scan_runtimes())}))
