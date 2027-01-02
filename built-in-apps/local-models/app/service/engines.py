"""Inference engine adapters and instance lifecycle management."""

from __future__ import annotations

import http.client
import json
import os
import re
import socket
import threading
import time
import urllib.parse
import uuid
from pathlib import Path

from models import (
    HOST_TTS_ENGINES,
    LVDOU_TTS_ENGINE,
    LVDOU_TTS_FAMILY,
    MILI_TTS_ENGINE,
    MILI_TTS_FAMILY,
    MILI_TTS_VOICES,
    MODEL_MODES,
    ONNX_ENGINE,
    SENSEVOICE_FAMILY,
    ZHIMA_TTS_ENGINE,
    ZHIMA_TTS_FAMILY,
)
from net import HostApiError
from processes import ProcessTree, read_tail, sanitize_log
from store import (
    AppStore,
    ResourceBusy,
    StoreError,
    atomic_write_json,
    now_iso,
    read_json,
    safe_join,
    safe_relative,
    sanitize_error,
    validate_id,
)

SHARD_RE = re.compile(r"-(\d{5})-of-(\d{5})\.gguf$", re.I)


class Instance:
    def __init__(self, *, instance_id, runtime_id, engine, backend, model_ids, model_names, port, instance_dir, log_path):
        self.id = instance_id
        self.runtime_id = runtime_id
        self.engine = engine
        self.backend = backend
        self.model_ids = list(model_ids)
        self.model_names = list(model_names)
        self.port = port
        self.instance_dir = instance_dir
        self.log_path = log_path
        self.status = "starting"
        self.error = None
        self.created_at = now_iso()
        self.started_at = now_iso()
        self.ready_at = None
        self.stopped_at = None
        self.addresses: dict[str, str] = {}
        self.load_mode = "eager"
        self.registered = True
        self.loaded = False
        self.proc = None
        self.thread = None
        self.stop_event = threading.Event()
        self.state_lock = threading.Lock()

    def metadata(self) -> dict:
        return {
            "id": self.id,
            "runtime_id": self.runtime_id,
            "engine": self.engine,
            "backend": self.backend,
            "model_ids": self.model_ids,
            "model_names": self.model_names,
            "port": self.port,
            "status": self.status,
            "error": self.error,
            "created_at": self.created_at,
            "started_at": self.started_at,
            "ready_at": self.ready_at,
            "stopped_at": self.stopped_at,
            "addresses": self.addresses,
            "load_mode": self.load_mode,
            "registered": self.registered,
            "loaded": self.loaded,
        }


def _free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def validate_port(port) -> tuple[int, bool]:
    if port is None:
        return 0, False
    if isinstance(port, bool) or not isinstance(port, int) or port < 1024 or port > 65535:
        raise StoreError("INVALID_ARGUMENTS", "port must be an integer between 1024 and 65535")
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        try:
            sock.bind(("127.0.0.1", port))
        except OSError:
            raise StoreError("PORT_IN_USE", f"port {port} is already in use on 127.0.0.1") from None
    return port, True


def check_port_available(port: int) -> bool:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        try:
            sock.bind(("127.0.0.1", port))
            return True
        except OSError:
            return False


def _resolve_runtime_exe(store: AppStore, runtime_id: str, manifest: dict) -> Path:
    bin_dir = store.runtime_bin_dir(runtime_id)
    entry = manifest.get("entry")
    exe = safe_join(bin_dir, entry, "runtime entry")
    if not exe.is_file():
        raise StoreError("NOT_FOUND", "runtime executable is missing")
    return exe


def _model_file(store: AppStore, model_id: str, manifest: dict, role: str) -> list[dict]:
    return [f for f in manifest.get("files", []) if f.get("role") == role]


def _model_path(store: AppStore, model_id: str, entry: dict) -> Path:
    base = store.model_files_dir(model_id)
    path = safe_join(base, entry["path"], "model file")
    if not path.is_file():
        raise StoreError("NOT_FOUND", "model file is missing")
    return path


def _llama_main_entry(manifest: dict) -> dict:
    mains = [f for f in manifest.get("files", []) if f.get("role") == "main"]
    if not mains:
        raise StoreError("MODEL_INCOMPATIBLE", "llama.cpp model has no main GGUF")
    if len(mains) == 1:
        return mains[0]
    shards = []
    for entry in mains:
        name = Path(entry["path"]).name
        match = SHARD_RE.search(name)
        if not match:
            raise StoreError("MODEL_INCOMPATIBLE", "multiple main GGUF files must be a numbered shard set")
        shards.append((int(match.group(1)), int(match.group(2)), entry))
    shards.sort()
    if shards[0][0] != 1 or any(index != pos + 1 for pos, (index, _total, _entry) in enumerate(shards)):
        raise StoreError("MODEL_INCOMPATIBLE", "GGUF shard set is incomplete")
    totals = {total for _index, total, _entry in shards}
    if len(totals) != 1 or shards[0][1] != len(shards):
        raise StoreError("MODEL_INCOMPATIBLE", "GGUF shard set is incomplete")
    return shards[0][2]


