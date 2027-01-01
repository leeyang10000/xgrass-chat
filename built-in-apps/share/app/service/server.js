"use strict";

const http = require("http");
const { URL } = require("url");
const Lib = require("./lib");

const appId = process.env.XGRASS_APP_ID || "share";
const port = Number(process.env.XGRASS_SERVICE_PORT || process.env.PORT || 0);
const dataDir = process.env.XGRASS_APP_DATA;
if (!dataDir) {
  console.error("XGRASS_APP_DATA is required");
  process.exit(1);
}
if (!port) {
  console.error("XGRASS_SERVICE_PORT is required");
  process.exit(1);
}

const store = Lib.createStore(dataDir);
const clients = new Set();
const MAX_JSON = 1_200_000;
const MAX_BODY = Lib.MAX_FILE_BYTES + 64 * 1024;
const MAX_MCP = 24 * 1024 * 1024;

function sendJson(res, status, body) {
  const payload = JSON.stringify(body);
  res.writeHead(status, {
    "content-type": "application/json; charset=utf-8",
    "content-length": Buffer.byteLength(payload),
    "cache-control": "no-store",
    "x-content-type-options": "nosniff",
  });
  res.end(payload);
}

function sendError(res, error) {
  const code = error && error.code ? error.code : "SERVICE_FAILED";
  sendJson(res, Lib.statusFor(code), { code, message: String((error && error.message) || error) });
}

function readBody(req, limit) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on("data", (chunk) => {
      total += chunk.length;
      if (total > limit) {
        const error = new Error("request body is too large");
        error.code = "PAYLOAD_TOO_LARGE";
        req.destroy();
        reject(error);
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => resolve(Buffer.concat(chunks)));
    req.on("error", reject);
  });
}

