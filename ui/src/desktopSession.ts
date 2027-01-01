/**
 * Desktop/Web Server account session, startup restore and device selection.
 *
 * Lives above the blocking login page and the chat page so panel remounts
 * cannot lose account state or trigger duplicate `me()`/auto-connect calls.
 */
import * as desktop from "./desktopBridge.ts";
import type { ServerUrlPrefRead, SidecarInfo } from "./desktopBridge.ts";
import {
  DEV_DEFAULT_SERVER_URL,
  ServerClient,
  ServerClientError,
  classifyServerFailure,
  normalizeServerUrl,
  type ClaimedKey,
  type ServerUser,
} from "./serverClient.ts";
import {
  SERVER_URL_PREF_KEY,
  clearBoundServerSession,
  clearClientInstall,
  loadBoundServerSession,
  loadClientInstall,
  loadLastDevice,
  noteSessionReadRetry,
  rememberLastDevice,
  resolveDesktopServerUrl,
  saveBoundServerSession,
  saveClientInstall,
  type BoundSessionLoadResult,
  type StoreErrorKind,
} from "./serverSession.ts";
import { connectAccountDevice } from "./accountConnection.ts";
import {
  describeConnectError,
  describeForbiddenError,
  describeServerError,
  errText,
  sidetrackError,
} from "./connectionErrors.ts";
import { diagEvent, startRestoreOperation } from "./sessionDiagnostics.ts";
import { invalidateConnectionAttempts, transport } from "./transport.ts";
import { HarnessError } from "./harnessClient.ts";
import {
  getSidecarConnectionState,
  localManagementContext,
  refreshSidecarConnection,
  subscribeSidecarConnectionState,
  waitForSidecar,
  type SidecarConnectionState,
} from "./sidecarConnection.ts";
import {
  claimedKeyIsRelayReady,
  connectionAllowsChat,
  deviceDisplayName,
  getConnection,
  planAccountDeviceSelection,
} from "./connection.ts";

export type SessionErrorKind =
  | "network"
  | "server"
  | "keys"
  | "target"
  | "identity"
  | "protocol"
  | "cert"
  | "no-device"
  | "choose"
  | "interrupted"
  | "unauthorized"
  | "storage"
  | "mismatch"
  | "pref";

export type SessionStatus = "checking" | "login" | "error" | "ready";

export interface SessionTarget {
  harnessId: string;
  label: string;
}

export interface DesktopSessionState {
  initialized: boolean;
  isDesktop: boolean;
  isRelease: boolean;
  devEditable: boolean;
  serverUrl: string;
  status: SessionStatus;
  user: ServerUser | null;
  hasSession: boolean;
  keys: ClaimedKey[];
  keysLoading: boolean;
  keysError: string | null;
  serverReachable: boolean | null;
  serverHealthAt: number | null;
  serverHealthError: string | null;
  lastDeviceId: string | null;
  target: SessionTarget | null;
  error: string | null;
  errorKind: SessionErrorKind | null;
  errorCode: string | null;
  notice: string | null;
  connectingHarnessId: string | null;
  busy: boolean;
  showOther: boolean;
}

function initialState(): DesktopSessionState {
  return {
    initialized: false,
    isDesktop: desktop.isTauri,
    isRelease: false,
    devEditable: false,
    serverUrl: desktop.isTauri ? DEV_DEFAULT_SERVER_URL : "",
    status: "checking",
    user: null,
    hasSession: false,
    keys: [],
    keysLoading: false,
    keysError: null,
    serverReachable: null,
    serverHealthAt: null,
    serverHealthError: null,
    lastDeviceId: null,
    target: null,
    error: null,
    errorKind: null,
    errorCode: null,
    notice: null,
    connectingHarnessId: null,
    busy: false,
    showOther: false,
  };
}

let releaseBuildOverride: boolean | null = null;

/** Test-only seam for exercising the packaged release branch under Node. */
export function setReleaseBuildForTests(value: boolean | null): void {
  releaseBuildOverride = value;
}

function releaseFlag(): boolean {
  if (releaseBuildOverride !== null) return releaseBuildOverride;
  const env = (import.meta as unknown as { env?: { PROD?: boolean } }).env;
  return Boolean(env?.PROD);
}

/** Dev-only Server URL editing and login test button (desktop non-release). */
export function devEditableFor(isDesktop: boolean, isRelease: boolean): boolean {
  return isDesktop && !isRelease;
}

/** Login-page "Test connection" is shown only when Server URL is dev-editable. */
export function showLoginServerTest(
  state: Pick<DesktopSessionState, "devEditable">,
): boolean {
  return state.devEditable;
}

const POLL_INTERVAL_MS = 30_000;

function pollBackoffMs(attempt: number): number {
  return Math.min(POLL_INTERVAL_MS, 2_000 * 2 ** Math.max(0, Math.min(attempt - 1, 4)));
}

function documentHidden(): boolean {
  return typeof document !== "undefined" && Boolean(document.hidden);
}

function healthErrorText(error: unknown): string {
  if (error instanceof ServerClientError) return error.message;
  return describeServerError(error);
}

function diagFailure(error: unknown): {
  category: string;
  status: number | null;
} {
  if (error instanceof ServerClientError) {
    if (error.status !== null) {
      return { category: classifyServerFailure(error), status: error.status };
    }
    if (error.network) {
      return {
        category: error.code === "timeout" ? "timeout" : "network",
        status: null,
      };
    }
    return { category: "client_error", status: null };
  }
  return { category: "other", status: null };
}

function isNetworkCategory(category: string): boolean {
  return category === "network" || category === "timeout";
}

function storageCopy(kind: StoreErrorKind): { error: string; code: string } {
  switch (kind) {
    case "cancelled":
      return {
        code: "cancelled",
        error: "用户取消了钥匙串访问。请重试读取，并在系统对话框中允许。",
      };
    case "denied":
      return {
        code: "denied",
        error: "钥匙串访问被拒绝。请重试读取，并在系统对话框中选择始终允许。",
      };
    case "locked":
      return {
        code: "locked",
        error: "钥匙串已锁定。请解锁后重试读取。",
      };
    case "unavailable":
      return {
        code: "unavailable",
        error: "钥匙串不可用。请稍后重试读取。",
      };
    case "missing_entitlement":
      return {
        code: "missing_entitlement",
        error: "当前程序缺少钥匙串权限配置。请重试读取；若仍失败，请检查开发签名后重试。",
      };
    case "readback_mismatch":
      return {
        code: "readback_mismatch",
        error: "登录信息写入后校验失败，原记录已保留。请重试读取。",
      };
    default:
      return {
        code: "other",
        error: "无法读取钥匙串中的登录信息。请重试读取，或重新登录。",
      };
  }
}

function readFailurePatch(
  result: BoundSessionLoadResult,
): { kind: SessionErrorKind; error: string; code: string } | null {
  switch (result.status) {
    case "ok":
    case "absent":
      return null;
    case "mismatch":
      return result.reason === "invalid_pref"
        ? {
            kind: "mismatch",
            code: "invalid_pref",
            error: "保存的 Server 地址无效，未向 Server 发送登录信息。请在 Server 地址中修正后重试。",
          }
        : {
            kind: "mismatch",
            code: "origin_mismatch",
            error: "保存的登录信息属于其他 Server，未向当前地址发送。请检查 Server 地址或重新登录。",
          };
    case "pref_error":
      return result.reason === "corrupt"
        ? {
            kind: "pref",
            code: "corrupt",
            error: "Server 地址设置文件损坏，未自动使用默认地址。请检查 Server 地址。",
          }
        : {
            kind: "pref",
            code: "read_error",
            error: "无法读取 Server 地址设置，请检查 Server 地址后重试。",
          };
    case "invalid":
      return {
        kind: "storage",
        code: "invalid",
        error: "保存的登录信息无法解析，未向 Server 发送凭据。请重试读取或重新登录。",
      };
    case "error":
      if (result.stage === "resolve") {
        return {
          kind: "pref",
          code: "invalid_url",
          error: "Server 地址无效，未读取登录信息。请检查 Server 地址。",
        };
      }
      if (result.stage === "write_v2" || result.stage === "verify_v2") {
        return {
          kind: "storage",
          code: "migrate",
          error: "无法迁移旧登录信息，原记录已保留。请重试读取。",
        };
      }
      const copy = storageCopy(result.kind);
      return { kind: "storage", ...copy };
  }
}

