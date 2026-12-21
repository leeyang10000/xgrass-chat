import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  Ban,
  Check,
  ChevronDown,
  Copy,
  Ellipsis,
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
  type NodeKeyMeta,
  type NodeRelayStatus,
  type NodeStatusResponse,
  type ServerUser,
} from "../serverClient";
import {
  claimedKeyConnectionState,
  deviceDisplayName,
  findLanNode,
  forgetLanNode,
  isLoopbackOrigin,
  lanCandidateFromConnection,
  mergeLanScan,
  normalizeNodeOrigin,
  planCandidates,
  upsertLanNode,
  visibleLanRows,
  visibleServerRows,
  withLanTrusted,
  type ConnectionCandidate,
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
  getSidecarConnectionState,
  restartSidecarAndConnect,
  subscribeSidecarConnectionState,
  syncSidecarConnection,
} from "../sidecarConnection";
import { InfoTip } from "./InfoTip";

export interface LanReauthRequest {
  harnessId: string;
  name: string;
  origin: string;
}

export interface ConnectionPanelProps {
  open: boolean;
  blocking?: boolean;
  connectionError?: string | null;
  onClose?: () => void;
  /** A LAN connection just got a 401 (e.g. SSE): reopen its key dialog. */
  lanReauth?: LanReauthRequest | null;
  onLanReauthConsumed?: () => void;
}

type DialogKind = "local" | "manual" | "server" | "keys" | "lanKey" | "lanCert" | null;

/** While signed in and the panel is open, refresh the account device list. */
const SERVER_KEYS_POLL_MS = 10_000;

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

function describeConnectError(error: unknown): string {
  if (error instanceof HarnessError) {
    if (error.status === 401) return "Key 无效或已撤销（401）";
    if (error.status === 403) return "该凭据没有访问此接口的权限（403）";
    if (error.code === "identity_mismatch") return "节点身份不匹配：已拒绝连接，不会静默切换节点";
    if (error.code === "protocol_mismatch") return "节点协议版本不兼容，请升级另一侧";
    if (error.network) {
      return `无法连接节点（地址不可达或 TLS 证书不受信任）：${error.message}`;
    }
    return error.message || "连接失败";
  }
  return errText(error) || "连接失败";
}

