import { AppsController, AppViewHost } from '../src/core/appsController';
import { AppsRepository, AppUrlPolicy, AppLaunchPolicy, AppKeys, AppsParser } from '../src/core/apps';
import { TasksBridgeContext, validateTasksBridgeMessage, shouldRegisterTasksBridge, isAllowedTasksDocumentUrl } from '../src/core/tasksBridge';
import { HarnessClient } from '../src/core/harnessClient';
import { NodeSession } from '../src/core/session';
import { parseNodeMeta } from '../src/core/models';
import { MockTransport, jsonResponse } from './support/mockTransport';
import { PreviewRepository } from '../src/core/previewRepository';
import { MemoryPrefsStore, MemorySecureStore } from '../src/core/secureStore';
import {
  NotificationController,
  NotificationPort,
  LocalNotificationPayload,
  NotificationPermission,
} from '../src/core/notificationController';
import { utf8Decode } from '../src/core/bytes';
import { createStoredZip } from '../src/core/archive';
import type { HttpResponse } from '../src/core/transport';

const settle = (ms = 0) => new Promise<void>(resolve => setTimeout(() => resolve(), ms));

function makeSession(transport: MockTransport, generation = 1): NodeSession {
  return {
    ref: {
      nodeId: 'h1',
      harnessId: 'h1',
      label: '工作室 Mac',
      source: 'lan',
      origin: 'https://node.test',
      generation,
      relay: false,
      trusted: true,
    },
    client: new HarnessClient({ origin: 'https://node.test', token: 'xg_node', transport }),
    meta: parseNodeMeta({ protocol_version: 1, harness_id: 'h1', capabilities: {} }),
    token: 'xg_node',
    relayAccess: null,
    claimedKeyId: null,
    dispose: async () => undefined,
  };
}

