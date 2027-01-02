#!/usr/bin/env python3
"""Local Models app co-process service: UI API + Streamable HTTP MCP.

Only binds 127.0.0.1:$XGRASS_SERVICE_PORT. Never writes under the app tree,
never exposes host tokens or MCP credentials, and never performs inference.
"""

from __future__ import annotations

import sys

sys.dont_write_bytecode = True

import json
import os
import re
import signal
import threading
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

# Local modules live next to this script; importing them never writes bytecode
# because dont_write_bytecode is already set.
sys.path.insert(0, str(Path(__file__).resolve().parent))

from manager import ApiError, Manager  # noqa: E402
from mcp import McpHandler  # noqa: E402
from net import HostApi, HostApiError  # noqa: E402
from store import StoreError, sanitize_error  # noqa: E402

MAX_ACTION_BODY = 64 * 1024
MAX_MCP_BODY = 512 * 1024


class MissingHostApi:
    def identity(self):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def approval_request(self, payload, timeout: float = 135.0):
        raise HostApiError("APPROVAL_DENIED", "approval channel is not available")

    def asr_url(self) -> str:
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def tts_url(self) -> str:
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def onnx_load(self, payload: dict):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def onnx_unload(self, payload: dict):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def tts_load(self, payload: dict):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def tts_unload(self, payload: dict):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def tts_status(self):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")

    def tts_set_voice(self, payload: dict):
        raise HostApiError("SERVICE_FAILED", "host API is not configured")


def _error_status(code: str) -> int:
    if code in ("INVALID_ARGUMENTS", "UNSUPPORTED_PLATFORM", "MODEL_INCOMPATIBLE"):
        return 400
    if code == "NOT_FOUND":
        return 404
    if code in ("RESOURCE_BUSY", "CONFLICT", "PORT_IN_USE"):
        return 409
    if code == "RATE_LIMITED":
        return 429
    if code in ("APPROVAL_DENIED", "APPROVAL_TIMEOUT"):
        return 403
    if code in ("CHECKSUM_MISMATCH", "DOWNLOAD_FAILED", "START_TIMEOUT", "PROCESS_EXITED"):
        return 422
    if code == "APP_STOPPED":
        return 409
    return 500


