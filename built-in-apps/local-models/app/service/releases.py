"""Official release parsing and selection for the three supported engines."""

from __future__ import annotations

import re
from typing import Callable

from net import (
    NetError,
    github_allowed_hosts,
    open_https,
    read_json_response,
)
from store import StoreError, stable_hash, stable_id

ENGINES = ("llama.cpp", "audio.cpp", "stable-diffusion.cpp")
BACKENDS = ("cuda", "vulkan")

REPOS = {
    "llama.cpp": "ggml-org/llama.cpp",
    "audio.cpp": "0xShug0/audio.cpp",
    "stable-diffusion.cpp": "leejet/stable-diffusion.cpp",
}

EXPECTED_MAIN_PROGRAM = {
    "llama.cpp": "llama-server.exe",
    "audio.cpp": "audiocpp_server.exe",
    "stable-diffusion.cpp": "sd-server.exe",
}

_LLAMA_CUDA = re.compile(r"^llama-.+?(?:bin-)?win-cuda-(?P<cuda>\d+(?:\.\d+)+)-x64\.zip$", re.I)
_LLAMA_VULKAN = re.compile(r"^llama-.+?(?:bin-)?win-vulkan-x64\.zip$", re.I)
_LLAMA_CUDART = re.compile(r"^cudart-llama-.+?win-cuda-(?P<cuda>\d+(?:\.\d+)+)-x64\.zip$", re.I)

_AUDIO_CUDA = re.compile(r"^audio-.+?-bin-windows-x64-cuda(?P<cuda>\d+(?:\.\d+)+)\.zip$", re.I)
_AUDIO_VULKAN = re.compile(r"^audio-.+?-bin-windows-x64-vulkan\.zip$", re.I)
_AUDIO_CUDART = re.compile(r"^audio-.+?-cudart-windows-x64-cuda(?P<cuda>\d+(?:\.\d+)+)\.zip$", re.I)

_SD_MAIN = re.compile(r"^sd-.+?-(?P<sha>[0-9a-f]{7,40})-bin-win-(?P<variant>cuda12|vulkan)-x64\.zip$", re.I)
_SD_CUDART = re.compile(r"^cudart-sd-bin-win-cu12-x64\.zip$", re.I)

_CHECKSUM_NAME = re.compile(r"(sha256|checksums?|hashes)", re.I)


class ReleaseFetcher:
    """Injected network access so offline tests never touch the internet."""

    def __init__(self, fetch_json: Callable | None = None, fetch_text: Callable | None = None):
        self._fetch_json = fetch_json or self._default_json
        self._fetch_text = fetch_text or self._default_text

    @staticmethod
    def _default_json(url: str):
        return read_json_response(url, github_allowed_hosts(), max_bytes=4 * 1024 * 1024)

    @staticmethod
    def _default_text(url: str) -> str:
        response = open_https(url, github_allowed_hosts(), timeout=30)
        try:
            if response.status < 200 or response.status >= 300:
                raise StoreError("DOWNLOAD_FAILED", f"checksum download returned HTTP {response.status}")
            body = response.read(2 * 1024 * 1024)
        finally:
            response.close()
        if b"<html" in body[:512].lower():
            raise StoreError("CHECKSUM_MISMATCH", "checksum source returned an HTML page")
        try:
            return body.decode("utf-8")
        except UnicodeDecodeError:
            raise StoreError("CHECKSUM_MISMATCH", "checksum source is not UTF-8") from None

    def json(self, url: str):
        try:
            return self._fetch_json(url)
        except NetError as exc:
            raise StoreError(exc.code, exc.message) from None

    def text(self, url: str) -> str:
        try:
            return self._fetch_text(url)
        except NetError as exc:
            raise StoreError(exc.code, exc.message) from None


def validate_engine(engine: str) -> str:
    if engine not in ENGINES:
        raise StoreError("UNSUPPORTED_PLATFORM", f"engine must be one of {', '.join(ENGINES)}")
    return engine


def validate_backend(backend: str, *, required: bool = True) -> str | None:
    if backend is None or backend == "":
        if required:
            raise StoreError("INVALID_ARGUMENTS", "backend is required")
        return None
    if backend not in BACKENDS:
        raise StoreError("INVALID_ARGUMENTS", f"backend must be one of {', '.join(BACKENDS)}")
    return backend


