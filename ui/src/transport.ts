import type {
  AppExportBytes,
  AppExportResult,
  AppListPayload,
  AppMessageRecord,
  AppOpenRecord,
  AppSummary,
  AppearanceInput,
  AttachmentInput,
  ArchiveListing,
  ChatEvent,
  EnvStatus,
  HistoryPayload,
  KbPage,
  NewTaskPayload,
  TaskListPayload,
  McpServerInput,
  Meta,
  PlanModeState,
  ProviderInput,
  ProviderModel,
  ProvidersPayload,
  QuestionAnswer,
  ScheduleRecord,
  SettingsInput,
  SettingsView,
  TaskPreviewPayload,
  TaskPreviewTurnPayload,
  WorkerModelRef,
  WorkspaceEntry,
  WorkspaceMention,
} from "./types";
import {
  addConnectionListener,
  deriveCapabilities,
  detectShell,
  getConnection,
  getConnectionGeneration,
  isNodeConfigured,
  managementTokenForActive,
  normalizeNodeOrigin,
  normalizeTrustedNodeOrigin,
  setNodeConnection,
  type NodeConnection,
  type ShellCapabilities,
} from "./connection.ts";
import {
  HarnessError,
  clearRelayAccess,
  encodeAttachmentQuery,
  ensureRelayAccess,
  nodeFetch,
  requestJson,
  subscribeHarnessEvents,
  validateAppListPayload,
  validateChatMetaPayload,
  validateHistoryPayload,
  type RelayAccessBinding,
  type SseStatus,
  type SubscribeSseOptions,
} from "./harnessClient.ts";
import { parseNewTaskPayload, parseTaskListPayload } from "./lib/taskList.ts";
import {
  diagRequest,
  jsonTopType,
  utf8ByteLength,
  type DiagJsonTopType,
  type DiagReadResult,
} from "./sessionDiagnostics.ts";
import {
  attachmentBytes as loadAttachmentBytes,
  getAttachmentUrl,
  legacyAttachmentUrl,
} from "./attachments.ts";
import { osFilePath } from "./lib/localAttachment.ts";
import { isStreamMediaFile } from "./preview.ts";
import {
  assignTabBlob,
  blobForTab,
  openPlaceholderTab,
  type TabFileSource,
} from "./lib/openInTab.ts";
import { normalizeLinkOpen } from "./lib/linkOpen.ts";
import * as desktop from "./desktopBridge.ts";
import type {
  NodeKeyCreateResponse,
  NodeKeyListResponse,
  NodeKeyResponse,
  NodeLanStatus,
  NodeRelayStatus,
  NodeStatusResponse,
  NodeTestServerResponse,
  RelayPolicyView,
  RelaySession,
  RelaySessionRenewal,
} from "./serverClient.ts";

const isTauri = desktop.isTauri;

const BROWSER_APP_KEY = "release:browser";

type OpenAppHandler = (key: string) => Promise<void> | void;
let openAppHandler: OpenAppHandler | null = null;

/** Host UI registers this so in-app link opens can surface the Browser pane. */
export function setOpenAppHandler(handler: OpenAppHandler | null): void {
  openAppHandler = handler;
}

// Connection attempts carry a version. Switching mode, retrying, changing
// account/URL or logging out invalidates every older in-flight probe, so a
// delayed response can never overwrite the user's newer selection.
let attemptSequence = 0;
let currentAttempt = 0;
const activeAttemptControllers = new Map<number, AbortController>();

function staleAttemptError(): HarnessError {
  return new HarnessError("连接选择已变更，旧尝试已取消", {
    code: "stale_connection",
    stale: true,
    aborted: true,
  });
}

export function invalidateConnectionAttempts(): void {
  currentAttempt = ++attemptSequence;
  for (const controller of activeAttemptControllers.values()) {
    try {
      controller.abort();
    } catch {
      // ignore
    }
  }
  activeAttemptControllers.clear();
}

export function currentConnectionAttempt(): number {
  return currentAttempt;
}

export function isConnectionAttemptCurrent(attempt: number): boolean {
  return attempt === currentAttempt;
}

function beginConnectionAttempt(): { id: number; controller: AbortController } {
  const id = ++attemptSequence;
  currentAttempt = id;
  for (const controller of activeAttemptControllers.values()) {
    try {
      controller.abort();
    } catch {
      // ignore
    }
  }
  activeAttemptControllers.clear();
  const controller = new AbortController();
  activeAttemptControllers.set(id, controller);
  return { id, controller };
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(binary);
}