function urlResolutionFailurePatch(reason: "read_error" | "corrupt" | "invalid"): {
  kind: SessionErrorKind;
  error: string;
  code: string;
} {
  if (reason === "corrupt") {
    return {
      kind: "pref",
      code: "corrupt",
      error: "Server 地址设置文件损坏，未自动使用默认地址。请检查 Server 地址。",
    };
  }
  if (reason === "invalid") {
    return {
      kind: "pref",
      code: "invalid",
      error: "保存的 Server 地址无效，请检查 Server 地址。",
    };
  }
  return {
    kind: "pref",
    code: "read_error",
    error: "无法读取 Server 地址设置，请检查 Server 地址后重试。",
  };
}

export class DesktopSessionController {
  private state: DesktopSessionState = initialState();
  private listeners = new Set<() => void>();
  private epoch = 0;
  private token: string | null = null;
  private csrf: string | null = null;
  private localEnrollment: Promise<void> | null = null;
  private initPromise: Promise<void> | null = null;
  private sidecarUnsubscribe: (() => void) | null = null;
  private localAutoAttempted = false;
  private disposed = false;
  private diagOp = "session";
  private pollersEpoch: number | null = null;
  private healthTimer: ReturnType<typeof setTimeout> | null = null;
  private keysTimer: ReturnType<typeof setTimeout> | null = null;
  private healthInFlight = false;
  private healthAttempt = 0;
  private keysAttempt = 0;
  private visibilityHandler: (() => void) | null = null;

  constructor() {
    if (desktop.isTauri) {
      this.sidecarUnsubscribe = subscribeSidecarConnectionState((state) => {
        this.maybeConnectLocalWhenSidecarReady(state);
      });
    }
    if (
      typeof document !== "undefined" &&
      typeof document.addEventListener === "function"
    ) {
      this.visibilityHandler = () => {
        if (this.disposed) return;
        if (documentHidden()) {
          this.clearPollTimers();
          return;
        }
        if (!this.state.hasSession) return;
        if (this.pollersEpoch !== this.epoch) {
          this.ensurePollers();
          return;
        }
        this.triggerImmediatePolls();
      };
      document.addEventListener("visibilitychange", this.visibilityHandler);
    }
  }

  private clearPollTimers(): void {
    if (this.healthTimer !== null) {
      clearTimeout(this.healthTimer);
      this.healthTimer = null;
    }
    if (this.keysTimer !== null) {
      clearTimeout(this.keysTimer);
      this.keysTimer = null;
    }
  }

  private stopPollers(): void {
    this.clearPollTimers();
    this.pollersEpoch = null;
    this.healthAttempt = 0;
    this.keysAttempt = 0;
  }

  private ensurePollers(): void {
    if (this.disposed || !this.state.hasSession || !this.state.user) {
      this.stopPollers();
      return;
    }
    if (
      this.pollersEpoch === this.epoch &&
      (this.healthTimer !== null || this.keysTimer !== null)
    ) {
      return;
    }
    if (this.pollersEpoch === this.epoch && documentHidden()) return;
    this.stopPollers();
    this.pollersEpoch = this.epoch;
    if (documentHidden()) return;
    void this.runHealthPoll();
    this.scheduleHealth(POLL_INTERVAL_MS);
    this.scheduleKeys(POLL_INTERVAL_MS);
  }

  private scheduleHealth(delayMs: number): void {
    if (this.healthTimer !== null) clearTimeout(this.healthTimer);
    this.healthTimer = setTimeout(() => {
      this.healthTimer = null;
      void this.runHealthPoll();
    }, delayMs);
    (this.healthTimer as unknown as { unref?: () => void }).unref?.();
  }

  private scheduleKeys(delayMs: number): void {
    if (this.keysTimer !== null) clearTimeout(this.keysTimer);
    this.keysTimer = setTimeout(() => {
      this.keysTimer = null;
      void this.runKeysPoll();
    }, delayMs);
    (this.keysTimer as unknown as { unref?: () => void }).unref?.();
  }

  private triggerImmediatePolls(): void {
    if (this.healthTimer !== null) {
      clearTimeout(this.healthTimer);
      this.healthTimer = null;
    }
    if (this.keysTimer !== null) {
      clearTimeout(this.keysTimer);
      this.keysTimer = null;
    }
    void this.runHealthPoll();
    void this.runKeysPoll();
  }

  private async runHealthPoll(): Promise<void> {
    const epoch = this.pollersEpoch;
    if (epoch === null || epoch !== this.epoch || !this.state.hasSession || this.disposed) {
      return;
    }
    if (documentHidden()) {
      return;
    }
    if (this.healthInFlight) {
      this.scheduleHealth(POLL_INTERVAL_MS);
      return;
    }
    this.healthInFlight = true;
    try {
      if (desktop.isTauri) {
        const ctx = localManagementContext(getSidecarConnectionState().info);
        if (ctx) {
          let outcome: { ok: boolean; error?: string | null } | null = null;
          try {
            outcome = await transport.nodeTestServer(
              this.state.serverUrl || undefined,
              ctx,
            );
          } catch {
            // Sidecar unavailable mid-request: fall back to a direct health probe.
          }
          if (outcome) {
            if (epoch !== this.epoch || !this.state.hasSession) return;
            if (outcome.ok) {
              this.healthAttempt = 0;
              this.setState({
                serverReachable: true,
                serverHealthAt: Date.now(),
                serverHealthError: null,
              });
              if (this.pollersEpoch === epoch) this.scheduleHealth(POLL_INTERVAL_MS);
            } else {
              this.healthAttempt = Math.min(this.healthAttempt + 1, 5);
              this.setState({
                serverReachable: false,
                serverHealthAt: Date.now(),
                serverHealthError: outcome.error || "无法连接 Server",
              });
              if (this.pollersEpoch === epoch) {
                this.scheduleHealth(pollBackoffMs(this.healthAttempt));
              }
            }
            return;
          }
        }
      }
      const client = new ServerClient({
        baseUrl: desktop.isTauri ? this.state.serverUrl : "",
        useCookies: false,
        op: this.diagOp,
      });
      const result = await client.health();
      if (epoch !== this.epoch || !this.state.hasSession) return;
      this.healthAttempt = 0;
      this.setState({
        serverReachable: true,
        serverHealthAt: Date.now(),
        serverHealthError: null,
      });
      void result;
      if (this.pollersEpoch === epoch) this.scheduleHealth(POLL_INTERVAL_MS);
    } catch (error) {
      if (epoch !== this.epoch || !this.state.hasSession) return;
      this.healthAttempt = Math.min(this.healthAttempt + 1, 5);
      this.setState({
        serverReachable: false,
        serverHealthAt: Date.now(),
        serverHealthError: healthErrorText(error),
      });
      if (this.pollersEpoch === epoch) {
        this.scheduleHealth(pollBackoffMs(this.healthAttempt));
      }
    } finally {
      this.healthInFlight = false;
    }
  }

