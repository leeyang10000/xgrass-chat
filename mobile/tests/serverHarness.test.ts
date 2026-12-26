import { MockTransport, jsonResponse } from './support/mockTransport';
import { utf8Encode, base64ToBytes } from '../src/core/bytes';
import { HarnessClient, validateNodeMeta } from '../src/core/harnessClient';
import { HarnessError, ServerError } from '../src/core/errors';
import { RelayAccess } from '../src/core/relay';
import { ServerClient } from '../src/core/serverClient';
import { resolveServerUrl, DEV_DEFAULT_SERVER_URL, RELEASE_SERVER_URL } from '../src/core/config';
import { validateRelayEndpoint } from '../src/core/url';

const flush = () => new Promise<void>(resolve => setTimeout(() => resolve(), 10));

describe('ServerClient', () => {
  test('health probe never sends credentials and reports reachability', async () => {
    const transport = new MockTransport({ handler: () => jsonResponse(200, { ok: true }) });
    const client = new ServerClient({
      baseUrl: 'http://127.0.0.1:3100',
      token: 'secret',
      transport,
      allowHttp: true,
      clientPlatform: 'android',
    });
    const result = await client.health();
    expect(result.ok).toBe(true);
    const req = transport.requests[0];
    expect(req.method).toBe('GET');
    expect(req.url).toBe('http://127.0.0.1:3100/health');
    expect(req.headers?.Authorization).toBeUndefined();
    expect(req.headers?.['X-Xgrass-Client']).toBe('android');
    expect(req.timeoutMs).toBe(5000);
  });

  test('ios devices register platform/provider and list/delete against account bearer', async () => {
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/devices') && spec.method === 'POST') {
          return jsonResponse(200, {
            device: {
              id: 'dev_1',
              platform: 'ios',
              device_id: 'ios-1',
              push_provider: 'fcm',
              last_seen: '2026-01-01T00:00:00Z',
            },
          });
        }
        if (spec.url.endsWith('/v1/devices') && spec.method === 'GET') {
          return jsonResponse(200, {
            devices: [
              { id: 'dev_1', platform: 'ios', device_id: 'ios-1', push_provider: 'fcm', last_seen: null },
              { id: 'dev_2', platform: 'android', device_id: 'android-1', push_provider: 'none', last_seen: null },
            ],
          });
        }
        if (spec.method === 'DELETE') return jsonResponse(200, { ok: true });
        return jsonResponse(404, { code: 'not_found', message: 'not found' });
      },
    });
    const client = new ServerClient({
      baseUrl: 'https://chat-server.example.com',
      token: 'acct-token',
      transport,
      isRelease: true,
      clientPlatform: 'ios',
    });
    const device = await client.registerDevice('ios-1', 'fcm', 'fcm-token');
    expect(device?.platform).toBe('ios');
    const post = transport.requests[0];
    expect(JSON.parse(Buffer.from(post.bodyBase64!, 'base64').toString('utf8'))).toEqual({
      platform: 'ios',
      device_id: 'ios-1',
      push_provider: 'fcm',
      push_token: 'fcm-token',
    });
    expect(post.headers?.Authorization).toBe('Bearer acct-token');
    expect(post.headers?.['X-Xgrass-Client']).toBe('ios');
    await client.registerDevice('ios-1', 'none');
    expect(JSON.parse(Buffer.from(transport.requests[1].bodyBase64!, 'base64').toString('utf8'))).toEqual({
      platform: 'ios',
      device_id: 'ios-1',
      push_provider: 'none',
    });
    const list = await client.listDevices();
    expect(list.map(d => d.platform)).toEqual(['ios', 'android']);
    await client.deleteDevice('dev/1');
    expect(transport.requests[3].url).toBe('https://chat-server.example.com/v1/devices/dev%2F1');
  });

  test('register and claim send expected wire shapes and parse error envelopes', async () => {
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/auth/register')) {
          return jsonResponse(200, { user: { id: 'u1', email: 'a@b.test' }, token: 'tok', session_id: 's1' });
        }
        if (spec.url.endsWith('/v1/keys/claim')) {
          return jsonResponse(409, { code: 'claim_conflict', message: 'already claimed' });
        }
        return jsonResponse(200, { keys: [] });
      },
    });
    const client = new ServerClient({
      baseUrl: 'https://chat-server.example.com',
      transport,
      isRelease: true,
      clientPlatform: 'ios',
    });
    const auth = await client.register('a@b.test', 'password123', 'INVITE');
    expect(auth.token).toBe('tok');
    const registerReq = transport.requests[0];
    expect(JSON.parse(Buffer.from(registerReq.bodyBase64!, 'base64').toString('utf8'))).toEqual({
      email: 'a@b.test',
      password: 'password123',
      invite_code: 'INVITE',
      client: 'ios',
    });
    client.setBearer('tok');
    await expect(client.claimKey('xg_abc')).rejects.toMatchObject({
      status: 409,
      code: 'claim_conflict',
    });
  });

  test('server URL policy keeps release fixed and allows only debug loopback HTTP', () => {
    expect(
      resolveServerUrl({
        isRelease: true,
        storedPref: 'http://127.0.0.1:3100',
        releaseUrl: RELEASE_SERVER_URL,
      }),
    ).toBe('https://chat-server.example.com');
    expect(resolveServerUrl({ isRelease: false, storedPref: 'http://127.0.0.1:4100' })).toBe('http://127.0.0.1:4100');
    expect(resolveServerUrl({ isRelease: false, storedPref: 'not a url' })).toBe(DEV_DEFAULT_SERVER_URL);
  });
});

