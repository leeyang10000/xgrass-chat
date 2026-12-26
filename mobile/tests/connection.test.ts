import { ConnectionController } from '../src/core/connectionController';
import { MockTransport, jsonResponse } from './support/mockTransport';
import { MemoryPrefsStore, MemorySecureStore, SECURE_KEYS } from '../src/core/secureStore';

const SERVER = 'https://chat-server.example.com';
const RELAY = 'https://chat-nodes.example.com/n/label';

async function waitFor(condition: () => boolean, timeout = 2000): Promise<void> {
  const start = Date.now();
  while (!condition()) {
    if (Date.now() - start > timeout) throw new Error('waitFor timeout');
    await new Promise<void>(resolve => setTimeout(() => resolve(), 10));
  }
}

const META = {
  harness_id: 'h1',
  protocol_version: 1,
  capabilities: { apps: true },
  provider: 'deepseek',
  model: 'deepseek-chat',
};

const created: ConnectionController[] = [];
afterEach(() => {
  for (const controller of created.splice(0)) controller.dispose();
});

function makeController(options: {
  transport: MockTransport;
  isRelease?: boolean;
  secure?: MemorySecureStore;
  prefs?: MemoryPrefsStore;
}) {
  const secure = options.secure ?? new MemorySecureStore();
  const prefs = options.prefs ?? new MemoryPrefsStore();
  const onSessionChanged = jest.fn();
  const onAccountLogout = jest.fn(async () => undefined);
  const controller = new ConnectionController({
    transport: options.transport,
    secure,
    prefs,
    isRelease: options.isRelease ?? false,
    serverUrl: options.isRelease ? SERVER : SERVER,
    relayWebOrigin: 'https://chat.example.com',
    clientPlatform: 'ios',
    deviceId: 'ios-1',
    pushProvider: 'fcm',
    pushToken: 'fcm-token',
    onSessionChanged,
    onAccountLogout,
  });
  created.push(controller);
  return { controller, secure, prefs, onSessionChanged, onAccountLogout };
}