describe('apps policy and controller', () => {
  test('strict entry URL and absolute URL policies reject traversal and foreign origins', () => {
    const good = AppUrlPolicy.validateEntryUrl('/apps/release/tasks/ui/index.html?x=1#frag', 'release:tasks');
    expect(good.pathPrefix).toBe('/apps/release/tasks');
    expect(AppUrlPolicy.validateEntryUrl('/apps/dev/7/tasks/ui/a', 'dev:7:tasks').pathPrefix).toBe('/apps/dev/7/tasks');
    const bad = [
      '/apps/release/tasks',
      '/apps/release/tasks/../x',
      '/apps/release/other/ui/x',
      '//evil.test/apps/release/tasks/ui/x',
      '/apps/release/tasks//ui/x',
      '/apps/release/tasks/%2e%2e/x',
      '/apps/release/tasks/ui\\x',
      'https://node.test/apps/release/tasks/ui/x',
      '/api/meta',
      '/apps/__launch',
    ];
    for (const url of bad) {
      expect(() => AppUrlPolicy.validateEntryUrl(url, 'release:tasks')).toThrow();
    }
    expect(AppUrlPolicy.isAllowedAbsoluteUrl('https://node.test/apps/release/tasks/ui/index.html?a=1', 'https://node.test', '/apps/release/tasks')).toBe(true);
    expect(AppUrlPolicy.isAllowedAbsoluteUrl('https://other.test/apps/release/tasks/ui/index.html', 'https://node.test', '/apps/release/tasks')).toBe(false);
    expect(AppUrlPolicy.isAllowedAbsoluteUrl('https://node.test/apps/release/tasks2/ui/x', 'https://node.test', '/apps/release/tasks')).toBe(false);
    expect(AppUrlPolicy.isAllowedAbsoluteUrl('https://node.test/apps/release/tasks/ui/../x', 'https://node.test', '/apps/release/tasks')).toBe(false);
  });

  test('cookie validation requires xg_app_* path-scoped cookies and no Domain', () => {
    const cookies = [
      'xg_app_a=1; Path=/apps/release/demo; HttpOnly; Secure',
      'xg_app_b=2; Path=/apps/release/demo; SameSite=Lax',
    ];
    expect(AppLaunchPolicy.validateCookies(cookies, '/apps/release/demo', 'https://node.test')).toEqual(cookies);
    expect(() => AppLaunchPolicy.validateCookies([], '/apps/release/demo', 'https://node.test')).toThrow();
    expect(() => AppLaunchPolicy.validateCookies(['session=1; Path=/apps/release/demo'], '/apps/release/demo', 'https://node.test')).toThrow();
    expect(() => AppLaunchPolicy.validateCookies(['xg_app_a=1; Path=/apps/release/demo; Domain=node.test'], '/apps/release/demo', 'https://node.test')).toThrow();
    expect(() => AppLaunchPolicy.validateCookies(['xg_app_a=1; Path=/'], '/apps/release/demo', 'https://node.test')).toThrow();
  });

  test('worker app-open event requires closed data fields', () => {
    const record = AppsParser.parseWorkerOpenEvent({
      type: 'app-open',
      source: 'worker',
      app: {
        app: { key: 'release:tasks', id: 'tasks', name: 'Tasks' },
        url: '/apps/release/tasks/ui/index.html',
        launch_url: '/apps/__launch',
        launch_ticket: 't1',
        ticket_expires_at: '2099-01-01T00:00:00Z',
      },
    });
    expect(record?.app?.key).toBe('release:tasks');
    expect(AppsParser.parseWorkerOpenEvent({ type: 'app-open', source: 'manual' })).toBeNull();
    expect(AppKeys.parse('release:tasks')?.pathPrefix).toBe('/apps/release/tasks');
  });

  test('controller serializes open/close, writes cookies, cleans storage and handles failures', async () => {
    const events: string[] = [];
    const host: AppViewHost & { cookies: string[] } = {
      cookies: [],
      async destroyCurrentView() {
        events.push('destroy');
      },
      async clearWebStorage() {
        events.push('clear');
      },
      async writeCookies(url, cookies) {
        events.push(`write:${url}`);
        this.cookies = cookies;
        return true;
      },
    };
    let closeShouldTimeout = false;
    let cookieFailure = false;
    let openCalls = 0;
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/api/apps')) {
          return jsonResponse(200, {
            apps: [
              { key: 'release:tasks', id: 'tasks', name: 'Tasks', status: 'running', builtin: true },
              { key: 'release:demo', id: 'demo', name: 'Demo', status: 'stopped' },
            ],
            diagnostics: [],
          });
        }
        if (spec.url.endsWith('/api/apps/open')) {
          openCalls += 1;
          return jsonResponse(200, {
            app: { key: 'release:tasks', id: 'tasks', name: 'Tasks', builtin: true },
            url: '/apps/release/tasks/ui/index.html?cap=1',
            launch_url: '/apps/__launch',
            launch_ticket: `ticket_${openCalls}`,
            ticket_expires_at: '2099-01-01T00:00:00Z',
          });
        }
        if (spec.url.endsWith('/apps/__launch/exchange')) {
          if (cookieFailure) return jsonResponse(200, { redirect_url: '/apps/release/tasks/ui/index.html' }, { setCookies: [] });
          return jsonResponse(
            200,
            { redirect_url: '/apps/release/tasks/ui/index.html?cap=1#frag' },
            {
              setCookies: [
                'xg_app_session=a; Path=/apps/release/tasks; HttpOnly',
                'xg_app_csrf=b; Path=/apps/release/tasks',
              ],
            },
          );
        }
        if (spec.url.endsWith('/api/apps/close')) {
          if (closeShouldTimeout) return new Promise(() => undefined);
          events.push('remote-close');
          return jsonResponse(200, { ok: true });
        }
        return jsonResponse(200, {});
      },
    });
    const session: NodeSession | null = makeSession(transport);
    const openedKeys: string[] = [];
    const controller = new AppsController({
      currentSession: () => session,
      isSessionCurrent: s => s === session,
      repository: new AppsRepository({ relayWebOrigin: 'https://chat.example.com', nowMs: () => Date.parse('2026-01-01T00:00:00Z') }),
      host,
      onAuthFailure: jest.fn(),
      closeTimeoutMs: 10,
      onOpenRequested: key => openedKeys.push(key),
    });
    controller.setUiVisible(true);
    controller.refreshList();
    await settle(5);
    expect(controller.list.getSnapshot().apps).toHaveLength(2);
    expect(controller.list.getSnapshot().apps[1].status).toBe('stopped');

    controller.openApp('release:tasks');
    expect(openedKeys).toEqual(['release:tasks']);
    await settle(20);
    expect(controller.viewer.getSnapshot()).toMatchObject({
      kind: 'showing',
      appKey: 'release:tasks',
      builtin: true,
      registerTasksBridge: true,
    });
    expect(host.cookies[0]).toContain('xg_app_session=a');
    expect(events.slice(0, 3)).toEqual(['destroy', 'clear', 'write:https://node.test/apps/release/tasks/ui/index.html']);
    // Exchange request must be credential-free
    const exchangeReq = transport.requests.find(r => r.url.endsWith('/apps/__launch/exchange'))!;
    expect(exchangeReq.headers?.Authorization).toBeUndefined();
    expect(exchangeReq.headers?.['X-Xgrass-Relay-Access']).toBeUndefined();

    controller.closeView();
    await settle(20);
    expect(controller.viewer.getSnapshot().kind).toBe('closed');
    expect(events).toContain('remote-close');
    expect(events[events.length - 1]).toBe('clear');

    // Cookie failure yields Failed state and clears storage.
    cookieFailure = true;
    controller.openApp('release:tasks');
    await settle(20);
    expect(controller.viewer.getSnapshot().kind).toBe('failed');
    expect((controller.viewer.getSnapshot() as any).message).toContain('Cookie');
    controller.closeView();
    await settle(20);

    // Close timeout marks unconfirmed notice.
    closeShouldTimeout = true;
    cookieFailure = false;
    controller.openApp('release:tasks');
    await settle(20);
    controller.closeView();
    await settle(40);
    expect(controller.list.getSnapshot().notice).toBe('已在本机关闭，节点未确认');
    controller.closeView();
    await settle(10);

    // Worker event while hidden is stored as the last pending item.
    closeShouldTimeout = false;
    controller.setUiVisible(false);
    const openedBefore = openedKeys.length;
    controller.onChatEvent(session.ref.generation, {
      type: 'app-open',
      raw: {
        type: 'app-open',
        source: 'worker',
        app: {
          app: { key: 'release:tasks', id: 'tasks', name: 'Tasks', builtin: true },
          url: '/apps/release/tasks/ui/index.html',
          launch_url: '/apps/__launch',
          launch_ticket: 't',
          ticket_expires_at: '2099-01-01T00:00:00Z',
        },
      },
    } as any);
    expect(controller.viewer.getSnapshot().kind).toBe('closed');
    controller.setUiVisible(true);
    await settle(20);
    expect(controller.viewer.getSnapshot().kind).toBe('showing');
    expect(openedKeys.length).toBe(openedBefore + 1);

    controller.onSessionReset(1);
    expect(controller.viewer.getSnapshot().kind).toBe('closed');
    expect(controller.list.getSnapshot().apps).toHaveLength(0);
    controller.dispose();
    void session;
  });
});

