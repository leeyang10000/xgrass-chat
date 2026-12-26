import {
  beginAttempt,
  createAttemptGate,
  decideAccountDevice,
  invalidateAttempts,
  isAttemptCurrent,
  parseLastDeviceMap,
  withLastDevice,
} from './accountDeviceSelector';
import {
  LanDiscoveryManager,
  LanDiscoveryState,
} from './lanDiscovery';
import {
  ConnectionSource,
  ClaimedKey,
  claimDisplayName,
  CreatedNodeKey,
  DeviceInfo,
  LanBinding,
  NodeMeta,
  NodeRoute,
  SessionRef,
  ServerUser,
  nodeRouteOrigin,
} from './models';
import { normalizeServerUrl, serverAllowsHttp } from './config';
import {
  HarnessError,
  ServerError,
  friendlyError,
} from './errors';
import {
  HarnessClient,
  probeNodeMeta,
  verifyNodeTls,
} from './harnessClient';
import {
  JsonObject,
  parseJsonObject,
} from './json';
import { RelayAccess } from './relay';
import { ServerClient } from './serverClient';
import {
  NodeSession,
} from './session';
import {
  PREF_KEYS,
  PrefsStore,
  SECURE_KEYS,
  SecureStore,
} from './secureStore';
import { Store } from './store';
import { HttpTransport } from './transport';
import {
  isLoopbackHost,
  parseBaseUrl,
  validateRelayEndpoint,
} from './url';

export interface AccountState {
  user: ServerUser | null;
  serverUrl: string;
  restoring: boolean;
  hasSession: boolean;
  busy: boolean;
  error: string | null;
  notice: string | null;
  keys: ClaimedKey[];
  keysLoading: boolean;
  keysError: string | null;
  serverReachable: boolean | null;
  serverHealthAt: number | null;
  serverHealthError: string | null;
  devices: DeviceInfo[];
  lastDeviceId: string | null;
  targetHarnessId: string | null;
  targetLabel: string | null;
}

export interface ConnectionUiState {
  connectingKey: string | null;
  connectingLabel: string | null;
  error: string | null;
  notice: string | null;
}

export interface LanConnectTarget {
  harnessId: string;
  name: string;
  host: string;
  port: number;
  scheme: string;
  isChange?: boolean;
  isOnce?: boolean;
  skipIdentityCheck?: boolean;
}

export interface LanReauthRequest {
  harnessId: string;
  name: string;
  origin: string;
  message: string;
  isChange: boolean;
  hasSavedBinding: boolean;
  certificatePem: string | null;
}

export type ConnectOutcome =
  | { kind: 'success'; notice?: string }
  | { kind: 'need-key'; message?: string; certificatePem?: string; origin?: string }
  | {
      kind: 'need-trust';
      message: string;
      certificatePem: string;
      origin: string;
      name: string;
      harnessId?: string;
      host?: string;
      port?: number;
      scheme?: string;
    }
  | { kind: 'error'; message: string; status?: number; certificatePem?: string; code?: string }
  | { kind: 'cancelled' };

export interface ConnectionControllerDeps {
  transport: HttpTransport;
  secure: SecureStore;
  prefs: PrefsStore;
  isRelease: boolean;
  serverUrl: string;
  relayWebOrigin: string;
  clientPlatform: 'android' | 'ios';
  deviceId: string;
  pushProvider: 'fcm' | 'none';
  pushToken: string | null;
  onSessionChanged: (session: NodeSession | null) => void;
  onAccountLogout?: () => void | Promise<void>;
  lanDiscovery?: LanDiscoveryManager;
  now?: () => number;
  newId?: () => string;
}

interface StoredAccount {
  token: string;
  serverUrl: string;
  user: ServerUser;
}

const TRUSTED_CERTS_KEY = SECURE_KEYS.nodeRoutes;

function accountInitial(serverUrl: string): AccountState {
  return {
    user: null,
    serverUrl,
    restoring: true,
    hasSession: false,
    busy: false,
    error: null,
    notice: null,
    keys: [],
    keysLoading: false,
    keysError: null,
    serverReachable: null,
    serverHealthAt: null,
    serverHealthError: null,
    devices: [],
    lastDeviceId: null,
    targetHarnessId: null,
    targetLabel: null,
  };
}

function connectionInitial(): ConnectionUiState {
  return { connectingKey: null, connectingLabel: null, error: null, notice: null };
}

function parseBindingArray(raw: string | null): LanBinding[] {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object')
      .map(bindingFromJson)
      .filter((item): item is LanBinding => item != null);
  } catch {
    return [];
  }
}

function bindingFromJson(o: JsonObject): LanBinding | null {
  const host = typeof o.host === 'string' ? o.host : '';
  const port = typeof o.port === 'number' ? o.port : 0;
  if (!host || port <= 0) return null;
  const routes: NodeRoute[] = Array.isArray(o.routes)
    ? o.routes
        .filter((r): r is JsonObject => Boolean(r) && typeof r === 'object')
        .map(r => ({
          scheme: typeof r.scheme === 'string' ? r.scheme : 'https',
          host: typeof r.host === 'string' ? r.host : '',
          port: typeof r.port === 'number' ? r.port : 443,
          manual: r.manual === true,
        }))
        .filter(r => r.host && r.port > 0)
    : [];
  return {
    harnessId: typeof o.harnessId === 'string' ? o.harnessId : '',
    name: typeof o.name === 'string' ? o.name : '',
    host,
    port,
    certPem: typeof o.certPem === 'string' ? o.certPem : null,
    token: typeof o.token === 'string' ? o.token : null,
    needsReentry: o.needsReentry === true,
    scheme: typeof o.scheme === 'string' && o.scheme ? o.scheme : 'https',
    credentialVersion:
      typeof o.credentialVersion === 'number' && o.credentialVersion >= 1
        ? Math.trunc(o.credentialVersion)
        : 1,
    certHost: typeof o.certHost === 'string' ? o.certHost : null,
    routes,
  };
}

function bindingToJson(binding: LanBinding): JsonObject {
  return {
    harnessId: binding.harnessId,
    name: binding.name,
    host: binding.host,
    port: binding.port,
    certPem: binding.certPem,
    token: binding.token,
    needsReentry: binding.needsReentry,
    scheme: binding.scheme,
    credentialVersion: binding.credentialVersion,
    certHost: binding.certHost,
    routes: binding.routes.map(route => ({
      scheme: route.scheme,
      host: route.host,
      port: route.port,
      manual: route.manual,
    })),
  };
}

function bindingAllRoutes(binding: LanBinding): NodeRoute[] {
  const primary: NodeRoute = {
    scheme: binding.scheme || 'https',
    host: binding.host,
    port: binding.port,
    manual: binding.routes.some(
      r =>
        r.manual &&
        r.host.toLowerCase() === binding.host.toLowerCase() &&
        r.port === binding.port,
    ),
  };
  const merged: NodeRoute[] = [];
  const add = (route: NodeRoute) => {
    if (!route.host || route.port <= 0) return;
    const idx = merged.findIndex(
      item =>
        item.scheme.toLowerCase() === route.scheme.toLowerCase() &&
        item.host.toLowerCase() === route.host.toLowerCase() &&
        item.port === route.port,
    );
    if (idx < 0) merged.push(route);
    else if (route.manual && !merged[idx].manual) merged[idx] = { ...merged[idx], manual: true };
  };
  binding.routes.forEach(add);
  add(primary);
  return merged;
}

function bindingOrigin(binding: LanBinding): string {
  return nodeRouteOrigin({
    scheme: binding.scheme || 'https',
    host: binding.host,
    port: binding.port,
    manual: false,
  });
}

/** Account, LAN, manual and relay connection flows (figure 11–18). */
export class ConnectionController {
  readonly account: Store<AccountState>;
  readonly connection = new Store<ConnectionUiState>(connectionInitial());
  readonly bindings = new Store<LanBinding[]>([]);
  readonly lanReauth = new Store<LanReauthRequest | null>(null);
  readonly discovery: LanDiscoveryManager | null;

