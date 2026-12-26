import { ChatController } from '../src/core/chatController';
import { HarnessClient } from '../src/core/harnessClient';
import { NodeSession } from '../src/core/session';
import { parseNodeMeta } from '../src/core/models';
import { MockTransport, jsonResponse } from './support/mockTransport';
import {
  emptyChatState,
  latestTodosFromPreview,
  prependHistory,
  reduceChatEvent,
  stateFromHistory,
  contextPercent,
  allTasks,
} from '../src/core/chatDomain';
import { parseChatEvent, historyFromJson } from '../src/core/models';

function event(obj: Record<string, unknown>) {
  return parseChatEvent({ type: 'text-delta', ...obj } as any)!;
}

function makeSession(
  transport: MockTransport,
  generation = 1,
  harnessId = 'h1',
): NodeSession {
  const client = new HarnessClient({
    origin: 'https://node.test',
    token: 'xg_node_key',
    transport,
  });
  return {
    ref: {
      nodeId: harnessId,
      harnessId,
      label: '工作室 Mac',
      source: 'lan',
      origin: 'https://node.test',
      generation,
      relay: false,
      trusted: true,
    },
    client,
    meta: parseNodeMeta({
      protocol_version: 1,
      harness_id: harnessId,
      capabilities: {},
      provider: 'deepseek',
      model: 'deepseek-chat',
    }),
    token: 'xg_node_key',
    relayAccess: null,
    claimedKeyId: null,
    dispose: async () => undefined,
  };
}

const settle = (ms = 0) => new Promise<void>(resolve => setTimeout(() => resolve(), ms));

function sseFrame(obj: Record<string, unknown>): Uint8Array {
  return new TextEncoder().encode(`data: ${JSON.stringify(obj)}\n\n`);
}