  private async runKeysPoll(): Promise<void> {
    const epoch = this.pollersEpoch;
    if (epoch === null || epoch !== this.epoch || !this.state.hasSession || this.disposed) {
      return;
    }
    if (documentHidden()) {
      return;
    }
    if (this.state.keysLoading || !this.state.user) {
      if (this.pollersEpoch === epoch) this.scheduleKeys(POLL_INTERVAL_MS);
      return;
    }
    await this.refreshKeys();
    if (epoch !== this.epoch || !this.state.hasSession) return;
    if (this.state.keysError) {
      this.keysAttempt = Math.min(this.keysAttempt + 1, 5);
      if (this.pollersEpoch === epoch) this.scheduleKeys(pollBackoffMs(this.keysAttempt));
    } else {
      this.keysAttempt = 0;
      if (this.pollersEpoch === epoch) this.scheduleKeys(POLL_INTERVAL_MS);
    }
  }

  /**
   * A late sidecar `ready` may arrive after account restore already gave up
   * on local detection and fell back to `choose`. Connect the matching local
   * claimed key once per login epoch, without stealing an existing chat or
   * user-driven navigation.
   */
  private maybeConnectLocalWhenSidecarReady(state: SidecarConnectionState): void {
    if (!desktop.isTauri) return;
    if (state.phase !== "ready") return;
    const harnessId = state.info?.harness_id?.trim() ?? "";
    if (!harnessId) return;
    const current = this.state;
    if (!current.user) return;
    if (current.connectingHarnessId !== null || current.busy) return;
    if (current.status !== "error") return;
    if (current.errorKind !== "choose" && current.errorKind !== "no-device") return;
    if (current.showOther) return;
    if (connectionAllowsChat(getConnection())) return;
    if (this.localAutoAttempted) return;
    const localKey = current.keys.find(
      (key) => (key.harness_id ?? "").trim() === harnessId,
    );
    if (!localKey) return;
    this.localAutoAttempted = true;
    void this.connectKey(localKey, "这台电脑").catch(() => {});
  }