  private readonly deps: ConnectionControllerDeps;
  private session: NodeSession | null = null;
  private generation = 0;
  private attemptGate = createAttemptGate();
  private sessionEpoch = 0;
  private selectionGeneration = 0;
  private explicitTrust = new Map<string, string>();
  private trustedCerts = new Map<string, string>();
  private token: string | null = null;
  private accountSession: StoredAccount | null = null;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private healthTimer: ReturnType<typeof setInterval> | null = null;
  private connectingCancel: (() => void) | null = null;
  private disposed = false;
  private appInBackground = false;

  constructor(deps: ConnectionControllerDeps) {
    this.deps = deps;
    this.discovery = deps.lanDiscovery ?? null;
    const initial = accountInitial(deps.serverUrl);
    this.account = new Store<AccountState>(initial);
  }

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  private id(): string {
    return this.deps.newId ? this.deps.newId() : `id-${this.now()}-${Math.random().toString(36).slice(2, 8)}`;
  }

  async initialize() {
    await this.loadPersistentTrust();
    this.bindings.setState(await this.loadBindings());
    const stored = await this.loadStoredAccount();
    if (!stored) {
      this.token = null;
      this.accountSession = null;
      this.account.setState({
        ...accountInitial(this.effectiveServerUrl()),
        restoring: false,
        hasSession: false,
      });
      return;
    }
    this.token = stored.token;
    this.accountSession = stored;
    this.account.setState({
      ...this.account.getSnapshot(),
      serverUrl: stored.serverUrl,
      user: stored.user,
      hasSession: true,
      restoring: true,
    });
    void this.restoreAccount(stored);
  }

  private async loadStoredAccount(): Promise<StoredAccount | null> {
    const raw = await this.deps.secure.get(SECURE_KEYS.accountSession);
    if (!raw) return null;
    try {
      const o = parseJsonObject(raw);
      if (!o || typeof o.token !== 'string' || typeof o.serverUrl !== 'string') return null;
      const userObj = o.user;
      if (!userObj || typeof userObj !== 'object' || Array.isArray(userObj)) return null;
      const u = userObj as JsonObject;
      return {
        token: o.token,
        serverUrl: o.serverUrl,
        user: {
          id: typeof u.id === 'string' ? u.id : '',
          email: typeof u.email === 'string' ? u.email : '',
          createdAt: typeof u.createdAt === 'string' ? u.createdAt : '',
          role: typeof u.role === 'string' ? u.role : 'user',
        },
      };
    } catch {
      return null;
    }
  }

  private async saveStoredAccount(account: StoredAccount) {
    this.accountSession = account;
    this.token = account.token;
    await this.deps.secure.set(SECURE_KEYS.accountSession, JSON.stringify(account));
  }

  private async clearStoredAccount() {
    this.accountSession = null;
    this.token = null;
    await this.deps.secure.delete(SECURE_KEYS.accountSession);
  }

  private async loadBindings(): Promise<LanBinding[]> {
    return parseBindingArray(await this.deps.secure.get(SECURE_KEYS.lanBindings));
  }

  private async saveBindings(next: LanBinding[]) {
    this.bindings.setState(next);
    await this.deps.secure.set(SECURE_KEYS.lanBindings, JSON.stringify(next.map(bindingToJson)));
  }

  private async loadPersistentTrust() {
    const raw = await this.deps.secure.get(TRUSTED_CERTS_KEY);
    if (!raw) return;
    try {
      const map = parseJsonObject(raw);
      if (!map) return;
      for (const [origin, pem] of Object.entries(map)) {
        if (typeof pem === 'string') this.trustedCerts.set(origin, pem);
      }
    } catch {
      // ignore corrupt trust cache
    }
  }

  private async persistTrust() {
    const out: JsonObject = {};
    for (const [origin, pem] of this.trustedCerts) out[origin] = pem;
    await this.deps.secure.set(TRUSTED_CERTS_KEY, JSON.stringify(out));
  }

  effectiveServerUrl(): string {
    if (this.deps.isRelease) return this.deps.serverUrl;
    return this.deps.serverUrl || 'http://127.0.0.1:3100';
  }

  private allowHttp(url: string): boolean {
    return serverAllowsHttp(url, this.deps.isRelease);
  }

  private async storedDebugServerUrl(): Promise<string | null> {
    if (this.deps.isRelease) return null;
    return this.deps.prefs.get(PREF_KEYS.debugServerUrl);
  }

  /** Resolve the effective URL including debug override; release is fixed. */
  async currentServerUrl(): Promise<string> {
    const stored = await this.storedDebugServerUrl();
    if (!stored) return this.effectiveServerUrl();
    try {
      return normalizeServerUrl(stored, { allowHttp: this.allowHttp(stored) });
    } catch {
      return this.effectiveServerUrl();
    }
  }

  async testServer(rawUrl?: string): Promise<{ ok: boolean; latencyMs: number; error: string | null }> {
    const target = (rawUrl ?? '').trim() || (await this.currentServerUrl());
    let normalized: string;
    try {
      normalized = normalizeServerUrl(target, { allowHttp: this.allowHttp(target) });
    } catch (error) {
      return { ok: false, latencyMs: 0, error: error instanceof Error ? error.message : 'Server 地址无效' };
    }
    const client = this.createServerClient(normalized, null);
    return client.health();
  }

  /** Debug-only Server address override; requires signing in again. */
  async setDebugServerOverride(
    rawUrl: string,
  ): Promise<{ error: string | null; changed: boolean; notice: string | null }> {
    if (this.deps.isRelease) {
      return { error: '正式版固定 Server 地址', changed: false, notice: null };
    }
    let normalized: string;
    try {
      normalized = normalizeServerUrl(rawUrl.trim(), { allowHttp: this.allowHttp(rawUrl.trim()) });
    } catch (error) {
      return {
        error: error instanceof Error ? error.message : 'Server 地址无效',
        changed: false,
        notice: null,
      };
    }
    const previous = await this.currentServerUrl();
    if (normalized === previous) return { error: null, changed: false, notice: null };
    this.sessionEpoch += 1;
    this.invalidateAllAttempts();
    await this.disconnectAccountSession();
    await this.clearStoredAccount();
    await this.deps.prefs.set(PREF_KEYS.debugServerUrl, normalized);
    this.lanReauth.setState(null);
    this.connection.setState(connectionInitial());
    this.account.setState({
      ...accountInitial(normalized),
      restoring: false,
      hasSession: false,
      notice: '已切换 Server 地址，请重新登录',
    });
    return { error: null, changed: true, notice: '已切换 Server 地址，请重新登录' };
  }

  private createServerClient(baseUrl: string, token: string | null): ServerClient {
    return new ServerClient({
      baseUrl,
      token,
      transport: this.deps.transport,
      isRelease: this.deps.isRelease,
      allowHttp: this.allowHttp(baseUrl),
      clientPlatform: this.deps.clientPlatform,
    });
  }

  private async serverClientForAccount(): Promise<ServerClient | null> {
    if (!this.token) return null;
    const url = await this.currentServerUrl();
    return this.createServerClient(url, this.token);
  }

  // -------------------------------------------------------------- restore

  private async restoreAccount(stored: StoredAccount) {
    const epoch = ++this.sessionEpoch;
    const selection = ++this.selectionGeneration;
    const url = stored.serverUrl;
    try {
      const api = this.createServerClient(url, stored.token);
      const me = await api.me();
      if (epoch !== this.sessionEpoch) return;
      await this.saveStoredAccount({ token: stored.token, serverUrl: url, user: me.user });
      this.account.update(prev => ({
        ...prev,
        user: me.user,
        serverUrl: url,
        restoring: true,
        hasSession: true,
        error: null,
        notice: null,
        keysLoading: true,
        keysError: null,
      }));
      this.startPollers(epoch, url);
      void this.registerDeviceBestEffort(api);
      void this.fetchDevicesBestEffort(epoch, api);
      const keys = await api.listKeys();
      if (epoch !== this.sessionEpoch) return;
      this.account.update(prev => ({
        ...prev,
        keys,
        keysLoading: false,
        keysError: null,
        restoring: false,
        error: null,
        notice: null,
      }));
      if (selection !== this.selectionGeneration) return;
      await this.decideAndAutoConnect(epoch, selection, me.user, keys, url);
    } catch (error) {
      if (epoch !== this.sessionEpoch) return;
      if (error instanceof ServerError && error.status === 401) {
        await this.expireAccount('登录已过期，请重新登录', epoch);
        return;
      }
      const message =
        error instanceof ServerError
          ? error.network
            ? `无法连接 Server：${error.message}`
            : error.message
          : error instanceof Error
            ? error.message
            : '恢复账号失败';
      this.account.update(prev => ({
        ...prev,
        restoring: false,
        hasSession: true,
        keysLoading: false,
        error: message,
      }));
    }
  }

