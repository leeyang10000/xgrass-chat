'use strict';
// Co-process app service: UI REST (via Host API) + Streamable HTTP MCP.
const http = require('http');
const path = require('path');
const fs = require('fs');
const { URL } = require('url');

const appId = process.env.XGRASS_APP_ID || '';
const port = Number(process.env.XGRASS_SERVICE_PORT || process.env.PORT || 0);
const dataDir = process.env.XGRASS_APP_DATA;
if (dataDir) {
  fs.mkdirSync(path.join(dataDir, 'logs'), { recursive: true });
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

async function hostApi(capability, method, body, query) {
  const base = process.env.XGRASS_HOST_API_URL;
  if (!base) throw new Error('XGRASS_HOST_API_URL is not configured');
  const url = new URL(`${base}/${encodeURIComponent(capability)}`);
  if (query && typeof query === 'object') {
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== null && value !== '') {
        url.searchParams.set(key, String(value));
      }
    }
  }
  const response = await fetch(url, {
    method: method || (body ? 'POST' : 'GET'),
    headers: {
      authorization: `Bearer ${process.env.XGRASS_APP_TOKEN || ''}`,
      'content-type': 'application/json',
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
    const error = (parsed && parsed.error) || {};
    const err = new Error(`${error.code || 'HOST_API_ERROR'}: ${error.message || text || response.status}`);
    err.status = response.status;
    err.code = error.code;
    throw err;
  }
  return parsed;
}

function handlePayload(method, pathname, query, body) {
  const q = {};
  if (query) {
    for (const [key, value] of query.entries()) q[key] = value;
  }
  return {
    method,
    path: pathname.replace(/^\//, ''),
    query: q,
    body: body || null,
  };
}

const focusProfiles = {
  tasks: {
    description:
      'Show the built-in Tasks panel and optionally focus one task by numeric id. Display only: it never returns task text, checklists, history or access tokens.',
    schema: {
      type: 'object',
      properties: {
        taskId: {
          type: 'integer',
          minimum: 1,
          description: 'Positive task id to focus; omit to just bring the Tasks panel forward.',
        },
      },
      additionalProperties: false,
    },
    show: true,
    parse(args) {
      for (const key of Object.keys(args)) {
        if (key !== 'taskId') return { error: `unknown argument ${JSON.stringify(key)}` };
      }
      if (args.taskId === undefined || args.taskId === null) return { kind: 'app', id: '' };
      if (!Number.isInteger(args.taskId) || args.taskId <= 0) {
        return { error: 'taskId must be a positive integer' };
      }
      return { kind: 'task', id: String(args.taskId) };
    },
    success(seq, focus) {
      return focus.id
        ? `Tasks focus requested (seq ${seq}) for task ${focus.id}`
        : 'Tasks focus requested';
    },
  },
  library: {
    description:
      'Show the Library panel and optionally focus one delivered artifact or source task. Display only: it never returns file contents, artifact listings or access tokens.',
    schema: {
      type: 'object',
      properties: {
        artifactId: {
          type: 'string',
          description: 'Opaque delivered-artifact id to select; omit to just bring the Library panel forward.',
        },
        taskId: {
          type: 'integer',
          minimum: 1,
          description: 'Source task id to filter the Library by.',
        },
      },
      additionalProperties: false,
    },
    show: false,
    parse(args) {
      for (const key of Object.keys(args)) {
        if (key !== 'artifactId' && key !== 'taskId') {
          return { error: `unknown argument ${JSON.stringify(key)}` };
        }
      }
      let artifactId = null;
      if (args.artifactId !== undefined && args.artifactId !== null) {
        if (typeof args.artifactId !== 'string') return { error: 'artifactId must be a non-empty string' };
        const trimmed = args.artifactId.trim();
        if (!trimmed || args.artifactId.length > 160) return { error: 'artifactId must be a non-empty string' };
        artifactId = trimmed;
      }
      let taskId = null;
      if (args.taskId !== undefined && args.taskId !== null) {
        if (!Number.isInteger(args.taskId) || args.taskId <= 0) return { error: 'taskId must be a positive integer' };
        taskId = args.taskId;
      }
      if (artifactId) return { kind: 'artifact', id: artifactId };
      if (taskId) return { kind: 'task', id: String(taskId) };
      return { kind: 'app', id: '' };
    },
    success(seq, focus) {
      return `Library focus requested (seq ${seq})${focus.id ? ` for ${focus.kind} ${focus.id}` : ''}`;
    },
  },
  knowledge: {
    description:
      'Show the Knowledge app and optionally focus one collection or document by id. Display only: it never returns document contents or access tokens.',
    schema: {
      type: 'object',
      properties: {
        collectionId: { type: 'string', description: 'Collection id to open.' },
        documentId: { type: 'string', description: 'Document id to select.' },
      },
      additionalProperties: false,
    },
    show: false,
    parse(args) {
      const clean = (value) => (typeof value === 'string' && value.trim() ? value.trim() : null);
      const documentId = clean(args.documentId);
      const collectionId = clean(args.collectionId);
      if (documentId) return { kind: 'document', id: documentId };
      if (collectionId) return { kind: 'collection', id: collectionId };
      return { kind: 'app', id: '' };
    },
    success(seq, focus) {
      return `Knowledge focus requested (seq ${seq})${focus.id ? ` for ${focus.kind} ${focus.id}` : ''}`;
    },
  },
  schedule: {
    description:
      'Show the built-in Schedules panel and optionally focus one schedule by string id. Display only: it never returns schedule titles, instructions, rules or access tokens.',
    schema: {
      type: 'object',
      properties: {
        scheduleId: {
          type: 'string',
          description: 'Schedule id to focus; omit to just bring the Schedules panel forward.',
        },
      },
      additionalProperties: false,
    },
    show: true,
    parse(args) {
      for (const key of Object.keys(args)) {
        if (key !== 'scheduleId') return { error: `unknown argument ${JSON.stringify(key)}` };
      }
      if (args.scheduleId === undefined || args.scheduleId === null) return { kind: 'app', id: '' };
      if (typeof args.scheduleId !== 'string' || !args.scheduleId.trim()) {
        return { error: 'scheduleId must be a non-empty string' };
      }
      return { kind: 'schedule', id: args.scheduleId };
    },
    success(seq, focus) {
      return focus.id
        ? `Schedules focus requested (seq ${seq}) for schedule ${focus.id}`
        : 'Schedules focus requested';
    },
  },
};

const focus = focusProfiles[appId];

async function callFocus(args) {
  if (!focus) return { success: false, text: 'focus is not available' };
  if (!args || typeof args !== 'object' || Array.isArray(args)) {
    return { success: false, text: 'INVALID_ARGUMENTS: arguments must be an object' };
  }
  const parsed = focus.parse(args);
  if (parsed.error) return { success: false, text: `INVALID_ARGUMENTS: ${parsed.error}` };
  try {
    if (focus.show) await hostApi('ui.show', 'POST', {});
    const result = await hostApi('ui.focus', 'POST', { kind: parsed.kind, id: parsed.id });
    return { success: true, text: focus.success(result.seq, parsed) };
  } catch (error) {
    return { success: false, text: String(error.message || error) };
  }
}

async function documents(method, pathName, query, body) {
  return hostApi('documents.handle', 'POST', handlePayload(method, pathName, query, body));
}

async function schedules(method, pathName, query, body) {
  return hostApi('schedules.handle', 'POST', handlePayload(method, pathName, query, body));
}

const extraTools = {
  knowledge: [
    {
      name: 'browse_documents',
      description: 'List indexed knowledge-base documents, newest first.',
      inputSchema: {
        type: 'object',
        properties: {
          offset: { type: 'integer', minimum: 0 },
          limit: { type: 'integer', minimum: 1 },
          collection_id: { type: 'string' },
        },
        additionalProperties: false,
      },
      async call(args) {
        const query = new URLSearchParams();
        if (args.offset) query.set('offset', String(args.offset));
        if (args.limit) query.set('limit', String(args.limit));
        if (args.collection_id) query.set('collectionId', String(args.collection_id));
        return documents('GET', 'documents', query, null);
      },
    },
    {
      name: 'search_documents',
      description: 'Search indexed knowledge-base documents.',
      inputSchema: { type: 'object', additionalProperties: true },
      async call(args) {
        return documents('POST', 'search', new URLSearchParams(), args);
      },
    },
    {
      name: 'get_metadata_schema',
      description: 'Return the knowledge-base metadata schema.',
      inputSchema: { type: 'object', additionalProperties: false },
      async call() {
        return documents('GET', 'schema', new URLSearchParams(), null);
      },
    },
    {
      name: 'set_metadata_schema',
      description: 'Replace the knowledge-base metadata schema.',
      inputSchema: { type: 'object', additionalProperties: true },
      async call(args) {
        return documents('PUT', 'schema', new URLSearchParams(), args);
      },
    },
    {
      name: 'get_document',
      description: 'Return one knowledge-base document by name.',
      inputSchema: {
        type: 'object',
        properties: { doc_name: { type: 'string' } },
        required: ['doc_name'],
        additionalProperties: false,
      },
      async call(args) {
        return documents('GET', `documents/${encodeURIComponent(args.doc_name)}`, new URLSearchParams(), null);
      },
    },
    {
      name: 'get_document_structure',
      description: 'Return one document outline.',
      inputSchema: {
        type: 'object',
        properties: { doc_name: { type: 'string' }, part: { type: 'integer' } },
        required: ['doc_name'],
        additionalProperties: false,
      },
      async call(args) {
        const query = new URLSearchParams();
        if (args.part) query.set('part', String(args.part));
        return documents('GET', `documents/${encodeURIComponent(args.doc_name)}/structure`, query, null);
      },
    },
    {
      name: 'get_page_content',
      description: 'Return page text for a document.',
      inputSchema: {
        type: 'object',
        properties: { doc_name: { type: 'string' }, pages: { type: 'string' } },
        required: ['doc_name', 'pages'],
        additionalProperties: false,
      },
      async call(args) {
        const query = new URLSearchParams({ pages: String(args.pages) });
        return documents('GET', `documents/${encodeURIComponent(args.doc_name)}/pages`, query, null);
      },
    },
    {
      name: 'index_document',
      description: 'Extract, summarize and index one workspace file.',
      inputSchema: { type: 'object', additionalProperties: true },
      async call(args) {
        return documents('POST', 'documents/index', new URLSearchParams(), args);
      },
    },
    {
      name: 'remove_document',
      description: 'Remove indexed documents by name.',
      inputSchema: {
        type: 'object',
        properties: {
          doc_names: { type: 'array', items: { type: 'string' } },
          collection_id: { type: 'string' },
        },
        additionalProperties: false,
      },
      async call(args) {
        const names = Array.isArray(args.doc_names) ? args.doc_names : [];
        for (const name of names) {
          await documents('DELETE', `documents/${encodeURIComponent(name)}`, new URLSearchParams(), {
            collectionId: args.collection_id,
          });
        }
        return { removed: names };
      },
    },
  ],
  schedule: [
    {
      name: 'create',
      description: 'Create a reminder schedule.',
      inputSchema: {
        type: 'object',
        properties: {
          title: { type: 'string' },
          prompt: { type: 'string' },
          rrule: { type: 'string' },
        },
        required: ['title', 'prompt', 'rrule'],
        additionalProperties: false,
      },
      async call(args) {
        return schedules('POST', '', new URLSearchParams(), args);
      },
    },
    {
      name: 'list',
      description: 'List reminder schedules.',
      inputSchema: { type: 'object', additionalProperties: false },
      async call() {
        return schedules('GET', '', new URLSearchParams(), null);
      },
    },
    {
      name: 'view',
      description: 'View one reminder schedule.',
      inputSchema: {
        type: 'object',
        properties: { id: { type: 'string' } },
        required: ['id'],
        additionalProperties: false,
      },
      async call(args) {
        const listed = await schedules('GET', '', new URLSearchParams(), null);
        const found = (listed.schedules || []).find((item) => item.id === args.id);
        if (!found) throw new Error('NOT_FOUND: schedule not found');
        return found;
      },
    },
    {
      name: 'edit',
      description: 'Edit, pause, resume or delete a reminder schedule.',
      inputSchema: { type: 'object', additionalProperties: true },
      async call(args) {
        const id = args.id;
        if (!id) throw new Error('INVALID_ARGUMENTS: id is required');
        if (args.delete) return schedules('DELETE', id, new URLSearchParams(), null);
        return schedules('PATCH', id, new URLSearchParams(), args);
      },
    },
  ],
  terminal: [
    {
      name: 'create',
      description:
        'Create a new persistent worker-owned terminal session for this task. The session starts in the workspace directory. It is isolated from the user\'s own Terminal tab; use list/read/write/close with the returned sessionId on later calls.',
      inputSchema: {
        type: 'object',
        properties: {
          name: { type: 'string', description: 'Optional display name for the worker terminal session.' },
        },
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('pty.session', 'POST', { action: 'create', name: args.name, taskId: ctx.taskId });
      },
    },
    {
      name: 'list',
      description: 'List worker-created terminal sessions (id, name, alive, cwd, totalLines). User terminal sessions are never listed.',
      inputSchema: { type: 'object', properties: {}, additionalProperties: false },
      async call(_args, ctx) {
        return hostApi('pty.session', 'POST', { action: 'list', taskId: ctx.taskId });
      },
    },
    {
      name: 'read',
      description:
        'Read retained output from a worker-created terminal without sending input. Pass either fromLine/toLine for an absolute 1-based inclusive line range or offset/count counted back from the newest line.',
      inputSchema: {
        type: 'object',
        properties: {
          sessionId: { type: 'string' },
          fromLine: { type: 'integer', minimum: 1 },
          toLine: { type: 'integer', minimum: 1 },
          offset: { type: 'integer', minimum: 0 },
          count: { type: 'integer', minimum: 1 },
        },
        required: ['sessionId'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('pty.session', 'POST', { action: 'read', ...args, taskId: ctx.taskId });
      },
    },
    {
      name: 'write',
      description: 'Write text to a worker-created terminal. Enter is submitted by default; set submit=false for control characters or incomplete input.',
      inputSchema: {
        type: 'object',
        properties: {
          sessionId: { type: 'string' },
          text: { type: 'string' },
          submit: { type: 'boolean' },
        },
        required: ['sessionId', 'text'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('pty.session', 'POST', { action: 'write', ...args, taskId: ctx.taskId });
      },
    },
    {
      name: 'close',
      description: 'Close one worker-created terminal session and kill its process tree.',
      inputSchema: {
        type: 'object',
        properties: { sessionId: { type: 'string' } },
        required: ['sessionId'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('pty.session', 'POST', { action: 'close', sessionId: args.sessionId, taskId: ctx.taskId });
      },
    },
  ],
  browser: [
    {
      name: 'create',
      description: 'Create a new Agent tab owned by this task (optional http(s) URL). Returns an opaque tabId; later calls must pass it explicitly.',
      inputSchema: {
        type: 'object',
        properties: { url: { type: 'string' } },
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'create', url: args.url, taskId: ctx.taskId });
      },
    },
    {
      name: 'list',
      description: 'List Agent tabs owned by this task only. User tabs and other tasks\' tabs are never visible.',
      inputSchema: { type: 'object', properties: {}, additionalProperties: false },
      async call(_args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'list', taskId: ctx.taskId });
      },
    },
    {
      name: 'navigate',
      description: 'Navigate one of this task\'s tabs to an explicit http(s) URL.',
      inputSchema: {
        type: 'object',
        properties: { tabId: { type: 'string' }, url: { type: 'string' } },
        required: ['tabId', 'url'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'navigate', ...args, taskId: ctx.taskId });
      },
    },
    {
      name: 'snapshot',
      description: 'Return accessible text and short-lived element refs for one of this task\'s tabs.',
      inputSchema: {
        type: 'object',
        properties: { tabId: { type: 'string' } },
        required: ['tabId'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'snapshot', tabId: args.tabId, taskId: ctx.taskId });
      },
    },
    {
      name: 'click',
      description: 'Click one element ref returned by the latest snapshot for this task\'s tab.',
      inputSchema: {
        type: 'object',
        properties: {
          tabId: { type: 'string' },
          ref: { type: 'string' },
          document: { type: 'string' },
        },
        required: ['tabId', 'ref'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'click', ...args, taskId: ctx.taskId });
      },
    },
    {
      name: 'type',
      description: 'Focus one element ref and type text into it (optional Enter submit).',
      inputSchema: {
        type: 'object',
        properties: {
          tabId: { type: 'string' },
          ref: { type: 'string' },
          text: { type: 'string' },
          submit: { type: 'boolean' },
          document: { type: 'string' },
        },
        required: ['tabId', 'ref', 'text'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'type', ...args, taskId: ctx.taskId });
      },
    },
    {
      name: 'close',
      description: 'Close one of this task\'s Agent tabs.',
      inputSchema: {
        type: 'object',
        properties: { tabId: { type: 'string' } },
        required: ['tabId'],
        additionalProperties: false,
      },
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'close', tabId: args.tabId, taskId: ctx.taskId });
      },
    },
    {
      name: 'screenshot',
      description: 'Capture a PNG screenshot of this task\'s tab (size-limited; requires origin approval under ask policy).',
      inputSchema: {
        type: 'object',
        properties: { tabId: { type: 'string' } },
        required: ['tabId'],
        additionalProperties: false,
      },
      kind: 'screenshot',
      async call(args, ctx) {
        return hostApi('browser.tabs', 'POST', { action: 'screenshot', tabId: args.tabId, taskId: ctx.taskId });
      },
    },
  ],
};

