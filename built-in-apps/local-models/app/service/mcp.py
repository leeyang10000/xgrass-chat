"""Streamable HTTP MCP layer: protocol translation only, same Manager."""

from __future__ import annotations

import json

from manager import ApiError
from store import StoreError

ENGINE_ENUM = ["llama.cpp", "audio.cpp", "stable-diffusion.cpp", "onnxruntime", "mili-tts", "zhima-tts", "lvdou-tts"]
INSTALLABLE_ENGINE_ENUM = ["llama.cpp", "audio.cpp", "stable-diffusion.cpp"]
MODEL_MODE_ENUM = ["chat", "vision", "embedding", "rerank", "tts", "asr", "image"]
SOURCE_ENUM = ["huggingface", "modelscope", "github"]
BACKEND_ENUM = ["cuda", "vulkan"]

REQUEST_ID_SCHEMA = {
    "type": "string",
    "description": "Optional idempotency key. Repeating the same request_id with the same content returns the same operation and never opens a second approval card.",
    "minLength": 1,
    "maxLength": 128,
}

FILE_ITEM_SCHEMA = {
    "type": "object",
    "properties": {
        "source": {"type": "string", "enum": SOURCE_ENUM},
        "repo": {"type": "string", "description": "owner/name public repository"},
        "revision": {"type": "string", "description": "Branch, tag or commit; resolved to a pinned commit before approval"},
        "path": {"type": "string", "description": "Repository-relative file path"},
        "role": {
            "type": "string",
            "description": "main/mmproj/tokenizer/config/other (llama.cpp), main/vocoder/... (audio.cpp), checkpoint/diffusion_model/vae/llm/clip/text_encoder/other (stable-diffusion.cpp), main/tokenizer/config/other/vad (onnxruntime SenseVoice + Silero VAD), main/yomi/voice (mili-tts), main/g2p/wasm/g2p_wasm (zhima-tts, lvdou-tts)",
        },
        "size": {"type": "integer", "minimum": 0},
        "sha256": {"type": "string", "pattern": "^[0-9a-fA-F]{64}$"},
    },
    "required": ["source", "repo", "path", "role"],
    "additionalProperties": False,
}


def _tool(name, description, properties=None, required=None, read_only=True):
    return {
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties or {},
            "required": required or [],
            "additionalProperties": False,
        },
        "annotations": {"readOnlyHint": bool(read_only)},
    }