describe('ConnectionController', () => {
  test('initialize without login record finishes restoring and exposes no session', async () => {
    const transport = new MockTransport();
    const { controller } = makeController({ transport });
    await controller.initialize();
    const account = controller.account.getSnapshot();
    expect(account.restoring).toBe(false);
    expect(account.hasSession).toBe(false);
    expect(controller.currentSession).toBeNull();
    expect(transport.requests).toHaveLength(0);
  });

  test('login sends ios client, registers device, loads keys and auto-connects claimed node via trusted relay', async () => {
    const now = Date.now();
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/auth/login')) {
          return jsonResponse(200, {
            user: { id: 'u1', email: 'user@example.test', role: 'user' },
            token: 'acct-token',
            session_id: 's1',
          });
        }
        if (spec.url.endsWith('/v1/devices') && spec.method === 'POST') {
          return jsonResponse(200, { device: { id: 'd1', platform: 'ios', device_id: 'ios-1', push_provider: 'fcm' } });
        }
        if (spec.url.endsWith('/v1/devices') && spec.method === 'GET') {
          return jsonResponse(200, { devices: [{ id: 'd1', platform: 'ios', device_id: 'ios-1', push_provider: 'fcm' }] });
        }
        if (spec.url.endsWith('/v1/keys')) {
          return jsonResponse(200, {
            keys: [
              {
                id: 'k1',
                name: 'Default',
                harness_id: 'h1',
                token: 'xg_node_key',
                harness_name: '工作室 Mac',
                relay_status: 'ready',
                relay_endpoint: RELAY,
              },
            ],
          });
        }
        if (spec.url.endsWith('/v1/relay/sessions')) {
          expect(spec.headers?.Authorization).toBe('Bearer acct-token');
          return jsonResponse(200, {
            id: 'rs1',
            access_token: 'relay-access',
            renew_after: new Date(now + 60_000).toISOString(),
            expires_at: new Date(now + 300_000).toISOString(),
          });
        }
        if (spec.url.endsWith('/api/meta')) {
          expect(spec.url).toBe(`${RELAY}/api/meta`);
          expect(spec.headers?.Authorization).toBe('Bearer xg_node_key');
          expect(spec.headers?.['X-Xgrass-Relay-Access']).toBe('relay-access');
          return jsonResponse(200, META);
        }
        if (spec.method === 'DELETE' && spec.url.includes('/v1/relay/sessions/')) {
          return jsonResponse(200, { ok: true });
        }
        return jsonResponse(200, {});
      },
    });
    const { controller, onSessionChanged } = makeController({ transport });
    await controller.initialize();
    const error = await controller.login('user@example.test', 'password123');
    expect(error).toBeNull();
    await waitFor(() => controller.currentSession != null);

    const loginReq = transport.requests.find(r => r.url.endsWith('/v1/auth/login'))!;
    expect(loginReq.headers?.['X-Xgrass-Client']).toBe('ios');
    expect(JSON.parse(Buffer.from(loginReq.bodyBase64!, 'base64').toString('utf8')).client).toBe('ios');
    const deviceReq = transport.requests.find(r => r.url.endsWith('/v1/devices') && r.method === 'POST')!;
    expect(JSON.parse(Buffer.from(deviceReq.bodyBase64!, 'base64').toString('utf8'))).toEqual({
      platform: 'ios',
      device_id: 'ios-1',
      push_provider: 'fcm',
      push_token: 'fcm-token',
    });
    const session = controller.currentSession!;
    expect(session.ref).toMatchObject({
      harnessId: 'h1',
      label: '工作室 Mac',
      source: 'relay',
      origin: RELAY,
      relay: true,
    });
    expect(onSessionChanged).toHaveBeenCalledWith(expect.objectContaining({ ref: session.ref }));
    const account = controller.account.getSnapshot();
    expect(account.error).toBeNull();
    expect(account.targetHarnessId).toBeNull();
    const lastDevices = JSON.parse((await controller['deps'].secure.get(SECURE_KEYS.lastDevices))!);
    expect(Object.values(lastDevices)).toEqual(['h1']);
  });

  test('restore with vanished history authorization explains cause and never silently switches', async () => {
    const secure = new MemorySecureStore();
    await secure.set(
      SECURE_KEYS.accountSession,
      JSON.stringify({
        token: 'old-token',
        serverUrl: SERVER,
        user: { id: 'u1', email: 'user@example.test', createdAt: '', role: 'user' },
      }),
    );
    await secure.set(
      SECURE_KEYS.lastDevices,
      JSON.stringify({
        [`${encodeURIComponent(SERVER)}|${encodeURIComponent('u1')}`]: 'h_old',
      }),
    );
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/auth/me')) {
          return jsonResponse(200, {
            user: { id: 'u1', email: 'user@example.test' },
            session: { id: 's1', kind: 'session' },
          });
        }
        if (spec.url.endsWith('/v1/keys')) {
          return jsonResponse(200, {
            keys: [
              {
                id: 'k2',
                name: 'New Node',
                harness_id: 'h_new',
                token: 'xg_new',
                relay_status: 'ready',
                relay_endpoint: RELAY,
              },
            ],
          });
        }
        if (spec.url.endsWith('/v1/devices')) return jsonResponse(200, { devices: [] });
        return jsonResponse(200, {});
      },
    });
    const { controller, onSessionChanged } = makeController({ transport, secure });
    await controller.initialize();
    await waitFor(() => !controller.account.getSnapshot().restoring);
    await new Promise<void>(resolve => setTimeout(() => resolve(), 20));
    const account = controller.account.getSnapshot();
    expect(controller.currentSession).toBeNull();
    expect(account.error).toContain('上次连接的节点授权已不存在');
    expect(account.targetHarnessId).toBe('h_old');
    expect(account.lastDeviceId).toBe('h_old');
    expect(onSessionChanged).not.toHaveBeenCalled();
    expect(transport.requests.some(r => r.url.includes('/api/meta'))).toBe(false);
  });

  test('multiple account devices require selection and logout clears account, unbinds notifications and keeps LAN bindings', async () => {
    const secure = new MemorySecureStore();
    await secure.set(
      SECURE_KEYS.accountSession,
      JSON.stringify({
        token: 'tok',
        serverUrl: SERVER,
        user: { id: 'u1', email: 'user@example.test', createdAt: '', role: 'user' },
      }),
    );
    await secure.set(SECURE_KEYS.lanBindings, JSON.stringify([{ harnessId: 'lan1', name: 'LAN', host: '192.168.1.2', port: 3443 }]));
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/v1/auth/me')) {
          return jsonResponse(200, { user: { id: 'u1', email: 'user@example.test' }, session: { id: 's1', kind: 'session' } });
        }
        if (spec.url.endsWith('/v1/keys')) {
          return jsonResponse(200, {
            keys: [
              { id: 'a', harness_id: 'h1', token: 'xg_a', relay_endpoint: RELAY },
              { id: 'b', harness_id: 'h2', token: 'xg_b', relay_endpoint: RELAY },
            ],
          });
        }
        if (spec.url.endsWith('/v1/devices') && spec.method === 'GET') {
          return jsonResponse(200, {
            devices: [{ id: 'dev_1', platform: 'ios', device_id: 'ios-1', push_provider: 'fcm' }],
          });
        }
        if (spec.method === 'DELETE') return jsonResponse(200, { ok: true });
        if (spec.url.endsWith('/v1/auth/logout')) return jsonResponse(200, { ok: true });
        return jsonResponse(200, { devices: [] });
      },
    });
    const { controller, onAccountLogout } = makeController({ transport, secure });
    await controller.initialize();
    await waitFor(() => !controller.account.getSnapshot().restoring && controller.account.getSnapshot().keys.length === 2);
    expect(controller.currentSession).toBeNull();
    expect(controller.account.getSnapshot().keys).toHaveLength(2);

    await controller.logout();
    expect(controller.account.getSnapshot().hasSession).toBe(false);
    expect(await secure.get(SECURE_KEYS.accountSession)).toBeNull();
    expect(onAccountLogout).toHaveBeenCalled();
    expect(await secure.get(SECURE_KEYS.lanBindings)).toContain('lan1');
    expect(transport.requests.some(r => r.method === 'DELETE' && r.url.endsWith('/v1/devices/dev_1'))).toBe(true);
    expect(transport.requests.some(r => r.url.endsWith('/v1/auth/logout'))).toBe(true);
  });

  test('debug server override only works outside release and rejects non-loopback HTTP', async () => {
    const transport = new MockTransport();
    const release = makeController({ transport, isRelease: true });
    await release.controller.initialize();
    expect((await release.controller.setDebugServerOverride('http://127.0.0.1:4100')).error).toContain('固定');
    release.controller.dispose();

    const debug = makeController({ transport, isRelease: false });
    await debug.controller.initialize();
    expect((await debug.controller.setDebugServerOverride('http://example.test:3100')).error).toBeTruthy();
    const result = await debug.controller.setDebugServerOverride('http://127.0.0.1:4100');
    expect(result).toMatchObject({ error: null, changed: true });
    expect(await debug.controller.currentServerUrl()).toBe('http://127.0.0.1:4100');
    expect(debug.controller.account.getSnapshot().hasSession).toBe(false);
    debug.controller.dispose();
  });
});
