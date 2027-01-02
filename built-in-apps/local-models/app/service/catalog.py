"""Bundled Local Models catalog: one JSON file per preset."""

from __future__ import annotations

import json
import re
from pathlib import Path

from models import MODEL_MODES, SOURCES, download_url, validate_model_spec
from store import StoreError

CATALOG_DIR = Path(__file__).resolve().parent.parent / "catalog"
CATALOG_ID_RE = re.compile(r"^[a-z][a-z0-9-]{0,62}$")

_CACHE: tuple[tuple[tuple[str, float], ...], list[dict]] | None = None


def _catalog_dir(path: Path | None = None) -> Path:
    return Path(path) if path is not None else CATALOG_DIR


def _catalog_files(directory: Path) -> list[Path]:
    if not directory.is_dir():
        raise StoreError("SERVICE_FAILED", "model catalog is missing")
    files = [
        item
        for item in directory.iterdir()
        if item.is_file() and item.suffix == ".json" and CATALOG_ID_RE.match(item.stem)
    ]
    if not files:
        raise StoreError("SERVICE_FAILED", "model catalog is empty")
    return sorted(files, key=lambda item: item.stem)


def _read_json(path: Path) -> object:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as exc:
        raise StoreError("SERVICE_FAILED", f"catalog {path.name} is missing") from exc
    except (OSError, json.JSONDecodeError) as exc:
        raise StoreError("SERVICE_FAILED", f"catalog {path.name} could not be read") from exc


def _public_file(entry: dict, item: dict) -> dict:
    source = item.get("source") or entry["source"]
    repo = item.get("repo") or entry["repo"]
    revision = item.get("revision") or entry["revision"]
    path = item["path"]
    return {
        "path": path,
        "role": item["role"],
        "source": source,
        "repo": repo,
        "revision": revision,
        "url": download_url(source, repo, revision, path),
    }


def _runtime_key(item: dict) -> tuple:
    if item.get("id"):
        return ("id", item["id"])
    return ("spec", item.get("engine"), item.get("kind"), item.get("backend"), item.get("variant"))


def _normalize_runtime(item: object, engine: str, catalog_id: str) -> dict:
    if not isinstance(item, dict):
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} runtime must be an object")
    runtime_id = item.get("id")
    if runtime_id is not None:
        if not isinstance(runtime_id, str) or not runtime_id.strip():
            raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} runtime id is invalid")
        runtime_id = runtime_id.strip()
    item_engine = item.get("engine") or engine
    if not isinstance(item_engine, str) or not item_engine.strip():
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} runtime is missing an engine")
    kind = item.get("kind") or ("builtin" if runtime_id and str(runtime_id).startswith("host-") else "package")
    if kind not in ("builtin", "package"):
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} runtime kind is invalid")
    out = {"kind": kind, "engine": item_engine.strip()}
    if runtime_id:
        out["id"] = runtime_id
    for key in ("backend", "variant"):
        value = item.get(key)
        if isinstance(value, str) and value.strip():
            out[key] = value.strip()
    return out


def _normalize_runtimes(raw: dict, catalog_id: str, engine: str, start: dict) -> list[dict]:
    items = raw.get("runtimes")
    if isinstance(items, list):
        source = items
    elif isinstance(raw.get("runtime"), dict):
        source = [raw["runtime"]]
    elif isinstance(start.get("runtime_id"), str) and start["runtime_id"].strip():
        source = [{"id": start["runtime_id"], "kind": "builtin", "engine": engine}]
    else:
        source = []
    if not source:
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} is missing a runtime")
    seen: set[tuple] = set()
    out: list[dict] = []
    for item in source:
        runtime = _normalize_runtime(item, engine, catalog_id)
        key = _runtime_key(runtime)
        if key in seen:
            raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} has a duplicate runtime")
        seen.add(key)
        out.append(runtime)
    return out


