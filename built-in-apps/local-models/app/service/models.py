"""Hugging Face / ModelScope public repository listing and model planning."""

from __future__ import annotations

import re
import urllib.parse
from typing import Callable

from net import (
    NetError,
    github_allowed_hosts,
    huggingface_allowed_hosts,
    modelscope_allowed_hosts,
    open_https,
)
from store import (
    StoreError,
    canonical_json,
    now_iso,
    safe_relative,
    slugify,
    stable_hash,
    stable_id,
    validate_relative,
)

SOURCES = ("huggingface", "modelscope", "github")
DEFAULT_REVISIONS = {"huggingface": "main", "modelscope": "master", "github": "main"}
REPO_SEGMENT = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
REVISION_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,127}$")

ONNX_ENGINE = "onnxruntime"
MILI_TTS_ENGINE = "mili-tts"
ZHIMA_TTS_ENGINE = "zhima-tts"
LVDOU_TTS_ENGINE = "lvdou-tts"
HOST_TTS_ENGINES = (MILI_TTS_ENGINE, ZHIMA_TTS_ENGINE, LVDOU_TTS_ENGINE)
SENSEVOICE_FAMILY = "sensevoice"
MILI_TTS_FAMILY = "mili"
ZHIMA_TTS_FAMILY = "zhima"
LVDOU_TTS_FAMILY = "lvdou"
BEAN_TTS_ROLES = ("main", "g2p", "wasm", "g2p_wasm")
MILI_TTS_VOICES = ("suqing", "linxi", "luchuan")
MODEL_MODES = {
    "llama.cpp": ("chat", "vision", "embedding", "rerank"),
    "audio.cpp": ("tts", "asr"),
    "stable-diffusion.cpp": ("image",),
    ONNX_ENGINE: ("asr",),
    MILI_TTS_ENGINE: ("tts",),
    ZHIMA_TTS_ENGINE: ("tts",),
    LVDOU_TTS_ENGINE: ("tts",),
}
MODEL_ROLES = {
    "llama.cpp": ("main", "mmproj", "tokenizer", "config", "other"),
    "audio.cpp": ("main", "tokenizer", "vocoder", "encoder", "decoder", "config", "other"),
    "stable-diffusion.cpp": (
        "checkpoint",
        "diffusion_model",
        "vae",
        "llm",
        "clip",
        "text_encoder",
        "other",
    ),
    ONNX_ENGINE: ("main", "tokenizer", "config", "other", "vad"),
    MILI_TTS_ENGINE: ("main", "yomi", "voice"),
    ZHIMA_TTS_ENGINE: BEAN_TTS_ROLES,
    LVDOU_TTS_ENGINE: BEAN_TTS_ROLES,
}


class SourceHttp:
    """Bounded JSON client for public repository APIs (injectable in tests)."""

    def __init__(self, get: Callable | None = None):
        self._get = get or self._default_get
        self.last_headers: dict = {}

    @staticmethod
    def _default_get(url: str):
        parsed = urllib.parse.urlsplit(url)
        host = (parsed.hostname or "").lower()
        if host == "huggingface.co" or host.endswith(".huggingface.co"):
            allowed = huggingface_allowed_hosts()
        elif host == "modelscope.cn" or host.endswith(".modelscope.cn"):
            allowed = modelscope_allowed_hosts()
        elif (
            host in ("github.com", "api.github.com")
            or host.endswith(".github.com")
            or host.endswith("githubusercontent.com")
        ):
            allowed = github_allowed_hosts()
        else:
            raise NetError("DOWNLOAD_FAILED", "source host is not allowed")
        try:
            response = open_https(url, allowed, headers={"Accept": "application/json"}, timeout=30)
            try:
                status = response.status
                headers = {k.lower(): v for k, v in response.headers.items()}
                if status == 206:
                    pass
                body = response.read(8 * 1024 * 1024 + 1)
            finally:
                response.close()
        except NetError as exc:
            raise StoreError(exc.code, exc.message) from None
        if len(body) > 8 * 1024 * 1024:
            raise StoreError("DOWNLOAD_FAILED", "source API response is too large")
        return status, headers, body

    def get(self, url: str):
        try:
            status, headers, body = self._get(url)
        except NetError as exc:
            raise StoreError(exc.code, exc.message) from None
        if isinstance(body, str):
            body = body.encode("utf-8")
        return int(status), {str(k).lower(): str(v) for k, v in (headers or {}).items()}, bytes(body or b"")

    def json(self, url: str):
        status, headers, body = self.get(url)
        self.last_headers = headers
        if status < 200 or status >= 300:
            raise StoreError("NOT_FOUND" if status == 404 else "DOWNLOAD_FAILED", f"source API returned HTTP {status}")
        content_type = headers.get("content-type", "").lower()
        if "text/html" in content_type or body.lstrip()[:1] == b"<":
            raise StoreError("DOWNLOAD_FAILED", "source API returned an HTML page instead of JSON")
        try:
            return __import__("json").loads(body.decode("utf-8"))
        except (ValueError, UnicodeDecodeError):
            raise StoreError("DOWNLOAD_FAILED", "source API returned invalid JSON") from None