def build_llama_command(store: AppStore, runtime_id: str, runtime_manifest: dict, model_id: str, model_manifest: dict, port: int) -> list[str]:
    if model_manifest.get("engine") != "llama.cpp":
        raise StoreError("MODEL_INCOMPATIBLE", "model is not a llama.cpp model")
    mode = model_manifest.get("mode")
    if mode not in MODEL_MODES["llama.cpp"]:
        raise StoreError("MODEL_INCOMPATIBLE", "unsupported llama.cpp mode")
    exe = _resolve_runtime_exe(store, runtime_id, runtime_manifest)
    main = _llama_main_entry(model_manifest)
    main_path = _model_path(store, model_id, main)
    args = [
        str(exe),
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
        "-m",
        str(main_path),
        "--alias",
        model_id,
    ]
    if mode == "vision":
        mmproj = _model_file(store, model_id, model_manifest, "mmproj")
        if not mmproj:
            raise StoreError("MODEL_INCOMPATIBLE", "vision mode requires an mmproj file")
        args.extend(["--mmproj", str(_model_path(store, model_id, mmproj[0]))])
    elif mode == "embedding":
        args.append("--embedding")
    elif mode == "rerank":
        args.append("--reranking")
    return args


def build_audio_command(
    store: AppStore,
    runtime_id: str,
    runtime_manifest: dict,
    models: list[tuple[str, dict]],
    port: int,
    instance_dir: Path,
) -> tuple[list[str], dict]:
    if not models:
        raise StoreError("MODEL_INCOMPATIBLE", "audio.cpp requires at least one model")
    exe = _resolve_runtime_exe(store, runtime_id, runtime_manifest)
    config_models = []
    for model_id, manifest in models:
        if manifest.get("engine") != "audio.cpp":
            raise StoreError("MODEL_INCOMPATIBLE", "model is not an audio.cpp model")
        main = _model_file(store, model_id, manifest, "main")
        if len(main) != 1:
            raise StoreError("MODEL_INCOMPATIBLE", "audio.cpp model needs one main file")
        main_path = _model_path(store, model_id, main[0])
        relative = os.path.relpath(main_path, instance_dir).replace("\\", "/")
        config_models.append(
            {
                "id": model_id,
                "family": manifest.get("family") or "generic",
                "task": manifest.get("task") or manifest.get("mode"),
                "path": relative,
            }
        )
    config = {
        "host": "127.0.0.1",
        "port": port,
        "backend": runtime_manifest.get("backend") or "cuda",
        "lazy_load": True,
        "models": config_models,
    }
    atomic_write_json(instance_dir / "server.json", config)
    return [str(exe), "--config", "server.json", "--no-ui"], config


def build_sd_command(store: AppStore, runtime_id: str, runtime_manifest: dict, model_id: str, model_manifest: dict, port: int) -> list[str]:
    if model_manifest.get("engine") != "stable-diffusion.cpp":
        raise StoreError("MODEL_INCOMPATIBLE", "model is not a stable-diffusion.cpp model")
    exe = _resolve_runtime_exe(store, runtime_id, runtime_manifest)
    files = model_manifest.get("files", [])
    checkpoints = [f for f in files if f.get("role") == "checkpoint"]
    diffusion = [f for f in files if f.get("role") == "diffusion_model"]
    model_dir = store.model_dir(model_id)
    args = [
        str(exe),
        "--listen-ip",
        "127.0.0.1",
        "--listen-port",
        str(port),
        "--model-dir",
        str(model_dir),
    ]
    if checkpoints:
        args.extend(["--model", str(_model_path(store, model_id, checkpoints[0]))])
    elif diffusion:
        args.extend(["--diffusion-model", str(_model_path(store, model_id, diffusion[0]))])
        vae = [f for f in files if f.get("role") == "vae"]
        if not vae:
            raise StoreError("MODEL_INCOMPATIBLE", "diffusion model requires a vae file")
        args.extend(["--vae", str(_model_path(store, model_id, vae[0]))])
        llm = [f for f in files if f.get("role") == "llm"]
        if llm:
            args.extend(["--llm", str(_model_path(store, model_id, llm[0]))])
        clip = [f for f in files if f.get("role") in ("clip", "text_encoder")]
        if clip:
            args.extend(["--clip_l", str(_model_path(store, model_id, clip[0]))])
    else:
        raise StoreError("MODEL_INCOMPATIBLE", "image model has no checkpoint or diffusion_model")
    return args