describe('Tasks native bridge validation', () => {
  const baseContext: TasksBridgeContext = {
    expectedOrigin: 'https://node.test',
    documentUrl: 'https://node.test/apps/release/tasks/ui/index.html?x=1',
    isMainFrame: true,
    sourceOrigin: 'https://node.test',
    expectedAppKey: 'release:tasks',
    builtin: true,
    active: true,
    ready: true,
    generation: 1,
    openId: 2,
  };
  test('only builtin release:tasks registers and document must be under /ui/', () => {
    expect(shouldRegisterTasksBridge('release:tasks', true)).toBe(true);
    expect(shouldRegisterTasksBridge('release:tasks', false)).toBe(false);
    expect(shouldRegisterTasksBridge('release:library', true)).toBe(false);
    expect(isAllowedTasksDocumentUrl('https://node.test/apps/release/tasks/ui/index.html', 'https://node.test')).toBe(true);
    expect(isAllowedTasksDocumentUrl('https://node.test/apps/release/tasks/ui/../evil.html', 'https://node.test')).toBe(false);
    expect(isAllowedTasksDocumentUrl('https://other.test/apps/release/tasks/ui/index.html', 'https://node.test')).toBe(false);
    expect(isAllowedTasksDocumentUrl('https://node.test/apps/release/tasks/other.html', 'https://node.test')).toBe(false);
  });

  test('validates origin, main frame, document, activity, readiness and monotonic focusSeq', () => {
    const state = { lastFocusSeq: 0 };
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.tasksReady' }), baseContext, state)).toEqual({
      kind: 'ready',
      activeMessage: { type: 'xgrass.tasksActive', active: true },
    });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), baseContext, state)).toEqual({
      kind: 'open-task',
      taskId: 42,
      focusSeq: undefined,
    });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42, focusSeq: 5 }), baseContext, state)).toEqual({
      kind: 'open-task',
      taskId: 42,
      focusSeq: 5,
    });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42, focusSeq: 5 }), baseContext, state)).toMatchObject({ kind: 'ignore', reason: 'stale_focus_seq' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: '42' }), baseContext, state)).toMatchObject({ kind: 'ignore' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, isMainFrame: false }, state)).toMatchObject({ kind: 'ignore', reason: 'not_main_frame' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, sourceOrigin: 'https://evil.test' }, state)).toMatchObject({ kind: 'ignore', reason: 'origin_mismatch' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, documentUrl: 'https://node.test/api/meta' }, state)).toMatchObject({ kind: 'ignore', reason: 'document_not_allowed' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, active: false }, state)).toMatchObject({ kind: 'ignore', reason: 'inactive' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, ready: false }, state)).toMatchObject({ kind: 'ignore', reason: 'not_ready' });
    expect(validateTasksBridgeMessage(JSON.stringify({ type: 'xgrass.openTaskPreview', taskId: 42 }), { ...baseContext, builtin: false }, state)).toMatchObject({ kind: 'ignore', reason: 'bridge_not_registered' });
    expect(validateTasksBridgeMessage('not json', baseContext, state)).toMatchObject({ kind: 'ignore', reason: 'invalid_json' });
  });
});