def validate_source(source: str) -> str:
    if source not in SOURCES:
        raise StoreError("INVALID_ARGUMENTS", f"source must be one of {', '.join(SOURCES)}")
    return source


def validate_repo(repo: str) -> str:
    if not isinstance(repo, str):
        raise StoreError("INVALID_ARGUMENTS", "repo must be owner/name")
    parts = repo.strip().split("/")
    if len(parts) != 2 or any(not REPO_SEGMENT.match(part) or part in (".", "..") for part in parts):
        raise StoreError("INVALID_ARGUMENTS", "repo must be a public owner/name identifier")
    return "/".join(parts)


def validate_revision(revision: str | None, source: str) -> str:
    if revision is None or revision == "":
        return DEFAULT_REVISIONS[source]
    if not isinstance(revision, str) or not REVISION_RE.match(revision):
        raise StoreError("INVALID_ARGUMENTS", "revision is not a valid branch, tag or commit")
    if ".." in revision or revision.startswith("/") or revision.endswith("/"):
        raise StoreError("INVALID_ARGUMENTS", "revision is not a valid branch, tag or commit")
    return revision


def quote_segments(path: str) -> str:
    segments = validate_relative(path)
    return "/".join(urllib.parse.quote(segment, safe="") for segment in segments)


def quote_one(value: str) -> str:
    return urllib.parse.quote(value, safe="")


def download_url(source: str, repo: str, revision: str, path: str) -> str:
    encoded_path = quote_segments(path)
    quoted_repo = "/".join(quote_one(part) for part in repo.split("/"))
    if source == "huggingface":
        return f"https://huggingface.co/{quoted_repo}/resolve/{quote_one(revision)}/{encoded_path}"
    if source == "github":
        return f"https://raw.githubusercontent.com/{quoted_repo}/{quote_one(revision)}/{encoded_path}"
    return f"https://modelscope.cn/models/{quoted_repo}/resolve/{quote_one(revision)}/{encoded_path}"


def _parse_next_cursor(link_header: str | None) -> str | None:
    if not link_header:
        return None
    for part in link_header.split(","):
        if 'rel="next"' in part.replace(" ", "") or "rel=next" in part.replace(" ", ""):
            match = re.search(r"<([^>]+)>", part)
            if not match:
                continue
            query = urllib.parse.parse_qs(urllib.parse.urlsplit(match.group(1)).query)
            values = query.get("cursor") or query.get("Cursor")
            if values:
                return values[0]
    return None


def _normalize_remote_path(path: str) -> str:
    return safe_relative(path, "file path")


def _parse_hf_entry(entry: dict) -> dict | None:
    if not isinstance(entry, dict):
        return None
    kind = entry.get("type")
    if kind is not None and kind != "file":
        return None
    path = entry.get("path")
    if not isinstance(path, str) or not path:
        return None
    normalized = _normalize_remote_path(path)
    lfs = entry.get("lfs") if isinstance(entry.get("lfs"), dict) else None
    size = entry.get("size")
    sha256 = None
    if lfs:
        if isinstance(lfs.get("size"), int):
            size = lfs["size"]
        oid = lfs.get("oid")
        if isinstance(oid, str):
            oid = oid.lower()
            if oid.startswith("sha256:"):
                oid = oid.split(":", 1)[1]
            if SHA256_RE.match(oid):
                sha256 = oid
    if not isinstance(size, int) or size < 0:
        size = 0
    return {
        "path": normalized,
        "size": size,
        "sha256": sha256,
        "verification": "sha256" if sha256 else "local_only",
    }