def _parse_checksum_text(text: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        match = re.match(r"^([0-9a-fA-F]{64})\s+\*?(.+?)\s*$", line)
        if match:
            digest, name = match.group(1).lower(), match.group(2).strip()
            # Some manifests include a directory prefix; keep the basename too.
            result[name] = digest
            if "/" in name:
                result.setdefault(name.rsplit("/", 1)[-1], digest)
            continue
        match = re.match(r"^(.+?)\s+([0-9a-fA-F]{64})$", line)
        if match:
            name, digest = match.group(1).strip(), match.group(2).lower()
            result[name] = digest
            if "/" in name:
                result.setdefault(name.rsplit("/", 1)[-1], digest)
    return result


def _asset_url(asset: dict) -> str:
    url = asset.get("browser_download_url") or asset.get("url")
    if not isinstance(url, str) or not url:
        raise StoreError("DOWNLOAD_FAILED", "release asset has no download URL")
    return url


def _asset_digest(asset: dict) -> str | None:
    digest = asset.get("digest")
    if isinstance(digest, str) and digest.lower().startswith("sha256:"):
        value = digest.split(":", 1)[1].strip().lower()
        if re.fullmatch(r"[0-9a-f]{64}", value):
            return value
    return None


def _normalize_variant(engine: str, backend: str, variant: str | None, detected: str) -> str:
    if not variant:
        return detected
    wanted = str(variant).strip().lower()
    if engine in ("llama.cpp", "audio.cpp") and backend == "cuda":
        if wanted.startswith("cuda-"):
            wanted = wanted[5:]
        if wanted == "cuda":
            return f"cuda-{detected.split('-', 1)[1]}" if "-" in detected else detected
        return f"cuda-{wanted}"
    return wanted


def parse_builds_for_release(
    release: dict,
    engine: str,
    backend: str | None = None,
    variant: str | None = None,
) -> list[dict]:
    """Pure parser: one GitHub release JSON -> candidate Windows x64 builds."""
    validate_engine(engine)
    tag = release.get("tag_name") or release.get("name")
    if not isinstance(tag, str) or not tag:
        return []
    assets = [a for a in (release.get("assets") or []) if isinstance(a, dict) and a.get("name")]
    by_name = {a["name"]: a for a in assets}
    builds: list[dict] = []

    if engine == "llama.cpp":
        cuda_mains: dict[str, dict] = {}
        vulkan_main = None
        for asset in assets:
            name = asset["name"]
            if m := _LLAMA_CUDA.match(name):
                cuda_mains[m.group("cuda")] = asset
            elif _LLAMA_VULKAN.match(name):
                vulkan_main = asset
        if backend in (None, "cuda"):
            for cuda_version, main in sorted(cuda_mains.items()):
                detected = f"cuda-{cuda_version}"
                if variant:
                    if _normalize_variant(engine, "cuda", variant, detected) != detected:
                        continue
                dependency = None
                for name, asset in by_name.items():
                    m = _LLAMA_CUDART.match(name)
                    if m and m.group("cuda") == cuda_version:
                        dependency = asset
                        break
                if dependency is None:
                    continue
                builds.append(
                    {
                        "engine": engine,
                        "backend": "cuda",
                        "tag": tag,
                        "variant": detected,
                        "cuda": cuda_version,
                        "assets": [main, dependency],
                        "dependencies": [dependency["name"]],
                        "required_files": [EXPECTED_MAIN_PROGRAM[engine]],
                        "expected_dependency_patterns": [],
                    }
                )
        if backend in (None, "vulkan") and vulkan_main is not None:
            detected = "vulkan"
            if not variant or _normalize_variant(engine, "vulkan", variant, detected) == detected:
                if variant and str(variant).strip().lower() != "vulkan":
                    pass
                else:
                    builds.append(
                        {
                            "engine": engine,
                            "backend": "vulkan",
                            "tag": tag,
                            "variant": detected,
                            "assets": [vulkan_main],
                            "dependencies": [],
                            "required_files": [EXPECTED_MAIN_PROGRAM[engine]],
                            "expected_dependency_patterns": [],
                        }
                    )

    elif engine == "audio.cpp":
        cuda_mains: dict[str, dict] = {}
        vulkan_main = None
        for asset in assets:
            name = asset["name"]
            if m := _AUDIO_CUDA.match(name):
                cuda_mains[m.group("cuda")] = asset
            elif _AUDIO_VULKAN.match(name):
                vulkan_main = asset
        if backend in (None, "cuda"):
            for cuda_version, main in sorted(cuda_mains.items()):
                detected = f"cuda-{cuda_version}"
                if variant and _normalize_variant(engine, "cuda", variant, detected) != detected:
                    continue
                dependency = None
                for name, asset in by_name.items():
                    m = _AUDIO_CUDART.match(name)
                    if m and m.group("cuda") == cuda_version:
                        dependency = asset
                        break
                if dependency is None:
                    continue
                builds.append(
                    {
                        "engine": engine,
                        "backend": "cuda",
                        "tag": tag,
                        "variant": detected,
                        "cuda": cuda_version,
                        "assets": [main, dependency],
                        "dependencies": [dependency["name"]],
                        "required_files": [EXPECTED_MAIN_PROGRAM[engine]],
                        "expected_dependency_patterns": [r"^cufft.*\.dll$"],
                    }
                )
        if backend in (None, "vulkan") and vulkan_main is not None:
            if not variant or _normalize_variant(engine, "vulkan", variant, "vulkan") == "vulkan":
                builds.append(
                    {
                        "engine": engine,
                        "backend": "vulkan",
                        "tag": tag,
                        "variant": "vulkan",
                        "assets": [vulkan_main],
                        "dependencies": [],
                        "required_files": [EXPECTED_MAIN_PROGRAM[engine]],
                        "expected_dependency_patterns": [],
                    }
                )

    else:  # stable-diffusion.cpp
        for asset in assets:
            name = asset["name"]
            m = _SD_MAIN.match(name)
            if not m:
                continue
            detected = m.group("variant").lower()
            build_backend = "cuda" if detected == "cuda12" else "vulkan"
            if backend is not None and backend != build_backend:
                continue
            if variant:
                wanted = str(variant).strip().lower()
                if wanted != detected:
                    continue
            build_assets = [asset]
            dependencies = []
            if build_backend == "cuda":
                dependency = None
                for other in assets:
                    if _SD_CUDART.match(other["name"]):
                        dependency = other
                        break
                if dependency is None:
                    continue
                build_assets.append(dependency)
                dependencies.append(dependency["name"])
            builds.append(
                {
                    "engine": engine,
                    "backend": build_backend,
                    "tag": tag,
                    "variant": detected,
                    "branch": m.group("branch") if "branch" in m.groupdict() else "",
                    "assets": build_assets,
                    "dependencies": dependencies,
                    "required_files": [EXPECTED_MAIN_PROGRAM[engine]],
                    "expected_dependency_patterns": [],
                }
            )
    # Dedupe identical variant/asset lists and sort deterministically.
    unique = {}
    for build in builds:
        key = (build["backend"], build["variant"], tuple(a["name"] for a in build["assets"]))
        unique[key] = build
    return list(unique.values())


def find_checksum_asset(release: dict) -> dict | None:
    for asset in release.get("assets") or []:
        name = asset.get("name") or ""
        if _CHECKSUM_NAME.search(name) and not name.lower().endswith((".zip", ".exe", ".dll", ".tar.gz")):
            return asset
    return None


def checksum_available(release: dict, build: dict) -> bool:
    if all(_asset_digest(asset) for asset in build["assets"]):
        return True
    return find_checksum_asset(release) is not None


def _api_release_url(engine: str, tag: str | None) -> str:
    repo = REPOS[engine]
    if tag and tag != "latest":
        return f"https://api.github.com/repos/{repo}/releases/tags/{tag}"
    return f"https://api.github.com/repos/{repo}/releases?per_page=30"


def load_releases(fetcher: ReleaseFetcher, engine: str, tag: str | None) -> list[dict]:
    validate_engine(engine)
    url = _api_release_url(engine, tag)
    payload = fetcher.json(url)
    if isinstance(payload, dict):
        if "tag_name" in payload:
            return [payload]
        if isinstance(payload.get("message"), str):
            if "not found" in payload["message"].lower():
                raise StoreError("NOT_FOUND", f"release {tag!r} was not found for {engine}")
            raise StoreError("DOWNLOAD_FAILED", "release service rejected the request")
        return []
    if not isinstance(payload, list):
        raise StoreError("DOWNLOAD_FAILED", "release service returned an invalid payload")
    releases = [r for r in payload if isinstance(r, dict) and r.get("tag_name")]
    if tag and tag != "latest":
        releases = [r for r in releases if r.get("tag_name") == tag]
        if not releases:
            raise StoreError("NOT_FOUND", f"release {tag!r} was not found for {engine}")
        return releases
    # GitHub's prerelease flag is not a reliable "unofficial" marker here:
    # llama.cpp publishes every bXXXX Windows service ZIP as prerelease, and
    # /releases/latest can be a source-only tag with no win-x64 assets.
    usable = []
    for release in releases:
        if release.get("draft"):
            continue
        if parse_builds_for_release(release, engine, None):
            usable.append(release)
    usable.sort(key=lambda r: (r.get("published_at") or "", int(r.get("id") or 0)), reverse=True)
    return usable


def list_releases(
    fetcher: ReleaseFetcher,
    engine: str,
    backend: str | None = None,
    tag: str | None = None,
) -> dict:
    validate_engine(engine)
    validate_backend(backend, required=False)
    releases = load_releases(fetcher, engine, tag)
    entries = []
    for release in releases:
        for build in parse_builds_for_release(release, engine, backend):
            entries.append(
                {
                    "engine": engine,
                    "tag": release.get("tag_name"),
                    "published_at": release.get("published_at"),
                    "backend": build["backend"],
                    "variant": build["variant"],
                    "assets": [
                        {
                            "name": asset.get("name"),
                            "size": int(asset.get("size") or 0),
                            "role": "main" if index == 0 else "dependency",
                        }
                        for index, asset in enumerate(build["assets"])
                    ],
                    "dependencies": build["dependencies"],
                    "total_bytes": sum(int(a.get("size") or 0) for a in build["assets"]),
                    "checksum_available": checksum_available(release, build),
                }
            )
    entries.sort(key=lambda item: (item["tag"], item["variant"]), reverse=True)
    return {"engine": engine, "backend": backend, "builds": entries}


def _release_checksums(fetcher: ReleaseFetcher, release: dict) -> dict[str, str]:
    asset = find_checksum_asset(release)
    if not asset:
        return {}
    text = fetcher.text(_asset_url(asset))
    return _parse_checksum_text(text)


def resolve_build(
    fetcher: ReleaseFetcher,
    engine: str,
    backend: str,
    tag: str,
    variant: str | None = None,
) -> dict:
    validate_engine(engine)
    validate_backend(backend)
    if not isinstance(tag, str) or not tag.strip():
        raise StoreError("INVALID_ARGUMENTS", "tag is required")
    releases = load_releases(fetcher, engine, tag.strip())
    if not isinstance(tag, str) or not tag.strip():
        raise StoreError("INVALID_ARGUMENTS", "tag is required")
    if tag.strip().lower() == "latest":
        if not releases:
            raise StoreError("NOT_FOUND", f"no release found for {engine}")
        # Resolve latest to one exact tag before returning (and before approval).
        releases = releases[:1]
    release = releases[0]
    actual_tag = release.get("tag_name")
    candidates = parse_builds_for_release(release, engine, backend, variant)
    if not candidates:
        # Distinguish missing variant from missing whole release.
        all_cuda = parse_builds_for_release(release, engine, backend, None)
        if all_cuda and variant:
            variants = ", ".join(sorted({b["variant"] for b in all_cuda}))
            raise StoreError(
                "INVALID_ARGUMENTS",
                f"variant {variant!r} is not available for {engine} {actual_tag} ({backend}); available: {variants}",
            )
        raise StoreError(
            "UNSUPPORTED_PLATFORM",
            f"release {actual_tag} has no Windows x64 {backend} service package for {engine}",
        )
    if len(candidates) > 1:
        variants = ", ".join(b["variant"] for b in candidates)
        raise StoreError(
            "INVALID_ARGUMENTS",
            f"multiple builds are available; pass variant ({variants})",
        )
    build = candidates[0]
    # Trusted checksum: per-asset GitHub digest or same-release checksum asset.
    checksums = {}
    if not all(_asset_digest(asset) for asset in build["assets"]):
        checksums = _release_checksums(fetcher, release)
    assets = []
    for asset in build["assets"]:
        name = asset["name"]
        digest = _asset_digest(asset) or checksums.get(name)
        if not digest:
            raise StoreError(
                "CHECKSUM_MISMATCH",
                f"trusted SHA-256 is not available for release asset {name}",
            )
        assets.append(
            {
                "name": name,
                "url": _asset_url(asset),
                "size": int(asset.get("size") or 0),
                "sha256": digest,
                "role": "main" if asset is build["assets"][0] else "dependency",
            }
        )
    identity = {
        "engine": engine,
        "backend": build["backend"],
        "tag": actual_tag,
        "variant": build["variant"],
        "assets": [(a["name"], a["sha256"], a["size"]) for a in assets],
    }
    runtime_id = stable_id("rt", f"{engine.split('.')[0]}-{build['backend']}", identity)
    return {
        "engine": engine,
        "backend": build["backend"],
        "tag": actual_tag,
        "variant": build["variant"],
        "runtime_id": runtime_id,
        "identity": identity,
        "assets": assets,
        "dependencies": build["dependencies"],
        "required_files": build["required_files"],
        "expected_dependency_patterns": build["expected_dependency_patterns"],
        "total_bytes": sum(a["size"] for a in assets),
        "platform": "windows-x64",
    }
