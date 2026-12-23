import test from "node:test";
import assert from "node:assert/strict";
import { HarnessError } from "./harnessClient.ts";
import {
  PageLoadController,
  isRetryableLoadError,
  type LoadRetryPolicy,
  type LoadTimerApi,
  type PageLoadCallbacks,
  type PageLoadTransport,
  type PageResourceState,
  type PageSseStatus,
  type RunWithRetryOptions,
} from "./pageLoader.ts";
import { runWithRetry } from "./pageLoader.ts";
import type {
  AppListPayload,
  ChatEvent,
  HistoryPayload,
  Meta,
} from "./types.ts";

const EMPTY_HISTORY: HistoryPayload = { messages: [], schedules: [] };
const EMPTY_APPS: AppListPayload = { apps: [], diagnostics: [] };
const BASE_META = {
  harness_id: "h_test",
  protocol_version: 1,
  capabilities: { apps: true, apps_remote: true },
  provider: "test",
  model: "test",
  workdir: "/tmp/work",
  thinking: "off",
  permission: "workspace-write",
  schedules: 0,
} as Meta;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (failure: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flushMicrotasks(): Promise<void> {
  for (let index = 0; index < 12; index += 1) await Promise.resolve();
  await new Promise<void>((resolve) => setTimeout(resolve, 0));
}

class FakeTimers implements LoadTimerApi {
  private now = 0;
  private nextId = 1;
  private tasks = new Map<number, { at: number; fn: () => void }>();

  setTimeout(handler: () => void, ms: number): unknown {
    const id = this.nextId++;
    this.tasks.set(id, { at: this.now + Math.max(0, ms), fn: handler });
    return id;
  }

  clearTimeout(handle: unknown): void {
    this.tasks.delete(handle as number);
  }

  get pending(): number {
    return this.tasks.size;
  }

  async advance(ms: number): Promise<void> {
    this.now += ms;
    await flushMicrotasks();
    for (;;) {
      let chosen: [number, { at: number; fn: () => void }] | null = null;
      for (const entry of this.tasks) {
        const [id, task] = entry;
        if (task.at > this.now) continue;
        if (
          !chosen ||
          task.at < chosen[1].at ||
          (task.at === chosen[1].at && id < chosen[0])
        ) {
          chosen = entry;
        }
      }
      if (!chosen) break;
      this.tasks.delete(chosen[0]);
      chosen[1].fn();
      await flushMicrotasks();
    }
    await flushMicrotasks();
  }
}

type Handler<T> = (signal: AbortSignal | undefined, call: number) => Promise<T>;
type SubscribeHandler = NonNullable<PageLoadTransport["subscribe"]>;

interface HarnessOptions {
  policy?: Partial<LoadRetryPolicy>;
  reconnectRefreshTimeoutMs?: number;
  history?: Handler<HistoryPayload>;
  apps?: Handler<AppListPayload>;
  meta?: Handler<Meta>;
  subscribe?: SubscribeHandler;
}

function createHarness(options: HarnessOptions = {}) {
  let generation = 1;
  const timers = new FakeTimers();
  let historyCalls = 0;
  let appsCalls = 0;
  let metaCalls = 0;
  let subscribeCalls = 0;
  const historySignals: AbortSignal[] = [];
  const appsSignals: AbortSignal[] = [];
  const historyPayloads: HistoryPayload[] = [];
  const appsPayloads: AppListPayload[] = [];
  const metaPayloads: Meta[] = [];
  const historyStates: PageResourceState[] = [];
  const appsStates: PageResourceState[] = [];
  const subscriptionErrors: Array<string | null> = [];
  const sseStatuses: PageSseStatus[] = [];
  const historyFailures: unknown[] = [];
  const appsFailures: unknown[] = [];
  const events: ChatEvent[] = [];
  const subscriptions: Array<{
    onEvent: (event: ChatEvent) => void;
    onStatus?: (status: string) => void;
    options?: {
      reconnectRefreshTimeoutMs?: number;
      onReconnected?: (signal?: AbortSignal) => void | Promise<void>;
    };
    unsubscribeCalls: number;
  }> = [];

  let historyHandler =
    options.history ?? (async () => ({ messages: [], schedules: [] }));
  let appsHandler = options.apps ?? (async () => ({ apps: [], diagnostics: [] }));
  let metaHandler = options.meta ?? (async () => BASE_META);

  const transport: PageLoadTransport = {
    getConnectionGeneration: () => generation,
    meta: (requestOptions) => {
      metaCalls += 1;
      return metaHandler(requestOptions?.signal, metaCalls);
    },
    history: (requestOptions) => {
      historyCalls += 1;
      historySignals.push(requestOptions?.signal as AbortSignal);
      return historyHandler(requestOptions?.signal, historyCalls);
    },
    appsList: (requestOptions) => {
      appsCalls += 1;
      appsSignals.push(requestOptions?.signal as AbortSignal);
      return appsHandler(requestOptions?.signal, appsCalls);
    },
    subscribe: (onEvent, onStatus, subscribeOptions) => {
      subscribeCalls += 1;
      const record = {
        onEvent,
        onStatus,
        options: subscribeOptions,
        unsubscribeCalls: 0,
      };
      subscriptions.push(record);
      if (options.subscribe) {
        return options.subscribe(
          onEvent,
          onStatus,
          subscribeOptions as Parameters<SubscribeHandler>[2],
        );
      }
      return Promise.resolve(() => {
        record.unsubscribeCalls += 1;
      });
    },
  };

  const callbacks: PageLoadCallbacks = {
    onHistory: (payload) => historyPayloads.push(payload),
    onApps: (payload) => appsPayloads.push(payload),
    onMeta: (meta) => metaPayloads.push(meta),
    onHistoryState: (state) => historyStates.push(state),
    onAppsState: (state) => appsStates.push(state),
    onSseStatus: (status) => sseStatuses.push(status),
    onSubscriptionError: (error) => subscriptionErrors.push(error),
    onHistoryFailure: (failure) => historyFailures.push(failure),
    onAppsFailure: (failure) => appsFailures.push(failure),
    onEvent: (event) => events.push(event),
  };

  const controller = new PageLoadController({
    transport,
    callbacks,
    timers,
    policy: options.policy ?? {
      maxAttempts: 3,
      delaysMs: [500, 1500],
      timeoutMs: 15_000,
    },
    reconnectRefreshTimeoutMs: options.reconnectRefreshTimeoutMs,
  });

  return {
    controller,
    transport,
    timers,
    callbacks,
    historyPayloads,
    appsPayloads,
    metaPayloads,
    historyStates,
    appsStates,
    subscriptionErrors,
    sseStatuses,
    historyFailures,
    appsFailures,
    events,
    historySignals,
    appsSignals,
    subscriptions,
    get historyCalls() {
      return historyCalls;
    },
    get appsCalls() {
      return appsCalls;
    },
    get metaCalls() {
      return metaCalls;
    },
    get subscribeCalls() {
      return subscribeCalls;
    },
    get lastHistoryState() {
      return historyStates[historyStates.length - 1];
    },
    get lastAppsState() {
      return appsStates[appsStates.length - 1];
    },
    setGeneration(next: number) {
      generation = next;
    },
    setHistoryHandler(handler: Handler<HistoryPayload>) {
      historyHandler = handler;
    },
    setAppsHandler(handler: Handler<AppListPayload>) {
      appsHandler = handler;
    },
    setHistorySubscribe(handler: SubscribeHandler) {
      options.subscribe = handler;
      transport.subscribe = (onEvent, onStatus, subscribeOptions) => {
        subscribeCalls += 1;
        return handler(
          onEvent,
          onStatus,
          subscribeOptions as Parameters<SubscribeHandler>[2],
        );
      };
    },
  };
}

test("apps and history load independently while a pending meta request is shared once", async () => {
  const appsGate = deferred<AppListPayload>();
  const historyGate = deferred<HistoryPayload>();
  const metaGate = deferred<Meta>();
  const harness = createHarness({
    meta: () => metaGate.promise,
    history: () => historyGate.promise,
    apps: () => appsGate.promise,
  });

  harness.controller.start(1);
  assert.equal(harness.historyCalls, 1);
  assert.equal(harness.appsCalls, 1);
  assert.equal(harness.metaCalls, 1);
  assert.equal(harness.lastHistoryState.loading, true);
  assert.equal(harness.lastAppsState.loading, true);

  // A concurrent composer meta read shares the same in-flight request.
  const metaA = harness.controller.requestMeta();
  const metaB = harness.controller.requestMeta();
  assert.equal(harness.metaCalls, 1);
  assert.equal(metaA, metaB);

  appsGate.resolve({
    apps: [{ key: "release:demo", name: "Demo" } as never],
    diagnostics: [],
  });
  await flushMicrotasks();
  assert.equal(harness.appsPayloads.length, 1);
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.historyPayloads.length, 0);
  assert.equal(harness.lastHistoryState.loading, true);
  assert.equal(harness.subscribeCalls, 0);

  historyGate.resolve(EMPTY_HISTORY);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(harness.metaPayloads.length, 0);
  metaGate.resolve(BASE_META);
  await flushMicrotasks();
  assert.equal(harness.metaPayloads.length, 1);
  harness.controller.stop();
});