def list_model_files(
    http: SourceHttp,
    source: str,
    repo: str,
    revision: str | None = None,
    prefix: str | None = None,
    cursor: str | None = None,
    limit: int | None = None,
) -> dict:
    validate_source(source)
    repo = validate_repo(repo)
    revision = validate_revision(revision, source)
    if limit is None:
        limit = 50
    if isinstance(limit, bool) or not isinstance(limit, int) or limit < 1 or limit > 200:
        raise StoreError("INVALID_ARGUMENTS", "limit must be an integer between 1 and 200")
    normalized_prefix = ""
    if prefix:
        if not isinstance(prefix, str):
            raise StoreError("INVALID_ARGUMENTS", "prefix must be a string")
        stripped = prefix.strip("/")
        if stripped:
            normalized_prefix = safe_relative(stripped, "prefix")
    if cursor is not None and not isinstance(cursor, str):
        raise StoreError("INVALID_ARGUMENTS", "cursor must be a string")
    if cursor and len(cursor) > 512:
        raise StoreError("INVALID_ARGUMENTS", "cursor is too long")

    if source == "huggingface":
        base = f"https://huggingface.co/api/models/{repo}/tree/{quote_one(revision)}"
        query = {"recursive": "true", "expand": "false", "limit": str(min(1000, max(limit, 100)))}
        if cursor and not cursor.startswith("o:"):
            query["cursor"] = cursor
        url = base + "?" + urllib.parse.urlencode(query)
        payload = http.json(url)
        headers = getattr(http, "last_headers", {}) or {}
        next_cursor = _parse_next_cursor(headers.get("link"))
        raw_entries = payload
        if isinstance(payload, dict):
            if isinstance(payload.get("next_cursor"), str):
                next_cursor = payload.get("next_cursor")
            raw_entries = payload.get("items") or payload.get("Files") or payload.get("files") or []
            if isinstance(payload.get("Revision"), str):
                pass
        if not isinstance(raw_entries, list):
            raise StoreError("DOWNLOAD_FAILED", "source API returned an unexpected file listing")
        entries = []
        for item in raw_entries:
            parsed = _parse_hf_entry(item)
            if parsed:
                entries.append(parsed)
        entries.sort(key=lambda item: item["path"])
        if normalized_prefix:
            entries = [e for e in entries if e["path"].startswith(normalized_prefix)]
        resolved_payload = payload
        if isinstance(payload, dict) and isinstance(payload.get("revision"), str):
            resolved = payload["revision"]
        else:
            resolved = revision
        server_cursor = bool(cursor and not cursor.startswith("o:"))
        if next_cursor is None and not server_cursor:
            offset = 0
            if cursor:
                try:
                    offset = int(cursor[2:])
                except ValueError:
                    raise StoreError("INVALID_ARGUMENTS", "invalid pagination cursor") from None
                if offset < 0:
                    raise StoreError("INVALID_ARGUMENTS", "invalid pagination cursor")
            page = entries[offset : offset + limit]
            next_offset = offset + limit
            next_cursor = f"o:{next_offset}" if next_offset < len(entries) else None
        else:
            page = entries[:limit]
            if len(entries) > limit and not next_cursor:
                next_cursor = f"o:{limit}"
            if server_cursor and next_cursor is None:
                page = entries[:limit]
        return {
            "source": source,
            "repo": repo,
            "revision": resolved,
            "files": page,
            "next_cursor": next_cursor,
        }

    if source == "github":
        url = (
            f"https://api.github.com/repos/{quote_one(repo.split('/')[0])}/{quote_one(repo.split('/')[1])}"
            f"/git/trees/{quote_one(revision)}?recursive=1"
        )
        payload = http.json(url)
        if not isinstance(payload, dict):
            raise StoreError("DOWNLOAD_FAILED", "GitHub returned an unexpected file listing")
        raw_tree = payload.get("tree")
        if not isinstance(raw_tree, list):
            raise StoreError("DOWNLOAD_FAILED", "GitHub returned an unexpected file listing")
        resolved = payload.get("sha") if isinstance(payload.get("sha"), str) else revision
        entries = []
        for item in raw_tree:
            if not isinstance(item, dict) or item.get("type") != "blob":
                continue
            path = item.get("path")
            if not isinstance(path, str) or not path:
                continue
            size = item.get("size")
            if not isinstance(size, int) or size < 0:
                size = 0
            entries.append(
                {
                    "path": _normalize_remote_path(path),
                    "size": size,
                    "sha256": None,
                    "verification": "local_only",
                }
            )
        entries.sort(key=lambda item: item["path"])
        if normalized_prefix:
            entries = [e for e in entries if e["path"].startswith(normalized_prefix)]
        offset = 0
        if cursor:
            if not cursor.startswith("o:"):
                raise StoreError("INVALID_ARGUMENTS", "invalid pagination cursor")
            try:
                offset = int(cursor[2:])
            except ValueError:
                raise StoreError("INVALID_ARGUMENTS", "invalid pagination cursor") from None
            if offset < 0:
                raise StoreError("INVALID_ARGUMENTS", "invalid pagination cursor")
        page = entries[offset : offset + limit]
        next_offset = offset + limit
        next_cursor = f"o:{next_offset}" if next_offset < len(entries) else None
        return {
            "source": source,
            "repo": repo,
            "revision": resolved,
            "files": page,
            "next_cursor": next_cursor,
        }

    # ModelScope
    url = (
        f"https://modelscope.cn/api/v1/models/{repo}/repo/files?"
        + urllib.parse.urlencode(
            {
                "Revision": revision,
                "Recursive": "true",
                "Cursor": cursor or "",
                "PageSize": str(limit),
            }
        )
    )
    payload = http.json(url)
    if not isinstance(payload, dict):
        raise StoreError("DOWNLOAD_FAILED", "ModelScope returned an unexpected file listing")
    data = payload.get("Data") if isinstance(payload.get("Data"), dict) else payload.get("data")
    if not isinstance(data, dict):
        data = {}
    raw_files = data.get("Files")
    if raw_files is None:
        raw_files = data.get("files") or []
    if not isinstance(raw_files, list):
        raise StoreError("DOWNLOAD_FAILED", "ModelScope returned an unexpected file listing")
    resolved = data.get("Revision") if isinstance(data.get("Revision"), str) else revision
    entries = []
    for item in raw_files:
        if not isinstance(item, dict):
            continue
        kind = str(item.get("Type") or item.get("type") or "blob").lower()
        if kind in ("tree", "dir", "directory"):
            continue
        path = item.get("Path") or item.get("path")
        if not isinstance(path, str) or not path:
            continue
        normalized = _normalize_remote_path(path)
        size = item.get("Size") if isinstance(item.get("Size"), int) else item.get("size")
        if not isinstance(size, int) or size < 0:
            size = 0
        sha = item.get("Sha256") or item.get("sha256")
        sha256 = None
        if isinstance(sha, str) and SHA256_RE.match(sha.lower()):
            sha256 = sha.lower()
        entries.append(
            {
                "path": normalized,
                "size": size,
                "sha256": sha256,
                "verification": "sha256" if sha256 else "local_only",
            }
        )
    entries.sort(key=lambda item: item["path"])
    if normalized_prefix:
        entries = [e for e in entries if e["path"].startswith(normalized_prefix)]
    next_cursor = data.get("NextCursor") or data.get("Next") or payload.get("NextCursor")
    if not isinstance(next_cursor, str) or not next_cursor:
        next_cursor = None
    return {
        "source": source,
        "repo": repo,
        "revision": resolved,
        "files": entries[:limit],
        "next_cursor": next_cursor,
    }