  async retryRestore() {
    if (!this.accountSession || !this.token) {
      this.account.setState({
        ...accountInitial(await this.currentServerUrl()),
        restoring: false,
        hasSession: false,
      });
      return;
    }
    const stored = this.accountSession;
    this.sessionEpoch += 1;
    this.invalidateAllAttempts();
    this.account.update(prev => ({
      ...prev,
      restoring: true,
      error: null,
      notice: null,
      keysLoading: true,
      targetHarnessId: null,
      targetLabel: null,
    }));
    await this.restoreAccount(stored);
  }

  async refreshServerStatus() {
    const url = await this.currentServerUrl();
    const health = await this.createServerClient(url, null).health();
    if (this.disposed) return;
    this.account.update(prev => ({
      ...prev,
      serverReachable: health.ok,
      serverHealthAt: this.now(),
      serverHealthError: health.error,
    }));
  }

  private startPollers(epoch: number, url: string) {
    this.stopPollers();
    const tick = () => {
      if (this.disposed || epoch !== this.sessionEpoch || this.appInBackground) return;
      void this.refreshServerStatus().catch(() => undefined);
    };
    this.healthTimer = setInterval(tick, 30_000);
    const keyTick = () => {
      if (this.disposed || epoch !== this.sessionEpoch || this.appInBackground) return;
      if (!this.account.getSnapshot().keysLoading) void this.refreshKeys();
    };
    this.pollTimer = setInterval(keyTick, 30_000);
  }

  private stopPollers() {
    if (this.healthTimer) clearInterval(this.healthTimer);
    if (this.pollTimer) clearInterval(this.pollTimer);
    this.healthTimer = null;
    this.pollTimer = null;
  }

  onAppBackground() {
    this.appInBackground = true;
    this.stopPollers();
    this.discovery?.setForeground('foreground', false);
  }

  onAppForeground() {
    if (!this.appInBackground) return;
    this.appInBackground = false;
    if (this.accountSession && this.token) {
      const epoch = this.sessionEpoch;
      const url = this.accountSession.serverUrl;
      this.startPollers(epoch, url);
      void this.refreshServerStatus().catch(() => undefined);
      void this.refreshKeys();
    }
    this.discovery?.setForeground('foreground', true);
  }

  private async expireAccount(message: string, epoch = this.sessionEpoch) {
    if (epoch !== this.sessionEpoch) return;
    this.sessionEpoch += 1;
    this.invalidateAllAttempts();
    this.stopPollers();
    await this.disconnectAccountSession();
    this.lanReauth.setState(null);
    await this.clearStoredAccount();
    this.connection.setState(connectionInitial());
    this.account.setState({
      ...accountInitial(await this.currentServerUrl()),
      restoring: false,
      hasSession: false,
      notice: message,
    });
  }

  // ------------------------------------------------------------- account

  private beginAccountAction(): { epoch: number; selection: number } {
    this.sessionEpoch += 1;
    this.invalidateAllAttempts();
    this.stopPollers();
    const selection = ++this.selectionGeneration;
    return { epoch: this.sessionEpoch, selection };
  }

  async login(email: string, password: string): Promise<string | null> {
    if (this.account.getSnapshot().busy) return '正在处理，请稍后再试';
    this.account.update(prev => ({ ...prev, busy: true, error: null }));
    const { epoch, selection } = this.beginAccountAction();
    const url = await this.currentServerUrl();
    try {
      const api = this.createServerClient(url, null);
      const auth = await api.login(email, password);
      if (epoch !== this.sessionEpoch) return '登录已取消';
      await this.saveStoredAccount({ token: auth.token, serverUrl: url, user: auth.user });
      this.account.setState({
        ...accountInitial(url),
        user: auth.user,
        restoring: false,
        hasSession: true,
        busy: false,
        keysLoading: true,
      });
      this.connection.setState(connectionInitial());
      const authed = this.createServerClient(url, auth.token);
      void this.registerDeviceBestEffort(authed);
      this.startPollers(epoch, url);
      void this.resolveKeysAfterAuth(epoch, selection, url, auth.token, auth.user);
      return null;
    } catch (error) {
      if (epoch !== this.sessionEpoch) return null;
      const message = describeServerError(error);
      this.account.update(prev => ({ ...prev, busy: false, error: message }));
      return message;
    }
  }

  async register(email: string, password: string, inviteCode: string): Promise<string | null> {
    if (this.account.getSnapshot().busy) return '正在处理，请稍后再试';
    this.account.update(prev => ({ ...prev, busy: true, error: null }));
    const { epoch, selection } = this.beginAccountAction();
    const url = await this.currentServerUrl();
    try {
      const api = this.createServerClient(url, null);
      const auth = await api.register(email, password, inviteCode);
      if (epoch !== this.sessionEpoch) return '注册已取消';
      await this.saveStoredAccount({ token: auth.token, serverUrl: url, user: auth.user });
      this.account.setState({
        ...accountInitial(url),
        user: auth.user,
        restoring: false,
        hasSession: true,
        busy: false,
        keysLoading: true,
      });
      this.connection.setState(connectionInitial());
      const authed = this.createServerClient(url, auth.token);
      void this.registerDeviceBestEffort(authed);
      this.startPollers(epoch, url);
      void this.resolveKeysAfterAuth(epoch, selection, url, auth.token, auth.user);
      return null;
    } catch (error) {
      if (epoch !== this.sessionEpoch) return null;
      const message = describeServerError(error);
      this.account.update(prev => ({ ...prev, busy: false, error: message }));
      return message;
    }
  }

  private async resolveKeysAfterAuth(
    epoch: number,
    selection: number,
    url: string,
    token: string,
    user: ServerUser,
  ) {
    try {
      const api = this.createServerClient(url, token);
      const keys = await api.listKeys();
      if (epoch !== this.sessionEpoch) return;
      this.account.update(prev => ({
        ...prev,
        keys,
        keysLoading: false,
        keysError: null,
        restoring: false,
        error: null,
      }));
      void this.fetchDevicesBestEffort(epoch, api);
      if (selection !== this.selectionGeneration) return;
      await this.decideAndAutoConnect(epoch, selection, user, keys, url);
    } catch (error) {
      if (epoch !== this.sessionEpoch) return;
      if (error instanceof ServerError && error.status === 401) {
        await this.expireAccount('登录已过期，请重新登录', epoch);
        return;
      }
      this.account.update(prev => ({
        ...prev,
        keysLoading: false,
        keys: [],
        keysError: describeServerError(error),
      }));
    }
  }

  private async decideAndAutoConnect(
    epoch: number,
    selection: number,
    user: ServerUser,
    keys: ClaimedKey[],
    url: string,
  ) {
    if (epoch !== this.sessionEpoch || selection !== this.selectionGeneration) return;
    const lastMap = parseLastDeviceMap(await this.deps.secure.get(SECURE_KEYS.lastDevices));
    const lastRaw = await this.deps.secure.get(SECURE_KEYS.lastDevices);
    const last = parseLastDeviceMap(lastRaw)[`${encodeURIComponent(url)}|${encodeURIComponent(user.id)}`] ?? null;
    const decision = decideAccountDevice(keys, last);
    if (decision.kind === 'connect') {
      this.account.update(prev => ({
        ...prev,
        lastDeviceId: last,
        error: null,
        targetHarnessId: null,
        targetLabel: null,
      }));
      const outcome = await this.connectClaimedNodeInternal(decision.key, null, true, epoch);
      if (outcome.kind === 'success') return;
      if (outcome.kind === 'error' || outcome.kind === 'need-key') {
        this.connection.setState({
          ...this.connection.getSnapshot(),
          error: outcome.message ?? '连接失败',
        });
        this.account.update(prev => ({
          ...prev,
          error: outcome.message ?? '连接失败',
          targetHarnessId: decision.key.harnessId,
          targetLabel: claimDisplayName(decision.key),
        }));
      }
      return;
    }
    if (decision.kind === 'history-missing') {
      const tail = decision.harnessId.length > 6 ? decision.harnessId.slice(-6) : decision.harnessId;
      this.account.update(prev => ({
        ...prev,
        lastDeviceId: last,
        error: '上次连接的节点授权已不存在，请重新选择设备',
        targetHarnessId: decision.harnessId,
        targetLabel: `上次设备 …${tail}`,
      }));
      return;
    }
    this.account.update(prev => ({
      ...prev,
      lastDeviceId: last,
      error: null,
      targetHarnessId: null,
      targetLabel: null,
    }));
  }

