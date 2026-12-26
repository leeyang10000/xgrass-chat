import { Store } from './store';

export const XGRASS_SERVICE_TYPE = '_xgrass-harness._tcp.local.';
export const XGRASS_NSD_BROWSE_TYPE = '_xgrass-harness._tcp.';
export const LAN_NOTICE_WAIT_MS = 8000;
export const LAN_LOST_GRACE_MS = 5000;

export interface LanRow {
  harnessId: string;
  name: string;
  version: string;
  host: string;
  port: number;
  scheme: string;
  origin: string;
  present: boolean;
  missingSince: number | null;
  conflict: boolean;
  conflictDetail: string | null;
  skipIdentityCheck: boolean;
  lastSeen: number;
  source: 'nsd' | 'emulator';
}

export interface LanDiscoveryNotice {
  kind: 'none' | 'waiting' | 'permissionDenied' | 'networkUnavailable' | 'unsupported';
}

export interface LanDiscoveryState {
  scanning: boolean;
  supported: boolean;
  startedAt: number | null;
  rows: LanRow[];
  permissionDenied: boolean;
  networkAvailable: boolean;
  emulatorNetwork: boolean;
  notice: LanDiscoveryNotice;
  error: string | null;
}

export function emptyLanDiscoveryState(supported = true): LanDiscoveryState {
  return {
    scanning: false,
    supported,
    startedAt: null,
    rows: [],
    permissionDenied: false,
    networkAvailable: true,
    emulatorNetwork: false,
    notice: { kind: 'none' },
    error: null,
  };
}

export function normalizeNsdServiceType(value: string | null | undefined): string | null {
  if (!value) return null;
  let normalized = value.trim().toLowerCase();
  if (!normalized.endsWith('.')) normalized += '.';
  normalized = normalized.replace(/^\.+/, '');
  if (!normalized || normalized === '.') return null;
  return normalized;
}

export function matchesNsdServiceType(value: string | null | undefined): boolean {
  const normalized = normalizeNsdServiceType(value);
  if (!normalized) return false;
  return (
    normalized === XGRASS_SERVICE_TYPE ||
    normalized === XGRASS_NSD_BROWSE_TYPE ||
    normalized === '_xgrass-harness._tcp.local'
  );
}

export function parseUsableLanHost(raw: string | null | undefined): string | null {
  const value = (raw ?? '').trim();
  if (!value) return null;
  if (/\s/.test(value)) return null;
  if (value === '0.0.0.0' || value === '::') return null;
  if (/^127\./.test(value) || value === 'localhost' || value === '::1') return null;
  return value;
}

export function lanOrigin(host: string, port: number, scheme = 'https'): string {
  const safeScheme = scheme || 'https';
  const defaultPort = safeScheme === 'https' ? 443 : 80;
  const hostPart = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  return `${safeScheme}://${hostPart}${port === defaultPort ? '' : `:${port}`}`;
}

export function validateLanCandidate(input: {
  serviceType?: string | null;
  harnessId?: string | null;
  name?: string | null;
  host?: string | null;
  port?: number | null;
  scheme?: string | null;
  conflict?: boolean;
  skipIdentityCheck?: boolean;
  now?: number;
}): LanRow | null {
  if (input.serviceType && !matchesNsdServiceType(input.serviceType)) return null;
  const harnessId = (input.harnessId ?? '').trim();
  if (!harnessId) return null;
  const host = parseUsableLanHost(input.host);
  if (!host) return null;
  const port = input.port ?? 0;
  if (!Number.isInteger(port) || port <= 0 || port > 65535) return null;
  const scheme = (input.scheme ?? 'https').toLowerCase() === 'http' ? 'http' : 'https';
  const now = input.now ?? Date.now();
  return {
    harnessId,
    name: (input.name ?? '').trim() || host,
    version: '',
    host,
    port,
    scheme,
    origin: lanOrigin(host, port, scheme),
    present: true,
    missingSince: null,
    conflict: Boolean(input.conflict),
    conflictDetail: input.conflict ? 'duplicate_harness_id' : null,
    skipIdentityCheck: Boolean(input.skipIdentityCheck),
    lastSeen: now,
    source: 'nsd',
  };
}

/**
 * Merge discovery rows: same harness_id from different endpoints is marked as
 * a conflict and never auto-connects; identical endpoints refresh lastSeen.
 */