TOOLS = [
    _tool(
        "runtime_releases",
        "List official Windows x64 service packages for an inference engine (llama.cpp, audio.cpp, stable-diffusion.cpp), including exact release tags, variants, dependencies and checksum availability.",
        {
            "engine": {"type": "string", "enum": INSTALLABLE_ENGINE_ENUM},
            "backend": {"type": "string", "enum": BACKEND_ENUM},
            "tag": {"type": "string", "description": "Exact release tag or 'latest'"},
        },
        ["engine"],
    ),
    _tool(
        "runtime_list",
        "List locally managed runtimes with install status, size and occupying engine instances. Works offline.",
        {"runtime_id": {"type": "string"}},
    ),
    _tool(
        "model_catalog",
        "List bundled preset models (download files, supported runtimes[], default runtime, start endpoint). A model may list more than one runtime. These appear in Model Center for one-click download. Works offline.",
        {"catalog_id": {"type": "string", "description": "Optional preset id such as sensevoice-small or mili-tts"}},
    ),
    _tool(
        "model_files",
        "List public files in a Hugging Face, ModelScope, or GitHub repository with size, SHA-256 / local_only verification and pagination cursor.",
        {
            "source": {"type": "string", "enum": SOURCE_ENUM},
            "repo": {"type": "string"},
            "revision": {"type": "string"},
            "prefix": {"type": "string"},
            "cursor": {"type": "string"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200},
        },
        ["source", "repo"],
    ),
    _tool(
        "model_list",
        "List locally managed models with engine, mode, components, status and occupying instances.",
        {
            "model_id": {"type": "string"},
            "engine": {"type": "string", "enum": ENGINE_ENUM},
        },
    ),
    _tool(
        "operation_status",
        "Read one operation in the current app generation: approval state, linked download_id or instance_id, result or stable error.",
        {"operation_id": {"type": "string"}},
        ["operation_id"],
    ),
    _tool(
        "download_status",
        "Read one or all download tasks: phase, bytes, current file, failure and resume conditions.",
        {"download_id": {"type": "string"}},
    ),
    _tool(
        "engine_status",
        "Read one or all inference engine instances: phase, models, backend, load mode, ready loopback address or failure reason.",
        {"instance_id": {"type": "string"}},
    ),
    _tool(
        "runtime_install",
        "Request approval to install an official runtime build. Returns operation_id and pending_approval; poll operation_status for the download_id, then download_status until completed.",
        {
            "engine": {"type": "string", "enum": INSTALLABLE_ENGINE_ENUM},
            "backend": {"type": "string", "enum": BACKEND_ENUM},
            "tag": {"type": "string", "description": "Exact official release tag or 'latest' (resolved to an exact tag before approval)"},
            "variant": {"type": "string", "description": "Required when multiple CUDA builds exist, e.g. cuda-12.4; vulkan builds use variant 'vulkan'"},
            "request_id": REQUEST_ID_SCHEMA,
        },
        ["engine", "backend", "tag"],
        read_only=False,
    ),
    _tool(
        "runtime_delete",
        "Request approval to delete one managed runtime. Fails with RESOURCE_BUSY while an instance or download uses it.",
        {"runtime_id": {"type": "string"}, "request_id": REQUEST_ID_SCHEMA},
        ["runtime_id"],
        read_only=False,
    ),
    _tool(
        "model_download",
        "Request approval to download and verify a model from Hugging Face, ModelScope, or GitHub. Pass catalog_id from model_catalog for a preset, or name/engine/mode/files for a custom model. Returns operation_id and pending_approval; poll operation_status for download_id, then download_status.",
        {
            "catalog_id": {"type": "string", "description": "Bundled preset id from model_catalog (sensevoice-small, mili-tts, zhima-tts, lvdou-tts). When set, name/engine/mode/files are not required."},
            "name": {"type": "string", "minLength": 1, "maxLength": 80},
            "engine": {"type": "string", "enum": ENGINE_ENUM},
            "mode": {"type": "string", "enum": MODEL_MODE_ENUM},
            "files": {"type": "array", "items": FILE_ITEM_SCHEMA, "minItems": 1, "maxItems": 64},
            "family": {"type": "string", "description": "Required audio family for audio.cpp, or sensevoice for onnxruntime ASR"},
            "task": {"type": "string", "description": "Audio task (must equal tts/asr mode)"},
            "request_id": REQUEST_ID_SCHEMA,
        },
        read_only=False,
    ),
    _tool(
        "model_delete",
        "Request approval to delete one managed model. Fails with RESOURCE_BUSY while an instance or download uses it.",
        {"model_id": {"type": "string"}, "request_id": REQUEST_ID_SCHEMA},
        ["model_id"],
        read_only=False,
    ),
    _tool(
        "download_cancel",
        "Request approval to cancel an active model or runtime download. Partial data stays resumable when a trusted SHA-256 is known.",
        {"download_id": {"type": "string"}, "request_id": REQUEST_ID_SCHEMA},
        ["download_id"],
        read_only=False,
    ),
    _tool(
        "engine_start",
        "Request approval to start an inference instance from a verified runtime and ready model(s). Returns operation_id and pending_approval; poll operation_status for instance_id, then engine_status until ready and read its loopback address.",
        {
            "runtime_id": {"type": "string"},
            "model_ids": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 16},
            "port": {"type": "integer", "minimum": 1024, "maximum": 65535},
            "request_id": REQUEST_ID_SCHEMA,
        },
        ["runtime_id", "model_ids"],
        read_only=False,
    ),
    _tool(
        "engine_stop",
        "Request approval to stop one engine instance (its process tree only). Read engine_status afterwards to confirm stopped.",
        {"instance_id": {"type": "string"}, "request_id": REQUEST_ID_SCHEMA},
        ["instance_id"],
        read_only=False,
    ),
]