def resolve_commit(http: SourceHttp, source: str, repo: str, revision: str | None) -> str:
    revision = validate_revision(revision, source)
    if source == "huggingface":
        if HEX40_RE.match(revision):
            return revision
        url = f"https://huggingface.co/api/models/{repo}/revision/{quote_one(revision)}"
        payload = http.json(url)
        sha = payload.get("sha") if isinstance(payload, dict) else None
        if isinstance(sha, str) and HEX40_RE.match(sha.lower()):
            return sha.lower()
        # Fall back to the requested revision when the repository endpoint does
        # not expose a commit (still pinned to the exact tag/branch string).
        return revision
    if source == "github":
        if HEX40_RE.match(revision):
            return revision
        url = f"https://api.github.com/repos/{quote_one(repo.split('/')[0])}/{quote_one(repo.split('/')[1])}/commits/{quote_one(revision)}"
        payload = http.json(url)
        sha = payload.get("sha") if isinstance(payload, dict) else None
        if isinstance(sha, str) and HEX40_RE.match(sha.lower()):
            return sha.lower()
        return revision
    return revision


def list_all_files(http: SourceHttp, source: str, repo: str, revision: str) -> tuple[dict[str, dict], str]:
    files: dict[str, dict] = {}
    cursor = None
    seen_cursors = set()
    resolved = revision
    for _page in range(100):
        result = list_model_files(http, source, repo, revision, None, cursor, 200)
        resolved = result.get("revision") or resolved
        for entry in result["files"]:
            files[entry["path"]] = entry
        next_cursor = result.get("next_cursor")
        if not next_cursor or next_cursor in seen_cursors:
            break
        seen_cursors.add(next_cursor)
        cursor = next_cursor
    return files, resolved