  async refreshKeys(): Promise<boolean> {
    if (!this.token || this.account.getSnapshot().keysLoading) {
      return false;
    }
    const epoch = this.sessionEpoch;
    const url = await this.currentServerUrl();
    this.account.update(prev => ({ ...prev, keysLoading: true, keysError: null }));
    try {
      const api = this.createServerClient(url, this.token);
      const keys = await api.listKeys();
      if (epoch !== this.sessionEpoch) return false;
      this.account.update(prev => ({
        ...prev,
        keys,
        keysLoading: false,
        keysError: null,
      }));
      void this.fetchDevicesBestEffort(epoch, api);
      return true;
    } catch (error) {
      if (epoch !== this.sessionEpoch) return false;
      if (error instanceof ServerError && error.status === 401) {
        await this.expireAccount('登录已过期，请重新登录', epoch);
        return false;
      }
      this.account.update(prev => ({
        ...prev,
        keysLoading: false,
        keysError: describeServerError(error),
      }));
      return false;
    }
  }

  async claimKey(apiKey: string): Promise<string | null> {
    if (!this.token) return '请先登录账号';
    if (!apiKey.trim()) return '请输入节点 API Key';
    const epoch = this.sessionEpoch;
    const url = await this.currentServerUrl();
    try {
      const api = this.createServerClient(url, this.token);
      const key = await api.claimKey(apiKey);
      if (epoch !== this.sessionEpoch) return '登录状态已变化';
      void this.refreshKeys();
      // Claiming does not automatically switch the active chat.
      void key;
      return null;
    } catch (error) {
      if (error instanceof ServerError && error.status === 401) {
        await this.expireAccount('登录已过期，请重新登录', epoch);
        return '登录已过期，请重新登录';
      }
      return describeServerError(error);
    }
  }

  async createNodeKey(name: string, token?: string | null): Promise<{ key: CreatedNodeKey | null; error: string | null }> {
    const session = this.session;
    if (!session) return { key: null, error: '尚未连接节点' };
    const effectiveName = name.trim() || '新 key';
    try {
      const created = await session.client.createKey(effectiveName, token?.trim() || null);
      return { key: created, error: null };
    } catch (error) {
      if (error instanceof HarnessError) {
        let message = error.message || '创建失败';
        if (error.code === 'invalid_token') message = 'API Key 格式无效（需为 xg_ 开头，32–128 位）';
        else if (error.code === 'token_conflict') message = '该 API Key 已存在';
        else if (error.status === 401) message = '节点认证已失效，请重新连接';
        else if (error.status === 403) message = '当前节点凭据无权创建 API Key';
        else if (error.network) message = '无法连接节点';
        return { key: null, error: message };
      }
      return { key: null, error: error instanceof Error ? error.message : '创建失败' };
    }
  }

  updatePushToken(token: string | null) {
    this.deps.pushProvider = token ? 'fcm' : 'none';
    this.deps.pushToken = token;
    const account = this.account.getSnapshot();
    if (account.hasSession && this.token) {
      const api = this.createServerClient(account.serverUrl, this.token);
      void this.registerDeviceBestEffort(api);
    }
  }

  private async registerDeviceBestEffort(api: ServerClient) {
    try {
      const provider = this.deps.pushProvider === 'fcm' && this.deps.pushToken ? 'fcm' : 'none';
      await api.registerDevice(
        this.deps.deviceId,
        provider,
        provider === 'fcm' ? this.deps.pushToken : null,
      );
    } catch {
      // Device registration is retried on the next foreground/login.
    }
  }

  private async fetchDevicesBestEffort(epoch: number, api: ServerClient) {
    try {
      const devices = await api.listDevices();
      if (epoch !== this.sessionEpoch) return;
      this.account.update(prev => ({ ...prev, devices }));
    } catch {
      // Device list is auxiliary metadata.
    }
  }

  async logout(): Promise<void> {
    const token = this.token;
    const url = await this.currentServerUrl();
    this.sessionEpoch += 1;
    this.invalidateAllAttempts();
    this.stopPollers();
    this.selectionGeneration += 1;
    await this.disconnectAccountSession();
    this.lanReauth.setState(null);
    this.connection.setState(connectionInitial());
    await this.clearStoredAccount();
    try {
      await this.deps.onAccountLogout?.();
    } catch {
      // Notification unbinding is best-effort.
    }
    this.account.setState({
      ...accountInitial(await this.currentServerUrl()),
      restoring: false,
      hasSession: false,
      serverUrl: url,
    });
    if (token) {
      const api = this.createServerClient(url, token);
      try {
        const devices = await api.listDevices();
        const match = devices.find(d => d.deviceId === this.deps.deviceId);
        if (match) await api.deleteDevice(match.id);
      } catch {
        // ignore
      }
      try {
        await api.logout();
      } catch {
        // Local session is already cleared.
      }
    }
  }

  // ------------------------------------------------------- claimed nodes

  private validateNodeOriginData(origin: string): { base: string; allowHttp: boolean } | null {
    try {
      const allowHttp = !this.deps.isRelease && isLoopbackHost(parseBaseUrl(origin, { allowHttp: true, allowPathPrefix: true }).host);
      const parsed = parseBaseUrl(origin, { allowHttp, allowPathPrefix: true });
      if (parsed.scheme === 'http' && !allowHttp) return null;
      return { base: parsed.base, allowHttp };
    } catch {
      return null;
    }
  }

  async connectClaimedNode(key: ClaimedKey, manualOrigin?: string | null): Promise<ConnectOutcome> {
    this.selectionGeneration += 1;
    const epoch = this.sessionEpoch;
    return this.connectClaimedNodeInternal(key, manualOrigin ?? null, false, epoch);
  }

  private async connectClaimedNodeInternal(
    key: ClaimedKey,
    manualOrigin: string | null,
    auto: boolean,
    epoch: number,
  ): Promise<ConnectOutcome> {
    if (epoch !== this.sessionEpoch) return { kind: 'cancelled' };
    const attempt = beginAttempt(this.attemptGate);
    const label = claimDisplayName(key);
    this.connection.setState({
      connectingKey: key.id,
      connectingLabel: '正在连接',
      error: null,
      notice: null,
    });
    const clearConnecting = () => {
      if (isAttemptCurrent(this.attemptGate, attempt)) {
        this.connection.update(prev => ({
          ...prev,
          connectingKey: null,
          connectingLabel: null,
        }));
      }
    };
    try {
      if (manualOrigin) {
        const outcome = await this.connectClaimedAt(
          key,
          manualOrigin,
          'account-manual',
          '直连',
          attempt,
          epoch,
          key.harnessId,
          this.pinnedCertFor(manualOrigin, key.harnessId),
          false,
        );
        if (outcome.kind !== 'success') {
          if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
            this.setConnectError(outcome);
          }
          return outcome;
        }
        await this.markLastDevice(key.harnessId);
        clearConnecting();
        this.connection.setState({ ...connectionInitial(), notice: `已连接 ${label}` });
        return { kind: 'success', notice: `已连接 ${label}` };
      }

      // 1) LAN priority when a discovered / remembered local endpoint is available.
      const discoveryState = this.discovery?.store.getSnapshot();
      const lanCandidate = discoveryState?.rows.find(
        row => row.harnessId === key.harnessId && row.present && !row.conflict,
      );
      if (lanCandidate) {
        this.connection.update(prev => ({ ...prev, connectingLabel: '正在通过局域网连接' }));
        const binding = this.bindings.getSnapshot().find(b => b.harnessId === key.harnessId);
        const pinned =
          binding && binding.certHost && binding.certHost.toLowerCase() === lanCandidate.host.toLowerCase()
            ? binding.certPem
            : this.pinnedCertFor(lanCandidate.origin, key.harnessId);
        const outcome = await this.connectClaimedAt(
          key,
          lanCandidate.origin,
          'account-lan',
          '局域网',
          attempt,
          epoch,
          key.harnessId,
          pinned,
          false,
        );
        if (outcome.kind === 'success') {
          await this.markLastDevice(key.harnessId);
          clearConnecting();
          this.connection.setState({ ...connectionInitial(), notice: `已连接 ${label}` });
          return { kind: 'success', notice: `已连接 ${label}` };
        }
        if (outcome.kind === 'cancelled') return outcome;
        if (
          outcome.kind === 'error' &&
          (outcome.status != null ||
            ['certificate', 'tls', 'identity', 'protocol', 'auth', 'forbidden'].some(token =>
              (outcome.code ?? '').includes(token),
            ) ||
            /证书|身份|协议|鉴权|认证|权限/.test(outcome.message))
        ) {
          if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
            this.setConnectError(outcome);
          }
          return outcome;
        }
        // Unreachable LAN candidate: only network failures advance to relay.
      }

