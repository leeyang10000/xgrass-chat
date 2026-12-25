#!/usr/bin/env node
// Real in-container Chromium smoke test: launches the system Chromium with its
// normal sandbox, drives CDP, waits for a rendered first frame with Chinese
// text, inserts real text input and clicks a real button. Any missing engine,
// sandbox failure or timeout exits non-zero (never treated as a skip).
import { spawn, execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import net from "node:net";

const timeoutMs = 60_000;
const fail = (message) => {
  console.error(`harness-browser-smoke: ${message}`);
  process.exit(1);
};
const timer = setTimeout(() => fail(`timed out after ${timeoutMs}ms`), timeoutMs);
timer.unref?.();

function findChromium() {
  const candidates = [
    process.env.XGRASS_SMOKE_CHROMIUM,
    "/usr/bin/chromium",
    "/usr/lib/chromium/chromium",
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (!existsSync(candidate)) continue;
    try {
      execFileSync(candidate, ["--version"], { stdio: "ignore", timeout: 5000 });
      return candidate;
    } catch {
      // Try the next exact path; absence never passes silently.
    }
  }
  fail("system Chromium not found at /usr/bin/chromium");
}

function startFixture() {
  const html = `<!doctype html><html><head><meta charset="utf-8"><title>fixture</title>
<style>body{margin:0;font-family:"Noto Sans CJK SC",sans-serif}
#go{position:fixed;left:10px;top:10px;width:160px;height:50px;font-size:18px}
#q{position:fixed;left:10px;top:80px;width:340px;height:44px;font-size:18px}
#h{position:fixed;left:10px;top:150px;font-size:22px}</style></head>
<body><button id="go" onclick="document.title='done:'+document.getElementById('q').value">确定</button>
<input id="q" oninput="document.title='typed:'+this.value" />
<h1 id="h">你好 Xgrass 中文渲染</h1></body></html>`;
  return new Promise((resolve) => {
    const server = createServer((req, res) => {
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(html);
    });
    server.listen(0, "127.0.0.1", () => {
      resolve({ server, url: `http://127.0.0.1:${server.address().port}/` });
    });
  });
}

class CdpWs {
  constructor(url) {
    this.url = new URL(url);
    this.nextId = 1;
    this.pending = new Map();
    this.events = [];
    this.waiters = [];
    this.socket = null;
    this.buffer = Buffer.alloc(0);
  }
  async connect() {
    await new Promise((resolve, reject) => {
      const socket = net.connect(
        Number(this.url.port),
        this.url.hostname,
        () => {
          const key = randomBytes(16).toString("base64");
          const path = `${this.url.pathname}${this.url.search}`;
          socket.write(
            `GET ${path} HTTP/1.1\r\nHost: ${this.url.host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
          );
          const expected = createHash("sha1")
            .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
            .digest("base64");
          let header = Buffer.alloc(0);
          const onData = (chunk) => {
            header = Buffer.concat([header, chunk]);
            const end = header.indexOf("\r\n\r\n");
            if (end === -1) return;
            const text = header.subarray(0, end).toString("utf8");
            if (!/^HTTP\/1\.1 101/i.test(text)) {
              reject(new Error("CDP websocket upgrade rejected"));
              socket.destroy();
              return;
            }
            if (!text.toLowerCase().includes(expected.toLowerCase())) {
              reject(new Error("CDP websocket accept mismatch"));
              socket.destroy();
              return;
            }
            socket.off("data", onData);
            const rest = header.subarray(end + 4);
            this.socket = socket;
            socket.on("data", (data) => this.onData(data));
            socket.on("error", (error) => reject(error));
            if (rest.length > 0) this.onData(rest);
            resolve();
          };
          socket.on("data", onData);
          socket.on("error", reject);
        },
      );
    });
  }
  onData(chunk) {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    while (this.buffer.length >= 2) {
      const opcode = this.buffer[0] & 0x0f;
      let len = this.buffer[1] & 0x7f;
      let offset = 2;
      if (len === 126) {
        if (this.buffer.length < 4) return;
        len = this.buffer.readUInt16BE(2);
        offset = 4;
      } else if (len === 127) {
        if (this.buffer.length < 10) return;
        const big = this.buffer.readBigUInt64BE(2);
        if (big > BigInt(64 * 1024 * 1024)) fail("CDP frame too large");
        len = Number(big);
        offset = 10;
      }
      if (this.buffer.length < offset + len) return;
      const payload = this.buffer.subarray(offset, offset + len);
      this.buffer = this.buffer.subarray(offset + len);
      if (opcode === 0x8) {
        this.socket?.destroy();
        fail("CDP websocket closed");
      } else if (opcode === 0x9) {
        this.sendFrame(0xa, payload);
      } else if (opcode === 0x1) {
        let message;
        try {
          message = JSON.parse(payload.toString("utf8"));
        } catch {
          continue;
        }
        if (typeof message.id === "number") {
          const entry = this.pending.get(message.id);
          if (entry) {
            this.pending.delete(message.id);
            if (message.error) {
              entry.reject(new Error(message.error.message || "CDP error"));
            } else {
              entry.resolve(message.result || {});
            }
          }
        } else {
          this.events.push(message);
          for (const waiter of [...this.waiters]) {
            if (waiter.predicate(message)) {
              this.waiters.splice(this.waiters.indexOf(waiter), 1);
              waiter.resolve(message);
            }
          }
        }
      }
    }
  }
  sendFrame(opcode, payload) {
    const mask = randomBytes(4);
    const len = payload.length;
    let header;
    if (len < 126) {
      header = Buffer.from([0x80 | opcode, 0x80 | len]);
    } else if (len < 65536) {
      header = Buffer.alloc(4);
      header[0] = 0x80 | opcode;
      header[1] = 0x80 | 126;
      header.writeUInt16BE(len, 2);
    } else {
      header = Buffer.alloc(10);
      header[0] = 0x80 | opcode;
      header[1] = 0x80 | 127;
      header.writeBigUInt64BE(BigInt(len), 2);
    }
    const masked = Buffer.alloc(len);
    for (let i = 0; i < len; i += 1) masked[i] = payload[i] ^ mask[i % 4];
    this.socket.write(Buffer.concat([header, mask, masked]));
  }
  send(method, params = {}, sessionId = undefined) {
    const id = this.nextId++;
    const message = { id, method, params };
    if (sessionId) message.sessionId = sessionId;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.sendFrame(0x1, Buffer.from(JSON.stringify(message), "utf8"));
    });
  }
  waitEvent(predicate, ms = 15_000) {
    const existing = this.events.find(predicate);
    if (existing) {
      this.events.splice(this.events.indexOf(existing), 1);
      return Promise.resolve(existing);
    }
    return new Promise((resolve, reject) => {
      const waiter = { predicate, resolve };
      this.waiters.push(waiter);
      const handle = setTimeout(() => {
        const index = this.waiters.indexOf(waiter);
        if (index !== -1) this.waiters.splice(index, 1);
        reject(new Error("CDP event timeout"));
      }, ms);
      const original = waiter.resolve;
      waiter.resolve = (value) => {
        clearTimeout(handle);
        original(value);
      };
    });
  }
  close() {
    try {
      this.socket?.destroy();
    } catch {
      // ignore
    }
  }
}

async function evaluate(ws, sessionId, expression) {
  const result = await ws.send(
    "Runtime.evaluate",
    { expression, returnByValue: true, awaitPromise: true },
    sessionId,
  );
  if (result.exceptionDetails) {
    throw new Error(result.exceptionDetails.text || "evaluation failed");
  }
  return result.result?.value;
}

async function main() {
  if (!["linux", "darwin", "win32"].includes(process.platform)) {
    fail("unsupported host platform");
  }
  const chromium = findChromium();
  const userDataDir = mkdtempSync(join(tmpdir(), "xgrass-chromium-smoke-"));
  const fixture = await startFixture();
  let child = null;
  let ws = null;
  try {
    const args = [
      "--headless=new",
      "--remote-debugging-address=127.0.0.1",
      "--remote-debugging-port=0",
      `--user-data-dir=${userDataDir}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--mute-audio",
      "--hide-scrollbars",
      "--window-size=800,600",
      "about:blank",
    ];
    child = spawn(chromium, args, { stdio: ["ignore", "ignore", "pipe"] });
    let stderr = "";
    child.stderr.on("data", (chunk) => {
      stderr = `${stderr}${chunk.toString("utf8")}`.slice(-4000);
    });
    const portFile = join(userDataDir, "DevToolsActivePort");
    let wsUrl = null;
    const deadline = Date.now() + 20_000;
    while (Date.now() < deadline) {
      if (child.exitCode !== null) {
        fail(`Chromium exited before ready (code ${child.exitCode}): ${stderr.trim()}`);
      }
      if (existsSync(portFile)) {
        const raw = readFileSync(portFile, "utf8");
        const [portLine, pathLine] = raw.split(/\r?\n/).map((line) => line.trim());
        const port = Number(portLine);
        if (Number.isInteger(port) && port > 0 && pathLine?.startsWith("/devtools/browser/")) {
          wsUrl = `ws://127.0.0.1:${port}${pathLine}`;
          break;
        }
      }
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    if (!wsUrl) fail(`Chromium did not expose DevTools: ${stderr.trim()}`);
    ws = new CdpWs(wsUrl);
    await ws.connect();
    const created = await ws.send("Target.createTarget", { url: fixture.url });
    const targetId = created.targetId;
    if (!targetId) fail("created target missing id");
    const attached = await ws.send("Target.attachToTarget", {
      targetId,
      flatten: true,
    });
    const sessionId = attached.sessionId;
    if (!sessionId) fail("target session missing id");
    await ws.send("Page.enable", {}, sessionId);
    await ws.send("Runtime.enable", {}, sessionId);
    await ws.send("Emulation.setDeviceMetricsOverride", {
      width: 800,
      height: 600,
      deviceScaleFactor: 1,
      mobile: false,
    }, sessionId);
    await ws.send("Page.navigate", { url: fixture.url }, sessionId);
    await ws.waitEvent(
      (event) =>
        event.method === "Page.loadEventFired" &&
        (!event.sessionId || event.sessionId === sessionId),
      15_000,
    );
    // Poll until the Chinese fixture heading is actually in the rendered DOM.
    let heading = "";
    for (let i = 0; i < 100; i += 1) {
      heading = await evaluate(
        ws,
        sessionId,
        "document.getElementById('h')?.textContent || ''",
      );
      if (heading.includes("你好") && heading.includes("Xgrass")) break;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (!heading.includes("你好")) fail("Chinese fixture heading did not render");
    const frame = await ws.send(
      "Page.captureScreenshot",
      { format: "png" },
      sessionId,
    );
    const png = Buffer.from(frame.data || "", "base64");
    if (
      png.length < 5000 ||
      png[0] !== 0x89 ||
      png[1] !== 0x50 ||
      png[2] !== 0x4e ||
      png[3] !== 0x47
    ) {
      fail("no real rendered first frame");
    }
    // Real text input into the focused input.
    await evaluate(ws, sessionId, "document.getElementById('q').focus()");
    await ws.send(
      "Input.insertText",
      { text: "你好Xgrass" },
      sessionId,
    );
    let typed = "";
    for (let i = 0; i < 50; i += 1) {
      typed = await evaluate(ws, sessionId, "document.title");
      if (typed === "typed:你好Xgrass") break;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (typed !== "typed:你好Xgrass") fail(`text input failed: ${typed}`);
    // Real pointer click on the button.
    const rect = await evaluate(
      ws,
      sessionId,
      "(() => { const r = document.getElementById('go').getBoundingClientRect(); return {x:r.left+r.width/2,y:r.top+r.height/2}; })()",
    );
    if (!rect || typeof rect.x !== "number" || typeof rect.y !== "number") {
      fail("button geometry unavailable");
    }
    const base = { x: rect.x, y: rect.y, button: "left", clickCount: 1 };
    await ws.send("Input.dispatchMouseEvent", { type: "mousePressed", ...base }, sessionId);
    await ws.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...base }, sessionId);
    let done = "";
    for (let i = 0; i < 50; i += 1) {
      done = await evaluate(ws, sessionId, "document.title");
      if (done === "done:你好Xgrass") break;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (done !== "done:你好Xgrass") fail(`button click failed: ${done}`);
    console.log(
      `harness-browser-smoke: ok chromium=${chromium} heading="${heading}" frameBytes=${png.length}`,
    );
  } finally {
    ws?.close();
    try {
      child?.kill("SIGTERM");
    } catch {
      // ignore
    }
    fixture.server.close();
    await new Promise((resolve) => setTimeout(resolve, 200));
    rmSync(userDataDir, { recursive: true, force: true });
  }
}

main()
  .then(() => process.exit(0))
  .catch((error) => {
    console.error(`harness-browser-smoke: ${error?.message || String(error)}`);
    process.exit(1);
  });