def validate_model_spec(spec: dict) -> dict:
    """Validate the user-facing model_download arguments (no network)."""
    if not isinstance(spec, dict):
        raise StoreError("INVALID_ARGUMENTS", "model download request must be an object")
    allowed = {"name", "engine", "mode", "files", "family", "task"}
    unknown = sorted(set(spec) - allowed)
    if unknown:
        raise StoreError("INVALID_ARGUMENTS", f"unknown model download field {unknown[0]!r}")
    name = spec.get("name")
    if not isinstance(name, str) or not name.strip() or len(name.strip()) > 80:
        raise StoreError("INVALID_ARGUMENTS", "name must be 1-80 characters")
    name = name.strip()
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in name):
        raise StoreError("INVALID_ARGUMENTS", "name contains control characters")
    engine = spec.get("engine")
    if engine not in MODEL_MODES:
        raise StoreError("INVALID_ARGUMENTS", f"engine must be one of {', '.join(MODEL_MODES)}")
    mode = spec.get("mode")
    if mode not in MODEL_MODES[engine]:
        raise StoreError(
            "INVALID_ARGUMENTS",
            f"mode for {engine} must be one of {', '.join(MODEL_MODES[engine])}",
        )
    raw_family = spec.get("family")
    family = None
    if raw_family is not None:
        if not isinstance(raw_family, str) or not re.fullmatch(r"[a-z0-9][a-z0-9._-]{0,31}", raw_family):
            raise StoreError("INVALID_ARGUMENTS", "family must be a lowercase identifier")
        family = raw_family
    if engine == "audio.cpp" and not family:
        raise StoreError("INVALID_ARGUMENTS", "family is required for audio.cpp models")
    if engine == ONNX_ENGINE:
        if family != SENSEVOICE_FAMILY:
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime v1 requires family sensevoice")
    if engine == MILI_TTS_ENGINE:
        if family != MILI_TTS_FAMILY:
            raise StoreError("INVALID_ARGUMENTS", "mili-tts requires family mili")
    if engine == ZHIMA_TTS_ENGINE:
        if family != ZHIMA_TTS_FAMILY:
            raise StoreError("INVALID_ARGUMENTS", "zhima-tts requires family zhima")
    if engine == LVDOU_TTS_ENGINE:
        if family != LVDOU_TTS_FAMILY:
            raise StoreError("INVALID_ARGUMENTS", "lvdou-tts requires family lvdou")
    task = spec.get("task")
    if task is not None:
        if not isinstance(task, str) or task != mode:
            raise StoreError("INVALID_ARGUMENTS", "task must match the audio mode (tts or asr)")
        task = task
    elif engine == "audio.cpp":
        task = mode
    files = spec.get("files")
    if not isinstance(files, list) or not files or len(files) > 64:
        raise StoreError("INVALID_ARGUMENTS", "files must be a non-empty array of at most 64 entries")
    roles = MODEL_ROLES[engine]
    normalized_files = []
    seen_keys = set()
    for index, entry in enumerate(files):
        if not isinstance(entry, dict):
            raise StoreError("INVALID_ARGUMENTS", f"files[{index}] must be an object")
        allowed_file = {"source", "repo", "revision", "path", "role", "size", "sha256"}
        unknown = sorted(set(entry) - allowed_file)
        if unknown:
            raise StoreError("INVALID_ARGUMENTS", f"files[{index}] has unknown field {unknown[0]!r}")
        source = validate_source(entry.get("source"))
        repo = validate_repo(entry.get("repo"))
        revision = validate_revision(entry.get("revision"), source)
        path = safe_relative(entry.get("path"), f"files[{index}].path")
        role = entry.get("role")
        if role not in roles:
            raise StoreError("INVALID_ARGUMENTS", f"files[{index}].role must be one of {', '.join(roles)}")
        size = entry.get("size")
        if size is not None:
            if isinstance(size, bool) or not isinstance(size, int) or size < 0:
                raise StoreError("INVALID_ARGUMENTS", f"files[{index}].size must be a non-negative integer")
        sha256 = entry.get("sha256")
        if sha256 is not None:
            if not isinstance(sha256, str) or not SHA256_RE.match(sha256.lower()):
                raise StoreError("INVALID_ARGUMENTS", f"files[{index}].sha256 must be a SHA-256 hex digest")
            sha256 = sha256.lower()
        key = (source, repo, path)
        if key in seen_keys:
            raise StoreError("INVALID_ARGUMENTS", "duplicate file entry")
        seen_keys.add(key)
        normalized_files.append(
            {
                "source": source,
                "repo": repo,
                "revision": revision,
                "path": path,
                "role": role,
                "size": size,
                "sha256": sha256,
            }
        )
    mains = [f for f in normalized_files if f["role"] in ("main", "checkpoint")]
    if engine == "llama.cpp":
        main_files = [f for f in normalized_files if f["role"] == "main"]
        if not main_files:
            raise StoreError("INVALID_ARGUMENTS", "at least one main GGUF file is required")
        for item in main_files:
            if not item["path"].lower().endswith(".gguf"):
                raise StoreError("INVALID_ARGUMENTS", "llama.cpp main files must be .gguf")
        if mode == "vision" and not any(f["role"] == "mmproj" for f in normalized_files):
            raise StoreError("INVALID_ARGUMENTS", "vision mode requires an mmproj file")
        if mode != "vision" and any(f["role"] == "mmproj" for f in normalized_files):
            raise StoreError("INVALID_ARGUMENTS", "mmproj is only supported in vision mode")
    elif engine == "audio.cpp":
        if len(mains) != 1:
            raise StoreError("INVALID_ARGUMENTS", "audio.cpp requires exactly one main file")
    elif engine == ONNX_ENGINE:
        main_files = [f for f in normalized_files if f["role"] == "main"]
        tokens = [f for f in normalized_files if f["role"] == "tokenizer"]
        others = [f for f in normalized_files if f["role"] == "other"]
        if len(main_files) != 1:
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime ASR needs exactly one main ONNX graph")
        if not main_files[0]["path"].lower().endswith(".onnx"):
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime main file must be .onnx")
        if len(tokens) != 1:
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime ASR needs a tokenizer file (tokens.json)")
        if not any(item["path"].replace("\\", "/").rsplit("/", 1)[-1].lower() == "am.mvn" for item in others):
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime SenseVoice needs am.mvn as role other")
        vads = [f for f in normalized_files if f["role"] == "vad"]
        if len(vads) != 1:
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime SenseVoice needs one Silero VAD ONNX file")
        if not vads[0]["path"].lower().endswith(".onnx"):
            raise StoreError("INVALID_ARGUMENTS", "onnxruntime VAD file must be .onnx")
    elif engine == MILI_TTS_ENGINE:
        mains = [f for f in normalized_files if f["role"] == "main"]
        yomis = [f for f in normalized_files if f["role"] == "yomi"]
        voices = [f for f in normalized_files if f["role"] == "voice"]
        if len(mains) != 1:
            raise StoreError("INVALID_ARGUMENTS", "mili-tts needs exactly one main GGUF trunk")
        if not mains[0]["path"].lower().endswith(".gguf"):
            raise StoreError("INVALID_ARGUMENTS", "mili-tts trunk must be .gguf")
        if len(yomis) != 1:
            raise StoreError("INVALID_ARGUMENTS", "mili-tts needs one yomi GGUF")
        if not yomis[0]["path"].lower().endswith(".gguf"):
            raise StoreError("INVALID_ARGUMENTS", "mili-tts yomi must be .gguf")
        found = set()
        for item in voices:
            name = item["path"].replace("\\", "/").rsplit("/", 1)[-1].lower()
            for voice in MILI_TTS_VOICES:
                if voice in name:
                    found.add(voice)
        if found != set(MILI_TTS_VOICES):
            raise StoreError(
                "INVALID_ARGUMENTS",
                "mili-tts needs suqing, linxi, and luchuan voice adapters",
            )
    elif engine in (ZHIMA_TTS_ENGINE, LVDOU_TTS_ENGINE):
        for role, suffix in (("main", None), ("g2p", ".zg2u"), ("wasm", ".wasm"), ("g2p_wasm", ".wasm")):
            items = [f for f in normalized_files if f["role"] == role]
            if len(items) != 1:
                raise StoreError("INVALID_ARGUMENTS", f"{engine} needs exactly one {role} file")
            if suffix and not items[0]["path"].lower().endswith(suffix):
                raise StoreError("INVALID_ARGUMENTS", f"{engine} {role} file must end with {suffix}")
    else:
        checkpoints = [f for f in normalized_files if f["role"] == "checkpoint"]
        diffusion = [f for f in normalized_files if f["role"] == "diffusion_model"]
        if bool(checkpoints) == bool(diffusion):
            raise StoreError(
                "INVALID_ARGUMENTS",
                "image models need exactly one checkpoint or one diffusion_model",
            )
        if len(checkpoints) > 1 or len(diffusion) > 1:
            raise StoreError("INVALID_ARGUMENTS", "only one checkpoint or diffusion_model is allowed")
        if diffusion:
            roles_present = {f["role"] for f in normalized_files}
            if "vae" not in roles_present:
                raise StoreError("INVALID_ARGUMENTS", "diffusion_model also requires a vae component")
            if not (roles_present & {"llm", "clip", "text_encoder"}):
                raise StoreError(
                    "INVALID_ARGUMENTS",
                    "diffusion_model requires llm, clip or text_encoder",
                )
    return {
        "name": name,
        "engine": engine,
        "mode": mode,
        "family": family,
        "task": task,
        "files": normalized_files,
    }