      // 2) Trusted relay endpoint only.
      if (!key.relayEndpoint || !key.relayEndpoint.trim()) {
        const state = this.discovery?.store.getSnapshot();
        let reason = '没有可用地址；未在局域网发现该节点，也没有可用的远程访问端点';
        if (state?.permissionDenied) reason = '未授权局域网访问，且该节点没有可用的远程访问端点';
        else if (key.relayStatus === 'disabled' || key.relayStatus === 'unsupported') reason = '节点未开启远程访问';
        else if (key.relayStatus === 'connecting') reason = '远程访问正在建立连接，请稍后再试';
        else if (key.relayStatus === 'offline' || key.relayStatus === 'revoked') reason = '远程访问离线或授权已撤销';
        const error: ConnectOutcome = { kind: 'error', message: reason, code: 'no_candidates' };
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(error);
        }
        return error;
      }
      const relayParsed = validateRelayEndpoint(key.relayEndpoint);
      if (!relayParsed) {
        const error: ConnectOutcome = {
          kind: 'error',
          message: '远程访问端点不属于受信任的中继地址范围',
          code: 'invalid_relay_endpoint',
        };
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(error);
        }
        return error;
      }
      this.connection.update(prev => ({ ...prev, connectingLabel: '正在通过中继连接' }));
      const server = await this.serverClientForAccount();
      if (!server) {
        const error: ConnectOutcome = { kind: 'error', message: '账号登录已失效', status: 401 };
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(error);
        }
        return error;
      }
      const relayAccess = new RelayAccess({
        server,
        harnessId: key.harnessId,
        keyId: key.id,
        endpoint: relayParsed.base,
      });
      const outcome = await this.connectClaimedAt(
        key,
        relayParsed.base,
        'relay',
        '中继',
        attempt,
        epoch,
        key.harnessId,
        null,
        true,
        relayAccess,
      );
      if (outcome.kind !== 'success') {
        await relayAccess.dispose().catch(() => undefined);
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(outcome);
          if (outcome.kind === 'error' && outcome.status === 401) {
            // If relay ticket/session is unauthorized, the account session may have expired.
            if (this.token) {
              const health = await server.me().catch(error => {
                if (error instanceof ServerError && error.status === 401) {
                  void this.expireAccount('登录已过期，请重新登录', epoch);
                }
                return null;
              });
              void health;
            }
          }
        }
        return outcome;
      }
      await this.markLastDevice(key.harnessId);
      clearConnecting();
      this.connection.setState({ ...connectionInitial(), notice: `已连接 ${label}` });
      return { kind: 'success', notice: `已连接 ${label}` };
    } catch (error) {
      const outcome: ConnectOutcome = {
        kind: 'error',
        message: friendlyError(error, key => key),
      };
      if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
        this.setConnectError(outcome);
      }
      return outcome;
    } finally {
      if (isAttemptCurrent(this.attemptGate, attempt)) {
        this.connectingCancel = null;
        clearConnecting();
      }
    }
  }

  private setConnectError(outcome: ConnectOutcome) {
    if (outcome.kind === 'success' || outcome.kind === 'cancelled') return;
    const message = outcome.kind === 'need-key' ? outcome.message ?? '需要节点 Key' : outcome.message;
    this.connection.setState({
      ...this.connection.getSnapshot(),
      connectingKey: null,
      connectingLabel: null,
      error: message,
    });
  }

  private async markLastDevice(harnessId: string) {
    const me = this.account.getSnapshot().user;
    if (!me || !this.accountSession) return;
    const raw = await this.deps.secure.get(SECURE_KEYS.lastDevices);
    const next = withLastDevice(raw, this.accountSession.serverUrl, me.id, harnessId);
    await this.deps.secure.set(SECURE_KEYS.lastDevices, next);
    this.account.update(prev => ({
      ...prev,
      lastDeviceId: harnessId,
      error: null,
      targetHarnessId: null,
      targetLabel: null,
    }));
  }

  private async connectClaimedAt(
    key: ClaimedKey,
    rawOrigin: string,
    source: ConnectionSource,
    viaLabel: string,
    attempt: number,
    epoch: number,
    expectedHarnessId: string | null,
    pinnedCertPem: string | null,
    trustedRelay: boolean,
    relayAccess?: RelayAccess,
  ): Promise<ConnectOutcome> {
    const verified = await this.verifyAndProbeOrigin({
      origin: rawOrigin,
      token: key.token,
      expectedHarnessId,
      pinnedCertPem,
      relayAccess: relayAccess ?? null,
      allowLoopbackHttp: this.deps.isRelease ? false : undefined,
    });
    if (verified.kind !== 'ok') {
      return verified;
    }
    if (!isAttemptCurrent(this.attemptGate, attempt) || epoch !== this.sessionEpoch) {
      return { kind: 'cancelled' };
    }
    await this.commitSession({
      meta: verified.meta,
      origin: verified.origin,
      token: key.token,
      source,
      label: claimDisplayName(key),
      pinnedCertPem: verified.certificatePem,
      allowLoopbackHttp: verified.allowLoopbackHttp,
      relayAccess: trustedRelay ? relayAccess ?? null : null,
      claimedKeyId: key.id,
    });
    void viaLabel;
    return { kind: 'success' };
  }

  private pinnedCertFor(origin: string, harnessId: string): string | null {
    if (this.explicitTrust.has(origin)) return this.explicitTrust.get(origin)!;
    const binding = this.bindings.getSnapshot().find(b => b.harnessId === harnessId);
    if (binding && binding.certPem) {
      try {
        const parsed = parseBaseUrl(bindingOrigin(binding), {
          allowHttp: true,
          allowPathPrefix: true,
        });
        const target = parseBaseUrl(origin, { allowHttp: true, allowPathPrefix: true });
        if (parsed.hostLower === target.hostLower && (binding.certHost ?? binding.host) === target.host) {
          return binding.certPem;
        }
      } catch {
        // fall through to trusted cache
      }
    }
    if (this.explicitTrust.has(origin)) return this.explicitTrust.get(origin)!;
    return this.trustedCerts.get(origin) ?? null;
  }

  private async verifyAndProbeOrigin(input: {
    origin: string;
    token: string;
    expectedHarnessId: string | null;
    pinnedCertPem: string | null;
    relayAccess: RelayAccess | null;
    allowLoopbackHttp?: boolean;
  }): Promise<
    | {
        kind: 'ok';
        meta: NodeMeta;
        origin: string;
        certificatePem: string | null;
        allowLoopbackHttp: boolean;
      }
    | Exclude<ConnectOutcome, { kind: 'success' }>
  > {
    const normalized = this.validateNodeOriginData(input.origin);
    if (!normalized) {
      return { kind: 'error', message: '节点地址无效，必须使用 HTTPS', code: 'invalid_origin' };
    }
    const allowHttp =
      input.allowLoopbackHttp === false
        ? false
        : input.allowLoopbackHttp === true
          ? true
          : normalized.allowHttp;
    const tls = await verifyNodeTls(normalized.base, {
      transport: this.deps.transport,
      pinnedCertPem: input.pinnedCertPem,
      allowLoopbackHttp: allowHttp,
    });
    if (!tls.ok) {
      if (tls.certificateError && tls.certificatePem) {
        return {
          kind: 'need-trust',
          message: tls.error ?? '节点 TLS 证书不受信任',
          certificatePem: tls.certificatePem,
          origin: normalized.base,
          name: '',
          harnessId: input.expectedHarnessId ?? undefined,
        };
      }
      return {
        kind: 'error',
        message: tls.error ?? '节点 TLS 验证失败',
        certificatePem: tls.certificatePem ?? undefined,
        code: 'tls_failed',
      };
    }
    const isHttps = normalized.base.startsWith('https://');
    if (isHttps && !tls.certificatePem) {
      return { kind: 'error', message: 'TLS 验证未取得对端证书，已取消连接', code: 'tls_failed' };
    }
    const certToPin = isHttps ? tls.certificatePem : null;
    try {
      const meta = await probeNodeMeta(normalized.base, input.token, input.expectedHarnessId, {
        transport: this.deps.transport,
        pinnedCertPem: certToPin,
        allowLoopbackHttp: allowHttp,
        relayAccess: input.relayAccess,
      });
      return {
        kind: 'ok',
        meta,
        origin: normalized.base,
        certificatePem: certToPin,
        allowLoopbackHttp: allowHttp,
      };
    } catch (error) {
      if (error instanceof HarnessError) {
        let message = error.message || '节点认证失败';
        let code = error.code;
        if (error.status === 401) {
          message = '节点拒绝了当前 API Key（401），请检查或重新输入';
          code = 'auth_failed';
        } else if (error.status === 403) {
          message = '权限不足（403），当前 API Key 无权访问该节点';
          code = 'forbidden';
        } else if (error.code === 'identity_mismatch') {
          message = error.message;
          code = 'identity_mismatch';
        } else if (error.code === 'protocol_mismatch') {
          message = error.message;
          code = 'protocol_mismatch';
        } else if (error.network) {
          code = 'network_error';
        }
        if (input.relayAccess) {
          await input.relayAccess.dispose().catch(() => undefined);
        }
        return {
          kind: 'error',
          message,
          status: error.status ?? undefined,
          code,
          certificatePem: error.certificatePem ?? tls.certificatePem ?? undefined,
        };
      }
      if (input.relayAccess) {
        await input.relayAccess.dispose().catch(() => undefined);
      }
      return {
        kind: 'error',
        message: error instanceof Error ? error.message : '节点验证失败',
      };
    }
  }

  private async commitSession(input: {
    meta: NodeMeta;
    origin: string;
    token: string;
    source: ConnectionSource;
    label: string;
    pinnedCertPem: string | null;
    allowLoopbackHttp: boolean;
    relayAccess: RelayAccess | null;
    claimedKeyId: string | null;
  }) {
    const previous = this.session;
    const generation = ++this.generation;
    const ref: SessionRef = {
      nodeId: input.meta.harnessId,
      harnessId: input.meta.harnessId,
      label: input.label,
      source: input.source,
      origin: input.origin,
      generation,
      relay: input.source === 'relay',
      trusted: Boolean(input.pinnedCertPem),
    };
    const client = new HarnessClient({
      origin: input.origin,
      token: input.token,
      transport: this.deps.transport,
      pinnedCertPem: input.pinnedCertPem,
      allowLoopbackHttp: input.allowLoopbackHttp,
      relayAccess: input.relayAccess,
    });
    let disposed = false;
    const session: NodeSession = {
      ref,
      client,
      meta: input.meta,
      token: input.token,
      relayAccess: input.relayAccess,
      claimedKeyId: input.claimedKeyId,
      dispose: async () => {
        if (disposed) return;
        disposed = true;
        await input.relayAccess?.dispose().catch(() => undefined);
      },
    };
    this.session = session;
    if (
      input.source === 'lan' ||
      input.source === 'manual' ||
      input.source === 'account-lan' ||
      input.source === 'account-manual'
    ) {
      // Keep account/local sessions distinguishable only via ref.source.
    }
    this.account.update(prev => ({
      ...prev,
      targetHarnessId: null,
      targetLabel: null,
      error: prev.targetHarnessId ? null : prev.error,
    }));
    this.connection.update(prev => ({ ...prev, error: null }));
    // Cleanup old session streams, previews, apps before subscribing new SSE.
    this.deps.onSessionChanged(session);
    if (previous && previous !== session) {
      await previous.dispose().catch(() => undefined);
    }
  }

  private async disconnectAccountSession() {
    const current = this.session;
    if (
      current &&
      (current.ref.source === 'relay' ||
        current.ref.source === 'account-lan' ||
        current.ref.source === 'account-manual')
    ) {
      await this.disconnectCurrent();
    }
  }

  async disconnectCurrent(): Promise<void> {
    const current = this.session;
    this.session = null;
    this.invalidateAllAttempts();
    this.lanReauth.setState(null);
    if (current) {
      await current.dispose().catch(() => undefined);
    }
    this.deps.onSessionChanged(null);
    this.connection.update(prev => ({
      ...prev,
      connectingKey: null,
      connectingLabel: null,
    }));
  }

  cancelConnect(harnessOrKeyId: string) {
    invalidateAttempts(this.attemptGate);
    if (this.connection.getSnapshot().connectingKey === harnessOrKeyId) {
      this.connection.update(prev => ({
        ...prev,
        connectingKey: null,
        connectingLabel: null,
      }));
    }
    this.connectingCancel?.();
    this.connectingCancel = null;
  }

  // ---------------------------------------------------------- manual direct

  async connectManual(
    name: string,
    originRaw: string,
    token: string,
    existingBindingId?: string | null,
    persist = true,
  ): Promise<ConnectOutcome> {
    this.selectionGeneration += 1;
    const epoch = this.sessionEpoch;
    const attempt = beginAttempt(this.attemptGate);
    const tokenTrim = token.trim();
    if (!tokenTrim) return { kind: 'error', message: '需要节点 API Key' };
    const normalized = this.validateNodeOriginData(originRaw.trim());
    if (!normalized) return { kind: 'error', message: '节点地址无效，必须使用 HTTPS' };
    let parsedOrigin: ReturnType<typeof parseBaseUrl>;
    try {
      parsedOrigin = parseBaseUrl(normalized.base, {
        allowHttp: normalized.allowHttp,
        allowPathPrefix: true,
      });
    } catch {
      return { kind: 'error', message: '节点地址无效' };
    }
    this.connection.setState({
      connectingKey: existingBindingId ?? parsedOrigin.base,
      connectingLabel: '验证中',
      error: null,
      notice: null,
    });
    try {
      const existing = this.bindings
        .getSnapshot()
        .find(b => b.harnessId === existingBindingId || bindingOrigin(b) === parsedOrigin.base);
      const pinned = this.pinnedCertFor(parsedOrigin.base, existing?.harnessId ?? '');
      const verified = await this.verifyAndProbeOrigin({
        origin: parsedOrigin.base,
        token: tokenTrim,
        expectedHarnessId: null,
        pinnedCertPem: pinned,
        relayAccess: null,
        allowLoopbackHttp: normalized.allowHttp,
      });
      if (verified.kind === 'need-trust') {
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.connection.update(prev => ({
            ...prev,
            connectingKey: null,
            connectingLabel: null,
            error: verified.message,
          }));
        }
        return {
          ...verified,
          name: name.trim() || parsedOrigin.host,
        };
      }
      if (verified.kind !== 'ok') {
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(verified);
        }
        return verified;
      }
      if (!isAttemptCurrent(this.attemptGate, attempt) || epoch !== this.sessionEpoch) {
        return { kind: 'cancelled' };
      }
      const snapshot = existing && existing.harnessId === verified.meta.harnessId ? existing : null;
      if (
        snapshot &&
        snapshot.token &&
        snapshot.token !== tokenTrim &&
        !existingBindingId
      ) {
        const error: ConnectOutcome = {
          kind: 'error',
          message: '该设备已保存了另一个 API Key，请在设备列表使用“更换 Key”明确替换',
        };
        if (isAttemptCurrent(this.attemptGate, attempt) && epoch === this.sessionEpoch) {
          this.setConnectError(error);
        }
        return error;
      }
      const label = name.trim() || parsedOrigin.host;
      const displayName = snapshot?.name?.trim() || label;
      const now = this.now();
      const candidate: LanBinding = snapshot
        ? {
            ...snapshot,
            name: displayName,
            host: parsedOrigin.host,
            port: parsedOrigin.port,
            scheme: parsedOrigin.scheme,
            certPem: verified.certificatePem ?? snapshot.certPem,
            certHost: verified.certificatePem ? parsedOrigin.host : snapshot.certHost,
            token: snapshot.token ?? tokenTrim,
            needsReentry: false,
            credentialVersion:
              tokenTrim !== snapshot.token
                ? snapshot.credentialVersion + 1
                : snapshot.credentialVersion,
            routes: bindingAllRoutes({
              ...snapshot,
              host: parsedOrigin.host,
              port: parsedOrigin.port,
              scheme: parsedOrigin.scheme,
              routes: [...snapshot.routes, {
                scheme: parsedOrigin.scheme,
                host: parsedOrigin.host,
                port: parsedOrigin.port,
                manual: true,
              }],
            }),
          }
        : {
            harnessId: verified.meta.harnessId,
            name: displayName,
            host: parsedOrigin.host,
            port: parsedOrigin.port,
            certPem: verified.certificatePem,
            token: tokenTrim,
            needsReentry: false,
            scheme: parsedOrigin.scheme,
            credentialVersion: 1,
            certHost: parsedOrigin.host,
            routes: [{
              scheme: parsedOrigin.scheme,
              host: parsedOrigin.host,
              port: parsedOrigin.port,
              manual: true,
            }],
          };
      await this.commitSession({
        meta: verified.meta,
        origin: parsedOrigin.base,
        token: tokenTrim,
        source: 'manual',
        label: displayName,
        pinnedCertPem: verified.certificatePem,
        allowLoopbackHttp: normalized.allowHttp,
        relayAccess: null,
        claimedKeyId: null,
      });
      if (persist) {
        const next = this.bindings
          .getSnapshot()
          .filter(b => b.harnessId !== candidate.harnessId);
        next.push(candidate);
        await this.saveBindings(next);
      }
      void now;
      this.connection.setState({ ...connectionInitial(), notice: `已连接 ${displayName}` });
      return { kind: 'success', notice: `已连接 ${displayName}` };
    } finally {
      if (isAttemptCurrent(this.attemptGate, attempt)) {
        this.connection.update(prev => ({
          ...prev,
          connectingKey: null,
          connectingLabel: null,
        }));
      }
    }
  }

  // --------------------------------------------------------------- LAN

  private async performLanConnect(
    target: LanConnectTarget,
    key: string,
    remember: boolean,
    isChange = false,
    epoch = this.sessionEpoch,
  ): Promise<ConnectOutcome> {
    const attempt = beginAttempt(this.attemptGate);
    const existing = this.bindings.getSnapshot().find(b => b.harnessId === target.harnessId);
    const origin = targetOrigin(target);
    this.connection.update(prev => ({
      ...prev,
      connectingKey: target.harnessId,
      connectingLabel: '验证中',
      error: null,
      notice: null,
    }));
    try {
      const existingTrust = existing?.certHost?.toLowerCase() === target.host.toLowerCase()
        ? existing.certPem
        : null;
      const explicit = this.explicitTrust.get(origin);
      const pinned = explicit ?? existingTrust ?? this.trustedCerts.get(origin) ?? null;
      const verified = await this.verifyAndProbeOrigin({
        origin,
        token: key.trim(),
        expectedHarnessId: target.skipIdentityCheck ? null : target.harnessId,
        pinnedCertPem: pinned,
        relayAccess: null,
        allowLoopbackHttp: !this.deps.isRelease && isLoopbackHost(target.host),
      });
      if (verified.kind === 'need-trust') {
        return {
          ...verified,
          name: existing?.name || target.name,
          harnessId: target.harnessId,
          host: target.host,
          port: target.port,
          scheme: target.scheme,
        };
      }
      if (verified.kind !== 'ok') {
        if (verified.kind === 'error' && verified.status === 401) {
          if (remember && existing && existing.token === key.trim()) {
            const marked = await this.markBindingNeedsReentry(
              target.harnessId,
              key.trim(),
              existing.credentialVersion,
            );
            if (marked) {
              this.lanReauth.setState({
                harnessId: target.harnessId,
                name: existing.name || target.name,
                origin,
                message: '节点拒绝了当前 API Key（401），请重新输入；已标记该设备。',
                isChange,
                hasSavedBinding: true,
                certificatePem: verified.certificatePem ?? null,
              });
            }
            return { kind: 'need-key', message: '节点拒绝了当前 API Key（401），请重新输入' };
          }
          return {
            kind: 'need-key',
            message: isChange
              ? '新的 API Key 被节点拒绝（401），已保留原有绑定，请重试'
              : '节点拒绝了该 API Key（401），请检查后重试',
          };
        }
        return verified;
      }
      if (!isAttemptCurrent(this.attemptGate, attempt) || epoch !== this.sessionEpoch) {
        return { kind: 'cancelled' };
      }
      const boundId = target.skipIdentityCheck ? verified.meta.harnessId : target.harnessId;
      const snapshot = existing && existing.harnessId === boundId ? existing : null;
      if (
        snapshot &&
        !isChange &&
        snapshot.token &&
        snapshot.token !== key.trim()
      ) {
        return {
          kind: 'error',
          message: '该设备已保存了另一个 API Key，请在设备列表使用“更换 Key”明确替换',
        };
      }
      const displayName = snapshot?.name?.trim() || target.name;
      const candidate: LanBinding = snapshot
        ? {
            ...snapshot,
            name: displayName,
            host: target.host,
            port: target.port,
            scheme: target.scheme,
            certPem: verified.certificatePem ?? snapshot.certPem,
            certHost: verified.certificatePem ? target.host : snapshot.certHost,
            token: key.trim(),
            needsReentry: false,
            credentialVersion:
              key.trim() !== snapshot.token ? snapshot.credentialVersion + 1 : snapshot.credentialVersion,
            routes: bindingAllRoutes({
              ...snapshot,
              host: target.host,
              port: target.port,
              scheme: target.scheme,
              routes: [...snapshot.routes, {
                scheme: target.scheme,
                host: target.host,
                port: target.port,
                manual: false,
              }],
            }),
          }
        : {
            harnessId: boundId,
            name: displayName,
            host: target.host,
            port: target.port,
            certPem: verified.certificatePem,
            token: key.trim(),
            needsReentry: false,
            scheme: target.scheme,
            credentialVersion: 1,
            certHost: target.host,
            routes: [{
              scheme: target.scheme,
              host: target.host,
              port: target.port,
              manual: false,
            }],
          };
      await this.commitSession({
        meta: verified.meta,
        origin,
        token: key.trim(),
        source: 'lan',
        label: displayName,
        pinnedCertPem: verified.certificatePem,
        allowLoopbackHttp: !this.deps.isRelease && isLoopbackHost(target.host),
        relayAccess: null,
        claimedKeyId: null,
      });
      if (remember) {
        const next = this.bindings.getSnapshot().filter(b => b.harnessId !== candidate.harnessId);
        next.push(candidate);
        await this.saveBindings(next);
      }
      this.connection.setState({ ...connectionInitial(), notice: `已连接 ${displayName}` });
      return { kind: 'success', notice: `已连接 ${displayName}` };
    } finally {
      if (isAttemptCurrent(this.attemptGate, attempt)) {
        this.connection.update(prev => ({
          ...prev,
          connectingKey: null,
          connectingLabel: null,
        }));
      }
    }
  }

  async connectLanWithKey(
    target: LanConnectTarget,
    apiKey: string,
    remember = true,
  ): Promise<ConnectOutcome> {
    this.selectionGeneration += 1;
    const key = apiKey.trim();
    if (!key) return { kind: 'error', message: '需要节点 API Key' };
    const existing = this.bindings.getSnapshot().find(b => b.harnessId === target.harnessId);
    const outcome = await this.performLanConnect(target, key, remember, target.isChange === true);
    if (outcome.kind === 'success' && existing?.needsReentry) {
      this.lanReauth.setState(null);
    }
    return outcome;
  }

  async connectLanRow(row: {
    harnessId: string;
    name: string;
    host: string;
    port: number;
    scheme?: string;
    conflict?: boolean;
  }): Promise<ConnectOutcome> {
    if (row.conflict) {
      return { kind: 'error', message: '检测到同一节点 ID 出现在不同地址，已拒绝连接' };
    }
    const binding = this.bindings.getSnapshot().find(b => b.harnessId === row.harnessId);
    if (!binding) return { kind: 'need-key' };
    if (binding.needsReentry || !binding.token) {
      return { kind: 'need-key', message: 'API Key 需要重新输入' };
    }
    if (!binding.certHost || binding.certHost.toLowerCase() !== row.host.toLowerCase()) {
      const pinned = this.explicitTrust.get(targetOrigin(row));
      if (!pinned) {
        return { kind: 'need-key', message: '主机或信任关系已变化，需要重新确认证书并输入 API Key' };
      }
    }
    this.selectionGeneration += 1;
    return this.performLanConnect(
      {
        harnessId: row.harnessId,
        name: binding.name || row.name,
        host: row.host,
        port: row.port,
        scheme: row.scheme ?? 'https',
      },
      binding.token,
      true,
      false,
    );
  }

  // --------------------------------------------------- trust + persistence

  async trustCertificate(origin: string, pem: string): Promise<void> {
    this.explicitTrust.set(origin, pem);
    this.trustedCerts.set(origin, pem);
    await this.persistTrust();
  }

  trustCertificateSync(origin: string, pem: string) {
    this.explicitTrust.set(origin, pem);
    this.trustedCerts.set(origin, pem);
  }

  async confirmTrustAndRetry(
    trust: {
      origin: string;
      certificatePem: string;
      harnessId?: string;
      name?: string;
      host?: string;
      port?: number;
      scheme?: string;
    },
    apiKey: string,
    remember = true,
  ): Promise<ConnectOutcome> {
    await this.trustCertificate(trust.origin, trust.certificatePem);
    if (trust.harnessId && trust.host && trust.port) {
      return this.connectLanWithKey(
        {
          harnessId: trust.harnessId,
          name: trust.name ?? trust.host,
          host: trust.host,
          port: trust.port,
          scheme: trust.scheme ?? 'https',
        },
        apiKey,
        remember,
      );
    }
    return this.connectManual(trust.name ?? '', trust.origin, apiKey, null, remember);
  }

  private async markBindingNeedsReentry(
    harnessId: string,
    expectedToken: string,
    expectedVersion: number,
  ): Promise<boolean> {
    const current = this.bindings.getSnapshot();
    const index = current.findIndex(b => b.harnessId === harnessId);
    if (index < 0) return false;
    const binding = current[index];
    if (
      binding.token !== expectedToken ||
      binding.credentialVersion !== expectedVersion
    ) {
      return false;
    }
    const next = [...current];
    next[index] = { ...binding, needsReentry: true };
    await this.saveBindings(next);
    return true;
  }

  async forgetBinding(harnessId: string): Promise<void> {
    const current = this.session;
    const binding = this.bindings.getSnapshot().find(b => b.harnessId === harnessId);
    if (
      current &&
      current.ref.harnessId === harnessId &&
      (current.ref.source === 'lan' || current.ref.source === 'manual')
    ) {
      await this.disconnectCurrent();
    }
    const next = this.bindings.getSnapshot().filter(b => b.harnessId !== harnessId);
    await this.saveBindings(next);
    if (binding) {
      for (const route of bindingAllRoutes(binding)) {
        const origin = nodeRouteOrigin(route);
        this.explicitTrust.delete(origin);
        this.trustedCerts.delete(origin);
      }
      await this.persistTrust();
    }
    if (this.lanReauth.getSnapshot()?.harnessId === harnessId) {
      this.lanReauth.setState(null);
    }
    this.connection.update(prev => ({ ...prev, notice: '已忘记该设备' }));
  }

  clearLanReauth() {
    this.lanReauth.setState(null);
  }

  clearConnectionNotice() {
    this.connection.update(prev => ({ ...prev, error: null, notice: null }));
  }

  clearAccountError() {
    this.account.update(prev => ({ ...prev, error: null }));
  }

  clearAccountNotice() {
    this.account.update(prev => ({ ...prev, notice: null }));
  }

  refreshBindings() {
    void this.loadBindings().then(next => this.bindings.setState(next));
  }

  // ------------------------------------------------------ auth failures

  async handleNodeAuthFailure(session: NodeSession, error: HarnessError) {
    if (!this.session || this.session.ref.generation !== session.ref.generation) return;
    if (!(error.status === 401 && error.source === 'NODE')) {
      // Ambiguous verification: keep live session and saved key.
      this.connection.update(prev => ({
        ...prev,
        error: error.message || '无法确认节点凭据状态，已保留当前连接，请稍后重试',
      }));
      return;
    }
    const source = session.ref.source;
    if (source === 'lan' || source === 'manual') {
      const binding = this.bindings.getSnapshot().find(b => b.harnessId === session.ref.harnessId);
      if (binding && binding.token === session.token) {
        await this.markBindingNeedsReentry(
          binding.harnessId,
          binding.token ?? '',
          binding.credentialVersion,
        );
      }
      const message = '节点拒绝了当前 API Key（401），请重新输入';
      this.lanReauth.setState({
        harnessId: session.ref.harnessId,
        name: session.ref.label,
        origin: session.ref.origin,
        message,
        isChange: false,
        hasSavedBinding: Boolean(binding),
        certificatePem: binding?.certPem ?? null,
      });
      await this.disconnectCurrent();
      this.connection.setState({ ...connectionInitial(), error: message });
      return;
    }
    // account/relay: keep account, drop stale session, refresh devices.
    const message = '节点拒绝了 Key 或授权已失效（401）';
    await this.disconnectCurrent();
    this.connection.setState({ ...connectionInitial(), error: message });
    this.account.update(prev => ({
      ...prev,
      error: message,
      targetHarnessId: session.ref.harnessId,
      targetLabel: session.ref.label,
    }));
    void this.refreshKeys();
  }

  /** Debug/reconnect helper: try connecting to a discovered/remembered host without key. */
  startLanScan(owner: string, foreground = false) {
    this.discovery?.start(owner, foreground);
  }

  stopLanScan(owner: string, foreground = false) {
    if (foreground) this.discovery?.setForeground(owner, false);
    else this.discovery?.stop(owner);
  }

  refreshLanScan() {
    this.discovery?.refresh();
  }

  get currentSession(): NodeSession | null {
    return this.session;
  }

  get currentDiscoveryState(): LanDiscoveryState | null {
    return this.discovery?.store.getSnapshot() ?? null;
  }

  private invalidateAllAttempts() {
    invalidateAttempts(this.attemptGate);
  }

  dispose() {
    this.disposed = true;
    this.sessionEpoch += 1;
    this.stopPollers();
    this.invalidateAllAttempts();
    const current = this.session;
    this.session = null;
    if (current) void current.dispose().catch(() => undefined);
    this.discovery?.dispose();
  }
}

