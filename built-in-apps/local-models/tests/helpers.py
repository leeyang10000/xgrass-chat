"""Offline test doubles and fixtures for the Local Models app tests."""

from __future__ import annotations

import io
import json
import os
import sys
import tempfile
import threading
import time
import zipfile
from pathlib import Path

SERVICE_DIR = Path(__file__).resolve().parent.parent / "app" / "service"
if str(SERVICE_DIR) not in sys.path:
    sys.path.insert(0, str(SERVICE_DIR))

from net import HostApiError  # noqa: E402


class FakeHostApi:
    """Programmable approval.request / identity.read host double."""

    def __init__(self):
        self.generation = 1
        self.identity_calls = 0
        self.fail_identity = False
        self.approval_calls = []
        self.behavior = "allow"
        self._lock = threading.Lock()
        self.gate = None
        self.identity_change_on_approval = None
        self.host_calls = []
        self.loaded_onnx = {}
        self.loaded_tts = {}
        self.tts_voice = "suqing"
        self.tts_mix = {
            "pitch": 0,
            "range": 1,
            "tract": 1,
            "speed": 1,
            "cord": 1,
            "air": 1,
            "shake": 0,
            "crowd": 1,
            "place": "none",
        }
        self.onnx_error = None
        self.onnx_load_hold = False
        self.onnx_load_entered = threading.Event()
        self.onnx_load_release = threading.Event()

    def asr_url(self):
        return "http://127.0.0.1:9/api/asr"

    def tts_url(self):
        return "http://127.0.0.1:9/api/tts"

    def request(self, capability, method="GET", body=None, timeout=135.0):
        with self._lock:
            self.host_calls.append({"capability": capability, "method": method, "body": dict(body or {})})
            if self.onnx_error:
                raise HostApiError(self.onnx_error[0], self.onnx_error[1])
            if capability == "onnx.load":
                model_id = (body or {}).get("modelId")
                self.loaded_onnx[model_id] = dict(body or {})
                return {"modelId": model_id, "family": "sensevoice", "mode": "asr", "loaded": True}
            if capability == "onnx.unload":
                model_id = (body or {}).get("modelId")
                removed = model_id in self.loaded_onnx
                self.loaded_onnx.pop(model_id, None)
                return {"modelId": model_id, "unloaded": removed}
            if capability == "tts.load":
                model_id = (body or {}).get("modelId")
                self.loaded_tts[model_id] = dict(body or {})
                return {"modelId": model_id, "loaded": True}
            if capability == "tts.unload":
                model_id = (body or {}).get("modelId")
                removed = model_id in self.loaded_tts
                self.loaded_tts.pop(model_id, None)
                return {"modelId": model_id, "unloaded": removed}
            if capability == "tts.voice":
                if method == "GET":
                    return {
                        "engine": "mili-tts",
                        "voice": self.tts_voice,
                        "mix": dict(self.tts_mix),
                        "ready": bool(self.loaded_tts),
                        "loaded": bool(self.loaded_tts),
                        "voices": [
                            {"id": "suqing", "nameZh": "苏晴", "nameEn": "Suqing", "gender": "female", "ready": True},
                            {"id": "linxi", "nameZh": "林溪", "nameEn": "Linxi", "gender": "female", "ready": True},
                            {"id": "luchuan", "nameZh": "陆川", "nameEn": "Luchuan", "gender": "male", "ready": True},
                        ],
                    }
                voice = ((body or {}).get("voice") or "suqing").strip()
                self.tts_voice = voice or "suqing"
                mix = (body or {}).get("mix")
                if isinstance(mix, dict):
                    self.tts_mix.update(mix)
                return {"voice": self.tts_voice, "mix": dict(self.tts_mix)}
            raise HostApiError("UNSUPPORTED", f"unknown capability {capability}")

    def onnx_load(self, payload):
        self.onnx_load_entered.set()
        if self.onnx_load_hold:
            self.onnx_load_release.wait(timeout=5)
        return self.request("onnx.load", "POST", payload, timeout=135.0)

    def onnx_unload(self, payload):
        return self.request("onnx.unload", "POST", payload, timeout=10.0)

    def tts_load(self, payload):
        return self.request("tts.load", "POST", payload, timeout=135.0)

    def tts_unload(self, payload):
        return self.request("tts.unload", "POST", payload, timeout=10.0)

    def tts_status(self):
        return self.request("tts.voice", "GET", None, timeout=10.0)

    def tts_set_voice(self, payload):
        return self.request("tts.voice", "POST", payload, timeout=10.0)

    def identity(self):
        with self._lock:
            self.identity_calls += 1
            if self.fail_identity:
                raise HostApiError("SERVICE_FAILED", "host unavailable")
            return {
                "app": {"key": "release:local-models", "id": "local-models", "name": "Local Models", "channel": "release"},
                "generation": self.generation,
                "protocolVersion": 1,
                "capabilities": ["identity.read", "approval.request", "onnx.load", "onnx.unload", "tts.load", "tts.unload", "tts.voice"],
            }

    def approve_payload(self, payload, decision="allow"):
        return {
            "requestId": payload["requestId"],
            "generation": payload["generation"],
            "operationDigest": payload["operationDigest"],
            "decision": decision,
            "app": {"key": "release:local-models", "id": "local-models", "name": "Local Models"},
        }

    def approval_request(self, payload, timeout: float = 135.0):
        with self._lock:
            self.approval_calls.append(dict(payload))
        behavior = self.behavior
        if callable(behavior):
            return behavior(self, payload)
        if behavior == "gate":
            event = self.gate
            if event is not None:
                event.wait(10)
        if behavior == "timeout":
            raise HostApiError("APPROVAL_TIMEOUT", "approval request timed out")
        if behavior == "deny":
            return self.approve_payload(payload, "deny")
        if behavior == "denied_error":
            raise HostApiError("APPROVAL_DENIED", "denied")
        if behavior == "error":
            raise HostApiError("SERVICE_FAILED", "approval channel failed")
        if self.identity_change_on_approval is not None:
            self.generation = self.identity_change_on_approval
            self.identity_change_on_approval = None
        return self.approve_payload(payload, "allow")


