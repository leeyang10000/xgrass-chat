/**
 * Desktop/Web Server account session, startup restore and device selection.
 *
 * Lives above the blocking login page and the chat page so panel remounts
 * cannot lose account state or trigger duplicate `me()`/auto-connect calls.
 */
import * as desktop from "./desktopBridge.ts";
import type { SidecarInfo } from "./desktopBridge.ts";
import {
  DEV_DEFAULT_SERVER_URL,
  RELEASE_SERVER_URL,
  ServerClient,
  ServerClientError,
  classifyServerFailure,
  normalizeServerUrl,
  resolveServerUrl,
  type ClaimedKey,
  type ServerUser,
} from "./serverClient.ts";
import {
  SERVER_URL_PREF_KEY,
  clearBoundServerSession,
  loadBoundServerSession,
  loadLastDevice,
  rememberLastDevice,
  saveBoundServerSession,
} from "./serverSession.ts";
import { connectAccountDevice } from "./accountConnection.ts";
import {
  describeConnectError,
  describeServerError,
  sidetrackError,
} from "./connectionErrors.ts";
import { invalidateConnectionAttempts, transport } from "./transport.ts";
import { HarnessError } from "./harnessClient.ts";
import {
  getSidecarConnectionState,
  localManagementContext,
  refreshSidecarConnection,
  type SidecarConnectionState,
} from "./sidecarConnection.ts";
import {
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
  | "unauthorized";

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
  lastDeviceId: string | null;
  target: SessionTarget | null;
  error: string | null;
  errorKind: SessionErrorKind | null;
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
    lastDeviceId: null,
    target: null,
    error: null,
    errorKind: null,
    notice: null,
    connectingHarnessId: null,
    busy: false,
    showOther: false,
  };
}

function releaseFlag(): boolean {
  const env = (import.meta as unknown as { env?: { PROD?: boolean } }).env;
  return Boolean(env?.PROD);
}

