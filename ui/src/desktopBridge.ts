/**
 * Tauri desktop bridge: only local OS/window/sidecar/secure-storage functions.
 * No business chat/app method goes through IPC anymore; those use HTTP to the
 * selected Harness node.
 */
import { invoke } from "@tauri-apps/api/core";

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export interface SidecarInfo {
  origin: string;
  port: number;
  token: string;
  token_kind: "api" | "bootstrap";
  harness_id: string;
  protocol_version: number;
  manage_token?: string | null;
  status?:
    | "ready"
    | "starting"
    | "failed"
    | "already_running"
    | "restarting"
    | "stopped";
  error?: string | null;
}

export interface ScreenshotShortcutState {
  shortcut: string;
}

export interface CuaPreviewPointer {
  sequence: number;
  startedAt: number;
  reducedMotion: boolean;
  fromX: number;
  fromY: number;
  x: number;
  y: number;
  toX: number;
  toY: number;
  travelMs: number;
  dragMs: number;
  clicks: number;
  holdMs: number;
  sourceWidth: number;
  sourceHeight: number;
}

export interface CuaPreviewView {
  id: string;
  taskId: number;
  appName: string;
  title: string;
  width: number;
  height: number;
  state: "starting" | "live" | "error" | string;
  reason?: string | null;
  revision: number;
  pointer?: CuaPreviewPointer | null;
}

/** Private native preview frame URL; only short-lived preview ids leave Tauri. */
export function cuaPreviewFrameUrl(id: string, revision: number): string {
  const base =
    typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent)
      ? `http://cua-preview.localhost/${encodeURIComponent(id)}`
      : `cua-preview://localhost/${encodeURIComponent(id)}`;
  return `${base}?v=${revision}`;
}

export async function cuaPreviewList(): Promise<CuaPreviewView[]> {
  if (!isTauri) return [];
  try {
    return await invoke<CuaPreviewView[]>("cua_preview_list");
  } catch {
    return [];
  }
}

export async function cuaPreviewClose(id: string): Promise<boolean> {
  if (!isTauri) return false;
  try {
    return await invoke<boolean>("cua_preview_close", { id });
  } catch {
    return false;
  }
}

export async function cuaPreviewRetry(id: string): Promise<void> {
  if (!isTauri) return;
  await invoke("cua_preview_retry", { id });
}

export async function cuaPreviewSetVisible(
  id: string,
  visible: boolean,
): Promise<void> {
  if (!isTauri) return;
  await invoke("cua_preview_set_visible", { id, visible });
}

export async function cuaPreviewSetSize(
  id: string,
  maxEdge: number,
): Promise<void> {
  if (!isTauri) return;
  await invoke("cua_preview_set_size", { id, maxEdge });
}

export async function onCuaPreviews(
  listener: (previews: CuaPreviewView[]) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  try {
    const { listen } = await import("@tauri-apps/api/event");
    return await listen<CuaPreviewView[]>("cua-preview-updated", (event) => {
      if (Array.isArray(event.payload)) listener(event.payload);
    });
  } catch {
    return () => {};
  }
}

function requireTauri(): void {
  if (!isTauri) {
    throw new Error("此功能仅在桌面应用中可用");
  }
}

export async function readLocalFile(
  path: string,
): Promise<{ name: string; data: string }> {
  requireTauri();
  return invoke("chat_read_file", { path });
}

export async function statLocalFile(
  path: string,
): Promise<{ name: string; size: number }> {
  requireTauri();
  return invoke("chat_stat_file", { path });
}

/** Native file picker so audio/video keep an OS path instead of a 0-byte WebView2 File. */
export async function pickLocalFiles(): Promise<string[]> {
  requireTauri();
  const { open } = await import("@tauri-apps/plugin-dialog");
  const selected = await open({ multiple: true, directory: false });
  if (selected == null) return [];
  return Array.isArray(selected) ? selected : [selected];
}

export async function openExternalUrl(url: string): Promise<void> {
  requireTauri();
  await invoke("chat_open_url", { url });
}

export async function openLocalPath(path: string): Promise<void> {
  requireTauri();
  await invoke("desktop_open_path", { path });
}

/** Write in-memory preview bytes to a temp file and open with the OS handler. */
export async function openTempFile(name: string, data: Uint8Array): Promise<void> {
  requireTauri();
  await invoke("desktop_open_bytes", { name, data: u8ToBase64(data) });
}

function u8ToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    const slice = bytes.subarray(offset, offset + chunk);
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

export async function revealLocalPath(path: string): Promise<void> {
  requireTauri();
  await invoke("desktop_reveal_path", { path });
}

export async function openLocalDirectory(path: string): Promise<void> {
  requireTauri();
  await invoke("desktop_open_directory", { path });
}

export async function getAutostart(): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("chat_autostart_enabled");
}

export async function setAutostart(enabled: boolean): Promise<boolean> {
  requireTauri();
  return invoke<boolean>("chat_set_autostart", { enabled });
}

