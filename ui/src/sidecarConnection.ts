/**
 * Tauri sidecar auto-connect state. Keeps the "this computer" path automatic
 * (no Server required) and exposes failures/retry to the connection UI.
 */
import * as desktop from "./desktopBridge.ts";
import { transport } from "./transport.ts";
import type { SidecarInfo } from "./desktopBridge.ts";

export interface SidecarConnectionState {
  phase: "idle" | "connecting" | "ready" | "bootstrap" | "failed";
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

// Concurrent auto-connect, sidecar `ready` and button clicks must never run
// overlapping `configureNode` calls; every caller shares the same attempt.
let inflight: Promise<void> | null = null;

async function runSyncSidecarConnection(): Promise<void> {
  if (!desktop.isTauri) return;
  update({ phase: "connecting", error: null });
  const info = await desktop.sidecarInfo();
  if (!info) {
    update({ phase: "failed", info: null, error: "无法读取本机 sidecar 状态" });
    return;
  }
  update({ info });
  if (info.status === "failed" || info.status === "already_running") {
    update({
      phase: "failed",
      error: info.error || "本机 sidecar 启动失败",
    });
    return;
  }
  if (info.status !== "ready" || !info.origin || !info.token) {
    update({
      phase: "failed",
      error: info.error || "本机 sidecar 尚未就绪",
    });
    return;
  }
  const current = transport.getConnection();
  const same =
    current &&
    current.local &&
    current.origin === info.origin &&
    current.token === info.token &&
    current.tokenKind === (info.token_kind === "bootstrap" ? "bootstrap" : "api");
  if (same) {
    update({
      phase: info.token_kind === "bootstrap" ? "bootstrap" : "ready",
      error: null,
    });
    return;
  }
  try {
    await transport.configureNode({
      origin: info.origin,
      token: info.token,
      tokenKind: info.token_kind === "bootstrap" ? "bootstrap" : "api",
      harnessId: info.harness_id,
      protocolVersion: info.protocol_version,
      label: "这台电脑",
      local: true,
      source: "sidecar",
      manageToken: info.manage_token ?? null,
      skipMetaVerify: info.token_kind === "bootstrap",
    });
    update({
      phase: info.token_kind === "bootstrap" ? "bootstrap" : "ready",
      error: null,
    });
  } catch (error) {
    update({
      phase: "failed",
      error: `本机 sidecar 身份校验失败：${describeError(error)}`,
    });
  }
}

export function syncSidecarConnection(): Promise<void> {
  if (!desktop.isTauri) return Promise.resolve();
  if (inflight) return inflight;
  const task = runSyncSidecarConnection().finally(() => {
    if (inflight === task) inflight = null;
  });
  inflight = task;
  return task;
}

export function restartSidecarAndConnect(): Promise<void> {
  if (!desktop.isTauri) return Promise.resolve();
  const previous = inflight;
  const task = (async () => {
    if (previous) await previous.catch(() => {});
    update({ phase: "connecting", error: null });
    try {
      const info = await desktop.restartSidecar();
      if (info) update({ info });
    } catch (error) {
      update({ phase: "failed", error: describeError(error) });
      return;
    }
    await runSyncSidecarConnection();
  })().finally(() => {
    if (inflight === task) inflight = null;
  });
  inflight = task;
  return task;
}

export function initSidecarBridge(): () => void {
  if (!desktop.isTauri) return () => {};
  void syncSidecarConnection();
  let unlisten: (() => void) | null = null;
  let disposed = false;
  void desktop
    .onSidecarStatus((info) => {
      if (disposed) return;
      update({ info });
      if (info.status === "ready") {
        void syncSidecarConnection();
      } else if (info.status === "failed" || info.status === "already_running") {
        update({
          phase: "failed",
          error: info.error || "本机 sidecar 启动失败",
        });
      } else if (info.status === "starting") {
        update({ phase: "connecting", error: null });
      }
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