export function base64ToBytes(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

/** Read picked files into the JSON-safe payload both shells accept. */
export async function toAttachmentInputs(files: File[]): Promise<AttachmentInput[]> {
  return Promise.all(
    files.map(async (file) => {
      if (isStreamMediaFile(file)) {
        const path = osFilePath(file);
        if (!path) {
          throw new Error(`Missing local path for ${file.name}`);
        }
        return { name: file.name, data: "", path };
      }
      return {
        name: file.name,
        data: bytesToBase64(new Uint8Array(await file.arrayBuffer())),
      };
    }),
  );
}

/** Base64 bytes for a shell-selected zip/app package file. */
export async function fileToBase64(file: File): Promise<string> {
  return bytesToBase64(new Uint8Array(await file.arrayBuffer()));
}

function downloadBase64Zip(fileName: string, data: string): void {
  if (typeof document === "undefined") return;
  const bytes = base64ToBytes(data);
  const blob = new Blob([bytes], { type: "application/zip" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = fileName || "app.zip";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export interface ConfigureNodeInput {
  origin: string;
  token: string;
  tokenKind?: "api" | "bootstrap" | "open";
  harnessId?: string;
  protocolVersion?: number;
  capabilities?: Record<string, boolean>;
  label?: string;
  local?: boolean;
  source?: NodeConnection["source"];
  manageToken?: string | null;
  /** Skip /api/meta verification (used for a local bootstrap handshake only). */
  skipMetaVerify?: boolean;
  /** Pinned self-signed certificate PEM for a LAN origin (desktop only). */
  trustedCa?: string | null;
  /** Key id bound to a Server relay access session (never in URLs). */
  keyId?: string | null;
  /** Server API base used only for short-lived relay access tickets. */
  relayApiBase?: string | null;
  /** Mark a connection established from an account-claimed device key. */
  accountBound?: boolean;
  /** Upper bound for async identity verification. */
  timeoutMs?: number;
}

export interface NodeMetaResult {
  harness_id: string;
  protocol_version: number;
  capabilities: Record<string, boolean>;
  [key: string]: unknown;
}

function metaError(
  status: number,
  text: string,
  payload: unknown,
): HarnessError {
  if (payload && typeof payload === "object" && !Array.isArray(payload)) {
    const record = payload as Record<string, unknown>;
    const message =
      typeof record.message === "string"
        ? record.message
        : typeof record.error === "string"
          ? record.error
          : `HTTP ${status}`;
    return new HarnessError(message, {
      status,
      code:
        typeof record.code === "string"
          ? record.code
          : `http_${status}`,
    });
  }
  return new HarnessError(text.trim() || `HTTP ${status}`, {
    status,
    code: `http_${status}`,
  });
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

/**
 * Unified Web/desktop response validation for `GET /api/meta`. Keeps auth
 * errors separate from successful-response shape/content failures.
 */
export function validateMetaPayload(
  payload: unknown,
  metaUrl: string,
  options: { status?: number; expectedHarnessId?: string | null } = {},
): {
  meta: NodeMetaResult;
  metaUrl: string;
} {
  const status = options.status ?? 200;
  if (!isRecord(payload)) {
    throw new HarnessError("节点 meta 响应不是 JSON 对象", {
      status,
      code: "invalid_meta",
    });
  }
  if (typeof payload.harness_id !== "string" || !payload.harness_id) {
    throw new HarnessError("节点 meta 响应缺少 harness_id", {
      status,
      code: "invalid_meta",
    });
  }
  if (
    typeof payload.protocol_version !== "number" ||
    !Number.isFinite(payload.protocol_version)
  ) {
    throw new HarnessError("节点 meta 响应缺少 protocol_version", {
      status,
      code: "invalid_meta",
    });
  }
  if (!isRecord(payload.capabilities)) {
    throw new HarnessError("节点 meta 响应缺少 capabilities 对象", {
      status,
      code: "invalid_meta",
    });
  }
  for (const [name, value] of Object.entries(payload.capabilities)) {
    if (typeof value !== "boolean") {
      throw new HarnessError(`节点 meta 响应的 capabilities.${name} 无效`, {
        status,
        code: "invalid_meta",
      });
    }
  }
  if (payload.protocol_version !== 1) {
    throw new HarnessError(
      `节点协议版本不兼容：需要 1，节点返回 ${String(payload.protocol_version)}`,
      { status, code: "protocol_mismatch" },
    );
  }
  if (
    options.expectedHarnessId &&
    payload.harness_id !== options.expectedHarnessId
  ) {
    throw new HarnessError(
      "节点身份不匹配：meta 的 harness_id 与所选节点不一致",
      { status, code: "identity_mismatch" },
    );
  }
  return {
    meta: payload as unknown as NodeMetaResult,
    metaUrl,
  };
}

interface MetaReadDiag {
  status: number | null;
  readResult: DiagReadResult;
  bytes: number | null;
  jsonTop: DiagJsonTopType | null;
  endReason: string;
}

function diagMetaProbe(started: number, info: MetaReadDiag): void {
  diagRequest("node-probe", {
    api: "node_meta_probe",
    status: info.status,
    durationMs: Math.max(0, Date.now() - started),
    readResult: info.readResult,
    bytes: info.bytes,
    jsonTop: info.jsonTop,
    endReason: info.endReason,
  });
}

function parseMetaText(
  text: string,
  metaUrl: string,
  status: number,
  expectedHarnessId?: string | null,
): { meta: NodeMetaResult; metaUrl: string } {
  if (!text.trim()) {
    throw new HarnessError("节点 meta 响应为空", {
      status,
      code: "empty_response",
    });
  }
  let payload: unknown;
  try {
    payload = JSON.parse(text);
  } catch {
    throw new HarnessError("节点 meta 响应不是有效 JSON", {
      status,
      code: "invalid_json",
    });
  }
  return validateMetaPayload(payload, metaUrl, { status, expectedHarnessId });
}

/**
 * Verify a node's identity before selecting it. The key is only sent to the
 * supplied origin; non-2xx auth errors stay auth errors (never network).
 * When a pinned LAN certificate is supplied on desktop, the probe runs in Rust
 * so the pinned CA is honored before any key is remembered.
 */
export async function probeNodeMeta(
  origin: string,
  token: string,
  signal?: AbortSignal,
  trustedCa?: string | null,
  relayBinding?: RelayAccessBinding | null,
  expectedHarnessId?: string | null,
): Promise<{ meta: NodeMetaResult; metaUrl: string }> {
  const started = Date.now();
  const info: MetaReadDiag = {
    status: null,
    readResult: "skipped",
    bytes: null,
    jsonTop: null,
    endReason: "network_error",
  };
  const failReason = (error: unknown): string => {
    if (!(error instanceof HarnessError)) return "client_error";
    switch (error.code) {
      case "aborted":
        return "aborted";
      case "response_read_failed":
        return "read_error";
      case "empty_response":
        return "empty_response";
      case "invalid_json":
        return "invalid_json";
      case "invalid_meta":
        return "invalid_meta";
      case "protocol_mismatch":
        return "protocol_mismatch";
      case "identity_mismatch":
        return "identity_mismatch";
      case "tls_certificate":
        return "tls_certificate";
      default:
        return error.network ? "network_error" : "client_error";
    }
  };
  if (signal?.aborted) {
    info.endReason = "aborted";
    diagMetaProbe(started, info);
    throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
  }
  try {
    let normalized: string;
    const trusted = normalizeTrustedNodeOrigin(origin);
    if (relayBinding || trusted) {
      if (!trusted) {
        info.endReason = "untrusted_origin";
        throw new HarnessError("节点地址不在受信任的部署范围内", {
          code: "untrusted_origin",
        });
      }
      normalized = trusted;
    } else {
      normalized = normalizeNodeOrigin(origin);
    }
    const url = `${normalized}/api/meta`;
    let relayAccess: string | null = null;
    if (relayBinding) {
      relayAccess = await ensureRelayAccess(relayBinding);
    }
    if (desktop.isTauri && trustedCa?.trim()) {
      if (signal?.aborted) {
        info.endReason = "aborted";
        throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
      }
      let result;
      try {
        result = await desktop.lanProbe(normalized, token, trustedCa);
      } catch (failure) {
        info.endReason = "network_error";
        const detail = failure instanceof Error ? failure.message : String(failure);
        throw new HarnessError(`无法连接到节点：${detail}`, {
          code: "network_error",
          network: true,
        });
      }
      if (signal?.aborted) {
        info.endReason = "aborted";
        throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
      }
      if (result.status === 0) {
        const certificate = result.kind === "certificate";
        info.endReason = certificate ? "tls_certificate" : "network_error";
        throw new HarnessError(
          certificate
            ? `节点 TLS 证书不受信任：${result.message}`
            : `无法连接到节点：${result.message}`,
          {
            code: certificate ? "tls_certificate" : "network_error",
            network: !certificate,
          },
        );
      }
      info.status = result.status;
      if (result.kind === "read_failed") {
        info.readResult = "error";
        info.endReason = "read_error";
        throw new HarnessError(`读取节点 meta 响应失败：${result.message}`, {
          status: result.status,
          code: "response_read_failed",
          network: true,
        });
      }
      info.readResult = "ok";
      info.bytes = utf8ByteLength(result.body);
      info.jsonTop = jsonTopType(result.body);
      if (!result.ok) {
        info.endReason = "http_error";
        let payload: unknown = null;
        try {
          payload = result.body ? JSON.parse(result.body) : null;
        } catch {
          payload = null;
        }
        throw metaError(result.status, result.body, payload);
      }
      try {
        const validated = parseMetaText(
          result.body,
          url,
          result.status,
          expectedHarnessId,
        );
        info.endReason = "ok";
        return validated;
      } catch (failure) {
        info.endReason = failReason(failure);
        throw failure;
      }
    }
    let response: Response;
    try {
      response = await fetch(url, {
        method: "GET",
        headers: {
          Accept: "application/json",
          Authorization: `Bearer ${token}`,
          ...(relayAccess ? { "X-Xgrass-Relay-Access": relayAccess } : {}),
        },
        credentials: "omit",
        redirect: "error",
        signal,
      });
    } catch (failure) {
      if (signal?.aborted) {
        info.endReason = "aborted";
        throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
      }
      info.endReason = "network_error";
      const detail = failure instanceof Error ? failure.message : String(failure);
      throw new HarnessError(`无法连接到节点：${detail}`, {
        code: "network_error",
        network: true,
      });
    }
    info.status = response.status;
    let text: string;
    try {
      text = await response.text();
    } catch (failure) {
      info.readResult = "error";
      if (signal?.aborted) {
        info.endReason = "aborted";
        throw new HarnessError("请求已取消", { code: "aborted", aborted: true });
      }
      info.endReason = "read_error";
      const detail = failure instanceof Error ? failure.message : String(failure);
      throw new HarnessError(`读取节点 meta 响应失败：${detail}`, {
        status: response.status,
        code: "response_read_failed",
        network: true,
      });
    }
    info.readResult = "ok";
    info.bytes = utf8ByteLength(text);
    info.jsonTop = jsonTopType(text);
    if (!response.ok) {
      info.endReason = "http_error";
      let payload: unknown = null;
      try {
        payload = text ? JSON.parse(text) : null;
      } catch {
        payload = null;
      }
      throw metaError(response.status, text, payload);
    }
    try {
      const validated = parseMetaText(
        text,
        url,
        response.status,
        expectedHarnessId,
      );
      info.endReason = "ok";
      return validated;
    } catch (failure) {
      info.endReason = failReason(failure);
      throw failure;
    }
  } finally {
    diagMetaProbe(started, info);
  }
}

let capabilitiesListeners = new Set<() => void>();
addConnectionListener(() => {
  for (const listener of Array.from(capabilitiesListeners)) {
    try {
      listener();
    } catch {
      // ignore
    }
  }
});

export interface LocalNodeContext {
  /** Verified local sidecar origin. */
  origin: string;
  /** Local-only management token; never sent to a remote chat node. */
  manageToken: string;
}

async function localNodeRequest<T>(
  context: LocalNodeContext,
  path: string,
  options: { method?: string; body?: unknown; timeoutMs?: number } = {},
): Promise<T> {
  const origin = normalizeNodeOrigin(context.origin);
  const token = context.manageToken.trim();
  if (!token) {
    throw new HarnessError("此操作需要本机受限管理凭据", {
      status: 403,
      code: "forbidden",
    });
  }
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), options.timeoutMs ?? 15_000);
  (timeout as unknown as { unref?: () => void }).unref?.();
  const method = options.method ?? (options.body !== undefined ? "POST" : "GET");
  let response: Response;
  try {
    response = await fetch(`${origin}${path}`, {
      method,
      headers: {
        Accept: "application/json",
        Authorization: `Bearer ${token}`,
        ...(options.body !== undefined ? { "content-type": "application/json" } : {}),
      },
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      credentials: "omit",
      redirect: "error",
      signal: controller.signal,
    });
  } catch (error) {
    if (controller.signal.aborted) {
      throw new HarnessError("本机管理请求超时", {
        code: "timeout",
        network: true,
      });
    }
    const detail = error instanceof Error ? error.message : String(error);
    throw new HarnessError(`无法连接本机节点：${detail}`, {
      code: "network_error",
      network: true,
    });
  } finally {
    clearTimeout(timeout);
  }
  let text = "";
  try {
    text = await response.text();
  } catch {
    text = "";
  }
  let payload: unknown = null;
  try {
    payload = text ? JSON.parse(text) : null;
  } catch {
    payload = null;
  }
  if (!response.ok) {
    const record =
      payload && typeof payload === "object"
        ? (payload as Record<string, unknown>)
        : null;
    const message =
      typeof record?.message === "string"
        ? record.message
        : typeof record?.error === "string"
          ? record.error
          : text.trim() || response.statusText || `HTTP ${response.status}`;
    throw new HarnessError(message, {
      status: response.status,
      code:
        typeof record?.code === "string" ? record.code : `http_${response.status}`,
    });
  }
  return payload as T;
}

export interface TransportRequestOptions {
  signal?: AbortSignal;
}


export const transport = {
  kind: isTauri ? "tauri" : "http",
  isTauri,
  isDesktop: isTauri,
  shell: detectShell(),

  // ----------------------------------------------------------- connection

  getConnection(): NodeConnection | null {
    return getConnection();
  },

  getConnectionGeneration(): number {
    return getConnectionGeneration();
  },

  isNodeConfigured(): boolean {
    return isNodeConfigured();
  },

  capabilities(): ShellCapabilities {
    return deriveCapabilities(detectShell(), getConnection());
  },

  subscribeCapabilities(listener: () => void): () => void {
    capabilitiesListeners.add(listener);
    return () => capabilitiesListeners.delete(listener);
  },

  /**
   * Verify the node's `/api/meta` (id/protocol/capabilities) and only then make
   * it the selected node. Switching bumps the generation and cancels old work.
   */
  async configureNode(input: ConfigureNodeInput): Promise<NodeConnection> {
    let origin: string;
    if (input.source === "relay") {
      const trusted = normalizeTrustedNodeOrigin(input.origin);
      if (!trusted) {
        throw new HarnessError("节点地址不在受信任的部署范围内", {
          code: "untrusted_origin",
        });
      }
      origin = trusted;
    } else {
      origin = normalizeNodeOrigin(input.origin);
    }
    const token = input.token.trim();
    const tokenKind = input.tokenKind ?? (token ? "api" : "open");
    if (!token && tokenKind !== "open" && tokenKind !== "bootstrap") {
      throw new HarnessError("需要节点 key 才能连接", { code: "missing_key" });
    }
    const relayBinding: RelayAccessBinding | null =
      input.source === "relay"
        ? {
            origin,
            harnessId: input.harnessId ?? "",
            keyId: input.keyId ?? "",
            relayApiBase: input.relayApiBase,
          }
        : null;
    if (input.source === "relay" && (!relayBinding?.harnessId || !relayBinding.keyId)) {
      throw new HarnessError("relay binding requires harness and key identity", {
        code: "relay_binding_required",
      });
    }
    const attempt = beginConnectionAttempt();
    let timedOut = false;
    const ensureCurrent = () => {
      if (attempt.id !== currentAttempt) {
        throw staleAttemptError();
      }
    };
    const timeoutMs = input.timeoutMs ?? 15_000;
    let timer: ReturnType<typeof setTimeout> | null = null;
    if (timeoutMs > 0) {
      timer = setTimeout(() => {
        if (attempt.id === currentAttempt) {
          timedOut = true;
          attempt.controller.abort();
        }
      }, timeoutMs);
      (timer as unknown as { unref?: () => void }).unref?.();
    }
    try {
      let meta: NodeMetaResult | null = null;
      if (!input.skipMetaVerify && tokenKind !== "bootstrap") {
        const probed = await probeNodeMeta(
          origin,
          token,
          attempt.controller.signal,
          input.trustedCa,
          relayBinding,
          input.harnessId ?? null,
        );
        ensureCurrent();
        meta = probed.meta;
        if (input.harnessId && meta.harness_id !== input.harnessId) {
          throw new HarnessError(
            "节点身份不匹配：meta 的 harness_id 与所选节点不一致",
            { code: "identity_mismatch" },
          );
        }
        if (
          input.protocolVersion !== undefined &&
          meta.protocol_version !== input.protocolVersion
        ) {
          throw new HarnessError("节点协议版本不兼容", {
            code: "protocol_mismatch",
          });
        }
      }
      ensureCurrent();
      const connection: NodeConnection = {
        id: meta?.harness_id ?? input.harnessId ?? origin,
        label: input.label?.trim() || origin,
        origin,
        token,
        tokenKind,
        protocolVersion: meta?.protocol_version ?? input.protocolVersion ?? 1,
        capabilities: meta?.capabilities ?? input.capabilities ?? {},
        local: Boolean(input.local),
        shell: detectShell(),
        manageToken: input.manageToken ?? null,
        source: input.source ?? (input.local ? "sidecar" : "manual"),
        trustedCa: input.trustedCa?.trim() || null,
        keyId: input.keyId?.trim() || null,
        relayApiBase: input.relayApiBase ?? null,
        harnessId: meta?.harness_id ?? input.harnessId ?? null,
        accountBound: Boolean(input.accountBound),
      };
      // Re-check immediately before mutating global state: a delayed probe from
      // an older choice must never replace the newer selection.
      ensureCurrent();
      setNodeConnection(connection, "connect");
      return connection;
    } catch (error) {
      ensureCurrent();
      if (timedOut) {
        throw new HarnessError("连接节点超时", {
          code: "timeout",
          network: true,
        });
      }
      throw error;
    } finally {
      if (timer !== null) clearTimeout(timer);
      if (activeAttemptControllers.get(attempt.id) === attempt.controller) {
        activeAttemptControllers.delete(attempt.id);
      }
    }
  },

  disconnectNode(reason = "disconnect"): void {
    invalidateConnectionAttempts();
    clearRelayAccess(true);
    setNodeConnection(null, reason);
  },

  subscribeConnection(
    listener: (connection: NodeConnection | null) => void,
  ): () => void {
    return addConnectionListener(listener);
  },

  /** Probe a candidate's meta without changing the active connection. */
  probeNodeMeta,

  // ------------------------------------------------------------ chat flow

  async send(
    text: string,
    files: File[] = [],
    mentions: WorkspaceMention[] = [],
    now = false,
    plan = false,
  ): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    const data = await requestJson<{ ok?: boolean; error?: string }>("/api/chat", {
      method: "POST",
      body: { text, attachments, mentions, now, plan },
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Interject a message into the active run instead of waiting for it to stop. */
  async steer(
    text: string,
    files: File[] = [],
    mentions: WorkspaceMention[] = [],
    plan = false,
  ): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    const data = await requestJson<{ ok?: boolean; error?: string }>("/api/steer", {
      method: "POST",
      body: { text, attachments, mentions, plan },
    });
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Read an OS-dropped absolute path into base64 for the webview. */
  async readLocalFile(path: string): Promise<{ name: string; data: string }> {
    if (!isTauri) throw new Error("Local file reads require the desktop app");
    return desktop.readLocalFile(path);
  },

  /** Size and name of an OS-dropped path without reading the bytes. */
  async statLocalFile(path: string): Promise<{ name: string; size: number }> {
    if (!isTauri) throw new Error("Local file reads require the desktop app");
    return desktop.statLocalFile(path);
  },

  /** Desktop file picker that returns OS paths (not WebView2 File stubs). */
  async pickLocalFiles(): Promise<string[]> {
    if (!isTauri) return [];
    return desktop.pickLocalFiles();
  },

  /**
   * Open an `http(s)` link. Default `linkOpen=app` creates a new Browser tab;
   * `external` uses the OS browser (desktop) or a new window (web).
   */
  async openUrl(url: string): Promise<void> {
    let parsed: URL;
    try {
      parsed = new URL(url);
    } catch {
      throw new Error("链接无效");
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      throw new Error("只支持 http 和 https 链接");
    }
    let opened: { mode?: string; url?: string; appKey?: string } | null = null;
    try {
      opened = await requestJson<{
        mode?: string;
        url?: string;
        appKey?: string;
      }>("/api/open-url", {
        method: "POST",
        body: { url: parsed.href },
      });
    } catch {
      opened = null;
    }
    if (opened && normalizeLinkOpen(opened.mode) === "app") {
      const key = opened.appKey?.trim() || BROWSER_APP_KEY;
      if (openAppHandler) await openAppHandler(key);
      return;
    }
    const href = opened?.url || parsed.href;
    if (isTauri) {
      await desktop.openExternalUrl(href);
      return;
    }
    window.open(href, "_blank", "noopener,noreferrer");
  },

  /** Open a local workspace/uploads file with the OS default handler. */
  async openPath(path: string): Promise<void> {
    if (!path) throw new Error("No file path");
    const connection = getConnection();
    if (!isTauri || !connection?.local) {
      throw new Error("只有本机节点可以在本机打开文件");
    }
    await desktop.openLocalPath(path);
  },

  /**
   * Open a presented/attachment file outside the overlay. The desktop app always
   * uses the OS default handler (a local path, or a temp copy of in-memory /
   * remote bytes). The web shell opens a new tab.
   */
  async openInNewTab(source: TabFileSource): Promise<void> {
    if (isTauri) {
      await this.openExternally(source);
      return;
    }
    const tab = openPlaceholderTab();
    if (!tab) {
      throw new HarnessError("浏览器拦截了新标签页", { code: "popup_blocked" });
    }
    try {
      let bytes = source.bytes;
      let text = source.text;
      if (bytes == null && text == null && source.file) {
        bytes = await source.file.arrayBuffer();
      }
      if (bytes == null && text == null && source.path) {
        try {
          bytes = await loadAttachmentBytes(source.path);
        } catch (error) {
          if (source.text == null) throw error;
          text = source.text;
        }
      }
      assignTabBlob(
        tab,
        blobForTab({
          name: source.name,
          mime: source.mime,
          bytes,
          text: bytes == null ? text : undefined,
        }),
      );
    } catch (error) {
      try {
        tab.close();
      } catch {
        // ignore
      }
      throw error;
    }
  },

  async openExternally(source: TabFileSource): Promise<void> {
    if (this.capabilities().openLocalPath && source.path) {
      await this.openPath(source.path);
      return;
    }
    let bytes: Uint8Array;
    if (source.bytes) {
      bytes =
        source.bytes instanceof Uint8Array ? source.bytes : new Uint8Array(source.bytes);
    } else if (source.text != null) {
      bytes = new TextEncoder().encode(source.text);
    } else if (source.file) {
      bytes = new Uint8Array(await source.file.arrayBuffer());
    } else if (source.path) {
      bytes = new Uint8Array(await loadAttachmentBytes(source.path));
    } else {
      throw new Error("没有可打开的内容");
    }
    await desktop.openTempFile(source.name, bytes);
  },

  /** Reveal a local workspace/uploads file in the platform file manager. */
  async revealPath(path: string): Promise<void> {
    if (!path) throw new Error("No file path");
    const connection = getConnection();
    if (!isTauri || !connection?.local) {
      throw new Error("只有本机节点可以在文件管理器中显示文件");
    }
    await desktop.revealLocalPath(path);
  },

  /** A URL the webview can load for an attachment path (cached blob or legacy). */
  attachmentSrc(path: string): string {
    if (!path) return "";
    return getAttachmentUrl(path);
  },

  legacyAttachmentSrc(path: string): string {
    return legacyAttachmentUrl(path);
  },

  /** Read an attachment's bytes with the node Bearer (or legacy same-origin). */
  async attachmentBytes(path: string): Promise<ArrayBuffer> {
    return loadAttachmentBytes(path);
  },

  /** List an archive's directory metadata without fetching its bytes. */
  async archiveList(path: string): Promise<ArchiveListing> {
    return requestJson<ArchiveListing>(
      `/api/attachment/archive?path=${encodeAttachmentQuery(path)}`,
    );
  },

  async abort(): Promise<void> {
    await requestJson("/api/abort", { method: "POST", body: {} });
  },

  /** Submit a background `/compact` job; resolution means accepted, not applied. */
  async compact(): Promise<{ ok: boolean; jobId: string; status: string }> {
    const data = await requestJson<{
      ok?: boolean;
      jobId?: string;
      status?: string;
      error?: string;
    }>("/api/compact", {
      method: "POST",
      body: {},
    });
    if (data && data.ok === false) throw new Error(data.error || "压缩失败");
    return {
      ok: data?.ok !== false,
      jobId: data?.jobId ?? "",
      status: data?.status ?? "queued",
    };
  },

  /** Resolve one pending approval from the composer overlay. */
  async answerApproval(
    requestId: string,
    allowed: boolean,
    always = false,
  ): Promise<void> {
    await requestJson("/api/approval", {
      method: "POST",
      body: { requestId, allowed, always },
    });
  },

  /** Resolve one pending `ask_user_question` card from the composer. */
  async answerQuestion(requestId: string, answers: QuestionAnswer[]): Promise<void> {
    await requestJson("/api/question", {
      method: "POST",
      body: { requestId, answers },
    });
  },

  /** Dismiss the question card; the tool call resumes as a cancellation error. */
  async cancelQuestion(requestId: string): Promise<void> {
    await requestJson("/api/question", {
      method: "POST",
      body: { requestId, cancelled: true },
    });
  },

  /** Switch the composer between Agent and Plan mode. */
  async setMode(active: boolean): Promise<PlanModeState> {
    return requestJson<PlanModeState>("/api/mode", {
      method: "POST",
      body: { active },
    });
  },

  /** Approve or ask for revisions on a submitted plan. */
  async answerPlanReview(
    requestId: string,
    approved: boolean,
    feedback?: string,
  ): Promise<void> {
    await requestJson("/api/plan-review", {
      method: "POST",
      body: { requestId, approved, feedback },
    });
  },

  /** List workspace files/folders for the composer's `@` menu. */
  async workspaceEntries(
    query = "",
    limit = 50,
  ): Promise<WorkspaceEntry[]> {
    const payload = await requestJson<{ entries: WorkspaceEntry[] }>(
      `/api/workspace-entries?q=${encodeURIComponent(query)}&limit=${limit}`,
    );
    return payload.entries ?? [];
  },

  async history(options: TransportRequestOptions = {}): Promise<HistoryPayload> {
    return validateHistoryPayload(
      await requestJson<unknown>("/api/history", { signal: options.signal }),
      { requireSchedules: true },
    );
  },

  /** One older segment before a compact checkpoint. */
  async historyOlder(
    beforeSeq: number,
    options: TransportRequestOptions = {},
  ): Promise<HistoryPayload> {
    return validateHistoryPayload(
      await requestJson<unknown>(`/api/history?beforeSeq=${beforeSeq}`, {
        signal: options.signal,
      }),
      { requireSchedules: false },
    );
  },

  /** Newest-first task cards for the sidebar; independent of history paging. */
  async taskList(
    beforeId?: number | null,
    options: TransportRequestOptions = {},
  ): Promise<TaskListPayload> {
    const query =
      beforeId != null && Number.isFinite(beforeId)
        ? `?beforeId=${encodeURIComponent(String(beforeId))}`
        : "";
    return parseTaskListPayload(
      await requestJson<unknown>(`/api/tasks${query}`, {
        signal: options.signal,
      }),
    );
  },

  /** Create a blank draft task, or return the untouched one that exists. */
  async createTask(title = ""): Promise<NewTaskPayload> {
    const placeholder = title.trim();
    return parseNewTaskPayload(
      await requestJson<unknown>("/api/tasks/new", {
        method: "POST",
        body: placeholder ? { title: placeholder } : {},
      }),
      placeholder,
    );
  },

  /** Metadata plus the child transcript for one dispatched task overlay. */
  async taskPreview(
    taskId: number,
    options: TransportRequestOptions & { view?: "meta" | "full" | "outline" } = {},
  ): Promise<TaskPreviewPayload> {
    const query =
      options.view === "meta"
        ? "?view=meta"
        : options.view === "outline"
          ? "?view=outline"
          : options.view === "full"
            ? "?view=full"
            : "";
    return requestJson<TaskPreviewPayload>(`/api/tasks/${taskId}/preview${query}`, {
      signal: options.signal,
    });
  },

  /** Tool bodies for one collapsed process row, keyed by outline `seq`. */
  async taskPreviewTurn(
    taskId: number,
    seq: number,
    options: TransportRequestOptions = {},
  ): Promise<TaskPreviewTurnPayload> {
    return requestJson<TaskPreviewTurnPayload>(
      `/api/tasks/${taskId}/preview?view=turn&seq=${seq}`,
      { signal: options.signal },
    );
  },

  /** Send a full composer message to one task's sub-agent. */
  async sendTaskMessage(
    taskId: number,
    text: string,
    files: File[] = [],
    mentions: WorkspaceMention[] = [],
    now = false,
    plan = false,
  ): Promise<void> {
    const attachments = await toAttachmentInputs(files);
    const data = await requestJson<{ ok?: boolean; error?: string }>(
      `/api/tasks/${taskId}/message`,
      {
        method: "POST",
        body: { text, attachments, mentions, now, plan },
      },
    );
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Interject several queued messages into one task's live worker at once. */
  async sendTaskMessages(
    taskId: number,
    messages: Array<{
      text: string;
      files: File[];
      mentions: WorkspaceMention[];
      plan: boolean;
    }>,
    now = true,
  ): Promise<void> {
    const payload = await Promise.all(
      messages.map(async (message) => ({
        text: message.text,
        attachments: await toAttachmentInputs(message.files),
        mentions: message.mentions,
        plan: message.plan,
      })),
    );
    const data = await requestJson<{ ok?: boolean; error?: string }>(
      `/api/tasks/${taskId}/message`,
      {
        method: "POST",
        body: { messages: payload, now },
      },
    );
    if (data && data.ok === false) throw new Error(data.error || "发送失败");
  },

  /** Switch one task's worker between Agent and Plan mode. */
  async setTaskMode(taskId: number, active: boolean): Promise<PlanModeState> {
    return requestJson<PlanModeState>(`/api/tasks/${taskId}/mode`, {
      method: "POST",
      body: { active },
    });
  },

  /** Submit a background `/compact` job for one task's child session. */
  async compactTask(
    taskId: number,
  ): Promise<{ ok: boolean; jobId: string; status: string }> {
    const data = await requestJson<{
      ok?: boolean;
      jobId?: string;
      status?: string;
      error?: string;
    }>(`/api/tasks/${taskId}/compact`, {
      method: "POST",
      body: {},
    });
    if (data && data.ok === false) throw new Error(data.error || "压缩失败");
    return {
      ok: data?.ok !== false,
      jobId: data?.jobId ?? "",
      status: data?.status ?? "queued",
    };
  },

  /** One knowledge-base page for the citation reader. */
  async kbPage(input: { docId: string; page: number }): Promise<KbPage> {
    return requestJson<KbPage>(
      `/api/kb/page?docId=${encodeURIComponent(input.docId)}&page=${input.page}`,
    );
  },

  async meta(options: TransportRequestOptions = {}): Promise<Meta> {
    return validateChatMetaPayload(
      await requestJson<unknown>("/api/meta", { signal: options.signal }),
    );
  },

  async schedules(): Promise<{ schedules: ScheduleRecord[] }> {
    return requestJson<{ schedules: ScheduleRecord[] }>("/api/schedules");
  },

  async ttsStatus(): Promise<{
    engine: string;
    engines?: { engine?: string; loaded?: boolean; ready?: boolean }[];
    voice?: string;
    ready?: boolean;
    loaded?: boolean;
    error?: string;
  }> {
    return requestJson("/api/tts");
  },

  async ttsEnsure(input: { catalogId?: string } = {}): Promise<{
    engine?: string;
    voice?: string;
    ready?: boolean;
    loaded?: boolean;
    prepared?: boolean;
    error?: string;
  }> {
    return requestJson("/api/tts/ensure", {
      method: "POST",
      body: input.catalogId ? { catalogId: input.catalogId } : {},
    });
  },

  async ttsSpeak(input: {
    text: string;
    voice?: string;
    play?: boolean;
    stream?: boolean;
  }): Promise<{
    id: string;
    voice: string;
    durationMs: number;
    wavBase64?: string;
    index?: number;
    parts?: number;
    hasMore?: boolean;
  }> {
    return requestJson("/api/tts/speak", {
      method: "POST",
      body: {
        text: input.text,
        voice: input.voice,
        play: input.play ?? true,
        stream: input.stream ?? false,
      },
    });
  },

  async ttsSpeakNext(id: string): Promise<{
    id?: string;
    durationMs?: number;
    wavBase64?: string;
    index?: number;
    parts?: number;
    hasMore?: boolean;
    done?: boolean;
  }> {
    return requestJson("/api/tts/speak/next", {
      method: "POST",
      body: { id },
    });
  },

  async ttsStop(): Promise<{ stopped: boolean }> {
    return requestJson("/api/tts/stop", { method: "POST", body: {} });
  },

  async asrStatus(): Promise<{
    ready?: boolean;
    loaded?: boolean;
    modelId?: string | null;
    family?: string | null;
    error?: string;
  }> {
    return requestJson("/api/asr");
  },

  async asrEnsure(input: { catalogId?: string } = {}): Promise<{
    ready?: boolean;
    loaded?: boolean;
    prepared?: boolean;
    error?: string;
  }> {
    return requestJson("/api/asr/ensure", {
      method: "POST",
      body: input.catalogId ? { catalogId: input.catalogId } : {},
    });
  },

  async asrTranscribe(input: {
    pcmBase64?: string;
    wavBase64?: string;
    sampleRate?: number;
    language?: string;
    textNorm?: string;
  }): Promise<{ text: string; language?: string; durationMs?: number }> {
    return requestJson("/api/asr/transcribe", {
      method: "POST",
      body: input,
    });
  },

  async asrStream(input: {
    pcmBase64?: string;
    wavBase64?: string;
    sampleRate?: number;
    language?: string;
    textNorm?: string;
    reset?: boolean;
    flush?: boolean;
  }): Promise<{
    utterances: string[];
    partial?: string | null;
    speaking?: boolean;
    language?: string;
  }> {
    return requestJson("/api/asr/stream", {
      method: "POST",
      body: input,
    });
  },

  async ttsClip(id: string): Promise<Blob> {
    const response = await nodeFetch(`/api/tts/clips/${encodeURIComponent(id)}`, {
      accept: "audio/wav",
    });
    const buffer = await response.arrayBuffer();
    return new Blob([buffer], { type: "audio/wav" });
  },

  async getSettings(options: TransportRequestOptions = {}): Promise<SettingsView> {
    return requestJson<SettingsView>("/api/settings", { signal: options.signal });
  },

  async applySettings(settings: SettingsInput): Promise<SettingsView> {
    return requestJson<SettingsView>("/api/settings", {
      method: "POST",
      body: settings,
    });
  },

  async checkCua(): Promise<SettingsView["cuaStatus"] | null> {
    try {
      const result = await requestJson<SettingsView["cuaStatus"]>("/api/cua/check", {
        method: "POST",
        body: {},
      });
      return result ?? null;
    } catch (error) {
      if (error instanceof HarnessError && error.status === 404) {
        const settings = await this.getSettings();
        return settings.cuaStatus ?? null;
      }
      throw error;
    }
  },

  async revokeCua(): Promise<SettingsView["cuaStatus"] | null> {
    const result = await requestJson<SettingsView["cuaStatus"]>("/api/cua/revoke", {
      method: "POST",
      body: {},
    });
    return result ?? null;
  },

  async clearBrowserProfile(): Promise<SettingsView | null> {
    return requestJson<SettingsView>("/api/browser-profile/clear", {
      method: "POST",
      body: {},
    });
  },

  async providers(options: TransportRequestOptions = {}): Promise<ProvidersPayload> {
    return requestJson<ProvidersPayload>("/api/providers", {
      signal: options.signal,
    });
  },

  async saveProvider(provider: ProviderInput): Promise<ProvidersPayload> {
    return requestJson<ProvidersPayload>("/api/providers", {
      method: "POST",
      body: provider,
    });
  },

  async deleteProvider(id: string): Promise<ProvidersPayload> {
    return requestJson<ProvidersPayload>(`/api/providers/${encodeURIComponent(id)}`, {
      method: "DELETE",
    });
  },

  async selectModel(provider: string, model: string): Promise<ProvidersPayload> {
    return requestJson<ProvidersPayload>("/api/providers/select", {
      method: "POST",
      body: { provider, model },
    });
  },

  /**
   * Persist the worker-model list. The backend writes SQLite only: checking a
   * route never rebuilds the runtime or interrupts a running task.
   */
  async setWorkerModels(models: WorkerModelRef[]): Promise<ProvidersPayload> {
    return requestJson<ProvidersPayload>("/api/providers/worker-models", {
      method: "POST",
      body: { models },
    });
  },

  /**
   * Stop a live task. `mode: "stop"` cancels immediately (worker composer).
   * Omit `mode` to follow the General interrupt setting (lead task card).
   */
  async interruptSubagent(
    subAgentId: number,
    options?: { mode?: "stop" },
  ): Promise<void> {
    await requestJson(`/api/sub-agents/${subAgentId}/interrupt`, {
      method: "POST",
      body: options?.mode ? { mode: options.mode } : {},
    });
  },

  async saveMcp(server: McpServerInput): Promise<Meta> {
    return requestJson<Meta>("/api/mcp", { method: "POST", body: server });
  },

  async toggleMcp(name: string, enabled: boolean): Promise<Meta> {
    return requestJson<Meta>("/api/mcp/toggle", {
      method: "POST",
      body: { name, enabled },
    });
  },

  async deleteMcp(name: string): Promise<Meta> {
    return requestJson<Meta>(`/api/mcp/${encodeURIComponent(name)}`, {
      method: "DELETE",
    });
  },

  async createSkill(name: string): Promise<Meta> {
    return requestJson<Meta>("/api/skills", { method: "POST", body: { name } });
  },

  async importSkills(input: {
    data?: string;
    markdown?: string;
    fileName?: string;
    source?: string;
  }): Promise<{ imported: string[]; skipped: string[]; meta: Meta }> {
    return requestJson("/api/skills/import", { method: "POST", body: input });
  },

  async toggleSkill(name: string, disabled: boolean): Promise<Meta> {
    return requestJson<Meta>("/api/skills/toggle", {
      method: "POST",
      body: { name, disabled },
    });
  },

  async openSkillsDir(): Promise<{ path: string }> {
    const connection = getConnection();
    if (!isTauri || !connection?.local) {
      throw new Error("只有本机桌面节点可以打开技能目录");
    }
    const settings = await this.getSettings();
    const workdir = settings.workdir.replace(/[\\/]+$/, "");
    const separator = workdir.includes("\\") ? "\\" : "/";
    const path = `${workdir}${separator}.xgrass-chat${separator}skills`;
    await desktop.openLocalDirectory(path);
    return { path };
  },

  /** Which environment variable names hold a non-empty value in the backend. */
  async envStatus(names: string[]): Promise<EnvStatus> {
    if (names.length === 0) return {};
    return requestJson<EnvStatus>("/api/env-status", {
      method: "POST",
      body: { names },
    });
  },

  /** Ask an OpenAI-compatible endpoint for its model list. */
  async listRemoteModels(input: {
    baseUrl: string;
    apiKey?: string;
    providerId?: string;
  }): Promise<ProviderModel[]> {
    const payload = await requestJson<{ models: ProviderModel[] }>("/api/models/list", {
      method: "POST",
      body: input,
    });
    return payload.models ?? [];
  },

  async saveAppearance(appearance: AppearanceInput): Promise<SettingsView> {
    return requestJson<SettingsView>("/api/appearance", {
      method: "POST",
      body: appearance,
    });
  },

  async appsList(options: TransportRequestOptions = {}): Promise<AppListPayload> {
    return validateAppListPayload(
      await requestJson<unknown>("/api/apps", { signal: options.signal }),
    );
  },

  async appsGet(key: string): Promise<AppSummary> {
    return requestJson<AppSummary>("/api/apps/get", {
      method: "POST",
      body: { key },
    });
  },

  async appsStart(key: string): Promise<AppSummary> {
    return requestJson<AppSummary>("/api/apps/start", {
      method: "POST",
      body: { key },
    });
  },

  async appsStop(key: string): Promise<AppSummary> {
    return requestJson<AppSummary>("/api/apps/stop", {
      method: "POST",
      body: { key },
    });
  },

  async appsOpen(key: string): Promise<AppOpenRecord> {
    return requestJson<AppOpenRecord>("/api/apps/open", {
      method: "POST",
      body: { key },
    });
  },

  /** Closing the right pane never stops the app runtime. */
  async appsClose(key: string, sessionId?: string | null): Promise<void> {
    const trimmed = sessionId?.trim();
    await requestJson("/api/apps/close", {
      method: "POST",
      body: trimmed ? { key, session_id: trimmed } : { key },
    });
  },

  async appsInstallZip(data: string, taskId?: number): Promise<AppSummary> {
    return requestJson<AppSummary>("/api/apps/install-zip", {
      method: "POST",
      body: { data, taskId },
    });
  },

  async appsExportZip(key: string): Promise<AppExportResult> {
    const payload = await requestJson<AppExportBytes>("/api/apps/export-zip", {
      method: "POST",
      body: { key },
    });
    downloadBase64Zip(payload.fileName, payload.data);
    return { key, fileName: payload.fileName, destination: payload.fileName };
  },

  async appsUninstall(key: string, purgeData = false): Promise<AppSummary> {
    return requestJson<AppSummary>("/api/apps/uninstall", {
      method: "POST",
      body: { key, purgeData },
    });
  },

  async appsSendMessage(
    key: string,
    text: string,
    markdown?: string,
    metadata?: Record<string, unknown>,
  ): Promise<AppMessageRecord> {
    return requestJson<AppMessageRecord>("/api/apps/send-message", {
      method: "POST",
      body: { key, text, markdown, metadata },
    });
  },

  /** Whether the desktop app launches at OS login. False in the web shell. */
  async getAutostart(): Promise<boolean> {
    return desktop.getAutostart();
  },

  /** Toggle the OS login item; returns the state the OS reports. */
  async setAutostart(enabled: boolean): Promise<boolean> {
    if (!isTauri) throw new Error("Autostart is only available in the desktop app");
    return desktop.setAutostart(enabled);
  },

  /** The registered desktop screenshot accelerator; null in the web shell. */
  async getScreenshotShortcut(): Promise<string | null> {
    return desktop.getScreenshotShortcut();
  },

  /** Register and persist a new local screenshot hotkey. Rejects a taken combo. */
  async setScreenshotShortcut(shortcut: string): Promise<string> {
    if (!isTauri) throw new Error("Screenshot shortcuts require the desktop app");
    return desktop.setScreenshotShortcut(shortcut);
  },

  /** Stop listening while the settings row records a combination. */
  async suspendScreenshotShortcut(): Promise<void> {
    await desktop.suspendScreenshotShortcut();
  },

  /** Re-arm the stored hotkey after recording ends. */
  async resumeScreenshotShortcut(): Promise<void> {
    await desktop.resumeScreenshotShortcut();
  },

  /** Open the desktop screenshot overlay (same path as the global hotkey). */
  async startScreenshot(): Promise<void> {
    if (!isTauri) throw new Error("Screenshots require the desktop app");
    return desktop.startScreenshot();
  },

  /** Capture PCM from the OS microphone in the GUI process. */
  async dictationStart(): Promise<void> {
    if (!this.capabilities().nativeDictation) {
      throw new Error("Voice input is only available in the desktop app");
    }
    return desktop.dictationStart();
  },

  async dictationTake(): Promise<desktop.DictationClip> {
    if (!this.capabilities().nativeDictation) {
      throw new Error("Voice input is only available in the desktop app");
    }
    return desktop.dictationTake();
  },

  async dictationStop(): Promise<desktop.DictationClip> {
    if (!this.capabilities().nativeDictation) {
      throw new Error("Voice input is only available in the desktop app");
    }
    return desktop.dictationStop();
  },

  async dictationCancel(): Promise<void> {
    if (!this.capabilities().nativeDictation) return;
    return desktop.dictationCancel();
  },

  // ---------------------------------------------------------- node mgmt

  managementToken(): string | null {
    const token = managementTokenForActive();
    if (!token) {
      throw new HarnessError("此操作需要本机受限管理凭据", {
        status: 403,
        code: "forbidden",
      });
    }
    return token;
  },

  async nodeKeys(context?: LocalNodeContext): Promise<NodeKeyListResponse> {
    if (context) return localNodeRequest<NodeKeyListResponse>(context, "/api/node/keys");
    return requestJson<NodeKeyListResponse>("/api/node/keys", {
      tokenOverride: this.managementToken(),
    });
  },

  async nodeCreateKey(
    name: string,
    token?: string,
    context?: LocalNodeContext,
  ): Promise<NodeKeyCreateResponse> {
    const customToken = token?.trim();
    const body = customToken ? { name, token: customToken } : { name };
    if (context) {
      return localNodeRequest<NodeKeyCreateResponse>(context, "/api/node/keys", {
        method: "POST",
        body,
      });
    }
    return requestJson<NodeKeyCreateResponse>("/api/node/keys", {
      method: "POST",
      body,
      tokenOverride: this.managementToken(),
    });
  },

  async nodeRenameKey(id: string, name: string, context?: LocalNodeContext): Promise<NodeKeyResponse> {
    const path = `/api/node/keys/${encodeURIComponent(id)}`;
    if (context) {
      return localNodeRequest<NodeKeyResponse>(context, path, {
        method: "PATCH",
        body: { name },
      });
    }
    return requestJson<NodeKeyResponse>(path, {
      method: "PATCH",
      body: { name },
      tokenOverride: this.managementToken(),
    });
  },

  async nodeRevokeKey(id: string, context?: LocalNodeContext): Promise<NodeKeyResponse> {
    const path = `/api/node/keys/${encodeURIComponent(id)}`;
    if (context) {
      return localNodeRequest<NodeKeyResponse>(context, path, { method: "DELETE" });
    }
    return requestJson<NodeKeyResponse>(path, {
      method: "DELETE",
      tokenOverride: this.managementToken(),
    });
  },

  async nodeRevealKey(
    id: string,
    context?: LocalNodeContext,
  ): Promise<{ id: string; token: string; token_once: boolean }> {
    const path = `/api/node/keys/${encodeURIComponent(id)}/reveal`;
    if (context) {
      return localNodeRequest<{ id: string; token: string; token_once: boolean }>(
        context,
        path,
        { method: "POST", body: {} },
      );
    }
    return requestJson<{ id: string; token: string; token_once: boolean }>(path, {
      method: "POST",
      body: {},
      tokenOverride: this.managementToken(),
    });
  },

  async nodeStatus(context?: LocalNodeContext): Promise<NodeStatusResponse> {
    if (context) return localNodeRequest<NodeStatusResponse>(context, "/api/node/status");
    return requestJson<NodeStatusResponse>("/api/node/status", {
      tokenOverride: this.managementToken(),
    });
  },

  async nodeSetName(
    name: string,
    context?: LocalNodeContext,
  ): Promise<{ harness_name: string }> {
    const path = "/api/node/name";
    if (context) {
      return localNodeRequest<{ harness_name: string }>(context, path, {
        method: "PATCH",
        body: { name },
      });
    }
    return requestJson<{ harness_name: string }>(path, {
      method: "PATCH",
      body: { name },
      tokenOverride: this.managementToken(),
    });
  },

  async nodeEnroll(
    input: {
      server_url: string;
      code: string;
      name?: string;
    },
    context?: LocalNodeContext,
  ): Promise<Record<string, unknown>> {
    if (context) {
      return localNodeRequest<Record<string, unknown>>(context, "/api/node/enroll", {
        method: "POST",
        body: input,
      });
    }
    return requestJson<Record<string, unknown>>("/api/node/enroll", {
      method: "POST",
      body: input,
      tokenOverride: this.managementToken(),
    });
  },

  async nodeLoginServer(
    input: {
      serverUrl: string;
      sessionToken: string;
      name?: string;
    },
    context?: LocalNodeContext,
  ): Promise<Record<string, unknown>> {
    const body = {
      server_url: input.serverUrl,
      session_token: input.sessionToken,
      ...(input.name ? { name: input.name } : {}),
    };
    if (context) {
      return localNodeRequest<Record<string, unknown>>(context, "/api/node/login-server", {
        method: "POST",
        body,
      });
    }
    return requestJson<Record<string, unknown>>("/api/node/login-server", {
      method: "POST",
      body,
      tokenOverride: this.managementToken(),
    });
  },

  async nodeTestServer(
    url?: string,
    context?: LocalNodeContext,
  ): Promise<NodeTestServerResponse> {
    const body = url && url.trim() ? { server_url: url.trim() } : {};
    if (context) {
      return localNodeRequest<NodeTestServerResponse>(context, "/api/node/test-server", {
        method: "POST",
        body,
      });
    }
    if (!isTauri) {
      throw new HarnessError("仅桌面端本机服务支持测试连接", { code: "not_supported" });
    }
    return requestJson<NodeTestServerResponse>("/api/node/test-server", {
      method: "POST",
      body,
      tokenOverride: this.managementToken(),
    });
  },

  async nodeSyncNow(context?: LocalNodeContext): Promise<void> {
    if (context) {
      await localNodeRequest<unknown>(context, "/api/node/sync-now", {
        method: "POST",
        body: {},
      });
      return;
    }
    await requestJson("/api/node/sync-now", {
      method: "POST",
      body: {},
      tokenOverride: this.managementToken(),
    });
  },

  async nodeRelayStatus(context?: LocalNodeContext): Promise<NodeRelayStatus> {
    if (context) return localNodeRequest<NodeRelayStatus>(context, "/api/node/relay");
    return requestJson<NodeRelayStatus>("/api/node/relay", {
      tokenOverride: this.managementToken(),
    });
  },

  async nodeSetRelayEnabled(enabled: boolean, context?: LocalNodeContext): Promise<NodeRelayStatus> {
    if (context) {
      return localNodeRequest<NodeRelayStatus>(context, "/api/node/relay", {
        method: "PUT",
        body: { enabled },
      });
    }
    return requestJson<NodeRelayStatus>("/api/node/relay", {
      method: "PUT",
      body: { enabled },
      tokenOverride: this.managementToken(),
    });
  },

  async nodeLanStatus(context?: LocalNodeContext): Promise<NodeLanStatus> {
    if (context) return localNodeRequest<NodeLanStatus>(context, "/api/node/lan");
    return requestJson<NodeLanStatus>("/api/node/lan", {
      tokenOverride: this.managementToken(),
    });
  },

  async nodeSetLanEnabled(enabled: boolean, context?: LocalNodeContext): Promise<NodeLanStatus> {
    if (context) {
      return localNodeRequest<NodeLanStatus>(context, "/api/node/lan", {
        method: "PUT",
        body: { enabled },
      });
    }
    return requestJson<NodeLanStatus>("/api/node/lan", {
      method: "PUT",
      body: { enabled },
      tokenOverride: this.managementToken(),
    });
  },

  async nodeShutdown(context?: LocalNodeContext): Promise<void> {
    if (context) {
      await localNodeRequest<unknown>(context, "/api/node/shutdown", {
        method: "POST",
        body: {},
      });
      return;
    }
    await requestJson("/api/node/shutdown", {
      method: "POST",
      body: {},
      tokenOverride: this.managementToken(),
    });
  },

  // ------------------------------------------------------------- events

  async subscribe(
    onEvent: (event: ChatEvent) => void,
    onStatus?: (status: SseStatus) => void,
    options: SubscribeSseOptions & {
      onReconnected?: (signal?: AbortSignal) => void | Promise<void>;
    } = {},
  ): Promise<() => void> {
    return subscribeHarnessEvents(
      {
        onEvent,
        onStatus,
        onReconnected: options.onReconnected,
      },
      options,
    );
  },
};
