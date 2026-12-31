'use strict';
// Reference protocol fixture service. Serves the static UI API, an in-process
// Streamable HTTP MCP endpoint and uses the declared Host API capabilities.
const http = require('http');
const fs = require('fs');
const path = require('path');

const port = Number(process.env.XGRASS_SERVICE_PORT || process.env.PORT || 0);
const dataDir = process.env.XGRASS_APP_DATA;
const appDir = process.env.XGRASS_APP_DIR;
const state = { calls: 0, startedAt: Date.now() };

if (dataDir) {
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(
    path.join(dataDir, 'service.json'),
    JSON.stringify(
      {
        pid: process.pid,
        port,
        key: process.env.XGRASS_APP_KEY,
        serviceId: process.env.XGRASS_SERVICE_ID,
      },
      null,
      2,
    ),
  );
}

function sendJson(res, status, body) {
  const payload = JSON.stringify(body);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(payload),
  });
  res.end(payload);
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

const tools = [
  {
    name: 'echo',
    description: 'Echo text and report the shared service call counter.',
    inputSchema: {
      type: 'object',
      properties: { text: { type: 'string' } },
      required: ['text'],
      additionalProperties: false,
    },
  },
  {
    name: 'count',
    description: 'Return the shared in-process call counter.',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
  },
];

async function handleMcp(req, res) {
  if (req.method === 'GET') {
    // Streamable HTTP optional SSE stream; this fixture has no server push.
    res.writeHead(200, {
      'content-type': 'text/event-stream',
      'cache-control': 'no-store',
      connection: 'keep-alive',
    });
    res.write(': fixture stream\n\n');
    return;
  }
  if (req.method === 'DELETE') {
    res.writeHead(200);
    res.end();
    return;
  }
  if (req.method !== 'POST') {
    sendJson(res, 405, { error: 'method_not_allowed' });
    return;
  }
  let message;
  try {
    message = JSON.parse(await readBody(req));
  } catch {
    sendJson(res, 400, { jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } });
    return;
  }
  const id = message.id;
  if (message.method === 'notifications/initialized' || id === undefined) {
    res.writeHead(202);
    res.end();
    return;
  }
  if (message.method === 'initialize') {
    sendJson(res, 200, {
      jsonrpc: '2.0',
      id,
      result: {
        protocolVersion: '2025-03-26',
        capabilities: { tools: {} },
        serverInfo: { name: 'fixture', version: '0.1.0' },
      },
    });
    return;
  }
  if (message.method === 'ping') {
    sendJson(res, 200, { jsonrpc: '2.0', id, result: {} });
    return;
  }
  if (message.method === 'tools/list') {
    sendJson(res, 200, { jsonrpc: '2.0', id, result: { tools } });
    return;
  }
  if (message.method === 'tools/call') {
    const params = message.params || {};
    const args = params.arguments || {};
    state.calls += 1;
    if (params.name === 'echo') {
      if (typeof args.text !== 'string') {
        sendJson(res, 200, {
          jsonrpc: '2.0',
          id,
          result: {
            content: [{ type: 'text', text: 'text must be a string' }],
            isError: true,
          },
        });
        return;
      }
      sendJson(res, 200, {
        jsonrpc: '2.0',
        id,
        result: {
          content: [{ type: 'text', text: `echo:${args.text}:${state.calls}` }],
          isError: false,
        },
      });
      return;
    }
    if (params.name === 'count') {
      sendJson(res, 200, {
        jsonrpc: '2.0',
        id,
        result: {
          content: [{ type: 'text', text: String(state.calls) }],
          isError: false,
        },
      });
      return;
    }
    sendJson(res, 200, {
      jsonrpc: '2.0',
      id,
      result: {
        content: [{ type: 'text', text: `unknown tool ${params.name}` }],
        isError: true,
      },
    });
    return;
  }
  sendJson(res, 200, {
    jsonrpc: '2.0',
    id,
    error: { code: -32601, message: 'Method not found' },
  });
}

async function handle(req, res) {
  const url = new URL(req.url, `http://127.0.0.1:${port}`);
  if (url.pathname === '/health') {
    sendJson(res, 200, { ok: true, pid: process.pid, port });
    return;
  }
  if (url.pathname === '/state') {
    sendJson(res, 200, { ...state, port });
    return;
  }
  if (url.pathname === '/host-probe') {
    const capability = url.searchParams.get('cap') || 'identity.read';
    const method = url.searchParams.get('method') || 'GET';
    const base = process.env.XGRASS_HOST_API_URL || '';
    try {
      const response = await fetch(`${base}/${encodeURIComponent(capability)}`, {
        method,
        headers: {
          authorization: `Bearer ${process.env.XGRASS_APP_TOKEN || ''}`,
          'content-type': 'application/json',
        },
        body:
          method === 'POST'
            ? JSON.stringify(
                capability === 'events.ack'
                  ? { cursor: Number(url.searchParams.get('cursor') || 0) }
                  : { text: url.searchParams.get('text') || 'hello from app' },
              )
            : undefined,
      });
      const text = await response.text();
      let parsed = text;
      try {
        parsed = JSON.parse(text);
      } catch {}
      sendJson(res, 200, { upstreamStatus: response.status, body: parsed });
    } catch (error) {
      sendJson(res, 502, { error: String(error) });
    }
    return;
  }
  if (url.pathname === '/mcp') {
    await handleMcp(req, res);
    return;
  }
  if (url.pathname.startsWith('/ui/')) {
    const relative = url.pathname.slice('/ui/'.length);
    const file = path.join(appDir, 'ui', relative);
    if (!file.startsWith(path.join(appDir, 'ui')) || !fs.existsSync(file)) {
      sendJson(res, 404, { error: 'not_found' });
      return;
    }
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    res.end(fs.readFileSync(file));
    return;
  }
  sendJson(res, 404, { error: 'not_found' });
}

http.createServer((req, res) => {
  handle(req, res).catch((error) => {
    sendJson(res, 500, { error: 'internal_error', message: String(error && error.message ? error.message : error) });
  });
}).listen(port, '127.0.0.1', () => {
  console.log(`protocol fixture listening on 127.0.0.1:${port}`);
});