describe('HarnessClient security and wire behavior', () => {
  test('rejects foreign URLs, blocks redirects and attaches node credentials to /api only', async () => {
    const relay = { ensureToken: jest.fn(async () => 'relay-ticket') };
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/redirect')) {
          return { ...jsonResponse(302, ''), headers: { location: 'https://evil.test' } };
        }
        if (spec.url.includes('/api/node/keys')) {
          return jsonResponse(200, { keys: [] });
        }
        return jsonResponse(200, { ok: true });
      },
    });
    const client = new HarnessClient({
      origin: 'https://node.test:3443',
      token: 'xg_node_key',
      transport,
      relayAccess: relay as unknown as RelayAccess,
    });
    await expect(client.getJson('https://evil.test/api/meta')).rejects.toMatchObject({ code: 'invalid_node_url' });
    await expect(client.getJson('//evil.test/api/meta')).rejects.toMatchObject({ code: 'invalid_node_url' });
    await expect(client.getJson('/api/redirect')).rejects.toMatchObject({ code: 'redirect_blocked' });
    await client.getJson('/api/history');
    const historyReq = transport.requests.find(r => r.url.endsWith('/api/history'))!;
    expect(historyReq.headers?.Authorization).toBe('Bearer xg_node_key');
    expect(historyReq.headers?.['X-Xgrass-Relay-Access']).toBe('relay-ticket');
    await client.getJson('/api/node/keys');
    const nodeReq = transport.requests.find(r => r.url.endsWith('/api/node/keys'))!;
    expect(nodeReq.headers?.['X-Xgrass-Relay-Access']).toBeUndefined();
    expect(nodeReq.headers?.Authorization).toBe('Bearer xg_node_key');
    // tokenOverride requests never receive relay tickets
    await client.requestJson('GET', '/api/meta', null, { tokenOverride: 'other-key' });
    const overrideReq = transport.requests[transport.requests.length - 1];
    expect(overrideReq.headers?.Authorization).toBe('Bearer other-key');
    expect(overrideReq.headers?.['X-Xgrass-Relay-Access']).toBeUndefined();
  });

  test('relay ticket failure is typed and never becomes a node 401', async () => {
    const relay = { ensureToken: jest.fn(async () => { throw new ServerError('server 401', { status: 401, code: 'unauthorized' }); }) };
    const transport = new MockTransport();
    const client = new HarnessClient({ origin: 'https://chat-nodes.example.com/n/label', token: 'xg', transport, relayAccess: relay as unknown as RelayAccess });
    await expect(client.getJson('/api/history')).rejects.toMatchObject({
      code: 'relay_ticket_failed',
      status: null,
      source: 'RELAY_TICKET',
      upstreamStatus: 401,
    });
  });

  test('launch exchange sends no auth, relay, cookie headers; captures multiple Set-Cookie and no redirects', async () => {
    const transport = new MockTransport({
      handler: spec => {
        expect(spec.headers?.Authorization).toBeUndefined();
        expect(spec.headers?.['X-Xgrass-Relay-Access']).toBeUndefined();
        expect(spec.headers?.Cookie).toBeUndefined();
        expect(spec.headers?.Origin).toBe('https://chat.example.com');
        expect(spec.followRedirects).toBe(false);
        expect(spec.includeSetCookies).toBe(true);
        return jsonResponse(
          200,
          { redirect_url: '/apps/release/tasks/ui/index.html?x=1' },
          {
            setCookies: [
              'xg_app_session=one; Path=/apps/release/tasks; HttpOnly',
              'xg_app_csrf=two; Path=/apps/release/tasks',
            ],
          },
        );
      },
    });
    const client = new HarnessClient({
      origin: 'https://chat-nodes.example.com/n/label',
      token: 'xg_node',
      transport,
      relayAccess: { ensureToken: jest.fn(async () => 'ticket') } as unknown as RelayAccess,
    });
    const result = await client.postLaunchExchange('ticket-1', 'https://chat.example.com', 'https://chat.example.com');
    expect(result.status).toBe(200);
    expect(result.setCookies).toHaveLength(2);
    expect(result.setCookies[0]).toContain('xg_app_session=');
  });

  test('attachments enforce size limits and archive listing parses metadata only', async () => {
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/attachment/archive')) {
          return jsonResponse(200, {
            format: 'zip',
            entries: [{ name: 'docs/', size: 0, directory: true, unsafe: false, symlink: false }],
            truncated: false,
            encrypted: false,
          });
        }
        if (spec.url.includes('/api/attachment')) {
          if (spec.headers?.Authorization !== 'Bearer xg_node') {
            return jsonResponse(401, { code: 'unauthorized', message: '401' });
          }
          if (spec.url.includes('big')) {
            return {
              status: 200,
              statusText: 'OK',
              headers: { 'content-length': String(70 * 1024 * 1024), 'content-type': 'application/octet-stream' },
              setCookies: [],
              bodyText: '',
              bodyBase64: '',
            };
          }
          return {
            status: 200,
            statusText: 'OK',
            headers: { 'content-type': 'text/plain' },
            setCookies: [],
            bodyText: '',
            bodyBase64: Buffer.from('hello').toString('base64'),
          };
        }
        return jsonResponse(200, {});
      },
    });
    const client = new HarnessClient({ origin: 'https://node.test', token: 'xg_node', transport });
    const result = await client.fetchAttachmentBytes('/workspace/a.txt');
    expect(Buffer.from(result.bytes).toString('utf8')).toBe('hello');
    await expect(client.fetchAttachmentBytes('/workspace/big.bin')).rejects.toMatchObject({ code: 'too_large' });
    const listing = await client.archiveList('/workspace/a\\b.zip');
    expect(listing.format).toBe('zip');
    expect(listing.entries[0].directory).toBe(true);
    expect(transport.requests.some(r => r.url.includes('/api/attachment?path=') && r.url.includes('%2Fworkspace%2Fa.txt'))).toBe(true);
  });

  test('meta validation rejects protocol mismatch and missing harness id', () => {
    expect(() => validateNodeMeta({ protocol_version: 1 })).toThrow(HarnessError);
    expect(() => validateNodeMeta({ protocol_version: 2, harness_id: 'h1' })).toThrow(/协议/);
    const meta = validateNodeMeta({ protocol_version: 1, harness_id: 'h1', capabilities: { apps: true } });
    expect(meta.capabilities.apps).toBe(true);
  });

  test('SSE subscription parses split UTF-8 chunks, reconnects, and stops on auth errors', async () => {
    const transport = new MockTransport();
    const events: Array<{ type: string; delta: string }> = [];
    const statuses: string[] = [];
    let reconnects = 0;
    const client = new HarnessClient({ origin: 'https://node.test', token: 'xg', transport });
    let connections = 0;
    transport.setSse((_spec, observer) => {
      connections += 1;
      observer.onOpen(200, {});
      if (connections === 1) {
        const bytes = utf8Encode('data: {"type":"text-delta","delta":"你好"}\n\n');
        observer.onChunk(bytes.subarray(0, bytes.length - 4));
        observer.onChunk(bytes.subarray(bytes.length - 4));
      }
      setTimeout(() => observer.onClose(), 0);
    });
    const sub = client.subscribeEvents({
      backoffMs: [5, 5, 5],
      onStatus: status => statuses.push(status),
      onReconnected: () => {
        reconnects += 1;
      },
      onEvent: event => {
        events.push({ type: event.type, delta: event.delta });
      },
    });
    await new Promise<void>(resolve => setTimeout(() => resolve(), 40));
    sub.cancel();
    expect(events).toEqual([{ type: 'text-delta', delta: '你好' }]);
    expect(transport.sseRequests.length).toBeGreaterThanOrEqual(2);
    expect(statuses.filter(s => s === 'open').length).toBeGreaterThanOrEqual(2);
    expect(statuses).toContain('reconnecting');
    expect(reconnects).toBeGreaterThanOrEqual(1);
    const count = transport.sseRequests.length;
    await new Promise<void>(resolve => setTimeout(() => resolve(), 15));
    expect(transport.sseRequests.length).toBe(count);

    const authTransport = new MockTransport();
    const authStatuses: string[] = [];
    authTransport.setSse((_spec, observer) => {
      observer.onHttpError(401, 'Unauthorized', '{"code":"unauthorized"}');
      observer.onClose();
    });
    const authClient = new HarnessClient({ origin: 'https://node.test', token: 'xg', transport: authTransport });
    authClient.subscribeEvents({ backoffMs: [1, 1], onStatus: s => authStatuses.push(s), onEvent: () => undefined });
    await new Promise<void>(resolve => setTimeout(() => resolve(), 15));
    expect(authStatuses).toEqual(['unauthorized']);
    expect(authTransport.sseRequests).toHaveLength(1);
  });
});