def make_handler(manager: Manager, mcp: McpHandler, port: int):
    class Handler(BaseHTTPRequestHandler):
        server_version = "local-models"
        sys_version = ""
        protocol_version = "HTTP/1.1"

        def version_string(self):
            return "local-models"

        def log_message(self, fmt, *args):  # keep logs minimal and path-free
            try:
                sys.stderr.write(f"[local-models] {self.command} {self._safe_path()}\n")
                sys.stderr.flush()
            except Exception:
                pass

        def _safe_path(self) -> str:
            try:
                path = urllib.parse.urlsplit(self.path).path
                if path.startswith("/v1/actions/"):
                    return "/v1/actions/<action>"
                return path[:80]
            except Exception:
                return "-"

        def _send(self, status: int, body: bytes | None, content_type: str = "application/json; charset=utf-8", extra: dict | None = None):
            if body is None:
                body = b""
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Referrer-Policy", "no-referrer")
            if extra:
                for key, value in extra.items():
                    self.send_header(key, value)
            self.end_headers()
            if self.command != "HEAD" and body:
                try:
                    self.wfile.write(body)
                    self.wfile.flush()
                except OSError:
                    pass

        def _json(self, status: int, payload, extra: dict | None = None):
            data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
            self._send(status, data, "application/json; charset=utf-8", extra)

        def _error(self, status: int, code: str, message: str):
            self._json(status, {"code": code, "message": message})

        def _check_origin_and_host(self) -> bool:
            host = (self.headers.get("Host") or "").strip().lower()
            if host not in (f"127.0.0.1:{port}", f"localhost:{port}", f"[::1]:{port}"):
                self._error(421, "INVALID_ARGUMENTS", "unexpected Host header")
                return False
            if (self.headers.get("Sec-Fetch-Site") or "").strip().lower() == "cross-site":
                self._error(403, "UNAUTHORIZED", "cross-site requests are not allowed")
                return False
            origin = self.headers.get("Origin")
            if origin:
                try:
                    parsed = urllib.parse.urlsplit(origin)
                    origin_host = (parsed.hostname or "").lower()
                    if parsed.scheme not in ("http", "https") or origin_host not in ("127.0.0.1", "localhost", "::1"):
                        self._error(403, "UNAUTHORIZED", "cross-site origins are not allowed")
                        return False
                except ValueError:
                    self._error(403, "UNAUTHORIZED", "invalid Origin header")
                    return False
            return True

        def _content_type_ok(self) -> bool:
            ctype = (self.headers.get("Content-Type") or "").split(";", 1)[0].strip().lower()
            if ctype != "application/json":
                self._error(415, "INVALID_ARGUMENTS", "Content-Type must be application/json")
                return False
            return True

        def _read_body(self, limit: int) -> bytes | None:
            transfer_encoding = (self.headers.get("Transfer-Encoding") or "").lower()
            if "chunked" in transfer_encoding:
                # The harness gateway streams request bodies without a
                # Content-Length (chunked Transfer-Encoding). Read bounded
                # chunks and reject anything over the endpoint limit.
                chunks = []
                total = 0
                try:
                    while True:
                        line = self.rfile.readline(128)
                        if not line:
                            raise ValueError("unexpected end of chunked body")
                        size_part = line.split(b";", 1)[0].strip()
                        size = int(size_part, 16)
                        if size < 0:
                            raise ValueError("negative chunk")
                        if size == 0:
                            # Consume optional trailers until the blank line.
                            while True:
                                trailer = self.rfile.readline(1024)
                                if not trailer or trailer in (b"\r\n", b"\n"):
                                    break
                            break
                        total += size
                        if total > limit:
                            self.close_connection = True
                            self._error(413, "PAYLOAD_TOO_LARGE", "request body is too large")
                            return None
                        chunk = self.rfile.read(size)
                        if len(chunk) != size:
                            raise ValueError("truncated chunk")
                        chunks.append(chunk)
                        ending = self.rfile.read(2)
                        if ending != b"\r\n":
                            raise ValueError("invalid chunk terminator")
                except (ValueError, OSError):
                    self.close_connection = True
                    self._error(400, "INVALID_ARGUMENTS", "invalid chunked request body")
                    return None
                return b"".join(chunks)
            raw_length = self.headers.get("Content-Length")
            if raw_length is None:
                return b""
            try:
                length = int(raw_length)
            except ValueError:
                self._error(400, "INVALID_ARGUMENTS", "invalid Content-Length")
                return None
            if length < 0:
                self._error(400, "INVALID_ARGUMENTS", "invalid Content-Length")
                return None
            if length > limit:
                self.close_connection = True
                self._error(413, "PAYLOAD_TOO_LARGE", "request body is too large")
                return None
            body = self.rfile.read(length)
            return body

        def _dispatch(self, method: str):
            if not self._check_origin_and_host():
                return
            parsed = urllib.parse.urlsplit(self.path)
            path = parsed.path
            if path == "/health":
                if method != "GET":
                    self._error(405, "INVALID_ARGUMENTS", "method not allowed")
                    return
                self._json(200, {"ok": True, "service": "local-models", "pid": os.getpid()})
                return
            if path == "/mcp":
                self._handle_mcp(method)
                return
            if path == "/v1/state":
                if method != "GET":
                    self._error(405, "INVALID_ARGUMENTS", "method not allowed")
                    return
                try:
                    self._json(200, manager.state())
                except ApiError as exc:
                    self._error(_error_status(exc.code), exc.code, exc.message)
                except StoreError as exc:
                    self._error(_error_status(exc.code), exc.code, sanitize_error(exc.message, manager.store.root))
                return
            if path == "/v1/events":
                if method != "GET":
                    self._error(405, "INVALID_ARGUMENTS", "method not allowed")
                    return
                self._handle_events()
                return
            if path.startswith("/v1/actions/"):
                action = path[len("/v1/actions/") :]
                if not re.fullmatch(r"[a-z_]{1,64}", action):
                    self._error(404, "NOT_FOUND", "unknown action")
                    return
                if method != "POST":
                    self._error(405, "INVALID_ARGUMENTS", "method not allowed")
                    return
                if not self._content_type_ok():
                    return
                body = self._read_body(MAX_ACTION_BODY)
                if body is None:
                    return
                try:
                    args = json.loads(body.decode("utf-8")) if body else {}
                except (ValueError, UnicodeDecodeError):
                    self._error(400, "INVALID_ARGUMENTS", "request body must be valid JSON")
                    return
                if not isinstance(args, dict):
                    self._error(400, "INVALID_ARGUMENTS", "request body must be a JSON object")
                    return
                try:
                    result = manager.execute_action(action, args)
                    self._json(200, result)
                except ApiError as exc:
                    self._error(_error_status(exc.code), exc.code, exc.message)
                except StoreError as exc:
                    self._error(_error_status(exc.code), exc.code, sanitize_error(exc.message, manager.store.root))
                except Exception as exc:  # noqa: BLE001
                    self._error(500, "SERVICE_FAILED", f"internal error: {type(exc).__name__}")
                return
            self._error(404, "NOT_FOUND", "not found")

        def _handle_events(self):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            self.end_headers()
            try:
                self.wfile.write(b"event: ready\ndata: {}\n\n")
                self.wfile.flush()
            except OSError:
                return
            self.close_connection = True
            try:
                last_revision = manager.revision
                last_heartbeat = time.monotonic()
                while True:
                    time.sleep(0.5)
                    revision = manager.revision
                    if revision != last_revision:
                        last_revision = revision
                        payload = json.dumps({"revision": revision}, ensure_ascii=False)
                        self.wfile.write(f"event: state\ndata: {payload}\n\n".encode("utf-8"))
                        self.wfile.flush()
                        last_heartbeat = time.monotonic()
                    elif time.monotonic() - last_heartbeat >= 15:
                        self.wfile.write(b": keepalive\n\n")
                        self.wfile.flush()
                        last_heartbeat = time.monotonic()
            except (OSError, ValueError):
                return

        def _handle_mcp(self, method: str):
            if method == "GET":
                # Optional Streamable HTTP SSE stream; no server-initiated data.
                self.close_connection = True
                self._send(200, b": local-models mcp stream\n\n", "text/event-stream", {"Connection": "close"})
                return
            if method == "DELETE":
                self._send(200, b"")
                return
            if method != "POST":
                self._error(405, "INVALID_ARGUMENTS", "method not allowed")
                return
            server_header = (self.headers.get("x-xgrass-mcp-server") or "").strip()
            task_header = (self.headers.get("x-xgrass-task-id") or "").strip()
            generation_header = (self.headers.get("x-xgrass-generation") or "").strip()
            if server_header != "models" or not re.fullmatch(r"[0-9]{1,18}", task_header) or int(task_header) <= 0:
                self._error(403, "UNAUTHORIZED", "MCP context headers are invalid")
                return
            if not re.fullmatch(r"[0-9]{1,18}", generation_header):
                self._error(409, "APP_STOPPED", "MCP generation header is invalid")
                return
            try:
                current_generation = manager.ensure_generation()
            except (ApiError, HostApiError) as exc:
                self._error(503, "SERVICE_FAILED", getattr(exc, "message", "generation unavailable"))
                return
            if int(generation_header) != current_generation:
                self._error(409, "APP_STOPPED", "MCP request is from an old app generation")
                return
            if not self._content_type_ok():
                return
            body = self._read_body(MAX_MCP_BODY)
            if body is None:
                return
            try:
                message = json.loads(body.decode("utf-8"))
            except (ValueError, UnicodeDecodeError):
                self._json(400, {"jsonrpc": "2.0", "id": None, "error": {"code": -32700, "message": "Parse error"}})
                return
            status, payload = mcp.handle_message(
                message,
                {
                    "x-xgrass-task-id": task_header,
                    "x-xgrass-generation": generation_header,
                    "x-xgrass-mcp-server": server_header,
                },
            )
            if payload is None:
                self._send(status, b"")
            else:
                self._json(status, payload)

        def do_GET(self):
            self._dispatch("GET")

        def do_HEAD(self):
            self._dispatch("GET")

        def do_POST(self):
            self._dispatch("POST")

        def do_DELETE(self):
            self._dispatch("DELETE")

        def do_PUT(self):
            self._dispatch("PUT")

        def do_PATCH(self):
            self._dispatch("PATCH")

        def do_OPTIONS(self):
            # No wildcard CORS; same-origin only.
            self._error(405, "INVALID_ARGUMENTS", "method not allowed")

    return Handler


