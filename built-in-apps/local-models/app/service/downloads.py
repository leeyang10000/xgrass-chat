"""Download, resume, verification and safe installation of models/runtimes."""

from __future__ import annotations

import hashlib
import os
import re
import shutil
import threading
import time
import uuid
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from net import (
    NetError,
    allowed_hosts_for,
    github_allowed_hosts,
    huggingface_allowed_hosts,
    modelscope_allowed_hosts,
    open_https,
)
from store import (
    AppStore,
    ResourceBusy,
    StoreError,
    atomic_write_json,
    ensure_no_link_components,
    now_iso,
    read_json,
    safe_join,
    safe_relative,
    safe_rmtree,
    sanitize_error,
    stable_hash,
    validate_id,
    validate_relative,
)

CHUNK_SIZE = 256 * 1024
IDLE_TIMEOUT = 30.0
MAX_RETRIES = 3
MAX_ZIP_FILES = 5000
MAX_ZIP_TOTAL = 8 * 1024 * 1024 * 1024
MAX_ZIP_SINGLE = 4 * 1024 * 1024 * 1024
LFS_POINTER_PREFIX = b"version https://git-lfs.github.com/spec/v1"


class Cancelled(Exception):
    pass


def model_file_present(files_dir: Path, local_path: str, size: int | None) -> bool:
    """True when the installed file exists and matches the planned size (if known)."""
    try:
        target = safe_join(files_dir, local_path, "model file")
    except StoreError:
        return False
    if not target.is_file():
        return False
    if isinstance(size, int) and size >= 0 and target.stat().st_size != size:
        return False
    return True


def classify_plan_files(store: AppStore, model_id: str, plan: dict) -> tuple[list[dict], list[dict]]:
    """Split a download plan into files already on disk vs files still needed."""
    files_dir = store.model_files_dir(model_id)
    present: list[dict] = []
    missing: list[dict] = []
    for entry in plan.get("files") or []:
        if model_file_present(files_dir, entry.get("local_path") or "", entry.get("size")):
            present.append(entry)
        else:
            missing.append(entry)
    return present, missing


class ManifestError(StoreError):
    pass


def _header(response, name: str) -> str | None:
    headers = getattr(response, "headers", None)
    if headers is None:
        return None
    try:
        value = headers.get(name)
    except Exception:
        value = None
    if value is None:
        try:
            value = headers.get(name.lower())
        except Exception:
            value = None
    return str(value) if value is not None else None


def _allowed_for_url(url: str):
    try:
        from urllib.parse import urlsplit

        host = (urlsplit(url).hostname or "").lower()
    except Exception:
        host = ""
    if host == "github.com" or host.endswith(".github.com") or host.endswith("githubusercontent.com"):
        return github_allowed_hosts()
    if host == "huggingface.co" or host.endswith(".huggingface.co") or host.endswith(".hf.co"):
        return huggingface_allowed_hosts()
    if host == "modelscope.cn" or host.endswith(".modelscope.cn") or host.endswith(".aliyuncs.com"):
        return modelscope_allowed_hosts()
    return github_allowed_hosts()


def default_open_url(url: str, headers: dict, timeout: float):
    response = open_https(url, _allowed_for_url(url), headers=headers, timeout=timeout)
    try:
        if response.status == 206 or response.status == 416:
            pass
    except Exception:
        pass
    return response


def verify_zip_archive(zip_path: Path) -> None:
    try:
        with zipfile.ZipFile(zip_path) as archive:
            bad = archive.testzip()
            if bad is not None:
                raise ManifestError("DOWNLOAD_FAILED", "release archive is corrupt")
    except zipfile.BadZipFile:
        raise ManifestError("DOWNLOAD_FAILED", "release archive is not a valid ZIP file") from None