function describeServerError(error: unknown): string {
  if (error instanceof ServerClientError) {
    if (error.code === "invite_required") return "请输入邀请码";
    if (error.code === "invite_invalid") return "邀请码无效";
    if (error.code === "invite_expired") return "邀请码已过期";
    if (error.code === "invite_exhausted") return "邀请码使用次数已用完";
    if (error.code === "invite_revoked") return "邀请码已被撤销";
    if (error.code === "email_taken") return "该邮箱已注册";
    if (error.code === "account_disabled") return "账号已被禁用";
    if (error.status === 401) return "登录会话无效或已过期，请重新登录";
    if (error.status === 429) return "请求过于频繁，请稍后再试";
    if (error.network) return `无法连接 Server：${error.message}`;
    return error.message;
  }
  return errText(error);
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

function sidetrackError(error: unknown): string {
  if (error instanceof HarnessError) return describeConnectError(error);
  if (error instanceof ServerClientError) return describeServerError(error);
  return errText(error) || "连接失败";
}

export function ConnectionPanel({
  open,
  blocking = false,
  connectionError = null,
  onClose,
  lanReauth = null,
  onLanReauthConsumed,
}: ConnectionPanelProps) {
  const { locale } = useLocale();
  const zh = locale !== "en";
  const L = useCallback(
    (zhText: string, enText: string) => (zh ? zhText : enText),
    [zh],
  );
  const isTauri = transport.isTauri;
  // Packaged desktop builds lock the Server origin; only dev builds may edit it.
  const releaseServer = isTauri && import.meta.env.PROD;

  const [connection, setConnection] = useState<NodeConnection | null>(
    transport.getConnection(),
  );
  const [sidecarState, setSidecarState] = useState(getSidecarConnectionState());
  const [actionError, setActionError] = useState<string | null>(null);
  const [connectingRow, setConnectingRow] = useState<string | null>(null);
  const [dialog, setDialog] = useState<DialogKind>(null);
  const [advancedOpen, setAdvancedOpen] = useState(false);

  // Manual direct-connect devices (persisted as JSON).
  const [manualNodes, setManualNodes] = useState<ManualNode[]>([]);
  const [manualDraft, setManualDraft] = useState({
    name: "",
    origin: "",
    token: "",
  });
  const [manualError, setManualError] = useState<string | null>(null);
  const [manualBusy, setManualBusy] = useState(false);
  const [showManualKey, setShowManualKey] = useState(false);

  // Add "this computer" dialog (sidecar, or loopback fallback when already_running).
  const [localAddName, setLocalAddName] = useState("");
  const [localAddOrigin, setLocalAddOrigin] = useState("");
  const [localAddKey, setLocalAddKey] = useState("");
  const [localAddError, setLocalAddError] = useState<string | null>(null);
  const [localAddBusy, setLocalAddBusy] = useState(false);

  // Local node key management dialog.
  const [nodeKeys, setNodeKeys] = useState<NodeKeyMeta[]>([]);
  const [nodeStatus, setNodeStatus] = useState<NodeStatusResponse | null>(null);
  const [relayStatus, setRelayStatus] = useState<NodeRelayStatus | null>(null);
  const [relayBusy, setRelayBusy] = useState(false);
  const [relayError, setRelayError] = useState<string | null>(null);
  const [relayPolicyBusy, setRelayPolicyBusy] = useState<string | null>(null);
  const [relayPolicyError, setRelayPolicyError] = useState<string | null>(null);
  const [newKeyName, setNewKeyName] = useState("");
  const [createdToken, setCreatedToken] = useState<{
    id: string;
    name: string;
    token: string;
  } | null>(null);
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyError, setKeyError] = useState<string | null>(null);
  const [keyNotice, setKeyNotice] = useState<string | null>(null);
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // Server account.
  const [serverUrl, setServerUrl] = useState(() =>
    releaseServer ? RELEASE_SERVER_URL : DEV_DEFAULT_SERVER_URL,
  );
  const [serverUser, setServerUser] = useState<ServerUser | null>(null);
  const [serverBearer, setServerBearer] = useState<string | null>(null);
  const [serverCsrf, setServerCsrf] = useState<string | null>(null);
  const [authMode, setAuthMode] = useState<"login" | "register">("login");
  const [email, setEmail] = useState("");
  const [inviteCode, setInviteCode] = useState("");
  const [password, setPassword] = useState("");
  const [serverBusy, setServerBusy] = useState(false);
  const [serverError, setServerError] = useState<string | null>(null);
  const [serverNotice, setServerNotice] = useState<string | null>(null);
  const [claimInput, setClaimInput] = useState("");
  const [claimedKeys, setClaimedKeys] = useState<ClaimedKey[]>([]);
  const [serverKeysRefreshing, setServerKeysRefreshing] = useState(false);
  const [serverKeysError, setServerKeysError] = useState<string | null>(null);
  const [enrollCode, setEnrollCode] = useState("");
  const [enrollName, setEnrollName] = useState("");
  const [enrollBusy, setEnrollBusy] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  const [showClaimInput, setShowClaimInput] = useState(false);

  // LAN mDNS group (desktop only): live scan list, remembered keys by
  // harness_id, and per-origin pinned certificates.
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

  const initializedServer = useRef(false);
  const initializedManual = useRef(false);
  const lanCandidatesRef = useRef<LanCandidateState[]>([]);
  const lanNodesRef = useRef<SavedLanNode[]>([]);
  const lanTrustedRef = useRef<Record<string, string>>({});
  const lanKeyTargetRef = useRef<LanDialogTarget | null>(null);
  const lanVerifyCacheRef = useRef(new Map<string, LanVerifyResult>());
  const lanScanNowRef = useRef<(() => void) | null>(null);
  const serverKeysRefreshNowRef = useRef<(() => void) | null>(null);
  const serverKeysSyncGen = useRef(0);
  const serverKeysSyncInFlight = useRef(false);
  const connectingRowRef = useRef<string | null>(null);
  const sidecarInfoRef = useRef<SidecarInfo | null>(null);
  const connectionRef = useRef<NodeConnection | null>(connection);
  const serverUserRef = useRef<ServerUser | null>(serverUser);
  const serverPanelOpenRef = useRef(open);

  useEffect(() => transport.subscribeConnection(setConnection), []);
  useEffect(() => subscribeSidecarConnectionState(setSidecarState), []);

  const sidecarInfo: SidecarInfo | null = sidecarState.info;
  connectingRowRef.current = connectingRow;
  sidecarInfoRef.current = sidecarInfo;
  connectionRef.current = connection;
  serverUserRef.current = serverUser;
  serverPanelOpenRef.current = open;
  lanCandidatesRef.current = lanCandidates;
  lanNodesRef.current = lanNodes;
  lanTrustedRef.current = lanTrusted;
  lanKeyTargetRef.current = lanKeyTarget;
  const canManageLocalKeys = Boolean(
    connection?.local &&
      (connection.manageToken || connection.tokenKind === "bootstrap"),
  );
  const sidecarRowActive = Boolean(
    connection?.local && connection.source === "sidecar",
  );
  const sidecarAlreadyRunning =
    sidecarInfo?.status === "already_running" ||
    Boolean(sidecarState.error?.includes("already_running"));

  const localHarnessIds = useMemo(() => {
    const ids: Array<string | null | undefined> = [
      sidecarInfo?.harness_id,
      nodeStatus?.harness_id,
    ];
    if (connection?.local) ids.push(connection.id);
    return ids;
  }, [
    connection?.id,
    connection?.local,
    nodeStatus?.harness_id,
    sidecarInfo?.harness_id,
  ]);

  const serverRows = useMemo(
    () => visibleServerRows(claimedKeys, localHarnessIds),
    [claimedKeys, localHarnessIds],
  );

  const lanVisible = useMemo(() => {
    if (!isTauri) return [];
    return visibleLanRows({
      candidates: lanCandidates,
      connection,
      saved: lanNodes,
      sidecarId: sidecarInfo?.harness_id,
      sidecarOrigin: sidecarInfo?.origin,
    });
  }, [
    isTauri,
    lanCandidates,
    connection,
    lanNodes,
    sidecarInfo?.harness_id,
    sidecarInfo?.origin,
  ]);

  // The panel is the connection gate only when blocking; Escape dismisses a
  // nested dialog first, then (non-blocking) the panel itself.
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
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

  useEffect(() => {
    if (!open) {
      setDialog(null);
    } else {
      setActionError(null);
    }
  }, [open]);

  // Restore persisted manual nodes once.
  useEffect(() => {
    if (!open || initializedManual.current) return;
    initializedManual.current = true;
    void (async () => {
      try {
        let raw: string | null = null;
        if (isTauri) {
          raw = await desktop.prefGet(MANUAL_PREF_KEY);
        } else if (typeof window !== "undefined") {
          raw = window.localStorage.getItem(MANUAL_NODES_KEY);
        }
        if (raw) setManualNodes(parseManualNodes(raw));
      } catch {
        // Ignore malformed/legacy preference data.
      }
    })();
  }, [open, isTauri]);

  // Restore remembered LAN keys and pinned certificates whenever the panel opens.
  useEffect(() => {
    if (!open || !isTauri) return;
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
        // Ignore malformed/legacy preference data.
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [open, isTauri]);

  // Live mDNS scan while the panel is open: scan immediately, then every ~4s.
  // In-flight rounds are skipped instead of piling up; closing stops the loop.
  useEffect(() => {
    if (!open || !isTauri) return;
    let disposed = false;
    let inFlight = false;
    const seed = lanCandidateFromConnection(connectionRef.current);
    const seeded = seed ? [seed] : [];
    lanCandidatesRef.current = seeded;
    setLanCandidates(seeded);
    setLanScanning(false);
    const run = async () => {
      if (disposed || inFlight) return;
      inFlight = true;
      setLanScanning(true);
      try {
        const discovered = await desktop.lanDiscover();
        if (disposed) return;
        const sidecar = sidecarInfoRef.current;
        const filtered = discovered.filter((candidate) => {
          if (!candidate.id || !candidate.origin) return false;
          if (candidate.id === sidecar?.harness_id) return false;
          if (candidate.origin === sidecar?.origin) return false;
          return true;
        });
        setLanCandidates((current) => {
          const active = connectingRowRef.current;
          const preserveIds: string[] = [];
          if (active?.startsWith("lan:")) preserveIds.push(active.slice(4));
          const target = lanKeyTargetRef.current;
          if (target) preserveIds.push(target.harnessId);
          const connected = connectionRef.current;
          if (connected?.source === "lan" && connected.id) {
            preserveIds.push(connected.id);
          }
          const next = mergeLanScan(current, filtered, {
            preserveIds,
            maxMisses: 2,
          });
          lanCandidatesRef.current = next;
          return next;
        });
      } catch {
        // Discovery is best-effort; the next round retries.
      } finally {
        inFlight = false;
        if (!disposed) setLanScanning(false);
      }
    };
    lanScanNowRef.current = () => {
      if (!inFlight) void run();
    };
    void run();
    const interval = window.setInterval(() => {
      if (!inFlight) void run();
    }, 4000);
    return () => {
      disposed = true;
      window.clearInterval(interval);
      lanScanNowRef.current = null;
    };
  }, [open, isTauri]);

  // A 401 on a LAN SSE/meta stream forgot the stored key; reopen the LAN key
  // dialog as a re-authentication prompt.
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

  // Restore Server session / prefs once when the panel opens.
  useEffect(() => {
    if (!open || initializedServer.current) return;
    initializedServer.current = true;
    void (async () => {
      if (isTauri) {
        const savedUrl = releaseServer
          ? RELEASE_SERVER_URL
          : (await desktop.prefGet("server_url"))?.trim() || DEV_DEFAULT_SERVER_URL;
        if (!serverPanelOpenRef.current) return;
        setServerUrl(savedUrl);
        const token = await desktop.secureStoreGet("server_session");
        if (!token || !serverPanelOpenRef.current) return;
        setServerBearer(token);
        try {
          const client = new ServerClient({
            baseUrl: savedUrl,
            bearer: token,
            useCookies: false,
          });
          const me = await client.me();
          if (!serverPanelOpenRef.current) return;
          setServerUser(me.user);
          const keys = await client.listKeys();
          if (!serverPanelOpenRef.current) return;
          setClaimedKeys(keys.keys ?? []);
        } catch (error) {
          if (serverPanelOpenRef.current && error instanceof ServerClientError && error.status === 401) {
            setServerBearer(null);
            await desktop.secureStoreDelete("server_session").catch(() => {});
          }
        }
      } else {
        try {
          const client = new ServerClient({ baseUrl: "", useCookies: true });
          const me = await client.me();
          if (!serverPanelOpenRef.current) return;
          setServerUser(me.user);
          const keys = await client.listKeys();
          if (!serverPanelOpenRef.current) return;
          setClaimedKeys(keys.keys ?? []);
          setServerCsrf(
            typeof document !== "undefined"
              ? document.cookie
                  .split(";")
                  .map((part) => part.trim())
                  .find((part) => part.startsWith("xg_csrf="))
                  ?.slice("xg_csrf=".length) ?? null
              : null,
          );
        } catch {
          // No web session yet: stay on the login form.
        }
      }
    })();
  }, [open, isTauri, releaseServer]);

  const serverClient = useCallback(() => {
    if (isTauri) {
      return new ServerClient({
        baseUrl: releaseServer ? RELEASE_SERVER_URL : serverUrl,
        bearer: serverBearer,
        useCookies: false,
      });
    }
    return new ServerClient({
      baseUrl: "",
      bearer: null,
      csrf: serverCsrf,
      useCookies: true,
    });
  }, [isTauri, releaseServer, serverUrl, serverBearer, serverCsrf]);

  const invalidateServerKeysSync = useCallback(() => {
    serverKeysSyncGen.current += 1;
    serverKeysSyncInFlight.current = false;
    setServerKeysRefreshing(false);
  }, []);

  const fetchClaimedKeys = useCallback(async () => {
    const keys = await serverClient().listKeys();
    return keys.keys ?? [];
  }, [serverClient]);

  const forgetServerSession = useCallback(async () => {
    invalidateServerKeysSync();
    setServerUser(null);
    setServerBearer(null);
    setServerCsrf(null);
    setClaimedKeys([]);
    setServerKeysError(null);
    setServerKeysRefreshing(false);
    if (isTauri) {
      await desktop.secureStoreDelete("server_session").catch(() => {});
    }
  }, [invalidateServerKeysSync, isTauri]);

  const syncServerDevices = useCallback(
    async (fromUser = false): Promise<string | null> => {
      if (serverKeysSyncInFlight.current && !fromUser) return null;
      const gen = ++serverKeysSyncGen.current;
      const accountId = serverUserRef.current?.id ?? null;
      const stillCurrent = () =>
        gen === serverKeysSyncGen.current &&
        serverPanelOpenRef.current &&
        (serverUserRef.current?.id ?? null) === accountId;
      serverKeysSyncInFlight.current = true;
      setServerKeysRefreshing(true);
      if (fromUser) setServerKeysError(null);
      const started = Date.now();
      let errorMessage: string | null = null;
      try {
        const keys = await fetchClaimedKeys();
        if (stillCurrent()) {
          setClaimedKeys(keys);
          setServerKeysError(null);
        }
      } catch (error) {
        if (stillCurrent()) {
          if (error instanceof ServerClientError && error.status === 401) {
            await forgetServerSession();
          } else if (fromUser) {
            errorMessage = describeServerError(error);
            setServerKeysError(errorMessage);
          }
        }
      } finally {
        if (stillCurrent()) {
          const remain = Math.max(0, 400 - (Date.now() - started));
          if (remain > 0) {
            await new Promise<void>((resolve) => {
              window.setTimeout(resolve, remain);
            });
          }
          if (stillCurrent()) {
            serverKeysSyncInFlight.current = false;
            setServerKeysRefreshing(false);
          }
        }
      }
      return errorMessage;
    },
    [fetchClaimedKeys, forgetServerSession],
  );

  // Keep the Server device list current while the panel is open. Closing the
  // panel, logging out or switching accounts invalidates in-flight results.
  useEffect(() => {
    if (!open || !serverUser) {
      serverKeysRefreshNowRef.current = null;
      invalidateServerKeysSync();
      return;
    }
    serverKeysRefreshNowRef.current = () => {
      void syncServerDevices(true);
    };
    void syncServerDevices(false);
    const interval = window.setInterval(() => {
      void syncServerDevices(false);
    }, SERVER_KEYS_POLL_MS);
    return () => {
      serverKeysRefreshNowRef.current = null;
      window.clearInterval(interval);
      invalidateServerKeysSync();
    };
  }, [open, serverUser, syncServerDevices, invalidateServerKeysSync]);

  useEffect(() => {
    if (!open) {
      invalidateServerKeysSync();
    }
  }, [open, invalidateServerKeysSync]);

  const loadLocalNode = useCallback(async (): Promise<NodeStatusResponse | null> => {
    if (!connection?.local) return null;
    const token =
      connection.manageToken ||
      (connection.tokenKind === "bootstrap" ? connection.token : null);
    if (!token) return null;
    setKeyError(null);
    try {
      const list = await transport.nodeKeys();
      setNodeKeys(list.keys ?? []);
      try {
        const status = await transport.nodeStatus();
        setNodeStatus(status);
        try {
          const relay = await transport.nodeRelayStatus();
          setRelayStatus(relay);
          setRelayError(null);
        } catch {
          setRelayStatus(null);
        }
        return status;
      } catch {
        setNodeStatus(null);
        return null;
      }
    } catch (error) {
      setKeyError(describeConnectError(error));
      return null;
    }
  }, [connection]);

  const toggleLocalRelay = useCallback(async () => {
    if (!relayStatus || relayBusy) return;
    if (relayStatus.managed_by_env) return;
    setRelayBusy(true);
    setRelayError(null);
    try {
      const next = await transport.nodeSetRelayEnabled(!relayStatus.enabled);
      setRelayStatus(next);
      if (!next.enabled && connection && !connection.local) {
        transport.disconnectNode("relay_disabled");
      }
    } catch (error) {
      setRelayError(describeConnectError(error));
    } finally {
      setRelayBusy(false);
    }
  }, [relayStatus, relayBusy, connection]);

  const changeOwnerRelayPolicy = useCallback(
    async (key: ClaimedKey) => {
      if (relayPolicyBusy) return;
      setRelayPolicyBusy(key.harness_id);
      setRelayPolicyError(null);
      try {
        const action = key.relay_status === "revoked" ? "approve" : "revoke";
        const client = serverClient();
        try {
          await client.setHarnessRelayPolicy(key.harness_id, {
            action,
            expected_epoch: key.relay_policy_epoch ?? 0,
          });
        } catch (error) {
          if (
            error instanceof ServerClientError &&
            error.status === 409 &&
            action === "revoke"
          ) {
            // Refresh list once to obtain the latest epoch, then retry once.
            const refreshed = await client.listKeys();
            setClaimedKeys(refreshed.keys ?? []);
            const latest = refreshed.keys.find((item) => item.harness_id === key.harness_id);
            if (!latest) throw error;
            await client.setHarnessRelayPolicy(key.harness_id, {
              action,
              expected_epoch: latest.relay_policy_epoch ?? 0,
            });
          } else {
            throw error;
          }
        }
        const refreshed = await client.listKeys();
        setClaimedKeys(refreshed.keys ?? []);
        if (action === "revoke" && connection && connection.id === key.harness_id) {
          transport.disconnectNode("relay_revoked");
        }
      } catch (error) {
        setRelayPolicyError(describeConnectError(error));
      } finally {
        setRelayPolicyBusy(null);
      }
    },
    [relayPolicyBusy, connection, serverClient],
  );

  useEffect(() => {
    if (!open || !canManageLocalKeys) return;
    void loadLocalNode();
  }, [
    open,
    canManageLocalKeys,
    loadLocalNode,
    connection?.origin,
    connection?.tokenKind,
  ]);

  useEffect(() => {
    if (dialog === "keys") return;
    setKeyError(null);
    setKeyNotice(null);
    setRenamingId(null);
  }, [dialog]);

  useEffect(() => {
    if (dialog === "server") return;
    setServerError(null);
    setServerNotice(null);
  }, [dialog]);

  useEffect(() => {
    if (dialog !== "manual") setManualError(null);
    if (dialog !== "local") setLocalAddError(null);
  }, [dialog]);

  useEffect(() => {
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

  // Keep the open LAN key dialog pointed at the node's latest mDNS origin
  // without touching the key being typed or closing the dialog.
  useEffect(() => {
    if (dialog !== "lanKey" || !lanKeyTarget) return;
    const current = lanCandidates.find((candidate) => candidate.id === lanKeyTarget.harnessId);
    if (!current) return;
    if (current.origin === lanKeyTarget.origin && current.name === lanKeyTarget.name) return;
    const next = {
      ...lanKeyTarget,
      name: current.name || lanKeyTarget.name,
      origin: current.origin,
    };
    lanKeyTargetRef.current = next;
    setLanKeyTarget(next);
  }, [dialog, lanCandidates, lanKeyTarget]);

  const persistManualNodes = async (nodes: ManualNode[]) => {
    const raw = JSON.stringify(nodes);
    if (isTauri) {
      await desktop.prefSet(MANUAL_PREF_KEY, raw);
    } else if (typeof window !== "undefined") {
      window.localStorage.setItem(MANUAL_NODES_KEY, raw);
    }
  };

  const copyText = async (text: string, id: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(
        () => setCopiedId((current) => (current === id ? null : current)),
        1200,
      );
    } catch {
      setKeyError(L("复制失败：请手动选择文本复制", "Copy failed: select the text manually"));
    }
  };

  const openLocalDialog = () => {
    setLocalAddName("");
    setLocalAddOrigin("");
    setLocalAddKey("");
    setLocalAddError(null);
    setShowManualKey(false);
    setDialog("local");
  };

  const openManualDialog = (prefill?: {
    name?: string;
    origin?: string;
    token?: string;
  }) => {
    setManualDraft({
      name: prefill?.name ?? "",
      origin: prefill?.origin ?? "",
      token: prefill?.token ?? "",
    });
    setShowManualKey(false);
    setManualError(null);
    setDialog("manual");
  };

  const openServerDialog = () => {
    setAdvancedOpen(false);
    setServerError(null);
    setServerNotice(null);
    if (isTauri && canManageLocalKeys) void loadLocalNode();
    setDialog("server");
  };

  const openKeysDialog = () => {
    setKeyError(null);
    setKeyNotice(null);
    setRenamingId(null);
    setDialog("keys");
    void loadLocalNode();
  };

  const connectSidecar = async (options: { label?: string; closeAfter?: boolean } = {}) => {
    setActionError(null);
    setConnectingRow("local:sidecar");
    try {
      await syncSidecarConnection();
      const state = getSidecarConnectionState();
      if (state.phase === "failed") {
        throw new Error(state.error || L("本机 sidecar 启动失败", "Local sidecar failed to start"));
      }
      const label = options.label?.trim();
      if (label && state.info?.origin && state.info.token) {
        const info = state.info;
        await transport.configureNode({
          origin: info.origin,
          token: info.token,
          tokenKind: info.token_kind === "bootstrap" ? "bootstrap" : "api",
          harnessId: info.harness_id,
          protocolVersion: info.protocol_version,
          label,
          local: true,
          source: "sidecar",
          manageToken: info.manage_token ?? null,
          skipMetaVerify: info.token_kind === "bootstrap",
        });
      }
      if (options.closeAfter !== false && !blocking) onClose?.();
    } catch (error) {
      setActionError(describeConnectError(error));
    } finally {
      setConnectingRow((current) => (current === "local:sidecar" ? null : current));
    }
  };

  const submitLocalAdd = async () => {
    if (localAddBusy) return;
    setLocalAddError(null);
    setLocalAddBusy(true);
    try {
      if (sidecarAlreadyRunning) {
        const origin = normalizeNodeOrigin(localAddOrigin);
        if (!isLoopbackOrigin(origin)) {
          throw new Error(
            L(
              "请输入本机回环地址（127.0.0.1 / localhost）",
              "Enter a loopback address (127.0.0.1 / localhost)",
            ),
          );
        }
        const token = localAddKey.trim();
        if (!token) throw new Error(L("请输入节点 key", "Enter a node key"));
        const tokenKind = token.startsWith("xgb_") ? "bootstrap" : "api";
        const label = localAddName.trim() || L("这台电脑", "This computer");
        await transport.configureNode({
          origin,
          token,
          tokenKind,
          local: true,
          label,
          source: "sidecar",
          manageToken: tokenKind === "bootstrap" ? token : null,
          skipMetaVerify: tokenKind === "bootstrap",
        });
      } else {
        if (sidecarState.phase === "failed") {
          await restartSidecarAndConnect();
        } else {
          await syncSidecarConnection();
        }
        const state = getSidecarConnectionState();
        if (state.phase === "failed") {
          throw new Error(
            state.error || L("本机 sidecar 启动失败", "Local sidecar failed to start"),
          );
        }
        const label = localAddName.trim();
        if (label && state.info?.origin && state.info.token) {
          const info = state.info;
          await transport.configureNode({
            origin: info.origin,
            token: info.token,
            tokenKind: info.token_kind === "bootstrap" ? "bootstrap" : "api",
            harnessId: info.harness_id,
            protocolVersion: info.protocol_version,
            label,
            local: true,
            source: "sidecar",
            manageToken: info.manage_token ?? null,
            skipMetaVerify: info.token_kind === "bootstrap",
          });
        }
      }
      setDialog(null);
      if (!blocking) onClose?.();
    } catch (error) {
      setLocalAddError(describeConnectError(error));
    } finally {
      setLocalAddBusy(false);
    }
  };

  const selectManualNode = async (node: ManualNode) => {
    setActionError(null);
    setConnectingRow(`manual:${node.id}`);
    try {
      const origin = normalizeNodeOrigin(node.origin);
      const token = node.token.trim();
      if (!token) throw new Error(L("请输入节点 key", "Enter a node key"));
      const tokenKind = token.startsWith("xgb_") ? "bootstrap" : "api";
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
      if (!blocking) onClose?.();
    } catch (error) {
      setActionError(describeConnectError(error));
    } finally {
      setConnectingRow((current) => (current === `manual:${node.id}` ? null : current));
    }
  };

  const submitManualAdd = async () => {
    if (manualBusy) return;
    setManualError(null);
    setManualBusy(true);
    try {
      const origin = normalizeNodeOrigin(manualDraft.origin);
      const token = manualDraft.token.trim();
      if (!token) throw new Error(L("请输入节点 key", "Enter a node key"));
      const name = manualDraft.name.trim() || origin;
      const tokenKind = token.startsWith("xgb_") ? "bootstrap" : "api";
      const local = isLoopbackOrigin(origin);
      await transport.configureNode({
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
      setDialog(null);
      if (!blocking) onClose?.();
    } catch (error) {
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

  const lanTargetFromCandidate = (candidate: {
    id: string;
    name: string;
    origin: string;
  }): LanDialogTarget => ({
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
    updateLanNodes((current) => upsertLanNode(current, entry));
    await rememberLanNode(entry).catch(() => {});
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

  const openLanKeyDialog = (
    target: LanDialogTarget,
    options: { error?: string | null } = {},
  ) => {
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
    setActionError(null);
    setConnectingRow(`lan:${target.harnessId}`);
    try {
      const origin = normalizeNodeOrigin(target.origin);
      const token = saved.token;
      const caPem = lanTrustedRef.current[origin] ?? null;
      await transport.configureNode({
        origin,
        token,
        tokenKind: "api",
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
      setDialog(null);
      if (!blocking) onClose?.();
    } catch (error) {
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
      setConnectingRow((current) =>
        current === `lan:${target.harnessId}` ? null : current,
      );
    }
  };

  const proceedAfterLanVerified = async (target: LanDialogTarget) => {
    const saved = findLanNode(lanNodesRef.current, target.harnessId);
    if (saved?.token) {
      await selectSavedLan(target, saved);
      return;
    }
    openLanKeyDialog(target);
  };

  const showLanCertificateIssue = (
    target: LanDialogTarget,
    verdict: LanVerifyResult,
  ) => {
    const issue: LanCertIssue = {
      ...target,
      message: verdict.message,
      certificatePem: verdict.certificatePem ?? null,
      error: null,
    };
    setLanCertIssue(issue);
    setLanCertBusy(false);
    setDialog("lanCert");
  };

  const handleLanRow = async (candidate: LanCandidateState) => {
    if (connectingRow !== null) return;
    setActionError(null);
    const target = lanTargetFromCandidate(candidate);
    const verdict = await verifyLanOrigin(target.origin);
    if (!verdict.ok) {
      if (verdict.kind === "certificate") {
        showLanCertificateIssue(target, verdict);
      } else {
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
    try {
      const token = lanKeyInput.trim();
      if (!token) {
        setLanKeyError(L("请输入节点 key", "Enter a node key"));
        return;
      }
      const target = lanKeyTargetRef.current ?? lanKeyTarget;
      const verdict = await verifyLanOrigin(target.origin);
      if (!verdict.ok) {
        if (verdict.kind === "certificate") {
          showLanCertificateIssue(target, verdict);
        } else {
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
        tokenKind: "api",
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
      setDialog(null);
      if (!blocking) onClose?.();
    } catch (error) {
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
        (error): LanVerifyResult => ({
          ok: false,
          kind: "unreachable",
          message: errText(error),
        }),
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

  const createLocalKey = async () => {
    if (keyBusy) return;
    setKeyBusy(true);
    setKeyError(null);
    setKeyNotice(null);
    try {
      const name = newKeyName.trim() || L("新 key", "New key");
      const created = await transport.nodeCreateKey(name);
      setCreatedToken({
        id: created.key.id,
        name: created.key.name,
        token: created.token,
      });
      setNewKeyName("");
      setKeyNotice(
        L(
          "已创建 key；原值只显示这一次，请立即复制保存。",
          "Key created; its value is shown once, copy it now.",
        ),
      );
      await loadLocalNode();
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const useCreatedKeyForLocal = async () => {
    if (!createdToken || !connection) return;
    setKeyBusy(true);
    setKeyError(null);
    try {
      await transport.configureNode({
        origin: connection.origin,
        token: createdToken.token,
        tokenKind: "api",
        harnessId: connection.id,
        protocolVersion: connection.protocolVersion,
        local: true,
        label: L("这台电脑", "This computer"),
        source: "sidecar",
        manageToken: connection.manageToken ?? sidecarInfo?.manage_token ?? null,
      });
      setCreatedToken(null);
      setDialog(null);
      if (!blocking) onClose?.();
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const revealLocalKey = async (id: string) => {
    setKeyError(null);
    try {
      const revealed = await transport.nodeRevealKey(id);
      await copyText(revealed.token, id);
      setKeyNotice(L("已复制 key 原值（仅本机管理）", "Copied the key value (local management only)"));
    } catch (error) {
      setKeyError(describeConnectError(error));
    }
  };

  const startRename = (key: NodeKeyMeta) => {
    setRenamingId(key.id);
    setRenameValue(key.name);
    setKeyError(null);
  };

  const commitRename = async (key: NodeKeyMeta) => {
    if (keyBusy) return;
    const next = renameValue.trim();
    if (!next || next === key.name) {
      setRenamingId(null);
      return;
    }
    setKeyBusy(true);
    setKeyError(null);
    try {
      await transport.nodeRenameKey(key.id, next);
      setRenamingId(null);
      await loadLocalNode();
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const revokeLocalKey = async (key: NodeKeyMeta) => {
    if (keyBusy) return;
    const confirmed = window.confirm(
      L(
        `撤销 key「${key.name}」？撤销立即生效，Server 列表可能滞后到下次同步。`,
        `Revoke key "${key.name}"? Revocation is immediate; the Server list may lag until the next sync.`,
      ),
    );
    if (!confirmed) return;
    setKeyBusy(true);
    setKeyError(null);
    try {
      await transport.nodeRevokeKey(key.id);
      setKeyNotice(
        L(
          "已撤销该 key；新请求和事件流会立即被拒绝。",
          "Key revoked; new requests and event streams are rejected immediately.",
        ),
      );
      await loadLocalNode();
      if (connection?.tokenKind === "api" && connection.origin) {
        try {
          await transport.probeNodeMeta(connection.origin, connection.token ?? "");
        } catch (error) {
          if (error instanceof HarnessError && error.status === 401) {
            transport.disconnectNode("key_revoked");
            if (isTauri) {
              void restartSidecarAndConnect().catch(() => {});
            }
          }
        }
      }
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const logoutServer = async () => {
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    invalidateServerKeysSync();
    try {
      const client = serverClient();
      await client.logout().catch(() => {});
    } finally {
      invalidateServerKeysSync();
      if (isTauri) {
        await desktop.secureStoreDelete("server_session").catch(() => {});
      }
      setServerUser(null);
      setServerBearer(null);
      setServerCsrf(null);
      setClaimedKeys([]);
      // Logout clears account-associated connection, streams and caches.
      if (connection?.source === "server") {
        transport.disconnectNode("logout");
      }
      setServerBusy(false);
    }
  };

  const refreshClaimedKeys = async (closeAfter = false) => {
    if (!serverUser) return;
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const error = await syncServerDevices(true);
      if (error) setServerError(error);
      else if (closeAfter) setDialog(null);
    } finally {
      setServerBusy(false);
    }
  };

  const submitAuth = async () => {
    if (serverBusy) return;
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const client = serverClient();
      let authBaseUrl = client.getBaseUrl();
      if (isTauri) {
        if (releaseServer) {
          client.setBaseUrl(RELEASE_SERVER_URL);
          setServerUrl(RELEASE_SERVER_URL);
          authBaseUrl = RELEASE_SERVER_URL;
        } else {
          const origin = normalizeNodeOrigin(serverUrl);
          client.setBaseUrl(origin);
          setServerUrl(origin);
          authBaseUrl = origin;
          await desktop.prefSet("server_url", origin).catch(() => {});
        }
      }
      const invite = inviteCode.trim();
      if (authMode === "register" && !invite) {
        setServerError(L("请输入邀请码", "Enter an invite code"));
        return;
      }
      const result =
        authMode === "register"
          ? await client.register(
              email.trim(),
              password,
              invite,
              isTauri ? "desktop" : "web",
            )
          : await client.login(email.trim(), password, isTauri ? "desktop" : "web");
      if (isTauri && result.token) {
        setServerBearer(result.token);
        await desktop.secureStoreSet("server_session", result.token);
      }
      if (!isTauri && result.csrf_token) {
        setServerCsrf(result.csrf_token);
      }
      invalidateServerKeysSync();
      setServerUser(result.user);
      serverUserRef.current = result.user;
      setPassword("");
      if (authMode === "register") setInviteCode("");

      let enrolledNow = false;
      let status = nodeStatus;
      if (isTauri && canManageLocalKeys) {
        if (!status) status = await loadLocalNode();
        if (!status?.enrolled) {
          const sessionToken = result.token || serverBearer;
          if (!sessionToken) {
            throw new Error(
              L("登录会话缺失，请重新登录", "Missing login session; sign in again"),
            );
          }
          await transport.nodeLoginServer({
            serverUrl: authBaseUrl,
            sessionToken,
            name: L("这台电脑", "This computer"),
          });
          enrolledNow = true;
          await loadLocalNode();
        }
      }
      const keys = await client.listKeys();
      if (serverPanelOpenRef.current && serverUserRef.current?.id === result.user.id) {
        setClaimedKeys(keys.keys ?? []);
      }
      setDialog(null);
      if (enrolledNow) {
        await syncSidecarConnection();
        const state = getSidecarConnectionState();
        if (state.phase === "failed") {
          setActionError(
            state.error || L("本机 sidecar 启动失败", "Local sidecar failed to start"),
          );
        } else if (!blocking) {
          onClose?.();
        }
      }
    } catch (error) {
      setServerError(sidetrackError(error));
    } finally {
      setServerBusy(false);
    }
  };

  const enrollCurrentComputer = async () => {
    if (serverBusy) return;
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      if (!isTauri) throw new Error(L("仅桌面应用可用", "Desktop app only"));
      const sessionToken = serverBearer;
      if (!sessionToken) {
        throw new Error(
          L("登录会话缺失，请重新登录", "Missing login session; sign in again"),
        );
      }
      const baseUrl = releaseServer
        ? RELEASE_SERVER_URL
        : normalizeNodeOrigin(serverUrl);
      const name = enrollName.trim() || L("这台电脑", "This computer");
      await transport.nodeLoginServer({
        serverUrl: baseUrl,
        sessionToken,
        name,
      });
      const client = serverClient();
      await loadLocalNode();
      const keys = await client.listKeys();
      setClaimedKeys(keys.keys ?? []);
      setDialog(null);
      await syncSidecarConnection();
      const state = getSidecarConnectionState();
      if (state.phase === "failed") {
        setActionError(
          state.error || L("本机 sidecar 启动失败", "Local sidecar failed to start"),
        );
      } else if (!blocking) {
        onClose?.();
      }
    } catch (error) {
      setServerError(sidetrackError(error));
    } finally {
      setServerBusy(false);
    }
  };

  const enrollLocalNode = async () => {
    if (enrollBusy) return;
    setEnrollBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const origin = normalizeNodeOrigin(
        releaseServer ? RELEASE_SERVER_URL : serverUrl,
      );
      const code = enrollCode.trim();
      if (!code) throw new Error(L("请输入一次性登记码", "Enter the one-time enrollment code"));
      if (!releaseServer) {
        await desktop
          .prefGet("server_url")
          .then((existing) => {
            if (!existing) void desktop.prefSet("server_url", origin).catch(() => {});
          })
          .catch(() => {});
      }
      await transport.nodeEnroll({ server_url: origin, code });
      setEnrollCode("");
      setServerNotice(L("已登记这台电脑。", "This computer enrolled."));
      await loadLocalNode();
    } catch (error) {
      setServerError(describeConnectError(error));
    } finally {
      setEnrollBusy(false);
    }
  };

  const claimKey = async () => {
    const value = claimInput.trim();
    if (!value || serverBusy) return;
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const client = serverClient();
      await client.claimKey(value);
      setClaimInput("");
      const keys = await client.listKeys();
      if (serverPanelOpenRef.current && serverUserRef.current) {
        setClaimedKeys(keys.keys ?? []);
      }
      setServerNotice(L("认领成功。", "Key claimed."));
    } catch (error) {
      if (error instanceof ServerClientError) {
        if (error.code === "claim_conflict") {
          setServerError(L("该 key 已被其他账号认领。", "This key is already claimed by another account."));
        } else if (error.code === "key_not_found") {
          setServerError(
            L(
              "Server 上找不到有效 key：可能尚未同步、已撤销或输入错误。",
              "No active key matches: it may be unsynced, revoked, or mistyped.",
            ),
          );
        } else if (error.status === 401) {
          setServerUser(null);
          if (isTauri) {
            setServerBearer(null);
            await desktop.secureStoreDelete("server_session").catch(() => {});
          }
          setServerError(describeServerError(error));
        } else {
          setServerError(describeServerError(error));
        }
      } else {
        setServerError(describeServerError(error));
      }
    } finally {
      setServerBusy(false);
    }
  };

  const connectClaimedKey = async (key: ClaimedKey, displayName?: string) => {
    setActionError(null);
    setConnectingRow(`server:${key.harness_id}`);
    const label = displayName || deviceDisplayName(key, claimedKeys);
    try {
      const shell = isTauri ? "tauri" : ("web" as const);
      const sidecarInfoForKey: SidecarInfo | null =
        isTauri && sidecarState.info?.status === "ready" && sidecarState.info.origin
          ? sidecarState.info
          : null;
      const sidecar =
        sidecarInfoForKey && sidecarInfoForKey.harness_id === key.harness_id
          ? { harnessId: sidecarInfoForKey.harness_id, origin: sidecarInfoForKey.origin }
          : null;
      const lanCandidates: ConnectionCandidate[] = [];
      if (isTauri) {
        const discovered = await desktop.lanDiscover();
        const matching = discovered
          .filter((candidate) => candidate.id === key.harness_id)
          .slice(0, 3);
        const deadline = Date.now() + 3000;
        for (const candidate of matching) {
          if (Date.now() > deadline) break;
          const verdict = await verifyLanOrigin(candidate.origin);
          if (verdict.kind === "certificate") {
            throw new Error(
              L(
                `局域网节点证书校验失败，已停止连接：${verdict.message}`,
                `LAN node certificate verification failed; connection stopped: ${verdict.message}`,
              ),
            );
          }
          if (verdict.ok) {
            lanCandidates.push({
              kind: "lan",
              origin: candidate.origin,
              verified: true,
            });
          }
        }
      }
      const relayApiBase = isTauri
        ? releaseServer
          ? RELEASE_SERVER_URL
          : serverUrl
        : "";
      const candidates = planCandidates({
        shell: shell as "tauri" | "web",
        selectedNode: {
          id: key.harness_id,
          name: label,
          relayEndpoint: key.relay_endpoint ?? null,
          localHint: key.local,
          keyId: key.id,
        },
        sidecar,
        lanCandidates,
      });
      if (candidates.length === 0) {
        // Never fall back to a manual editable address or store the Server
        // key for another origin. Report "no available address" without
        // guessing whether relay is enabled.
        throw new Error(L("暂无可用地址", "No usable address yet"));
      }
      let lastError: unknown = null;
      for (const candidate of candidates) {
        try {
          await transport.configureNode({
            origin: candidate.origin,
            token: key.token,
            tokenKind: "api",
            harnessId: key.harness_id,
            protocolVersion: 1,
            label,
            local: candidate.kind === "sidecar",
            source:
              candidate.kind === "relay"
                ? "relay"
                : candidate.kind === "lan"
                  ? "lan"
                  : candidate.kind === "sidecar"
                    ? "sidecar"
                    : "manual",
            keyId: key.id,
            relayApiBase,
            manageToken:
              candidate.kind === "sidecar" ? sidecarInfoForKey?.manage_token ?? null : null,
            trustedCa:
              candidate.kind === "lan"
                ? lanTrustedRef.current[normalizeNodeOrigin(candidate.origin)] ?? null
                : null,
          });
          lastError = null;
          if (!blocking) onClose?.();
          return;
        } catch (error) {
          lastError = error;
          const network = error instanceof HarnessError && error.network;
          if (network && candidate.kind === "sidecar") {
            // Loopback sidecar not reachable: continue to LAN/relay candidate.
            continue;
          }
          if (network && candidate.kind === "lan") {
            throw new Error(
              L(
                "局域网节点的 TLS 证书不被当前 WebView 信任或连接中断，未回退到其他节点。",
                "The LAN node TLS certificate is not trusted by this WebView or the connection dropped; no silent fallback.",
              ),
            );
          }
          // Auth, identity, protocol, cert or relay failures are terminal.
          throw error;
        }
      }
      if (lastError) throw lastError;
    } catch (error) {
      setActionError(describeConnectError(error));
    } finally {
      setConnectingRow((current) =>
        current === `server:${key.harness_id}` ? null : current,
      );
    }
  };

  if (!open) return null;

  const currentLabel = connection
    ? `${connection.label} · ${connection.origin}`
    : L("未连接", "Not connected");

  const renderDialog = (
    title: string,
    body: ReactNode,
    actions: ReactNode,
  ) =>
    createPortal(
      <div
        className="connection-subdialog-overlay"
        role="presentation"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) setDialog(null);
        }}
      >
        <div
          className="connection-subdialog"
          role="dialog"
          aria-modal="true"
          aria-label={title}
        >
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
          L("添加这台电脑", "Add this computer"),
          <>
            {sidecarAlreadyRunning ? (
              <>
                <label className="connection-field">
                  <span>{L("名称（可选）", "Name (optional)")}</span>
                  <input
                    className="connection-input"
                    value={localAddName}
                    onChange={(event) => setLocalAddName(event.target.value)}
                    placeholder={L("这台电脑", "This computer")}
                    maxLength={80}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void submitLocalAdd();
                    }}
                  />
                </label>
                <label className="connection-field">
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
                </label>
                <div className="connection-field">
                  <span>{L("节点 key（xg_…）", "Node key (xg_…)")}</span>
                  <div className="connection-input-wrap">
                    <KeyRound className="connection-input-icon" size={16} />
                    <input
                      className="connection-input"
                      aria-label={L("节点 key", "Node key")}
                      type={showManualKey ? "text" : "password"}
                      value={localAddKey}
                      onChange={(event) => setLocalAddKey(event.target.value)}
                      placeholder="xg_..."
                      autoComplete="off"
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void submitLocalAdd();
                      }}
                    />
                    <button
                      type="button"
                      className="connection-reveal"
                      onClick={() => setShowManualKey((value) => !value)}
                      aria-label={
                        showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")
                      }
                    >
                      {showManualKey ? <EyeOff size={16} /> : <Eye size={16} />}
                    </button>
                  </div>
                </div>
              </>
            ) : (
              <>
                <label className="connection-field">
                  <span>{L("名称（可选）", "Name (optional)")}</span>
                  <input
                    className="connection-input"
                    value={localAddName}
                    onChange={(event) => setLocalAddName(event.target.value)}
                    placeholder={L("这台电脑", "This computer")}
                    maxLength={80}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void submitLocalAdd();
                    }}
                  />
                </label>
                {sidecarState.phase === "failed" && sidecarState.error ? (
                  <div className="connection-error">{sidecarState.error}</div>
                ) : null}
              </>
            )}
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
              {localAddBusy ? (
                <LoaderCircle size={14} className="connection-spin" />
              ) : null}
              {sidecarAlreadyRunning
                ? L("保存", "Save")
                : sidecarState.phase === "failed"
                  ? L("重试", "Retry")
                  : L("连接", "Connect")}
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
                {L("节点 key（xg_…）", "Node key (xg_…)")}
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
                  placeholder="xg_..."
                  autoComplete="off"
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitManualAdd();
                  }}
                />
                <button
                  type="button"
                  className="connection-reveal"
                  onClick={() => setShowManualKey((value) => !value)}
                  aria-label={
                    showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")
                  }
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
          L("局域网 key", "LAN key"),
          <>
            <div className="connection-field">
              <span>{L("节点", "Node")}</span>
              <div className="connection-readonly">{lanKeyTarget.name}</div>
            </div>
            <div className="connection-field">
              <span>{L("节点地址", "Node address")}</span>
              <div className="connection-readonly">
                {compactOrigin(lanKeyTarget.origin)}
              </div>
            </div>
            <div className="connection-field">
              <span className="connection-field-label">
                {L("节点 key（xg_…）", "Node key (xg_…)")}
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
                  placeholder="xg_..."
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
                  aria-label={
                    showLanKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")
                  }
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
            {lanCertIssue.error ? (
              <div className="connection-error">{lanCertIssue.error}</div>
            ) : null}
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
              {lanCertBusy ? (
                <LoaderCircle size={14} className="connection-spin" />
              ) : null}
              {L("信任此节点", "Trust this node")}
            </button>
          </>,
        )
      : null;

  const serverEnrollOnly = Boolean(
    serverUser && isTauri && canManageLocalKeys && !nodeStatus?.enrolled,
  );
  const serverDialog =
    dialog === "server"
      ? renderDialog(
          serverUser
            ? L("Server 登记", "Server enrollment")
            : L("登录 Server", "Sign in to Server"),
          <>
            {serverUser ? (
              serverEnrollOnly ? (
                <div className="connection-field">
                  <span>{L("名称（可选）", "Name (optional)")}</span>
                  <input
                    className="connection-input"
                    value={enrollName}
                    onChange={(event) => setEnrollName(event.target.value)}
                    placeholder={L("这台电脑", "This computer")}
                    maxLength={80}
                  />
                </div>
              ) : null
            ) : (
              <>
                {isTauri && !releaseServer ? (
                  <div className="connection-field">
                    <span className="connection-field-label">
                      {L("Server 地址", "Server URL")}
                      <InfoTip
                        text={L(
                          `本地调试默认 ${DEV_DEFAULT_SERVER_URL}；正式版固定为 ${RELEASE_SERVER_URL}。`,
                          `Local dev default: ${DEV_DEFAULT_SERVER_URL}; release builds are fixed to ${RELEASE_SERVER_URL}.`,
                        )}
                      />
                    </span>
                    <div className="connection-input-wrap">
                      <Globe className="connection-input-icon" size={16} />
                      <input
                        className="connection-input"
                        aria-label={L("Server 地址", "Server URL")}
                        value={serverUrl}
                        onChange={(event) => setServerUrl(event.target.value)}
                        placeholder={DEV_DEFAULT_SERVER_URL}
                        autoComplete="off"
                      />
                    </div>
                  </div>
                ) : null}
                <div className="connection-auth-toggle-row">
                  <button
                    type="button"
                    className={
                      authMode === "login"
                        ? "connection-auth-toggle active"
                        : "connection-auth-toggle"
                    }
                    onClick={() => setAuthMode("login")}
                  >
                    <LogIn size={14} /> {L("登录", "Sign in")}
                  </button>
                  <button
                    type="button"
                    className={
                      authMode === "register"
                        ? "connection-auth-toggle active"
                        : "connection-auth-toggle"
                    }
                    onClick={() => setAuthMode("register")}
                  >
                    <UserPlus size={14} /> {L("注册", "Register")}
                  </button>
                </div>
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
                    />
                  </div>
                </label>
                <label className="connection-field">
                  <span>{L("密码（至少 8 位）", "Password (8+ chars)")}</span>
                  <div className="connection-input-wrap">
                    <LockKeyhole className="connection-input-icon" size={16} />
                    <input
                      className="connection-input"
                      type={showPassword ? "text" : "password"}
                      value={password}
                      onChange={(event) => setPassword(event.target.value)}
                      autoComplete={
                        authMode === "register" ? "new-password" : "current-password"
                      }
                      onKeyDown={(event) => {
                        if (event.key === "Enter") void submitAuth();
                      }}
                    />
                    <button
                      type="button"
                      className="connection-reveal"
                      onClick={() => setShowPassword((value) => !value)}
                      aria-label={
                        showPassword ? L("隐藏密码", "Hide password") : L("显示密码", "Show password")
                      }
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
                        onKeyDown={(event) => {
                          if (event.key === "Enter") void submitAuth();
                        }}
                      />
                    </div>
                  </label>
                ) : null}
              </>
            )}

            {serverUser || (isTauri && canManageLocalKeys) ? (
              <div className="connection-advanced">
                <button
                  type="button"
                  className="connection-advanced-toggle"
                  aria-expanded={advancedOpen}
                  onClick={() => setAdvancedOpen((value) => !value)}
                >
                  <ChevronDown
                    size={13}
                    className={advancedOpen ? "connection-advanced-chevron open" : "connection-advanced-chevron"}
                    aria-hidden="true"
                  />
                  {L("高级", "Advanced")}
                </button>
                {advancedOpen ? (
                  <div className="connection-advanced-body">
                    {serverUser ? (
                      <div className="connection-field">
                        <span className="connection-field-label">
                          {L("认领节点 key", "Claim node key")}
                          <InfoTip
                            text={L(
                              "粘贴节点上有效的 xg_ key，将它认领到此账号。",
                              "Paste a valid xg_ key from that node to claim it to this account.",
                            )}
                          />
                        </span>
                        <div className="connection-row">
                          <div className="connection-input-wrap">
                            <KeyRound className="connection-input-icon" size={16} />
                            <input
                              className="connection-input"
                              aria-label={L("认领节点 key", "Claim node key")}
                              type={showClaimInput ? "text" : "password"}
                              value={claimInput}
                              onChange={(event) => setClaimInput(event.target.value)}
                              placeholder={L("粘贴节点 key（xg_…）", "Paste node key (xg_…)")}
                              onKeyDown={(event) => {
                                if (event.key === "Enter") void claimKey();
                              }}
                            />
                            <button
                              type="button"
                              className="connection-reveal"
                              onClick={() => setShowClaimInput((value) => !value)}
                              aria-label={
                                showClaimInput ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")
                              }
                            >
                              {showClaimInput ? <EyeOff size={16} /> : <Eye size={16} />}
                            </button>
                          </div>
                          <button
                            type="button"
                            className="connection-secondary"
                            disabled={serverBusy || !claimInput.trim()}
                            onClick={() => void claimKey()}
                          >
                            {L("认领", "Claim")}
                          </button>
                        </div>
                      </div>
                    ) : null}
                    {isTauri && canManageLocalKeys ? (
                      <div className="connection-field">
                        <span className="connection-field-label">
                          {L("登记码（xe_…）", "Enrollment code (xe_…)")}
                          <InfoTip
                            text={L(
                              "一次性登记码。登记后节点会上传所有业务 key（包括未认领项）并定期校准。",
                              "One-time enrollment code. Enrolling uploads every business key on this node (including unclaimed ones) and calibrates periodically.",
                            )}
                          />
                        </span>
                        <div className="connection-row">
                          <div className="connection-input-wrap">
                            <KeyRound className="connection-input-icon" size={16} />
                            <input
                              className="connection-input"
                              aria-label={L("一次性登记码", "One-time enrollment code")}
                              value={enrollCode}
                              onChange={(event) => setEnrollCode(event.target.value)}
                              placeholder={L("一次性登记码 xe_…", "one-time code xe_…")}
                              autoComplete="off"
                              onKeyDown={(event) => {
                                if (event.key === "Enter") void enrollLocalNode();
                              }}
                            />
                          </div>
                          <button
                            type="button"
                            className="connection-secondary"
                            disabled={enrollBusy}
                            onClick={() => void enrollLocalNode()}
                          >
                            {enrollBusy ? (
                              <LoaderCircle size={14} className="connection-spin" />
                            ) : null}
                            {L("登记", "Enroll")}
                          </button>
                        </div>
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
            ) : null}

            {serverError ? <div className="connection-error">{serverError}</div> : null}
            {serverNotice ? <div className="connection-notice">{serverNotice}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={serverBusy}
              onClick={() => setDialog(null)}
            >
              {L("取消", "Cancel")}
            </button>
            {serverUser ? (
              serverEnrollOnly ? (
                <button
                  type="button"
                  className="connection-primary"
                  disabled={serverBusy}
                  onClick={() => void enrollCurrentComputer()}
                >
                  {serverBusy ? (
                    <LoaderCircle size={14} className="connection-spin" />
                  ) : (
                    <LogIn size={14} />
                  )}
                  {L("登记这台电脑", "Enroll this computer")}
                </button>
              ) : (
                <button
                  type="button"
                  className="connection-primary"
                  disabled={serverBusy}
                  onClick={() => void refreshClaimedKeys(true)}
                >
                  {serverBusy ? (
                    <LoaderCircle size={14} className="connection-spin" />
                  ) : (
                    <RefreshCw size={14} />
                  )}
                  {L("刷新列表", "Refresh")}
                </button>
              )
            ) : (
              <button
                type="button"
                className="connection-primary"
                disabled={serverBusy}
                onClick={() => void submitAuth()}
              >
                {serverBusy ? (
                  <LoaderCircle size={14} className="connection-spin" />
                ) : authMode === "register" ? (
                  <UserPlus size={14} />
                ) : (
                  <LogIn size={14} />
                )}
                {serverBusy
                  ? L("请稍候…", "Please wait…")
                  : authMode === "register"
                    ? L("注册并登录", "Register & sign in")
                    : L("登录", "Sign in")}
              </button>
            )}
          </>,
        )
      : null;

  const keysDialog =
    dialog === "keys"
      ? renderDialog(
          L("管理本机 key", "Manage local keys"),
          canManageLocalKeys ? (
            <>
              {createdToken ? (
                <div className="connection-created">
                  <div className="connection-created-title">
                    <Check size={14} /> {L("新 key 原值（仅显示一次）", "New key value (shown once)")}：
                    {createdToken.name}
                  </div>
                  <code className="connection-token">{createdToken.token}</code>
                  <div className="connection-row">
                    <button
                      type="button"
                      className="connection-secondary"
                      onClick={() => void copyText(createdToken.token, createdToken.id)}
                    >
                      <Copy size={13} />{" "}
                      {copiedId === createdToken.id ? L("已复制", "Copied") : L("复制", "Copy")}
                    </button>
                    <button
                      type="button"
                      className="connection-primary"
                      disabled={keyBusy}
                      onClick={() => void useCreatedKeyForLocal()}
                    >
                      {keyBusy ? (
                        <LoaderCircle size={13} className="connection-spin" />
                      ) : (
                        <LogIn size={13} />
                      )}
                      {L("使用此 key 连接", "Use this key to connect")}
                    </button>
                  </div>
                </div>
              ) : null}
              <div className="connection-row">
                <input
                  className="connection-input"
                  value={newKeyName}
                  onChange={(event) => setNewKeyName(event.target.value)}
                  placeholder={L("新 key 名称", "New key name")}
                  maxLength={80}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void createLocalKey();
                  }}
                />
                <button
                  type="button"
                  className="connection-primary"
                  disabled={keyBusy}
                  onClick={() => void createLocalKey()}
                >
                  {keyBusy ? (
                    <LoaderCircle size={14} className="connection-spin" />
                  ) : (
                    <Plus size={14} />
                  )}
                  {L("创建 key", "Create key")}
                </button>
              </div>
              {keyError ? <div className="connection-error">{keyError}</div> : null}
              {keyNotice ? <div className="connection-notice">{keyNotice}</div> : null}
              <div className="connection-field">
                <span className="connection-field-label">
                  {L("允许远程访问（原生中继）", "Allow remote access (native relay)")}
                  <InfoTip
                    text={L(
                      "仅在本机授权、Server 总开关与试点名单同时允许时公布地址；Caddy 与 Server 作为受信任中继可见请求内容与节点 key，不提供端到端加密；关闭后本机与局域网不受影响。",
                      "An address is published only with local opt-in, Server switch and pilot allow-list. Caddy and Server are trusted relays that can see request content and node keys (no end-to-end encryption). Local and LAN modes keep working when disabled.",
                    )}
                  />
                </span>
                {relayStatus ? (
                  <>
                    <div className="connection-key-meta">
                      {relayStatus.enabled ? L("已开启", "Enabled") : L("已关闭", "Disabled")}
                      {" · "}
                      {relayStatus.status === "ready"
                        ? L("可远程访问", "Ready")
                        : relayStatus.status === "connecting"
                          ? L("连接中", "Connecting")
                          : relayStatus.status === "offline"
                            ? L("离线（等待重连）", "Offline (retrying)")
                            : relayStatus.status === "revoked"
                              ? L("已撤销", "Revoked")
                              : relayStatus.status === "unsupported"
                                ? L("协议不兼容", "Unsupported")
                                : L("未启用", "Disabled")}
                      {relayStatus.managed_by_env ? ` · ${L("环境管理", "managed by env")}` : ""}
                    </div>
                    {relayStatus.reason_code ? (
                      <div className="connection-key-meta">
                        {L("原因：", "Reason: ")}
                        {relayStatus.reason_code}
                      </div>
                    ) : null}
                    {relayStatus.public_origin ? (
                      <div className="connection-key-meta">{relayStatus.public_origin}</div>
                    ) : null}
                    {relayStatus.last_connected_at ? (
                      <div className="connection-key-meta">
                        {L("最近连接：", "Last connected: ")}
                        {relayStatus.last_connected_at}
                      </div>
                    ) : null}
                    {relayStatus.retry_at ? (
                      <div className="connection-key-meta">
                        {L("下次重试：", "Next retry: ")}
                        {relayStatus.retry_at}
                      </div>
                    ) : null}
                    <button
                      type="button"
                      className="connection-secondary"
                      disabled={relayBusy || relayStatus.managed_by_env}
                      title={
                        relayStatus.managed_by_env
                          ? L(
                              "Docker/XGRASS_RELAY_ENABLED 由部署管理员管理远程访问",
                              "Remote access is managed by XGRASS_RELAY_ENABLED in this Docker deployment",
                            )
                          : undefined
                      }
                      onClick={() => void toggleLocalRelay()}
                    >
                      {relayBusy ? (
                        <LoaderCircle size={13} className="connection-spin" />
                      ) : null}
                      {relayStatus.enabled
                        ? L("关闭远程访问", "Disable remote access")
                        : L("开启远程访问", "Enable remote access")}
                    </button>
                  </>
                ) : (
                  <div className="connection-key-meta">
                    {L("暂无法获取远程访问状态", "Remote access status unavailable")}
                  </div>
                )}
                {relayError ? <div className="connection-error">{relayError}</div> : null}
              </div>
              <ul className="connection-key-list">
                {nodeKeys.map((key) => (
                  <li key={key.id} data-revoked={key.revoked_at ? "true" : undefined}>
                    <div className="connection-key-main">
                      {renamingId === key.id ? (
                        <input
                          className="connection-input connection-rename-input"
                          value={renameValue}
                          onChange={(event) => setRenameValue(event.target.value)}
                          maxLength={80}
                          autoFocus
                          onKeyDown={(event) => {
                            if (event.key === "Enter") void commitRename(key);
                            if (event.key === "Escape") setRenamingId(null);
                          }}
                        />
                      ) : (
                        <span className="connection-key-name">
                          {key.name}
                          {key.default && !key.revoked_at ? <em> {L("默认 · 不可撤销", "Default · protected")}</em> : null}
                          {key.revoked_at ? <em className="revoked"> {L("已撤销", "revoked")}</em> : null}
                        </span>
                      )}
                      <span className="connection-key-meta">
                        {key.created_at}
                        {key.revoked_at
                          ? ` · ${L("撤销于", "revoked")} ${key.revoked_at}`
                          : ""}
                      </span>
                    </div>
                    <div className="connection-key-actions">
                      {renamingId === key.id ? (
                        <>
                          <button
                            type="button"
                            disabled={keyBusy}
                            onClick={() => void commitRename(key)}
                          >
                            {L("保存", "Save")}
                          </button>
                          <button type="button" onClick={() => setRenamingId(null)}>
                            {L("取消", "Cancel")}
                          </button>
                        </>
                      ) : !key.revoked_at ? (
                        <>
                          <button
                            type="button"
                            title={L("复制 key 原值", "Copy key value")}
                            onClick={() => void revealLocalKey(key.id)}
                          >
                            <Copy size={13} />{" "}
                            {copiedId === key.id ? L("已复制", "Copied") : L("复制", "Copy")}
                          </button>
                          <button
                            type="button"
                            title={L("改名", "Rename")}
                            onClick={() => startRename(key)}
                          >
                            {L("改名", "Rename")}
                          </button>
                          {!key.default && (
                            <button
                              type="button"
                              className="danger"
                              title={L("撤销 key", "Revoke key")}
                              disabled={keyBusy}
                              onClick={() => void revokeLocalKey(key)}
                            >
                              <Trash2 size={13} /> {L("撤销", "Revoke")}
                            </button>
                          )}
                        </>
                      ) : null}
                    </div>
                  </li>
                ))}
                {nodeKeys.length === 0 && !keyError ? (
                  <li className="connection-empty">{L("暂无 key", "No keys")}</li>
                ) : null}
              </ul>
            </>
          ) : (
            <div className="connection-error">
              {L(
                "当前连接没有本机管理凭据，无法在此创建/撤销 key。",
                "This connection has no local management credential; keys cannot be managed here.",
              )}
            </div>
          ),
          <>
            <button
              type="button"
              className="connection-secondary"
              onClick={() => setDialog(null)}
            >
              {L("关闭", "Close")}
            </button>
          </>,
        )
      : null;

  const content = (
    <div
      className="connection-panel"
      role="dialog"
      aria-modal={blocking || undefined}
      aria-label={L("连接与账号", "Connections & account")}
    >
      <header className="connection-panel-head">
        <div className="connection-brand">
          <span className="connection-brand-mark" aria-hidden="true">
            <BrandMark size={56} />
          </span>
          <h2>Xgrass</h2>
          <p className="connection-panel-current" title={currentLabel}>
            {currentLabel}
          </p>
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

      {connectionError ? <div className="connection-error">{connectionError}</div> : null}
      {actionError ? <div className="connection-error">{actionError}</div> : null}
      {connection?.tokenKind === "bootstrap" ? (
        <div className="connection-warning">
          {L(
            "当前使用临时 bootstrap 管理凭据，不能聊天；请在「管理本机 key」中创建并连接新 key。",
            "Using a temporary bootstrap credential; chat is unavailable. Create and connect a new key under Manage local keys.",
          )}
        </div>
      ) : null}

      <div className="connection-groups">
        {isTauri ? (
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
                <button
                  type="button"
                  className="connection-icon-btn"
                  aria-label={L("添加本机设备", "Add local device")}
                  title={L("添加", "Add")}
                  onClick={openLocalDialog}
                >
                  <Plus size={14} />
                </button>
              </div>
            </div>
            <ul className="connection-device-list">
              <li>
                <div
                  className="connection-device-row"
                  data-current={sidecarRowActive || undefined}
                >
                  <button
                    type="button"
                    className="connection-device-select"
                    disabled={connectingRow !== null && connectingRow !== "local:sidecar"}
                    onClick={() => void connectSidecar()}
                  >
                    <span className="connection-device-main">
                      <span className="connection-device-name">
                        {L("这台电脑", "This computer")}
                      </span>
                      {sidecarInfo?.origin ? (
                        <>
                          <span className="connection-device-sep"> · </span>
                          <span className="connection-device-meta">
                            {compactOrigin(sidecarInfo.origin)}
                          </span>
                        </>
                      ) : null}
                    </span>
                    <span
                      className="connection-device-status"
                      data-active={sidecarRowActive || undefined}
                    >
                      {connectingRow === "local:sidecar" ? (
                        <LoaderCircle size={13} className="connection-spin" />
                      ) : sidecarRowActive ? (
                        L("已连接", "Connected")
                      ) : sidecarState.phase === "connecting" ? (
                        L("启动中…", "Starting…")
                      ) : sidecarState.phase === "failed" ? (
                        L("未连接", "Offline")
                      ) : null}
                    </span>
                  </button>
                  {canManageLocalKeys && sidecarRowActive ? (
                    <button
                      type="button"
                      className="connection-icon-btn"
                      aria-label={L("管理本机 key", "Manage local keys")}
                      title={L("管理本机 key", "Manage local keys")}
                      onClick={openKeysDialog}
                    >
                      <Ellipsis size={14} />
                    </button>
                  ) : null}
                </div>
              </li>
            </ul>
            {sidecarState.phase === "failed" && sidecarState.error ? (
              <div className="connection-error">{sidecarState.error}</div>
            ) : null}
          </section>
        ) : null}

        {isTauri ? (
          <section className="connection-group">
            <div className="connection-group-head">
              <div className="connection-group-heading">
                <h3 className="connection-group-title">{L("局域网", "LAN")}</h3>
                {lanScanning ? (
                  <span
                    className="connection-scan-spinner"
                    aria-label={L("扫描中", "Scanning")}
                    title={L("正在扫描局域网", "Scanning LAN")}
                  >
                    <LoaderCircle size={13} className="connection-spin" />
                  </span>
                ) : null}
              </div>
              <div className="connection-group-actions">
                <InfoTip
                  text={L(
                    "自动发现同一局域网内的节点；首次连接填写该节点的 xg_ key，之后按节点记住。",
                    "Automatically discovers nodes on this LAN; enter a node's xg_ key once and it is remembered per node.",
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
                    (connection.source === "lan" ||
                      connection.origin === candidate.origin),
                );
                const saved = findLanNode(lanNodes, candidate.id);
                const busy = connectingRow === `lan:${candidate.id}`;
                const certBlocked = Boolean(
                  dialog === "lanCert" &&
                    lanCertIssue?.harnessId === candidate.id &&
                    lanCertIssue.origin === candidate.origin,
                );
                return (
                  <li key={`lan:${candidate.id}`}>
                    <div className="connection-device-row" data-current={active || undefined}>
                      <button
                        type="button"
                        className="connection-device-select"
                        disabled={connectingRow !== null && !busy}
                        title={
                          certBlocked
                            ? L("证书不受信任", "Certificate not trusted")
                            : undefined
                        }
                        onClick={() => void handleLanRow(candidate)}
                      >
                        <span className="connection-device-main">
                          <span className="connection-device-name">{candidate.name}</span>
                          <span className="connection-device-sep"> · </span>
                          <span className="connection-device-meta">
                            {compactOrigin(candidate.origin)}
                          </span>
                        </span>
                        <span className="connection-device-status" data-active={active || undefined}>
                          {busy ? (
                            <LoaderCircle size={13} className="connection-spin" />
                          ) : active ? (
                            L("已连接", "Connected")
                          ) : certBlocked ? (
                            L("证书不受信任", "Untrusted cert")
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
                <li className="connection-empty">
                  {L("暂未发现节点", "No nodes discovered yet")}
                </li>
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
                        <span className="connection-device-meta">
                          {compactOrigin(node.origin)}
                        </span>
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

        <section className="connection-group">
          <div className="connection-group-head">
            <div className="connection-group-heading">
              <h3 className="connection-group-title">{L("登录 Server", "Sign in to Server")}</h3>
              {serverUser && serverKeysRefreshing ? (
                <span
                  className="connection-scan-spinner"
                  aria-label={L("正在同步设备", "Syncing devices")}
                  title={L("正在同步 Server 设备", "Syncing Server devices")}
                >
                  <LoaderCircle size={13} className="connection-spin" />
                </span>
              ) : null}
            </div>
            <div className="connection-group-actions">
              {serverUser ? (
                <>
                  <span className="connection-group-email" title={serverUser.email}>
                    {serverUser.email}
                  </span>
                  <button
                    type="button"
                    className="connection-group-logout"
                    disabled={serverBusy}
                    onClick={() => void logoutServer()}
                  >
                    {L("注销", "Sign out")}
                  </button>
                </>
              ) : null}
              <InfoTip
                text={L(
                  "登录后列出该账号下的其他电脑；本机显示在「这台电脑」。添加时会把这台电脑登记到 Server 并自动同步默认 key。",
                  "Sign in to see other computers on this account; this computer stays under This computer. Adding enrolls it and syncs its default key automatically.",
                )}
              />
              {serverUser ? (
                <button
                  type="button"
                  className="connection-icon-btn"
                  aria-label={L("立即刷新 Server 设备", "Refresh Server devices now")}
                  title={L("立即刷新", "Refresh")}
                  onClick={() => {
                    if (serverKeysRefreshNowRef.current) {
                      serverKeysRefreshNowRef.current();
                      return;
                    }
                    void syncServerDevices(true);
                  }}
                >
                  <RefreshCw
                    size={14}
                    className={serverKeysRefreshing ? "connection-spin" : undefined}
                  />
                </button>
              ) : null}
              <button
                type="button"
                className="connection-icon-btn"
                aria-label={L("添加 Server 设备", "Add Server device")}
                title={L("添加", "Add")}
                onClick={openServerDialog}
              >
                <Plus size={14} />
              </button>
            </div>
          </div>
          <ul className="connection-device-list">
            {serverRows.map(({ key }) => {
              const active = Boolean(
                connection &&
                  connection.id === key.harness_id &&
                  connection.token === key.token,
              );
              const busy = connectingRow === `server:${key.harness_id}`;
              const displayName = deviceDisplayName(
                key,
                serverRows.map((row) => row.key),
              );
              const connectionState = claimedKeyConnectionState(key);
              const statusLabel =
                connectionState === "ready"
                  ? L("可连接", "Available")
                  : connectionState === "connecting"
                    ? L("建立中", "Connecting")
                    : connectionState === "offline"
                      ? L("离线", "Offline")
                      : connectionState === "disabled"
                        ? L("未启用", "Not enabled")
                        : L("暂无可用地址", "No usable address");
              return (
                <li key={`${key.harness_id}:${key.id}`}>
                  <div className="connection-device-row" data-current={active || undefined}>
                    <button
                      type="button"
                      className="connection-device-select"
                      disabled={
                        (connectingRow !== null && !busy) ||
                        (!isTauri && connectionState !== "ready" && !active)
                      }
                      title={`${displayName} · ${key.harness_id} · ${statusLabel}`}
                      onClick={() => void connectClaimedKey(key, displayName)}
                    >
                      <span className="connection-device-main">
                        <span className="connection-device-name">{displayName}</span>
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
                    {key.relay_status && key.relay_status !== "disabled" ? (
                      <button
                        type="button"
                        className="connection-icon-btn"
                        disabled={relayPolicyBusy === key.harness_id}
                        title={
                          key.relay_status === "revoked"
                            ? L("重新批准（不代替本机同意）", "Re-approve (does not replace local consent)")
                            : L("撤销此设备的远程访问", "Revoke remote access for this device")
                        }
                        aria-label={
                          key.relay_status === "revoked"
                            ? L("重新批准", "Re-approve")
                            : L("撤销远程访问", "Revoke relay")
                        }
                        onClick={() => void changeOwnerRelayPolicy(key)}
                      >
                        {relayPolicyBusy === key.harness_id ? (
                          <LoaderCircle size={13} className="connection-spin" />
                        ) : key.relay_status === "revoked" ? (
                          <KeyRound size={13} />
                        ) : (
                          <Ban size={13} />
                        )}
                      </button>
                    ) : null}
                  </div>
                </li>
              );
            })}
            {serverRows.length === 0 ? (
              <li className="connection-empty">
                {serverUser
                  ? L("暂无其他设备", "No other devices")
                  : L("暂无设备", "No devices")}
              </li>
            ) : null}
          </ul>
          {serverKeysError ? (
            <div className="connection-error">{serverKeysError}</div>
          ) : null}
          {relayPolicyError ? (
            <div className="connection-error">{relayPolicyError}</div>
          ) : null}
        </section>
      </div>
    </div>
  );

  const dialogs = (
    <>
      {localDialog}
      {manualDialog}
      {lanKeyDialog}
      {lanCertDialog}
      {serverDialog}
      {keysDialog}
    </>
  );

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
        className="connection-overlay"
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