describe('RelayAccess', () => {
  test('single-flights creation and renewals, keeps tickets in memory and validates endpoints', async () => {
    expect(validateRelayEndpoint('https://chat-nodes.example.com/n/label')).not.toBeNull();
    expect(validateRelayEndpoint('http://chat-nodes.example.com/n/label')).toBeNull();
    expect(validateRelayEndpoint('https://evil.test/n/label')).toBeNull();
    expect(validateRelayEndpoint('https://chat-nodes.example.com/n/label?x=1')).toBeNull();
    expect(validateRelayEndpoint('https://chat-nodes.example.com/n/a/../b')).toBeNull();
    expect(validateRelayEndpoint('https://chat-nodes.example.com:444/n/label')).toBeNull();

    const now = Date.now();
    let createCalls = 0;
    let renewCalls = 0;
    let endCalls = 0;
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/relay/sessions') && spec.method === 'POST') {
          createCalls += 1;
          return jsonResponse(200, {
            id: 'rs1',
            access_token: 'tok1',
            renew_after: new Date(now + 60_000).toISOString(),
            expires_at: new Date(now + 300_000).toISOString(),
          });
        }
        if (spec.url.includes('/renew')) {
          renewCalls += 1;
          return jsonResponse(200, {
            id: 'rs1',
            access_token: 'tok2',
            renew_after: new Date(now + 120_000).toISOString(),
            expires_at: new Date(now + 360_000).toISOString(),
          });
        }
        if (spec.method === 'DELETE') {
          endCalls += 1;
          return jsonResponse(200, { ok: true });
        }
        return jsonResponse(404, {});
      },
    });
    const server = new ServerClient({
      baseUrl: 'https://chat-server.example.com',
      token: 'acct',
      transport,
      isRelease: true,
      clientPlatform: 'android',
    });
    const relay = new RelayAccess({
      server,
      harnessId: 'h1',
      keyId: 'k1',
      endpoint: 'https://chat-nodes.example.com/n/label',
    });
    const [a, b] = await Promise.all([relay.ensureToken(now), relay.ensureToken(now)]);
    expect(a).toBe('tok1');
    expect(b).toBe('tok1');
    expect(createCalls).toBe(1);
    const renewed = await relay.ensureToken(now + 61_000);
    expect(renewed).toBe('tok2');
    expect(renewCalls).toBe(1);
    await relay.dispose();
    expect(endCalls).toBe(1);
  });

  test('failure is surfaced as ServerError and never downgraded', async () => {
    const transport = new MockTransport({
      handler: () => jsonResponse(503, { code: 'unavailable', message: 'relay down' }),
    });
    const server = new ServerClient({
      baseUrl: 'https://chat-server.example.com',
      token: 'acct',
      transport,
      isRelease: true,
      clientPlatform: 'android',
    });
    const relay = new RelayAccess({
      server,
      harnessId: 'h1',
      keyId: 'k1',
      endpoint: 'https://chat-nodes.example.com/n/label',
    });
    await expect(relay.ensureToken()).rejects.toBeInstanceOf(ServerError);
  });
});

void base64ToBytes;
void flush;