def parse_sd_capabilities(payload) -> list[str]:
    allowed = ["/sdcpp/v1", "/v1", "/sdapi/v1"]
    if isinstance(payload, dict):
        explicit = payload.get("endpoints") or payload.get("prefixes") or payload.get("supported")
        if isinstance(explicit, list):
            found = []
            for item in explicit:
                value = str(item).strip().lower()
                for prefix in allowed:
                    if value == prefix.lower() or value.rstrip("/") == prefix.lower().rstrip("/"):
                        if prefix not in found:
                            found.append(prefix)
            return found or ["/sdcpp/v1"]
        found = []
        for key, value in payload.items():
            if value is False:
                continue
            lower = str(key).lower()
            if "sdapi" in lower and "/sdapi/v1" not in found:
                found.append("/sdapi/v1")
            if ("sdcpp" in lower or lower == "v1") and "/sdcpp/v1" not in found:
                found.append("/sdcpp/v1")
            if lower == "openai" and "/v1" not in found:
                found.append("/v1")
        if found:
            return [p for p in allowed if p in found]
    text = json.dumps(payload, ensure_ascii=False).lower() if not isinstance(payload, str) else payload.lower()
    found = []
    for prefix in allowed:
        token = prefix.strip("/").lower()
        if token in text:
            found.append(prefix)
    if "/v1" not in found and re.search(r"(?<![a-z0-9])v1(?![a-z0-9])", text):
        found.insert(0, "/v1")
    # Always keep deterministic order and at least the native prefix.
    ordered = [p for p in allowed if p in found]
    return ordered or ["/sdcpp/v1"]


def _file_name(path: str) -> str:
    return str(path or "").replace("\\", "/").rsplit("/", 1)[-1].lower()


def sensevoice_host_files(store: AppStore, model_id: str, manifest: dict) -> dict:
    if (manifest.get("family") or "") != SENSEVOICE_FAMILY:
        raise StoreError("MODEL_INCOMPATIBLE", "onnxruntime v1 only loads family sensevoice")
    files = manifest.get("files") if isinstance(manifest.get("files"), list) else []
    main = [item for item in files if item.get("role") == "main"]
    tokens = [item for item in files if item.get("role") == "tokenizer"]
    configs = [item for item in files if item.get("role") == "config"]
    others = [item for item in files if item.get("role") == "other"]
    vads = [item for item in files if item.get("role") == "vad"]
    if len(main) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs one main ONNX graph")
    if len(tokens) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs tokens.json")
    cmvn = [item for item in others if _file_name(item.get("path")) == "am.mvn"]
    if len(cmvn) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs am.mvn")
    if len(vads) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "SenseVoice model needs one Silero VAD ONNX file")
    payload = {
        "main": str(_model_path(store, model_id, main[0])),
        "tokens": str(_model_path(store, model_id, tokens[0])),
        "cmvn": str(_model_path(store, model_id, cmvn[0])),
        "vad": str(_model_path(store, model_id, vads[0])),
    }
    if configs:
        payload["config"] = str(_model_path(store, model_id, configs[0]))
    bpe = [item for item in others if _file_name(item.get("path")).endswith(".bpe.model")]
    if bpe:
        payload["bpe"] = str(_model_path(store, model_id, bpe[0]))
    return payload


def mili_tts_host_files(store: AppStore, model_id: str, manifest: dict) -> dict:
    if (manifest.get("family") or "") != MILI_TTS_FAMILY:
        raise StoreError("MODEL_INCOMPATIBLE", "mili-tts requires family mili")
    files = manifest.get("files") if isinstance(manifest.get("files"), list) else []
    mains = [item for item in files if item.get("role") == "main"]
    yomis = [item for item in files if item.get("role") == "yomi"]
    voices = [item for item in files if item.get("role") == "voice"]
    if len(mains) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs one main GGUF trunk")
    if len(yomis) != 1:
        raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs one yomi GGUF")
    payload = {
        "trunk": str(_model_path(store, model_id, mains[0])),
        "yomi": str(_model_path(store, model_id, yomis[0])),
    }
    found = {}
    for item in voices:
        name = _file_name(item.get("path"))
        for voice in MILI_TTS_VOICES:
            if voice in name:
                found[voice] = str(_model_path(store, model_id, item))
    if set(found) != set(MILI_TTS_VOICES):
        raise StoreError("MODEL_INCOMPATIBLE", "mili-tts needs suqing, linxi, and luchuan voice adapters")
    payload.update(found)
    return payload


