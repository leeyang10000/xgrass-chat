import fs from 'node:fs';
import path from 'node:path';
import { SseParser } from '../src/core/sse';
import { base64ToBytes } from '../src/core/bytes';
import { parseChatEvent, parseNodeMeta, taskPreviewFromJson, providersFromJson } from '../src/core/models';
import { errorFromPayload, serverErrorFromPayload } from '../src/core/errors';
import { parseClaimedKey } from '../src/core/models';
import { latestTodosFromPreview } from '../src/core/chatDomain';
import { AppsParser, AppLaunchPolicy, AppKeys, AppUrlPolicy } from '../src/core/apps';
import { normalizeServerUrl } from '../src/core/config';
import { ServerClient } from '../src/core/serverClient';
import { MockTransport, jsonResponse } from './support/mockTransport';
import {
  buildMcpPayload,
  buildProviderPayload,
  buildSettingsPatch,
  parseEnvLines,
  parseHeaderLines,
  providerFetchesRemote,
  validateContextSizeK,
  validateProviderForm,
  validateProxyUrl,
  sanitizeProxySummary,
} from '../src/core/settings';

const FIXTURES = path.resolve(__dirname, '../../contracts/v1');
const loadFixture = (name: string) =>
  JSON.parse(fs.readFileSync(path.join(FIXTURES, name), 'utf8'));