def _validate_entry(raw: object) -> dict:
    if not isinstance(raw, dict):
        raise StoreError("SERVICE_FAILED", "catalog model must be an object")
    catalog_id = raw.get("id")
    if not isinstance(catalog_id, str) or not CATALOG_ID_RE.match(catalog_id):
        raise StoreError("SERVICE_FAILED", "catalog model id is invalid")
    name = raw.get("name")
    if not isinstance(name, str) or not name.strip():
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} is missing a name")
    engine = raw.get("engine")
    mode = raw.get("mode")
    if engine not in MODEL_MODES:
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} has an unsupported engine")
    source = raw.get("source")
    repo = raw.get("repo")
    revision = raw.get("revision")
    files = raw.get("files")
    if source not in SOURCES or not isinstance(repo, str) or "/" not in repo:
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} source/repo is invalid")
    if not isinstance(revision, str) or not revision.strip():
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} revision is invalid")
    if not isinstance(files, list) or not files:
        raise StoreError("SERVICE_FAILED", f"catalog {catalog_id} needs files")
    start = raw.get("start") if isinstance(raw.get("start"), dict) else {}
    runtimes = _normalize_runtimes(raw, catalog_id, engine, start)
    runtime = runtimes[0]
    runtime_id = runtime.get("id") or start.get("runtime_id")
    spec = {
        "name": name.strip(),
        "engine": engine,
        "mode": mode,
        "files": [
            {
                "source": item.get("source") or source,
                "repo": item.get("repo") or repo,
                "revision": item.get("revision") or revision,
                "path": item["path"],
                "role": item["role"],
            }
            for item in files
            if isinstance(item, dict) and item.get("path") and item.get("role")
        ],
    }
    if raw.get("family"):
        spec["family"] = raw["family"]
    if raw.get("task"):
        spec["task"] = raw["task"]
    validate_model_spec(spec)
    entry = {
        "id": catalog_id,
        "name": name.strip(),
        "name_zh": (raw.get("name_zh") or name).strip() if isinstance(raw.get("name_zh"), str) else name.strip(),
        "description": raw["description"].strip() if isinstance(raw.get("description"), str) else "",
        "description_zh": raw["description_zh"].strip() if isinstance(raw.get("description_zh"), str) else "",
        "engine": engine,
        "mode": mode,
        "family": raw.get("family") or None,
        "task": raw.get("task") or None,
        "source": source,
        "repo": repo,
        "revision": revision,
        "runtime": dict(runtime),
        "runtimes": [dict(item) for item in runtimes],
        "start": {
            "runtime_id": str(start.get("runtime_id") or runtime_id or "").strip() or None,
            "endpoint": start["endpoint"].strip() if isinstance(start.get("endpoint"), str) else None,
        },
        "files": [_public_file({"source": source, "repo": repo, "revision": revision}, item) for item in files if isinstance(item, dict)],
    }
    if start.get("port") is not None:
        entry["start"]["port"] = start["port"]
    return entry


def _signature(files: list[Path]) -> tuple[tuple[str, float], ...]:
    return tuple((str(item), item.stat().st_mtime) for item in files)


def load_catalog(path: Path | None = None) -> list[dict]:
    global _CACHE
    directory = _catalog_dir(path)
    files = _catalog_files(directory)
    signature = _signature(files)
    if path is None and _CACHE is not None and _CACHE[0] == signature:
        return _CACHE[1]
    seen = set()
    models = []
    for file_path in files:
        entry = _validate_entry(_read_json(file_path))
        if entry["id"] != file_path.stem:
            raise StoreError("SERVICE_FAILED", f"catalog {file_path.name} id must match the file name")
        if entry["id"] in seen:
            raise StoreError("SERVICE_FAILED", f"duplicate catalog id {entry['id']}")
        seen.add(entry["id"])
        models.append(entry)
    if path is None:
        _CACHE = (signature, models)
    return models


def get_catalog_entry(catalog_id: str, path: Path | None = None) -> dict:
    if not isinstance(catalog_id, str) or not catalog_id.strip():
        raise StoreError("INVALID_ARGUMENTS", "catalog_id is required")
    wanted = catalog_id.strip()
    for entry in load_catalog(path):
        if entry["id"] == wanted:
            return entry
    raise StoreError("NOT_FOUND", f"catalog model {wanted} was not found")


def catalog_download_spec(catalog_id: str, path: Path | None = None) -> dict:
    entry = get_catalog_entry(catalog_id, path)
    spec = {
        "name": entry["name"],
        "engine": entry["engine"],
        "mode": entry["mode"],
        "files": [
            {
                "source": item["source"],
                "repo": item["repo"],
                "revision": item["revision"],
                "path": item["path"],
                "role": item["role"],
            }
            for item in entry["files"]
        ],
    }
    if entry.get("family"):
        spec["family"] = entry["family"]
    if entry.get("task"):
        spec["task"] = entry["task"]
    return spec