async function hostApi(capability, method, body) {
  const base = process.env.XGRASS_HOST_API_URL;
  if (!base) throw new Error("XGRASS_HOST_API_URL is not configured");
  const response = await fetch(`${base}/${encodeURIComponent(capability)}`, {
    method: method || (body ? "POST" : "GET"),
    headers: {
      authorization: `Bearer ${process.env.XGRASS_APP_TOKEN || ""}`,
      "content-type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let parsed = null;
  try {
    parsed = text ? JSON.parse(text) : null;
  } catch {
    parsed = null;
  }
  if (!response.ok) {
    const errBody = (parsed && parsed.error) || {};
    const error = new Error(`${errBody.code || "HOST_API_ERROR"}: ${errBody.message || text || response.status}`);
    error.status = response.status;
    error.code = errBody.code;
    throw error;
  }
  return parsed;
}

function broadcast(event, data) {
  const payload = `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
  for (const res of clients) {
    try {
      res.write(payload);
    } catch {
      clients.delete(res);
    }
  }
}

function snapshot() {
  return store.snapshot();
}

function contentDisposition(name) {
  const ascii = String(name).replace(/[^\x20-\x7e]/g, "_").replace(/"/g, "");
  const encoded = encodeURIComponent(name);
  return `attachment; filename="${ascii}"; filename*=UTF-8''${encoded}`;
}

const tools = [
  {
    name: "focus",
    description:
      "Show the built-in Share panel. Display only: it never returns pad text, file contents or access tokens.",
    inputSchema: {
      type: "object",
      properties: {
        fileId: { type: "string", description: "Optional shared-file id to mention; omit to just bring Share forward." },
      },
      additionalProperties: false,
    },
    readOnly: true,
    async call(args) {
      if (args && typeof args !== "object") {
        return { success: false, text: "INVALID_ARGUMENTS: arguments must be an object" };
      }
      try {
        await hostApi("ui.show", "POST", {});
        return { success: true, text: "Share focus requested" };
      } catch (error) {
        return { success: false, text: String(error.message || error) };
      }
    },
  },
  {
    name: "pad_read",
    description: "Read the node-local shared notepad. Every client of this node sees the same text.",
    inputSchema: { type: "object", additionalProperties: false },
    readOnly: true,
    async call() {
      return { success: true, text: JSON.stringify(store.readPad(), null, 2) };
    },
  },
  {
    name: "pad_write",
    description: "Replace the node-local shared notepad. Last write wins; other clients receive the new text over SSE.",
    inputSchema: {
      type: "object",
      properties: { text: { type: "string", description: "Full pad contents." } },
      required: ["text"],
      additionalProperties: false,
    },
    async call(args) {
      const pad = await store.exclusive(() => store.writePad(args.text));
      broadcast("pad", pad);
      return { success: true, text: JSON.stringify(pad, null, 2) };
    },
  },
  {
    name: "files_list",
    description: "List files in the node-local shared drop. Returns id, name, size, mime and updatedAt only.",
    inputSchema: { type: "object", additionalProperties: false },
    readOnly: true,
    async call() {
      return { success: true, text: JSON.stringify({ files: store.listFiles() }, null, 2) };
    },
  },
  {
    name: "files_get",
    description:
      "Read one shared file by id. UTF-8 text under 200 KiB is returned inline; larger or binary files return metadata only.",
    inputSchema: {
      type: "object",
      properties: { id: { type: "string", description: "File id from files_list." } },
      required: ["id"],
      additionalProperties: false,
    },
    readOnly: true,
    async call(args) {
      const { meta, body } = store.getFile(String(args.id || ""));
      return { success: true, text: JSON.stringify(Lib.filePreview(meta, body), null, 2) };
    },
  },
  {
    name: "files_put",
    description:
      "Create or replace a shared file on this node. Same name overwrites. Pass text for UTF-8, or contentBase64 for binary.",
    inputSchema: {
      type: "object",
      properties: {
        name: { type: "string", description: "File name, no path." },
        text: { type: "string", description: "UTF-8 contents. Ignored when contentBase64 is set." },
        contentBase64: { type: "string", description: "Base64 file bytes." },
        mime: { type: "string" },
      },
      required: ["name"],
      additionalProperties: false,
    },
    async call(args) {
      let body;
      if (args.contentBase64 != null) {
        if (typeof args.contentBase64 !== "string") {
          return { success: false, text: "INVALID_ARGUMENTS: contentBase64 must be a string" };
        }
        body = Buffer.from(args.contentBase64, "base64");
      } else if (args.text != null) {
        if (typeof args.text !== "string") {
          return { success: false, text: "INVALID_ARGUMENTS: text must be a string" };
        }
        body = Buffer.from(args.text, "utf8");
      } else {
        return { success: false, text: "INVALID_ARGUMENTS: text or contentBase64 is required" };
      }
      const meta = await store.exclusive(() =>
        store.putFile(args.name, body, args.mime || (args.contentBase64 ? "application/octet-stream" : "text/plain")),
      );
      broadcast("files", { files: store.listFiles() });
      return { success: true, text: JSON.stringify(meta, null, 2) };
    },
  },
  {
    name: "files_delete",
    description: "Delete one shared file by id.",
    inputSchema: {
      type: "object",
      properties: { id: { type: "string" } },
      required: ["id"],
      additionalProperties: false,
    },
    async call(args) {
      await store.exclusive(() => store.deleteFile(String(args.id || "")));
      broadcast("files", { files: store.listFiles() });
      return { success: true, text: "deleted" };
    },
  },
];

function mcpTools() {
  return tools.map((tool) => ({
    name: tool.name,
    description: tool.description,
    inputSchema: tool.inputSchema,
    annotations: { readOnlyHint: Boolean(tool.readOnly) },
  }));
}

async function callNamedTool(name, args) {
  const tool = tools.find((item) => item.name === name);
  if (!tool) return { success: false, text: `unknown tool ${name}` };
  try {
    return await tool.call(args || {});
  } catch (error) {
    return { success: false, text: `${error.code || "SERVICE_FAILED"}: ${error.message || error}` };
  }
}

async function handleMcp(req, res) {
  if (req.method === "GET") {
    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-store",
      connection: "keep-alive",
    });
    res.write(": mcp stream\n\n");
    return;
  }
  if (req.method === "DELETE") {
    res.writeHead(200);
    res.end();
    return;
  }
  if (req.method !== "POST") {
    sendJson(res, 405, { error: "method_not_allowed" });
    return;
  }
  let message;
  try {
    message = JSON.parse((await readBody(req, MAX_MCP)).toString("utf8"));
  } catch (error) {
    if (error && error.code === "PAYLOAD_TOO_LARGE") {
      sendError(res, error);
      return;
    }
    sendJson(res, 400, { jsonrpc: "2.0", id: null, error: { code: -32700, message: "Parse error" } });
    return;
  }
  const id = message.id;
  if (message.method === "notifications/initialized" || id === undefined) {
    res.writeHead(202);
    res.end();
    return;
  }
  if (message.method === "initialize") {
    sendJson(res, 200, {
      jsonrpc: "2.0",
      id,
      result: {
        protocolVersion: "2025-03-26",
        capabilities: { tools: {} },
        serverInfo: { name: `${appId}-service`, version: "0.1.0" },
      },
    });
    return;
  }
  if (message.method === "ping") {
    sendJson(res, 200, { jsonrpc: "2.0", id, result: {} });
    return;
  }
  if (message.method === "tools/list") {
    sendJson(res, 200, { jsonrpc: "2.0", id, result: { tools: mcpTools() } });
    return;
  }
  if (message.method === "tools/call") {
    const params = message.params || {};
    const outcome = await callNamedTool(params.name, params.arguments || {});
    sendJson(res, 200, {
      jsonrpc: "2.0",
      id,
      result: { content: [{ type: "text", text: outcome.text }], isError: !outcome.success },
    });
    return;
  }
  sendJson(res, 200, { jsonrpc: "2.0", id, error: { code: -32601, message: "Method not found" } });
}

function handleEvents(req, res) {
  if (req.method !== "GET") {
    sendJson(res, 405, { code: "INVALID_ARGUMENTS", message: "method not allowed" });
    return;
  }
  res.writeHead(200, {
    "content-type": "text/event-stream; charset=utf-8",
    "cache-control": "no-store",
    connection: "keep-alive",
    "x-accel-buffering": "no",
  });
  res.write("event: snapshot\ndata: " + JSON.stringify(snapshot()) + "\n\n");
  clients.add(res);
  const ping = setInterval(() => {
    try {
      res.write(": ping\n\n");
    } catch {
      clearInterval(ping);
    }
  }, 15000);
  req.on("close", () => {
    clearInterval(ping);
    clients.delete(res);
    try {
      res.end();
    } catch {
      /* ignore */
    }
  });
}

async function handleApi(req, res, url) {
  const pathname = url.pathname;
  if (pathname === "/v1/pad") {
    if (req.method === "GET") {
      sendJson(res, 200, store.readPad());
      return;
    }
    if (req.method === "PUT") {
      const raw = await readBody(req, MAX_JSON);
      let body;
      try {
        body = raw.length ? JSON.parse(raw.toString("utf8")) : {};
      } catch {
        sendJson(res, 400, { code: "INVALID_ARGUMENTS", message: "request body must be valid JSON" });
        return;
      }
      const pad = await store.exclusive(() => store.writePad(body.text));
      broadcast("pad", pad);
      sendJson(res, 200, pad);
      return;
    }
    sendJson(res, 405, { code: "INVALID_ARGUMENTS", message: "method not allowed" });
    return;
  }
  if (pathname === "/v1/files") {
    if (req.method === "GET") {
      sendJson(res, 200, { files: store.listFiles() });
      return;
    }
    if (req.method === "PUT" || req.method === "POST") {
      const name = url.searchParams.get("name") || req.headers["x-share-name"];
      const mime = req.headers["content-type"] || "application/octet-stream";
      const body = await readBody(req, MAX_BODY);
      const meta = await store.exclusive(() => store.putFile(name, body, mime));
      broadcast("files", { files: store.listFiles() });
      sendJson(res, 200, meta);
      return;
    }
    sendJson(res, 405, { code: "INVALID_ARGUMENTS", message: "method not allowed" });
    return;
  }
  const fileMatch = pathname.match(/^\/v1\/files\/([a-f0-9]{16})$/);
  if (fileMatch) {
    const id = fileMatch[1];
    if (req.method === "GET") {
      const { meta, body } = store.getFile(id);
      res.writeHead(200, {
        "content-type": meta.mime || "application/octet-stream",
        "content-length": body.length,
        "content-disposition": contentDisposition(meta.name),
        "cache-control": "no-store",
        "x-content-type-options": "nosniff",
      });
      res.end(body);
      return;
    }
    if (req.method === "DELETE") {
      await store.exclusive(() => store.deleteFile(id));
      broadcast("files", { files: store.listFiles() });
      sendJson(res, 200, { ok: true });
      return;
    }
    sendJson(res, 405, { code: "INVALID_ARGUMENTS", message: "method not allowed" });
    return;
  }
  sendJson(res, 404, { code: "NOT_FOUND", message: "not found" });
}

http
  .createServer(async (req, res) => {
    try {
      const url = new URL(req.url, `http://127.0.0.1:${port}`);
      if (url.pathname === "/health") {
        sendJson(res, 200, { ok: true, appId, pid: process.pid, service: "share" });
        return;
      }
      if (url.pathname === "/mcp") {
        await handleMcp(req, res);
        return;
      }
      if (url.pathname === "/v1/events") {
        handleEvents(req, res);
        return;
      }
      await handleApi(req, res, url);
    } catch (error) {
      if (!res.headersSent) sendError(res, error);
    }
  })
  .listen(port, "127.0.0.1", () => {
    console.log(`${appId} service listening on 127.0.0.1:${port}`);
  });
