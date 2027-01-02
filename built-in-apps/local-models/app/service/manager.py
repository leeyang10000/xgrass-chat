"""Single business state machine shared by the UI API and HTTP MCP."""

from __future__ import annotations

import os
import re
import subprocess
import sys
import threading
import time
import uuid
from pathlib import Path
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor

from downloads import DownloadManager, classify_plan_files
from engines import EngineSupervisor, check_port_available, validate_port
from catalog import catalog_download_spec, load_catalog
from models import (
    HOST_TTS_ENGINES,
    LVDOU_TTS_ENGINE,
    LVDOU_TTS_FAMILY,
    MODEL_MODES,
    SourceHttp,
    ZHIMA_TTS_ENGINE,
    ZHIMA_TTS_FAMILY,
    list_model_files,
    plan_model_download,
    validate_model_spec,
)
from net import HostApiError
from releases import ENGINES, ReleaseFetcher, list_releases, resolve_build
from store import (
    AppStore,
    FileLock,
    ResourceBusy,
    StoreError,
    canonical_json,
    now_iso,
    safe_join,
    sanitize_error,
    stable_hash,
    validate_id,
)

REQUEST_ID_RE = re.compile(r"^[A-Za-z0-9._:-]{1,128}$")
ACTION_NAMES = (
    "state",
    "runtime_releases",
    "runtime_list",
    "model_files",
    "model_catalog",
    "model_list",
    "model_reveal",
    "operation_status",
    "download_status",
    "engine_status",
    "runtime_install",
    "runtime_delete",
    "model_download",
    "model_delete",
    "download_cancel",
    "engine_start",
    "engine_stop",
    "engine_restart",
    "tts_status",
    "tts_set_voice",
)
WRITE_ACTIONS = {
    "runtime_install",
    "runtime_delete",
    "model_download",
    "model_delete",
    "download_cancel",
    "engine_start",
    "engine_stop",
    "engine_restart",
}
# App UI POST /v1/actions/{name} is an explicit operator click; MCP tools still
# go through approval.request.
UI_SKIP_APPROVAL = set(WRITE_ACTIONS)