export async function getScreenshotShortcut(): Promise<string | null> {
  if (!isTauri) return null;
  try {
    return await invoke<string>("get_screenshot_shortcut");
  } catch {
    return null;
  }
}

export async function setScreenshotShortcut(shortcut: string): Promise<string> {
  requireTauri();
  return invoke<string>("set_screenshot_shortcut", { shortcut });
}

export async function suspendScreenshotShortcut(): Promise<void> {
  if (!isTauri) return;
  await invoke("suspend_screenshot_shortcut");
}

export async function resumeScreenshotShortcut(): Promise<void> {
  if (!isTauri) return;
  await invoke("resume_screenshot_shortcut");
}

export async function startScreenshot(): Promise<void> {
  requireTauri();
  await invoke("start_screenshot");
}

export interface DictationClip {
  pcmBase64: string;
  sampleRate: number;
}

/** Open the OS microphone in the GUI process. The webview never sees the stream. */
export async function dictationStart(): Promise<void> {
  requireTauri();
  await invoke("dictation_start");
}

export async function dictationTake(): Promise<DictationClip> {
  requireTauri();
  return invoke<DictationClip>("dictation_take");
}

export async function dictationStop(): Promise<DictationClip> {
  requireTauri();
  return invoke<DictationClip>("dictation_stop");
}

export async function dictationCancel(): Promise<void> {
  if (!isTauri) return;
  try {
    await invoke("dictation_cancel");
  } catch {
    // no session
  }
}

/**
 * Play a mili-tts WAV clip through the OS output device in the GUI process.
 * Resolves to false when the system slept or locked since `interrupts` was read.
 */
export async function ttsPlayWav(bytes: Uint8Array, interrupts?: number | null): Promise<boolean> {
  requireTauri();
  const started = await invoke<boolean | null>("tts_play", {
    data: u8ToBase64(bytes),
    interrupts: interrupts ?? null,
  });
  return started !== false;
}

/** Count of system sleep, wake and screen-lock interruptions so far. */
export async function ttsInterrupts(): Promise<number | null> {
  if (!isTauri) return null;
  try {
    const count = await invoke<number>("tts_interrupts");
    return typeof count === "number" ? count : null;
  } catch {
    return null;
  }
}

export async function onTtsInterrupted(listener: (count: number) => void): Promise<() => void> {
  if (!isTauri) return () => {};
  try {
    const { listen } = await import("@tauri-apps/api/event");
    return await listen<number>("tts-interrupted", (event) => {
      if (typeof event.payload === "number") listener(event.payload);
    });
  } catch {
    return () => {};
  }
}

/** Append a later sentence onto the clip already playing. */
export async function ttsEnqueueWav(bytes: Uint8Array): Promise<void> {
  requireTauri();
  await invoke("tts_enqueue", { data: u8ToBase64(bytes) });
}

export async function ttsFinish(): Promise<void> {
  if (!isTauri) return;
  try {
    await invoke("tts_finish");
  } catch {
    // no session
  }
}

export async function ttsStop(): Promise<void> {
  if (!isTauri) return;
  try {
    await invoke("tts_stop");
  } catch {
    // no session
  }
}

export async function windowChrome(): Promise<{
  radius: number;
  squareWhenMaximized: boolean;
  nativeCaptionButtons: boolean;
}> {
  requireTauri();
  return invoke("window_chrome");
}

export async function sidecarInfo(): Promise<SidecarInfo | null> {
  if (!isTauri) return null;
  try {
    return await invoke<SidecarInfo>("sidecar_info");
  } catch {
    return null;
  }
}

export async function restartSidecar(): Promise<SidecarInfo | null> {
  if (!isTauri) return null;
  return invoke<SidecarInfo>("sidecar_restart");
}

export async function prefGet(key: string): Promise<string | null> {
  if (!isTauri) return null;
  try {
    return await invoke<string | null>("desktop_pref_get", { key });
  } catch {
    return null;
  }
}

export async function prefSet(key: string, value: string): Promise<void> {
  if (!isTauri) return;
  await invoke("desktop_pref_set", { key, value });
}

export interface ServerUrlPrefRead {
  status: "found" | "unset" | "missing" | "read_error" | "corrupt";
  value: string | null;
  errorCode?: string | null;
}

/** Strict read for the login-related `server_url` preference. */
export async function serverUrlPrefGet(): Promise<ServerUrlPrefRead> {
  if (!isTauri) return { status: "unset", value: null, errorCode: null };
  return invoke<ServerUrlPrefRead>("desktop_server_url_pref_get");
}

export async function secureStoreGet(key: string): Promise<string | null> {
  if (!isTauri) return null;
  // Errors propagate so callers can distinguish "not found" from cancellation,
  // denial, a locked keychain or backend failure.
  return invoke<string | null>("secure_store_get", { key });
}