export function mergeLanRows(existing: LanRow[], incoming: LanRow): LanRow[] {
  const result = [...existing];
  const dupIndex = result.findIndex(
    row => row.harnessId === incoming.harnessId && row.origin !== incoming.origin,
  );
  if (dupIndex >= 0) {
    result[dupIndex] = {
      ...result[dupIndex],
      conflict: true,
      conflictDetail: 'duplicate_harness_id',
    };
    incoming = { ...incoming, conflict: true, conflictDetail: 'duplicate_harness_id' };
  }
  const sameIndex = result.findIndex(
    row => row.harnessId === incoming.harnessId && row.origin === incoming.origin,
  );
  if (sameIndex >= 0) result[sameIndex] = { ...incoming, conflict: result[sameIndex].conflict || incoming.conflict };
  else result.push(incoming);
  return result;
}

export function mergeLanDiscoveryRows(nsdRows: LanRow[], emulatorRow: LanRow | null): LanRow[] {
  let merged = [...nsdRows];
  if (emulatorRow) {
    const exists = merged.some(
      row => row.harnessId === emulatorRow.harnessId && row.origin === emulatorRow.origin,
    );
    if (!exists) merged = mergeLanRows(merged, emulatorRow);
  }
  return merged;
}

/** Lost rows stay visible for the 5-second grace period. */
export function markLanLost(
  rows: LanRow[],
  match: { harnessId: string; origin?: string },
  now: number,
): LanRow[] {
  return rows.map(row => {
    if (row.harnessId !== match.harnessId) return row;
    if (match.origin && row.origin !== match.origin) return row;
    if (!row.present) return row;
    return { ...row, present: false, missingSince: now };
  });
}

export function purgeExpiredLanRows(rows: LanRow[], now: number): LanRow[] {
  return rows.filter(row => {
    if (row.present) return true;
    if (row.missingSince == null) return false;
    return now - row.missingSince < LAN_LOST_GRACE_MS;
  });
}

export function resolveLanDiscoveryNotice(
  state: LanDiscoveryState,
  now: number,
): LanDiscoveryNotice {
  if (!state.supported) return { kind: 'unsupported' };
  if (state.permissionDenied) return { kind: 'permissionDenied' };
  if (!state.networkAvailable) return { kind: 'networkUnavailable' };
  if (!state.scanning) return { kind: 'none' };
  if (state.rows.some(row => row.present && !row.conflict)) return { kind: 'none' };
  if (state.startedAt != null && now - state.startedAt >= LAN_NOTICE_WAIT_MS) {
    return { kind: 'waiting' };
  }
  return { kind: 'none' };
}

export interface DiscoveryNativeBridge {
  startDiscovery?: () => Promise<void>;
  stopDiscovery?: () => Promise<void>;
  subscribe: (listener: (event: Record<string, unknown>) => void) => () => void;
}

/**
 * LAN discovery manager using Android NSD / iOS Bonjour through the native
 * bridge. Discovery only collects clues and never sends API keys.
 */
export class LanDiscoveryManager {
  readonly store = new Store<LanDiscoveryState>(emptyLanDiscoveryState());
  private readonly bridge: DiscoveryNativeBridge | null;
  private owners = new Set<string>();
  private foregroundOwners = new Set<string>();
  private unsubscribe: (() => void) | null = null;
  private waitTimer: ReturnType<typeof setTimeout> | null = null;
  private graceTimer: ReturnType<typeof setInterval> | null = null;

  constructor(bridge: DiscoveryNativeBridge | null) {
    this.bridge = bridge && bridge.startDiscovery ? bridge : null;
    if (!this.bridge) {
      this.store.setState({ ...emptyLanDiscoveryState(false) });
    } else {
      this.unsubscribe = this.bridge.subscribe(event => this.handleEvent(event));
    }
  }