  private enrollLocalOnce(ctx: { origin: string; manageToken: string }, token: string): Promise<void> {
    if (!this.localEnrollment) {
      const task = transport
        .nodeLoginServer(
          { serverUrl: this.state.serverUrl, sessionToken: token, name: "这台电脑" },
          ctx,
        )
        .then(() => {})
        .finally(() => {
          if (this.localEnrollment === task) this.localEnrollment = null;
        });
      this.localEnrollment = task;
    }
    return this.localEnrollment;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = (): DesktopSessionState => this.state;

  private setState(patch: Partial<DesktopSessionState>): void {
    this.state = { ...this.state, ...patch };
    this.ensurePollers();
    if (this.disposed) return;
    for (const listener of Array.from(this.listeners)) {
      try {
        listener();
      } catch {
        // ignore subscriber errors
      }
    }
  }

  dispose(): void {
    this.disposed = true;
    this.epoch += 1;
    this.stopPollers();
    if (this.visibilityHandler && typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", this.visibilityHandler);
    }
    this.visibilityHandler = null;
    this.sidecarUnsubscribe?.();
    this.sidecarUnsubscribe = null;
    this.listeners.clear();
  }

  private setError(
    kind: SessionErrorKind,
    error: string,
    extra: Partial<DesktopSessionState> = {},
  ): void {
    this.setState({
      status: "error",
      errorKind: kind,
      error,
      errorCode: extra.errorCode ?? null,
      connectingHarnessId: null,
      ...extra,
    });
    diagEvent(this.diagOp, "final", { page: kind });
    if (desktop.isTauri && (kind === "choose" || kind === "no-device")) {
      // Cover a `ready` event that landed in the tiny gap between sidecar
      // timeout and this error state; the per-epoch guard prevents retries.
      this.maybeConnectLocalWhenSidecarReady(getSidecarConnectionState());
    }
  }

  private timeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        reject(
          new ServerClientError(`${label}超时`, {
            code: "timeout",
            network: true,
          }),
        );
      }, ms);
      (timer as unknown as { unref?: () => void }).unref?.();
      promise.then(
        (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        (error) => {
          clearTimeout(timer);
          reject(error);
        },
      );
    });
  }

  init(): Promise<void> {
    if (this.state.initialized) return Promise.resolve();
    if (this.initPromise) return this.initPromise;
    this.initPromise = this.runInit().finally(() => {
      this.initPromise = null;
    });
    return this.initPromise;
  }

  private async runInit(): Promise<void> {
    if (this.state.initialized) return;
    const epoch = ++this.epoch;
    const isDesktop = desktop.isTauri;
    const isRelease = isDesktop && releaseFlag();
    if (isDesktop) {
      // Start local-service observation in parallel with the session read,
      // but never make a session-less startup wait for it.
      void refreshSidecarConnection().catch(() => {});
    }
    if (!isDesktop) {
      const op = startRestoreOperation("web");
      this.diagOp = op;
      diagEvent(op, "start", { platform: "web" });
      const base = initialState();
      this.setState({ ...base, initialized: true, status: "checking", isRelease: false, devEditable: false });
      await this.checkWebSession(epoch);
      diagEvent(op, "final", { page: this.state.status === "login" ? "login" : this.state.status });
      return;
    }
    const op = startRestoreOperation("tauri");
    this.diagOp = op;
    diagEvent(op, "start", { platform: "tauri", build: isRelease ? "release" : "dev" });
    await this.restoreDesktopSession(epoch, op);
  }

  /** Unified source resolution + session read used by init and retryRestore. */
  private async restoreDesktopSession(epoch: number, op: string): Promise<void> {
    this.localAutoAttempted = false;
    const isRelease = releaseFlag();
    let serverUrl = "";
    if (isRelease) {
      const resolved = resolveDesktopServerUrl({
        isRelease: true,
        pref: { status: "unset", value: null, errorCode: null },
      });
      if (resolved.status !== "ok") return;
      serverUrl = resolved.serverUrl;
      diagEvent(op, "source", { result: "ok", source: "release", is_release: true });
    } else {
      let pref: ServerUrlPrefRead;
      try {
        pref = await desktop.serverUrlPrefGet();
      } catch {
        pref = { status: "read_error", value: null, errorCode: "ipc" };
      }
      if (epoch !== this.epoch) return;
      const resolved = resolveDesktopServerUrl({ isRelease: false, pref });
      diagEvent(op, "pref", {
        result: pref.status,
        error_code: pref.errorCode ?? null,
      });
      if (resolved.status !== "ok") {
        const failure = urlResolutionFailurePatch(resolved.reason);
        diagEvent(op, "source", { result: resolved.reason });
        diagEvent(op, "final", { page: failure.kind });
        this.token = null;
        this.setState({
          initialized: true,
          isDesktop: true,
          isRelease: false,
          devEditable: true,
          serverUrl: "",
          status: "error",
          errorKind: failure.kind,
          error: failure.error,
          errorCode: failure.code,
          hasSession: false,
          user: null,
          keys: [],
          keysLoading: false,
          keysError: null,
          lastDeviceId: null,
          target: null,
          notice: null,
          connectingHarnessId: null,
          busy: false,
        });
        return;
      }
      serverUrl = resolved.serverUrl;
      diagEvent(op, "source", {
        result: "ok",
        source: resolved.source,
        is_release: false,
      });
    }
    if (epoch !== this.epoch) return;
    this.setState({
      initialized: true,
      isDesktop: true,
      isRelease,
      devEditable: devEditableFor(true, isRelease),
      serverUrl,
    });

    const loaded = await loadBoundServerSession(serverUrl, { isRelease });
    if (epoch !== this.epoch) return;
    if (loaded.status !== "ok") {
      this.token = null;
      if (loaded.status === "absent") {
        diagEvent(op, "read", { result: "absent" });
        diagEvent(op, "final", { page: "login" });
        this.setState({
          status: "login",
          hasSession: false,
          user: null,
          keys: [],
          keysLoading: false,
          keysError: null,
          lastDeviceId: null,
          target: null,
          error: null,
          errorKind: null,
          errorCode: null,
          notice: null,
          connectingHarnessId: null,
          busy: false,
        });
        return;
      }
      const failure = readFailurePatch(loaded);
      if (!failure) return;
      const stage =
        loaded.status === "error"
          ? loaded.stage
          : loaded.status === "mismatch"
            ? loaded.reason
            : loaded.status;
      diagEvent(op, "read", {
        result: loaded.status,
        stage,
        version: "version" in loaded ? loaded.version : "none",
      });
      diagEvent(op, "final", { page: failure.kind });
      this.setState({
        status: "error",
        errorKind: failure.kind,
        error: failure.error,
        errorCode: failure.code,
        hasSession: false,
        user: null,
        keys: [],
        keysLoading: false,
        keysError: null,
        lastDeviceId: null,
        target: null,
        notice: null,
        connectingHarnessId: null,
        busy: false,
      });
      return;
    }

    const session = loaded.session;
    diagEvent(op, "read", {
      result: "ok",
      version: loaded.version,
      migrated: loaded.migrated,
      cleanup_failed: loaded.legacyCleanupFailed,
    });
    this.token = session.token;
    this.setState({
      status: "checking",
      hasSession: true,
      user: null,
      keys: [],
      keysError: null,
      error: null,
      errorKind: null,
      errorCode: null,
      connectingHarnessId: null,
      notice: loaded.legacyCleanupFailed
        ? "已迁移登录信息，但旧钥匙串条目清理失败；退出登录时会再次清理。"
        : null,
    });
    await this.verifyDesktopSession(epoch, serverUrl, session.token, {
      sessionUserId: session.userId,
      op,
    });
  }

  private async checkWebSession(epoch: number): Promise<void> {
    const op = this.diagOp;
    let me: Awaited<ReturnType<ServerClient["me"]>>;
    try {
      const client = new ServerClient({
        baseUrl: "",
        useCookies: true,
        op,
      });
      me = await this.timeout(client.me(), 15_000, "检查登录状态");
    } catch (error) {
      if (epoch !== this.epoch) return;
      const failure = diagFailure(error);
      if (classifyServerFailure(error) === "unauthorized") {
        this.csrf = null;
        this.setState({
          status: "login",
          hasSession: false,
          user: null,
          keys: [],
          keysLoading: false,
          keysError: null,
          error: null,
          errorKind: null,
          errorCode: null,
          notice: null,
        });
        diagEvent(op, "final", { page: "login" });
      } else {
        const kind = isNetworkCategory(failure.category) ? "network" : "server";
        this.setState({
          status: "error",
          hasSession: false,
          user: null,
          keys: [],
          keysLoading: false,
          keysError: null,
          error: `无法检查登录状态：${describeServerError(error)}`,
          errorKind: kind,
          errorCode: error instanceof ServerClientError ? error.code : null,
          notice: null,
          connectingHarnessId: null,
          busy: false,
        });
        diagEvent(op, "final", { page: kind });
      }
      return;
    }
    if (epoch !== this.epoch) return;
    this.setState({
      user: me.user,
      hasSession: true,
      error: null,
      errorKind: null,
      errorCode: null,
      notice: null,
    });
    // The account session is verified. Device/ticket/node failures belong to
    // the account-resolution stage and must never bounce back to the login page.
    try {
      await this.resolveAccount(epoch, me.user, null);
    } catch (error) {
      if (epoch !== this.epoch) return;
      const failure = diagFailure(error);
      const kind = isNetworkCategory(failure.category) ? "network" : "server";
      this.setState({
        status: "error",
        errorKind: "keys",
        error: `无法加载账号设备：${describeServerError(error)}`,
        hasSession: true,
        connectingHarnessId: null,
      });
      diagEvent(op, "final", { page: kind });
    }
  }

  private async verifyDesktopSession(
    epoch: number,
    serverUrl: string,
    token: string,
    options: { sessionUserId?: string; op?: string } = {},
  ): Promise<void> {
    const op = options.op ?? this.diagOp;
    let me: Awaited<ReturnType<ServerClient["me"]>>;
    try {
      const client = new ServerClient({
        baseUrl: serverUrl,
        bearer: token,
        useCookies: false,
        op,
      });
      me = await this.timeout(client.me(), 15_000, "确认账号");
    } catch (error) {
      if (epoch !== this.epoch) return;
      const failure = diagFailure(error);
      diagEvent(op, "me", { result: failure.category, status: failure.status });
      if (
        failure.category === "unauthorized" &&
        this.state.serverUrl === serverUrl &&
        this.token === token
      ) {
        diagEvent(op, "expired", { reason: "me_401" });
        await this.expireSessionFor(
          epoch,
          serverUrl,
          token,
          "登录已过期，请重新登录",
          op,
        );
        return;
      }
      // Timeout/offline/403/5xx keep the stored record and prompt a retry.
      const kind = isNetworkCategory(failure.category) ? "network" : "server";
      diagEvent(op, "final", { page: kind });
      this.setState({
        status: "error",
        errorKind: kind,
        error: describeServerError(error),
        user: null,
        keys: [],
        keysLoading: false,
        keysError: null,
        hasSession: true,
        connectingHarnessId: null,
      });
      return;
    }
    if (epoch !== this.epoch) return;
    if (this.state.serverUrl !== serverUrl || this.token !== token) return;
    diagEvent(op, "me", { result: "ok", status: 200 });
    this.token = token;
    this.setState({ user: me.user, hasSession: true, error: null, errorKind: null });
    // Normal restore never rewrites an identical v2 record. Only fill metadata
    // that actually changed/was absent (e.g. first login or legacy migration).
    if (options.sessionUserId !== me.user.id) {
      try {
        await saveBoundServerSession(serverUrl, token, me.user.id);
        diagEvent(op, "session_write", { result: "ok", reason: "metadata_changed" });
      } catch (error) {
        diagEvent(op, "session_write", { result: "error", reason: "metadata_changed" });
      }
      if (epoch !== this.epoch) return;
      if (this.state.serverUrl !== serverUrl || this.token !== token) return;
    }
    await this.resolveAccount(epoch, me.user, token, op);
  }

  serverClient(token: string | null = this.token): ServerClient {
    if (desktop.isTauri) {
      return new ServerClient({
        baseUrl: this.state.serverUrl,
        bearer: token,
        useCookies: false,
        op: this.diagOp,
      });
    }
    return new ServerClient({
      baseUrl: "",
      bearer: null,
      csrf: this.csrf,
      useCookies: true,
      op: this.diagOp,
    });
  }

  private async withSidecar(ms: number): Promise<SidecarConnectionState> {
    try {
      return await waitForSidecar(ms);
    } catch {
      return getSidecarConnectionState();
    }
  }

  private keyLabel(key: ClaimedKey, keys: ClaimedKey[]): string {
    return deviceDisplayName(key, keys);
  }

  private async resolveAccount(
    epoch: number,
    user: ServerUser,
    token: string | null,
    op: string = this.diagOp,
  ): Promise<void> {
    this.setState({
      status: "checking",
      error: null,
      errorKind: null,
      keysLoading: true,
      keysError: null,
      target: null,
      connectingHarnessId: null,
    });
    const client = this.serverClient(token);
    let keys: ClaimedKey[];
    try {
      const listed = await this.timeout(client.listKeys(), 15_000, "加载账号设备");
      if (epoch !== this.epoch) return;
      keys = listed.keys ?? [];
      diagEvent(op, "keys", { result: "ok", status: 200 });
    } catch (error) {
      if (epoch !== this.epoch) return;
      const failure = diagFailure(error);
      diagEvent(op, "keys", { result: failure.category, status: failure.status });
      if (failure.category === "unauthorized") {
        const outcome = await this.handleDownstreamUnauthorized(
          epoch,
          this.state.serverUrl,
          token,
          op,
        );
        if (epoch !== this.epoch) return;
        if (outcome === "expired") return;
        // The account is still valid (recheck succeeded or was inconclusive):
        // surface a device-level error instead of logging the account out.
      }
      this.setState({
        keysLoading: false,
        keys: [],
        keysError: describeServerError(error),
      });
      this.setError("keys", `无法获取账号设备列表：${describeServerError(error)}`);
      diagEvent(op, "final", { page: "keys" });
      return;
    }
    this.setState({ keys, keysLoading: false, keysError: null });

    const history = await loadLastDevice(this.state.serverUrl, user.id).catch(() => null);
    if (epoch !== this.epoch) return;
    this.setState({ lastDeviceId: history });

    const historyDecision = planAccountDeviceSelection({
      keys,
      lastDeviceId: history,
      isDesktop: desktop.isTauri,
    });
    if (history) {
      if (historyDecision.kind === "connect") {
        const targetKey = keys.find((key) => key.harness_id === historyDecision.harnessId);
        if (!targetKey) return;
        if (!desktop.isTauri && !claimedKeyIsRelayReady(targetKey)) {
          this.setError("choose", "请选择要连接的设备", {
            keys,
            target: {
              harnessId: targetKey.harness_id,
              label: this.keyLabel(targetKey, keys),
            },
          });
          return;
        }
        let sidecarInfo: SidecarInfo | null = getSidecarConnectionState().info;
        if (targetKey.local) {
          const sidecarState = await this.withSidecar(2500);
          if (epoch !== this.epoch) return;
          sidecarInfo = sidecarState.info;
        }
        await this.runTargetConnection(epoch, user, token, targetKey, keys, sidecarInfo);
        return;
      }
      const missingId = historyDecision.kind === "choose" ? historyDecision.targetHarnessId ?? history : history;
      const tail = missingId.length > 6 ? missingId.slice(-6) : missingId;
      this.setError(
        "target",
        "上次连接的设备已不在当前账号的授权设备中，请重新选择设备或前往鉴权。",
        {
          target: { harnessId: missingId, label: `上次设备 · ${tail}` },
          keys,
          keysLoading: false,
        },
      );
      return;
    }

    if (!desktop.isTauri) {
      if (historyDecision.kind === "no-device") {
        this.setError(
          "no-device",
          "账号下暂无可用设备，请前往鉴权认领节点 Key，或选择其他连接方式。",
          { keys },
        );
      } else {
        this.setError("choose", "请选择要连接的设备", { keys });
      }
      return;
    }

    const sidecarState = await this.withSidecar(3500);
    if (epoch !== this.epoch) return;
    let info = sidecarState.info;
    const ctx = localManagementContext(info);
    let localEnrolled: boolean | null = null;
    if (info?.harness_id && ctx && !keys.some((key) => key.harness_id === info?.harness_id)) {
      if (!token) {
        this.setError(
          "target",
          "本机服务尚未取得该账号的授权，请重新登录后再试。",
          { target: { harnessId: info.harness_id, label: "这台电脑" }, keys },
        );
        return;
      }
      try {
        const status = await this.timeout(transport.nodeStatus(ctx), 10_000, "读取本机登记状态");
        if (epoch !== this.epoch) return;
        localEnrolled = status.enrolled;
      } catch (error) {
        if (epoch !== this.epoch) return;
        if (error instanceof ServerClientError && classifyServerFailure(error) === "unauthorized") {
          const outcome = await this.handleDownstreamUnauthorized(
            epoch,
            this.state.serverUrl,
            token,
            op,
          );
          if (epoch !== this.epoch) return;
          if (outcome === "expired") return;
        }
        const message =
          error instanceof HarnessError
            ? describeConnectError(error)
            : describeServerError(error);
        this.setError("target", `无法完成本机登记检查：${message}`, {
          target: { harnessId: info.harness_id, label: "这台电脑" },
          keys,
        });
        return;
      }
    }

    const decision = planAccountDeviceSelection({
      keys,
      lastDeviceId: null,
      localHarnessId: info?.harness_id ?? null,
      localEnrolled,
      canManageLocal: Boolean(ctx && token),
      isDesktop: true,
    });

    if (decision.kind === "connect") {
      const targetKey = keys.find((key) => key.harness_id === decision.harnessId);
      if (!targetKey) return;
      await this.runTargetConnection(epoch, user, token, targetKey, keys, info);
      return;
    }

    if (decision.kind === "enroll-local") {
      const localId = info?.harness_id ?? decision.harnessId;
      if (!ctx || !token || !localId) {
        this.setError(
          "target",
          "本机服务没有可用的管理凭据，无法登记这台电脑；请前往鉴权查看状态或选择其他连接方式。",
          { target: { harnessId: decision.harnessId, label: "这台电脑" }, keys },
        );
        return;
      }
      try {
        await this.timeout(this.enrollLocalOnce(ctx, token), 15_000, "登记这台电脑");
        if (epoch !== this.epoch) return;
        await transport.nodeSyncNow(ctx).catch(() => {});
        if (epoch !== this.epoch) return;
        const refreshed = await this.timeout(client.listKeys(), 15_000, "刷新账号设备");
        if (epoch !== this.epoch) return;
        keys = refreshed.keys ?? [];
        this.setState({ keys, keysLoading: false, keysError: null });
        const targetKey = keys.find((key) => key.harness_id === localId);
        if (!targetKey) {
          this.setError(
            "target",
            "这台电脑已登记，但账号下暂未出现匹配的设备授权，请前往鉴权重试或选择其他设备。",
            { target: { harnessId: localId, label: "这台电脑" }, keys },
          );
          return;
        }
        info = getSidecarConnectionState().info ?? info;
        await this.runTargetConnection(epoch, user, token, targetKey, keys, info);
      } catch (error) {
        if (epoch !== this.epoch) return;
        if (error instanceof ServerClientError && classifyServerFailure(error) === "unauthorized") {
          const outcome = await this.handleDownstreamUnauthorized(
            epoch,
            this.state.serverUrl,
            token,
            op,
          );
          if (epoch !== this.epoch) return;
          if (outcome === "expired") return;
        }
        const message =
          error instanceof HarnessError
            ? describeConnectError(error)
            : describeServerError(error);
        this.setError("target", `无法完成本机登记检查：${message}`, {
          target: { harnessId: localId, label: "这台电脑" },
          keys,
        });
      }
      return;
    }

    if (decision.kind === "no-device") {
      this.setError(
        "no-device",
        info?.harness_id
          ? "账号下暂无可用设备，请前往鉴权认领节点 Key，或选择其他连接方式。"
          : "账号下暂无可用设备，请前往鉴权认领节点 Key，或选择其他连接方式。",
        { keys },
      );
      return;
    }

    const targetId = decision.targetHarnessId ?? info?.harness_id ?? "";
    if (decision.reason === "no-local-match" && targetId) {
      this.setError(
        keys.length > 0 ? "choose" : "target",
        localEnrolled
          ? "这台电脑已登记，但当前账号没有匹配此设备的授权 Key；请选择其他设备或前往认领 Key。"
          : info?.harness_id
            ? "当前账号没有匹配这台电脑的授权设备，请选择其他设备或前往鉴权。"
            : "未检测到本机服务，请选择要连接的设备，或使用其他连接方式。",
        {
          keys,
          ...(targetId
            ? { target: { harnessId: targetId, label: "这台电脑" } }
            : {}),
        },
      );
      return;
    }
    this.setError(
      keys.length > 0 ? "choose" : "no-device",
      keys.length > 0
        ? "请选择要连接的设备"
        : "账号下暂无可用设备，请前往鉴权认领节点 Key，或选择其他连接方式。",
      { keys },
    );
  }

  private classifyTargetFailure(error: unknown): { kind: SessionErrorKind; message: string } {
    if (error instanceof HarnessError) {
      if (error.code === "identity_mismatch") {
        return {
          kind: "identity",
          message: "节点身份不匹配：已停止连接，不会绕过校验或切换设备。",
        };
      }
      if (error.code === "protocol_mismatch") {
        return {
          kind: "protocol",
          message: "节点协议版本不兼容，请升级另一侧后重试。",
        };
      }
      if (error.code === "tls_certificate") {
        return { kind: "cert", message: `节点证书校验失败：${error.message}` };
      }
      if (error.status === 401) {
        return {
          kind: "target",
          message: "节点拒绝该 Key 或授权已失效（401），账号仍保持登录；可重试、切换设备或前往鉴权。",
        };
      }
      if (error.status === 403) {
        return {
          kind: "target",
          message: describeForbiddenError(error),
        };
      }
      return { kind: "target", message: describeConnectError(error) };
    }
    const message = error instanceof Error ? error.message : String(error ?? "连接失败");
    if (message.includes("证书")) return { kind: "cert", message };
    if (message.includes("身份")) return { kind: "identity", message };
    if (message.includes("协议")) return { kind: "protocol", message };
    return { kind: "target", message: message || "连接失败" };
  }

  private async runTargetConnection(
    epoch: number,
    user: ServerUser,
    token: string | null,
    key: ClaimedKey,
    keys: ClaimedKey[],
    sidecar: SidecarInfo | null,
  ): Promise<{ ok: boolean; error?: string }> {
    const label = this.keyLabel(key, keys);
    const target: SessionTarget = { harnessId: key.harness_id, label };
    this.setState({
      status: "checking",
      target,
      connectingHarnessId: key.harness_id,
      error: null,
      errorKind: null,
      keys,
      lastDeviceId: this.state.lastDeviceId,
    });
    try {
      const connection = await connectAccountDevice({
        key,
        displayName: label,
        isTauri: desktop.isTauri,
        serverUrl: this.state.serverUrl,
        sidecar,
        isCurrent: () => epoch === this.epoch,
      });
      if (epoch !== this.epoch) return { ok: false, error: "已取消" };
      await rememberLastDevice(this.state.serverUrl, user.id, key.harness_id).catch(() => {});
      if (epoch !== this.epoch) return { ok: false, error: "已取消" };
      this.setState({
        status: "ready",
        user,
        hasSession: true,
        lastDeviceId: key.harness_id,
        target,
        error: null,
        errorKind: null,
        connectingHarnessId: null,
        keys,
        showOther: false,
      });
      if (connection.source === "relay" && desktop.isTauri) {
        void this.upgradeRelayToLan(epoch, user, key, keys, sidecar, label);
      }
      diagEvent(this.diagOp, "final", { page: "ready" });
      return { ok: true };
    } catch (error) {
      if (epoch !== this.epoch) return { ok: false, error: "已取消" };
      if (error instanceof HarnessError && error.code === "stale_connection") {
        return { ok: false, error: "连接选择已变更" };
      }
      const info = this.classifyTargetFailure(error);
      this.setError(info.kind, info.message, {
        user,
        hasSession: true,
        target,
        keys,
        lastDeviceId: this.state.lastDeviceId,
      });
      diagEvent(this.diagOp, "final", { page: info.kind });
      return { ok: false, error: info.message };
    }
  }

  // ------------------------------------------------------------- user actions

  async login(email: string, password: string): Promise<string | null> {
    return this.authenticate("login", email, password, "");
  }

  async register(email: string, password: string, inviteCode: string): Promise<string | null> {
    if (!inviteCode.trim()) return "请输入邀请码";
    return this.authenticate("register", email, password, inviteCode);
  }

  private async authenticate(
    mode: "login" | "register",
    email: string,
    password: string,
    inviteCode: string,
  ): Promise<string | null> {
    if (this.state.busy) return "正在处理，请稍候";
    if (desktop.isTauri && !this.state.serverUrl) return "请先设置 Server 地址";
    const clearingRestoreError =
      desktop.isTauri &&
      (this.state.errorKind === "storage" ||
        this.state.errorKind === "mismatch" ||
        this.state.errorKind === "pref");
    const startEpoch = this.epoch;
    this.setState({
      busy: true,
      ...(clearingRestoreError ? { status: "login", error: null, errorKind: null } : {}),
    });
    try {
      const client = this.serverClient(null);
      if (mode === "register") client.setBearer(null);
      const clientName = desktop.isTauri ? "desktop" : "web";
      const storedInstall = desktop.isTauri
        ? await loadClientInstall(this.state.serverUrl)
        : null;
      const authenticateOnce = (install: string | null) =>
        mode === "register"
          ? client.register(
              email.trim(),
              password,
              inviteCode.trim(),
              clientName,
              install,
            )
          : client.login(email.trim(), password, clientName, install);
      let result;
      try {
        result = await authenticateOnce(storedInstall);
      } catch (error) {
        const invalidInstall =
          storedInstall &&
          error instanceof ServerClientError &&
          error.status === 403 &&
          /installation credential is not valid/i.test(error.message);
        if (!invalidInstall) throw error;
        await clearClientInstall();
        result = await authenticateOnce(null);
      }
      if (startEpoch !== this.epoch) {
        // Logout, a newer restore or Server switch won while login was in
        // flight. Never let the late success overwrite that newer outcome.
        this.setState({ busy: false });
        if (desktop.isTauri && result.token) {
          try {
            await this.timeout(
              new ServerClient({
                baseUrl: this.state.serverUrl,
                bearer: result.token,
                useCookies: false,
              }).logout(),
              3000,
              "清理多余登录",
            );
          } catch {
            // best-effort cleanup of the unused bearer session only
          }
        }
        return null;
      }
      const epoch = ++this.epoch;
      const op = startRestoreOperation(desktop.isTauri ? "tauri" : "web");
      this.diagOp = op;
      this.localAutoAttempted = false;
      invalidateConnectionAttempts();
      if (desktop.isTauri) {
        if (!result.token) throw new ServerClientError("登录响应缺少会话凭据", { status: 500 });
        try {
          await saveBoundServerSession(this.state.serverUrl, result.token, result.user.id);
          if (result.client_credential) {
            await saveClientInstall(this.state.serverUrl, result.client_credential);
          }
          // Keep the resolved Server origin preference aligned with the bound
          // session so a restart never falls back to the dev default 3100
          // while the stored session lives on another origin.
          await desktop.prefSet(SERVER_URL_PREF_KEY, this.state.serverUrl);
        } catch (error) {
          throw new Error(`无法保存登录信息：${errText(error)}`);
        }
        if (epoch !== this.epoch) {
          this.setState({ busy: false });
          return null;
        }
        this.token = result.token;
      } else if (result.csrf_token) {
        this.csrf = result.csrf_token;
      }
      this.setState({
        busy: false,
        status: "checking",
        user: result.user,
        hasSession: true,
        keys: [],
        keysLoading: false,
        keysError: null,
        serverReachable: null,
        serverHealthAt: null,
        serverHealthError: null,
        lastDeviceId: null,
        target: null,
        error: null,
        errorKind: null,
        notice: null,
        showOther: false,
        connectingHarnessId: null,
      });
      await this.resolveAccount(
        epoch,
        result.user,
        desktop.isTauri ? (result.token ?? null) : null,
        op,
      );
      return null;
    } catch (error) {
      this.setState({ busy: false });
      return sidetrackError(error);
    }
  }

  async retryRestore(): Promise<void> {
    if (desktop.isTauri) {
      const epoch = ++this.epoch;
      invalidateConnectionAttempts();
      noteSessionReadRetry();
      const op = startRestoreOperation("tauri");
      this.diagOp = op;
      void refreshSidecarConnection().catch(() => {});
      diagEvent(op, "start", { platform: "tauri", retry: true });
      this.setState({
        status: "checking",
        error: null,
        errorKind: null,
        errorCode: null,
        connectingHarnessId: null,
        keysError: null,
        busy: false,
      });
      await this.restoreDesktopSession(epoch, op);
      return;
    }
    const op = startRestoreOperation("web");
    this.diagOp = op;
    diagEvent(op, "start", { platform: "web", retry: true });
    const epoch = ++this.epoch;
    invalidateConnectionAttempts();
    this.setState({ status: "checking", error: null, errorKind: null, busy: false });
    await this.checkWebSession(epoch);
    diagEvent(op, "final", { page: this.state.status === "login" ? "login" : this.state.status });
  }

  async logout(): Promise<void> {
    this.epoch += 1;
    this.localAutoAttempted = false;
    invalidateConnectionAttempts();
    this.setState({ busy: true });
    this.stopPollers();
    try {
      await this.timeout(this.serverClient().logout(), 5000, "退出登录").catch(() => {});
    } finally {
      let cleanupFailed = false;
      try {
        await clearBoundServerSession();
      } catch {
        cleanupFailed = true;
      }
      this.token = null;
      this.csrf = null;
      const current = getConnection();
      if (current?.accountBound) transport.disconnectNode("logout");
      this.setState({
        status: "login",
        user: null,
        hasSession: false,
        keys: [],
        keysLoading: false,
        keysError: null,
        serverReachable: null,
        serverHealthAt: null,
        serverHealthError: null,
        lastDeviceId: null,
        target: null,
        error: null,
        errorKind: null,
        notice: cleanupFailed ? "已退出登录，但清理本机登录信息失败，请重试。" : null,
        connectingHarnessId: null,
        busy: false,
        showOther: false,
      });
    }
  }

  /** Node rejected the account device credential; keep the Server account. */
  handleAccountNodeAuthFailure(status = 401): boolean {
    const current = getConnection();
    if (!current?.accountBound || !this.state.user) return false;
    this.epoch += 1;
    transport.disconnectNode(status === 403 ? "account_forbidden" : "account_key_rejected");
    this.setError(
      "target",
      status === 403
        ? "节点凭据权限不足（403），账号仍保持登录；可重新选择设备或前往鉴权。"
        : "节点拒绝该 Key 或授权已失效（401），账号仍保持登录；可重试、切换设备或前往鉴权。",
      {
        target: { harnessId: current.id, label: current.label },
        keys: this.state.keys,
        connectingHarnessId: null,
      },
    );
    return true;
  }

  /**
   * Server downstream 401: recheck `me()` at most once. Only a confirmed
   * `me()` 401 expires the session; otherwise the account remains logged in.
   */
  private async handleDownstreamUnauthorized(
    epoch: number,
    serverUrl: string,
    token: string | null,
    op: string,
    notice = "登录已过期，请重新登录",
  ): Promise<"expired" | "kept"> {
    try {
      const client = desktop.isTauri
        ? new ServerClient({
            baseUrl: serverUrl,
            bearer: token,
            useCookies: false,
            op,
          })
        : new ServerClient({ baseUrl: "", useCookies: true, op });
      await this.timeout(client.me(), 15_000, "复核账号");
      if (epoch !== this.epoch) return "kept";
      diagEvent(op, "me_recheck", { result: "ok", status: 200 });
      return "kept";
    } catch (error) {
      if (epoch !== this.epoch) return "kept";
      const failure = diagFailure(error);
      diagEvent(op, "me_recheck", { result: failure.category, status: failure.status });
      if (failure.category === "unauthorized") {
        await this.expireSessionFor(epoch, serverUrl, token, notice, op);
        return "expired";
      }
      return "kept";
    }
  }

  /** Clear only if this is still the exact session/origin that failed. */
  private async expireSessionFor(
    epoch: number,
    serverUrl: string,
    token: string | null,
    notice: string,
    op: string,
  ): Promise<void> {
    if (epoch !== this.epoch) return;
    if (this.state.serverUrl !== serverUrl) return;
    if (token !== null && this.token !== token) return;
    this.epoch += 1;
    const operationEpoch = this.epoch;
    this.localAutoAttempted = false;
    invalidateConnectionAttempts();
    this.token = null;
    this.csrf = null;
    const current = getConnection();
    if (current?.accountBound) transport.disconnectNode("session_expired");
    // Enqueue cleanup immediately so a newer login's save is ordered after it.
    const clearResult = await clearBoundServerSession().then(
      () => null,
      (error: unknown) => error,
    );
    if (this.epoch !== operationEpoch) return;
    let finalNotice = notice;
    if (clearResult) {
      diagEvent(op, "cleanup", { result: "error" });
      finalNotice = `${notice}（本机登录信息清理失败，请重试退出）`;
    } else {
      diagEvent(op, "cleanup", { result: "ok" });
    }
    this.setState({
      status: "login",
      user: null,
      hasSession: false,
      keys: [],
      keysLoading: false,
      keysError: null,
      serverReachable: null,
      serverHealthAt: null,
      serverHealthError: null,
      lastDeviceId: null,
      target: null,
      error: null,
      errorKind: null,
      notice: finalNotice,
      connectingHarnessId: null,
      busy: false,
      showOther: false,
    });
    diagEvent(op, "final", { page: "login" });
  }

  /** Clear an invalid Server session after a 401 and return to login. */
  async expireSession(notice = "登录已过期，请重新登录"): Promise<void> {
    await this.expireSessionFor(
      this.epoch,
      this.state.serverUrl,
      desktop.isTauri ? this.token : null,
      notice,
      this.diagOp,
    );
  }

  /** Owner relay revoke/re-approve for an account device row. */
  async changeRelayPolicy(key: ClaimedKey): Promise<string | null> {
    if (!this.state.user) return "请先登录账号";
    const epoch = this.epoch;
    const serverUrl = this.state.serverUrl;
    const token = this.token;
    const op = this.diagOp;
    const client = this.serverClient();
    try {
      const action = key.relay_status === "revoked" ? "approve" : "revoke";
      try {
        await client.setHarnessRelayPolicy(key.harness_id, {
          action,
          expected_epoch: key.relay_policy_epoch ?? 0,
        });
      } catch (error) {
        if (error instanceof ServerClientError && error.status === 409 && action === "revoke") {
          const refreshed = await client.listKeys();
          const latest = (refreshed.keys ?? []).find((item) => item.harness_id === key.harness_id);
          if (!latest) throw error;
          await client.setHarnessRelayPolicy(key.harness_id, {
            action,
            expected_epoch: latest.relay_policy_epoch ?? 0,
          });
        } else {
          throw error;
        }
      }
      if (epoch !== this.epoch) return null;
      await this.refreshKeys();
      if (epoch !== this.epoch) return null;
      if (
        action === "revoke" &&
        getConnection()?.accountBound &&
        getConnection()?.id === key.harness_id
      ) {
        transport.disconnectNode("relay_revoked");
        this.setError(
          "target",
          "该设备的远程访问已被撤销，当前连接已断开；可在局域网/中继恢复后重试。",
          { target: { harnessId: key.harness_id, label: deviceDisplayName(key, this.state.keys) } },
        );
      }
      return null;
    } catch (error) {
      if (epoch !== this.epoch) return null;
      if (classifyServerFailure(error) === "unauthorized") {
        const outcome = await this.handleDownstreamUnauthorized(epoch, serverUrl, token, op);
        if (epoch !== this.epoch) return null;
        return outcome === "expired"
          ? "登录已过期，请重新登录"
          : "请求被 Server 拒绝（401），账号仍保持登录，请稍后重试";
      }
      return describeServerError(error);
    }
  }

  async refreshKeys(): Promise<void> {
    if (this.state.keysLoading) return;
    if (!this.state.user) return;
    const epoch = this.epoch;
    const serverUrl = this.state.serverUrl;
    const token = this.token;
    const op = this.diagOp;
    this.setState({ keysLoading: true, keysError: null });
    try {
      const listed = await this.timeout(this.serverClient().listKeys(), 15_000, "刷新账号设备");
      if (epoch !== this.epoch || !this.state.user) return;
      this.setState({ keys: listed.keys ?? [], keysLoading: false, keysError: null });
    } catch (error) {
      if (epoch !== this.epoch) return;
      if (classifyServerFailure(error) === "unauthorized") {
        if (desktop.isTauri) {
          const outcome = await this.handleDownstreamUnauthorized(epoch, serverUrl, token, op);
          if (epoch !== this.epoch) return;
          if (outcome === "expired") return;
          this.setState({
            keysLoading: false,
            keysError: "请求被 Server 拒绝（401），账号仍保持登录，请稍后重试",
          });
          return;
        }
        await this.expireSessionFor(epoch, serverUrl, null, "登录已过期，请重新登录", op);
        return;
      }
      this.setState({ keysLoading: false, keysError: describeServerError(error) });
    }
  }

  async claimKey(apiKey: string): Promise<string | null> {
    const value = apiKey.trim();
    if (!value) return "请输入节点 Key";
    if (!this.state.user) return "请先登录账号";
    if (this.state.busy) return "正在处理，请稍候";
    const epoch = this.epoch;
    const serverUrl = this.state.serverUrl;
    const token = this.token;
    const op = this.diagOp;
    this.setState({ busy: true });
    try {
      await this.timeout(this.serverClient().claimKey(value), 15_000, "认领 Key");
      if (epoch !== this.epoch) return null;
      this.setState({ busy: false });
      await this.refreshKeys();
      return null;
    } catch (error) {
      if (epoch !== this.epoch) return null;
      this.setState({ busy: false });
      if (classifyServerFailure(error) === "unauthorized") {
        if (desktop.isTauri) {
          const outcome = await this.handleDownstreamUnauthorized(epoch, serverUrl, token, op);
          if (epoch !== this.epoch) return null;
          if (outcome === "expired") return "登录已过期，请重新登录";
          return "请求被 Server 拒绝（401），账号仍保持登录，请稍后重试";
        }
        await this.expireSessionFor(epoch, serverUrl, null, "登录已过期，请重新登录", op);
        return "登录已过期，请重新登录";
      }
      if (error instanceof ServerClientError) {
        if (error.code === "claim_conflict") return "该 Key 已被其他账号认领";
        if (error.code === "key_not_found") {
          return "Server 上找不到有效 Key：可能尚未同步、已撤销或输入错误";
        }
        return describeServerError(error);
      }
      return describeServerError(error);
    }
  }

  /**
   * Connected via relay while a LAN path may still exist: keep chatting on
   * relay, then silently switch if the same device verifies on the LAN.
   */
  private async upgradeRelayToLan(
    epoch: number,
    user: ServerUser,
    key: ClaimedKey,
    keys: ClaimedKey[],
    sidecar: SidecarInfo | null,
    label: string,
  ): Promise<void> {
    if (!desktop.isTauri || epoch !== this.epoch) return;
    try {
      const upgraded = await connectAccountDevice({
        key,
        displayName: label,
        isTauri: true,
        serverUrl: this.state.serverUrl,
        sidecar,
        skipRelay: true,
        lanWaitMs: 5000,
        isCurrent: () => epoch === this.epoch,
      });
      if (epoch !== this.epoch || upgraded.source !== "lan") return;
      await rememberLastDevice(this.state.serverUrl, user.id, key.harness_id).catch(() => {});
    } catch {
      // Stay on the working relay path.
    }
  }

  /** Explicit account-device switch (also used after restore errors). */
  async connectKey(key: ClaimedKey, displayName?: string): Promise<{ ok: boolean; error?: string }> {
    const user = this.state.user;
    if (!user) return { ok: false, error: "请先登录账号" };
    if (this.state.connectingHarnessId) return { ok: false, error: "正在连接，请稍候" };
    if (!desktop.isTauri && !claimedKeyIsRelayReady(key)) {
      return { ok: false, error: "暂无可用地址" };
    }
    const epoch = ++this.epoch;
    invalidateConnectionAttempts();
    const keys = this.state.keys.some((item) => item.id === key.id)
      ? this.state.keys
      : [...this.state.keys, key];
    const label = displayName || this.keyLabel(key, keys);
    const hadConnection = connectionAllowsChat(getConnection());
    const result = await this.runTargetConnection(
      epoch,
      user,
      this.token,
      { ...key },
      keys,
      getSidecarConnectionState().info,
    );
    if (!result.ok && hadConnection && epoch === this.epoch) {
      // Switching failed: keep the old verified chat available.
      this.setErrorStateForFailedSwitch(result.error ?? "连接失败");
    }
    return result;
  }

  private setErrorStateForFailedSwitch(error: string): void {
    // Keep the account usable in chat; expose the failure for the panel.
    this.setState({
      status: "ready",
      error,
      errorKind: "target",
      connectingHarnessId: null,
    });
  }

  /**
   * Cancel any in-flight restore before an independent direct connection.
   * Does not clear the account session or its recorded last device.
   */
  cancelPendingForDirect(): void {
    this.epoch += 1;
    invalidateConnectionAttempts();
    const patch: Partial<DesktopSessionState> = {
      connectingHarnessId: null,
      busy: false,
    };
    if (this.state.status === "checking") {
      if (this.state.user) {
        patch.status = "error";
        patch.error = "已取消自动恢复，可重试或选择其他连接方式。";
        patch.errorKind = "interrupted";
      } else if (this.state.hasSession) {
        patch.status = "error";
        patch.error = "已取消恢复，可重试或选择其他连接方式。";
        patch.errorKind = "interrupted";
      } else {
        patch.status = "login";
      }
    }
    this.setState(patch);
  }

  /** A direct connection succeeded; account restore no longer owns the view. */
  noteDirectConnection(): void {
    this.setState({
      status: this.state.user ? "ready" : "login",
      error: null,
      errorKind: null,
      target: null,
      connectingHarnessId: null,
      keysError: null,
      showOther: false,
    });
  }

  /** A direct attempt failed: keep Other ways and any restore-error state. */
  noteDirectFailure(): void {
    this.setState({
      connectingHarnessId: null,
      busy: false,
    });
  }

  showOtherConnections(show: boolean): void {
    this.setState({ showOther: show });
  }

  clearNotice(): void {
    if (this.state.notice) this.setState({ notice: null });
  }

  clearAccountError(): void {
    if (this.state.status === "error" && this.state.errorKind === "interrupted") {
      this.setState({ status: this.state.user ? "ready" : "login", error: null, errorKind: null });
    } else if (this.state.error) {
      this.setState({ error: null, errorKind: null });
    }
  }

  /** Dev-only Server address change. Validation failures keep the old URL. */
  async changeServerUrl(raw: string): Promise<string | null> {
    if (!desktop.isTauri || this.state.isRelease) return "正式版固定 Server 地址";
    let normalized: string;
    try {
      normalized = normalizeServerUrl(raw);
    } catch (error) {
      return error instanceof ServerClientError ? error.message : "Server 地址无效";
    }
    if (normalized === this.state.serverUrl) return null;
    // Persist first: a failed write must not clear or switch the current login.
    try {
      await desktop.prefSet(SERVER_URL_PREF_KEY, normalized);
    } catch (error) {
      return `保存 Server 地址失败：${errText(error)}`;
    }
    this.epoch += 1;
    invalidateConnectionAttempts();
    const current = getConnection();
    if (current?.accountBound) transport.disconnectNode("server_url_changed");
    this.token = null;
    this.csrf = null;
    let cleanupFailed = false;
    try {
      await clearBoundServerSession();
    } catch {
      cleanupFailed = true;
    }
    this.setState({
      serverUrl: normalized,
      status: "login",
      user: null,
      hasSession: false,
      keys: [],
      keysLoading: false,
      keysError: null,
      serverReachable: null,
      serverHealthAt: null,
      serverHealthError: null,
      lastDeviceId: null,
      target: null,
      error: null,
      errorKind: null,
      notice: cleanupFailed
        ? "已切换 Server 地址，但清理原登录信息失败，请退出后重试。"
        : "已切换 Server 地址，请重新登录。",
      connectingHarnessId: null,
      busy: false,
      showOther: false,
    });
    return null;
  }
}
