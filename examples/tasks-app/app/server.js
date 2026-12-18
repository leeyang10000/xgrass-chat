"use strict";

// Same-origin URL-mode UI service plus a fixed-upstream SSE forwarder.
// Upstream is always XGRASS_AGENT_URL + this app's own XGRASS_APP_KEY; request
// parameters can never choose another target URL. No wildcard CORS is enabled.
const http = require("http");
const fs = require("fs");
const path = require("path");
const store = require(path.join(__dirname, "lib", "store.js"));

const port = Number(process.argv[2] || 18765);
const uiDir = path.join(__dirname, "ui");

function keyPath() {
  const key = process.env.XGRASS_APP_KEY || "release:tasks-app";
  const parts = key.split(":");
  if (parts[0] === "release" && parts.length === 2) {
    return "release/" + encodeURIComponent(parts[1]);
  }
  if (parts[0] === "dev" && parts.length === 3) {
    return (
      "dev/" +
      encodeURIComponent(parts[1]) +
      "/" +
      encodeURIComponent(parts[2])
    );
  }
  throw new Error("unexpected XGRASS_APP_KEY");
}

function upstreamBase() {
  const base = process.env.XGRASS_AGENT_URL;
  if (!base || !/^http:\/\/127\.0\.0\.1:\d+$/.test(base)) {
    throw new Error("XGRASS_AGENT_URL must be a loopback gateway URL");
  }
  return base;
}

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
  });
  res.end(body);
}

function readJson(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    req.on("data", (chunk) => {
      size += chunk.length;
      if (size > 64 * 1024) {
        reject(store.appError("PAYLOAD_TOO_LARGE", "request body is too large"));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      if (chunks.length === 0) return resolve({});
      try {
        resolve(JSON.parse(Buffer.concat(chunks).toString("utf8")));
      } catch (_error) {
        reject(store.appError("INVALID_ARGUMENTS", "invalid JSON body"));
      }
    });
    req.on("error", reject);
  });
}

function errorStatus(code) {
  if (code === "NOT_FOUND") return 404;
  if (code === "CONFLICT") return 409;
  if (code === "PAYLOAD_TOO_LARGE") return 413;
  if (code === "BUSY") return 429;
  if (code === "INTERNAL") return 500;
  return 400;
}

function serveStatic(res, relative) {
  const file = path.join(uiDir, relative);
  if (!file.startsWith(uiDir) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    sendJson(res, 404, { error: { code: "NOT_FOUND", message: "not found" } });
    return;
  }
  const ext = path.extname(file).toLowerCase();
  const types = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
  };
  res.writeHead(200, {
    "Content-Type": types[ext] || "application/octet-stream",
    "Cache-Control": "no-cache",
    "X-Content-Type-Options": "nosniff",
  });
  fs.createReadStream(file).pipe(res);
}

function forwardHostSse(req, res, suffix) {
  const incoming = new URL(req.url, "http://127.0.0.1");
  const target = new URL(
    "/apps/" + keyPath() + "/host/" + suffix,
    upstreamBase()
  );
  const headers = { Accept: "text/event-stream" };
  if (req.headers["last-event-id"]) {
    headers["Last-Event-ID"] = String(req.headers["last-event-id"]);
  } else if (incoming.searchParams.get("lastEventId")) {
    target.searchParams.set(
      "lastEventId",
      incoming.searchParams.get("lastEventId")
    );
  }
  const upstream = http.get(target, { headers }, (response) => {
    res.writeHead(response.statusCode || 502, {
      "Content-Type": response.headers["content-type"] || "text/event-stream",
      "Cache-Control": "no-cache, no-transform",
      Connection: "keep-alive",
      "X-Accel-Buffering": "no",
    });
    response.pipe(res);
  });
  upstream.on("error", () => {
    if (!res.headersSent) {
      sendJson(res, 502, {
        error: { code: "UPSTREAM", message: "host gateway is unavailable" },
      });
    } else {
      res.end();
    }
  });
  req.on("close", () => upstream.destroy());
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://127.0.0.1");
  const pathname = url.pathname;

  if (req.method === "GET" && pathname === "/health") {
    res.writeHead(200, { "Content-Type": "text/plain" });
    res.end("ok");
    return;
  }
  if (req.method === "GET" && pathname === "/host/activity/events") {
    forwardHostSse(req, res, "activity/events");
    return;
  }
  if (req.method === "GET" && pathname === "/host/settings/events") {
    forwardHostSse(req, res, "settings/events");
    return;
  }
  if (req.method === "GET" && pathname === "/host/settings") {
    const target = new URL(
      "/apps/" + keyPath() + "/host/settings",
      upstreamBase()
    );
    http
      .get(target, (upstream) => {
        res.writeHead(upstream.statusCode || 502, {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
        });
        upstream.pipe(res);
      })
      .on("error", () =>
        sendJson(res, 502, {
          error: { code: "UPSTREAM", message: "host gateway is unavailable" },
        })
      );
    return;
  }
  if (req.method === "GET" && pathname === "/") {
    serveStatic(res, "index.html");
    return;
  }
  if (req.method === "GET" && pathname.startsWith("/ui/")) {
    serveStatic(res, pathname.slice("/ui/".length));
    return;
  }
  if (req.method === "GET" && pathname === "/api/tasks") {
    try {
      sendJson(res, 200, store.list());
    } catch (error) {
      sendJson(res, errorStatus(error.code), {
        error: { code: error.code || "INTERNAL", message: error.message },
      });
    }
    return;
  }
  if (req.method === "POST" && pathname === "/api/tasks") {
    try {
      const input = await readJson(req);
      sendJson(res, 201, store.create(input));
    } catch (error) {
      sendJson(res, errorStatus(error.code), {
        error: { code: error.code || "INTERNAL", message: error.message },
      });
    }
    return;
  }
  const taskMatch = pathname.match(/^\/api\/tasks\/([^/]+)$/);
  if (taskMatch && req.method === "GET") {
    try {
      const id = decodeURIComponent(taskMatch[1]);
      sendJson(res, 200, store.get({ id }));
    } catch (error) {
      sendJson(res, errorStatus(error.code), {
        error: { code: error.code || "INTERNAL", message: error.message },
      });
    }
    return;
  }
  if (taskMatch && req.method === "PATCH") {
    try {
      const input = await readJson(req);
      input.id = decodeURIComponent(taskMatch[1]);
      sendJson(res, 200, store.update(input));
    } catch (error) {
      sendJson(res, errorStatus(error.code), {
        error: { code: error.code || "INTERNAL", message: error.message },
      });
    }
    return;
  }
  if (pathname.startsWith("/api/")) {
    sendJson(res, 404, { error: { code: "NOT_FOUND", message: "unknown route" } });
    return;
  }
  serveStatic(res, pathname.slice(1));
});

server.listen(port, "127.0.0.1");
