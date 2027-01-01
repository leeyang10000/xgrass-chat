import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  Ban,
  Check,
  Copy,
  Eye,
  EyeOff,
  Globe,
  KeyRound,
  LoaderCircle,
  LockKeyhole,
  LogIn,
  Mail,
  Plus,
  RefreshCw,
  Ticket,
  Trash2,
  UserPlus,
  X,
} from "lucide-react";
import { BrandMark } from "../brand/BrandMark";
import { transport } from "../transport";
import { useLocale } from "../lib/locale";
import * as desktop from "../desktopBridge";
import type { LanVerifyResult, SidecarInfo } from "../desktopBridge";
import {
  DEV_DEFAULT_SERVER_URL,
  RELEASE_SERVER_URL,
  ServerClient,
  ServerClientError,
  type ClaimedKey,
  type NodeRelayStatus,
} from "../serverClient";
import {
  accountKeyIsConnectable,
  claimedKeyConnectionState,
  claimedKeyIsRelayReady,
  claimedKeyStatusCopy,
  connectionSourceCopy,
  dedupeAccountKeys,
  deviceConnectErrorCopy,
  deviceDisplayName,
  findLanNode,
  forgetLanNode,
  isLoopbackOrigin,
  lanCandidateFromConnection,
  mergeLanScan,
  normalizeNodeOrigin,
  orderAccountKeys,
  upsertLanNode,
  visibleLanRows,
  withLanTrusted,
  type LanCandidateState,
  type NodeConnection,
  type SavedLanNode,
} from "../connection";
import {
  forgetStoredLanNode,
  loadLanNodes,
  loadLanTrusted,
  rememberLanNode,
  rememberLanTrusted,
} from "../lanNodes";
import { HarnessError } from "../harnessClient";
import {
  activateSidecarConnection,
  getSidecarConnectionState,
  localManagementContext,
  restartSidecarAndConnect,
  subscribeSidecarConnectionState,
} from "../sidecarConnection";
import { showLoginServerTest, type DesktopSessionController } from "../desktopSession";
import { describeConnectError } from "../connectionErrors";
import { startLanListScanner } from "../lanScanScheduler";
import { InfoTip } from "./InfoTip";

export interface LanReauthRequest {
  harnessId: string;
  name: string;
  origin: string;
}

export interface ConnectionPanelProps {
  open: boolean;
  blocking?: boolean;
  /** Paint the non-blocking overlay above an open Settings dialog. */
  overSettings?: boolean;
  connectionError?: string | null;
  onClose?: () => void;
  /** A LAN connection just got a 401 (e.g. SSE): reopen its key dialog. */
  lanReauth?: LanReauthRequest | null;
  onLanReauthConsumed?: () => void;
  session: DesktopSessionController;
  /** Open Settings directly on the Auth section (works before login). */
  onOpenAuth: () => void;
}

type DialogKind = "local" | "manual" | "lanKey" | "lanCert" | null;

const LAN_SCAN_INTERVAL_MS = 30_000;

interface ManualNode {
  id: string;
  name: string;
  origin: string;
  token: string;
}

interface LanDialogTarget {
  harnessId: string;
  name: string;
  origin: string;
}

interface LanCertIssue extends LanDialogTarget {
  message: string;
  certificatePem: string | null;
  error: string | null;
}

const LAN_KEY_WRONG = "Key 不正确，请重新输入";
const LAN_KEY_WRONG_EN = "Incorrect key. Enter it again.";

const MANUAL_NODES_KEY = "xgrass.manual_nodes";
const MANUAL_PREF_KEY = "manual_nodes";

function errText(error: unknown): string {
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error ?? "");
}

function parseManualNodes(raw: string): ManualNode[] {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.flatMap((item) => {
      if (!item || typeof item !== "object") return [];
      const record = item as Record<string, unknown>;
      const id = typeof record.id === "string" ? record.id.trim() : "";
      const name = typeof record.name === "string" ? record.name.trim() : "";
      const origin = typeof record.origin === "string" ? record.origin.trim() : "";
      const token = typeof record.token === "string" ? record.token.trim() : "";
      if (!id || !origin || !token) return [];
      return [{ id, name: name || origin, origin, token }];
    });
  } catch {
    return [];
  }
}

