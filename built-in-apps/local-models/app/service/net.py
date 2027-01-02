"""Small HTTPS client with strict host/redirect validation (stdlib only)."""

from __future__ import annotations

import http.client
import ipaddress
import json
import socket
import ssl
import urllib.parse
import urllib.request
from typing import Callable

USER_AGENT = "xgrass-local-models/0.1"
MAX_REDIRECTS = 5
DEFAULT_TIMEOUT = 30


class NetError(Exception):
    def __init__(self, code: str, message: str, status: int | None = None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.status = status


def _host_matches(host: str, allowed) -> bool:
    host = host.lower().rstrip(".")
    for item in allowed:
        if isinstance(item, str):
            if host == item:
                return True
        elif callable(item):
            if item(host):
                return True
    return False


def validate_https_url(url: str, allowed_hosts) -> urllib.parse.SplitResult:
    try:
        parsed = urllib.parse.urlsplit(url)
    except ValueError as exc:
        raise NetError("DOWNLOAD_FAILED", f"invalid URL: {exc}") from None
    if parsed.scheme != "https":
        raise NetError("DOWNLOAD_FAILED", "only HTTPS URLs are allowed")
    if parsed.username or parsed.password:
        raise NetError("DOWNLOAD_FAILED", "credentials in URLs are not allowed")
    host = (parsed.hostname or "").lower()
    if not host:
        raise NetError("DOWNLOAD_FAILED", "URL is missing a host")
    # Reject IP literals and loopback/private names outright.
    try:
        ip = ipaddress.ip_address(host)
        if ip.is_private or ip.is_loopback or ip.is_link_local or ip.is_reserved or ip.is_multicast:
            raise NetError("DOWNLOAD_FAILED", "URL host is not a public address")
        if not _host_matches(host, allowed_hosts):
            raise NetError("DOWNLOAD_FAILED", "URL host is not an allowed source")
    except ValueError:
        if host in ("localhost",) or host.endswith(".localhost") or host.endswith(".local"):
            raise NetError("DOWNLOAD_FAILED", "URL host is not a public host")
        if not _host_matches(host, allowed_hosts):
            raise NetError("DOWNLOAD_FAILED", "URL host is not an allowed source")
    port = parsed.port
    if port not in (None, 443):
        raise NetError("DOWNLOAD_FAILED", "only the default HTTPS port is allowed")
    if parsed.fragment:
        raise NetError("DOWNLOAD_FAILED", "URL fragments are not allowed")
    return parsed


class _LimitedRedirectHandler(urllib.request.HTTPRedirectHandler):
    max_redirections = MAX_REDIRECTS

    def __init__(self, allowed_hosts):
        super().__init__()
        self.allowed_hosts = allowed_hosts
        self.hops = 0

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        self.hops += 1
        if self.hops > MAX_REDIRECTS:
            raise NetError("DOWNLOAD_FAILED", "too many redirects")
        validate_https_url(newurl, self.allowed_hosts)
        new = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new is None:
            return None
        # Never forward credentials/cookies across a redirect.
        for name in list(new.header_items()):
            if name[0].lower() in ("authorization", "cookie", "proxy-authorization"):
                new.remove_header(name[0])
        return new


def _opener_for(allowed_hosts, use_proxy: bool = True):
    handlers = []
    if use_proxy:
        handlers.append(urllib.request.ProxyHandler())
    else:
        handlers.append(urllib.request.ProxyHandler({}))
    handlers.append(_LimitedRedirectHandler(allowed_hosts))
    return urllib.request.build_opener(*handlers)


class Response:
    def __init__(self, raw):
        self.raw = raw
        self.status = getattr(raw, "status", None) or raw.getcode()
        self.headers = raw.headers
        self.url = raw.geturl()

    def read(self, size: int = -1) -> bytes:
        return self.raw.read(size)

    def close(self) -> None:
        try:
            self.raw.close()
        except Exception:
            pass


def open_https(
    url: str,
    allowed_hosts,
    *,
    method: str = "GET",
    headers: dict | None = None,
    timeout: float = DEFAULT_TIMEOUT,
    use_proxy: bool = True,
) -> Response:
    validate_https_url(url, allowed_hosts)
    request_headers = {
        "User-Agent": USER_AGENT,
        "Accept": "application/json, application/octet-stream;q=0.9, */*;q=0.1",
        "Accept-Encoding": "identity",
    }
    if headers:
        request_headers.update(headers)
    request = urllib.request.Request(url, headers=request_headers, method=method)
    handler = _opener_for(allowed_hosts, use_proxy=use_proxy)
    try:
        raw = handler.open(request, timeout=timeout)
        return Response(raw)
    except NetError:
        raise
    except urllib.error.HTTPError as exc:
        # HTTPError is also a response; callers need status codes such as 206/416.
        return Response(exc)
    except urllib.error.URLError as exc:
        reason = getattr(exc, "reason", exc)
        raise NetError("DOWNLOAD_FAILED", f"network request failed: {type(reason).__name__}") from None
    except (socket.timeout, TimeoutError):
        raise NetError("DOWNLOAD_FAILED", "network request timed out") from None
    except ssl.SSLError:
        raise NetError("DOWNLOAD_FAILED", "TLS negotiation failed") from None
    except OSError as exc:
        raise NetError("DOWNLOAD_FAILED", f"network request failed: {type(exc).__name__}") from None


def read_json_response(
    url: str,
    allowed_hosts,
    *,
    max_bytes: int = 4 * 1024 * 1024,
    timeout: float = DEFAULT_TIMEOUT,
    use_proxy: bool = True,
):
    response = open_https(url, allowed_hosts, headers={"Accept": "application/json"}, timeout=timeout, use_proxy=use_proxy)
    try:
        status = response.status
        body = response.read(max_bytes + 1)
        content_type = (response.headers.get("Content-Type") or "").lower()
    finally:
        response.close()
    if len(body) > max_bytes:
        raise NetError("DOWNLOAD_FAILED", "source response is too large", status)
    if status < 200 or status >= 300:
        raise NetError("DOWNLOAD_FAILED", f"source returned HTTP {status}", status)
    if "text/html" in content_type or body.lstrip()[:1] in (b"<",):
        raise NetError("DOWNLOAD_FAILED", "source returned an HTML page instead of data", status)
    try:
        return json.loads(body.decode("utf-8"))
    except (ValueError, UnicodeDecodeError):
        raise NetError("DOWNLOAD_FAILED", "source returned invalid JSON", status) from None


class HostApiError(Exception):
    def __init__(self, code: str, message: str, status: int | None = None):
        super().__init__(message)
        self.code = code
        self.message = message
        self.status = status


class HostApi:
    """Loopback Host API client. Never uses proxies or follows redirects."""

    def __init__(self, base_url: str, token: str):
        parsed = urllib.parse.urlsplit(base_url or "")
        if parsed.scheme != "http" or parsed.hostname != "127.0.0.1" or not parsed.port:
            raise HostApiError("SERVICE_FAILED", "host API URL is not a loopback HTTP endpoint")
        if not token:
            raise HostApiError("SERVICE_FAILED", "app service token is missing")
        self.host = parsed.hostname
        self.port = parsed.port
        self.base_path = parsed.path.rstrip("/")
        self.token = token

    def request(self, capability: str, method: str = "GET", body=None, timeout: float = 135.0):
        payload = None
        headers = {
            "Authorization": f"Bearer {self.token}",
            "Accept": "application/json",
            "Connection": "close",
        }
        if body is not None:
            payload = json.dumps(body, ensure_ascii=False).encode("utf-8")
            headers["Content-Type"] = "application/json"
            headers["Content-Length"] = str(len(payload))
        path = f"{self.base_path}/{urllib.parse.quote(capability, safe='')}"
        connection = http.client.HTTPConnection(self.host, self.port, timeout=timeout)
        try:
            connection.request(method, path, body=payload, headers=headers)
            response = connection.getresponse()
            data = response.read(1024 * 1024)
            status = response.status
            content_type = (response.getheader("Content-Type") or "").lower()
        except (OSError, http.client.HTTPException) as exc:
            raise HostApiError("SERVICE_FAILED", f"host API is unreachable: {type(exc).__name__}") from None
        finally:
            try:
                connection.close()
            except Exception:
                pass
        if "text/html" in content_type:
            raise HostApiError("APPROVAL_DENIED", "host API returned an unexpected page", status)
        try:
            parsed = json.loads(data.decode("utf-8")) if data else {}
        except (ValueError, UnicodeDecodeError):
            raise HostApiError("SERVICE_FAILED", "host API returned invalid JSON", status) from None
        if status < 200 or status >= 300:
            error = parsed.get("error") if isinstance(parsed, dict) else None
            code = error.get("code") if isinstance(error, dict) else "HOST_API_ERROR"
            message = error.get("message") if isinstance(error, dict) else f"HTTP {status}"
            raise HostApiError(str(code or "HOST_API_ERROR"), str(message or f"HTTP {status}"), status)
        return parsed

    def identity(self):
        return self.request("identity.read", "GET", None, timeout=10.0)

    def approval_request(self, payload: dict, timeout: float = 135.0):
        return self.request("approval.request", "POST", payload, timeout=timeout)

    def asr_url(self) -> str:
        return f"http://{self.host}:{self.port}/api/asr"

    def tts_url(self) -> str:
        return f"http://{self.host}:{self.port}/api/tts"

    def onnx_load(self, payload: dict):
        return self.request("onnx.load", "POST", payload, timeout=135.0)

    def onnx_unload(self, payload: dict):
        return self.request("onnx.unload", "POST", payload, timeout=10.0)

    def tts_load(self, payload: dict):
        return self.request("tts.load", "POST", payload, timeout=135.0)

    def tts_unload(self, payload: dict):
        return self.request("tts.unload", "POST", payload, timeout=10.0)

    def tts_status(self):
        return self.request("tts.voice", "GET", None, timeout=10.0)

    def tts_set_voice(self, payload: dict):
        return self.request("tts.voice", "POST", payload, timeout=10.0)


def fetch_json(url: str, allowed_hosts):
    return read_json_response(url, allowed_hosts)


def github_allowed_hosts():
    return (
        "github.com",
        "api.github.com",
        "raw.githubusercontent.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
        "github-releases.githubusercontent.com",
        lambda host: host.endswith("githubusercontent.com"),
    )


def huggingface_allowed_hosts():
    return (
        "huggingface.co",
        lambda host: host.endswith(".huggingface.co"),
        "hf.co",
        lambda host: host.endswith(".hf.co"),
    )


def modelscope_allowed_hosts():
    return (
        "modelscope.cn",
        lambda host: host.endswith(".modelscope.cn"),
        lambda host: host == "aliyuncs.com" or host.endswith(".aliyuncs.com"),
    )


def allowed_hosts_for(source: str):
    if source == "huggingface":
        return huggingface_allowed_hosts()
    if source == "modelscope":
        return modelscope_allowed_hosts()
    if source == "github":
        return github_allowed_hosts()
    raise NetError("INVALID_ARGUMENTS", f"unsupported source {source!r}")