def _required_env() -> tuple[int, Path, str]:
    raw_port = os.environ.get("XGRASS_SERVICE_PORT") or os.environ.get("PORT")
    if not raw_port or not raw_port.isdigit():
        raise SystemExit("local-models: XGRASS_SERVICE_PORT is missing or invalid")
    port = int(raw_port)
    if port < 1 or port > 65535:
        raise SystemExit("local-models: XGRASS_SERVICE_PORT is out of range")
    data_root = os.environ.get("XGRASS_APP_DATA")
    if not data_root:
        raise SystemExit("local-models: XGRASS_APP_DATA is missing")
    path = Path(data_root)
    if not path.is_absolute():
        raise SystemExit("local-models: XGRASS_APP_DATA must be an absolute path")
    try:
        path.mkdir(parents=True, exist_ok=True)
    except OSError as exc:
        raise SystemExit(f"local-models: cannot create app data directory: {exc}") from None
    app_id = os.environ.get("XGRASS_APP_ID")
    if app_id and app_id != "local-models":
        raise SystemExit("local-models: unexpected XGRASS_APP_ID")
    return port, path, app_id or "local-models"


def build_host_api():
    base = os.environ.get("XGRASS_HOST_API_URL")
    token = os.environ.get("XGRASS_APP_TOKEN")
    if not base or not token:
        return MissingHostApi()
    try:
        return HostApi(base, token)
    except HostApiError:
        return MissingHostApi()


def main() -> int:
    port, data_root, _app_id = _required_env()
    host_api = build_host_api()
    manager = Manager(data_root, host_api)
    mcp = McpHandler(manager)
    server = ThreadingHTTPServer(("127.0.0.1", port), make_handler(manager, mcp, port))
    server.daemon_threads = True

    def _shutdown(_signum=None, _frame=None):
        threading.Thread(target=server.shutdown, daemon=True).start()

    try:
        signal.signal(signal.SIGTERM, _shutdown)
        signal.signal(signal.SIGINT, _shutdown)
    except (ValueError, OSError):
        pass
    print(f"local-models service listening on 127.0.0.1:{port}", flush=True)
    try:
        server.serve_forever(poll_interval=0.3)
    finally:
        try:
            server.server_close()
        except Exception:
            pass
        manager.clean_exit()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