function newManualId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `manual-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function compactOrigin(origin: string): string {
  return origin.replace(/^https?:\/\//, "");
}

export function ConnectionPanel({
  open,
  blocking = false,
  overSettings = false,
  connectionError = null,
  onClose,
  lanReauth = null,
  onLanReauthConsumed,
  session,
  onOpenAuth,
}: ConnectionPanelProps) {
  const { locale, t } = useLocale();
  const zh = locale !== "en";
  const L = useCallback((zhText: string, enText: string) => (zh ? zhText : enText), [zh]);
  const isTauri = transport.isTauri;
  const sessionState = useSyncExternalStore(session.subscribe, session.getSnapshot);

  const [connection, setConnection] = useState<NodeConnection | null>(transport.getConnection());
  const [sidecarState, setSidecarState] = useState(getSidecarConnectionState());
  const [actionError, setActionError] = useState<string | null>(null);
  const [connectingRow, setConnectingRow] = useState<string | null>(null);
  const [dialog, setDialog] = useState<DialogKind>(null);

  // Login / register form state (local to the panel).
  const [authMode, setAuthMode] = useState<"login" | "register">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [inviteCode, setInviteCode] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [serverDraft, setServerDraft] = useState(sessionState.serverUrl);
  const [serverEditError, setServerEditError] = useState<string | null>(null);
  const [serverTest, setServerTest] = useState<{
    busy: boolean;
    ok?: boolean;
    message?: string;
  } | null>(null);
  const [draftTest, setDraftTest] = useState<{
    busy: boolean;
    ok?: boolean;
    message?: string;
  } | null>(null);

  // Manual direct devices (independent of the Server account).
  const [manualNodes, setManualNodes] = useState<ManualNode[]>([]);
  const [manualDraft, setManualDraft] = useState({ name: "", origin: "", token: "" });
  const [manualError, setManualError] = useState<string | null>(null);
  const [manualBusy, setManualBusy] = useState(false);
  const [showManualKey, setShowManualKey] = useState(false);

  // Loopback direct dialog (when a sidecar is already running externally).
  const [localAddOrigin, setLocalAddOrigin] = useState("");
  const [localAddKey, setLocalAddKey] = useState("");
  const [localAddError, setLocalAddError] = useState<string | null>(null);
  const [localAddBusy, setLocalAddBusy] = useState(false);

  // Account device actions.
  const [accountBusy, setAccountBusy] = useState<string | null>(null);
  const [accountError, setAccountError] = useState<string | null>(null);
  const [relayPolicyBusy, setRelayPolicyBusy] = useState<string | null>(null);
  const [relayPolicyError, setRelayPolicyError] = useState<string | null>(null);

  // LAN mDNS group (desktop only).
  const [lanCandidates, setLanCandidates] = useState<LanCandidateState[]>([]);
  const [lanScanning, setLanScanning] = useState(false);
  const [lanNodes, setLanNodes] = useState<SavedLanNode[]>([]);
  const [lanTrusted, setLanTrusted] = useState<Record<string, string>>({});
  const [lanKeyTarget, setLanKeyTarget] = useState<LanDialogTarget | null>(null);
  const [lanKeyInput, setLanKeyInput] = useState("");
  const [lanKeyError, setLanKeyError] = useState<string | null>(null);
  const [lanKeyBusy, setLanKeyBusy] = useState(false);
  const [showLanKey, setShowLanKey] = useState(false);
  const [lanCertIssue, setLanCertIssue] = useState<LanCertIssue | null>(null);
  const [lanCertBusy, setLanCertBusy] = useState(false);

  const initializedManual = useRef(false);
  const lanCandidatesRef = useRef<LanCandidateState[]>([]);
  const lanNodesRef = useRef<SavedLanNode[]>([]);
  const lanTrustedRef = useRef<Record<string, string>>({});
  const lanKeyTargetRef = useRef<LanDialogTarget | null>(null);
  const lanVerifyCacheRef = useRef(new Map<string, LanVerifyResult>());
  const lanScanNowRef = useRef<(() => void) | null>(null);
  const connectingRowRef = useRef<string | null>(null);
  const sidecarInfoRef = useRef<SidecarInfo | null>(null);
  const connectionRef = useRef<NodeConnection | null>(connection);
  const openRef = useRef(open);

  useEffect(() => transport.subscribeConnection(setConnection), []);
  useEffect(() => subscribeSidecarConnectionState(setSidecarState), []);

  const sidecarInfo: SidecarInfo | null = sidecarState.info;
  connectingRowRef.current = connectingRow;
  sidecarInfoRef.current = sidecarInfo;
  connectionRef.current = connection;
  openRef.current = open;
  lanCandidatesRef.current = lanCandidates;
  lanNodesRef.current = lanNodes;
  lanTrustedRef.current = lanTrusted;
  lanKeyTargetRef.current = lanKeyTarget;

  const showOther = sessionState.showOther;
  const sidecarAlreadyRunning =
    sidecarInfo?.status === "already_running" ||
    Boolean(sidecarState.error?.includes("already_running"));
  const localActive =
    Boolean(connection?.local && connection.source === "sidecar");
  const localChatReady =
    localActive && (connection?.tokenKind === "api" || connection?.tokenKind === "open");
  const localBootstrapActive = localActive && connection?.tokenKind === "bootstrap";

  useEffect(() => {
    setServerDraft(sessionState.serverUrl);
  }, [sessionState.serverUrl]);

  useEffect(() => {
    if (!open) {
      setDialog(null);
      return;
    }
    setActionError(null);
    setAccountError(null);
  }, [open]);

  // Escape dismisses nested dialogs first, then closes a non-blocking panel.
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        return;
      }
      if (dialog) {
        event.preventDefault();
        event.stopPropagation();
        setDialog(null);
        return;
      }
      if (blocking) return;
      event.preventDefault();
      event.stopPropagation();
      onClose?.();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, blocking, onClose, dialog]);

  // Restore persisted manual nodes once.
  useEffect(() => {
    if (!open || initializedManual.current) return;
    initializedManual.current = true;
    void (async () => {
      try {
        let raw: string | null = null;
        if (isTauri) raw = await desktop.prefGet(MANUAL_PREF_KEY);
        else if (typeof window !== "undefined") raw = window.localStorage.getItem(MANUAL_NODES_KEY);
        if (raw) setManualNodes(parseManualNodes(raw));
      } catch {
        // Ignore malformed legacy preference data.
      }
    })();
  }, [open, isTauri]);

  // Load remembered LAN keys and pinned certificates when Other ways opens.
  useEffect(() => {
    if (!open || !isTauri || !showOther) return;
    let cancelled = false;
    void (async () => {
      try {
        const [nodes, trusted] = await Promise.all([loadLanNodes(), loadLanTrusted()]);
        if (cancelled) return;
        lanNodesRef.current = nodes;
        lanTrustedRef.current = trusted;
        setLanNodes(nodes);
        setLanTrusted(trusted);
      } catch {
        // Ignore malformed legacy preference data.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [open, showOther, isTauri]);

  // LAN list polling only while the desktop Other-connections list is visible:
  // scan immediately, then every 30s; manual refresh runs without waiting and
  // overlapping rounds are skipped. Leaving clears the timer and late results.
  useEffect(() => {
    if (!open || !isTauri || !showOther) return;
    const seed = lanCandidateFromConnection(connectionRef.current);
    const seeded = seed ? [seed] : [];
    lanCandidatesRef.current = seeded;
    setLanCandidates(seeded);
    setLanScanning(false);
    const scanner = startLanListScanner({
      intervalMs: LAN_SCAN_INTERVAL_MS,
      run: async (isActive) => {
        if (!isActive()) return;
        setLanScanning(true);
        try {
          const discovered = await desktop.lanDiscover();
          if (!isActive()) return;
          const sidecar = sidecarInfoRef.current;
          const filtered = discovered.filter((candidate) => {
            if (!candidate.id || !candidate.origin) return false;
            if (candidate.id === sidecar?.harness_id) return false;
            if (candidate.origin === sidecar?.origin) return false;
            return true;
          });
          if (!isActive()) return;
          setLanCandidates((current) => {
            const active = connectingRowRef.current;
            const preserveIds: string[] = [];
            if (active?.startsWith("lan:")) preserveIds.push(active.slice(4));
            const target = lanKeyTargetRef.current;
            if (target) preserveIds.push(target.harnessId);
            const connected = connectionRef.current;
            if (connected?.source === "lan" && connected.id) preserveIds.push(connected.id);
            const next = mergeLanScan(current, filtered, { preserveIds, maxMisses: 2 });
            lanCandidatesRef.current = next;
            return next;
          });
        } finally {
          if (isActive()) setLanScanning(false);
        }
      },
    });
    lanScanNowRef.current = () => scanner.refresh();
    return () => {
      scanner.stop();
      lanScanNowRef.current = null;
    };
  }, [open, showOther, isTauri]);

  // A 401 on a LAN SSE/meta stream forgot the stored key; reopen its dialog.
  useEffect(() => {
    if (!open || !isTauri || !lanReauth) return;
    const target: LanDialogTarget = {
      harnessId: lanReauth.harnessId,
      name: lanReauth.name,
      origin: lanReauth.origin,
    };
    setLanNodes((current) => {
      const next = forgetLanNode(current, lanReauth.harnessId);
      lanNodesRef.current = next;
      return next;
    });
    void forgetStoredLanNode(lanReauth.harnessId).catch(() => {});
    lanKeyTargetRef.current = target;
    setLanKeyTarget(target);
    setLanKeyInput("");
    setLanKeyError(L(LAN_KEY_WRONG, LAN_KEY_WRONG_EN));
    setShowLanKey(false);
    setLanKeyBusy(false);
    setDialog("lanKey");
    onLanReauthConsumed?.();
  }, [open, isTauri, lanReauth, onLanReauthConsumed, L]);

  useEffect(() => {
    if (dialog !== "manual") {
      setManualError(null);
      setManualBusy(false);
    }
    if (dialog !== "local") {
      setLocalAddError(null);
      setLocalAddBusy(false);
    }
    if (dialog !== "lanKey") {
      setLanKeyError(null);
      setLanKeyBusy(false);
      lanKeyTargetRef.current = null;
      setLanKeyTarget(null);
    }
    if (dialog !== "lanCert") {
      setLanCertIssue(null);
      setLanCertBusy(false);
    }
  }, [dialog]);

  useEffect(() => {
    if (dialog !== "lanKey" || !lanKeyTarget) return;
    const current = lanCandidates.find((candidate) => candidate.id === lanKeyTarget.harnessId);
    if (!current) return;
    if (current.origin === lanKeyTarget.origin && current.name === lanKeyTarget.name) return;
    const next = { ...lanKeyTarget, name: current.name || lanKeyTarget.name, origin: current.origin };
    lanKeyTargetRef.current = next;
    setLanKeyTarget(next);
  }, [dialog, lanCandidates, lanKeyTarget]);

  const lanVisible = useMemo(() => {
    if (!isTauri) return [];
    return visibleLanRows({
      candidates: lanCandidates,
      connection,
      saved: lanNodes,
      sidecarId: sidecarInfo?.harness_id,
      sidecarOrigin: sidecarInfo?.origin,
    });
  }, [isTauri, lanCandidates, connection, lanNodes, sidecarInfo?.harness_id, sidecarInfo?.origin]);

  const accountKeys = useMemo(() => {
    const deduped = dedupeAccountKeys(sessionState.keys);
    const lanIds = isTauri
      ? lanCandidates.filter((candidate) => candidate.misses === 0).map((candidate) => candidate.id)
      : [];
    return orderAccountKeys(deduped, {
      isConnectable: (key) =>
        accountKeyIsConnectable(key, {
          isTauri,
          localHarnessId: sidecarInfo?.harness_id,
          sidecarReady: sidecarInfo?.status === "ready",
          lanHarnessIds: lanIds,
        }),
    });
  }, [
    sessionState.keys,
    isTauri,
    sidecarInfo?.harness_id,
    sidecarInfo?.status,
    lanCandidates,
  ]);

  // ------------------------------------------------------------ auth form

  const submitAuth = async () => {
    if (sessionState.busy) return;
    setFormError(null);
    if (!email.trim()) {
      setFormError(L("请输入邮箱", "Enter your email"));
      return;
    }
    if (!password) {
      setFormError(L("请输入密码", "Enter your password"));
      return;
    }
    const error =
      authMode === "register"
        ? await session.register(email, password, inviteCode)
        : await session.login(email, password);
    if (error) {
      setFormError(error);
      return;
    }
  };

  const switchAuthMode = () => {
    setAuthMode((mode) => (mode === "login" ? "register" : "login"));
    // Keep email; clear password, invite code and stale errors.
    setPassword("");
    setInviteCode("");
    setFormError(null);
    setShowPassword(false);
  };

  const saveDevServerUrl = async () => {
    setServerEditError(null);
    const error = await session.changeServerUrl(serverDraft);
    if (error) {
      setServerEditError(error);
      return;
    }
    setServerDraft(session.getSnapshot().serverUrl);
    setFormError(null);
  };

  const runServerTest = async (
    draftUrl: string | undefined,
    setResult: (value: { busy: boolean; ok?: boolean; message?: string } | null) => void,
  ) => {
    setResult({ busy: true });
    const target = (draftUrl ?? "").trim();
    if (isTauri) {
      const ctx = localManagementContext(sidecarInfoRef.current);
      if (ctx) {
        try {
          const result = await transport.nodeTestServer(target || undefined, ctx);
          if (result.ok) {
            setResult({
              busy: false,
              ok: true,
              message: L(`可达（${result.latency_ms} ms）`, `Reachable (${result.latency_ms} ms)`),
            });
          } else {
            setResult({
              busy: false,
              ok: false,
              message: result.error || L("无法连接 Server", "Cannot reach Server"),
            });
          }
          return;
        } catch {
          // Sidecar unavailable mid-request: fall back to a direct health probe.
        }
      }
    }
    try {
      const client = new ServerClient({
        baseUrl: isTauri ? target || sessionState.serverUrl : "",
        useCookies: false,
      });
      const result = await client.health();
      setResult({
        busy: false,
        ok: true,
        message: L(`可达（${result.latencyMs} ms）`, `Reachable (${result.latencyMs} ms)`),
      });
    } catch (error) {
      const message = error instanceof ServerClientError ? error.message : errText(error);
      setResult({
        busy: false,
        ok: false,
        message: message || L("无法连接 Server", "Cannot reach Server"),
      });
    }
  };

  const renderTestResult = (
    result: { busy: boolean; ok?: boolean; message?: string } | null,
  ) => {
    if (!result || result.busy) return null;
    if (result.ok) {
      return (
        <div className="connection-key-meta" role="status">
          {L("Server 可达", "Server reachable")} · {result.message}
        </div>
      );
    }
    return (
      <div className="connection-error" role="status">
        {L("无法连接 Server", "Cannot reach Server")}
        {result.message ? `：${result.message}` : ""}
      </div>
    );
  };

  // ------------------------------------------------------- direct connect

  const closeAfterConnect = () => {
    if (!blocking) onClose?.();
  };

  const connectLocal = async () => {
    if (connectingRow !== null) return;
    setActionError(null);
    setConnectingRow("local:sidecar");
    session.cancelPendingForDirect();
    try {
      const state = getSidecarConnectionState();
      const failed =
        state.phase === "failed" ||
        state.info?.status === "failed" ||
        state.info?.status === "already_running";
      const next = failed
        ? await restartSidecarAndConnect({ label: "这台电脑" })
        : await activateSidecarConnection({ label: "这台电脑" });
      if (next.tokenKind === "bootstrap") {
        // Temporary management credential only: stay on Other ways so the
        // "needs chat key" notice and Auth entry stay visible.
        session.noteDirectConnection();
        session.showOtherConnections(true);
      } else {
        session.noteDirectConnection();
        closeAfterConnect();
      }
    } catch (error) {
      session.noteDirectFailure();
      setActionError(describeConnectError(error));
    } finally {
      setConnectingRow((current) => (current === "local:sidecar" ? null : current));
    }
  };

  const submitLocalAdd = async () => {
    if (localAddBusy) return;
    setLocalAddError(null);
    setLocalAddBusy(true);
    session.cancelPendingForDirect();
    try {
      if (!sidecarAlreadyRunning) {
        throw new Error(L("本机 sidecar 已就绪，请直接连接这台电脑", "Local sidecar is ready; connect This computer directly"));
      }
      const origin = normalizeNodeOrigin(localAddOrigin);
      if (!isLoopbackOrigin(origin)) {
        throw new Error(L("请输入本机回环地址（127.0.0.1 / localhost）", "Enter a loopback address (127.0.0.1 / localhost)"));
      }
      const token = localAddKey.trim();
      const tokenKind = !token ? "open" : token.startsWith("xgb_") ? "bootstrap" : "api";
      const connectionNext = await transport.configureNode({
        origin,
        token,
        tokenKind,
        local: true,
        label: "这台电脑",
        source: "sidecar",
        manageToken: tokenKind === "bootstrap" ? token : null,
        skipMetaVerify: tokenKind === "bootstrap",
      });
      session.noteDirectConnection();
      if (connectionNext.tokenKind === "bootstrap") {
        session.showOtherConnections(true);
      } else {
        closeAfterConnect();
      }
      setDialog(null);
    } catch (error) {
      setLocalAddError(describeConnectError(error));
    } finally {
      setLocalAddBusy(false);
    }
  };

  const persistManualNodes = async (nodes: ManualNode[]) => {
    const raw = JSON.stringify(nodes);
    if (isTauri) await desktop.prefSet(MANUAL_PREF_KEY, raw);
    else if (typeof window !== "undefined") window.localStorage.setItem(MANUAL_NODES_KEY, raw);
  };

  const openManualDialog = (prefill?: { name?: string; origin?: string; token?: string }) => {
    setManualDraft({
      name: prefill?.name ?? "",
      origin: prefill?.origin ?? "",
      token: prefill?.token ?? "",
    });
    setShowManualKey(false);
    setManualError(null);
    setDialog("manual");
  };

  const selectManualNode = async (node: ManualNode) => {
    if (connectingRow !== null) return;
    setActionError(null);
    setConnectingRow(`manual:${node.id}`);
    session.cancelPendingForDirect();
    try {
      const origin = normalizeNodeOrigin(node.origin);
      const token = node.token.trim();
      const tokenKind = !token ? "open" : token.startsWith("xgb_") ? "bootstrap" : "api";
      const local = isLoopbackOrigin(origin);
      await transport.configureNode({
        origin,
        token,
        tokenKind,
        local,
        label: node.name || origin,
        source: "manual",
        manageToken: tokenKind === "bootstrap" ? token : null,
        skipMetaVerify: tokenKind === "bootstrap" && local,
      });
      session.noteDirectConnection();
      closeAfterConnect();
    } catch (error) {
      session.noteDirectFailure();
      setActionError(describeConnectError(error));
    } finally {
      setConnectingRow((current) => (current === `manual:${node.id}` ? null : current));
    }
  };

  const submitManualAdd = async () => {
    if (manualBusy) return;
    setManualError(null);
    setManualBusy(true);
    session.cancelPendingForDirect();
    try {
      const origin = normalizeNodeOrigin(manualDraft.origin);
      const token = manualDraft.token.trim();
      const name = manualDraft.name.trim() || origin;
      const tokenKind = !token ? "open" : token.startsWith("xgb_") ? "bootstrap" : "api";
      const local = isLoopbackOrigin(origin);
      const nextConnection = await transport.configureNode({
        origin,
        token,
        tokenKind,
        local,
        label: name,
        source: "manual",
        manageToken: tokenKind === "bootstrap" ? token : null,
        skipMetaVerify: tokenKind === "bootstrap" && local,
      });
      const existing = manualNodes.find((node) => node.origin === origin);
      const node: ManualNode = {
        id: existing?.id ?? newManualId(),
        name,
        origin,
        token,
      };
      const next = [...manualNodes.filter((item) => item.id !== node.id), node];
      setManualNodes(next);
      await persistManualNodes(next).catch(() => {});
      session.noteDirectConnection();
      if (nextConnection.tokenKind === "bootstrap" && local) {
        session.showOtherConnections(true);
      } else {
        setDialog(null);
        closeAfterConnect();
      }
    } catch (error) {
      session.noteDirectFailure();
      setManualError(describeConnectError(error));
    } finally {
      setManualBusy(false);
    }
  };

  const removeManualNode = async (id: string) => {
    const next = manualNodes.filter((node) => node.id !== id);
    setManualNodes(next);
    await persistManualNodes(next).catch(() => {});
  };

  // ------------------------------------------------------------- LAN flow

  const lanTargetFromCandidate = (candidate: { id: string; name: string; origin: string }): LanDialogTarget => ({
    harnessId: candidate.id,
    name: candidate.name || compactOrigin(candidate.origin),
    origin: candidate.origin,
  });

  const updateLanNodes = (updater: (current: SavedLanNode[]) => SavedLanNode[]) => {
    setLanNodes((current) => {
      const next = updater(current);
      lanNodesRef.current = next;
      return next;
    });
  };

  const rememberSavedLan = async (entry: SavedLanNode) => {
    const existing = findLanNode(lanNodesRef.current, entry.harnessId);
    const savedEntry: SavedLanNode = existing
      ? { ...entry, ...(existing.addedAt ? { addedAt: existing.addedAt } : {}) }
      : entry.addedAt
        ? entry
        : { ...entry, addedAt: new Date().toISOString() };
    updateLanNodes((current) => upsertLanNode(current, savedEntry));
    await rememberLanNode(savedEntry).catch(() => {});
  };

  const forgetSavedLan = async (harnessId: string) => {
    if (!harnessId) return;
    updateLanNodes((current) => forgetLanNode(current, harnessId));
    await forgetStoredLanNode(harnessId).catch(() => {});
  };

  const verifyLanOrigin = async (origin: string): Promise<LanVerifyResult> => {
    let normalized = origin;
    try {
      normalized = normalizeNodeOrigin(origin);
    } catch (error) {
      return { ok: false, kind: "invalid", message: errText(error) };
    }
    const caPem = lanTrustedRef.current[normalized] ?? null;
    const cacheKey = `${normalized}|${caPem ?? ""}`;
    const cached = lanVerifyCacheRef.current.get(cacheKey);
    if (cached?.ok) return cached;
    try {
      const verdict = await desktop.lanVerify(normalized, caPem);
      if (verdict.ok) lanVerifyCacheRef.current.set(cacheKey, verdict);
      return verdict;
    } catch (error) {
      return { ok: false, kind: "unreachable", message: errText(error) };
    }
  };

  const openLanKeyDialog = (target: LanDialogTarget, options: { error?: string | null } = {}) => {
    const next: LanDialogTarget = {
      harnessId: target.harnessId,
      name: target.name || compactOrigin(target.origin),
      origin: target.origin,
    };
    lanKeyTargetRef.current = next;
    setLanKeyTarget(next);
    setLanKeyInput("");
    setLanKeyError(options.error ?? null);
    setShowLanKey(false);
    setLanKeyBusy(false);
    setDialog("lanKey");
  };

  const selectSavedLan = async (target: LanDialogTarget, saved: SavedLanNode) => {
    if (connectingRow !== null) return;
    setActionError(null);
    setConnectingRow(`lan:${target.harnessId}`);
    session.cancelPendingForDirect();
    try {
      const origin = normalizeNodeOrigin(target.origin);
      const token = saved.token;
      const caPem = lanTrustedRef.current[origin] ?? null;
      await transport.configureNode({
        origin,
        token,
        tokenKind: token ? "api" : "open",
        harnessId: target.harnessId,
        label: target.name || saved.name || origin,
        local: false,
        source: "lan",
        trustedCa: caPem,
      });
      await rememberSavedLan({
        harnessId: target.harnessId,
        name: target.name || saved.name || origin,
        origin,
        token,
      });
      session.noteDirectConnection();
      setDialog(null);
      closeAfterConnect();
    } catch (error) {
      session.noteDirectFailure();
      if (error instanceof HarnessError && error.status === 401) {
        await forgetSavedLan(target.harnessId);
        if (transport.getConnection()?.id === target.harnessId) {
          transport.disconnectNode("lan_unauthorized");
        }
        openLanKeyDialog(target, { error: L(LAN_KEY_WRONG, LAN_KEY_WRONG_EN) });
      } else {
        setActionError(describeConnectError(error));
      }
    } finally {
      setConnectingRow((current) => (current === `lan:${target.harnessId}` ? null : current));
    }
  };

  const proceedAfterLanVerified = async (target: LanDialogTarget) => {
    const saved = findLanNode(lanNodesRef.current, target.harnessId);
    if (saved?.token) {
      await selectSavedLan(target, saved);
      return;
    }
    if (connectingRow !== null) return;
    setConnectingRow(`lan:${target.harnessId}`);
    session.cancelPendingForDirect();
    try {
      const origin = normalizeNodeOrigin(target.origin);
      const caPem = lanTrustedRef.current[origin] ?? null;
      await transport.configureNode({
        origin,
        token: "",
        tokenKind: "open",
        harnessId: target.harnessId,
        label: target.name || compactOrigin(origin),
        local: false,
        source: "lan",
        trustedCa: caPem,
      });
      await rememberSavedLan({
        harnessId: target.harnessId,
        name: target.name || compactOrigin(origin),
        origin,
        token: "",
      });
      session.noteDirectConnection();
      setDialog(null);
      closeAfterConnect();
    } catch (error) {
      session.noteDirectFailure();
      if (error instanceof HarnessError && error.status === 401) {
        openLanKeyDialog(target);
      } else {
        setActionError(describeConnectError(error));
      }
    } finally {
      setConnectingRow((current) => (current === `lan:${target.harnessId}` ? null : current));
    }
  };

  const showLanCertificateIssue = (target: LanDialogTarget, verdict: LanVerifyResult) => {
    setLanCertIssue({
      ...target,
      message: verdict.message,
      certificatePem: verdict.certificatePem ?? null,
      error: null,
    });
    setLanCertBusy(false);
    setDialog("lanCert");
  };

  const handleLanRow = async (candidate: LanCandidateState) => {
    if (connectingRow !== null) return;
    setActionError(null);
    const target = lanTargetFromCandidate(candidate);
    const verdict = await verifyLanOrigin(target.origin);
    if (!verdict.ok) {
      if (verdict.kind === "certificate") showLanCertificateIssue(target, verdict);
      else {
        setActionError(
          L(
            `局域网节点不可用：${verdict.message || verdict.kind}`,
            `LAN node unavailable: ${verdict.message || verdict.kind}`,
          ),
        );
      }
      return;
    }
    await proceedAfterLanVerified(target);
  };

  const submitLanKey = async () => {
    if (lanKeyBusy || !lanKeyTarget) return;
    setLanKeyBusy(true);
    setLanKeyError(null);
    session.cancelPendingForDirect();
    try {
      const token = lanKeyInput.trim();
      const target = lanKeyTargetRef.current ?? lanKeyTarget;
      const verdict = await verifyLanOrigin(target.origin);
      if (!verdict.ok) {
        if (verdict.kind === "certificate") showLanCertificateIssue(target, verdict);
        else {
          setLanKeyError(
            L(
              `节点不可用：${verdict.message || verdict.kind}`,
              `Node unavailable: ${verdict.message || verdict.kind}`,
            ),
          );
        }
        return;
      }
      const origin = normalizeNodeOrigin(target.origin);
      const caPem = lanTrustedRef.current[origin] ?? null;
      await transport.configureNode({
        origin,
        token,
        tokenKind: token ? "api" : "open",
        harnessId: target.harnessId,
        label: target.name || compactOrigin(origin),
        local: false,
        source: "lan",
        trustedCa: caPem,
      });
      await rememberSavedLan({
        harnessId: target.harnessId,
        name: target.name || compactOrigin(origin),
        origin,
        token,
      });
      session.noteDirectConnection();
      setDialog(null);
      closeAfterConnect();
    } catch (error) {
      session.noteDirectFailure();
      if (error instanceof HarnessError && error.status === 401) {
        const harnessId = lanKeyTargetRef.current?.harnessId ?? "";
        await forgetSavedLan(harnessId);
        if (harnessId && transport.getConnection()?.id === harnessId) {
          transport.disconnectNode("lan_unauthorized");
        }
        setLanKeyError(L(LAN_KEY_WRONG, LAN_KEY_WRONG_EN));
      } else {
        setLanKeyError(describeConnectError(error));
      }
    } finally {
      setLanKeyBusy(false);
    }
  };

  const trustLanCertificate = async () => {
    if (lanCertBusy || !lanCertIssue) return;
    const issue = lanCertIssue;
    const pem = issue.certificatePem?.trim();
    if (!pem) {
      setLanCertIssue({
        ...issue,
        error: L(
          "未能读取节点证书，无法固定信任该节点。",
          "Could not read the node certificate to pin it.",
        ),
      });
      return;
    }
    setLanCertBusy(true);
    try {
      const origin = normalizeNodeOrigin(issue.origin);
      const verdict = await desktop.lanVerify(origin, pem).catch(
        (error): LanVerifyResult => ({ ok: false, kind: "unreachable", message: errText(error) }),
      );
      if (!verdict.ok) {
        setLanCertIssue({
          ...issue,
          error: L(
            `仍无法信任该证书：${verdict.message}`,
            `Still cannot trust this certificate: ${verdict.message}`,
          ),
        });
        return;
      }
      const nextTrusted = withLanTrusted(lanTrustedRef.current, origin, pem);
      lanTrustedRef.current = nextTrusted;
      setLanTrusted(nextTrusted);
      await rememberLanTrusted(origin, pem).catch(() => {});
      lanVerifyCacheRef.current.set(`${origin}|${pem}`, verdict);
      const target: LanDialogTarget = {
        harnessId: issue.harnessId,
        name: issue.name,
        origin,
      };
      setLanCertIssue(null);
      setDialog(null);
      await proceedAfterLanVerified(target);
    } catch (error) {
      setLanCertIssue({ ...issue, error: errText(error) });
    } finally {
      setLanCertBusy(false);
    }
  };

  // -------------------------------------------------------- account actions

  const formatDeviceConnectError = (message: string) => {
    const copy = deviceConnectErrorCopy(message, isTauri);
    return copy ? L(copy.zh, copy.en) : message;
  };

  const switchAccountDevice = async (key: ClaimedKey, displayName: string) => {
    if (accountBusy || sessionState.connectingHarnessId) return;
    setAccountError(null);
    if (!isTauri && !claimedKeyIsRelayReady(key)) {
      setAccountError(formatDeviceConnectError("暂无可用地址"));
      return;
    }
    setAccountBusy(key.harness_id);
    try {
      const result = await session.connectKey(key, displayName);
      if (!result.ok) {
        setAccountError(formatDeviceConnectError(result.error ?? L("连接失败", "Connection failed")));
      } else if (!blocking) {
        onClose?.();
      }
    } finally {
      setAccountBusy((current) => (current === key.harness_id ? null : current));
    }
  };

  const retryRestore = async () => {
    if (accountBusy || sessionState.connectingHarnessId || sessionState.busy) return;
    setAccountError(null);
    setAccountBusy("retry");
    try {
      const targetId = sessionState.target?.harnessId;
      const targetKey = targetId
        ? accountKeys.find((key) => key.harness_id === targetId)
        : undefined;
      if (sessionState.user && targetKey && sessionState.lastDeviceId !== targetId) {
        const result = await session.connectKey(targetKey, deviceDisplayName(targetKey, accountKeys));
        if (!result.ok) {
          setAccountError(formatDeviceConnectError(result.error ?? L("连接失败", "Connection failed")));
        }
      } else {
        await session.retryRestore();
      }
    } finally {
      setAccountBusy((current) => (current === "retry" ? null : current));
    }
  };

  const logoutAccount = async () => {
    if (sessionState.busy) return;
    setAccountError(null);
    await session.logout();
  };

  const changeRelayPolicy = async (key: ClaimedKey) => {
    if (relayPolicyBusy) return;
    setRelayPolicyBusy(key.harness_id);
    setRelayPolicyError(null);
    const error = await session.changeRelayPolicy(key);
    if (error) setRelayPolicyError(error);
    setRelayPolicyBusy(null);
  };

  if (!open) return null;

  const renderDialog = (title: string, body: ReactNode, actions: ReactNode) =>
    createPortal(
      <div
        className="connection-subdialog-overlay"
        role="presentation"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) setDialog(null);
        }}
      >
        <div className="connection-subdialog" role="dialog" aria-modal="true" aria-label={title}>
          <h3 className="connection-subdialog-title">{title}</h3>
          <div className="connection-subdialog-body">{body}</div>
          <div className="connection-dialog-actions">{actions}</div>
        </div>
      </div>,
      document.body,
    );

  const localDialog =
    dialog === "local"
      ? renderDialog(
          L("回环地址直连这台电脑", "Loopback direct to this computer"),
          <>
            <div className="connection-field">
              <span>{L("本机地址", "Local address")}</span>
              <div className="connection-input-wrap">
                <Globe className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  value={localAddOrigin}
                  onChange={(event) => setLocalAddOrigin(event.target.value)}
                  placeholder="http://127.0.0.1:3000"
                  autoComplete="off"
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitLocalAdd();
                  }}
                />
              </div>
            </div>
            <div className="connection-field">
              <span>{L("节点 key", "Node key")}</span>
              <div className="connection-input-wrap">
                <KeyRound className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  aria-label={L("节点 key", "Node key")}
                  type={showManualKey ? "text" : "password"}
                  value={localAddKey}
                  onChange={(event) => setLocalAddKey(event.target.value)}
                  placeholder={L("可选，未设用户密钥时可留空", "Optional until a user key exists")}
                  autoComplete="off"
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitLocalAdd();
                  }}
                />
                <button
                  type="button"
                  className="connection-reveal"
                  onClick={() => setShowManualKey((value) => !value)}
                  aria-label={showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                >
                  {showManualKey ? <EyeOff size={16} /> : <Eye size={16} />}
                </button>
              </div>
            </div>
            {localAddError ? <div className="connection-error">{localAddError}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={localAddBusy}
              onClick={() => setDialog(null)}
            >
              {L("取消", "Cancel")}
            </button>
            <button
              type="button"
              className="connection-primary"
              disabled={localAddBusy}
              onClick={() => void submitLocalAdd()}
            >
              {localAddBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L("连接", "Connect")}
            </button>
          </>,
        )
      : null;

  const manualDialog =
    dialog === "manual"
      ? renderDialog(
          L("手填直连", "Manual direct"),
          <>
            <label className="connection-field">
              <span>{L("名称（可选）", "Name (optional)")}</span>
              <input
                className="connection-input"
                value={manualDraft.name}
                onChange={(event) =>
                  setManualDraft((current) => ({ ...current, name: event.target.value }))
                }
                placeholder="office"
                maxLength={80}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void submitManualAdd();
                }}
              />
            </label>
            <label className="connection-field">
              <span>{L("节点地址", "Node address")}</span>
              <div className="connection-input-wrap">
                <Globe className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  value={manualDraft.origin}
                  onChange={(event) =>
                    setManualDraft((current) => ({ ...current, origin: event.target.value }))
                  }
                  placeholder="https://node.example.com  /  http://127.0.0.1:3000"
                  autoComplete="off"
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitManualAdd();
                  }}
                />
              </div>
            </label>
            <div className="connection-field">
              <span className="connection-field-label">
                {L("节点 key", "Node key")}
                <InfoTip
                  text={L(
                    "key 只会发送到该节点地址；知晓有效 key 即可直连，请只发给可信人员。",
                    "The key is sent only to this node address; anyone with a valid key can connect, so share it only with trusted people.",
                  )}
                />
              </span>
              <div className="connection-input-wrap">
                <KeyRound className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  aria-label={L("节点 key", "Node key")}
                  type={showManualKey ? "text" : "password"}
                  value={manualDraft.token}
                  onChange={(event) =>
                    setManualDraft((current) => ({ ...current, token: event.target.value }))
                  }
                  placeholder={L("可选，未设用户密钥时可留空", "Optional until a user key exists")}
                  autoComplete="off"
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitManualAdd();
                  }}
                />
                <button
                  type="button"
                  className="connection-reveal"
                  onClick={() => setShowManualKey((value) => !value)}
                  aria-label={showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                >
                  {showManualKey ? <EyeOff size={16} /> : <Eye size={16} />}
                </button>
              </div>
            </div>
            {manualError ? <div className="connection-error">{manualError}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={manualBusy}
              onClick={() => setDialog(null)}
            >
              {L("取消", "Cancel")}
            </button>
            <button
              type="button"
              className="connection-primary"
              disabled={manualBusy}
              onClick={() => void submitManualAdd()}
            >
              {manualBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L("保存", "Save")}
            </button>
          </>,
        )
      : null;

  const lanKeyDialog =
    dialog === "lanKey" && lanKeyTarget
      ? renderDialog(
          L("连接局域网节点", "Connect LAN node"),
          <>
            <div className="connection-field">
              <span>{L("节点", "Node")}</span>
              <div className="connection-readonly">{lanKeyTarget.name}</div>
            </div>
            <div className="connection-field">
              <span>{L("节点地址", "Node address")}</span>
              <div className="connection-readonly">{compactOrigin(lanKeyTarget.origin)}</div>
            </div>
            <div className="connection-field">
              <span className="connection-field-label">
                {L("节点 key", "Node key")}
                <InfoTip
                  text={L(
                    "key 只会发送给这个局域网节点，并按节点 ID 记住；节点端口变化后仍会复用。",
                    "The key is sent only to this LAN node and remembered by node ID, surviving port changes.",
                  )}
                />
              </span>
              <div className="connection-input-wrap">
                <KeyRound className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  aria-label={L("节点 key", "Node key")}
                  type={showLanKey ? "text" : "password"}
                  value={lanKeyInput}
                  onChange={(event) => setLanKeyInput(event.target.value)}
                  placeholder={L("可选，未设用户密钥时可留空", "Optional until a user key exists")}
                  autoComplete="off"
                  autoFocus
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitLanKey();
                  }}
                />
                <button
                  type="button"
                  className="connection-reveal"
                  onClick={() => setShowLanKey((value) => !value)}
                  aria-label={showLanKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                >
                  {showLanKey ? <EyeOff size={16} /> : <Eye size={16} />}
                </button>
              </div>
            </div>
            {lanKeyError ? <div className="connection-error">{lanKeyError}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={lanKeyBusy}
              onClick={() => setDialog(null)}
            >
              {L("取消", "Cancel")}
            </button>
            <button
              type="button"
              className="connection-primary"
              disabled={lanKeyBusy}
              onClick={() => void submitLanKey()}
            >
              {lanKeyBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L("连接", "Connect")}
            </button>
          </>,
        )
      : null;

  const lanCertDialog =
    dialog === "lanCert" && lanCertIssue
      ? renderDialog(
          L("证书不受信任", "Certificate not trusted"),
          <>
            <div className="connection-field">
              <span>{L("节点", "Node")}</span>
              <div className="connection-readonly">
                {lanCertIssue.name} · {compactOrigin(lanCertIssue.origin)}
              </div>
            </div>
            <div className="connection-error">
              {L(
                "该局域网节点的 TLS 证书未通过校验，尚未发送任何 key。确认是你要连接的节点后，可只对该节点固定信任此证书。",
                "This LAN node's TLS certificate failed verification, so no key was sent. If you trust this node, pin this certificate for this node only.",
              )}
            </div>
            {lanCertIssue.message ? (
              <div className="connection-notice">{lanCertIssue.message}</div>
            ) : null}
            {lanCertIssue.error ? <div className="connection-error">{lanCertIssue.error}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={lanCertBusy}
              onClick={() => setDialog(null)}
            >
              {L("取消", "Cancel")}
            </button>
            <button
              type="button"
              className="connection-primary"
              disabled={lanCertBusy || !lanCertIssue.certificatePem}
              onClick={() => void trustLanCertificate()}
            >
              {lanCertBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L("信任此节点", "Trust this node")}
            </button>
          </>,
        )
      : null;

  const dialogs = (
    <>
      {localDialog}
      {manualDialog}
      {lanKeyDialog}
      {lanCertDialog}
    </>
  );

  // ---------------------------------------------------------------- views

  const brandHead = (title: string | null) => (
    <header className="connection-panel-head">
      <div className="connection-brand">
        <span className="connection-brand-mark" aria-hidden="true">
          <BrandMark size={56} />
        </span>
        {title ? <h2>{title}</h2> : null}
      </div>
      {!blocking ? (
        <button
          type="button"
          className="dialog-close"
          onClick={() => onClose?.()}
          aria-label={L("关闭", "Close")}
        >
          <X size={16} />
        </button>
      ) : null}
    </header>
  );

  const renderOther = () => (
    <div className="connection-panel connection-panel-other" role="dialog" aria-modal={blocking || undefined} aria-label={L("其他连接方式", "Other connection ways")}>
      <header className="connection-other-head">
        <button
          type="button"
          className="connection-back"
          onClick={() => {
            setActionError(null);
            session.showOtherConnections(false);
          }}
        >
          {sessionState.user || sessionState.hasSession
            ? L("返回", "Back")
            : L("返回登录", "Back to sign in")}
        </button>
        {!blocking ? (
          <button type="button" className="dialog-close" onClick={() => onClose?.()} aria-label={L("关闭", "Close")}>
            <X size={16} />
          </button>
        ) : null}
      </header>
      {actionError ? <div className="connection-error">{actionError}</div> : null}
      <div className="connection-groups">
        {localBootstrapActive ? (
          <div className="connection-warning">
            {L(
              "当前仅使用临时管理凭据，需要聊天 Key 才能进入聊天。请前往鉴权创建并使用新 Key。",
              "Only a temporary management credential is active; a chat key is required. Open Auth to create and use a new key.",
            )}
            <div className="connection-row">
              <button type="button" className="connection-primary" onClick={onOpenAuth}>
                <KeyRound size={14} /> {L("前往鉴权", "Open Auth")}
              </button>
            </div>
          </div>
        ) : null}

        {isTauri && !sessionState.user ? (
          <section className="connection-group">
            <div className="connection-group-head">
              <h3 className="connection-group-title">{L("这台电脑", "This computer")}</h3>
              <div className="connection-group-actions">
                <InfoTip
                  text={L(
                    "本机 sidecar 自动启动并直连；仅桌面应用可用。",
                    "The local sidecar starts and connects directly. Desktop app only.",
                  )}
                />
              </div>
            </div>
            <ul className="connection-device-list">
              <li>
                <div className="connection-device-row" data-current={localChatReady || undefined}>
                  <button
                    type="button"
                    className="connection-device-select"
                    disabled={connectingRow !== null && connectingRow !== "local:sidecar"}
                    onClick={() => void connectLocal()}
                  >
                    <span className="connection-device-main">
                      <span className="connection-device-name">{L("这台电脑", "This computer")}</span>
                      {sidecarInfo?.origin ? (
                        <>
                          <span className="connection-device-sep"> · </span>
                          <span className="connection-device-meta">{compactOrigin(sidecarInfo.origin)}</span>
                        </>
                      ) : null}
                    </span>
                    <span className="connection-device-status" data-active={localChatReady || undefined}>
                      {connectingRow === "local:sidecar" ? (
                        <LoaderCircle size={13} className="connection-spin" />
                      ) : localChatReady ? (
                        L("已连接", "Connected")
                      ) : localBootstrapActive ? (
                        L("需要聊天 Key", "Chat key required")
                      ) : sidecarState.phase === "connecting" ? (
                        L("启动中…", "Starting…")
                      ) : sidecarState.phase === "failed" ? (
                        L("重试", "Retry")
                      ) : null}
                    </span>
                  </button>
                </div>
              </li>
            </ul>
            {sidecarState.phase === "failed" && sidecarState.error ? (
              <div className="connection-error">{sidecarState.error}</div>
            ) : null}
            {sidecarAlreadyRunning ? (
              <button
                type="button"
                className="connection-link"
                onClick={() => {
                  setLocalAddOrigin("");
                  setLocalAddKey("");
                  setLocalAddError(null);
                  setShowManualKey(false);
                  setDialog("local");
                }}
              >
                {L("已有回环地址直连", "Use existing loopback address")}
              </button>
            ) : null}
          </section>
        ) : null}

        {isTauri ? (
          <section className="connection-group">
            <div className="connection-group-head">
              <div className="connection-group-heading">
                <h3 className="connection-group-title">{L("局域网", "LAN")}</h3>
                {lanScanning ? (
                  <span className="connection-scan-spinner" aria-label={L("扫描中", "Scanning")} title={L("正在扫描局域网", "Scanning LAN")}>
                    <LoaderCircle size={13} className="connection-spin" />
                  </span>
                ) : null}
              </div>
              <div className="connection-group-actions">
                <InfoTip
                  text={L(
                    "自动发现同一局域网内的节点。未添加用户密钥时可直接连接；添加后才需要填写 API Key，之后按节点记住。",
                    "Discovers nodes on this LAN. Connect without a key until someone adds a user key; after that the key is remembered per node.",
                  )}
                />
                <button
                  type="button"
                  className="connection-icon-btn"
                  aria-label={L("立即刷新局域网节点", "Refresh LAN nodes now")}
                  title={L("立即刷新", "Refresh")}
                  onClick={() => lanScanNowRef.current?.()}
                >
                  <RefreshCw size={14} />
                </button>
              </div>
            </div>
            <ul className="connection-device-list">
              {lanVisible.map((candidate) => {
                const active = Boolean(
                  connection &&
                    connection.id === candidate.id &&
                    (connection.source === "lan" || connection.origin === candidate.origin),
                );
                const saved = findLanNode(lanNodes, candidate.id);
                const busy = connectingRow === `lan:${candidate.id}`;
                return (
                  <li key={`lan:${candidate.id}`}>
                    <div className="connection-device-row" data-current={active || undefined}>
                      <button
                        type="button"
                        className="connection-device-select"
                        disabled={connectingRow !== null && !busy}
                        onClick={() => void handleLanRow(candidate)}
                      >
                        <span className="connection-device-main">
                          <span className="connection-device-name">{candidate.name}</span>
                          <span className="connection-device-sep"> · </span>
                          <span className="connection-device-meta">{compactOrigin(candidate.origin)}</span>
                        </span>
                        <span className="connection-device-status" data-active={active || undefined}>
                          {busy ? (
                            <LoaderCircle size={13} className="connection-spin" />
                          ) : active ? (
                            L("已连接", "Connected")
                          ) : saved ? (
                            L("已保存", "Saved")
                          ) : null}
                        </span>
                      </button>
                    </div>
                  </li>
                );
              })}
              {lanVisible.length === 0 ? (
                <li className="connection-empty">{L("暂未发现节点", "No nodes discovered yet")}</li>
              ) : null}
            </ul>
          </section>
        ) : null}

        <section className="connection-group">
          <div className="connection-group-head">
            <h3 className="connection-group-title">{L("手填直连", "Manual direct")}</h3>
            <div className="connection-group-actions">
              <InfoTip
                text={L(
                  "离线直连节点地址；只需地址与 key，不会强制登录 Server，远程地址需可信 HTTPS 证书。",
                  "Connect directly to a node address; only address and key are needed, and remote addresses need a trusted HTTPS certificate.",
                )}
              />
              <button
                type="button"
                className="connection-icon-btn"
                aria-label={L("添加直连设备", "Add direct device")}
                title={L("添加", "Add")}
                onClick={() => openManualDialog()}
              >
                <Plus size={14} />
              </button>
            </div>
          </div>
          <ul className="connection-device-list">
            {manualNodes.map((node) => {
              const active = Boolean(
                connection &&
                  connection.source === "manual" &&
                  connection.origin === node.origin &&
                  connection.token === node.token,
              );
              const busy = connectingRow === `manual:${node.id}`;
              return (
                <li key={node.id}>
                  <div className="connection-device-row" data-current={active || undefined}>
                    <button
                      type="button"
                      className="connection-device-select"
                      disabled={connectingRow !== null && !busy}
                      onClick={() => void selectManualNode(node)}
                    >
                      <span className="connection-device-main">
                        <span className="connection-device-name">{node.name}</span>
                        <span className="connection-device-sep"> · </span>
                        <span className="connection-device-meta">{compactOrigin(node.origin)}</span>
                      </span>
                      <span className="connection-device-status" data-active={active || undefined}>
                        {busy ? (
                          <LoaderCircle size={13} className="connection-spin" />
                        ) : active ? (
                          L("已连接", "Connected")
                        ) : null}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="connection-icon-btn"
                      aria-label={L("删除", "Remove")}
                      title={L("删除", "Remove")}
                      onClick={() => void removeManualNode(node.id)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </li>
              );
            })}
            {manualNodes.length === 0 ? (
              <li className="connection-empty">{L("暂无设备", "No devices")}</li>
            ) : null}
          </ul>
        </section>
      </div>
    </div>
  );

  const restoreReadError =
    sessionState.status === "error" &&
    !sessionState.user &&
    !sessionState.hasSession &&
    (sessionState.errorKind === "storage" ||
      sessionState.errorKind === "mismatch" ||
      sessionState.errorKind === "pref");
  const restoreErrorKey =
    sessionState.errorKind === "storage"
      ? sessionState.errorCode === "cancelled"
        ? "connection.keychainCancelled"
        : sessionState.errorCode === "denied"
          ? "connection.keychainDenied"
          : sessionState.errorCode === "locked"
            ? "connection.keychainLocked"
            : sessionState.errorCode === "unavailable"
              ? "connection.keychainUnavailable"
              : sessionState.errorCode === "missing_entitlement"
                ? "connection.keychainMissingEntitlement"
                : sessionState.errorCode === "migrate"
                  ? "connection.keychainMigrateFailed"
                  : "connection.keychainReadFailed"
      : null;
  const restoreErrorMessage = restoreErrorKey
    ? t(restoreErrorKey)
    : sessionState.error;

  const renderLogin = () => (
    <div className="connection-panel connection-panel-login" role="dialog" aria-modal={blocking || undefined} aria-label={L("登录 Server", "Sign in to Server")}>
      {brandHead("Xgrass")}
      {sessionState.notice ? <div className="connection-notice">{sessionState.notice}</div> : null}
      {restoreReadError && restoreErrorMessage ? (
        <div className="connection-error">{restoreErrorMessage}</div>
      ) : null}
      {restoreReadError ? (
        <button
          type="button"
          className="connection-secondary connection-submit"
          disabled={accountBusy !== null || sessionState.busy}
          onClick={() => void retryRestore()}
        >
          {accountBusy === "retry" ? <LoaderCircle size={14} className="connection-spin" /> : <RefreshCw size={14} />}
          {t("connection.retryRead")}
        </button>
      ) : null}
      <form
        className="connection-login-form"
        onSubmit={(event) => {
          event.preventDefault();
          void submitAuth();
        }}
      >
        <label className="connection-field">
          <span>{L("邮箱", "Email")}</span>
          <div className="connection-input-wrap">
            <Mail className="connection-input-icon" size={16} />
            <input
              className="connection-input"
              type="email"
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              autoComplete="username"
              disabled={sessionState.busy}
            />
          </div>
        </label>
        <label className="connection-field">
          <span>{L("密码", "Password")}</span>
          <div className="connection-input-wrap">
            <LockKeyhole className="connection-input-icon" size={16} />
            <input
              className="connection-input"
              type={showPassword ? "text" : "password"}
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete={authMode === "register" ? "new-password" : "current-password"}
              disabled={sessionState.busy}
            />
            <button
              type="button"
              className="connection-reveal"
              onClick={() => setShowPassword((value) => !value)}
              aria-label={showPassword ? L("隐藏密码", "Hide password") : L("显示密码", "Show password")}
            >
              {showPassword ? <EyeOff size={16} /> : <Eye size={16} />}
            </button>
          </div>
        </label>
        {authMode === "register" ? (
          <label className="connection-field">
            <span>{L("邀请码（必填）", "Invite code (required)")}</span>
            <div className="connection-input-wrap">
              <Ticket className="connection-input-icon" size={16} />
              <input
                className="connection-input"
                value={inviteCode}
                onChange={(event) => setInviteCode(event.target.value)}
                placeholder="XG-XXXXXXXX"
                autoComplete="off"
                disabled={sessionState.busy}
              />
            </div>
          </label>
        ) : null}
        {formError ? <div className="connection-error">{formError}</div> : null}
        <button
          type="submit"
          className="connection-primary connection-submit"
          disabled={sessionState.busy}
        >
          {sessionState.busy ? (
            <LoaderCircle size={14} className="connection-spin" />
          ) : authMode === "register" ? (
            <UserPlus size={14} />
          ) : (
            <LogIn size={14} />
          )}
          {sessionState.busy
            ? L("请稍候…", "Please wait…")
            : authMode === "register"
              ? L("注册", "Register")
              : L("登录", "Sign in")}
        </button>
        {showLoginServerTest(sessionState) ? (
          <>
            <button
              type="button"
              className="connection-secondary connection-submit"
              disabled={Boolean(serverTest?.busy) || sessionState.busy}
              onClick={() =>
                void runServerTest(
                  isTauri ? sessionState.serverUrl : undefined,
                  setServerTest,
                )
              }
            >
              {serverTest?.busy ? (
                <LoaderCircle size={14} className="connection-spin" />
              ) : (
                <Globe size={14} />
              )}
              {L("测试连接", "Test connection")}
            </button>
            {renderTestResult(serverTest)}
          </>
        ) : null}
      </form>
      <button type="button" className="connection-link connection-auth-switch" onClick={switchAuthMode} disabled={sessionState.busy}>
        {authMode === "register"
          ? L("已有账号？返回登录", "Already have an account? Sign in")
          : L("没有账号？注册", "No account? Register")}
      </button>
      {sessionState.devEditable ? (
        <details className="connection-server-details">
          <summary>{L("Server 地址", "Server URL")}</summary>
          <div className="connection-field">
            <div className="connection-input-wrap">
              <Globe className="connection-input-icon" size={16} />
              <input
                className="connection-input"
                aria-label={L("Server 地址", "Server URL")}
                value={serverDraft}
                onChange={(event) => setServerDraft(event.target.value)}
                placeholder={DEV_DEFAULT_SERVER_URL}
                autoComplete="off"
                disabled={sessionState.busy}
              />
            </div>
            <div className="connection-row">
              <button
                type="button"
                className="connection-secondary"
                disabled={sessionState.busy}
                onClick={() => {
                  setServerEditError(null);
                  void saveDevServerUrl();
                }}
              >
                {L("保存地址", "Save URL")}
              </button>
              <button
                type="button"
                className="connection-secondary"
                disabled={Boolean(draftTest?.busy) || sessionState.busy}
                onClick={() => void runServerTest(serverDraft, setDraftTest)}
              >
                {draftTest?.busy ? (
                  <LoaderCircle size={14} className="connection-spin" />
                ) : (
                  <Globe size={14} />
                )}
                {L("测试地址", "Test URL")}
              </button>
              <span className="connection-key-meta">
                {L(
                  `当前 ${sessionState.serverUrl}；修改后需要重新登录`,
                  `Current ${sessionState.serverUrl}; changing it requires signing in again`,
                )}
              </span>
            </div>
            {renderTestResult(draftTest)}
            {serverEditError ? <div className="connection-error">{serverEditError}</div> : null}
          </div>
        </details>
      ) : null}
      <div className="connection-login-divider" />
      <button
        type="button"
        className="connection-secondary connection-submit"
        onClick={() => session.showOtherConnections(true)}
      >
        {L("选择其他连接方式", "Choose another connection")}
      </button>
    </div>
  );

  const renderChecking = () => (
    <div className="connection-panel connection-panel-login" role="dialog" aria-modal={blocking || undefined} aria-label={L("正在检查连接", "Checking connection")}>
      {brandHead("Xgrass")}
      <div className="connection-checking" role="status">
        <LoaderCircle size={20} className="connection-spin" />
        <span>{L("正在检查连接…", "Checking connection…")}</span>
      </div>
      <button
        type="button"
        className="connection-secondary connection-submit"
        onClick={() => session.showOtherConnections(true)}
      >
        {L("选择其他连接方式", "Choose another connection")}
      </button>
    </div>
  );

  const renderAccount = () => {
    const user = sessionState.user;
    const isChecking = sessionState.status === "checking" || Boolean(sessionState.connectingHarnessId);
    const isError = sessionState.status === "error";
    const kind = sessionState.errorKind;
    const hasKeys = accountKeys.length > 0;
    const localHarnessId = sidecarInfo?.harness_id?.trim() ?? "";
    const localRowVisible =
      isTauri &&
      (Boolean(localHarnessId) ||
        sidecarState.phase === "connecting" ||
        sidecarState.phase === "ready" ||
        sidecarState.phase === "failed");
    const localKey = localHarnessId
      ? accountKeys.find((key) => key.harness_id?.trim() === localHarnessId)
      : undefined;
    const otherAccountKeys = localHarnessId
      ? accountKeys.filter((key) => key.harness_id?.trim() !== localHarnessId)
      : localRowVisible
        ? accountKeys.filter((key) => !key.local)
        : accountKeys;
    const hasDevices = localRowVisible || accountKeys.length > 0;
    const showDeviceList = Boolean(user) && hasDevices;
    const canSwitch = kind === "target" || kind === "identity" || kind === "protocol" || kind === "cert";
    const primaryKey =
      sessionState.target?.harnessId
        ? accountKeys.find((key) => key.harness_id === sessionState.target?.harnessId)
        : undefined;
    const localDisplayName =
      localKey && (localKey.harness_name ?? "").trim()
        ? deviceDisplayName(localKey, accountKeys)
        : L("这台电脑", "This computer");
    const localAccountActive = Boolean(
      localKey &&
        connection &&
        connection.accountBound &&
        connection.id === localKey.harness_id &&
        connection.tokenKind === "api",
    );
    const localRowActive = localChatReady || localAccountActive;
    const localKeyBusy = Boolean(
      localKey &&
        (accountBusy === localKey.harness_id ||
          sessionState.connectingHarnessId === localKey.harness_id),
    );
    const localBusy = connectingRow === "local:sidecar" || localKeyBusy;
    const localStatusLabel =
      localBusy ? null : localRowActive ? (
        L("已连接", "Connected")
      ) : localBootstrapActive ? (
        L("需要聊天 Key", "Chat key required")
      ) : sidecarState.phase === "connecting" ? (
        L("启动中…", "Starting…")
      ) : sidecarState.phase === "failed" ? (
        L("重试", "Retry")
      ) : sidecarState.phase === "ready" ? (
        L("可连接", "Available")
      ) : null;
    const showChooseHint = isError && kind === "choose" && hasKeys;
    const localErrorCopy = (message: string) => formatDeviceConnectError(message);
    const sessionErrorText = showChooseHint
      ? L("点击下方设备以连接", "Select a device below to connect")
      : sessionState.error
        ? localErrorCopy(sessionState.error)
        : null;
    const accountErrorText = accountError ? localErrorCopy(accountError) : null;
    const extraAccountError =
      accountErrorText && accountErrorText !== sessionErrorText ? accountErrorText : null;
    const renderRelayAction = (key: ClaimedKey) =>
      key.relay_status && key.relay_status !== "disabled" ? (
        <button
          type="button"
          className="connection-icon-btn"
          disabled={relayPolicyBusy === key.harness_id}
          title={
            key.relay_status === "revoked"
              ? L("重新批准（不代替本机同意）", "Re-approve (does not replace local consent)")
              : L("撤销此设备的远程访问", "Revoke remote access for this device")
          }
          aria-label={key.relay_status === "revoked" ? L("重新批准", "Re-approve") : L("撤销远程访问", "Revoke relay")}
          onClick={() => void changeRelayPolicy(key)}
        >
          {relayPolicyBusy === key.harness_id ? (
            <LoaderCircle size={13} className="connection-spin" />
          ) : key.relay_status === "revoked" ? (
            <KeyRound size={13} />
          ) : (
            <Ban size={13} />
          )}
        </button>
      ) : null;
    return (
      <div className="connection-panel connection-panel-account" role="dialog" aria-modal={blocking || undefined} aria-label={L("账号与设备", "Account & devices")}>
        <header className="connection-panel-head">
          <div className="connection-brand connection-brand-row">
            <span className="connection-brand-mark" aria-hidden="true">
              <BrandMark size={38} />
            </span>
            <div>
              <h2>Xgrass</h2>
              {user ? <p className="connection-panel-current">{user.email}</p> : null}
            </div>
          </div>
          <div className="connection-account-head-actions">
            {user || sessionState.hasSession ? (
              <button
                type="button"
                className="connection-group-logout"
                disabled={sessionState.busy}
                onClick={() => void logoutAccount()}
              >
                {L("退出登录", "Sign out")}
              </button>
            ) : null}
            {!blocking ? (
              <button type="button" className="dialog-close" onClick={() => onClose?.()} aria-label={L("关闭", "Close")}>
                <X size={16} />
              </button>
            ) : null}
          </div>
        </header>

        {connectionError ? <div className="connection-error">{connectionError}</div> : null}
        {sessionErrorText ? (
          <div className="connection-error">{sessionErrorText}</div>
        ) : null}
        {extraAccountError ? (
          <div className="connection-error">{extraAccountError}</div>
        ) : null}
        {sessionState.keysError ? <div className="connection-error">{sessionState.keysError}</div> : null}
        {relayPolicyError ? <div className="connection-error">{relayPolicyError}</div> : null}

        {isChecking ? (
          <div className="connection-checking" role="status">
            <LoaderCircle size={20} className="connection-spin" />
            <span>
              {sessionState.target
                ? L(`正在连接 ${sessionState.target.label}…`, `Connecting to ${sessionState.target.label}…`)
                : L("正在检查连接…", "Checking connection…")}
            </span>
          </div>
        ) : null}

        {isError && (kind === "network" || kind === "server" || kind === "keys" || kind === "interrupted") && !sessionState.error?.includes("选择设备") ? (
          <div className="connection-row connection-error-actions">
            <button type="button" className="connection-primary" disabled={accountBusy !== null || sessionState.busy} onClick={() => void retryRestore()}>
              {accountBusy === "retry" ? <LoaderCircle size={14} className="connection-spin" /> : <RefreshCw size={14} />}
              {kind === "network" || kind === "server"
                ? L("重试连接", "Retry connection")
                : L("重试", "Retry")}
            </button>
            <button type="button" className="connection-secondary" onClick={onOpenAuth}>
              <KeyRound size={14} /> {L("前往鉴权", "Open Auth")}
            </button>
            <button type="button" className="connection-secondary" onClick={() => session.showOtherConnections(true)}>
              {L("选择其他连接方式", "Other connection")}
            </button>
          </div>
        ) : null}

        {isError && (kind === "target" || kind === "identity" || kind === "protocol" || kind === "cert" || kind === "no-device" || kind === "choose") ? (
          <div className="connection-row connection-error-actions">
            {kind !== "choose" && kind !== "no-device" ? (
              <button type="button" className="connection-primary" disabled={accountBusy !== null} onClick={() => void retryRestore()}>
                {accountBusy === "retry" ? <LoaderCircle size={14} className="connection-spin" /> : <RefreshCw size={14} />}
                {L("重试", "Retry")}
              </button>
            ) : null}
            {canSwitch ? (
              <button
                type="button"
                className="connection-secondary"
                disabled={!hasKeys}
                onClick={() => {
                  const first = accountKeys.find((key) => key.harness_id !== sessionState.target?.harnessId) ?? accountKeys[0];
                  if (first) void switchAccountDevice(first, deviceDisplayName(first, accountKeys));
                }}
              >
                {L("切换设备", "Switch device")}
              </button>
            ) : null}
            <button
              type="button"
              className={
                (kind === "choose" || kind === "no-device") && !hasKeys
                  ? "connection-primary"
                  : "connection-secondary"
              }
              onClick={onOpenAuth}
            >
              <KeyRound size={14} /> {L("前往鉴权", "Open Auth")}
            </button>
            <button type="button" className="connection-secondary" onClick={() => session.showOtherConnections(true)}>
              {L("选择其他连接方式", "Other connection")}
            </button>
          </div>
        ) : null}

        {primaryKey && isError && kind !== "choose" ? (
          <div className="connection-row">
            <button
              type="button"
              className="connection-secondary"
              disabled={accountBusy !== null}
              onClick={() => void switchAccountDevice(primaryKey, deviceDisplayName(primaryKey, accountKeys))}
            >
              {accountBusy === primaryKey.harness_id ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L(`重试连接 ${deviceDisplayName(primaryKey, accountKeys)}`, `Retry ${deviceDisplayName(primaryKey, accountKeys)}`)}
            </button>
          </div>
        ) : null}

        <section className="connection-group">
          <div className="connection-group-head">
            <h3 className="connection-group-title">{L("设备", "Devices")}</h3>
            <div className="connection-group-actions">
              <button
                type="button"
                className="connection-icon-btn"
                aria-label={L("刷新账号设备", "Refresh account devices")}
                title={L("刷新", "Refresh")}
                disabled={sessionState.keysLoading || !user}
                onClick={() => void session.refreshKeys()}
              >
                <RefreshCw size={14} className={sessionState.keysLoading ? "connection-spin" : undefined} />
              </button>
            </div>
          </div>
          {showDeviceList ? (
            <ul className="connection-device-list">
              {localRowVisible ? (
                <li>
                  <div className="connection-device-row" data-current={localRowActive || undefined}>
                    <button
                      type="button"
                      className="connection-device-select"
                      disabled={
                        connectingRow !== null ||
                        accountBusy !== null ||
                        sessionState.connectingHarnessId !== null
                      }
                      title={`${localDisplayName} · ${L("本机", "local")}`}
                      onClick={() => {
                        if (localKey) void switchAccountDevice(localKey, localDisplayName);
                        else void connectLocal();
                      }}
                    >
                      <span className="connection-device-main">
                        <span className="connection-device-name">{localDisplayName}</span>
                        <span className="connection-device-badge">{L("本机", "local")}</span>
                      </span>
                      <span className="connection-device-status" data-active={localRowActive || undefined}>
                        {localBusy ? (
                          <LoaderCircle size={13} className="connection-spin" />
                        ) : (
                          localStatusLabel
                        )}
                      </span>
                    </button>
                    {localKey ? renderRelayAction(localKey) : null}
                  </div>
                </li>
              ) : null}
              {otherAccountKeys.map((key) => {
                const displayName = deviceDisplayName(key, accountKeys);
                const active = Boolean(
                  connection &&
                    connection.accountBound &&
                    connection.id === key.harness_id &&
                    connection.tokenKind === "api",
                );
                const busy = accountBusy === key.harness_id || sessionState.connectingHarnessId === key.harness_id;
                const statusCopy = claimedKeyStatusCopy(claimedKeyConnectionState(key));
                const statusLabel = L(statusCopy.zh, statusCopy.en);
                const sourceCopy = active ? connectionSourceCopy(connection) : null;
                const sourceLabel = sourceCopy ? L(sourceCopy.zh, sourceCopy.en) : null;
                return (
                  <li key={`${key.harness_id}:${key.id}`}>
                    <div className="connection-device-row" data-current={active || undefined}>
                      <button
                        type="button"
                        className="connection-device-select"
                        disabled={
                          accountBusy !== null ||
                          sessionState.connectingHarnessId !== null ||
                          connectingRow !== null
                        }
                        title={[displayName, sourceLabel, key.harness_id, statusLabel]
                          .filter(Boolean)
                          .join(" · ")}
                        onClick={() => void switchAccountDevice(key, displayName)}
                      >
                        <span className="connection-device-main">
                          <span className="connection-device-name">{displayName}</span>
                          {sourceLabel ? (
                            <span className="connection-device-badge">{sourceLabel}</span>
                          ) : null}
                        </span>
                        <span className="connection-device-status" data-active={active || undefined}>
                          {busy ? (
                            <LoaderCircle size={13} className="connection-spin" />
                          ) : active ? (
                            L("已连接", "Connected")
                          ) : (
                            statusLabel
                          )}
                        </span>
                      </button>
                      {renderRelayAction(key)}
                    </div>
                  </li>
                );
              })}
            </ul>
          ) : (
            <div className="connection-empty">
              {sessionState.keysLoading
                ? L("正在加载设备…", "Loading devices…")
                : kind === "no-device"
                  ? L("暂无可用设备，请前往鉴权认领节点 Key。", "No devices yet; open Auth to claim a node key.")
                  : sessionState.user
                    ? L("暂无其他设备", "No other devices")
                    : L("验证账号后显示设备", "Devices appear after account verification")}
            </div>
          )}
        </section>

        <div className="connection-row connection-account-foot">
          <button type="button" className="connection-link" onClick={() => session.showOtherConnections(true)}>
            {L("其他连接方式", "Other connection ways")}
          </button>
        </div>
      </div>
    );
  };

  const renderBody = () => {
    if (showOther) return renderOther();
    // Session check/restore takes priority over the login form so a stored
    // session never flashes login fields before verification.
    if (sessionState.status === "checking") return renderChecking();
    if (sessionState.user || (sessionState.status === "error" && sessionState.hasSession)) {
      return renderAccount();
    }
    return renderLogin();
  };

  const content = renderBody();
  if (blocking) {
    return (
      <div className="connection-gate">
        {content}
        {dialogs}
      </div>
    );
  }
  return (
    <>
      <div
        className={`connection-overlay${overSettings ? " connection-overlay-over-settings" : ""}`}
        role="presentation"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) onClose?.();
        }}
      >
        {content}
      </div>
      {dialogs}
    </>
  );
}