describe('PreviewRepository', () => {
  function repoWith(transport: MockTransport, generation = 1) {
    let session: NodeSession | null = makeSession(transport, generation);
    let currentGen = generation;
    const cacheWrites: string[] = [];
    const cacheClears: { count: number } = { count: 0 };
    const repository = new PreviewRepository({
      currentSession: () => session,
      isSessionCurrent: s => s === session && s.ref.generation === currentGen,
      transport,
      cachePort: {
        writeCacheFile: async (name, bytes) => {
          cacheWrites.push(name);
          return `file:///cache/${name}:${bytes.byteLength}`;
        },
        clearCache: async () => {
          cacheClears.count += 1;
        },
      },
    });
    return {
      repository,
      cacheWrites,
      cacheClears,
      reset() {
        currentGen += 1;
        session = makeSession(transport, currentGen);
        repository.onSessionReset();
      },
      setSession(s: NodeSession | null) {
        session = s;
      },
    };
  }

  test('pending local previews never hit network, preview zip locally and truncate text', async () => {
    const transport = new MockTransport();
    const { repository, cacheWrites } = repoWith(transport);
    const text = 'a'.repeat(40500);
    const textSource = {
      kind: 'pending-local' as const,
      id: 'p1',
      displayName: 'notes.txt',
      mime: 'text/plain',
      bytes: new TextEncoder().encode(text),
    };
    const prepared = await repository.prepare(textSource);
    expect(prepared.kind).toBe('text');
    expect(prepared.truncatedText).toBe(true);
    expect(prepared.text?.length).toBe(40000);
    expect(transport.requests).toHaveLength(0);
    expect(cacheWrites.length).toBe(1);
    expect(prepared.cachePath).toBeTruthy();
    expect(prepared.cachePath).toContain('notes.txt');

    const zipBytes = createStoredZip([{ name: 'docs/a.txt', data: new TextEncoder().encode('hi') }]);
    const archive = await repository.prepare({
      kind: 'pending-local',
      id: 'p2',
      displayName: 'bundle.zip',
      mime: 'application/zip',
      bytes: zipBytes,
    });
    expect(archive.kind).toBe('archive');
    expect(archive.archive?.entries[0].name).toBe('docs/a.txt');
    expect(transport.requests).toHaveLength(0);
    const unsupported = await repository.prepare({
      kind: 'pending-local',
      id: 'p3',
      displayName: 'disk.7z',
      mime: null,
      bytes: Uint8Array.from([1, 2, 3]),
    });
    expect(unsupported.kind).toBe('file');
    expect(transport.requests).toHaveLength(0);
  });

  test('node attachment fetch/download isolation, archive metadata only and generation fencing', async () => {
    let deferredResolve: (() => void) | null = null;
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/attachment/archive')) {
          return jsonResponse(200, {
            format: 'tar',
            entries: [{ name: 'dir/', size: 0, directory: true, unsafe: false, symlink: false }],
            truncated: false,
            encrypted: false,
          });
        }
        if (spec.url.includes('/api/attachment?path=%2Fworkspace%2Fa.txt')) {
          return new Promise(resolve => {
            deferredResolve = () =>
              resolve({
                status: 200,
                statusText: 'OK',
                headers: { 'content-type': 'text/plain' },
                setCookies: [],
                bodyText: 'hello node',
                bodyBase64: Buffer.from('hello node').toString('base64'),
              });
          });
        }
        return jsonResponse(404, {});
      },
    });
    const ctx = repoWith(transport);
    const archivePrepared = await ctx.repository.prepare({
      kind: 'node-attachment',
      id: 'n1',
      displayName: 'bundle.tar',
      path: '/workspace/bundle.tar',
      source: 'presented',
      size: 100,
      mime: 'application/x-tar',
    });
    expect(archivePrepared.kind).toBe('archive');
    expect(archivePrepared.archive?.format).toBe('tar');
    expect(transport.requests).toHaveLength(1);
    expect(transport.requests[0].url).toContain('/api/attachment/archive');
    expect(transport.requests[0].headers?.Authorization).toBe('Bearer xg_node');

    const unsupported = await ctx.repository.prepare({
      kind: 'node-attachment',
      id: 'n2',
      displayName: 'disk.7z',
      path: '/workspace/disk.7z',
      source: 'presented',
      size: 100,
      mime: null,
    });
    expect(unsupported.kind).toBe('file');
    expect(transport.requests).toHaveLength(1);

    const pending = ctx.repository.prepare({
      kind: 'node-attachment',
      id: 'n3',
      displayName: 'a.txt',
      path: '/workspace/a.txt',
      source: 'history',
      size: 10,
      mime: 'text/plain',
    });
    await settle(0);
    ctx.repository.onSessionReset();
    if (deferredResolve) (deferredResolve as () => void)();
    await expect(pending).rejects.toMatchObject({ code: 'stale_connection' });
    expect(ctx.cacheClears.count).toBe(1);
    expect(ctx.repository.registry.get('n1')).toBeNull();
  });

  test('external images use HTTPS only, carry no credentials and enforce 25 MiB limit', async () => {
    const transport = new MockTransport({
      handler: (spec): HttpResponse => {
        expect(spec.headers?.Authorization).toBeUndefined();
        expect(spec.headers?.Cookie).toBeUndefined();
        if (spec.url.includes('big')) {
          return {
            status: 200,
            statusText: 'OK',
            headers: { 'content-length': String(26 * 1024 * 1024), 'content-type': 'image/png' },
            setCookies: [],
            bodyText: '',
            bodyBase64: '',
          };
        }
        return {
          status: 200,
          statusText: 'OK',
          headers: { 'content-type': 'image/png' },
          setCookies: [],
          bodyText: '',
          bodyBase64: Buffer.from([1, 2, 3]).toString('base64'),
        };
      },
    });
    const ctx = repoWith(transport);
    const prepared = await ctx.repository.prepare({
      kind: 'external-https-image',
      id: 'e1',
      displayName: 'a.png',
      url: 'https://img.test/a.png',
      size: null,
    });
    expect(prepared.kind).toBe('image');
    expect(prepared.mime).toBe('image/png');
    expect(ctx.repository.dataUri(prepared)).toBe(`data:image/png;base64,${Buffer.from([1, 2, 3]).toString('base64')}`);
    await expect(
      ctx.repository.prepare({
        kind: 'external-https-image',
        id: 'e2',
        displayName: 'big.png',
        url: 'http://img.test/big.png',
        size: null,
      }),
    ).rejects.toMatchObject({ code: 'insecure_origin' });
    await expect(
      ctx.repository.prepare({
        kind: 'external-https-image',
        id: 'e3',
        displayName: 'big.png',
        url: 'https://img.test/big.png',
        size: null,
      }),
    ).rejects.toMatchObject({ code: 'too_large' });
  });
});