export class DesktopSessionController {
  private state: DesktopSessionState = initialState();
  private listeners = new Set<() => void>();
  private epoch = 0;
  private token: string | null = null;
  private csrf: string | null = null;
  private startupSidecar: Promise<SidecarConnectionState> | null = null;
  private localEnrollment: Promise<void> | null = null;
  private initPromise: Promise<void> | null = null;
  private disposed = false;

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
      connectingHarnessId: null,
      ...extra,
    });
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
      this.startupSidecar = refreshSidecarConnection().catch(() => getSidecarConnectionState());
    }
    if (!isDesktop) {
      const base = initialState();
      this.setState({ ...base, initialized: true, status: "checking", isRelease: false, devEditable: false });
      await this.checkWebSession(epoch);
      return;
    }
    const storedPref = isRelease
      ? null
      : await desktop.prefGet(SERVER_URL_PREF_KEY).catch(() => null);
    const serverUrl = resolveServerUrl({
      isDesktop: true,
      isRelease,
      storedPref,
      releaseUrl: RELEASE_SERVER_URL,
      devDefaultUrl: DEV_DEFAULT_SERVER_URL,
    });
    if (epoch !== this.epoch) return;
    this.setState({
      initialized: true,
      isDesktop: true,
      isRelease,
      devEditable: !isRelease,
      serverUrl,
    });
    const session = await loadBoundServerSession(serverUrl).catch(() => null);
    if (epoch !== this.epoch) return;
    if (!session) {
      this.token = null;
      this.setState({ status: "login", hasSession: false, user: null, keys: [] });
      return;
    }
    this.token = session.token;
    this.setState({ status: "checking", hasSession: true, user: null, keys: [] });
    await this.verifyDesktopSession(epoch, serverUrl, session.token);
  }

  private async checkWebSession(epoch: number): Promise<void> {
    try {
      const client = new ServerClient({ baseUrl: "", useCookies: true });
      const me = await this.timeout(client.me(), 15_000, "检查登录状态");
      if (epoch !== this.epoch) return;
      this.setState({ user: me.user, hasSession: true });
      await this.resolveAccount(epoch, me.user, null);
    } catch (error) {
      if (epoch !== this.epoch) return;
      if (classifyServerFailure(error) === "unauthorized") {
        this.csrf = null;
        this.setState({
          status: "login",
          hasSession: false,
          user: null,
          keys: [],
          error: null,
          notice: null,
        });
      } else {
        this.setState({
          status: "login",
          hasSession: false,
          user: null,
          keys: [],
          error: null,
          notice: `无法检查登录状态：${describeServerError(error)}`,
        });
      }
    }
  }

  private async verifyDesktopSession(
    epoch: number,
    serverUrl: string,
    token: string,
  ): Promise<void> {
    try {
      const client = new ServerClient({ baseUrl: serverUrl, bearer: token, useCookies: false });
      const me = await this.timeout(client.me(), 15_000, "确认账号");
      if (epoch !== this.epoch) return;
      this.token = token;
      this.setState({ user: me.user, hasSession: true, error: null, errorKind: null });
      await saveBoundServerSession(serverUrl, token, me.user.id).catch(() => {});
      await this.resolveAccount(epoch, me.user, token);
    } catch (error) {
      if (epoch !== this.epoch) return;
      if (classifyServerFailure(error) === "unauthorized") {
        await this.expireSession("登录已过期，请重新登录");
        return;
      }
      this.setState({
        status: "error",
        errorKind: classifyServerFailure(error) === "network" ? "network" : "server",
        error: describeServerError(error),
        user: null,
        keys: [],
        connectingHarnessId: null,
      });
    }
  }

  serverClient(token: string | null = this.token): ServerClient {
    if (desktop.isTauri) {
      return new ServerClient({
        baseUrl: this.state.serverUrl,
        bearer: token,
        useCookies: false,
      });
    }
    return new ServerClient({
      baseUrl: "",
      bearer: null,
      csrf: this.csrf,
      useCookies: true,
    });
  }

  private async withSidecar(ms: number): Promise<SidecarConnectionState> {
    const pending = this.startupSidecar ?? refreshSidecarConnection().catch(() => getSidecarConnectionState());
    try {
      return await this.timeout(pending, ms, "读取本机服务");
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
    } catch (error) {
      if (epoch !== this.epoch) return;
      if (classifyServerFailure(error) === "unauthorized") {
        await this.expireSession("登录已过期，请重新登录");
        return;
      }
      this.setState({
        keysLoading: false,
        keys: [],
        keysError: describeServerError(error),
      });
      this.setError("keys", `无法获取账号设备列表：${describeServerError(error)}`);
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
          await this.expireSession("登录已过期，请重新登录");
          return;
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
          await this.expireSession("登录已过期，请重新登录");
          return;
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
          message: "该凭据权限不足（403），可切换设备或前往鉴权。",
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
      await connectAccountDevice({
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
    this.setState({ busy: true });
    try {
      const client = this.serverClient(mode === "register" ? null : null);
      if (mode === "register") client.setBearer(null);
      const result =
        mode === "register"
          ? await client.register(
              email.trim(),
              password,
              inviteCode.trim(),
              desktop.isTauri ? "desktop" : "web",
            )
          : await client.login(
              email.trim(),
              password,
              desktop.isTauri ? "desktop" : "web",
            );
      const epoch = ++this.epoch;
      invalidateConnectionAttempts();
      if (desktop.isTauri) {
        if (!result.token) throw new ServerClientError("登录响应缺少会话凭据", { status: 500 });
        await saveBoundServerSession(this.state.serverUrl, result.token, result.user.id);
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
        lastDeviceId: null,
        target: null,
        error: null,
        errorKind: null,
        notice: null,
        showOther: false,
        connectingHarnessId: null,
      });
      await this.resolveAccount(epoch, result.user, desktop.isTauri ? (result.token ?? null) : null);
      return null;
    } catch (error) {
      this.setState({ busy: false });
      return sidetrackError(error);
    }
  }

  async retryRestore(): Promise<void> {
    if (desktop.isTauri) {
      if (!this.token) {
        const loaded = await loadBoundServerSession(this.state.serverUrl).catch(() => null);
        if (!loaded) {
          this.setState({ status: "login", hasSession: false, user: null });
          return;
        }
        this.token = loaded.token;
      }
      const epoch = ++this.epoch;
      invalidateConnectionAttempts();
      this.startupSidecar = refreshSidecarConnection().catch(() => getSidecarConnectionState());
      this.setState({
        status: "checking",
        hasSession: true,
        error: null,
        errorKind: null,
        connectingHarnessId: null,
        keysError: null,
      });
      const token = this.token;
      if (this.state.user) {
        await this.resolveAccount(epoch, this.state.user, token);
      } else {
        await this.verifyDesktopSession(epoch, this.state.serverUrl, token);
      }
      return;
    }
    const epoch = ++this.epoch;
    invalidateConnectionAttempts();
    this.setState({ status: "checking", error: null, errorKind: null });
    await this.checkWebSession(epoch);
  }

  async logout(): Promise<void> {
    this.epoch += 1;
    invalidateConnectionAttempts();
    this.setState({ busy: true });
    try {
      await this.timeout(this.serverClient().logout(), 5000, "退出登录").catch(() => {});
    } finally {
      await clearBoundServerSession().catch(() => {});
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
        lastDeviceId: null,
        target: null,
        error: null,
        errorKind: null,
        notice: null,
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

  /** Clear an invalid Server session after a 401 and return to login. */
  async expireSession(notice = "登录已过期，请重新登录"): Promise<void> {
    this.epoch += 1;
    invalidateConnectionAttempts();
    await clearBoundServerSession().catch(() => {});
    this.token = null;
    this.csrf = null;
    const current = getConnection();
    if (current?.accountBound) transport.disconnectNode("session_expired");
    this.setState({
      status: "login",
      user: null,
      hasSession: false,
      keys: [],
      keysLoading: false,
      keysError: null,
      lastDeviceId: null,
      target: null,
      error: null,
      errorKind: null,
      notice,
      connectingHarnessId: null,
      busy: false,
      showOther: false,
    });
  }

  /** Owner relay revoke/re-approve for an account device row. */
  async changeRelayPolicy(key: ClaimedKey): Promise<string | null> {
    if (!this.state.user) return "请先登录账号";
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
      await this.refreshKeys();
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
      if (classifyServerFailure(error) === "unauthorized") {
        await this.expireSession();
        return "登录已过期，请重新登录";
      }
      return describeServerError(error);
    }
  }

  async refreshKeys(): Promise<void> {
    if (this.state.keysLoading) return;
    if (!this.state.user) return;
    this.setState({ keysLoading: true, keysError: null });
    try {
      const listed = await this.timeout(this.serverClient().listKeys(), 15_000, "刷新账号设备");
      if (!this.state.user) return;
      this.setState({ keys: listed.keys ?? [], keysLoading: false, keysError: null });
    } catch (error) {
      if (classifyServerFailure(error) === "unauthorized") {
        await this.expireSession();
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
    this.setState({ busy: true });
    try {
      await this.timeout(this.serverClient().claimKey(value), 15_000, "认领 Key");
      this.setState({ busy: false });
      await this.refreshKeys();
      return null;
    } catch (error) {
      this.setState({ busy: false });
      if (classifyServerFailure(error) === "unauthorized") {
        await this.expireSession();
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

  /** Explicit account-device switch (also used after restore errors). */
  async connectKey(key: ClaimedKey, displayName?: string): Promise<{ ok: boolean; error?: string }> {
    const user = this.state.user;
    if (!user) return { ok: false, error: "请先登录账号" };
    if (this.state.connectingHarnessId) return { ok: false, error: "正在连接，请稍候" };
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
    this.epoch += 1;
    invalidateConnectionAttempts();
    const current = getConnection();
    if (current?.accountBound) transport.disconnectNode("server_url_changed");
    await clearBoundServerSession().catch(() => {});
    this.token = null;
    this.csrf = null;
    await desktop.prefSet(SERVER_URL_PREF_KEY, normalized).catch(() => {});
    this.setState({
      serverUrl: normalized,
      status: "login",
      user: null,
      hasSession: false,
      keys: [],
      keysLoading: false,
      keysError: null,
      lastDeviceId: null,
      target: null,
      error: null,
      errorKind: null,
      notice: "已切换 Server 地址，请重新登录。",
      connectingHarnessId: null,
      busy: false,
      showOther: false,
    });
    return null;
  }
}