class ApiError(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message

    def as_dict(self) -> dict:
        return {"code": self.code, "message": self.message}


def _check_fields(obj: dict, required: set[str], optional: set[str], label: str = "request"):
    if not isinstance(obj, dict):
        raise StoreError("INVALID_ARGUMENTS", f"{label} must be an object")
    unknown = sorted(set(obj) - required - optional)
    if unknown:
        raise StoreError("INVALID_ARGUMENTS", f"unknown field {unknown[0]!r}")
    missing = sorted(required - set(obj))
    if missing:
        raise StoreError("INVALID_ARGUMENTS", f"missing field {missing[0]!r}")


def _validate_voice(voice) -> str | None:
    if voice is None:
        return None
    if not isinstance(voice, str):
        raise StoreError("INVALID_ARGUMENTS", "voice must be a string")
    voice = voice.strip()
    if not voice or len(voice) > 32:
        raise StoreError("INVALID_ARGUMENTS", "voice is invalid")
    return voice


def _validate_request_id(value, *, optional=True) -> str | None:
    if value is None and optional:
        return None
    if not isinstance(value, str) or not REQUEST_ID_RE.match(value):
        raise StoreError("INVALID_ARGUMENTS", "request_id must be 1-128 identifier characters")
    return value


def _default_open_path(path: Path) -> None:
    target = str(path)
    try:
        if sys.platform == "darwin":
            subprocess.Popen(
                ["open", target],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
        elif sys.platform == "win32":
            os.startfile(target)  # type: ignore[attr-defined]
        else:
            subprocess.Popen(
                ["xdg-open", target],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
    except OSError as exc:
        raise StoreError("SERVICE_FAILED", "could not open the model directory") from exc


def _fmt_bytes(size: int | None) -> str:
    if size is None:
        return "unknown size"
    value = float(size)
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if value < 1024 or unit == "TiB":
            return f"{value:.0f} {unit}" if unit == "B" else f"{value:.1f} {unit}"
        value /= 1024
    return f"{size} B"


class Manager:
    def __init__(
        self,
        data_root,
        host_api,
        *,
        release_fetcher: ReleaseFetcher | None = None,
        model_http: SourceHttp | None = None,
        download_manager: DownloadManager | None = None,
        supervisor: EngineSupervisor | None = None,
        open_path=None,
    ):
        self.store = AppStore(data_root)
        self.host_api = host_api
        self.open_path = open_path or _default_open_path
        self.release_fetcher = release_fetcher or ReleaseFetcher()
        self.model_http = model_http or SourceHttp()
        self.downloads = download_manager or DownloadManager(self.store)
        self.supervisor = supervisor or EngineSupervisor(self.store, host_api=host_api)
        self._lock = threading.RLock()
        self._generation: int | None = None
        self._revision = 0
        self._operations: "OrderedDict[str, dict]" = OrderedDict()
        self._idempotency: "OrderedDict[str, dict]" = OrderedDict()
        self._executor = ThreadPoolExecutor(max_workers=6, thread_name_prefix="local-models-op")
        self._restarting: set[str] = set()
        self._closed = False

    # Identity / revision --------------------------------------------------------
    def _parse_identity(self, payload) -> int:
        if not isinstance(payload, dict):
            raise StoreError("SERVICE_FAILED", "identity response is invalid")
        generation = payload.get("generation")
        if isinstance(generation, bool) or not isinstance(generation, int) or generation <= 0:
            raise StoreError("SERVICE_FAILED", "identity response has no valid generation")
        return generation

    def ensure_generation(self, force: bool = False) -> int:
        with self._lock:
            if self._generation is not None and not force:
                return self._generation
        try:
            identity = self.host_api.identity()
        except HostApiError as exc:
            raise ApiError(exc.code or "SERVICE_FAILED", exc.message or "host identity unavailable") from None
        generation = self._parse_identity(identity)
        with self._lock:
            self._generation = generation
        return generation

    def _bump(self) -> int:
        with self._lock:
            self._revision += 1
            return self._revision

    @property
    def revision(self) -> int:
        with self._lock:
            return self._revision

    def close(self) -> None:
        self._closed = True
        try:
            self.supervisor.stop_all()
        except Exception:
            pass
        self.downloads.shutdown()
        self._executor.shutdown(wait=False, cancel_futures=True)

    def clean_exit(self) -> None:
        """Host app Stop kills the service tree; engines share that Job Object.

        Nothing is persisted here on purpose: every committed resource is
        already atomic on disk, and stale instance records reload as stopped.
        """
        self.close()

    # State / read actions -------------------------------------------------------
    def _collect_models(self) -> list[dict]:
        active_downloads = {}
        for item in self.downloads.snapshot():
            if item["kind"] == "model" and item["phase"] in ("queued", "downloading", "verifying", "installing"):
                active_downloads[item["target_id"]] = item
        occupied = self.supervisor.occupied_instances()
        models: list[dict] = []
        seen = set()
        for scanned in self.store.scan_models():
            model_id = scanned["dir"]
            manifest = scanned.get("manifest")
            status = scanned["status"]
            download = active_downloads.get(model_id)
            if download and status != "ready":
                status = "downloading"
            item = {
                "id": model_id,
                "model_id": model_id,
                "status": status,
                "problem": scanned.get("problem") or None,
                "occupied_by": sorted(occupied.get(model_id, [])),
            }
            if isinstance(manifest, dict):
                files = manifest.get("files") if isinstance(manifest.get("files"), list) else []
                size_bytes = sum(int(f.get("size") or 0) for f in files if isinstance(f, dict))
                item.update(
                    {
                        "name": manifest.get("name") or model_id,
                        "engine": manifest.get("engine"),
                        "mode": manifest.get("mode"),
                        "family": manifest.get("family"),
                        "task": manifest.get("task"),
                        "catalog_id": manifest.get("catalog_id"),
                        "source": manifest.get("source"),
                        "repo": manifest.get("repo"),
                        "revision": manifest.get("revision"),
                        "size_bytes": size_bytes,
                        "total_bytes": size_bytes,
                        "files": [
                            {
                                "role": f.get("role"),
                                "path": f.get("path"),
                                "size": f.get("size"),
                                "sha256": f.get("sha256"),
                                "verification": f.get("verification"),
                                "source": f.get("source"),
                                "repo": f.get("repo"),
                                "revision": f.get("revision"),
                                "remote_path": f.get("remote_path"),
                            }
                            for f in files
                            if isinstance(f, dict)
                        ],
                        "created_at": manifest.get("created_at"),
                    }
                )
            else:
                task = self.downloads.latest_for("model", model_id)
                plan = getattr(task, "_plan", None) if task else None
                if isinstance(plan, dict):
                    item.update(
                        {
                            "name": plan.get("name") or model_id,
                            "engine": plan.get("engine"),
                            "mode": plan.get("mode"),
                            "family": plan.get("family"),
                            "task": plan.get("task"),
                            "source": plan.get("manifest", {}).get("source"),
                            "repo": plan.get("manifest", {}).get("repo"),
                            "revision": plan.get("manifest", {}).get("revision"),
                            "size_bytes": 0,
                            "total_bytes": plan.get("total_bytes"),
                            "files": [
                                {
                                    "role": f.get("role"),
                                    "path": f.get("path"),
                                    "size": f.get("size"),
                                    "sha256": f.get("sha256"),
                                    "verification": "sha256" if f.get("sha256") else "local_only",
                                }
                                for f in (
                                    plan.get("manifest", {}).get("files") or []
                                )
                                if isinstance(f, dict)
                            ],
                        }
                    )
                else:
                    item.update({"name": model_id, "engine": None, "mode": None})
            if download:
                item["download_id"] = download["id"]
                item["download_phase"] = download["phase"]
            seen.add(model_id)
            models.append(item)
        # Downloads whose target directory was not created yet.
        for target_id, download in active_downloads.items():
            if target_id in seen:
                continue
            task = self.downloads.get_task(download["id"])
            plan = getattr(task, "_plan", None)
            models.append(
                {
                    "id": target_id,
                    "model_id": target_id,
                    "status": "downloading",
                    "problem": None,
                    "occupied_by": [],
                    "download_id": download["id"],
                    "download_phase": download["phase"],
                    "name": (plan or {}).get("name") or download["name"],
                    "engine": (plan or {}).get("engine"),
                    "mode": (plan or {}).get("mode"),
                    "family": (plan or {}).get("family"),
                    "task": (plan or {}).get("task"),
                    "source": (plan or {}).get("manifest", {}).get("source") if isinstance(plan, dict) else None,
                    "repo": (plan or {}).get("manifest", {}).get("repo") if isinstance(plan, dict) else None,
                    "revision": (plan or {}).get("manifest", {}).get("revision") if isinstance(plan, dict) else None,
                    "size_bytes": 0,
                    "total_bytes": download.get("total_bytes"),
                    "files": [],
                }
            )
        models.sort(key=lambda item: (str(item.get("name") or "").lower(), item["id"]))
        return models

    def _collect_runtimes(self) -> list[dict]:
        active_downloads = {}
        for item in self.downloads.snapshot():
            if item["kind"] == "runtime" and item["phase"] in ("queued", "downloading", "verifying", "installing"):
                active_downloads[item["target_id"]] = item
        occupied = self.supervisor.occupied_instances()
        runtimes: list[dict] = []
        seen = set()
        for scanned in self.store.scan_runtimes():
            runtime_id = scanned["dir"]
            manifest = scanned.get("manifest")
            status = scanned["status"]
            download = active_downloads.get(runtime_id)
            if download and status != "ready":
                status = "downloading"
            item = {
                "id": runtime_id,
                "runtime_id": runtime_id,
                "status": status,
                "problem": scanned.get("problem") or None,
                "occupied_by": sorted(occupied.get(runtime_id, [])),
            }
            if isinstance(manifest, dict):
                item.update(
                    {
                        "engine": manifest.get("engine"),
                        "backend": manifest.get("backend"),
                        "tag": manifest.get("tag"),
                        "variant": manifest.get("variant"),
                        "entry": manifest.get("entry"),
                        "dependencies": manifest.get("dependencies") or [],
                        "assets": manifest.get("assets") or [],
                        "total_bytes": manifest.get("total_bytes"),
                        "size_bytes": manifest.get("installed_bytes") or manifest.get("total_bytes") or 0,
                        "created_at": manifest.get("created_at"),
                        "builtin": bool(manifest.get("builtin")),
                        "name": f"{manifest.get('engine')} {manifest.get('tag')} ({manifest.get('variant')})",
                    }
                )
            else:
                task = self.downloads.latest_for("runtime", runtime_id)
                build = getattr(task, "_build", None) if task else None
                if isinstance(build, dict):
                    item.update(
                        {
                            "engine": build.get("engine"),
                            "backend": build.get("backend"),
                            "tag": build.get("tag"),
                            "variant": build.get("variant"),
                            "dependencies": build.get("dependencies") or [],
                            "total_bytes": build.get("total_bytes"),
                            "size_bytes": 0,
                            "name": f"{build.get('engine')} {build.get('tag')} ({build.get('variant')})",
                        }
                    )
            if download:
                item["download_id"] = download["id"]
                item["download_phase"] = download["phase"]
            seen.add(runtime_id)
            runtimes.append(item)
        for target_id, download in active_downloads.items():
            if target_id in seen:
                continue
            task = self.downloads.get_task(download["id"])
            build = getattr(task, "_build", None)
            item = {
                "id": target_id,
                "runtime_id": target_id,
                "status": "downloading",
                "problem": None,
                "occupied_by": [],
                "download_id": download["id"],
                "download_phase": download["phase"],
                "name": f"{(build or {}).get('engine', 'runtime')} {(build or {}).get('tag', '')}".strip(),
            }
            if isinstance(build, dict):
                item.update(
                    {
                        "engine": build.get("engine"),
                        "backend": build.get("backend"),
                        "tag": build.get("tag"),
                        "variant": build.get("variant"),
                        "dependencies": build.get("dependencies") or [],
                        "total_bytes": build.get("total_bytes"),
                        "size_bytes": 0,
                    }
                )
            runtimes.append(item)
        runtimes.sort(key=lambda item: (str(item.get("engine") or ""), str(item.get("tag") or ""), item["id"]))
        return runtimes

    def _operation_view(self, op: dict) -> dict:
        pending = op["status"] == "pending_approval"
        view = {
            "operation_id": op["id"],
            "id": op["id"],
            "kind": op["kind"],
            "request_id": op.get("request_id"),
            "status": op["status"],
            "pending_approval": pending,
            "approval_state": op.get("approval_state"),
            "generation": op["generation"],
            "summary": op.get("summary"),
            "resource_ids": dict(op.get("resource_ids") or {}),
            "download_id": op.get("download_id"),
            "instance_id": op.get("instance_id"),
            "result": op.get("result"),
            "error": op.get("error"),
            "created_at": op["created_at"],
            "updated_at": op["updated_at"],
        }
        return view

    def state(self) -> dict:
        generation = self.ensure_generation()
        with self._lock:
            revision = self._revision
            operations = [self._operation_view(op) for op in list(self._operations.values())[-50:]]
        prefs = self.store.read_prefs()
        remembered = prefs.get("tts_voices") if isinstance(prefs.get("tts_voices"), dict) else {}
        tts_voice = prefs.get("tts_voice") if isinstance(prefs.get("tts_voice"), str) else None
        tts_mix = prefs.get("tts_mix") if isinstance(prefs.get("tts_mix"), dict) else None
        mixes = prefs.get("tts_mixes") if isinstance(prefs.get("tts_mixes"), dict) else {}
        return {
            "generation": generation,
            "revision": revision,
            "updated_at": now_iso(),
            "models": self._collect_models(),
            "catalog": load_catalog(),
            "runtimes": self._collect_runtimes(),
            "downloads": self.downloads.snapshot(),
            "instances": self.supervisor.snapshot(),
            "operations": operations,
            "tts_voice": tts_voice.strip() if tts_voice and tts_voice.strip() else None,
            "tts_voices": {
                key: value.strip()
                for key, value in remembered.items()
                if isinstance(key, str) and isinstance(value, str) and value.strip()
            },
            "tts_mix": tts_mix,
            "tts_mixes": {
                key: value
                for key, value in mixes.items()
                if isinstance(key, str) and isinstance(value, dict)
            },
        }

    # Read API methods -----------------------------------------------------------
    def runtime_releases(self, args: dict) -> dict:
        _check_fields(args, {"engine"}, {"backend", "tag"}, "runtime_releases")
        engine = args.get("engine")
        if not isinstance(engine, str) or engine not in ENGINES:
            raise StoreError("INVALID_ARGUMENTS", "engine is not supported")
        backend = args.get("backend")
        if backend is not None and not isinstance(backend, str):
            raise StoreError("INVALID_ARGUMENTS", "backend must be a string")
        tag = args.get("tag")
        if tag is not None and not isinstance(tag, str):
            raise StoreError("INVALID_ARGUMENTS", "tag must be a string")
        self.ensure_generation()
        return list_releases(self.release_fetcher, engine, backend, tag)

    def runtime_list(self, args: dict) -> dict:
        _check_fields(args, set(), {"runtime_id"}, "runtime_list")
        runtime_id = args.get("runtime_id")
        if runtime_id is not None:
            validate_id(runtime_id, "runtime_id")
        self.ensure_generation()
        runtimes = self._collect_runtimes()
        if runtime_id is not None:
            matches = [item for item in runtimes if item["id"] == runtime_id]
            if not matches:
                raise StoreError("NOT_FOUND", "runtime not found")
            return {"runtime": matches[0], "runtimes": matches}
        return {"runtimes": runtimes}

    def model_catalog(self, args: dict) -> dict:
        _check_fields(args, set(), {"catalog_id"}, "model_catalog")
        catalog_id = args.get("catalog_id")
        if catalog_id is not None and not isinstance(catalog_id, str):
            raise StoreError("INVALID_ARGUMENTS", "catalog_id must be a string")
        self.ensure_generation()
        models = load_catalog()
        if catalog_id:
            wanted = catalog_id.strip()
            matches = [item for item in models if item["id"] == wanted]
            if not matches:
                raise StoreError("NOT_FOUND", "catalog model not found")
            return {"model": matches[0], "models": matches}
        return {"models": models}

    def model_files(self, args: dict) -> dict:
        _check_fields(args, {"source", "repo"}, {"revision", "prefix", "cursor", "limit"}, "model_files")
        self.ensure_generation()
        return list_model_files(
            self.model_http,
            args.get("source"),
            args.get("repo"),
            args.get("revision"),
            args.get("prefix"),
            args.get("cursor"),
            args.get("limit", 50),
        )

    def model_list(self, args: dict) -> dict:
        _check_fields(args, set(), {"model_id", "engine"}, "model_list")
        model_id = args.get("model_id")
        engine = args.get("engine")
        if model_id is not None:
            validate_id(model_id, "model_id")
        if engine is not None and (not isinstance(engine, str) or engine not in MODEL_MODES):
            raise StoreError("INVALID_ARGUMENTS", "engine is not supported")
        self.ensure_generation()
        models = self._collect_models()
        if model_id is not None:
            matches = [item for item in models if item["id"] == model_id]
            if not matches:
                raise StoreError("NOT_FOUND", "model not found")
            return {"model": matches[0], "models": matches}
        if engine is not None:
            models = [item for item in models if item.get("engine") == engine]
        return {"models": models}

    def operation_status(self, args: dict) -> dict:
        _check_fields(args, {"operation_id"}, set(), "operation_status")
        operation_id = args.get("operation_id")
        if not isinstance(operation_id, str) or not operation_id:
            raise StoreError("INVALID_ARGUMENTS", "operation_id must be a non-empty string")
        generation = self.ensure_generation()
        with self._lock:
            op = self._operations.get(operation_id)
            if op is None or op["generation"] != generation:
                raise StoreError("NOT_FOUND", "operation not found in the current app generation")
            return self._operation_view(op)

    def download_status(self, args: dict) -> dict:
        _check_fields(args, set(), {"download_id"}, "download_status")
        download_id = args.get("download_id")
        self.ensure_generation()
        if download_id is not None:
            return {"download": self.downloads.snapshot(download_id)}
        return {"downloads": self.downloads.snapshot()}

    def engine_status(self, args: dict) -> dict:
        _check_fields(args, set(), {"instance_id"}, "engine_status")
        instance_id = args.get("instance_id")
        self.ensure_generation()
        if instance_id is not None:
            if not isinstance(instance_id, str) or not instance_id:
                raise StoreError("INVALID_ARGUMENTS", "instance_id must be a non-empty string")
            return {"instance": self.supervisor.snapshot(instance_id)}
        return {"instances": self.supervisor.snapshot()}

    # Operation infrastructure ---------------------------------------------------
    def _remember_request(self, request_id: str | None, fingerprint: str, operation_id: str) -> None:
        if not request_id:
            return
        with self._lock:
            self._idempotency[request_id] = {"fingerprint": fingerprint, "operation_id": operation_id}
            while len(self._idempotency) > 500:
                self._idempotency.popitem(last=False)

    def _lookup_request(self, request_id: str | None, fingerprint: str) -> dict | None:
        if not request_id:
            return None
        with self._lock:
            existing = self._idempotency.get(request_id)
            if existing is None:
                return None
            if existing["fingerprint"] != fingerprint:
                raise StoreError("CONFLICT", "request_id was already used for a different request")
            op = self._operations.get(existing["operation_id"])
            if op is not None:
                return self._operation_view(op)
        return None

    def _create_operation(
        self,
        kind: str,
        args: dict,
        *,
        generation: int,
        summary: str,
        details: str,
        resource_ids: dict,
        digest_payload,
        execute=None,
        completed_result: dict | None = None,
        skip_approval: bool = False,
    ) -> dict:
        request_id = _validate_request_id(args.get("request_id"), optional=True)
        fingerprint = stable_hash(
            {
                "kind": kind,
                "args": {k: v for k, v in args.items() if k != "request_id"},
                "generation": generation,
            }
        )
        existing = self._lookup_request(request_id, fingerprint)
        if existing is not None:
            # Rejected/expired/failed operations are returned as-is; callers
            # must not replay a write automatically.
            return existing
        operation_id = "op-" + uuid.uuid4().hex[:12]
        operation_digest = stable_hash(
            {
                "app": "local-models",
                "operation_id": operation_id,
                "kind": kind,
                "generation": generation,
                "resource_ids": resource_ids,
                "payload": digest_payload,
            }
        )
        now = now_iso()
        if completed_result is not None:
            initial_status = "completed"
            initial_approval = "not_required"
        elif skip_approval:
            initial_status = "running"
            initial_approval = "not_required"
        else:
            initial_status = "pending_approval"
            initial_approval = "pending"
        op = {
            "id": operation_id,
            "kind": kind,
            "request_id": request_id,
            "generation": generation,
            "status": initial_status,
            "approval_state": initial_approval,
            "summary": summary,
            "details": details[:4096],
            "digest": operation_digest,
            "resource_ids": {k: v for k, v in resource_ids.items() if v is not None},
            "download_id": None,
            "instance_id": None,
            "result": completed_result,
            "error": None,
            "created_at": now,
            "updated_at": now,
        }
        if completed_result is not None:
            if isinstance(completed_result, dict):
                op["download_id"] = completed_result.get("download_id")
                op["instance_id"] = completed_result.get("instance_id")
        with self._lock:
            self._operations[operation_id] = op
            while len(self._operations) > 500:
                self._operations.popitem(last=False)
        self._remember_request(request_id, fingerprint, operation_id)
        self._bump()
        view = self._operation_view(op)
        if execute is not None:
            if skip_approval:
                self._executor.submit(self._execute_worker, operation_id, execute, "not_required")
            else:
                approval_request_id = f"lm-{operation_id}"
                self._executor.submit(self._approval_worker, operation_id, approval_request_id, execute)
        return view

    def _op(self, operation_id: str) -> dict:
        with self._lock:
            return self._operations[operation_id]

    def _finish_op(self, operation_id: str, status: str, *, error=None, result=None, approval_state=None, download_id=None, instance_id=None) -> None:
        with self._lock:
            op = self._operations.get(operation_id)
            if op is None:
                return
            op["status"] = status
            op["updated_at"] = now_iso()
            if error is not None:
                op["error"] = error
            if result is not None:
                op["result"] = result
                if isinstance(result, dict):
                    if download_id is None:
                        download_id = result.get("download_id")
                    if instance_id is None:
                        instance_id = result.get("instance_id")
            if approval_state is not None:
                op["approval_state"] = approval_state
            if download_id is not None:
                op["download_id"] = download_id
            if instance_id is not None:
                op["instance_id"] = instance_id
        self._bump()

    def _approval_worker(self, operation_id: str, approval_request_id: str, execute) -> None:
        op = self._op(operation_id)
        payload = {
            "requestId": approval_request_id,
            "generation": op["generation"],
            "action": op["kind"],
            "summary": op["summary"],
            "details": op["details"],
            "operationDigest": op["digest"],
        }
        try:
            result = self.host_api.approval_request(payload)
        except HostApiError as exc:
            code = exc.code or "APPROVAL_DENIED"
            if code == "APPROVAL_TIMEOUT":
                self._finish_op(
                    operation_id,
                    "failed",
                    approval_state="expired",
                    error={"code": "APPROVAL_TIMEOUT", "message": "approval request timed out"},
                )
            elif code in ("APPROVAL_DENIED", "app_stopped", "APP_STOPPED", "unauthorized", "UNAUTHORIZED"):
                self._finish_op(
                    operation_id,
                    "denied",
                    approval_state="denied",
                    error={"code": "APPROVAL_DENIED", "message": "approval was denied or expired"},
                )
            else:
                self._finish_op(
                    operation_id,
                    "failed",
                    approval_state="denied",
                    error={"code": code, "message": sanitize_error(exc.message, self.store.root)},
                )
            return
        if (
            not isinstance(result, dict)
            or result.get("requestId") != approval_request_id
            or result.get("generation") != op["generation"]
            or result.get("operationDigest") != op["digest"]
        ):
            self._finish_op(
                operation_id,
                "denied",
                approval_state="denied",
                error={"code": "APPROVAL_DENIED", "message": "approval response did not match the request"},
            )
            return
        if result.get("decision") != "allow":
            self._finish_op(
                operation_id,
                "denied",
                approval_state="denied",
                error={"code": "APPROVAL_DENIED", "message": "approval was denied"},
            )
            return
        # Revalidate run generation before any side effect.
        try:
            identity = self.host_api.identity()
            current_generation = self._parse_identity(identity)
        except (HostApiError, StoreError):
            self._finish_op(
                operation_id,
                "denied",
                approval_state="denied",
                error={"code": "APPROVAL_DENIED", "message": "app identity could not be revalidated"},
            )
            return
        if current_generation != op["generation"]:
            self._finish_op(
                operation_id,
                "denied",
                approval_state="denied",
                error={"code": "APPROVAL_DENIED", "message": "app generation changed after approval"},
            )
            return
        with self._lock:
            current = self._operations.get(operation_id)
            if current is None or current["generation"] != current_generation:
                return
        self._execute_worker(operation_id, execute, "allowed")

    def _execute_worker(self, operation_id: str, execute, approval_state: str) -> None:
        with self._lock:
            current = self._operations.get(operation_id)
            if current is None:
                return
            current["status"] = "running"
            current["approval_state"] = approval_state
            current["updated_at"] = now_iso()
        self._bump()
        try:
            outcome = execute()
        except StoreError as exc:
            self._finish_op(
                operation_id,
                "failed",
                approval_state=approval_state,
                error={"code": exc.code, "message": sanitize_error(exc.message, self.store.root)},
            )
            return
        except Exception as exc:  # noqa: BLE001
            self._finish_op(
                operation_id,
                "failed",
                approval_state=approval_state,
                error={"code": "SERVICE_FAILED", "message": sanitize_error(type(exc).__name__, self.store.root)},
            )
            return
        if not isinstance(outcome, dict):
            outcome = {}
        status = outcome.pop("_status", "completed")
        error = outcome.pop("_error", None)
        if status == "completed":
            self._finish_op(operation_id, "completed", result=outcome, approval_state=approval_state)
        else:
            self._finish_op(operation_id, status, error=error, approval_state=approval_state, result=outcome)

    def _details_from_lines(self, lines: list[str]) -> str:
        text = "\n".join(lines)
        return text[:4096]

    # Write API: runtime ---------------------------------------------------------
    def runtime_install(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"engine", "backend", "tag"}, {"variant", "request_id"}, "runtime_install")
        engine = args.get("engine")
        backend = args.get("backend")
        tag = args.get("tag")
        variant = args.get("variant")
        if not isinstance(engine, str) or engine not in ENGINES:
            raise StoreError("UNSUPPORTED_PLATFORM", "engine is not supported")
        if not isinstance(backend, str) or backend not in ("cuda", "vulkan"):
            raise StoreError("INVALID_ARGUMENTS", "backend must be cuda or vulkan")
        if not isinstance(tag, str) or not tag.strip() or len(tag) > 128:
            raise StoreError("INVALID_ARGUMENTS", "tag must be a non-empty release tag or 'latest'")
        if variant is not None and (
            not isinstance(variant, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}", variant)
        ):
            raise StoreError("INVALID_ARGUMENTS", "variant must be a short identifier")
        generation = self.ensure_generation()
        build = resolve_build(self.release_fetcher, engine, backend, tag.strip(), variant)
        runtime_id = build["runtime_id"]
        identity_hash = stable_hash(build["identity"])
        assets_detail = [
            f"{asset['name']} ({_fmt_bytes(asset['size'])})"
            for asset in build["assets"]
        ]
        summary = f"Install runtime: {engine} {build['tag']} ({build['variant']})"
        details = self._details_from_lines(
            [
                f"Runtime: {runtime_id}",
                f"Engine: {engine} / {build['backend']} / {build['variant']}",
                f"Release tag: {build['tag']}",
                f"Assets: {', '.join(assets_detail)}",
                f"Total download: {_fmt_bytes(build['total_bytes'])}",
            ]
        )
        # Existing exact resource: idempotent no-op without a new popup.
        try:
            manifest = self.store.read_runtime_manifest(runtime_id)
            if manifest.get("identity_hash") == identity_hash:
                status = self.store.scan_runtimes()
                if any(item["dir"] == runtime_id and item["status"] == "ready" for item in status):
                    return self._create_operation(
                        "runtime_install",
                        args,
                        generation=generation,
                        summary=summary,
                        details=details,
                        resource_ids={"runtime_id": runtime_id},
                        digest_payload={"runtime_id": runtime_id, "identity": identity_hash},
                        completed_result={"runtime_id": runtime_id, "existing": True},
                        skip_approval=skip_approval,
                    )
        except StoreError:
            pass
        active = self.downloads.active_for("runtime", runtime_id)
        if active is not None:
            return self._create_operation(
                "runtime_install",
                args,
                generation=generation,
                summary=summary,
                details=details,
                resource_ids={"runtime_id": runtime_id},
                digest_payload={"runtime_id": runtime_id, "identity": identity_hash},
                completed_result={"runtime_id": runtime_id, "download_id": active.id, "existing": True},
                skip_approval=skip_approval,
            )

        def execute():
            with self._lock:
                active_task = self.downloads.active_for("runtime", runtime_id)
                if active_task is not None:
                    return {"runtime_id": runtime_id, "download_id": active_task.id, "existing": True}
                try:
                    manifest = self.store.read_runtime_manifest(runtime_id)
                    if manifest.get("identity_hash") == identity_hash:
                        if any(
                            item["dir"] == runtime_id and item["status"] == "ready"
                            for item in self.store.scan_runtimes()
                        ):
                            return {"runtime_id": runtime_id, "existing": True}
                except StoreError:
                    pass
                task = self.downloads.submit_runtime(build)
                return {"runtime_id": runtime_id, "download_id": task.id}

        return self._create_operation(
            "runtime_install",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"runtime_id": runtime_id},
            digest_payload={"runtime_id": runtime_id, "identity": identity_hash},
            execute=execute,
            skip_approval=skip_approval,
        )

    def runtime_delete(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"runtime_id"}, {"request_id"}, "runtime_delete")
        runtime_id = validate_id(args.get("runtime_id"), "runtime_id")
        generation = self.ensure_generation()
        from store import BUILTIN_RUNTIME_IDS

        if runtime_id in BUILTIN_RUNTIME_IDS:
            raise StoreError("INVALID_ARGUMENTS", "built-in host runtimes cannot be deleted")
        # Verify this is a managed, committed runtime manifest.
        self.store.read_runtime_manifest(runtime_id)
        self._check_resource_free(runtime_id, "runtime", runtime_id, "runtime")
        self._check_lock_free(self.store.runtime_dir_for(runtime_id) / ".lock")
        summary = f"Delete runtime: {runtime_id}"
        details = self._details_from_lines(
            [
                f"Runtime: {runtime_id}",
                "Action: permanently delete the managed runtime directory and its binaries.",
            ]
        )

        def execute():
            with self._lock:
                self._check_resource_free(runtime_id, "runtime", runtime_id, "runtime")
                lock = self.store.runtime_lock(runtime_id)
                lock.acquire(timeout=0)
                try:
                    # Revalidate identity and occupancy after approval while
                    # holding the resource lock.
                    self.store.read_runtime_manifest(runtime_id)
                finally:
                    # Windows cannot delete a directory containing a locked
                    # file handle; release right before the managed removal.
                    lock.release()
                from store import safe_rmtree

                safe_rmtree(self.store.runtime_dir_for(runtime_id))
                if hasattr(self.supervisor, "forget_runtime"):
                    self.supervisor.forget_runtime(runtime_id)
                return {"runtime_id": runtime_id, "deleted": True}

        return self._create_operation(
            "runtime_delete",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"runtime_id": runtime_id},
            digest_payload={"runtime_id": runtime_id, "action": "delete"},
            execute=execute,
            skip_approval=skip_approval,
        )

    # Write API: model -----------------------------------------------------------
    def model_download(self, args: dict, *, skip_approval: bool = False) -> dict:
        catalog_id = args.get("catalog_id") if isinstance(args, dict) else None
        if catalog_id:
            _check_fields(args, {"catalog_id"}, {"request_id"}, "model_download")
            if not isinstance(catalog_id, str) or not catalog_id.strip():
                raise StoreError("INVALID_ARGUMENTS", "catalog_id is required")
            spec = catalog_download_spec(catalog_id.strip())
        else:
            allowed = {"name", "engine", "mode", "files", "family", "task", "request_id"}
            _check_fields(args, {"name", "engine", "mode", "files"}, allowed - {"name", "engine", "mode", "files"}, "model_download")
            spec = {k: v for k, v in args.items() if k not in ("request_id", "catalog_id")}
        generation = self.ensure_generation()
        plan = plan_model_download(self.model_http, spec)
        catalog_ref = catalog_id.strip() if isinstance(catalog_id, str) and catalog_id.strip() else None
        existing_id = self._existing_model_for_plan(plan, catalog_ref)
        if existing_id:
            plan["model_id"] = existing_id
            plan["manifest"]["id"] = existing_id
        if catalog_ref:
            plan["manifest"]["catalog_id"] = catalog_ref
        model_id = plan["model_id"]
        resource_ids = {"model_id": model_id}
        if catalog_ref:
            resource_ids["catalog_id"] = catalog_ref
        present, missing = classify_plan_files(self.store, model_id, plan)
        files_detail = []
        for entry in missing:
            planned = next(
                (item for item in plan["manifest"]["files"] if item.get("path") == entry.get("local_path")),
                {},
            )
            files_detail.append(
                f"{entry.get('role')}: {planned.get('repo')}@{str(planned.get('revision') or '')[:12]} "
                f"{planned.get('remote_path') or entry.get('local_path')} ({_fmt_bytes(entry.get('size'))})"
            )
        if present:
            present_bytes = sum(int(item.get("size") or 0) for item in present)
            files_detail.append(f"Already present: {len(present)} files ({_fmt_bytes(present_bytes)})")
        missing_bytes = sum(int(item.get("size") or 0) for item in missing)
        summary = (
            f"Complete model files: {plan['name']} ({len(missing)} missing)"
            if present and missing
            else f"Download model: {plan['name']} ({plan['engine']} / {plan['mode']})"
        )
        details = self._details_from_lines(
            [
                f"Model: {model_id}",
                f"Engine: {plan['engine']} / mode {plan['mode']}",
                f"Will download: {_fmt_bytes(missing_bytes)}" if missing else f"Total size: {_fmt_bytes(plan['total_bytes'])}",
                *files_detail[:20],
            ]
        )
        try:
            manifest = self.store.read_model_manifest(model_id)
            ready = any(item["dir"] == model_id and item["status"] == "ready" for item in self.store.scan_models())
            if (
                manifest.get("identity_hash") == plan["identity_hash"]
                and ready
                and not missing
            ):
                if catalog_ref and manifest.get("catalog_id") != catalog_ref:
                    manifest["catalog_id"] = catalog_ref
                    self.store.write_model_manifest(model_id, manifest)
                return self._create_operation(
                    "model_download",
                    args,
                    generation=generation,
                    summary=summary,
                    details=details,
                    resource_ids=resource_ids,
                    digest_payload={"model_id": model_id, "identity": plan["identity_hash"]},
                    completed_result={"model_id": model_id, "existing": True},
                    skip_approval=skip_approval,
                )
        except StoreError:
            pass
        active = self.downloads.active_for("model", model_id)
        if active is not None:
            return self._create_operation(
                "model_download",
                args,
                generation=generation,
                summary=summary,
                details=details,
                resource_ids=resource_ids,
                digest_payload={"model_id": model_id, "identity": plan["identity_hash"]},
                completed_result={"model_id": model_id, "download_id": active.id, "existing": True},
                skip_approval=skip_approval,
            )
        def execute():
            with self._lock:
                active_task = self.downloads.active_for("model", model_id)
                if active_task is not None:
                    return {"model_id": model_id, "download_id": active_task.id, "existing": True}
                try:
                    manifest = self.store.read_model_manifest(model_id)
                    _present_now, missing_now = classify_plan_files(self.store, model_id, plan)
                    ready = any(
                        item["dir"] == model_id and item["status"] == "ready"
                        for item in self.store.scan_models()
                    )
                    if (
                        manifest.get("identity_hash") == plan["identity_hash"]
                        and ready
                        and not missing_now
                    ):
                        if catalog_ref and manifest.get("catalog_id") != catalog_ref:
                            manifest["catalog_id"] = catalog_ref
                            self.store.write_model_manifest(model_id, manifest)
                        return {"model_id": model_id, "existing": True}
                except StoreError:
                    pass
                task = self.downloads.submit_model(plan)
                return {"model_id": model_id, "download_id": task.id}

        return self._create_operation(
            "model_download",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids=resource_ids,
            digest_payload={"model_id": model_id, "identity": plan["identity_hash"]},
            execute=execute,
            skip_approval=skip_approval,
        )

    def model_reveal(self, args: dict) -> dict:
        _check_fields(args, {"model_id"}, set(), "model_reveal")
        model_id = validate_id(args.get("model_id"), "model_id")
        self.store.read_model_manifest(model_id)
        files_dir = self.store.model_files_dir(model_id)
        model_dir = self.store.model_dir(model_id)
        target = files_dir if files_dir.is_dir() else model_dir
        if not target.is_dir():
            raise StoreError("NOT_FOUND", "model directory is missing")
        resolved = target.resolve()
        try:
            resolved.relative_to(self.store.root.resolve())
        except ValueError as exc:
            raise StoreError("SERVICE_FAILED", "managed directory is invalid") from exc
        self.open_path(resolved)
        return {"ok": True}

    def _existing_model_for_plan(self, plan: dict, catalog_id: str | None) -> str | None:
        planned_id = plan.get("model_id")
        if planned_id:
            try:
                self.store.read_model_manifest(planned_id)
                return planned_id
            except StoreError:
                pass
        name = plan.get("name")
        engine = plan.get("engine")
        family = plan.get("family") or ""
        best_id = None
        best_count = -1
        for scanned in self.store.scan_models():
            manifest = scanned.get("manifest")
            if not isinstance(manifest, dict):
                continue
            model_id = scanned["dir"]
            if catalog_id and manifest.get("catalog_id") == catalog_id:
                match = True
            elif (
                name
                and manifest.get("name") == name
                and manifest.get("engine") == engine
                and (manifest.get("family") or "") == family
            ):
                match = True
            else:
                match = False
            if not match:
                continue
            present, _missing = classify_plan_files(self.store, model_id, plan)
            count = len(present)
            if count > best_count:
                best_count = count
                best_id = model_id
        return best_id

    def _remembered_tts_voice(self, model_id: str | None = None) -> str | None:
        prefs = self.store.read_prefs()
        voices = prefs.get("tts_voices") if isinstance(prefs.get("tts_voices"), dict) else {}
        if model_id:
            saved = voices.get(model_id)
            if isinstance(saved, str) and saved.strip():
                return saved.strip()
        voice = prefs.get("tts_voice")
        if isinstance(voice, str) and voice.strip():
            return voice.strip()
        return None

    def _remember_tts_voice(self, voice: str, model_id: str | None = None) -> None:
        prefs = self.store.read_prefs()
        prefs["tts_voice"] = voice
        if model_id:
            voices = prefs.get("tts_voices") if isinstance(prefs.get("tts_voices"), dict) else {}
            voices[model_id] = voice
            prefs["tts_voices"] = voices
        self.store.write_prefs(prefs)

    def _remembered_tts_mix(self, model_id: str | None = None) -> dict | None:
        prefs = self.store.read_prefs()
        mixes = prefs.get("tts_mixes") if isinstance(prefs.get("tts_mixes"), dict) else {}
        if model_id:
            saved = mixes.get(model_id)
            if isinstance(saved, dict):
                return saved
        mix = prefs.get("tts_mix")
        return mix if isinstance(mix, dict) else None

    def _remember_tts_mix(self, mix: dict, model_id: str | None = None) -> None:
        prefs = self.store.read_prefs()
        prefs["tts_mix"] = mix
        if model_id:
            mixes = prefs.get("tts_mixes") if isinstance(prefs.get("tts_mixes"), dict) else {}
            mixes[model_id] = mix
            prefs["tts_mixes"] = mixes
        self.store.write_prefs(prefs)

    def _apply_tts_voice_for_start(self, runtime_manifest: dict, model_ids: list, voice: str | None) -> None:
        if runtime_manifest.get("engine") not in HOST_TTS_ENGINES:
            return
        model_id = model_ids[0] if model_ids else None
        chosen = voice or self._remembered_tts_voice(model_id)
        if not chosen:
            return
        self._remember_tts_voice(chosen, model_id)
        payload = {"voice": chosen}
        mix = self._remembered_tts_mix(model_id)
        if mix:
            payload["mix"] = mix
        self.host_api.tts_set_voice(payload)

    def tts_status(self, args: dict) -> dict:
        _check_fields(args, set(), set(), "tts_status")
        result = self.host_api.tts_status()
        if not isinstance(result, dict):
            raise StoreError("SERVICE_FAILED", "tts status is invalid")
        remembered = self._remembered_tts_voice()
        if remembered and not result.get("voice"):
            result["voice"] = remembered
        mix = self._remembered_tts_mix()
        if mix:
            result["mix"] = mix
        return result

    def tts_set_voice(self, args: dict) -> dict:
        _check_fields(args, {"voice"}, {"model_id", "mix"}, "tts_set_voice")
        voice = args.get("voice")
        if not isinstance(voice, str):
            raise StoreError("INVALID_ARGUMENTS", "voice must be a string")
        voice = voice.strip()
        if not voice or len(voice) > 32:
            raise StoreError("INVALID_ARGUMENTS", "voice is invalid")
        model_id = args.get("model_id")
        if model_id is not None:
            model_id = validate_id(model_id, "model_id")
        mix = args.get("mix")
        if mix is not None and not isinstance(mix, dict):
            raise StoreError("INVALID_ARGUMENTS", "mix must be an object")
        payload = {"voice": voice}
        if mix is not None:
            payload["mix"] = mix
        result = self.host_api.tts_set_voice(payload)
        if not isinstance(result, dict):
            raise StoreError("SERVICE_FAILED", "tts voice response is invalid")
        saved = result.get("voice") if isinstance(result.get("voice"), str) else voice
        self._remember_tts_voice(saved, model_id)
        saved_mix = result.get("mix") if isinstance(result.get("mix"), dict) else mix
        if isinstance(saved_mix, dict):
            self._remember_tts_mix(saved_mix, model_id)
            result["mix"] = saved_mix
        return result

    def model_delete(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"model_id"}, {"request_id"}, "model_delete")
        model_id = validate_id(args.get("model_id"), "model_id")
        generation = self.ensure_generation()
        self.store.read_model_manifest(model_id)
        self._check_resource_free(model_id, "model", model_id, "model")
        self._check_lock_free(self.store.model_dir(model_id) / ".lock")
        summary = f"Delete model: {model_id}"
        details = self._details_from_lines(
            [f"Model: {model_id}", "Action: permanently delete the managed model directory and its files."]
        )

        def execute():
            with self._lock:
                self._check_resource_free(model_id, "model", model_id, "model")
                lock = self.store.model_lock(model_id)
                lock.acquire(timeout=0)
                try:
                    self.store.read_model_manifest(model_id)
                finally:
                    lock.release()
                from store import safe_rmtree

                safe_rmtree(self.store.model_dir(model_id))
                return {"model_id": model_id, "deleted": True}

        return self._create_operation(
            "model_delete",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"model_id": model_id},
            digest_payload={"model_id": model_id, "action": "delete"},
            execute=execute,
            skip_approval=skip_approval,
        )

    # Write API: downloads -------------------------------------------------------
    def download_cancel(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"download_id"}, {"request_id"}, "download_cancel")
        download_id = args.get("download_id")
        if not isinstance(download_id, str) or not download_id:
            raise StoreError("INVALID_ARGUMENTS", "download_id must be a non-empty string")
        generation = self.ensure_generation()
        task = self.downloads.get_task(download_id)
        snapshot = task.snapshot()
        if snapshot["phase"] in ("completed", "failed"):
            raise StoreError("INVALID_ARGUMENTS", "download task is not active")
        if snapshot["phase"] == "cancelled":
            return self._create_operation(
                "download_cancel",
                args,
                generation=generation,
                summary=f"Cancel download: {snapshot['name']}",
                details=f"Download: {download_id}\nAction: cancel the active download.",
                resource_ids={"download_id": download_id},
                digest_payload={"download_id": download_id, "action": "cancel"},
                completed_result={"download_id": download_id, "cancelled": True, "existing": True},
                skip_approval=skip_approval,
            )
        summary = f"Cancel download: {snapshot['name']}"
        details = self._details_from_lines(
            [f"Download: {download_id}", f"Target: {snapshot['target_id']} ({snapshot['kind']})", "Action: stop and cancel."]
        )

        def execute():
            current = self.downloads.snapshot(download_id)
            if current["phase"] in ("queued", "downloading", "verifying", "installing"):
                updated = self.downloads.cancel(download_id)
                return {"download_id": download_id, "cancelled": True, "phase": updated["phase"]}
            if current["phase"] == "cancelled":
                return {"download_id": download_id, "cancelled": True, "existing": True}
            raise StoreError("INVALID_ARGUMENTS", "download task is no longer active")

        return self._create_operation(
            "download_cancel",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"download_id": download_id},
            digest_payload={"download_id": download_id, "action": "cancel"},
            execute=execute,
            skip_approval=skip_approval,
        )

    # Write API: engines ---------------------------------------------------------
    def _validate_engine_start(self, runtime_id, model_ids, port, *, preflight: bool):
        validate_id(runtime_id, "runtime_id")
        if not isinstance(model_ids, list) or not model_ids or len(model_ids) > 16:
            raise StoreError("INVALID_ARGUMENTS", "model_ids must be a non-empty array")
        for model_id in model_ids:
            validate_id(model_id, "model id")
        if len(set(model_ids)) != len(model_ids):
            raise StoreError("INVALID_ARGUMENTS", "model_ids must not contain duplicates")
        if port is not None:
            validate_port(port)
        runtime_manifest = self.store.read_runtime_manifest(runtime_id)
        runtime_dirs = {item["dir"]: item for item in self.store.scan_runtimes()}
        runtime_info = runtime_dirs.get(runtime_id)
        if runtime_info is None or runtime_info["status"] != "ready":
            raise StoreError("NOT_FOUND", "runtime is not installed or is incomplete")
        if self.downloads.active_for("runtime", runtime_id) is not None:
            raise StoreError("RESOURCE_BUSY", "runtime is being downloaded")
        engine = runtime_manifest.get("engine")
        if engine not in MODEL_MODES:
            raise StoreError("MODEL_INCOMPATIBLE", "runtime engine is not supported")
        if engine in ("llama.cpp", "stable-diffusion.cpp", "onnxruntime") + HOST_TTS_ENGINES and len(model_ids) != 1:
            raise StoreError("MODEL_INCOMPATIBLE", f"{engine} serves exactly one model per instance")
        model_scans = {item["dir"]: item for item in self.store.scan_models()}
        names = []
        for model_id in model_ids:
            info = model_scans.get(model_id)
            if info is None:
                raise StoreError("NOT_FOUND", "model is not installed")
            if info["status"] != "ready":
                raise StoreError("RESOURCE_BUSY", "model is not ready")
            if self.downloads.active_for("model", model_id) is not None:
                raise StoreError("RESOURCE_BUSY", "model is being downloaded")
            manifest = info["manifest"]
            if manifest.get("engine") != engine:
                raise StoreError("MODEL_INCOMPATIBLE", "model engine does not match runtime engine")
            if manifest.get("mode") not in MODEL_MODES[engine]:
                raise StoreError("MODEL_INCOMPATIBLE", "model mode is not supported by runtime engine")
            if engine == "llama.cpp" and manifest.get("mode") == "vision":
                if not any(f.get("role") == "mmproj" for f in manifest.get("files") or []):
                    raise StoreError("MODEL_INCOMPATIBLE", "vision model is missing mmproj")
            if engine == "onnxruntime":
                if (manifest.get("family") or "") != "sensevoice":
                    raise StoreError("MODEL_INCOMPATIBLE", "onnxruntime v1 only loads family sensevoice")
                roles = [f.get("role") for f in manifest.get("files") or []]
                paths = [str(f.get("path") or "").replace("\\", "/").rsplit("/", 1)[-1].lower() for f in manifest.get("files") or []]
                if roles.count("main") != 1:
                    raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs one main ONNX graph")
                if "tokenizer" not in roles:
                    raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs tokens.json")
                if "am.mvn" not in paths:
                    raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs am.mvn")
                if roles.count("vad") != 1:
                    raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs one Silero VAD ONNX file")
            if engine == "mili-tts":
                if (manifest.get("family") or "") != "mili":
                    raise StoreError("MODEL_INCOMPATIBLE", "mili-tts requires family mili")
                roles = [f.get("role") for f in manifest.get("files") or []]
                paths = [str(f.get("path") or "").replace("\\", "/").rsplit("/", 1)[-1].lower() for f in manifest.get("files") or []]
                if roles.count("main") != 1:
                    raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs one main GGUF trunk")
                if roles.count("yomi") != 1:
                    raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs one yomi GGUF")
                found = {voice for voice in ("suqing", "linxi", "luchuan") if any(voice in path for path in paths)}
                if found != {"suqing", "linxi", "luchuan"}:
                    raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs suqing, linxi, and luchuan voice adapters")
            if engine in (ZHIMA_TTS_ENGINE, LVDOU_TTS_ENGINE):
                expected = ZHIMA_TTS_FAMILY if engine == ZHIMA_TTS_ENGINE else LVDOU_TTS_FAMILY
                if (manifest.get("family") or "") != expected:
                    raise StoreError("MODEL_INCOMPATIBLE", f"{engine} requires family {expected}")
                roles = [f.get("role") for f in manifest.get("files") or []]
                for role in ("main", "g2p", "wasm", "g2p_wasm"):
                    if roles.count(role) != 1:
                        raise StoreError("MODEL_INCOMPATIBLE", f"{engine} needs one {role} file")
            if engine == "stable-diffusion.cpp":
                roles = {f.get("role") for f in manifest.get("files") or []}
                if "checkpoint" not in roles and "diffusion_model" not in roles:
                    raise StoreError("MODEL_INCOMPATIBLE", "image model has no weights")
            names.append(manifest.get("name") or model_id)
        return runtime_manifest, names

    def engine_start(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"runtime_id", "model_ids"}, {"port", "request_id", "voice"}, "engine_start")
        runtime_id = args.get("runtime_id")
        model_ids = args.get("model_ids")
        port = args.get("port")
        voice = _validate_voice(args.get("voice"))
        generation = self.ensure_generation()
        runtime_manifest, names = self._validate_engine_start(runtime_id, model_ids, port, preflight=True)
        backend = runtime_manifest.get("backend")
        port_text = str(port) if port is not None else "auto"
        summary = f"Start engine: {runtime_manifest.get('engine')} with {', '.join(str(n) for n in names)}"
        details = self._details_from_lines(
            [
                f"Runtime: {runtime_id} ({backend})",
                f"Models: {', '.join(str(mid) for mid in model_ids)}",
                f"Port: {port_text} (loopback 127.0.0.1 only)",
            ]
        )

        def execute():
            with self._lock:
                self._validate_engine_start(runtime_id, model_ids, port, preflight=False)
            self._apply_tts_voice_for_start(runtime_manifest, list(model_ids), voice)
            snapshot = self.supervisor.start_instance(runtime_id, list(model_ids), port)
            return {"instance_id": snapshot["id"], "port": snapshot["port"], "status": snapshot["status"]}

        return self._create_operation(
            "engine_start",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"runtime_id": runtime_id, "model_ids": list(model_ids)},
            digest_payload={"runtime_id": runtime_id, "model_ids": list(model_ids), "port": port},
            execute=execute,
            skip_approval=skip_approval,
        )

    def engine_stop(self, args: dict, *, skip_approval: bool = False) -> dict:
        _check_fields(args, {"instance_id"}, {"request_id"}, "engine_stop")
        instance_id = args.get("instance_id")
        if not isinstance(instance_id, str) or not instance_id:
            raise StoreError("INVALID_ARGUMENTS", "instance_id must be a non-empty string")
        generation = self.ensure_generation()
        snapshot = self.supervisor.snapshot(instance_id)
        if snapshot["status"] in ("stopped", "failed"):
            return self._create_operation(
                "engine_stop",
                args,
                generation=generation,
                summary=f"Stop engine instance: {snapshot['name']}",
                details=f"Instance: {instance_id}\nState: already {snapshot['status']}.",
                resource_ids={"instance_id": instance_id},
                digest_payload={"instance_id": instance_id, "action": "stop"},
                completed_result={"instance_id": instance_id, "status": snapshot["status"], "existing": True},
                skip_approval=skip_approval,
            )
        summary = f"Stop engine instance: {snapshot['name']}"
        details = self._details_from_lines(
            [
                f"Instance: {instance_id}",
                f"Models: {', '.join(snapshot.get('model_ids') or [])}",
                "Action: terminate this instance process tree only.",
            ]
        )

        def execute():
            current = self.supervisor.snapshot(instance_id)
            if current["status"] in ("stopped", "failed"):
                return {"instance_id": instance_id, "status": current["status"], "existing": True}
            result = self.supervisor.stop_instance(instance_id)
            return {"instance_id": instance_id, "status": result["status"]}

        return self._create_operation(
            "engine_stop",
            args,
            generation=generation,
            summary=summary,
            details=details,
            resource_ids={"instance_id": instance_id},
            digest_payload={"instance_id": instance_id, "action": "stop"},
            execute=execute,
            skip_approval=skip_approval,
        )

    def engine_restart(self, args: dict, *, skip_approval: bool = False) -> dict:
        """Stop one running instance and start it again with the same runtime and models."""
        _check_fields(args, {"instance_id"}, {"request_id", "voice"}, "engine_restart")
        instance_id = args.get("instance_id")
        if not isinstance(instance_id, str) or not instance_id:
            raise StoreError("INVALID_ARGUMENTS", "instance_id must be a non-empty string")
        voice = _validate_voice(args.get("voice"))
        generation = self.ensure_generation()
        snapshot = self.supervisor.snapshot(instance_id)
        runtime_id = snapshot["runtime_id"]
        model_ids = list(snapshot.get("model_ids") or [])
        # Validate before stopping so a broken model never takes a live instance down.
        runtime_manifest, names = self._validate_engine_start(runtime_id, model_ids, None, preflight=True)
        engine = runtime_manifest.get("engine")
        previous_port = snapshot.get("port") or 0
        keeps_port = engine not in ("onnxruntime",) + HOST_TTS_ENGINES and 1024 <= previous_port <= 65535

        def execute():
            with self._lock:
                if instance_id in self._restarting:
                    raise StoreError("RESOURCE_BUSY", "engine instance is already restarting")
                self._validate_engine_start(runtime_id, model_ids, None, preflight=False)
                if self.supervisor.snapshot(instance_id)["status"] != "ready":
                    raise StoreError("RESOURCE_BUSY", "engine instance is not running")
                self._restarting.add(instance_id)
            try:
                self.supervisor.stop_instance(instance_id)
                self._apply_tts_voice_for_start(runtime_manifest, model_ids, voice)
                port = previous_port if keeps_port and check_port_available(previous_port) else None
                started = self.supervisor.start_instance(runtime_id, model_ids, port)
            finally:
                with self._lock:
                    self._restarting.discard(instance_id)
            return {
                "instance_id": started["id"],
                "previous_instance_id": instance_id,
                "port": started["port"],
                "status": started["status"],
            }

        # Reported as engine_start so cards show the usual starting state throughout.
        return self._create_operation(
            "engine_start",
            args,
            generation=generation,
            summary=f"Restart engine: {engine} with {', '.join(str(n) for n in names)}",
            details=self._details_from_lines(
                [
                    f"Instance: {instance_id}",
                    f"Runtime: {runtime_id} ({runtime_manifest.get('backend')})",
                    f"Models: {', '.join(str(mid) for mid in model_ids)}",
                    "Action: stop this instance and start it again.",
                ]
            ),
            resource_ids={"runtime_id": runtime_id, "model_ids": model_ids, "instance_id": instance_id},
            digest_payload={"instance_id": instance_id, "action": "restart"},
            execute=execute,
            skip_approval=skip_approval,
        )

    def _check_lock_free(self, lock_path: Path) -> None:
        if not lock_path.exists():
            return
        lock = FileLock(lock_path)
        lock.acquire(timeout=0)
        lock.release()

    def _check_resource_free(self, resource_id: str, kind: str, target_id: str, label: str) -> None:
        refs = self.supervisor.references_for(resource_id)
        if refs:
            raise StoreError("RESOURCE_BUSY", f"{label} is in use by running instance {refs[0]}")
        if self.downloads.active_for(kind, target_id) is not None:
            raise StoreError("RESOURCE_BUSY", f"{label} has an active download")

    # Action dispatch ------------------------------------------------------------
    def execute_action(self, name: str, args: dict) -> dict:
        if name not in ACTION_NAMES:
            raise ApiError("NOT_FOUND", "unknown action")
        if args is None:
            args = {}
        if not isinstance(args, dict):
            raise StoreError("INVALID_ARGUMENTS", "request body must be a JSON object")
        try:
            if name == "state":
                _check_fields(args, set(), set(), "state")
                return self.state()
            method = getattr(self, name)
            if name in UI_SKIP_APPROVAL:
                return method(args, skip_approval=True)
            return method(args)
        except HostApiError as exc:
            raise ApiError(exc.code or "SERVICE_FAILED", exc.message or "host API error") from None
        except StoreError as exc:
            raise ApiError(exc.code, sanitize_error(exc.message, self.store.root)) from None