describe('NotificationController', () => {
  function makePort(isAndroid = true): NotificationPort & {
    shown: LocalNotificationPayload[];
    foregroundStarts: number;
    foregroundStops: number;
    permission: NotificationPermission;
  } {
    return {
      isAndroid,
      shown: [],
      foregroundStarts: 0,
      foregroundStops: 0,
      permission: 'not_determined',
      async permissionStatus() {
        return this.permission;
      },
      async requestPermission() {
        this.permission = 'granted';
        return 'granted';
      },
      async openSettings() {
        this.permission = 'granted';
      },
      async showLocal(payload) {
        this.shown.push(payload);
      },
      async cancelLocal() {},
      async startForeground() {
        this.foregroundStarts += 1;
      },
      async stopForeground() {
        this.foregroundStops += 1;
      },
    };
  }

  test('10-minute dedupe, foreground suppression, settings and permission gating', async () => {
    let now = 1_000_000;
    const port = makePort();
    const prefs = new MemoryPrefsStore();
    const controller = new NotificationController({
      prefs,
      port,
      now: () => now,
      foregroundTitle: 'Xgrass Chat',
      foregroundBody: 'notification.foregroundBody',
      defaultChannel: 'alerts',
    });
    await controller.initialize();
    await controller.requestPermission();
    expect(await controller.handleEvent('chat_done', 'h1', 'e1')).toBe(true);
    expect(port.shown).toHaveLength(1);
    expect(port.shown[0].body).toBe('notification.chatDoneBody');
    expect(await controller.handleEvent('chat_done', 'h1', 'e1')).toBe(false);
    expect(port.shown).toHaveLength(1);
    now += 10 * 60 * 1000 + 1;
    expect(await controller.handleEvent('chat_done', 'h1', 'e1')).toBe(true);
    expect(port.shown).toHaveLength(2);

    controller.setAppState({ focused: true, harnessId: 'h1', overlayVisible: false });
    expect(await controller.handleEvent('chat_done', 'h1', 'e2')).toBe(false);
    controller.setAppState({ focused: true, harnessId: 'h1', overlayVisible: true });
    expect(await controller.handleEvent('approval_ask', 'h1', 'e3')).toBe(true);
    expect(port.shown[port.shown.length - 1].channel).toBe('approval');

    await controller.updateSettings({ chatDone: false });
    expect(await controller.handleEvent('chat_done', 'h1', 'e4')).toBe(false);
    expect(JSON.parse((await prefs.get('xgrass.mobile.notifications'))!)).toMatchObject({ chatDone: false });

    await controller.updateSettings({ androidBackground: true });
    expect(port.foregroundStarts).toBe(1);
    expect(controller.foregroundActive.getSnapshot()).toBe(true);
    await controller.updateSettings({ androidBackground: false });
    expect(port.foregroundStops).toBe(1);
    await controller.updateSettings({ androidBackground: true });
    port.permission = 'denied';
    await controller.refreshPermission();
    await controller.unbindOnLogout();
    expect(port.foregroundStops).toBe(2);
    expect(controller.foregroundActive.getSnapshot()).toBe(false);
  });

  test('remote push shares dedupe window, avoids duplicate display, and tap routing validates node/session', async () => {
    const port = makePort();
    const prefs = new MemoryPrefsStore();
    const controller = new NotificationController({
      prefs,
      port,
      now: () => 5_000_000,
      foregroundTitle: 'Xgrass Chat',
      foregroundBody: 'notification.foregroundBody',
      defaultChannel: 'alerts',
    });
    await controller.initialize();
    await controller.requestPermission();
    await controller.handleRemotePush({ kind: 'schedule_reminder', harness_id: 'h1', event_id: 'evt1' });
    expect(port.shown).toHaveLength(0);
    // SSE duplicate after remote push is suppressed by shared dedupe.
    expect(await controller.handleEvent('schedule_reminder', 'h1', 'evt1')).toBe(false);
    expect(
      controller.resolveTap(
        { kind: 'schedule_reminder', harnessId: 'h1', eventId: 'evt1' },
        { sameAccount: true, sessionHarnessId: 'h1', sessionValid: true, generationValid: true },
      ).action,
    ).toBe('chat-sync');
    expect(
      controller.resolveTap(
        { kind: 'approval_ask', harnessId: 'h1', eventId: 'evt2' },
        { sameAccount: true, sessionHarnessId: 'h2', sessionValid: true, generationValid: true },
      ),
    ).toMatchObject({ action: 'connection-panel', reason: 'node_mismatch' });
    expect(
      controller.resolveTap(
        { kind: 'approval_ask', harnessId: 'h1', eventId: 'evt2' },
        { sameAccount: false, sessionHarnessId: 'h1', sessionValid: true, generationValid: true },
      ),
    ).toMatchObject({ action: 'connection-panel', reason: 'account_mismatch' });
    expect(
      controller.resolveTap(
        { kind: 'approval_ask', harnessId: 'h1', eventId: 'evt2' },
        { sameAccount: true, sessionHarnessId: 'h1', sessionValid: false, generationValid: false },
      ),
    ).toMatchObject({ action: 'connection-panel', reason: 'session_invalid' });

    const iosPort = makePort(false);
    const iosController = new NotificationController({
      prefs,
      port: iosPort,
      now: () => 1,
      foregroundTitle: 'Xgrass Chat',
      foregroundBody: 'notification.foregroundBody',
      defaultChannel: 'alerts',
    });
    await iosController.initialize();
    await iosController.updateSettings({ androidBackground: true });
    expect(iosPort.foregroundStarts).toBe(0);
  });
});

void utf8Decode;
void MemorySecureStore;