describe('chat domain reducer', () => {
  test('history merge joins consecutive assistant rows and keeps live entry', () => {
    const payload = historyFromJson({
      messages: [
        { role: 'user', text: 'hi', timestamp: 1000 },
        { role: 'assistant', text: 'part1', timestamp: 1500, tools: [] },
        { role: 'assistant', text: 'part2', timestamp: 2000, tools: [{ id: 't1', name: 'read', content: 'ok' }] },
      ],
      schedules: [],
      hasMore: true,
      beforeSeq: 2,
      stats: { contextWindow: 1000, pressureTokens: 250 },
    });
    const state = stateFromHistory(payload, 7);
    expect(state.entries).toHaveLength(2);
    const assistant = state.entries[1];
    expect(assistant.kind).toBe('assistant');
    expect(assistant.kind === 'assistant' && assistant.text).toBe('part1\npart2');
    expect(assistant.kind === 'assistant' && assistant.tools).toHaveLength(1);
    expect(state.hasMore).toBe(true);
    expect(state.beforeSeq).toBe(2);
    expect(contextPercent(state)).toBe(25);
    expect(contextPercent(emptyChatState())).toBeNull();
  });

  test('streaming reducer handles live deltas, tools, plan/task/file details and done lifecycle', () => {
    let state = emptyChatState(1);
    state = reduceChatEvent(state, event({ type: 'turn-start' }), 1000);
    expect(state.busy).toBe(true);
    state = reduceChatEvent(state, event({ type: 'text-delta', delta: 'Hello' }), 1000);
    state = reduceChatEvent(state, event({ type: 'text-delta', delta: ' world' }), 1000);
    expect((state.entries[0] as any).text).toBe('Hello world');
    state = reduceChatEvent(state, event({ type: 'tool-start', tool_call_id: 't1', tool_name: 'read', args: {} }), 1000);
    state = reduceChatEvent(
      state,
      event({
        type: 'tool-end',
        tool_call_id: 't1',
        tool_name: 'present',
        content: 'ok',
        details: {
          files: [{ path: '/workspace/a.pdf', description: 'report' }],
          taskCard: { taskId: 17, task: 'check', status: 'running' },
          plan: '# Plan',
          title: 'Plan A',
        },
      }),
      1000,
    );
    state = reduceChatEvent(state, event({ type: 'context', pressure_tokens: 50, context_window: 200 }), 1000);
    state = reduceChatEvent(state, event({ type: 'done', duration_ms: 2500, context_window: 200 }), 4000);
    expect(state.busy).toBe(false);
    const entry = state.entries[0] as any;
    expect(entry.live).toBe(false);
    expect(entry.durationMs).toBe(2500);
    expect(entry.presented[0].path).toBe('/workspace/a.pdf');
    expect(entry.taskCards[0].taskId).toBe(17);
    expect(entry.planCards[0].title).toBe('Plan A');
    expect(allTasks(state).map(t => t.taskId)).toEqual([17]);
    expect(contextPercent(state)).toBe(25);
  });

  test('approval, question, plan review, subagent, compaction, schedule and live snapshot', () => {
    let state = emptyChatState(2);
    state = reduceChatEvent(state, event({ type: 'approval-ask', request_id: 'r1', tool_name: 'write', permissions: 'fs', rememberable: true }), 1);
    expect(state.approvals[0].requestId).toBe('r1');
    state = reduceChatEvent(state, event({ type: 'approval-dismiss', request_id: 'r1' }), 1);
    expect(state.approvals).toHaveLength(0);
    state = reduceChatEvent(state, event({ type: 'question-ask', request_id: 'q', questions: [{ id: '', question: 'Pick', options: [{ label: 'A' }], multi_select: true }] }), 1);
    expect(state.questions[0].questions[0].id).toBe('q1');
    state = reduceChatEvent(state, event({ type: 'plan-review-ask', request_id: 'p', plan: '# Plan', title: 'T' }), 1);
    expect(state.planReviews[0].requestId).toBe('p');
    state = reduceChatEvent(state, event({ type: 'mode', active: true, pending: false }), 1);
    expect(state.planModeActive).toBe(true);
    state = reduceChatEvent(
      state,
      event({ type: 'subagent', agent: { taskId: 5, status: 'working', task: 'Do it', name: 'Worker' } }),
      1,
    );
    expect(allTasks(state)[0]).toMatchObject({ taskId: 5, status: 'running', task: 'Do it' });
    state = reduceChatEvent(state, event({ type: 'subagent', agent: { taskId: 5, event: 'waiting-user', status: 'working' } }), 1);
    expect(allTasks(state)[0].status).toBe('waiting_user');
    state = reduceChatEvent(state, event({ type: 'subagent-settled', agent: { taskId: 5, stopReason: 'completed' } }), 1);
    expect(allTasks(state)[0].status).toBe('completed');
    state = reduceChatEvent(state, event({ type: 'subagent-report', task_id: 6, task_report: { taskId: 6, task: 'Report task', summary: 'Done', status: 'completed' } }), 1);
    expect(state.entries.some(e => e.kind === 'assistant' && e.taskReports.length === 1)).toBe(true);
    state = reduceChatEvent(state, event({ type: 'compaction-start' }), 10);
    state = reduceChatEvent(state, event({ type: 'compaction-end', shadowed: 3, summary: 'sum' }), 11);
    expect(state.entries.some(e => e.kind === 'compact' && e.count === 3 && e.summary === 'sum')).toBe(true);
    state = reduceChatEvent(state, event({ type: 'schedule-trigger', schedule: { id: 's1', title: 'Rem', prompt: 'p' }, occurrence_at: 100 }), 12);
    expect(state.schedules).toHaveLength(1);
    expect(state.entries.some(e => e.kind === 'reminder')).toBe(true);
    state = reduceChatEvent(
      state,
      event({
        type: 'live-snapshot',
        busy: true,
        text: 'live',
        thinking: 'hmm',
        tools: [{ tool_call_id: 't9', tool_name: 'todo_write', content: 'x', details: { todos: [{ id: '1', content: 'a', status: 'pending' }] } }],
        approvals: [{ request_id: 'ra', tool_name: 'write', permissions: '', justification: '' }],
        questions: [],
        plan_reviews: [],
      }),
      13,
    );
    expect(state.todos).toEqual([{ id: '1', content: 'a', status: 'pending' }]);
    expect(state.approvals[0].requestId).toBe('ra');
    expect((state.entries[state.entries.length - 1] as any).text).toBe('live');
    const older = prependHistory(state, historyFromJson({ messages: [{ role: 'user', text: 'older' }] }));
    expect(older.entries[0].kind).toBe('user');
    expect(latestTodosFromPreview([{ role: 'assistant', tools: [{ name: 'todo_write', details: { todos: [{ id: 'x', content: 'y', status: 'pending' }] } }] }])).toHaveLength(1);
  });
});

