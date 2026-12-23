/**
 * Page-level loading coordinator for chat history, apps and auxiliary meta.
 *
 * Keeps each resource independently sequenced/cancellable within a connection
 * generation, adds bounded retries only for explicit transient failures, and
 * owns the one event subscription created after the initial history succeeds.
 */
import type {
  AppListPayload,
  ChatEvent,
  HistoryPayload,
  Meta,
} from "./types";
import {
  HarnessError,
  validateAppListPayload,
  validateChatMetaPayload,
  validateHistoryPayload,
  type SseStatus,
} from "./harnessClient.ts";

export interface LoadRetryPolicy {
  maxAttempts: number;
  delaysMs: readonly number[];
  timeoutMs: number;
}

export const DEFAULT_LOAD_RETRY_POLICY: LoadRetryPolicy = {
  maxAttempts: 3,
  delaysMs: [500, 1500],
  timeoutMs: 15_000,
};

export interface LoadTimerApi {
  setTimeout(handler: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
}

const defaultTimers: LoadTimerApi = {
  setTimeout(handler, ms) {
    const handle = setTimeout(handler, ms);
    (handle as unknown as { unref?: () => void }).unref?.();
    return handle;
  },
  clearTimeout(handle) {
    clearTimeout(handle as ReturnType<typeof setTimeout>);
  },
};

export interface RunWithRetryOptions {
  policy?: Partial<LoadRetryPolicy>;
  signal?: AbortSignal;
  timers?: LoadTimerApi;
  onAttempt?: (attempt: number) => void;
}

export interface PageResourceState {
  loading: boolean;
  loaded: boolean;
  error: string | null;
}

export const EMPTY_RESOURCE_LOAD_STATE: PageResourceState = {
  loading: false,
  loaded: false,
  error: null,
};

export type PageSseStatus = SseStatus | "idle";

export interface PageLoadTransport {
  getConnectionGeneration(): number;
  meta(options?: { signal?: AbortSignal }): Promise<Meta>;
  history(options?: { signal?: AbortSignal }): Promise<HistoryPayload>;
  appsList(options?: { signal?: AbortSignal }): Promise<AppListPayload>;
  subscribe(
    onEvent: (event: ChatEvent) => void,
    onStatus?: (status: SseStatus) => void,
    options?: {
      reconnectRefreshTimeoutMs?: number;
      onReconnected?: (signal?: AbortSignal) => void | Promise<void>;
    },
  ): Promise<() => void>;
}

export interface PageLoadCallbacks {
  onHistory(payload: HistoryPayload): void;
  onApps(payload: AppListPayload): void;
  onMeta?(meta: Meta): void;
  onHistoryState(state: PageResourceState): void;
  onAppsState(state: PageResourceState): void;
  onSseStatus(status: PageSseStatus): void;
  onSubscriptionError(error: string | null): void;
  onHistoryFailure?(failure: unknown): void;
  onAppsFailure?(failure: unknown): void;
  onEvent(event: ChatEvent): void;
}

export interface PageLoadControllerOptions {
  transport: PageLoadTransport;
  callbacks: PageLoadCallbacks;
  policy?: Partial<LoadRetryPolicy>;
  timers?: LoadTimerApi;
  reconnectRefreshTimeoutMs?: number;
}

function cancelledError(): HarnessError {
  return new HarnessError("请求已取消", {
    code: "aborted",
    aborted: true,
  });
}

function timeoutError(): HarnessError {
  return new HarnessError("请求超时", {
    code: "timeout",
    network: true,
  });
}

function resolvePolicy(policy?: Partial<LoadRetryPolicy>): LoadRetryPolicy {
  const maxAttempts = Math.max(
    1,
    Math.floor(policy?.maxAttempts ?? DEFAULT_LOAD_RETRY_POLICY.maxAttempts),
  );
  const rawDelays = policy?.delaysMs ?? DEFAULT_LOAD_RETRY_POLICY.delaysMs;
  const delaysMs = Array.from(rawDelays, (delay) =>
    Number.isFinite(delay) && delay > 0 ? delay : 0,
  );
  const rawTimeout = policy?.timeoutMs ?? DEFAULT_LOAD_RETRY_POLICY.timeoutMs;
  const timeoutMs =
    Number.isFinite(rawTimeout) && rawTimeout > 0 ? rawTimeout : 0;
  return { maxAttempts, delaysMs, timeoutMs };
}

/**
 * Only transient transport failures are safe to repeat. TLS/auth/protocol,
 * malformed response, cancellation and stale-generation errors are terminal.
 */
export function isRetryableLoadError(error: unknown): boolean {
  if (!(error instanceof HarnessError)) return false;
  if (error.aborted || error.stale) return false;
  if (error.status === 401 || error.status === 403) return false;
  if (error.status === 502 || error.status === 503 || error.status === 504) {
    return true;
  }
  switch (error.code) {
    case "aborted":
    case "stale_connection":
    case "tls_certificate":
    case "invalid_response":
    case "invalid_meta":
    case "invalid_json":
    case "empty_response":
    case "invalid_node_url":
    case "untrusted_origin":
    case "identity_mismatch":
    case "protocol_mismatch":
    case "relay_binding_required":
    case "unauthorized":
    case "forbidden":
      return false;
    case "timeout":
      return true;
    default:
      return Boolean(error.network);
  }
}

function isCancelledFailure(error: unknown): boolean {
  return (
    (error instanceof HarnessError && (error.aborted || error.code === "aborted")) ||
    (error instanceof DOMException && error.name === "AbortError")
  );
}

function errorText(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error ?? "");
}