describe('contracts/v1 fixtures', () => {
  test('SSE fixture arrives in split UTF-8 bytes with CRLF, heartbeat and multi-line data', () => {
    const fixture = loadFixture('sse.json');
    expect(fixture.protocol_version).toBe(1);
    const chunks: Uint8Array[] = fixture.chunks.map((chunk: string) => base64ToBytes(chunk));
    const parser = new SseParser();
    const frames: Array<{ event: string; data: string }> = [];
    for (const chunk of chunks) {
      frames.push(...parser.push(chunk));
    }
    frames.push(...parser.finish());
    expect(frames).toHaveLength(3);
    const events = frames.map(frame => {
      const event = parseChatEvent(JSON.parse(frame.data))!;
      return event.delta ? { type: event.type, delta: event.delta } : { type: event.type };
    });
    expect(events).toEqual(fixture.expected_events);

    // Every possible split point inside multi-byte code points must produce the same events.
    const all = Buffer.concat(chunks.map(chunk => Buffer.from(chunk)));
    for (let split = 1; split < all.length; split += 3) {
      const p = new SseParser();
      const out = [...p.push(new Uint8Array(all.subarray(0, split))), ...p.push(new Uint8Array(all.subarray(split))), ...p.finish()];
      const parsed = out.map(frame => {
        const event = parseChatEvent(JSON.parse(frame.data))!;
        return event.delta ? { type: event.type, delta: event.delta } : { type: event.type };
      });
      expect(parsed).toEqual(fixture.expected_events);
    }
  });

  test('meta fixture validates harness identity, protocol and capabilities', () => {
    const meta = loadFixture('meta.json');
    const parsed = parseNodeMeta(meta);
    expect(parsed.harnessId).toBe(meta.harness_id);
    expect(parsed.protocolVersion).toBe(1);
    expect(parsed.capabilities.xgrass_relay_v1).toBe(true);
    expect(parsed.capabilities.apps).toBe(true);
    expect(() => parseNodeMeta({ ...meta, protocol_version: 2 })).toThrow(/protocol_mismatch/);
    expect(() => parseNodeMeta({ ...meta, harness_id: '' })).toThrow(/invalid_meta/);
  });

  test('task_preview fixture extracts todos and redacts nothing sensitive in client parser', () => {
    const payload = taskPreviewFromJson(loadFixture('task_preview.json'));
    expect(payload.taskId).toBe(42);
    expect(payload.status).toBe('running');
    expect(payload.subAgentName).toBeTruthy();
    expect(payload.summaryFiles).toHaveLength(1);
    expect(payload.pendingQuestion?.requestId).toBe('req_1');
    const todos = latestTodosFromPreview(payload.messages);
    expect(todos).toEqual([
      { id: '1', content: '读取记录', status: 'completed' },
      { id: '2', content: '合并重复条目', status: 'pending' },
    ]);
  });

  test('settings_patch fixture builds partial patches only for changed fields', () => {
    const fixture = loadFixture('settings_patch.json');
    const patch = buildSettingsPatch(
      { httpProxy: 'http://old:7890', permission: 'read-only', contextSizeK: 64, apiKey: 'old' },
      fixture.settings_patch,
    );
    expect(patch).toEqual({
      httpProxy: '',
      permission: 'workspace-write',
      contextSizeK: 128,
    });
    const appearancePatch = buildSettingsPatch(
      { busySend: 'now', palette: 'neutral' },
      fixture.appearance_patch,
    );
    expect(appearancePatch).toEqual(fixture.appearance_patch);
  });

  test('app_open fixture passes strict relative URL policy and ticket policy', () => {
    const fixture = loadFixture('app_open.json');
    const record = AppsParser.parseOpenRecord(fixture);
    expect(record.app?.key).toBe('release:demo');
    expect(AppKeys.parse('release:demo')?.pathPrefix).toBe('/apps/release/demo');
    expect(AppKeys.parse('dev:42:demo')?.pathPrefix).toBe('/apps/dev/42/demo');
    expect(AppKeys.parse('dev:0:demo')).toBeNull();
    expect(AppKeys.parse('release:../demo')).toBeNull();
    const expiredAt = Date.parse(fixture.ticket_expires_at) + 1;
    expect(() => AppLaunchPolicy.prepare(record, 'release:demo', expiredAt)).toThrow(/过期/);
    expect(() => AppLaunchPolicy.prepare(record, 'release:other', Date.parse(fixture.ticket_expires_at) - 1)).toThrow(/不匹配/);
    const prepared = AppLaunchPolicy.prepare(record, 'release:demo', Date.parse(fixture.ticket_expires_at) - 1);
    expect(prepared.ticket).toBe(fixture.launch_ticket);
    expect(() => AppUrlPolicy.validateEntryUrl('https://evil.test/apps/release/demo/', 'release:demo')).toThrow();
    expect(() => AppUrlPolicy.validateEntryUrl('/apps/release/demo/../other/', 'release:demo')).toThrow();
    expect(() => AppUrlPolicy.validateEntryUrl('/apps/release/demo/a%2f..', 'release:demo')).toThrow();
    expect(AppUrlPolicy.validateEntryUrl('/apps/release/demo/ui/index.html?x=1#h', 'release:demo').relativeUrl).toContain('#h');
  });

  test('claim/devices/keys fixtures parse without credential leakage', () => {
    const claim = loadFixture('claim_response.json');
    const key = parseClaimedKey(claim.key);
    expect(key.harnessId).toBe('h_01J00000000000000000000000');
    expect(key.token).toMatch(/^xg_/);
    const deviceReq = loadFixture('devices_register_request.json');
    expect(deviceReq).toEqual({
      platform: 'android',
      device_id: 'android-device-123',
      push_provider: 'fcm',
      push_token: 'fcm-placeholder-token-not-real',
    });
    const iosDeviceReq = loadFixture('devices_register_ios_request.json');
    expect(iosDeviceReq).toEqual({
      platform: 'ios',
      device_id: 'ios-device-123',
      push_provider: 'fcm',
      push_token: 'apns-placeholder-token-not-real',
    });
    const iosDeviceResp = loadFixture('devices_register_ios_response.json');
    expect(iosDeviceResp.device.platform).toBe('ios');
    expect(JSON.stringify(iosDeviceResp)).not.toContain('push_token');
    const devices = loadFixture('devices_list_response.json');
    expect(devices.devices).toHaveLength(2);
    expect(JSON.stringify(devices)).not.toContain('push_token');
    const keys = loadFixture('node_keys_list.json');
    expect(keys.keys).toHaveLength(2);
    expect(JSON.stringify(keys)).not.toContain('"token":');
  });

  test('error fixtures map to typed errors and preserve legacy error envelopes', () => {
    const unauthorized = loadFixture('error_unauthorized.json');
    const err = errorFromPayload(401, 'Unauthorized', JSON.stringify(unauthorized));
    expect(err.status).toBe(401);
    expect(err.code).toBe(unauthorized.code);
    const legacy = errorFromPayload(409, 'Conflict', JSON.stringify({ error: 'claim_conflict: key claimed' }));
    expect(legacy.code).toBe('claim_conflict');
    const server = serverErrorFromPayload(403, 'Forbidden', JSON.stringify(loadFixture('error_forbidden.json')));
    expect(server.status).toBe(403);
    expect(server.code).toBe(loadFixture('error_forbidden.json').code);
  });

  test('server wire request for login sends platform client and bearer-free headers', async () => {
    const transport = new MockTransport({
      handler: () =>
        jsonResponse(200, {
          user: { id: 'u1', email: 'user@example.test', role: 'user' },
          token: 'session-token',
          session_id: 's1',
          expires_at: '2026-01-01T00:00:00Z',
        }),
    });
    const client = new ServerClient({
      baseUrl: 'https://chat-server.example.com',
      transport,
      clientPlatform: 'ios',
      isRelease: true,
    });
    const auth = await client.login('user@example.test', 'password123');
    expect(auth.token).toBe('session-token');
    const req = transport.requests[0];
    expect(req.url).toBe('https://chat-server.example.com/v1/auth/login');
    expect(req.headers?.['X-Xgrass-Client']).toBe('ios');
    expect(req.headers?.Authorization).toBeUndefined();
    expect(JSON.parse(Buffer.from(req.bodyBase64!, 'base64').toString('utf8'))).toEqual({
      email: 'user@example.test',
      password: 'password123',
      client: 'ios',
    });
    expect(req.followRedirects).toBe(false);
    expect(normalizeServerUrl('https://chat-server.example.com/', { allowHttp: false })).toBe(
      'https://chat-server.example.com',
    );
    expect(() => normalizeServerUrl('http://127.0.0.1:3100', { allowHttp: false })).toThrow();
    expect(normalizeServerUrl('http://127.0.0.1:3100', { allowHttp: true })).toBe('http://127.0.0.1:3100');
  });

  test('settings validators enforce proxy, context, providers and MCP rules', () => {
    expect(validateProxyUrl('')).toBeNull();
    expect(validateProxyUrl('http://host.test:7890')).toBeNull();
    expect(validateProxyUrl('https://user:pass@host.test')).toBe('proxy.invalid');
    expect(validateProxyUrl('socks5://host.test:1080')).toBe('proxy.invalid');
    expect(sanitizeProxySummary('http://user:secret@host.test:7890/path')).toBe('http://host.test:7890');
    expect(validateContextSizeK('8')).toBe(8);
    expect(validateContextSizeK('1024')).toBe(1024);
    expect(validateContextSizeK('7')).toBeNull();
    expect(validateContextSizeK('128.5')).toBeNull();
    expect(parseEnvLines('A=1\nB=x=y').entries).toEqual([
      { key: 'A', value: '1' },
      { key: 'B', value: 'x=y' },
    ]);
    expect(parseEnvLines('BAD').error).toBe(true);
    expect(parseHeaderLines('Authorization: Bearer x\nX-A: y').entries).toHaveLength(2);
    expect(parseHeaderLines('invalid').error).toBe(true);
    expect(validateProviderForm({ displayName: '', baseUrl: '', source: 'custom', models: [{ id: 'm', contextWindow: null }], apiKey: '' })).toBe('models.nameRequired');
    expect(validateProviderForm({ displayName: 'X', baseUrl: '', source: 'custom', models: [{ id: 'm', contextWindow: null }], apiKey: '' })).toBe('models.urlRequired');
    expect(providerFetchesRemote('opencode-go')).toBe(true);
    expect(providerFetchesRemote('openai')).toBe(false);
    expect(providerFetchesRemote(null)).toBe(false);
    expect(validateProviderForm({ displayName: 'X', baseUrl: 'https://api.test', source: 'custom', models: [], apiKey: '' })).toBe('models.modelsRequired');
    expect(validateProviderForm({ displayName: 'X', baseUrl: 'https://api.test', source: 'custom', models: [{ id: 'm', contextWindow: 0 }], apiKey: '' })).toBe('models.contextRange');
    expect(validateProviderForm({ displayName: 'X', baseUrl: 'https://api.test', source: 'custom', models: [{ id: 'm', contextWindow: 8192 }], apiKey: '' })).toBeNull();
    const payload = buildProviderPayload({
      id: 'p1', displayName: 'P', baseUrl: 'https://api.test', source: 'custom',
      apiKey: '  ', models: [{ id: 'm', contextWindow: 128000 }], env: ['KEY'], retryMode: 'normal',
    });
    expect(payload).not.toHaveProperty('apiKey');
    expect(payload).toMatchObject({ id: 'p1', env: ['KEY'], retryMode: 'normal' });
    const mcp = buildMcpPayload({
      name: 's', transport: 'stdio', enabled: true, command: 'npx', args: 'a\nb', cwd: '/w', env: 'A=1', url: '', headers: '',
    });
    expect(mcp.error).toBeNull();
    expect(mcp.payload).toMatchObject({ name: 's', transport: 'stdio', args: ['a', 'b'], env: [{ key: 'A', value: '1' }] });
    expect(buildMcpPayload({ name: 's', transport: 'http', enabled: true, url: 'https://x', headers: 'bad' }).error).toBe('mcp.invalidHeader');
  });
});
