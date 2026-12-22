/**
 * Tauri sidecar state and explicit local activation.
 *
 * Keeping "local service readiness" separate from "activate local chat
 * connection" means background sidecar startup or a late `ready` event can
 * never override a user's manual/LAN/account selection.
 */
import * as desktop from "./desktopBridge.ts";
import { transport } from "./transport.ts";
import type { SidecarInfo } from "./desktopBridge.ts";
import type { NodeConnection } from "./connection.ts";

export interface SidecarConnectionState {
  phase: "idle" | "connecting" | "ready" | "failed";
  info: SidecarInfo | null;
  error: string | null;
}

let state: SidecarConnectionState = {
  phase: desktop.isTauri ? "connecting" : "idle",
  info: null,
  error: null,
};
const listeners = new Set<(state: SidecarConnectionState) => void>();

function update(next: Partial<SidecarConnectionState>): void {
  state = { ...state, ...next };
  for (const listener of Array.from(listeners)) {
    try {
      listener(state);
    } catch {
      // ignore
    }
  }
}

export function getSidecarConnectionState(): SidecarConnectionState {
  return state;
}

export function subscribeSidecarConnectionState(
  listener: (state: SidecarConnectionState) => void,
): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function describeError(error: unknown): string {
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}

function applyInfo(info: SidecarInfo): void {
  if (info.status === "failed" || info.status === "already_running") {
    update({
      info,
      phase: "failed",
      error: info.error || "本机 sidecar 启动失败",
    });
    return;
  }
  if (info.status === "ready" && info.origin && info.token) {
    update({ info, phase: "ready", error: null });
    return;
  }
  update({
    info,
    phase: info.status === "stopped" ? "idle" : "connecting",
    error: info.error || null,
  });
}

let refreshInflight: Promise<SidecarConnectionState> | null = null;

async function runRefresh(): Promise<SidecarConnectionState> {
  if (!desktop.isTauri) return state;
  const info = await desktop.sidecarInfo();
  if (!info) {
    update({ phase: "failed", info: null, error: "无法读取本机 sidecar 状态" });
    return state;
  }
  applyInfo(info);
  return state;
}

/**
 * Resolve once the sidecar reaches `ready`/`failed`, or after `ms`. Never
 * waits for another IPC snapshot: the bridge already pushes phase changes.
 */
export function waitForSidecar(ms: number): Promise<SidecarConnectionState> {
  const current = state;
  if (current.phase === "ready" || current.phase === "failed") {
    return Promise.resolve(current);
  }
  return new Promise((resolve) => {
    let settled = false;
    let unsubscribe: (() => void) | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const finish = () => {
      if (settled) return;
      settled = true;
      if (timer !== null) clearTimeout(timer);
      unsubscribe?.();
      resolve(state);
    };
    unsubscribe = subscribeSidecarConnectionState((next) => {
      if (next.phase === "ready" || next.phase === "failed") finish();
    });
    if (state.phase === "ready" || state.phase === "failed") {
      finish();
      return;
    }
    timer = setTimeout(finish, ms);
    (timer as unknown as { unref?: () => void }).unref?.();
  });
}

/** Read local sidecar readiness/info only; never changes the chat connection. */
export function refreshSidecarConnection(): Promise<SidecarConnectionState> {
  if (!desktop.isTauri) return Promise.resolve(state);
  if (refreshInflight) return refreshInflight;
  const task = runRefresh().finally(() => {
    if (refreshInflight === task) refreshInflight = null;
  });
  refreshInflight = task;
  return task;
}

/**
 * Explicitly select/activate this computer. Only call for an explicit local
 * choice, a restore whose target is this computer, or retrying the current
 * local connection.
 */
export async function activateSidecarConnection(options: {
  label?: string;
  expectedHarnessId?: string;
} = {}): Promise<NodeConnection> {
  if (!desktop.isTauri) {
    throw new Error("此功能仅在桌面应用中可用");
  }
  const current = await refreshSidecarConnection();
  const info = current.info;
  if (!info || current.phase !== "ready" || !info.origin || !info.token) {
    throw new Error(current.error || "本机 sidecar 尚未就绪");
  }
  if (options.expectedHarnessId && info.harness_id !== options.expectedHarnessId) {
    throw new Error("本机服务身份与所选设备不一致");
  }
  const tokenKind = info.token_kind === "bootstrap" ? "bootstrap" : "api";
  return transport.configureNode({
    origin: info.origin,
    token: info.token,
    tokenKind,
    harnessId: info.harness_id,
    protocolVersion: info.protocol_version,
    label: options.label?.trim() || "这台电脑",
    local: true,
    source: "sidecar",
    manageToken: info.manage_token ?? null,
    skipMetaVerify: tokenKind === "bootstrap",
  });
}

/** Backwards-compatible explicit activation alias. */
export const syncSidecarConnection = activateSidecarConnection;

export async function restartSidecarAndConnect(options: {
  label?: string;
  expectedHarnessId?: string;
} = {}): Promise<NodeConnection> {
  if (!desktop.isTauri) {
    throw new Error("此功能仅在桌面应用中可用");
  }
  if (refreshInflight) await refreshInflight.catch(() => {});
  update({ phase: "connecting", error: null });
  let info: SidecarInfo | null = null;
  try {
    info = await desktop.restartSidecar();
  } catch (error) {
    update({ phase: "failed", error: describeError(error) });
    throw error;
  }
  if (info) applyInfo(info);
  return activateSidecarConnection(options);
}

/**
 * Subscribe to sidecar lifecycle events and refresh local info once.
 * It deliberately never activates a local node connection by itself.
 */
export function initSidecarBridge(): () => void {
  if (!desktop.isTauri) return () => {};
  void refreshSidecarConnection();
  let unlisten: (() => void) | null = null;
  let disposed = false;
  void desktop
    .onSidecarStatus((info) => {
      if (disposed) return;
      applyInfo(info);
      if (info.status === "ready") void refreshSidecarConnection();
    })
    .then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    })
    .catch(() => {});
  return () => {
    disposed = true;
    unlisten?.();
  };
}

/** Local management context from verified sidecar info, when available. */
export function localManagementContext(
  info: SidecarInfo | null = state.info,
): { origin: string; manageToken: string } | null {
  if (!info || info.status !== "ready" || !info.origin) return null;
  const manageToken =
    info.manage_token?.trim() ||
    (info.token_kind === "bootstrap" ? info.token?.trim() : "") ||
    "";
  if (!manageToken) return null;
  return { origin: info.origin, manageToken };
}