function runAttempt<T>(
  operation: (signal: AbortSignal) => Promise<T>,
  timeoutMs: number,
  signal: AbortSignal | undefined,
  timers: LoadTimerApi,
): Promise<T> {
  if (signal?.aborted) return Promise.reject(cancelledError());
  const controller = new AbortController();
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    let timeoutHandle: unknown = null;
    const onAbort = () => {
      controller.abort();
      finishReject(cancelledError());
    };
    const cleanup = () => {
      if (timeoutHandle !== null) {
        timers.clearTimeout(timeoutHandle);
        timeoutHandle = null;
      }
      signal?.removeEventListener("abort", onAbort);
    };
    const finishResolve = (value: T) => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(value);
    };
    const finishReject = (failure: unknown) => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(failure);
    };
    signal?.addEventListener("abort", onAbort, { once: true });
    if (timeoutMs > 0) {
      timeoutHandle = timers.setTimeout(() => {
        controller.abort();
        finishReject(timeoutError());
      }, timeoutMs);
    }
    let pending: Promise<T>;
    try {
      pending = Promise.resolve(operation(controller.signal));
    } catch (failure) {
      finishReject(failure);
      return;
    }
    pending.then(finishResolve, finishReject);
  });
}

function waitDelay(
  ms: number,
  signal: AbortSignal | undefined,
  timers: LoadTimerApi,
): Promise<void> {
  if (signal?.aborted) return Promise.reject(cancelledError());
  if (ms <= 0) return Promise.resolve();
  return new Promise<void>((resolve, reject) => {
    let settled = false;
    let handle: unknown = null;
    const onAbort = () => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(cancelledError());
    };
    const cleanup = () => {
      if (handle !== null) {
        timers.clearTimeout(handle);
        handle = null;
      }
      signal?.removeEventListener("abort", onAbort);
    };
    handle = timers.setTimeout(() => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve();
    }, ms);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

/**
 * Run one page read with per-attempt timeout and bounded retries. The caller
 * owns `signal` cancellation; a timeout is a separate retryable failure.
 */
export async function runWithRetry<T>(
  operation: (signal: AbortSignal) => Promise<T>,
  options: RunWithRetryOptions = {},
): Promise<T> {
  const timers = options.timers ?? defaultTimers;
  const policy = resolvePolicy(options.policy);
  const signal = options.signal;
  let attempt = 0;
  while (true) {
    if (signal?.aborted) throw cancelledError();
    attempt += 1;
    options.onAttempt?.(attempt);
    try {
      return await runAttempt(operation, policy.timeoutMs, signal, timers);
    } catch (failure) {
      if (signal?.aborted) throw cancelledError();
      if (
        !isRetryableLoadError(failure) ||
        attempt >= policy.maxAttempts
      ) {
        throw failure;
      }
      const delay =
        policy.delaysMs[
          Math.min(attempt - 1, Math.max(0, policy.delaysMs.length - 1))
        ] ?? 0;
      await waitDelay(delay, signal, timers);
    }
  }
}

interface HistoryLoadOptions {
  retry: boolean;
  background?: boolean;
  externalSignal?: AbortSignal;
}

export class PageLoadController {
  private readonly transport: PageLoadTransport;
  private readonly callbacks: PageLoadCallbacks;
  private readonly policy: LoadRetryPolicy;
  private readonly timers: LoadTimerApi;
  private readonly reconnectRefreshTimeoutMs: number;
  private active = false;
  private generation: number | null = null;
  private historySeq = 0;
  private appsSeq = 0;
  private subscriptionAttempt = 0;
  private historyAbort: AbortController | null = null;
  private appsAbort: AbortController | null = null;
  private metaAbort: AbortController | null = null;
  private metaPromise: Promise<Meta> | null = null;
  private metaGeneration: number | null = null;
  private subscription: (() => void) | null = null;
  private subscribing = false;
  private transcriptRevision = 0;
  private historyState: PageResourceState = { ...EMPTY_RESOURCE_LOAD_STATE };
  private appsState: PageResourceState = { ...EMPTY_RESOURCE_LOAD_STATE };

  constructor(options: PageLoadControllerOptions) {
    this.transport = options.transport;
    this.callbacks = options.callbacks;
    this.policy = resolvePolicy(options.policy);
    this.timers = options.timers ?? defaultTimers;
    this.reconnectRefreshTimeoutMs = options.reconnectRefreshTimeoutMs ?? 5000;
  }

  /** Start one connection generation; always releases older work first. */
  start(generation = this.transport.getConnectionGeneration()): void {
    this.stop();
    this.active = true;
    this.generation = generation;
    this.transcriptRevision = 0;
    this.historyState = { loading: true, loaded: false, error: null };
    this.appsState = { loading: true, loaded: false, error: null };
    this.callbacks.onHistoryState({ ...this.historyState });
    this.callbacks.onAppsState({ ...this.appsState });
    this.callbacks.onSubscriptionError(null);
    this.callbacks.onSseStatus("idle");
    void this.loadHistory({ retry: true });
    void this.loadApps({ retry: true });
    void this.requestMeta().catch(() => {
      // Auxiliary metadata never blocks chat or app loading.
    });
  }

  /** Cancel every request/timer and release the active subscription. */
  stop(): void {
    this.active = false;
    this.generation = null;
    this.historySeq += 1;
    this.appsSeq += 1;
    this.subscriptionAttempt += 1;
    this.subscribing = false;
    this.historyAbort?.abort();
    this.historyAbort = null;
    this.appsAbort?.abort();
    this.appsAbort = null;
    this.metaAbort?.abort();
    this.metaAbort = null;
    this.metaPromise = null;
    this.metaGeneration = null;
    const unsubscribe = this.subscription;
    this.subscription = null;
    if (unsubscribe) {
      try {
        unsubscribe();
      } catch {
        // Cleanup is best-effort.
      }
    }
  }

  /** Record transcript changes outside history loads (events, sends, edits). */
  noteTranscriptMutation(): void {
    this.transcriptRevision += 1;
  }

  retryHistory(): Promise<void> {
    return this.loadHistory({ retry: true });
  }

  reloadApps(): Promise<void> {
    return this.loadApps({ retry: true });
  }

  /**
   * Shared in-flight meta read for the current generation (initial boot and
   * composer settings use one request). Never cached across generations.
   */
  requestMeta(): Promise<Meta> {
    const generation = this.generation;
    if (
      generation !== null &&
      this.metaPromise &&
      this.metaGeneration === generation
    ) {
      return this.metaPromise;
    }
    this.metaAbort?.abort();
    const controller = new AbortController();
    this.metaAbort = controller;
    const targetGeneration =
      generation ?? this.transport.getConnectionGeneration();
    this.metaGeneration = targetGeneration;
    let metaRequest: Promise<Meta>;
    try {
      metaRequest = Promise.resolve(
        this.transport.meta({ signal: controller.signal }),
      ).then((payload) => validateChatMetaPayload(payload));
    } catch (failure) {
      metaRequest = Promise.reject(failure);
    }
    const promise = metaRequest
      .then((meta) => {
        if (
          this.active &&
          this.generation === targetGeneration &&
          this.transport.getConnectionGeneration() === targetGeneration &&
          !controller.signal.aborted
        ) {
          this.callbacks.onMeta?.(meta);
        }
        return meta;
      })
      .finally(() => {
        if (this.metaPromise === promise) {
          this.metaPromise = null;
          this.metaGeneration = null;
          if (this.metaAbort === controller) this.metaAbort = null;
        }
      });
    this.metaPromise = promise;
    return promise;
  }

  private isAlive(generation: number): boolean {
    return (
      this.active &&
      this.generation === generation &&
      this.transport.getConnectionGeneration() === generation
    );
  }

  private loadHistory(options: HistoryLoadOptions): Promise<void> {
    const generation = this.generation;
    if (
      generation === null ||
      !this.active ||
      options.externalSignal?.aborted
    ) {
      return Promise.resolve();
    }
    const seq = ++this.historySeq;
    this.historyAbort?.abort();
    const controller = new AbortController();
    this.historyAbort = controller;
    const externalSignal = options.externalSignal;
    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener("abort", onExternalAbort, { once: true });
    const alive = () =>
      this.isAlive(generation) &&
      this.historySeq === seq &&
      !controller.signal.aborted;
    const revision = this.transcriptRevision;
    if (!options.background) {
      this.historyState = {
        ...this.historyState,
        loading: true,
        error: null,
      };
      this.callbacks.onHistoryState({ ...this.historyState });
    }
    return (async () => {
      try {
        const payload = validateHistoryPayload(
          await runWithRetry(
            (signal) => this.transport.history({ signal }),
            {
              policy: options.retry
                ? this.policy
                : { ...this.policy, maxAttempts: 1 },
              signal: controller.signal,
              timers: this.timers,
            },
          ),
          { requireSchedules: true },
        );
        if (!alive()) return;
        if (externalSignal?.aborted) return;
        if (this.transcriptRevision === revision) {
          this.callbacks.onHistory(payload);
        }
        this.historyState = { loading: false, loaded: true, error: null };
        this.callbacks.onHistoryState({ ...this.historyState });
        this.ensureSubscribed();
      } catch (failure) {
        if (!alive()) return;
        if (externalSignal?.aborted || isCancelledFailure(failure)) {
          if (!options.background) {
            this.historyState = { ...this.historyState, loading: false };
            this.callbacks.onHistoryState({ ...this.historyState });
          }
          return;
        }
        this.callbacks.onHistoryFailure?.(failure);
        if (!alive()) return;
        this.historyState = {
          loading: false,
          loaded: this.historyState.loaded,
          error: errorText(failure),
        };
        this.callbacks.onHistoryState({ ...this.historyState });
      } finally {
        externalSignal?.removeEventListener("abort", onExternalAbort);
        if (this.historyAbort === controller) this.historyAbort = null;
      }
    })();
  }

  private loadApps(options: { retry: boolean }): Promise<void> {
    const generation = this.generation;
    if (generation === null || !this.active) return Promise.resolve();
    const seq = ++this.appsSeq;
    this.appsAbort?.abort();
    const controller = new AbortController();
    this.appsAbort = controller;
    const alive = () =>
      this.isAlive(generation) &&
      this.appsSeq === seq &&
      !controller.signal.aborted;
    this.appsState = { ...this.appsState, loading: true, error: null };
    this.callbacks.onAppsState({ ...this.appsState });
    return (async () => {
      try {
        const payload = validateAppListPayload(
          await runWithRetry(
            (signal) => this.transport.appsList({ signal }),
            {
              policy: options.retry
                ? this.policy
                : { ...this.policy, maxAttempts: 1 },
              signal: controller.signal,
              timers: this.timers,
            },
          ),
        );
        if (!alive()) return;
        this.callbacks.onApps(payload);
        this.appsState = { loading: false, loaded: true, error: null };
        this.callbacks.onAppsState({ ...this.appsState });
      } catch (failure) {
        if (!alive()) return;
        if (isCancelledFailure(failure)) {
          this.appsState = { ...this.appsState, loading: false };
          this.callbacks.onAppsState({ ...this.appsState });
          return;
        }
        this.callbacks.onAppsFailure?.(failure);
        if (!alive()) return;
        this.appsState = {
          loading: false,
          loaded: this.appsState.loaded,
          error: errorText(failure),
        };
        this.callbacks.onAppsState({ ...this.appsState });
      } finally {
        if (this.appsAbort === controller) this.appsAbort = null;
      }
    })();
  }

  private ensureSubscribed(): void {
    const generation = this.generation;
    if (
      generation === null ||
      !this.active ||
      !this.isAlive(generation) ||
      this.subscription ||
      this.subscribing
    ) {
      return;
    }
    const attempt = ++this.subscriptionAttempt;
    this.subscribing = true;
    this.callbacks.onSubscriptionError(null);
    const accept = () =>
      this.subscriptionAttempt === attempt &&
      this.isAlive(generation) &&
      this.active;
    let pending: Promise<() => void>;
    try {
      pending = Promise.resolve(
        this.transport.subscribe(
          (event) => {
            if (!accept()) return;
            this.callbacks.onEvent(event);
          },
          (status) => {
            if (!accept()) return;
            this.callbacks.onSseStatus(status);
          },
          {
            reconnectRefreshTimeoutMs: this.reconnectRefreshTimeoutMs,
            onReconnected: (signal) => this.refreshOnReconnect(signal),
          },
        ),
      );
    } catch (failure) {
      pending = Promise.reject(failure);
    }
    pending.then(
      (unsubscribe) => {
        if (!accept()) {
          try {
            unsubscribe();
          } catch {
            // Delayed stale subscription is released immediately.
          }
          return;
        }
        this.subscribing = false;
        this.subscription = unsubscribe;
      },
      (failure) => {
        if (!accept()) return;
        this.subscribing = false;
        this.callbacks.onSubscriptionError(errorText(failure));
      },
    );
  }

  private async refreshOnReconnect(signal?: AbortSignal): Promise<void> {
    const generation = this.generation;
    if (generation === null || !this.active || !this.isAlive(generation)) {
      return;
    }
    const metaRefresh = Promise.resolve()
      .then(() => this.transport.meta({ signal }))
      .then((payload) => validateChatMetaPayload(payload))
      .then((meta) => {
        if (signal?.aborted || !this.isAlive(generation)) return;
        this.callbacks.onMeta?.(meta);
      })
      .catch(() => {
        // Mode refresh is best-effort; history still refreshes.
      });
    await Promise.allSettled([
      metaRefresh,
      this.loadHistory({
        retry: false,
        background: true,
        externalSignal: signal,
      }),
    ]);
  }
}