function targetOrigin(target: { host: string; port: number; scheme?: string }): string {
  return nodeRouteOrigin({
    scheme: target.scheme ?? 'https',
    host: target.host,
    port: target.port,
    manual: false,
  });
}

function describeServerError(error: unknown): string {
  if (error instanceof ServerError) {
    switch (error.code) {
      case 'invite_required':
        return '需要邀请码';
      case 'invite_invalid':
        return '邀请码无效';
      case 'invite_expired':
        return '邀请码已过期';
      case 'invite_exhausted':
        return '邀请码使用次数已用完';
      case 'invite_revoked':
        return '邀请码已被撤销';
      case 'email_taken':
        return '该邮箱已注册';
      case 'account_disabled':
        return '账号已被禁用';
      case 'invalid_credentials':
        return '邮箱或密码不正确';
      case 'rate_limited':
        return '请求过于频繁，请稍后重试';
      case 'invalid_email':
        return '邮箱格式不正确';
      case 'invalid_password':
        return '密码至少需要 8 个字符';
      case 'web_session_not_supported':
        return error.message;
      default:
        if (error.status === 401) return '登录会话无效或已过期，请重新登录';
        if (error.network) return error.message || '无法连接 Server';
        return error.message || '请求失败';
    }
  }
  if (error instanceof Error) return error.message || '请求失败';
  return '请求失败';
}

export { bindingAllRoutes, bindingOrigin, bindingToJson, bindingFromJson, targetOrigin };