TOOL_METHODS = {
    "runtime_releases": "runtime_releases",
    "runtime_list": "runtime_list",
    "model_files": "model_files",
    "model_catalog": "model_catalog",
    "model_list": "model_list",
    "operation_status": "operation_status",
    "download_status": "download_status",
    "engine_status": "engine_status",
    "runtime_install": "runtime_install",
    "runtime_delete": "runtime_delete",
    "model_download": "model_download",
    "model_delete": "model_delete",
    "download_cancel": "download_cancel",
    "engine_start": "engine_start",
    "engine_stop": "engine_stop",
}


class McpHandler:
    def __init__(self, manager):
        self.manager = manager

    def tools(self) -> list[dict]:
        return [dict(tool) for tool in TOOLS]

    def call_tool(self, name: str, arguments: dict) -> dict:
        if not isinstance(arguments, dict):
            return {"content": [{"type": "text", "text": "INVALID_ARGUMENTS: arguments must be an object"}], "isError": True}
        method_name = TOOL_METHODS.get(name)
        if method_name is None:
            return {"content": [{"type": "text", "text": f"INVALID_ARGUMENTS: unknown tool {name}"}], "isError": True}
        try:
            result = getattr(self.manager, method_name)(dict(arguments))
            text = json.dumps(result, ensure_ascii=False, indent=2)
            return {"content": [{"type": "text", "text": text}], "isError": False}
        except ApiError as exc:
            return {"content": [{"type": "text", "text": f"{exc.code}: {exc.message}"}], "isError": True}
        except StoreError as exc:
            return {"content": [{"type": "text", "text": f"{exc.code}: {exc.message}"}], "isError": True}
        except Exception as exc:  # noqa: BLE001
            return {"content": [{"type": "text", "text": f"SERVICE_FAILED: {type(exc).__name__}"}], "isError": True}

    def handle_message(self, message, headers: dict | None = None):
        """Process one JSON-RPC message. Returns (http_status, payload_or_none)."""
        if isinstance(message, list):
            responses = []
            for item in message:
                status, payload = self.handle_message(item, headers)
                if status != 202 and payload is not None:
                    responses.append(payload)
            if not responses:
                return 202, None
            return 200, responses
        if not isinstance(message, dict):
            return 400, {"jsonrpc": "2.0", "id": None, "error": {"code": -32600, "message": "Invalid Request"}}
        msg_id = message.get("id")
        method = message.get("method")
        params = message.get("params") if isinstance(message.get("params"), dict) else {}
        if message.get("jsonrpc") != "2.0" or not isinstance(method, str):
            return 400, {"jsonrpc": "2.0", "id": msg_id, "error": {"code": -32600, "message": "Invalid Request"}}
        if method == "notifications/initialized" or (msg_id is None and method.startswith("notifications/")):
            return 202, None
        if msg_id is None:
            return 202, None
        if method == "initialize":
            return 200, {
                "jsonrpc": "2.0",
                "id": msg_id,
                "result": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {"tools": {"listChanged": False}},
                    "serverInfo": {"name": "local-models", "version": "0.1.2"},
                },
            }
        if method == "ping":
            return 200, {"jsonrpc": "2.0", "id": msg_id, "result": {}}
        if method == "tools/list":
            return 200, {"jsonrpc": "2.0", "id": msg_id, "result": {"tools": self.tools()}}
        if method == "tools/call":
            name = params.get("name")
            if not isinstance(name, str):
                return 200, {
                    "jsonrpc": "2.0",
                    "id": msg_id,
                    "result": {"content": [{"type": "text", "text": "INVALID_ARGUMENTS: tool name is required"}], "isError": True},
                }
            arguments = params.get("arguments") if params.get("arguments") is not None else {}
            result = self.call_tool(name, arguments)
            return 200, {"jsonrpc": "2.0", "id": msg_id, "result": result}
        return 200, {
            "jsonrpc": "2.0",
            "id": msg_id,
            "error": {"code": -32601, "message": "Method not found"},
        }