function mcpTools() {
  const tools = [];
  if (focus) {
    tools.push({ name: 'focus', description: focus.description, inputSchema: focus.schema });
  }
  for (const tool of extraTools[appId] || []) {
    tools.push({ name: tool.name, description: tool.description, inputSchema: tool.inputSchema });
  }
  return tools;
}

async function callNamedTool(name, args, ctx) {
  if (name === 'focus') return callFocus(args || {});
  const extra = (extraTools[appId] || []).find((tool) => tool.name === name);
  if (!extra) return { success: false, text: `unknown tool ${name}` };
  try {
    const result = await extra.call(args || {}, ctx || {});
    if (extra.kind === 'screenshot' && result && result.pngBase64) {
      return {
        success: true,
        content: [
          { type: 'text', text: 'Browser screenshot captured.' },
          { type: 'image', mimeType: result.mediaType || 'image/png', data: result.pngBase64 },
        ],
      };
    }
    return {
      success: true,
      text: typeof result === 'string' ? result : JSON.stringify(result, null, 2),
    };
  } catch (error) {
    return { success: false, text: String(error.message || error) };
  }
}

async function handleMcp(req, res) {
  if (req.method === 'GET') {
    res.writeHead(200, {
      'content-type': 'text/event-stream',
      'cache-control': 'no-store',
      connection: 'keep-alive',
    });
    res.write(': mcp stream\n\n');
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
    sendJson(res, 400, {
      jsonrpc: '2.0',
      id: null,
      error: { code: -32700, message: 'Parse error' },
    });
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
        serverInfo: { name: `${appId}-service`, version: '1.0.0' },
      },
    });
    return;
  }
  if (message.method === 'ping') {
    sendJson(res, 200, { jsonrpc: '2.0', id, result: {} });
    return;
  }
  if (message.method === 'tools/list') {
    sendJson(res, 200, { jsonrpc: '2.0', id, result: { tools: mcpTools() } });
    return;
  }
  if (message.method === 'tools/call') {
    const params = message.params || {};
    const taskId = Number(req.headers['x-xgrass-task-id'] || 0) || undefined;
    const outcome = await callNamedTool(params.name, params.arguments || {}, { taskId });
    const content = outcome.content || [{ type: 'text', text: outcome.text }];
    sendJson(res, 200, {
      jsonrpc: '2.0',
      id,
      result: { content, isError: !outcome.success },
    });
    return;
  }
  sendJson(res, 200, {
    jsonrpc: '2.0',
    id,
    error: { code: -32601, message: 'Method not found' },
  });
}