class FakeResponse:
    def __init__(self, status, body=b"", headers=None, delay=0.0):
        self.status = status
        self._body = body
        self.headers = {str(k).lower(): str(v) for k, v in (headers or {}).items()}
        self._stream = io.BytesIO(body)
        self.closed = False
        self.delay = delay

    def read(self, size=-1):
        if self.delay:
            time.sleep(self.delay)
        return self._stream.read(size)

    def close(self):
        self.closed = True


class FakeWeb:
    """Tiny range-aware fake HTTP origin keyed by URL."""

    def __init__(self):
        self.files = {}
        self.calls = []
        self.html_urls = set()
        self.truncate_first = False
        self._truncated = set()
        self.delay = 0.0
        self.ignore_range = False
        self.force_416 = False

    def add(self, url, content: bytes):
        self.files[url] = content

    def open(self, url, headers, timeout):
        headers = {str(k).lower(): str(v) for k, v in (headers or {}).items()}
        self.calls.append({"url": url, "headers": dict(headers)})
        if url in self.html_urls:
            return FakeResponse(200, b"<html>error</html>", {"Content-Type": "text/html"})
        content = self.files.get(url)
        if content is None:
            return FakeResponse(404, b"missing")
        if self.truncate_first and url not in self._truncated and len(content) > 4:
            self._truncated.add(url)
            half = max(1, len(content) // 2)
            # Simulate an abrupt interruption by giving a shorter body and a
            # content-length larger than what is read, then failing net-style.
            return _TruncatedResponse(content[:half], len(content))
        range_header = headers.get("range")
        if range_header and not self.ignore_range and range_header.startswith("bytes="):
            start_text = range_header[6:].split("-", 1)[0]
            try:
                start = int(start_text)
            except ValueError:
                start = 0
            if start >= len(content):
                return FakeResponse(
                    416,
                    b"",
                    {"Content-Range": f"bytes */{len(content)}"},
                )
            body = content[start:]
            return FakeResponse(
                206,
                body,
                {
                    "Content-Range": f"bytes {start}-{len(content) - 1}/{len(content)}",
                    "Content-Length": str(len(body)),
                    "Content-Type": "application/octet-stream",
                },
                delay=self.delay,
            )
        return FakeResponse(
            200,
            content,
            {"Content-Length": str(len(content)), "Content-Type": "application/octet-stream"},
            delay=self.delay,
        )


class _TruncatedResponse(FakeResponse):
    def __init__(self, partial: bytes, declared_total: int):
        super().__init__(200, b"", {"Content-Length": str(declared_total), "Content-Type": "application/octet-stream"})
        self._partial = partial
        self._sent = False

    def read(self, size=-1):
        if not self._sent:
            self._sent = True
            return self._partial[: size if size and size > 0 else None]
        raise TimeoutError("simulated idle timeout")


def make_zip(files: dict[str, bytes]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in files.items():
            archive.writestr(name, content)
    return buffer.getvalue()


def temp_dir(label="local-models"):
    return Path(tempfile.mkdtemp(prefix=f"local-models-test-{label}-"))


def wait_until(predicate, timeout=5.0, interval=0.02):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(interval)
    return predicate()


def json_response(payload):
    return 200, {"content-type": "application/json"}, json.dumps(payload).encode("utf-8")


def model_release_fixture(engine="llama.cpp"):
    if engine == "llama.cpp":
        return {
            "tag_name": "b5000",
            "published_at": "2026-01-02T00:00:00Z",
            "draft": False,
            "prerelease": False,
            "assets": [
                {
                    "name": "llama-b5000-bin-win-cuda-12.4-x64.zip",
                    "size": 1000,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b5000/llama-b5000-bin-win-cuda-12.4-x64.zip",
                    "digest": "sha256:" + "1" * 64,
                },
                {
                    "name": "cudart-llama-bin-win-cuda-12.4-x64.zip",
                    "size": 200,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b5000/cudart-llama-bin-win-cuda-12.4-x64.zip",
                    "digest": "sha256:" + "2" * 64,
                },
                {
                    "name": "llama-b5000-bin-win-vulkan-x64.zip",
                    "size": 900,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b5000/llama-b5000-bin-win-vulkan-x64.zip",
                    "digest": "sha256:" + "3" * 64,
                },
            ],
        }
    if engine == "audio.cpp":
        return {
            "tag_name": "v0.2.0",
            "published_at": "2026-01-01T00:00:00Z",
            "draft": False,
            "prerelease": False,
            "assets": [
                {
                    "name": "audio-v0.2.0-bin-windows-x64-cuda12.4.zip",
                    "size": 500,
                    "browser_download_url": "https://github.com/0xShug0/audio.cpp/releases/download/v0.2.0/audio-v0.2.0-bin-windows-x64-cuda12.4.zip",
                    "digest": "sha256:" + "4" * 64,
                },
                {
                    "name": "audio-v0.2.0-cudart-windows-x64-cuda12.4.zip",
                    "size": 100,
                    "browser_download_url": "https://github.com/0xShug0/audio.cpp/releases/download/v0.2.0/audio-v0.2.0-cudart-windows-x64-cuda12.4.zip",
                    "digest": "sha256:" + "5" * 64,
                },
                {
                    "name": "audio-v0.2.0-bin-windows-x64-vulkan.zip",
                    "size": 480,
                    "browser_download_url": "https://github.com/0xShug0/audio.cpp/releases/download/v0.2.0/audio-v0.2.0-bin-windows-x64-vulkan.zip",
                    "digest": "sha256:" + "6" * 64,
                },
            ],
        }
    return {
        "tag_name": "master-abc1234",
        "published_at": "2026-01-01T00:00:00Z",
        "draft": False,
        "prerelease": False,
        "assets": [
            {
                "name": "sd-master-abc1234-bin-win-cuda12-x64.zip",
                "size": 800,
                "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-abc1234/sd-master-abc1234-bin-win-cuda12-x64.zip",
                "digest": "sha256:" + "7" * 64,
            },
            {
                "name": "cudart-sd-bin-win-cu12-x64.zip",
                "size": 150,
                "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-abc1234/cudart-sd-bin-win-cu12-x64.zip",
                "digest": "sha256:" + "8" * 64,
            },
            {
                "name": "sd-master-abc1234-bin-win-vulkan-x64.zip",
                "size": 750,
                "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-abc1234/sd-master-abc1234-bin-win-vulkan-x64.zip",
                "digest": "sha256:" + "9" * 64,
            },
        ],
    }


def fake_release_fetcher(models=None):
    """ReleaseFetcher-compatible object serving fixture build metadata."""
    from releases import ReleaseFetcher

    by_repo = {}
    for engine in ("llama.cpp", "audio.cpp", "stable-diffusion.cpp"):
        by_repo[engine] = (models or {}).get(engine, model_release_fixture(engine))

    def fetch_json(url):
        for engine, release in by_repo.items():
            repo = {"llama.cpp": "ggml-org/llama.cpp", "audio.cpp": "0xShug0/audio.cpp", "stable-diffusion.cpp": "leejet/stable-diffusion.cpp"}[engine]
            if f"/repos/{repo}/releases" in url:
                if "/tags/" in url:
                    tag = url.rsplit("/", 1)[-1]
                    if release.get("tag_name") == tag:
                        return release
                    return {"message": "Not Found"}
                return [release]
        raise AssertionError(f"unexpected release URL {url}")

    return ReleaseFetcher(fetch_json=fetch_json, fetch_text=lambda url: "")


class FakeProcess:
    instances = []
    fail_start = False

    def __init__(self, command, cwd, env=None, log_path=None):
        self.command = list(command)
        self.cwd = Path(cwd)
        self.env = env
        self.log_path = Path(log_path) if log_path else None
        self.started = False
        self.alive = False
        self.terminated = False
        self.exit_code = None
        self.terminate_calls = 0
        self.pid = 4242 + len(FakeProcess.instances)
        FakeProcess.instances.append(self)

    def start(self):
        if FakeProcess.fail_start:
            raise OSError("cannot spawn")
        self.started = True
        self.alive = True
        if self.log_path:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self.log_path.write_text("fake engine starting\n", encoding="utf-8")
        return self

    def is_alive(self):
        return self.alive

    def poll(self):
        if self.alive:
            return None
        return self.exit_code if self.exit_code is not None else 0

    def terminate(self, timeout=3.0):
        self.terminate_calls += 1
        self.terminated = True
        self.alive = False
        self.exit_code = 1

    def wait(self, timeout=None):
        return self.poll()


def fake_zip_download_setup(web: FakeWeb, engine: str, backend: str = "cuda", tag: str | None = None, variant: str | None = None, release=None):
    """Add matching runtime zips to FakeWeb for a fixture release and return build."""
    from net import NetError  # noqa: F401
    from releases import ReleaseFetcher, resolve_build

    release = release if release is not None else model_release_fixture(engine)
    tag = tag or release["tag_name"]
    if engine == "llama.cpp":
        if backend == "cuda":
            main_name = "llama-b5000-bin-win-cuda-12.4-x64.zip"
            dep_name = "cudart-llama-bin-win-cuda-12.4-x64.zip"
            main = make_zip({"llama-server.exe": b"fake llama server", "ggml-cuda.dll": b"ggml"})
            dep = make_zip({"cudart64_12.dll": b"cudart"})
        else:
            main_name = "llama-b5000-bin-win-vulkan-x64.zip"
            dep_name = None
            main = make_zip({"llama-server.exe": b"fake llama vulkan", "ggml-vulkan.dll": b"vk"})
            dep = b""
    elif engine == "audio.cpp":
        if backend == "cuda":
            main_name = "audio-v0.2.0-bin-windows-x64-cuda12.4.zip"
            dep_name = "audio-v0.2.0-cudart-windows-x64-cuda12.4.zip"
            main = make_zip({"audiocpp_server.exe": b"fake audio", "audio.dll": b"a"})
            dep = make_zip({"cufft64_11.dll": b"cufft"})
        else:
            main_name = "audio-v0.2.0-bin-windows-x64-vulkan.zip"
            dep_name = None
            main = make_zip({"audiocpp_server.exe": b"fake audio vulkan"})
            dep = b""
    else:
        if backend == "cuda":
            main_name = "sd-master-abc1234-bin-win-cuda12-x64.zip"
            dep_name = "cudart-sd-bin-win-cu12-x64.zip"
            main = make_zip({"sd-server.exe": b"fake sd"})
            dep = make_zip({"cudart64_12.dll": b"cudart"})
        else:
            main_name = "sd-master-abc1234-bin-win-vulkan-x64.zip"
            dep_name = None
            main = make_zip({"sd-server.exe": b"fake sd vulkan"})
            dep = b""
    asset_by_name = {a["name"]: a for a in release["assets"]}
    main_url = asset_by_name[main_name]["browser_download_url"]
    web.add(main_url, main)
    # Update fixture digest/size to match actual zip bytes so verification passes.
    import hashlib

    asset_by_name[main_name]["digest"] = "sha256:" + hashlib.sha256(main).hexdigest()
    asset_by_name[main_name]["size"] = len(main)
    if dep_name:
        dep_url = asset_by_name[dep_name]["browser_download_url"]
        web.add(dep_url, dep)
        asset_by_name[dep_name]["digest"] = "sha256:" + hashlib.sha256(dep).hexdigest()
        asset_by_name[dep_name]["size"] = len(dep)
    fetcher = fake_release_fetcher({engine: release})
    build = resolve_build(fetcher, engine, backend, tag, variant)
    return build, fetcher


def cleanup_dir(path: Path) -> None:
    import shutil

    try:
        shutil.rmtree(path, ignore_errors=True)
    except Exception:
        pass