test("history can finish first and apps still complete independently", async () => {
  const appsGate = deferred<AppListPayload>();
  const historyGate = deferred<HistoryPayload>();
  const harness = createHarness({
    meta: () => new Promise<Meta>(() => {}),
    history: () => historyGate.promise,
    apps: () => appsGate.promise,
  });
  harness.controller.start(1);
  historyGate.resolve(EMPTY_HISTORY);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(harness.lastAppsState.loading, true);
  assert.equal(harness.appsPayloads.length, 0);
  appsGate.resolve(EMPTY_APPS);
  await flushMicrotasks();
  assert.equal(harness.appsPayloads.length, 1);
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  harness.controller.stop();
});

test("history retries a temporary 502 once and subscribes only after success", async () => {
  const harness = createHarness({
    history: async (_signal, call) => {
      if (call === 1) {
        throw new HarnessError("bad gateway", { status: 502, code: "bad_gateway" });
      }
      return EMPTY_HISTORY;
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  assert.equal(harness.historyPayloads.length, 0);
  assert.equal(harness.lastHistoryState.loading, true);
  assert.equal(harness.lastHistoryState.error, null);
  assert.equal(harness.subscribeCalls, 0);

  await harness.timers.advance(500);
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.historyPayloads.length, 1);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(harness.subscriptions.length, 1);

  // A later same-generation refresh success never creates a second subscription.
  harness.setHistoryHandler(async () => EMPTY_HISTORY);
  await harness.controller.retryHistory();
  await flushMicrotasks();
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("retries stop after three attempts and a manual retry recovers into the same subscription entry", async () => {
  const harness = createHarness({
    history: async () => {
      throw new HarnessError("service unavailable", {
        status: 503,
        code: "unavailable",
      });
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  await harness.timers.advance(500);
  assert.equal(harness.historyCalls, 2);
  await harness.timers.advance(1500);
  assert.equal(harness.historyCalls, 3);
  assert.equal(harness.historyPayloads.length, 0);
  assert.equal(harness.subscribeCalls, 0);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: false,
    error: "service unavailable",
  });
  assert.equal(harness.historyFailures.length, 1);

  harness.setHistoryHandler(async () => EMPTY_HISTORY);
  await harness.controller.retryHistory();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 4);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("an apps timeout does not block history and recovers on the next attempt", async () => {
  let releaseSecondApps: (() => void) | null = null;
  const harness = createHarness({
    policy: { maxAttempts: 3, delaysMs: [500, 1500], timeoutMs: 100 },
    history: async () => EMPTY_HISTORY,
    apps: async (_signal, call) => {
      if (call === 1) return new Promise<AppListPayload>(() => {});
      releaseSecondApps?.();
      return EMPTY_APPS;
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(harness.appsCalls, 1);
  assert.equal(harness.lastAppsState.loading, true);

  await harness.timers.advance(100);
  assert.equal(harness.appsCalls, 1);
  assert.equal(harness.lastAppsState.loading, true);

  await harness.timers.advance(500);
  assert.equal(harness.appsCalls, 2);
  assert.equal(harness.appsPayloads.length, 1);
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  void releaseSecondApps;
  harness.controller.stop();
});

test("refresh sequencing drops late old success/failure and aborts the old request", async () => {
  const first = deferred<HistoryPayload>();
  const second = deferred<HistoryPayload>();
  const third = deferred<HistoryPayload>();
  const fourth = deferred<HistoryPayload>();
  const harness = createHarness({
    history: (_signal, call) => {
      if (call === 1) return first.promise;
      if (call === 2) return second.promise;
      if (call === 3) return third.promise;
      return fourth.promise;
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);

  const secondLoad = harness.controller.retryHistory();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.historySignals[0].aborted, true);
  second.resolve({ ...EMPTY_HISTORY });
  await secondLoad;
  // Resolve the first request late: ignored and no extra callback/subscription.
  first.resolve({ messages: [{ role: "user", text: "old", timestamp: 1 } as never], schedules: [] });
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);

  const thirdLoad = harness.controller.retryHistory();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 3);
  const fourthLoad = harness.controller.retryHistory();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 4);
  assert.equal(harness.historySignals[2].aborted, true);
  fourth.resolve({ messages: [{ role: "user", text: "new", timestamp: 2 } as never], schedules: [] });
  await fourthLoad;
  assert.equal(harness.historyPayloads.length, 2);
  // A late rejection from the superseded request has no state side effect.
  third.reject(new HarnessError("late network", { code: "network_error", network: true }));
  await thirdLoad;
  await flushMicrotasks();
  assert.equal(harness.lastHistoryState.error, null);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("switching generations during retry backoff cancels the timer and never sends the old attempt", async () => {
  const harness = createHarness({
    history: async (signal, call) => {
      if (call === 1) {
        throw new HarnessError("temporary", { status: 502, code: "bad_gateway" });
      }
      assert.equal(signal?.aborted, false);
      return EMPTY_HISTORY;
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  assert.ok(harness.timers.pending > 0);

  harness.setGeneration(2);
  const nextApps = deferred<AppListPayload>();
  harness.setAppsHandler(() => nextApps.promise);
  harness.controller.start(2);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.historyPayloads.length, 1);
  const callsBeforeAdvance = harness.historyCalls;
  await harness.timers.advance(5000);
  assert.equal(harness.historyCalls, callsBeforeAdvance);
  assert.equal(harness.lastHistoryState.error, null);
  harness.controller.stop();
  nextApps.resolve(EMPTY_APPS);
  await flushMicrotasks();
});

test("a delayed subscription from a stopped generation is released and duplicate mount cleanup is silent", async () => {
  const gen1Sub = deferred<() => void>();
  const gen2Sub = deferred<() => void>();
  let gen1Unsub = 0;
  let gen2Unsub = 0;
  let gen3Unsub = 0;
  let subscribeCall = 0;
  const harness = createHarness({
    subscribe: () => {
      subscribeCall += 1;
      if (subscribeCall === 1) return gen1Sub.promise;
      if (subscribeCall === 2) return gen2Sub.promise;
      return Promise.resolve(() => {
        gen3Unsub += 1;
      });
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(subscribeCall, 1);

  // Remount / generation switch before the old transport returns its unsub.
  harness.setGeneration(2);
  harness.controller.start(2);
  await flushMicrotasks();
  assert.equal(subscribeCall, 2);
  const payloadCount = harness.historyPayloads.length;
  gen1Sub.resolve(() => {
    gen1Unsub += 1;
  });
  await flushMicrotasks();
  assert.equal(gen1Unsub, 1);
  assert.equal(gen2Unsub, 0);

  gen2Sub.resolve(() => {
    gen2Unsub += 1;
  });
  await flushMicrotasks();
  assert.equal(gen1Unsub, 1);

  // A duplicate start releases the previous live subscription first.
  harness.setGeneration(3);
  harness.controller.start(3);
  await flushMicrotasks();
  assert.equal(gen2Unsub, 1);
  const statesBeforeStop = harness.historyStates.length;
  harness.controller.stop();
  await flushMicrotasks();
  assert.equal(gen3Unsub, 1);
  assert.equal(harness.historyStates.length, statesBeforeStop);
  assert.ok(harness.historyPayloads.length >= payloadCount);
  assert.equal(harness.historyFailures.length, 0);
});

test("same-generation refresh failure keeps loaded state and existing data", async () => {
  const harness = createHarness();
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.appsPayloads.length, 1);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.lastAppsState.loaded, true);

  harness.setHistoryHandler(async () => {
    throw new HarnessError("temporary history outage", {
      status: 502,
      code: "bad_gateway",
    });
  });
  harness.setAppsHandler(async () => {
    throw new HarnessError("temporary apps outage", {
      status: 503,
      code: "unavailable",
    });
  });
  const historyRefresh = harness.controller.retryHistory();
  const appsRefresh = harness.controller.reloadApps();
  await flushMicrotasks();
  assert.equal(harness.lastHistoryState.loading, true);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.lastHistoryState.error, null);
  assert.equal(harness.lastAppsState.loading, true);
  assert.equal(harness.lastAppsState.loaded, true);
  await harness.timers.advance(500);
  await harness.timers.advance(1500);
  await Promise.all([historyRefresh, appsRefresh]);
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.appsPayloads.length, 1);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: "temporary history outage",
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: "temporary apps outage",
  });
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("terminal auth, protocol and malformed responses are not retried", async () => {
  for (const failure of [
    new HarnessError("unauthorized", { status: 401, code: "unauthorized" }),
    new HarnessError("forbidden", { status: 403, code: "forbidden" }),
    new HarnessError("bad shape", { status: 200, code: "invalid_response" }),
    new HarnessError("tls cert", { code: "tls_certificate" }),
    new HarnessError("protocol", { code: "protocol_mismatch" }),
  ]) {
    assert.equal(isRetryableLoadError(failure), false);
    const harness = createHarness({
      history: async () => {
        throw failure;
      },
    });
    harness.controller.start(1);
    await flushMicrotasks();
    await harness.timers.advance(5000);
    assert.equal(harness.historyCalls, 1);
    assert.equal(harness.lastHistoryState.loaded, false);
    assert.equal(harness.lastHistoryState.loading, false);
    assert.ok(harness.lastHistoryState.error);
    assert.equal(harness.subscribeCalls, 0);
    assert.equal(harness.historyFailures.length, 1);
    harness.controller.stop();
  }
  assert.equal(
    isRetryableLoadError(new HarnessError("timeout", { code: "timeout", network: true })),
    true,
  );
  assert.equal(
    isRetryableLoadError(new HarnessError("gateway", { status: 504, code: "http_504" })),
    true,
  );
  assert.equal(
    isRetryableLoadError(new HarnessError("cancelled", { code: "aborted", aborted: true })),
    false,
  );
});

test("reconnect refresh cannot overwrite transcript mutations received after it started", async () => {
  const refreshHistory = deferred<HistoryPayload>();
  let subscribeOptions: {
    reconnectRefreshTimeoutMs?: number;
    onReconnected?: (signal?: AbortSignal) => void | Promise<void>;
  } | null = null;
  let onEvent: ((event: ChatEvent) => void) | null = null;
  let unsubCalls = 0;
  const harness = createHarness({
    history: (_signal, call) => {
      if (call === 1) return Promise.resolve(EMPTY_HISTORY);
      return refreshHistory.promise;
    },
    subscribe: (eventHandler, _onStatus, options) => {
      onEvent = eventHandler;
      subscribeOptions = options ?? null;
      return Promise.resolve(() => {
        unsubCalls += 1;
      });
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  assert.ok(subscribeOptions?.onReconnected);

  const reconnect = subscribeOptions!.onReconnected!();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  // A live event arrives after the reconnect snapshot began.
  onEvent!({ type: "text-delta", delta: "new-message" } as ChatEvent);
  harness.controller.noteTranscriptMutation();
  assert.equal(harness.events.length, 1);
  refreshHistory.resolve({
    messages: [{ role: "user", text: "stale history", timestamp: 1 } as never],
    schedules: [],
  });
  await reconnect;
  await flushMicrotasks();
  // The stale snapshot was not applied, and no duplicate subscription opened.
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(unsubCalls, 0);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.lastHistoryState.error, null);
  harness.controller.stop();
  assert.equal(unsubCalls, 1);
});

test("manual cancellation and timeout stay distinct in the retry runner", async () => {
  let calls = 0;
  const abort = new AbortController();
  const pending = runWithRetry(
    async () => {
      calls += 1;
      return new Promise<string>(() => {});
    },
    { policy: { maxAttempts: 3, delaysMs: [500, 1500], timeoutMs: 100 }, signal: abort.signal },
  );
  await flushMicrotasks();
  assert.equal(calls, 1);
  abort.abort();
  await assert.rejects(
    () => pending,
    (error: unknown) =>
      error instanceof HarnessError && error.aborted && error.code === "aborted",
  );

  const timers = new FakeTimers();
  let timeoutAttempts = 0;
  let timeoutOperationCalls = 0;
  const timeoutRun = runWithRetry(
    async (_signal) => {
      timeoutOperationCalls += 1;
      return new Promise<string>(() => {});
    },
    {
      policy: { maxAttempts: 2, delaysMs: [500, 1500], timeoutMs: 100 },
      timers,
      onAttempt: (attempt) => {
        timeoutAttempts = attempt;
      },
    } satisfies RunWithRetryOptions,
  );
  const timeoutRejection = assert.rejects(
    () => timeoutRun,
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "timeout" &&
      !error.aborted,
  );
  await flushMicrotasks();
  await timers.advance(100);
  await timers.advance(500);
  await timers.advance(100);
  await timeoutRejection;
  assert.equal(timeoutOperationCalls, 2);
  assert.equal(timeoutAttempts, 2);
});

test("empty history and apps lists are success, not missing-data errors", async () => {
  const harness = createHarness({
    history: async () => ({ messages: [], schedules: [] }),
    apps: async () => ({ apps: [], diagnostics: [] }),
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.deepEqual(harness.historyPayloads[0], EMPTY_HISTORY);
  assert.deepEqual(harness.appsPayloads[0], EMPTY_APPS);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("Failed to fetch network errors retry; a late result after logout is dropped", async () => {
  const harness = createHarness({
    history: async (_signal, call) => {
      if (call === 1) {
        throw new HarnessError("无法连接到节点：Failed to fetch", {
          code: "network_error",
          network: true,
        });
      }
      return {
        messages: [{ role: "user", text: "after-logout", timestamp: 1 } as never],
        schedules: [],
      };
    },
  });
  assert.equal(
    isRetryableLoadError(
      new HarnessError("无法连接到节点：Failed to fetch", {
        code: "network_error",
        network: true,
      }),
    ),
    true,
  );
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  harness.controller.stop();
  await harness.timers.advance(500);
  assert.equal(harness.historyCalls, 1);
  assert.equal(harness.historyPayloads.length, 0);

  harness.setGeneration(2);
  harness.controller.start(2);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  assert.equal(
    harness.subscriptions[0]?.options?.reconnectRefreshTimeoutMs,
    5000,
  );
  harness.controller.stop();
});

test("malformed history/apps/meta payloads are terminal and recover on manual retry", async () => {
  const harness = createHarness({
    history: async () => ({}) as HistoryPayload,
    apps: async () => ({}) as AppListPayload,
    meta: async () => ({}) as Meta,
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  assert.equal(harness.appsCalls, 1);
  assert.equal(harness.metaCalls, 1);
  assert.equal(harness.historyPayloads.length, 0);
  assert.equal(harness.appsPayloads.length, 0);
  assert.equal(harness.metaPayloads.length, 0);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: false,
    error: "对话历史响应缺少 messages 列表",
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: false,
    error: "应用列表响应缺少 apps 列表",
  });
  assert.equal(harness.subscribeCalls, 0);
  assert.equal(harness.timers.pending, 0);
  assert.equal(harness.historyFailures.length, 1);
  assert.equal(harness.appsFailures.length, 1);

  await assert.rejects(
    () => harness.controller.requestMeta(),
    (error: unknown) =>
      error instanceof HarnessError &&
      error.code === "invalid_response" &&
      error.status === 200,
  );
  assert.equal(harness.metaCalls, 2);

  harness.setHistoryHandler(async () => EMPTY_HISTORY);
  harness.setAppsHandler(async () => EMPTY_APPS);
  await harness.controller.retryHistory();
  await harness.controller.reloadApps();
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.appsCalls, 2);
  assert.deepEqual(harness.historyPayloads[0], EMPTY_HISTORY);
  assert.deepEqual(harness.appsPayloads[0], EMPTY_APPS);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("structural refresh failures keep existing history and apps data", async () => {
  const harness = createHarness();
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.appsPayloads.length, 1);
  assert.equal(harness.lastHistoryState.loaded, true);
  assert.equal(harness.lastAppsState.loaded, true);

  harness.setHistoryHandler(async () => ({ messages: null }) as unknown as HistoryPayload);
  harness.setAppsHandler(async () => ({ apps: "nope" }) as unknown as AppListPayload);
  const historyRefresh = harness.controller.retryHistory();
  const appsRefresh = harness.controller.reloadApps();
  await Promise.all([historyRefresh, appsRefresh]);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.appsCalls, 2);
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.appsPayloads.length, 1);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: "对话历史响应缺少 messages 列表",
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: "应用列表响应缺少 apps 列表",
  });
  await harness.timers.advance(5000);
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.appsCalls, 2);

  harness.setHistoryHandler(async () => EMPTY_HISTORY);
  harness.setAppsHandler(async () => EMPTY_APPS);
  await harness.controller.retryHistory();
  await harness.controller.reloadApps();
  await flushMicrotasks();
  assert.equal(harness.historyPayloads.length, 2);
  assert.equal(harness.appsPayloads.length, 2);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});

test("malformed response classifications are not retried while read failures are", async () => {
  for (const failure of [
    new HarnessError("empty", { status: 200, code: "empty_response" }),
    new HarnessError("syntax", { status: 200, code: "invalid_json" }),
    new HarnessError("shape", { status: 200, code: "invalid_meta" }),
    new HarnessError("history shape", { status: 200, code: "invalid_response" }),
  ]) {
    assert.equal(isRetryableLoadError(failure), false, failure.code);
  }
  const readFailure = new HarnessError("read interrupted", {
    status: 200,
    code: "response_read_failed",
    network: true,
  });
  assert.equal(isRetryableLoadError(readFailure), true);
  assert.equal(
    isRetryableLoadError(
      new HarnessError("invalid meta syntax", { status: 200, code: "invalid_json" }),
    ),
    false,
  );
});

test("superseded cancelled history/apps loads do not report errors", async () => {
  const harness = createHarness({
    history: (signal, call) => {
      if (call === 1) {
        return new Promise<HistoryPayload>((_resolve, reject) => {
          signal?.addEventListener("abort", () => {
            reject(new DOMException("aborted", "AbortError"));
          });
        });
      }
      return Promise.resolve(EMPTY_HISTORY);
    },
    apps: (signal, call) => {
      if (call === 1) {
        return new Promise<AppListPayload>((_resolve, reject) => {
          signal?.addEventListener("abort", () => {
            reject(new HarnessError("请求已取消", { code: "aborted", aborted: true }));
          });
        });
      }
      return Promise.resolve(EMPTY_APPS);
    },
  });
  harness.controller.start(1);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 1);
  assert.equal(harness.appsCalls, 1);
  const historyRetry = harness.controller.retryHistory();
  const appsRetry = harness.controller.reloadApps();
  await Promise.all([historyRetry, appsRetry]);
  await flushMicrotasks();
  assert.equal(harness.historyCalls, 2);
  assert.equal(harness.appsCalls, 2);
  assert.equal(harness.historyFailures.length, 0);
  assert.equal(harness.appsFailures.length, 0);
  assert.deepEqual(harness.lastHistoryState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.deepEqual(harness.lastAppsState, {
    loading: false,
    loaded: true,
    error: null,
  });
  assert.equal(harness.historyPayloads.length, 1);
  assert.equal(harness.appsPayloads.length, 1);
  assert.equal(harness.subscribeCalls, 1);
  harness.controller.stop();
});