def _assign_local_paths(files: list[dict]) -> list[str]:
    raw = [f["path"] for f in files]
    folded: dict[str, int] = {}
    collision = False
    for path in raw:
        key = path.casefold()
        if key in folded:
            collision = True
            break
        folded[key] = 1
    repos = {(f["source"], f["repo"]) for f in files}
    if len(repos) > 1 and not collision:
        # Check cross-repo same path explicitly (covered above because raw paths
        # ignore repo); collisions among different repos need prefixes.
        pass
    if collision:
        # Prefix every file with a managed repository prefix so identifiers do
        # not mix and shard sibling adjacency stays preserved under each root.
        result = []
        seen = set()
        for item in files:
            repo_prefix = "repo-" + slugify(item["repo"].replace("/", "-"), 48, "repo")
            candidate = f"{repo_prefix}/{item['path']}"
            safe_relative(candidate, "local path")
            folded_path = candidate.casefold()
            if folded_path in seen:
                raise StoreError("INVALID_ARGUMENTS", "file paths conflict after normalization")
            seen.add(folded_path)
            result.append(candidate)
        return result
    return raw


def plan_model_download(http: SourceHttp, spec: dict) -> dict:
    """Resolve remote metadata and produce an immutable install plan."""
    validated = validate_model_spec(spec)
    files = validated["files"]
    groups: dict[tuple[str, str, str], dict] = {}
    resolved_meta: dict[tuple[str, str, str, str], dict] = {}
    for item in files:
        group_key = (item["source"], item["repo"], item["revision"])
        if group_key not in groups:
            resolved_revision = resolve_commit(http, item["source"], item["repo"], item["revision"])
            listing, resolved = list_all_files(http, item["source"], item["repo"], resolved_revision)
            groups[group_key] = {
                "revision": resolved,
                "files": listing,
            }
        info = groups[group_key]
        remote = info["files"].get(item["path"])
        if remote is None:
            raise StoreError(
                "NOT_FOUND",
                f"file {item['path']!r} was not found in {item['source']} repository {item['repo']}",
            )
        if item["sha256"] and remote["sha256"] and item["sha256"] != remote["sha256"]:
            raise StoreError(
                "INVALID_ARGUMENTS",
                f"sha256 for {item['path']!r} does not match repository metadata",
            )
        if item["size"] is not None and remote["size"] and item["size"] != remote["size"]:
            raise StoreError("INVALID_ARGUMENTS", f"size for {item['path']!r} does not match repository metadata")
        sha = item["sha256"] or remote["sha256"]
        size = item["size"] if item["size"] is not None else remote["size"]
        verification = "sha256" if sha else "local_only"
        if item["sha256"] and not remote["sha256"]:
            verification = "sha256_declared"
        resolved_meta[(item["source"], item["repo"], item["revision"], item["path"])] = {
            "resolved_revision": info["revision"],
            "size": size,
            "sha256": sha,
            "verification": verification,
            "remote_verification": remote["verification"],
        }
    local_paths = _assign_local_paths(files)
    resolved_files = []
    for item, local_path in zip(files, local_paths):
        meta = resolved_meta[(item["source"], item["repo"], item["revision"], item["path"])]
        resolved_files.append(
            {
                "role": item["role"],
                "path": local_path,
                "remote_path": item["path"],
                "source": item["source"],
                "repo": item["repo"],
                "revision": meta["resolved_revision"],
                "size": meta["size"],
                "sha256": meta["sha256"],
                "verification": meta["verification"],
            }
        )
    identity = {
        "name": validated["name"],
        "engine": validated["engine"],
        "mode": validated["mode"],
        "family": validated["family"],
        "task": validated["task"],
        "files": sorted(
            (
                f["source"],
                f["repo"],
                f["revision"],
                f["remote_path"],
                f["role"],
                f["size"],
                f["sha256"] or "",
            )
            for f in resolved_files
        ),
    }
    model_id = stable_id("", validated["name"], identity)
    primary = resolved_files[0]
    sources = {(f["source"], f["repo"]) for f in resolved_files}
    manifest = {
        "schema_version": 1,
        "kind": "model",
        "id": model_id,
        "name": validated["name"],
        "engine": validated["engine"],
        "mode": validated["mode"],
        "family": validated["family"],
        "task": validated["task"],
        "source": primary["source"] if len(sources) == 1 else "mixed",
        "repo": primary["repo"] if len(sources) == 1 else "mixed",
        "revision": primary["revision"] if len(sources) == 1 else "mixed",
        "identity_hash": stable_hash(identity),
        "total_bytes": sum(f["size"] for f in resolved_files),
        "files": [
            {
                "role": f["role"],
                "path": f["path"],
                "size": f["size"],
                "sha256": f["sha256"],
                "verification": f["verification"],
                "source": f["source"],
                "repo": f["repo"],
                "revision": f["revision"],
                "remote_path": f["remote_path"],
            }
            for f in resolved_files
        ],
        "created_at": now_iso(),
    }
    download_files = [
        {
            "url": download_url(f["source"], f["repo"], f["revision"], f["remote_path"]),
            "local_path": f["path"],
            "size": f["size"],
            "sha256": f["sha256"],
            "role": f["role"],
        }
        for f in resolved_files
    ]
    spec_request = {
        "name": validated["name"],
        "engine": validated["engine"],
        "mode": validated["mode"],
        "files": [
            {
                "source": f["source"],
                "repo": f["repo"],
                "revision": f["revision"],
                "path": f["remote_path"],
                "role": f["role"],
            }
            for f in resolved_files
        ],
    }
    if validated["family"]:
        spec_request["family"] = validated["family"]
    if validated["task"]:
        spec_request["task"] = validated["task"]
    return {
        "model_id": model_id,
        "spec": spec_request,
        "identity_hash": manifest["identity_hash"],
        "manifest": manifest,
        "files": download_files,
        "total_bytes": manifest["total_bytes"],
        "name": validated["name"],
        "engine": validated["engine"],
        "mode": validated["mode"],
        "family": validated["family"],
        "task": validated["task"],
    }