export async function secureStoreSet(key: string, value: string): Promise<void> {
  requireTauri();
  await invoke("secure_store_set", { key, value });
}

export async function secureStoreDelete(key: string): Promise<void> {
  if (!isTauri) return;
  await invoke("secure_store_delete", { key });
}

export async function sessionDiagLog(
  event: Record<string, string | number | boolean | null>,
): Promise<void> {
  if (!isTauri) return;
  await invoke("session_diag_log", { event });
}

export interface LanCandidate {
  id: string;
  name: string;
  version: string;
  origin: string;
}

export interface LanVerifyResult {
  ok: boolean;
  kind: string;
  message: string;
  /** PEM chain captured from the peer on a certificate failure (for pinning). */
  certificatePem?: string | null;
}

export interface LanProbeResult {
  ok: boolean;
  status: number;
  body: string;
  kind: string;
  message: string;
}

export async function lanDiscover(): Promise<LanCandidate[]> {
  if (!isTauri) return [];
  try {
    return await invoke<LanCandidate[]>("lan_discover");
  } catch {
    return [];
  }
}

export async function lanVerify(
  origin: string,
  caPem?: string | null,
): Promise<LanVerifyResult> {
  if (!isTauri) {
    return { ok: false, kind: "unsupported", message: "Web 不执行局域网扫描" };
  }
  return invoke<LanVerifyResult>("lan_verify", {
    origin,
    caPem: caPem?.trim() || null,
  });
}

let lanRelaySocketOrigin: Promise<string | null> | null = null;

/**
 * Loopback HTTP relay origin that applies pinned LAN certificates in Rust.
 * Only origins present in `lan_trusted` are forwarded by the relay.
 */
export function lanRelayOrigin(): Promise<string | null> {
  if (!isTauri) return Promise.resolve(null);
  if (!lanRelaySocketOrigin) {
    lanRelaySocketOrigin = invoke<string>("lan_relay_origin")
      .then((origin) => origin?.trim() || null)
      .catch(() => {
        lanRelaySocketOrigin = null;
        return null;
      });
  }
  return lanRelaySocketOrigin;
}

/**
 * Probe `GET /api/meta` from the Rust side so a pinned self-signed LAN
 * certificate can be used even when the WebView does not trust it globally.
 */
export async function lanProbe(
  origin: string,
  token: string,
  caPem?: string | null,
): Promise<LanProbeResult> {
  if (!isTauri) {
    return {
      ok: false,
      status: 0,
      body: "",
      kind: "unsupported",
      message: "Web 不执行局域网探测",
    };
  }
  return invoke<LanProbeResult>("lan_probe", {
    origin,
    token,
    caPem: caPem?.trim() || null,
  });
}


export interface AppProxyCreateInput {
  nodeId: string;
  generation: number;
  instanceId: string;
  launchSeq: number;
  appKey: string;
  nodeBase: string;
  uiType?: string | null;
}

export interface AppProxyInfo {
  handle: string;
  launchUrl: string;
}

export interface AppProxyReleaseInput {
  handle?: string | null;
  nodeId?: string | null;
  generation?: number | null;
  instanceId?: string | null;
  launchSeq?: number | null;
}

export interface AppProxyStatusEvent {
  handle: string;
  nodeId: string;
  generation: number;
  instanceId: string;
  launchSeq: number;
  phase: "establishing" | "loading" | "loaded" | "failed";
  sessionId?: string | null;
  errorCode?: string | null;
  httpStatus?: number | null;
}

/** Create a per-instance loopback app proxy for a remote desktop connection. */
export async function appProxyCreate(
  input: AppProxyCreateInput,
): Promise<AppProxyInfo> {
  requireTauri();
  return invoke<AppProxyInfo>("app_proxy_create", { request: input });
}

export async function appProxyRelease(
  input: AppProxyReleaseInput,
): Promise<boolean> {
  if (!isTauri) return false;
  return invoke<boolean>("app_proxy_release", { request: input });
}

export async function appProxyClear(
  generation?: number | null,
  nodeId?: string | null,
): Promise<number> {
  if (!isTauri) return 0;
  return invoke<number>("app_proxy_clear", {
    generation: generation ?? null,
    nodeId: nodeId ?? null,
  });
}

export async function onAppProxyStatus(
  listener: (status: AppProxyStatusEvent) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  try {
    const { listen } = await import("@tauri-apps/api/event");
    return await listen<AppProxyStatusEvent>("app-proxy-status", (event) => {
      if (event.payload) listener(event.payload);
    });
  } catch {
    return () => {};
  }
}

export async function onSidecarStatus(
  listener: (info: SidecarInfo) => void,
): Promise<() => void> {
  if (!isTauri) return () => {};
  try {
    const { listen } = await import("@tauri-apps/api/event");
    return await listen<SidecarInfo>("sidecar-status", (event) => {
      if (event.payload) listener(event.payload);
    });
  } catch {
    return () => {};
  }
}