async function proxyUi(req, res, url) {
  try {
    const raw = req.method === 'GET' || req.method === 'HEAD' ? '' : await readBody(req);
    let body = null;
    if (raw) {
      try {
        body = JSON.parse(raw);
      } catch {
        body = raw;
      }
    }
    if (appId === 'tasks') {
      if (url.pathname === '/board') {
        sendJson(res, 200, await hostApi('tasks.snapshot', 'GET'));
        return;
      }
      if (url.pathname === '/events') {
        res.writeHead(200, {
          'content-type': 'text/event-stream',
          'cache-control': 'no-store',
          connection: 'keep-alive',
        });
        res.write('event: ready\ndata: {}\n\n');
        const pump = async () => {
          while (!res.writableEnded && !req.destroyed) {
            try {
              const event = await hostApi('tasks.events', 'GET', undefined, { waitMs: '20000' });
              if (event && event.event === 'change') {
                res.write('event: change\ndata: {}\n\n');
              }
            } catch {
              await new Promise((resolve) => setTimeout(resolve, 2000));
            }
          }
        };
        pump();
        req.on('close', () => {
          try {
            res.end();
          } catch {
            /* ignore */
          }
        });
        return;
      }
    }
    if (appId === 'library') {
      sendJson(
        res,
        200,
        await hostApi('artifacts.handle', 'POST', handlePayload(req.method, url.pathname, url.searchParams, body)),
      );
      return;
    }
    if (appId === 'knowledge') {
      sendJson(
        res,
        200,
        await hostApi('documents.handle', 'POST', handlePayload(req.method, url.pathname, url.searchParams, body)),
      );
      return;
    }
    if (appId === 'schedule') {
      if (url.pathname === '/events') {
        res.writeHead(200, {
          'content-type': 'text/event-stream',
          'cache-control': 'no-store',
          connection: 'keep-alive',
        });
        res.write('event: ready\ndata: {}\n\n');
        const pump = async () => {
          while (!res.writableEnded && !req.destroyed) {
            try {
              const event = await hostApi('schedules.events', 'GET', undefined, { waitMs: '20000' });
              if (event && event.event === 'change') res.write('event: change\ndata: {}\n\n');
            } catch {
              await new Promise((resolve) => setTimeout(resolve, 2000));
            }
          }
        };
        pump();
        req.on('close', () => {
          try {
            res.end();
          } catch {
            /* ignore */
          }
        });
        return;
      }
      if (url.pathname === '/ask') {
        const text = body && body.text ? String(body.text) : '';
        sendJson(res, 200, await hostApi('conversation.draft', 'POST', { text }));
        return;
      }
      const rest = url.pathname === '/' ? '' : url.pathname.replace(/^\//, '');
      sendJson(
        res,
        200,
        await hostApi('schedules.handle', 'POST', handlePayload(req.method, rest, url.searchParams, body)),
      );
      return;
    }
    sendJson(res, 404, { error: 'not_found' });
  } catch (error) {
    sendJson(res, error.status && error.status < 600 ? error.status : 500, {
      error: { code: error.code || 'SERVICE_FAILED', message: String(error.message || error) },
    });
  }
}

if (appId === 'schedule') {
  setInterval(async () => {
    try {
      const listed = await schedules('GET', '', new URLSearchParams(), null);
      const now = Date.now();
      for (const record of listed.schedules || []) {
        if (record.paused || record.next_at == null) continue;
        if (Number(record.next_at) > now) continue;
        await hostApi('conversation.deliver', 'POST', {
          scheduleId: record.id,
          title: record.title,
          prompt: record.prompt,
          occurrenceAt: now,
          source: 'scheduled',
        });
      }
    } catch {
      /* next tick */
    }
  }, 1000).unref();
}

http
  .createServer(async (req, res) => {
    const url = new URL(req.url, `http://127.0.0.1:${port}`);
    if (url.pathname === '/health') {
      sendJson(res, 200, { ok: true, appId, pid: process.pid, service: 'app' });
      return;
    }
    if (url.pathname === '/mcp') {
      await handleMcp(req, res);
      return;
    }
    await proxyUi(req, res, url);
  })
  .listen(port, '127.0.0.1', () => {
    console.log(`${appId} service listening on 127.0.0.1:${port}`);
  });