def bean_tts_host_files(store: AppStore, model_id: str, manifest: dict) -> dict:
    engine = manifest.get("engine")
    family = manifest.get("family") or ""
    if engine == ZHIMA_TTS_ENGINE and family != ZHIMA_TTS_FAMILY:
        raise StoreError("MODEL_INCOMPATIBLE", "zhima-tts requires family zhima")
    if engine == LVDOU_TTS_ENGINE and family != LVDOU_TTS_FAMILY:
        raise StoreError("MODEL_INCOMPATIBLE", "lvdou-tts requires family lvdou")
    files = manifest.get("files") if isinstance(manifest.get("files"), list) else []

    def one(role: str) -> dict:
        items = [item for item in files if item.get("role") == role]
        if len(items) != 1:
            raise StoreError("MODEL_INCOMPATIBLE", f"{engine} needs one {role} file")
        return items[0]

    return {
        "ttsWasm": str(_model_path(store, model_id, one("wasm"))),
        "g2pWasm": str(_model_path(store, model_id, one("g2p_wasm"))),
        "g2p": str(_model_path(store, model_id, one("g2p"))),
        "voice": str(_model_path(store, model_id, one("main"))),
    }


def _host_asr_url(host_api) -> str:
    if host_api is None:
        raise StoreError("SERVICE_FAILED", "host API is not configured")
    getter = getattr(host_api, "asr_url", None)
    if callable(getter):
        try:
            return str(getter())
        except HostApiError as exc:
            raise StoreError(exc.code or "SERVICE_FAILED", exc.message or "host API is not configured") from None
    host = getattr(host_api, "host", None)
    port = getattr(host_api, "port", None)
    if host and port:
        return f"http://{host}:{port}/api/asr"
    raise StoreError("SERVICE_FAILED", "host API is not configured")


def _host_tts_url(host_api) -> str:
    if host_api is None:
        raise StoreError("SERVICE_FAILED", "host API is not configured")
    getter = getattr(host_api, "tts_url", None)
    if callable(getter):
        try:
            return str(getter())
        except HostApiError as exc:
            raise StoreError(exc.code or "SERVICE_FAILED", exc.message or "host API is not configured") from None
    host = getattr(host_api, "host", None)
    port = getattr(host_api, "port", None)
    if host and port:
        return f"http://{host}:{port}/api/tts"
    raise StoreError("SERVICE_FAILED", "host API is not configured")