def safe_extract_zip(zip_path: Path, destination: Path) -> list[str]:
    """Extract one archive with strict containment and size limits."""
    destination.mkdir(parents=True, exist_ok=True)
    extracted: list[str] = []
    total = 0
    seen: set[str] = set()
    try:
        with zipfile.ZipFile(zip_path) as archive:
            infos = archive.infolist()
            if len(infos) > MAX_ZIP_FILES:
                raise ManifestError("DOWNLOAD_FAILED", "release archive contains too many files")
            for info in infos:
                name = info.filename
                if name.endswith("/"):
                    if name.rstrip("/"):
                        try:
                            validate_relative(name.rstrip("/"), "archive dir")
                        except StoreError:
                            raise ManifestError("DOWNLOAD_FAILED", "release archive contains an unsafe path") from None
                    continue
                if "\x00" in name or "\\" in name:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains an unsafe path")
                try:
                    segments = validate_relative(name, "archive path")
                except StoreError:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains an unsafe path") from None
                folded = "/".join(segments).casefold()
                if folded in seen:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains duplicate paths")
                seen.add(folded)
                mode = (info.external_attr >> 16) & 0o170000
                if mode == 0o120000:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains a symbolic link")
                if info.flag_bits & 0x1:
                    raise ManifestError("DOWNLOAD_FAILED", "encrypted archives are not supported")
                if info.file_size < 0 or info.file_size > MAX_ZIP_SINGLE:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains an oversized file")
                total += info.file_size
                if total > MAX_ZIP_TOTAL:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive expands beyond the size limit")
                if info.file_size > 10 * 1024 * 1024 and info.compress_size > 0:
                    if info.file_size / max(1, info.compress_size) > 1000:
                        raise ManifestError("DOWNLOAD_FAILED", "release archive has an implausible compression ratio")
                try:
                    target = safe_join(destination, "/".join(segments), "archive path")
                except StoreError:
                    raise ManifestError("DOWNLOAD_FAILED", "release archive contains an unsafe path") from None
                target.parent.mkdir(parents=True, exist_ok=True)
                written = 0
                with archive.open(info, "r") as source, open(target, "wb") as sink:
                    while True:
                        chunk = source.read(CHUNK_SIZE)
                        if not chunk:
                            break
                        written += len(chunk)
                        if written > MAX_ZIP_SINGLE:
                            raise ManifestError("DOWNLOAD_FAILED", "release archive entry exceeds its declared size")
                        sink.write(chunk)
                extracted.append("/".join(segments))
    except ManifestError:
        raise
    except zipfile.BadZipFile:
        raise ManifestError("DOWNLOAD_FAILED", "release archive is not a valid ZIP file") from None
    except (OSError, ValueError) as exc:
        raise ManifestError("DOWNLOAD_FAILED", f"release archive could not be extracted: {type(exc).__name__}") from None
    return extracted


def _find_first(root: Path, predicate) -> Path | None:
    for dirpath, _dirs, files in os.walk(root):
        for name in files:
            if predicate(name):
                return Path(dirpath) / name
    return None


def _all_file_names(root: Path) -> list[str]:
    names: list[str] = []
    for _dirpath, _dirs, files in os.walk(root):
        names.extend(files)
    return names


class DownloadTask:
    def __init__(self, kind: str, target_id: str, name: str, files: list[dict], total_bytes: int | None):
        self.id = "dl-" + uuid.uuid4().hex[:12]
        self.kind = kind
        self.target_id = target_id
        self.name = name
        self.files = files
        self.total_bytes = total_bytes
        self.phase = "queued"
        self.bytes_written = 0
        self.current_file = ""
        self.resumable = all(bool(f.get("sha256")) for f in files) if files else False
        self.error: dict | None = None
        self.created_at = now_iso()
        self.updated_at = self.created_at
        self.cancel_event = threading.Event()
        self.install_result: dict | None = None
        self.request: dict | None = None
        self._progress_base = 0

    def snapshot(self) -> dict:
        return {
            "id": self.id,
            "download_id": self.id,
            "kind": self.kind,
            "target_id": self.target_id,
            "name": self.name,
            "phase": self.phase,
            "status": self.phase,
            "total_bytes": self.total_bytes,
            "bytes_written": self.bytes_written,
            "current_file": self.current_file,
            "resumable": bool(self.resumable),
            "error": self.error,
            "request": self.request,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        }