  private handleEvent(event: Record<string, unknown>) {
    const type = typeof event.type === 'string' ? event.type : '';
    const now = Date.now();
    if (type === 'row') {
      const row = validateLanCandidate({
        harnessId: typeof event.harnessId === 'string' ? event.harnessId : '',
        name: typeof event.name === 'string' ? event.name : '',
        host: typeof event.host === 'string' ? event.host : '',
        port: typeof event.port === 'number' ? event.port : Number(event.port),
        scheme: typeof event.scheme === 'string' ? event.scheme : 'https',
        conflict: event.conflict === true,
        skipIdentityCheck: event.skipIdentityCheck === true,
        now,
      });
      if (!row) return;
      this.store.update(state => {
        const rows = mergeLanRows(state.rows, row);
        return { ...state, rows, error: null };
      });
      return;
    }
    if (type === 'lost') {
      const harnessId = typeof event.harnessId === 'string' ? event.harnessId : '';
      const origin = typeof event.origin === 'string' ? event.origin : undefined;
      if (!harnessId) return;
      this.store.update(state => ({
        ...state,
        rows: markLanLost(state.rows, { harnessId, origin }, now),
      }));
      return;
    }
    if (type === 'clear' || type === 'networkChanged') {
      this.store.update(state => ({ ...state, rows: [] }));
      return;
    }
    if (type === 'network') {
      const available = event.available !== false;
      this.store.update(state => ({
        ...state,
        networkAvailable: available,
        rows: available ? state.rows : [],
      }));
      return;
    }
    if (type === 'permission') {
      const granted = event.granted !== false;
      this.store.update(state => ({
        ...state,
        permissionDenied: !granted,
        notice: resolveLanDiscoveryNotice(
          { ...state, permissionDenied: !granted },
          Date.now(),
        ),
      }));
      return;
    }
    if (type === 'error') {
      this.store.update(state => ({
        ...state,
        error: typeof event.message === 'string' ? event.message : 'discovery_error',
      }));
    }
  }

  private updateNotice() {
    this.store.update(state => ({
      ...state,
      notice: resolveLanDiscoveryNotice(state, Date.now()),
      rows: purgeExpiredLanRows(state.rows, Date.now()),
    }));
  }

  private ensureTimers() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    this.waitTimer = setTimeout(() => {
      this.waitTimer = null;
      this.updateNotice();
    }, LAN_NOTICE_WAIT_MS + 20);
    if (this.graceTimer) clearInterval(this.graceTimer);
    this.graceTimer = setInterval(() => {
      const state = this.store.getSnapshot();
      if (!state.scanning) return;
      const rows = purgeExpiredLanRows(state.rows, Date.now());
      if (rows.length !== state.rows.length) {
        this.store.update(prev => ({
          ...prev,
          rows,
          notice: resolveLanDiscoveryNotice({ ...prev, rows }, Date.now()),
        }));
      }
    }, 500);
  }

  private clearTimers() {
    if (this.waitTimer) clearTimeout(this.waitTimer);
    if (this.graceTimer) clearInterval(this.graceTimer);
    this.waitTimer = null;
    this.graceTimer = null;
  }

  start(owner: string, foreground = false) {
    const bridge = this.bridge;
    if (!bridge) return;
    this.owners.add(owner);
    if (foreground) this.foregroundOwners.add(owner);
    const state = this.store.getSnapshot();
    if (state.scanning) return;
    const startedAt = Date.now();
    this.store.setState({
      ...emptyLanDiscoveryState(true),
      scanning: true,
      startedAt,
      networkAvailable: state.networkAvailable,
      permissionDenied: state.permissionDenied,
    });
    this.ensureTimers();
    void bridge.startDiscovery?.().catch(error => {
      this.store.update(prev => ({
        ...prev,
        scanning: false,
        error: error instanceof Error ? error.message : 'discovery_error',
      }));
    });
  }

  setForeground(owner: string, foreground: boolean) {
    if (!this.bridge) return;
    if (foreground) {
      this.foregroundOwners.add(owner);
      if (!this.owners.has(owner)) this.start(owner, true);
    } else {
      this.foregroundOwners.delete(owner);
      if (!this.owners.has(owner) && !this.foregroundOwners.has(owner)) {
        // A foreground-only owner is stopped when leaving foreground.
      }
    }
  }

  stop(owner: string) {
    if (!this.bridge) return;
    this.owners.delete(owner);
    this.foregroundOwners.delete(owner);
    if (this.owners.size === 0 && this.foregroundOwners.size === 0) {
      this.clearTimers();
      void this.bridge.stopDiscovery?.().catch(() => undefined);
      this.store.setState(emptyLanDiscoveryState(true));
    }
  }

  refresh() {
    if (!this.bridge) return;
    const state = this.store.getSnapshot();
    if (!state.scanning) return;
    this.store.update(prev => ({
      ...prev,
      rows: [],
      startedAt: Date.now(),
      notice: { kind: 'none' },
    }));
    void this.bridge.stopDiscovery?.().catch(() => undefined);
    void this.bridge.startDiscovery?.().catch(() => undefined);
    this.ensureTimers();
  }

  dispose() {
    this.clearTimers();
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.owners.clear();
    this.foregroundOwners.clear();
    void this.bridge?.stopDiscovery?.().catch(() => undefined);
  }
}