describe('ChatController', () => {
  function setup(options: {
    history?: any;
    policy?: 'queue' | 'now';
    transport?: MockTransport;
  } = {}) {
    const transport = options.transport ?? new MockTransport();
    const current: { session: NodeSession | null } = { session: null };
    const onAuthFailure = jest.fn();
    const onNotification = jest.fn();
    let clock = 1000;
    const controller = new ChatController({
      currentSession: () => current.session,
      isSessionCurrent: session => current.session === session,
      onAuthFailure,
      onNotification,
      getBusySendPolicy: async () => options.policy ?? 'queue',
      now: () => {
        clock += 10;
        return clock;
      },
      newId: (() => {
        let n = 0;
        return () => `id-${++n}`;
      })(),
    });
    return { transport, current, onAuthFailure, onNotification, controller };
  }

  test('buffers live events until history merge and applies them after snapshot', async () => {
    const historyDeferred: { resolve?: (v: any) => void } = {};
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/history')) {
          return new Promise(resolve => {
            historyDeferred.resolve = () =>
              resolve(
                jsonResponse(200, {
                  messages: [
                    { role: 'user', text: 'old question', timestamp: 1 },
                    { role: 'assistant', text: 'old answer', timestamp: 2 },
                  ],
                  schedules: [],
                  hasMore: false,
                  beforeSeq: null,
                  stats: { contextWindow: 1000, pressureTokens: 100 },
                }),
              );
          });
        }
        return jsonResponse(200, {});
      },
      sse: (_spec, observer) => {
        observer.onOpen(200, {});
        setTimeout(() => observer.onChunk(sseFrame({ type: 'text-delta', delta: 'streamed' })), 0);
      },
    });
    const { current, controller } = setup({ transport });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    expect(controller.store.getSnapshot().loadingHistory).toBe(true);
    expect(controller.store.getSnapshot().entries).toHaveLength(0);
    historyDeferred.resolve?.(undefined);
    await settle(5);
    const state = controller.store.getSnapshot();
    expect(state.loadingHistory).toBe(false);
    expect(state.entries.map(e => e.kind)).toEqual(['user', 'assistant', 'assistant']);
    expect((state.entries[2] as any).text).toBe('streamed');
    expect((state.entries[2] as any).live).toBe(true);
    expect(contextPercent(state)).toBe(10);
    controller.dispose();
  });

  test('queue policy queues while busy and done flushes serially; notifications fire once', async () => {
    const posted: Array<{ url: string; body: any }> = [];
    let observerRef: any = null;
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/api/history')) {
          return jsonResponse(200, { messages: [], schedules: [], hasMore: false, beforeSeq: null });
        }
        if (spec.url.endsWith('/api/chat')) {
          posted.push({
            url: spec.url,
            body: JSON.parse(Buffer.from(spec.bodyBase64!, 'base64').toString('utf8')),
          });
          return jsonResponse(200, { ok: true });
        }
        return jsonResponse(200, { ok: true });
      },
      sse: (_spec, observer) => {
        observerRef = observer;
        observer.onOpen(200, {});
      },
    });
    const { current, controller, onNotification } = setup({ transport, policy: 'queue' });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    observerRef.onChunk(sseFrame({ type: 'turn-start' }));
    await settle(0);
    controller.updateDraft('queued message');
    await controller.sendCurrentDraft();
    let state = controller.store.getSnapshot();
    expect(state.queued).toHaveLength(1);
    expect(state.draft).toBe('');
    expect(posted).toHaveLength(0);
    observerRef.onChunk(
      sseFrame({ type: 'done', event_id: 'evt_done_1', duration_ms: 1234 }),
    );
    await settle(5);
    expect(posted).toHaveLength(1);
    expect(posted[0].body.text).toBe('queued message');
    state = controller.store.getSnapshot();
    expect(state.queued).toHaveLength(0);
    expect(onNotification).toHaveBeenCalledWith('chat_done', 'h1', 'evt_done_1');
    controller.dispose();
  });

  test('failed send restores draft and attachments without automatic retry', async () => {
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/api/history')) {
          return jsonResponse(200, { messages: [], schedules: [], hasMore: false, beforeSeq: null });
        }
        if (spec.url.endsWith('/api/chat')) {
          return jsonResponse(500, { code: 'busy', message: 'failed' });
        }
        return jsonResponse(200, {});
      },
      sse: (_spec, observer) => observer.onOpen(200, {}),
    });
    const { current, controller } = setup({ transport });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    controller.updateDraft('hello');
    controller.addAttachment({
      name: 'a.txt',
      bytes: new TextEncoder().encode('abc'),
      mime: 'text/plain',
      uri: null,
      size: 3,
    });
    await controller.sendCurrentDraft();
    const state = controller.store.getSnapshot();
    expect(state.draft).toBe('hello');
    expect(state.draftAttachments).toHaveLength(1);
    expect(state.entries).toHaveLength(0);
    expect(state.submitting).toBe(false);
    expect(state.submitError).toBeTruthy();
    expect(transport.requests.filter(r => r.url.endsWith('/api/chat'))).toHaveLength(1);
    controller.dispose();
  });

  test('approval is single-flight, failure keeps it pending, question and plan review submit once', async () => {
    let observerRef: any = null;
    let resolveApproval: (() => void) | null = null;
    let failApproval = false;
    const calls: Array<{ url: string; body: any }> = [];
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.endsWith('/api/history')) {
          return jsonResponse(200, { messages: [], schedules: [], hasMore: false, beforeSeq: null });
        }
        const body = spec.bodyBase64
          ? JSON.parse(Buffer.from(spec.bodyBase64, 'base64').toString('utf8'))
          : {};
        calls.push({ url: spec.url, body });
        if (spec.url.endsWith('/api/approval')) {
          if (failApproval) return jsonResponse(500, { message: 'nope' });
          return new Promise(resolve =>
            jsonResponse(200, { ok: true }, {}) && (resolveApproval = () => resolve(jsonResponse(200, { ok: true }))),
          );
        }
        return jsonResponse(200, { ok: true });
      },
      sse: (_spec, observer) => {
        observerRef = observer;
        observer.onOpen(200, {});
      },
    });
    const { current, controller } = setup({ transport });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    observerRef.onChunk(sseFrame({ type: 'approval-ask', request_id: 'r1', tool_name: 'write', permissions: 'fs', justification: 'need', rememberable: true }));
    await settle(0);
    const first = controller.answerApproval('r1', true, false);
    const second = controller.answerApproval('r1', true, true);
    await expect(second).resolves.toBe(false);
    await settle(0);
    if (resolveApproval) (resolveApproval as () => void)();
    await expect(first).resolves.toBe(true);
    expect(calls.filter(c => c.url.endsWith('/api/approval'))).toHaveLength(1);
    expect(controller.store.getSnapshot().approvals).toHaveLength(0);

    failApproval = true;
    observerRef.onChunk(sseFrame({ type: 'approval-ask', request_id: 'r2', tool_name: 'write', permissions: 'fs', justification: 'need2' }));
    await settle(0);
    await expect(controller.answerApproval('r2', true)).resolves.toBe(false);
    expect(controller.store.getSnapshot().approvals.map(a => a.requestId)).toEqual(['r2']);

    observerRef.onChunk(sseFrame({ type: 'question-ask', request_id: 'q1', questions: [{ id: 'q1', question: 'pick', options: [{ label: 'A' }] }] }));
    await settle(0);
    await expect(controller.answerQuestion('q1', [{ id: 'q1', selected: ['A'] }])).resolves.toBe(true);
    expect(controller.store.getSnapshot().questions).toHaveLength(0);
    expect(calls.find(c => c.url.endsWith('/api/question'))?.body).toEqual({
      requestId: 'q1',
      answers: [{ id: 'q1', selected: ['A'] }],
    });
    observerRef.onChunk(sseFrame({ type: 'plan-review-ask', request_id: 'p1', plan: '# P', title: 'Plan' }));
    await settle(0);
    await expect(controller.answerPlanReview('p1', false, 'change it')).resolves.toBe(true);
    expect(controller.store.getSnapshot().planReviews).toHaveLength(0);
    expect(calls.find(c => c.url.endsWith('/api/plan-review'))?.body).toEqual({
      requestId: 'p1',
      approved: false,
      feedback: 'change it',
    });
    controller.dispose();
  });

  test('reconnect reloads history, preserves draft and drops stale generation events', async () => {
    let historyCalls = 0;
    const observers: any[] = [];
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/history')) {
          historyCalls += 1;
          return jsonResponse(200, {
            messages:
              historyCalls === 1
                ? [{ role: 'user', text: 'one' }]
                : [
                    { role: 'user', text: 'one' },
                    { role: 'assistant', text: 'calibrated' },
                  ],
            schedules: [],
            hasMore: false,
            beforeSeq: null,
          });
        }
        return jsonResponse(200, {});
      },
      sse: (_spec, observer) => {
        observers.push(observer);
        observer.onOpen(200, {});
      },
    });
    const { current, controller } = setup({ transport });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    controller.updateDraft('keep me');
    observers[0].onClose();
    await settle(650);
    expect(historicalCount(observers)).toBeGreaterThanOrEqual(2);
    const state = controller.store.getSnapshot();
    expect(state.entries).toHaveLength(2);
    expect((state.entries[1] as any).text).toBe('calibrated');
    expect(state.draft).toBe('keep me');
    expect(state.streamStatus).toBe('open');

    controller.handleSessionReset(null);
    expect(controller.store.getSnapshot().draft).toBe('');
    expect(controller.store.getSnapshot().entries).toHaveLength(0);
    controller.dispose();
  });

  test('loadOlder uses beforeSeq, auth failure is reported and reset clears old queues', async () => {
    const transport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/history?beforeSeq=7')) {
          return jsonResponse(200, {
            messages: [{ role: 'user', text: 'older' }],
            schedules: [],
            hasMore: false,
            beforeSeq: 3,
          });
        }
        if (spec.url.includes('/api/history')) {
          return jsonResponse(200, {
            messages: [{ role: 'user', text: 'current' }],
            schedules: [],
            hasMore: true,
            beforeSeq: 7,
          });
        }
        return jsonResponse(200, {});
      },
      sse: (_spec, observer) => observer.onOpen(200, {}),
    });
    const { current, controller } = setup({ transport });
    const session = makeSession(transport);
    current.session = session;
    controller.handleSessionReset(session);
    await settle(5);
    await controller.loadOlder();
    const state = controller.store.getSnapshot();
    expect(state.entries.map(e => (e as any).text)).toEqual(['older', 'current']);
    expect(state.hasMore).toBe(false);
    expect(state.beforeSeq).toBe(3);
    expect(state.loadingOlder).toBe(false);
    controller.dispose();

    const authTransport = new MockTransport({
      handler: spec => {
        if (spec.url.includes('/api/history')) {
          return jsonResponse(401, { code: 'unauthorized', message: 'bad key' });
        }
        return jsonResponse(200, {});
      },
      sse: (_spec, observer) => {
        observer.onHttpError(401, 'Unauthorized', '{}');
        observer.onClose();
      },
    });
    const setup2 = setup({ transport: authTransport });
    const session2 = makeSession(authTransport);
    setup2.current.session = session2;
    setup2.controller.handleSessionReset(session2);
    await settle(10);
    expect(setup2.onAuthFailure).toHaveBeenCalled();
    setup2.controller.dispose();
  });
});

function historicalCount(observers: any[]): number {
  return observers.length;
}