class DownloadManager:
    def __init__(self, store: AppStore, open_url=None, max_workers: int = 2):
        self.store = store
        self.open_url = open_url or default_open_url
        self._lock = threading.RLock()
        self._tasks: dict[str, DownloadTask] = {}
        self._order: list[str] = []
        self._executor = ThreadPoolExecutor(max_workers=max_workers, thread_name_prefix="local-models-dl")

    # Task registry --------------------------------------------------------------
    def _touch(self, task: DownloadTask) -> None:
        task.updated_at = now_iso()

    def _update(self, task: DownloadTask, **fields) -> None:
        with self._lock:
            for key, value in fields.items():
                setattr(task, key, value)
            self._touch(task)

    def snapshot(self, task_id: str | None = None):
        with self._lock:
            if task_id is not None:
                task = self._tasks.get(task_id)
                if task is None:
                    raise StoreError("NOT_FOUND", "download task not found")
                return task.snapshot()
            return [self._tasks[tid].snapshot() for tid in self._order[-50:]]

    def get_task(self, task_id: str) -> DownloadTask:
        with self._lock:
            task = self._tasks.get(task_id)
        if task is None:
            raise StoreError("NOT_FOUND", "download task not found")
        return task

    def active_for(self, kind: str, target_id: str) -> DownloadTask | None:
        with self._lock:
            for tid in reversed(self._order):
                task = self._tasks[tid]
                if task.kind == kind and task.target_id == target_id and task.phase in (
                    "queued",
                    "downloading",
                    "verifying",
                    "installing",
                ):
                    return task
        return None

    def latest_for(self, kind: str, target_id: str) -> DownloadTask | None:
        with self._lock:
            for tid in reversed(self._order):
                task = self._tasks[tid]
                if task.kind == kind and task.target_id == target_id:
                    return task
        return None

    def is_busy_target(self, kind: str, target_id: str) -> bool:
        return self.active_for(kind, target_id) is not None

    def submit_model(self, plan: dict) -> DownloadTask:
        model_id = validate_id(plan["model_id"], "model id")
        total = plan["total_bytes"] if all(f.get("size") for f in plan["files"]) else None
        task = DownloadTask("model", model_id, plan["name"], plan["files"], total)
        task._plan = plan  # type: ignore[attr-defined]
        task.request = plan.get("spec")
        with self._lock:
            self._tasks[task.id] = task
            self._order.append(task.id)
        self._executor.submit(self._run_model, task)
        return task

    def submit_runtime(self, build: dict) -> DownloadTask:
        runtime_id = validate_id(build["runtime_id"], "runtime id")
        files = [
            {
                "url": asset["url"],
                "name": asset["name"],
                "size": asset["size"],
                "sha256": asset["sha256"],
                "role": asset["role"],
            }
            for asset in build["assets"]
        ]
        total = sum(asset["size"] for asset in build["assets"]) or None
        task = DownloadTask("runtime", runtime_id, f"{build['engine']} {build['tag']} ({build['variant']})", files, total)
        task._build = build  # type: ignore[attr-defined]
        task.request = {
            "engine": build["engine"],
            "backend": build["backend"],
            "tag": build["tag"],
            "variant": build["variant"],
        }
        with self._lock:
            self._tasks[task.id] = task
            self._order.append(task.id)
        self._executor.submit(self._run_runtime, task)
        return task

    def cancel(self, task_id: str) -> dict:
        task = self.get_task(task_id)
        if task.phase in ("completed", "failed", "cancelled"):
            # Cancelling a finished task is a no-op that reports the stable
            # terminal state; callers still re-read status.
            return task.snapshot()
        task.cancel_event.set()
        if task.phase == "queued":
            self._update(task, phase="cancelled")
        return task.snapshot()

    def wait_for(self, task_id: str, phases=("completed", "failed", "cancelled"), timeout: float = 10.0) -> dict:
        deadline = time.monotonic() + timeout
        while True:
            snapshot = self.snapshot(task_id)
            if snapshot["phase"] in phases:
                return snapshot
            if time.monotonic() >= deadline:
                return snapshot
            time.sleep(0.02)

    def shutdown(self) -> None:
        with self._lock:
            for task in self._tasks.values():
                task.cancel_event.set()
        self._executor.shutdown(wait=False, cancel_futures=True)

    # Low-level file download ----------------------------------------------------
    def _download_one(
        self,
        task: DownloadTask,
        url: str,
        part_path: Path,
        meta_path: Path,
        expected_size: int | None,
        expected_sha: str | None,
        *,
        completed_base: int,
    ) -> hashlib._Hash | str:
        """Download one file to part_path; return its sha256 hex digest.

        Resume is only attempted when a strong expected SHA-256 is available
        and the stored metadata matches.
        """
        part_path.parent.mkdir(parents=True, exist_ok=True)
        existing = 0
        resumable = bool(expected_sha)
        if part_path.is_file() and resumable:
            try:
                meta = read_json(meta_path) if meta_path.is_file() else None
            except (OSError, ValueError):
                meta = None
            expected_meta = {
                "url": url,
                "sha256": expected_sha,
                "size": expected_size,
            }
            if meta == expected_meta:
                existing = part_path.stat().st_size
            else:
                try:
                    part_path.unlink()
                except OSError:
                    pass
        else:
            try:
                part_path.unlink()
            except OSError:
                pass
            try:
                meta_path.unlink()
            except OSError:
                pass
        if expected_size is not None and existing > expected_size:
            existing = 0
            try:
                part_path.unlink()
            except OSError:
                pass
        if existing == 0:
            try:
                meta_path.unlink()
            except OSError:
                pass
        if resumable:
            atomic_write_json(meta_path, {"url": url, "sha256": expected_sha, "size": expected_size})

        attempt = 0
        while True:
            if task.cancel_event.is_set():
                raise Cancelled()
            attempt += 1
            try:
                if resumable and part_path.is_file():
                    existing = part_path.stat().st_size
                    if expected_size is not None and existing > expected_size:
                        existing = 0
                        try:
                            part_path.unlink()
                        except OSError:
                            pass
                headers = {"Accept": "*/*", "Accept-Encoding": "identity"}
                if existing > 0 and resumable:
                    headers["Range"] = f"bytes={existing}-"
                response = self.open_url(url, headers, IDLE_TIMEOUT)
                try:
                    status = int(getattr(response, "status", 0) or 0)
                    content_type = (_header(response, "Content-Type") or "").lower()
                    if "text/html" in content_type:
                        raise ManifestError("DOWNLOAD_FAILED", "source returned an HTML page instead of a file")
                    if status == 416:
                        if existing and expected_size is not None and existing == expected_size and expected_sha:
                            digest = _hash_file(part_path)
                            if digest == expected_sha:
                                return digest
                        # Restart from scratch.
                        existing = 0
                        try:
                            part_path.unlink()
                        except OSError:
                            pass
                        attempt -= 1
                        if attempt < 0:
                            attempt = 0
                        continue
                    if status not in (200, 206):
                        if status in (429, 500, 502, 503, 504) and attempt < MAX_RETRIES:
                            time.sleep(0.2 * attempt)
                            continue
                        raise ManifestError("DOWNLOAD_FAILED", f"download returned HTTP {status}")
                    if status == 206:
                        if not resumable or existing <= 0:
                            raise ManifestError("DOWNLOAD_FAILED", "unexpected partial response")
                        content_range = _header(response, "Content-Range") or ""
                        match = re.match(r"^bytes\s+(\d+)-(\d+)/(\d+|\*)$", content_range.strip(), re.I)
                        if not match:
                            raise ManifestError("DOWNLOAD_FAILED", "partial response is missing Content-Range")
                        start = int(match.group(1))
                        end = int(match.group(2))
                        total_text = match.group(3)
                        if start != existing or end < start:
                            raise ManifestError("DOWNLOAD_FAILED", "partial response range does not match")
                        if total_text != "*":
                            total = int(total_text)
                            if expected_size is not None and total != expected_size:
                                raise ManifestError("CHECKSUM_MISMATCH", "remote file size changed")
                        mode = "ab"
                        hasher = hashlib.sha256()
                        with open(part_path, "rb") as existing_handle:
                            while True:
                                block = existing_handle.read(CHUNK_SIZE)
                                if not block:
                                    break
                                hasher.update(block)
                        written_offset = existing
                    else:
                        # Server ignored Range or this is a fresh download.
                        existing = 0
                        mode = "wb"
                        hasher = hashlib.sha256()
                        written_offset = 0
                        with open(part_path, "wb"):
                            pass
                    self._update(task, phase="downloading", current_file=part_path.name)
                    with open(part_path, mode) as sink:
                        while True:
                            if task.cancel_event.is_set():
                                raise Cancelled()
                            try:
                                chunk = response.read(CHUNK_SIZE)
                            except (OSError, TimeoutError) as exc:
                                raise NetError("DOWNLOAD_FAILED", f"download stream interrupted: {type(exc).__name__}") from None
                            if not chunk:
                                break
                            sink.write(chunk)
                            hasher.update(chunk)
                            written_offset += len(chunk)
                            if expected_size is not None and written_offset > expected_size:
                                raise ManifestError("CHECKSUM_MISMATCH", "download exceeded the expected file size")
                            with self._lock:
                                task.bytes_written = completed_base + written_offset
                                task.current_file = part_path.name
                                self._touch(task)
                        sink.flush()
                        os.fsync(sink.fileno())
                finally:
                    try:
                        response.close()
                    except Exception:
                        pass
                break
            except Cancelled:
                raise
            except ManifestError as exc:
                if exc.code == "CHECKSUM_MISMATCH":
                    try:
                        part_path.unlink()
                    except OSError:
                        pass
                    raise
                if attempt < MAX_RETRIES and ("interrupted" in exc.message or "returned HTTP" in exc.message):
                    time.sleep(0.2 * attempt)
                    continue
                raise
            except NetError as exc:
                if attempt < MAX_RETRIES:
                    time.sleep(0.2 * attempt)
                    continue
                raise ManifestError(exc.code, exc.message) from None
            except (OSError, TimeoutError) as exc:
                if attempt < MAX_RETRIES:
                    time.sleep(0.2 * attempt)
                    continue
                raise ManifestError("DOWNLOAD_FAILED", f"download failed: {type(exc).__name__}") from None
        self._update(task, phase="verifying")
        file_size = part_path.stat().st_size if part_path.exists() else 0
        if expected_size is not None and file_size != expected_size:
            try:
                part_path.unlink()
            except OSError:
                pass
            raise ManifestError("DOWNLOAD_FAILED", "downloaded file size does not match the release metadata")
        # Detect LFS pointer served instead of the real file.
        try:
            with open(part_path, "rb") as handle:
                head = handle.read(256)
            if head.startswith(LFS_POINTER_PREFIX) and (expected_size is None or expected_size > 1024):
                raise ManifestError("DOWNLOAD_FAILED", "source returned an LFS pointer instead of file content")
        except OSError:
            pass
        digest = _hash_file(part_path)
        if expected_sha and digest != expected_sha:
            try:
                part_path.unlink()
            except OSError:
                pass
            try:
                meta_path.unlink()
            except OSError:
                pass
            raise ManifestError("CHECKSUM_MISMATCH", "downloaded file failed SHA-256 verification")
        return digest

    # Model job ------------------------------------------------------------------
    def _run_model(self, task: DownloadTask) -> None:
        plan = task._plan  # type: ignore[attr-defined]
        model_id = task.target_id
        lock = None
        try:
            self._update(task, phase="queued")
            if task.cancel_event.is_set():
                self._update(task, phase="cancelled")
                return
            lock = self.store.model_lock(model_id)
            lock.acquire(timeout=0)
            model_dir = self.store.model_dir(model_id)
            work = self.store.model_work_dir(model_id)
            parts = work / "parts"
            files_dir = self.store.model_files_dir(model_id)
            model_dir.mkdir(parents=True, exist_ok=True)
            _present, missing = classify_plan_files(self.store, model_id, plan)
            fetch_bytes = sum(int(entry.get("size") or 0) for entry in missing)
            needed = int(fetch_bytes * 1.05) + 16 * 1024 * 1024
            free = self.store.disk_free(self.store.root)
            if missing and free and free < needed:
                raise ManifestError("DOWNLOAD_FAILED", "not enough free disk space for this model")
            self._update(
                task,
                phase="downloading",
                total_bytes=fetch_bytes if missing else (plan.get("total_bytes") or 0),
            )
            downloaded: list[dict] = []
            completed_base = 0
            for index, entry in enumerate(plan["files"]):
                if task.cancel_event.is_set():
                    raise Cancelled()
                expected_size = entry["size"] if entry.get("size") else None
                expected_sha = entry.get("sha256")
                planned = next(
                    (item for item in plan["manifest"]["files"] if item.get("path") == entry["local_path"]),
                    {},
                )
                if model_file_present(files_dir, entry["local_path"], expected_size):
                    target = safe_join(files_dir, entry["local_path"], "model file")
                    downloaded.append(
                        {
                            "index": index,
                            "part": None,
                            "reuse": True,
                            "local_path": entry["local_path"],
                            "sha256": planned.get("sha256") or expected_sha,
                            "size": target.stat().st_size,
                            "verification": planned.get("verification")
                            or ("sha256" if expected_sha else "local_only"),
                            "role": entry["role"],
                        }
                    )
                    continue
                part_path = parts / f"{index:03d}.part"
                meta_path = parts / f"{index:03d}.part.json"
                digest = self._download_one(
                    task,
                    entry["url"],
                    part_path,
                    meta_path,
                    expected_size,
                    expected_sha,
                    completed_base=completed_base,
                )
                downloaded.append(
                    {
                        "index": index,
                        "part": part_path,
                        "reuse": False,
                        "local_path": entry["local_path"],
                        "sha256": digest,
                        "size": part_path.stat().st_size,
                        "verification": "sha256" if expected_sha else "local_only",
                        "role": entry["role"],
                    }
                )
                completed_base += part_path.stat().st_size
                with self._lock:
                    task.bytes_written = completed_base
                    # Refresh updated_at.
                    self._touch(task)
            if task.cancel_event.is_set():
                raise Cancelled()
            self._update(task, phase="installing")
            files_dir.mkdir(parents=True, exist_ok=True)
            manifest_files = []
            for item in downloaded:
                if task.cancel_event.is_set():
                    raise Cancelled()
                target = safe_join(files_dir, item["local_path"], "model file")
                target.parent.mkdir(parents=True, exist_ok=True)
                if not item.get("reuse"):
                    if target.exists():
                        target.unlink()
                    os.replace(item["part"], target)
                manifest_files.append(
                    {
                        "role": item["role"],
                        "path": item["local_path"],
                        "size": item["size"],
                        "sha256": item["sha256"],
                        "verification": item["verification"],
                        "source": next(
                            (f["source"] for f in plan["manifest"]["files"] if f["path"] == item["local_path"]),
                            "",
                        ),
                        "repo": next(
                            (f["repo"] for f in plan["manifest"]["files"] if f["path"] == item["local_path"]),
                            "",
                        ),
                        "revision": next(
                            (f["revision"] for f in plan["manifest"]["files"] if f["path"] == item["local_path"]),
                            "",
                        ),
                        "remote_path": next(
                            (f["remote_path"] for f in plan["manifest"]["files"] if f["path"] == item["local_path"]),
                            "",
                        ),
                    }
                )
            manifest = dict(plan["manifest"])
            manifest["files"] = manifest_files
            manifest["total_bytes"] = sum(f["size"] for f in manifest_files)
            self.store.write_model_manifest(model_id, manifest)
            if work.exists():
                safe_rmtree(work)
            self._update(task, phase="completed", current_file="", error=None)
            task.install_result = {"model_id": model_id}
        except Cancelled:
            self._update(task, phase="cancelled", current_file="", error=None)
        except ResourceBusy as exc:
            self._update(task, phase="failed", error={"code": exc.code, "message": sanitize_error(exc.message, self.store.root)})
        except StoreError as exc:
            self._update(task, phase="failed", error={"code": exc.code, "message": sanitize_error(exc.message, self.store.root)})
        except Exception as exc:  # noqa: BLE001 - sanitized generic failure
            self._update(
                task,
                phase="failed",
                error={"code": "DOWNLOAD_FAILED", "message": sanitize_error(type(exc).__name__, self.store.root)},
            )
        finally:
            if lock is not None:
                lock.release()

    # Runtime job ----------------------------------------------------------------
    def _run_runtime(self, task: DownloadTask) -> None:
        build = task._build  # type: ignore[attr-defined]
        runtime_id = task.target_id
        lock = None
        try:
            self._update(task, phase="queued")
            if task.cancel_event.is_set():
                self._update(task, phase="cancelled")
                return
            lock = self.store.runtime_lock(runtime_id)
            lock.acquire(timeout=0)
            runtime_dir = self.store.runtime_dir_for(runtime_id)
            work = self.store.runtime_work_dir(runtime_id)
            packages = work / "packages"
            runtime_dir.mkdir(parents=True, exist_ok=True)
            needed = int(build["total_bytes"] * 2.2) + 32 * 1024 * 1024
            free = self.store.disk_free(self.store.root)
            if free and free < needed:
                raise ManifestError("DOWNLOAD_FAILED", "not enough free disk space for this runtime")
            self._update(task, phase="downloading")
            completed_base = 0
            assets = []
            for index, asset in enumerate(build["assets"]):
                if task.cancel_event.is_set():
                    raise Cancelled()
                expected_size = asset["size"] if asset.get("size") else None
                expected_sha = asset["sha256"]
                part_path = packages / f"{index:02d}.zip"
                meta_path = packages / f"{index:02d}.zip.json"
                digest = self._download_one(
                    task,
                    asset["url"],
                    part_path,
                    meta_path,
                    expected_size,
                    expected_sha,
                    completed_base=completed_base,
                )
                verify_zip_archive(part_path)
                assets.append(
                    {
                        "name": asset["name"],
                        "role": asset.get("role", "main" if index == 0 else "dependency"),
                        "sha256": digest,
                        "size": part_path.stat().st_size,
                        "part": part_path,
                    }
                )
                completed_base += part_path.stat().st_size
                with self._lock:
                    task.bytes_written = completed_base
                    self._touch(task)
            if task.cancel_event.is_set():
                raise Cancelled()
            self._update(task, phase="installing")
            extract_root = work / "extract"
            if extract_root.exists():
                safe_rmtree(extract_root)
            main_root = None
            dep_roots: list[Path] = []
            for index, asset in enumerate(assets):
                if task.cancel_event.is_set():
                    raise Cancelled()
                target_dir = extract_root / f"{index:02d}"
                safe_extract_zip(asset["part"], target_dir)
                if asset["role"] == "main" or index == 0:
                    main_root = target_dir
                else:
                    dep_roots.append(target_dir)
            assert main_root is not None
            # Verify expected main program and companion dependency files.
            main_exe = _find_first(
                main_root,
                lambda name: name.lower() == build["required_files"][0].lower()
                if build.get("required_files")
                else True,
            )
            if main_exe is None:
                required = build.get("required_files") or ["service executable"]
                raise ManifestError("DOWNLOAD_FAILED", f"release archive is missing {required[0]}")
            for pattern in build.get("expected_dependency_patterns") or []:
                found = any(re.match(pattern, name, re.I) for root_dir in dep_roots for name in _all_file_names(root_dir))
                if not found:
                    raise ManifestError("DOWNLOAD_FAILED", f"release dependency archive is missing {pattern}")
            # Assemble bin/ preserving relative layout.
            new_bin = work / "bin-new"
            if new_bin.exists():
                safe_rmtree(new_bin)
            new_bin.mkdir(parents=True, exist_ok=True)

            def copy_tree(source_root: Path) -> None:
                for dirpath, _dirs, files in os.walk(source_root):
                    for name in files:
                        src = Path(dirpath) / name
                        rel = src.relative_to(source_root).as_posix()
                        rel = safe_relative(rel, "runtime file")
                        ensure_no_link_components(new_bin, validate_relative(rel))
                        dest = safe_join(new_bin, rel, "runtime file")
                        if dest.exists():
                            if _hash_file(dest) == _hash_file(src):
                                continue
                            raise ManifestError("DOWNLOAD_FAILED", "runtime archives contain conflicting files")
                        dest.parent.mkdir(parents=True, exist_ok=True)
                        shutil.copyfile(src, dest)

            copy_tree(main_root)
            for dep in dep_roots:
                copy_tree(dep)
            entry_rel = main_exe.relative_to(main_root).as_posix()
            entry_rel = safe_relative(entry_rel, "runtime entry")
            if not safe_join(new_bin, entry_rel).is_file():
                raise ManifestError("DOWNLOAD_FAILED", "runtime entry is missing after assembly")
            dependencies = []
            for dirpath, _dirs, files in os.walk(new_bin):
                for name in files:
                    rel = (Path(dirpath) / name).relative_to(new_bin).as_posix()
                    if name.lower().endswith((".dll", ".so", ".dylib")):
                        dependencies.append(rel)
            bin_dir = self.store.runtime_bin_dir(runtime_id)
            if bin_dir.exists():
                safe_rmtree(bin_dir)
            os.replace(new_bin, bin_dir)
            manifest = {
                "schema_version": 1,
                "kind": "runtime",
                "id": runtime_id,
                "engine": build["engine"],
                "backend": build["backend"],
                "tag": build["tag"],
                "variant": build["variant"],
                "identity_hash": build.get("identity_hash")
                or stable_hash(build.get("identity") or build),
                "entry": entry_rel,
                "dependencies": sorted(dependencies),
                "assets": [
                    {
                        "name": asset["name"],
                        "role": asset["role"],
                        "sha256": asset["sha256"],
                        "size": asset["size"],
                    }
                    for asset in assets
                ],
                "total_bytes": sum(asset["size"] for asset in assets),
                "installed_bytes": self.store.path_size(bin_dir),
                "created_at": now_iso(),
            }
            self.store.write_runtime_manifest(runtime_id, manifest)
            if work.exists():
                safe_rmtree(work)
            self._update(task, phase="completed", current_file="", error=None)
            task.install_result = {"runtime_id": runtime_id}
        except Cancelled:
            self._update(task, phase="cancelled", current_file="", error=None)
        except StoreError as exc:
            self._update(task, phase="failed", error={"code": exc.code, "message": sanitize_error(exc.message, self.store.root)})
        except Exception as exc:  # noqa: BLE001
            self._update(
                task,
                phase="failed",
                error={"code": "DOWNLOAD_FAILED", "message": sanitize_error(type(exc).__name__, self.store.root)},
            )
        finally:
            if lock is not None:
                lock.release()


def _hash_file(path: Path) -> str:
    hasher = hashlib.sha256()
    with open(path, "rb") as handle:
        while True:
            block = handle.read(CHUNK_SIZE)
            if not block:
                break
            hasher.update(block)
    return hasher.hexdigest()