class EngineSupervisor:
    def __init__(self, store: AppStore, process_factory=ProcessTree, http_get=None, start_timeout: float = 300.0, probe_interval: float = 0.2, host_api=None):
        self.store = store
        self.process_factory = process_factory
        self.http_get = http_get or self._default_http_get
        self.start_timeout = float(start_timeout)
        self.probe_interval = float(probe_interval)
        self.host_api = host_api
        self._lock = threading.RLock()
        self.instances: dict[str, Instance] = {}
        self._load_existing()

    # Existing metadata from previous service process: never claim a live PID.
    def _load_existing(self) -> None:
        runtime_root = self.store.runtime_dir
        if not runtime_root.is_dir():
            return
        for runtime_dir in runtime_root.iterdir():
            if not runtime_dir.is_dir():
                continue
            instances_dir = runtime_dir / "instances"
            if not instances_dir.is_dir():
                continue
            for child in instances_dir.iterdir():
                if not child.is_dir():
                    continue
                meta_path = child / "instance.json"
                if not meta_path.is_file():
                    continue
                try:
                    meta = read_json(meta_path)
                except (OSError, ValueError):
                    continue
                if not isinstance(meta, dict):
                    continue
                instance_id = meta.get("id")
                if not isinstance(instance_id, str) or not instance_id:
                    continue
                runtime_id = runtime_dir.name
                engine = meta.get("engine") or ""
                backend = meta.get("backend") or "cuda"
                try:
                    instance = Instance(
                        instance_id=instance_id,
                        runtime_id=runtime_id,
                        engine=engine,
                        backend=backend,
                        model_ids=meta.get("model_ids") if isinstance(meta.get("model_ids"), list) else [],
                        model_names=meta.get("model_names") if isinstance(meta.get("model_names"), list) else [],
                        port=int(meta.get("port") or 0),
                        instance_dir=child,
                        log_path=child / "engine.log",
                    )
                except Exception:
                    continue
                instance.status = "stopped"
                instance.error = None
                instance.addresses = {}
                instance.load_mode = meta.get("load_mode") or "eager"
                instance.loaded = False
                instance.created_at = meta.get("created_at") or instance.created_at
                instance.stopped_at = meta.get("stopped_at") or now_iso()
                self.instances[instance_id] = instance
                self._persist(instance)

    def _persist(self, instance: Instance) -> None:
        try:
            atomic_write_json(instance.instance_dir / "instance.json", instance.metadata())
        except OSError:
            pass

    def _default_http_get(self, port: int, path: str):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=1.5)
        try:
            connection.request("GET", path, headers={"Accept": "application/json"})
            response = connection.getresponse()
            body = response.read(128 * 1024)
            return response.status, body
        except (OSError, http.client.HTTPException):
            return None, b""
        finally:
            try:
                connection.close()
            except Exception:
                pass

    def snapshot(self, instance_id: str | None = None):
        with self._lock:
            items = list(self.instances.values())
            if instance_id is not None:
                instance = self.instances.get(instance_id)
                if instance is None:
                    raise StoreError("NOT_FOUND", "engine instance not found")
                items = [instance]
            result = [self._snapshot_instance(item) for item in sorted(items, key=lambda i: i.created_at)]
            if instance_id is not None:
                return result[0]
            return result

    def _snapshot_instance(self, instance: Instance) -> dict:
        address = ""
        if instance.status == "ready":
            for key in ("openai", "sdcpp", "primary"):
                if instance.addresses.get(key):
                    address = instance.addresses[key]
                    break
            if not address and instance.addresses:
                address = next(iter(instance.addresses.values()))
        models = []
        for index, model_id in enumerate(instance.model_ids):
            name = instance.model_names[index] if index < len(instance.model_names) else model_id
            models.append(
                {
                    "id": model_id,
                    "name": name,
                    "load_mode": instance.load_mode,
                    "registered": instance.registered,
                    "loaded": instance.loaded,
                }
            )
        log_tail = sanitize_log(read_tail(instance.log_path), self.store.root)
        return {
            "id": instance.id,
            "instance_id": instance.id,
            "name": " / ".join(instance.model_names) or instance.runtime_id,
            "engine": instance.engine,
            "backend": instance.backend,
            "runtime_id": instance.runtime_id,
            "model_ids": list(instance.model_ids),
            "models": models,
            "status": instance.status,
            "state": instance.status,
            "port": instance.port,
            "address": address,
            "base_url": address,
            "addresses": dict(instance.addresses),
            "load_mode": instance.load_mode,
            "registered": instance.registered,
            "loaded": instance.loaded,
            "error": instance.error,
            "log_tail": log_tail,
            "created_at": instance.created_at,
            "started_at": instance.started_at,
            "ready_at": instance.ready_at,
            "stopped_at": instance.stopped_at,
        }

    def references_for(self, resource_id: str) -> list[str]:
        with self._lock:
            return sorted(
                inst.id
                for inst in self.instances.values()
                if inst.status in ("starting", "ready", "stopping")
                and (inst.runtime_id == resource_id or resource_id in inst.model_ids)
            )

    def occupied_instances(self) -> dict[str, list[str]]:
        result: dict[str, list[str]] = {}
        with self._lock:
            for inst in self.instances.values():
                if inst.status not in ("starting", "ready", "stopping"):
                    continue
                for resource in [inst.runtime_id, *inst.model_ids]:
                    result.setdefault(resource, []).append(inst.id)
        return result

    def start_instance(self, runtime_id: str, model_ids: list[str], port=None) -> dict:
        validate_id(runtime_id, "runtime id")
        if not isinstance(model_ids, list) or not model_ids or len(model_ids) > 16:
            raise StoreError("INVALID_ARGUMENTS", "model_ids must be a non-empty array")
        for model_id in model_ids:
            validate_id(model_id, "model id")
        if len(set(model_ids)) != len(model_ids):
            raise StoreError("INVALID_ARGUMENTS", "model_ids must not contain duplicates")
        explicit_port, has_explicit = validate_port(port)
        locks = []
        try:
            # Coordinate with cross-process mutations (download/delete): lock
            # runtime + models in stable path order only while setting up.
            lock_paths = [self.store.runtime_dir_for(runtime_id) / ".lock"]
            lock_paths.extend(self.store.model_dir(mid) / ".lock" for mid in model_ids)
            for path in sorted(lock_paths, key=str):
                from store import FileLock

                lock = FileLock(path)
                lock.acquire(timeout=0)
                locks.append(lock)
            runtime_manifest = self.store.read_runtime_manifest(runtime_id)
            model_manifests = []
            for model_id in model_ids:
                manifest = self.store.read_model_manifest(model_id)
                if manifest.get("engine") != runtime_manifest.get("engine"):
                    raise StoreError("MODEL_INCOMPATIBLE", "model engine does not match runtime engine")
                model_manifests.append((model_id, manifest))
            engine = runtime_manifest.get("engine")
            if engine not in MODEL_MODES:
                raise StoreError("MODEL_INCOMPATIBLE", "unsupported runtime engine")
            if engine == "llama.cpp" and len(model_ids) != 1:
                raise StoreError("MODEL_INCOMPATIBLE", "llama.cpp serves one model per instance")
            if engine == "stable-diffusion.cpp" and len(model_ids) != 1:
                raise StoreError("MODEL_INCOMPATIBLE", "stable-diffusion.cpp serves one model per instance")
            if engine in (ONNX_ENGINE,) + HOST_TTS_ENGINES and len(model_ids) != 1:
                raise StoreError("MODEL_INCOMPATIBLE", f"{engine} serves one model per instance")
            for _mid, manifest in model_manifests:
                if manifest.get("mode") not in MODEL_MODES[engine]:
                    raise StoreError("MODEL_INCOMPATIBLE", "model mode is not supported by the runtime engine")
            if engine == ONNX_ENGINE:
                if has_explicit:
                    raise StoreError("INVALID_ARGUMENTS", "onnxruntime uses the host /api/asr endpoint and does not take a port")
                asr_url = _host_asr_url(self.host_api)
                parsed = urllib.parse.urlsplit(asr_url)
                final_port = int(parsed.port or 0)
            elif engine in HOST_TTS_ENGINES:
                if has_explicit:
                    raise StoreError("INVALID_ARGUMENTS", f"{engine} uses the host /api/tts endpoint and does not take a port")
                tts_url = _host_tts_url(self.host_api)
                parsed = urllib.parse.urlsplit(tts_url)
                final_port = int(parsed.port or 0)
            elif has_explicit:
                final_port = explicit_port
            else:
                final_port = _free_port()
            instance_id = "eng-" + uuid.uuid4().hex[:12]
            runtime_dir = self.store.runtime_dir_for(runtime_id)
            instance_dir = runtime_dir / "instances" / instance_id
            instance_dir.mkdir(parents=True, exist_ok=True)
            log_path = instance_dir / "engine.log"
            names = [manifest.get("name") or mid for mid, manifest in model_manifests]
            instance = Instance(
                instance_id=instance_id,
                runtime_id=runtime_id,
                engine=engine,
                backend=runtime_manifest.get("backend") or "cuda",
                model_ids=model_ids,
                model_names=names,
                port=final_port,
                instance_dir=instance_dir,
                log_path=log_path,
            )
            if engine in (ONNX_ENGINE,) + HOST_TTS_ENGINES:
                if self.host_api is None:
                    raise StoreError("SERVICE_FAILED", "host API is not configured")
                # Validate files before the instance is visible so a bad catalog
                # never shows 启动中. Host load itself can take tens of seconds;
                # register starting first so the UI and chat auto-ensure see it.
                if engine == ONNX_ENGINE:
                    files = sensevoice_host_files(self.store, model_ids[0], model_manifests[0][1])
                    load_body = {
                        "modelId": model_ids[0],
                        "family": SENSEVOICE_FAMILY,
                        "mode": "asr",
                        "files": files,
                    }
                    addresses = {"asr": asr_url, "primary": asr_url}
                elif engine == MILI_TTS_ENGINE:
                    files = mili_tts_host_files(self.store, model_ids[0], model_manifests[0][1])
                    load_body = {"modelId": model_ids[0], "engine": engine, "files": files}
                    addresses = {"tts": tts_url, "primary": tts_url}
                else:
                    files = bean_tts_host_files(self.store, model_ids[0], model_manifests[0][1])
                    load_body = {"modelId": model_ids[0], "engine": engine, "files": files}
                    addresses = {"tts": tts_url, "primary": tts_url}
                instance.load_mode = "eager"
                instance.loaded = False
                instance.status = "starting"
                instance.proc = None
                with self._lock:
                    self.instances[instance_id] = instance
                self._persist(instance)
                try:
                    if engine == ONNX_ENGINE:
                        self.host_api.onnx_load(load_body)
                    else:
                        self.host_api.tts_load(load_body)
                except HostApiError as exc:
                    self._fail_instance(instance, exc.code or "SERVICE_FAILED", exc.message or "host load failed")
                    raise StoreError(exc.code or "SERVICE_FAILED", exc.message or "host load failed") from None
                except AttributeError:
                    self._fail_instance(instance, "SERVICE_FAILED", "host API cannot load this engine")
                    raise StoreError("SERVICE_FAILED", "host API cannot load this engine") from None
                with instance.state_lock:
                    instance.loaded = True
                    instance.status = "ready"
                    instance.ready_at = now_iso()
                    instance.addresses = addresses
                self._persist(instance)
                thread = threading.Thread(
                    target=self._monitor_host_session,
                    args=(instance,),
                    name=f"local-models-{instance_id}",
                    daemon=True,
                )
                instance.thread = thread
                thread.start()
                return self._snapshot_instance(instance)
            if engine == "llama.cpp":
                command = build_llama_command(
                    self.store, runtime_id, runtime_manifest, model_ids[0], model_manifests[0][1], final_port
                )
                instance.load_mode = "eager"
            elif engine == "audio.cpp":
                command, _config = build_audio_command(
                    self.store, runtime_id, runtime_manifest, model_manifests, final_port, instance_dir
                )
                instance.load_mode = "lazy"
                instance.loaded = False
            else:
                command = build_sd_command(
                    self.store, runtime_id, runtime_manifest, model_ids[0], model_manifests[0][1], final_port
                )
                instance.load_mode = "eager"
            try:
                proc = self.process_factory(command, instance_dir, None, log_path)
                proc.start()
            except StoreError:
                raise
            except OSError as exc:
                raise StoreError("PROCESS_EXITED", f"engine process could not start: {type(exc).__name__}") from None
            instance.proc = proc
            with self._lock:
                self.instances[instance_id] = instance
            self._persist(instance)
            thread = threading.Thread(
                target=self._monitor,
                args=(instance, runtime_id, runtime_manifest, model_ids, model_manifests),
                name=f"local-models-{instance_id}",
                daemon=True,
            )
            instance.thread = thread
            thread.start()
            return self._snapshot_instance(instance)
        finally:
            for lock in locks:
                lock.release()

    def _monitor(self, instance: Instance, runtime_id: str, runtime_manifest: dict, model_ids: list[str], model_manifests: list[tuple[str, dict]]) -> None:
        ready = False
        deadline = time.monotonic() + self.start_timeout
        error = None
        try:
            while not instance.stop_event.is_set():
                proc = instance.proc
                if proc is None or not proc.is_alive():
                    code = proc.poll() if proc is not None else -1
                    error = {"code": "PROCESS_EXITED", "message": f"engine exited before becoming ready (exit {code})"}
                    break
                if time.monotonic() >= deadline:
                    error = {"code": "START_TIMEOUT", "message": f"engine did not become ready within {int(self.start_timeout)} seconds"}
                    break
                try:
                    ok, info = self._probe(instance, runtime_manifest, model_ids, model_manifests)
                except EngineProbeFailure as exc:
                    error = {"code": exc.code, "message": exc.message}
                    break
                if ok:
                    # The process must still be the same live process (no port hijack).
                    if proc.is_alive() and proc.poll() is None:
                        with instance.state_lock:
                            instance.status = "ready"
                            instance.ready_at = now_iso()
                            instance.addresses = info.get("addresses", {})
                            instance.load_mode = info.get("load_mode", instance.load_mode)
                            instance.loaded = bool(info.get("loaded", instance.load_mode == "eager"))
                        self._persist(instance)
                        ready = True
                        break
                instance.stop_event.wait(self.probe_interval)
            if ready:
                # Keep watching for an unexpected exit while ready.
                while not instance.stop_event.is_set():
                    proc = instance.proc
                    if proc is None or not proc.is_alive():
                        code = proc.poll() if proc is not None else -1
                        with instance.state_lock:
                            if instance.status == "ready":
                                instance.status = "failed"
                                instance.error = {"code": "PROCESS_EXITED", "message": f"engine exited (exit {code})"}
                                instance.addresses = {}
                                instance.stopped_at = now_iso()
                                self._persist(instance)
                        return
                    instance.stop_event.wait(0.2)
                return
            if instance.stop_event.is_set():
                return
            if error is not None:
                try:
                    if instance.proc is not None:
                        instance.proc.terminate()
                except Exception:
                    pass
                with instance.state_lock:
                    if instance.status != "stopping":
                        instance.status = "failed"
                        instance.error = error
                        instance.addresses = {}
                        instance.loaded = False
                        instance.stopped_at = now_iso()
                self._persist(instance)
        except Exception as exc:  # noqa: BLE001 - never leave a zombie engine
            try:
                if instance.proc is not None:
                    instance.proc.terminate()
            except Exception:
                pass
            with instance.state_lock:
                if instance.status not in ("stopping", "stopped"):
                    instance.status = "failed"
                    instance.error = {"code": "PROCESS_EXITED", "message": sanitize_error(type(exc).__name__, self.store.root)}
                    instance.addresses = {}
                    instance.stopped_at = now_iso()
            self._persist(instance)

    def _probe(self, instance: Instance, runtime_manifest: dict, model_ids: list[str], model_manifests: list[tuple[str, dict]]):
        port = instance.port
        base = f"http://127.0.0.1:{port}"
        engine = instance.engine
        if engine == "llama.cpp":
            status, body = self.http_get(port, "/health")
            if status is None:
                return False, {}
            if status == 503:
                return False, {}
            if status != 200:
                return False, {}
            status2, body2 = self.http_get(port, "/v1/models")
            if status2 != 200:
                return False, {}
            try:
                payload = json.loads(body2.decode("utf-8"))
                ids = [str(item.get("id")) for item in payload.get("data", []) if isinstance(item, dict)]
            except Exception:
                raise EngineProbeFailure("MODEL_INCOMPATIBLE", "engine model list is not valid JSON")
            if model_ids[0] not in ids:
                raise EngineProbeFailure("MODEL_INCOMPATIBLE", "engine did not register the requested model alias")
            return True, {"addresses": {"openai": base + "/v1"}, "load_mode": "eager", "loaded": True}
        if engine == "audio.cpp":
            status, _body = self.http_get(port, "/health")
            if status is None or status == 503:
                return False, {}
            if status != 200:
                return False, {}
            status2, body2 = self.http_get(port, "/v1/models")
            if status2 != 200:
                return False, {}
            try:
                payload = json.loads(body2.decode("utf-8"))
                ids = [str(item.get("id")) for item in payload.get("data", []) if isinstance(item, dict)]
            except Exception:
                raise EngineProbeFailure("MODEL_INCOMPATIBLE", "engine model list is not valid JSON")
            missing = [mid for mid in model_ids if mid not in ids]
            if missing:
                return False, {}
            return True, {
                "addresses": {"openai": base + "/v1"},
                "load_mode": "lazy",
                "loaded": False,
            }
        if engine == "stable-diffusion.cpp":
            status, body = self.http_get(port, "/sdcpp/v1/capabilities")
            if status is None or status == 503:
                return False, {}
            if status != 200:
                return False, {}
            try:
                payload = json.loads(body.decode("utf-8")) if body else {}
            except Exception:
                raise EngineProbeFailure("MODEL_INCOMPATIBLE", "engine capabilities response is not valid JSON")
            prefixes = parse_sd_capabilities(payload)
            addresses = {}
            for prefix in prefixes:
                key = prefix.strip("/").replace("/", "_")
                if prefix == "/sdcpp/v1":
                    key = "sdcpp"
                elif prefix == "/sdapi/v1":
                    key = "sdapi"
                elif prefix == "/v1":
                    key = "openai"
                addresses[key] = base + prefix
            return True, {"addresses": addresses, "load_mode": "eager", "loaded": True}
        raise EngineProbeFailure("MODEL_INCOMPATIBLE", "unsupported engine")

    def _fail_instance(self, instance: Instance, code: str, message: str) -> None:
        with instance.state_lock:
            if instance.status in ("stopped", "failed"):
                return
            instance.status = "failed"
            instance.error = {"code": code, "message": message}
            instance.addresses = {}
            instance.loaded = False
            instance.stopped_at = now_iso()
        self._persist(instance)

    def _monitor_host_session(self, instance: Instance) -> None:
        while not instance.stop_event.is_set():
            instance.stop_event.wait(0.5)

    def _unload_onnx_session(self, instance: Instance) -> None:
        if self.host_api is None:
            return
        for model_id in instance.model_ids:
            try:
                if instance.engine == ONNX_ENGINE:
                    self.host_api.onnx_unload({"modelId": model_id})
                elif instance.engine in HOST_TTS_ENGINES:
                    self.host_api.tts_unload({"modelId": model_id})
            except (HostApiError, AttributeError, TypeError):
                pass

    def stop_instance(self, instance_id: str) -> dict:
        if not isinstance(instance_id, str) or instance_id not in self.instances:
            raise StoreError("NOT_FOUND", "engine instance not found")
        with self._lock:
            instance = self.instances[instance_id]
        with instance.state_lock:
            if instance.status in ("stopped", "failed"):
                return self._snapshot_instance(instance)
            instance.status = "stopping"
            instance.addresses = {}
            instance.loaded = False
        instance.stop_event.set()
        self._persist(instance)
        self._unload_onnx_session(instance)
        proc = instance.proc
        if proc is not None:
            try:
                proc.terminate()
            except Exception:
                pass
        thread = instance.thread
        if thread is not None and thread is not threading.current_thread():
            thread.join(timeout=5.0)
        if proc is not None and getattr(proc, "is_alive", lambda: False)():
            try:
                proc.terminate()
            except Exception:
                pass
        with instance.state_lock:
            if instance.status != "failed":
                instance.status = "stopped"
                instance.error = None
            instance.stopped_at = now_iso()
            instance.addresses = {}
            instance.loaded = False
        self._persist(instance)
        return self._snapshot_instance(instance)

    def forget_runtime(self, runtime_id: str) -> None:
        with self._lock:
            if self.references_for(runtime_id):
                raise ResourceBusy("runtime still has running instances")
            stale = [
                instance_id
                for instance_id, instance in self.instances.items()
                if instance.runtime_id == runtime_id
            ]
            for instance_id in stale:
                self.instances.pop(instance_id, None)

    def stop_all(self) -> None:
        with self._lock:
            ids = list(self.instances.keys())
        for instance_id in ids:
            try:
                instance = self.instances[instance_id]
                if instance.status in ("starting", "ready", "stopping"):
                    self.stop_instance(instance_id)
            except Exception:
                pass


class EngineProbeFailure(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message
