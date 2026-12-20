import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  Globe,
  KeyRound,
  Laptop,
  LoaderCircle,
  LockKeyhole,
  LogIn,
  LogOut,
  Mail,
  Plus,
  RefreshCw,
  Server,
  Ticket,
  Trash2,
  Unplug,
  UserPlus,
  X,
} from "lucide-react";
import { BrandMark } from "../brand/BrandMark";
import { transport } from "../transport";
import { useLocale } from "../lib/locale";
import * as desktop from "../desktopBridge";
import type { SidecarInfo } from "../desktopBridge";
import {
  DEV_DEFAULT_SERVER_URL,
  RELEASE_SERVER_URL,
  ServerClient,
  ServerClientError,
  type ClaimedKey,
  type NodeKeyMeta,
  type NodeStatusResponse,
  type ServerUser,
} from "../serverClient";
import {
  getConnection,
  isLoopbackOrigin,
  normalizeNodeOrigin,
  planCandidates,
  type ConnectionCandidate,
  type NodeConnection,
} from "../connection";
import { HarnessError } from "../harnessClient";
import {
  getSidecarConnectionState,
  restartSidecarAndConnect,
  subscribeSidecarConnectionState,
  syncSidecarConnection,
} from "../sidecarConnection";

export interface ConnectionPanelProps {
  open: boolean;
  blocking?: boolean;
  connectionError?: string | null;
  onClose?: () => void;
}

type Tab = "local" | "manual" | "server";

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

export function ConnectionPanel({
  open,
  blocking = false,
  connectionError = null,
  onClose,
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
  const [tab, setTab] = useState<Tab>(isTauri ? "local" : "manual");
  const [sidecarState, setSidecarState] = useState(getSidecarConnectionState());
  const [sidecarRestarting, setSidecarRestarting] = useState(false);

  // Manual direct connect
  const [manualAddress, setManualAddress] = useState("");
  const [manualKey, setManualKey] = useState("");
  const [manualError, setManualError] = useState<string | null>(null);
  const [manualBusy, setManualBusy] = useState(false);

  // Local node key management
  const [nodeKeys, setNodeKeys] = useState<NodeKeyMeta[]>([]);
  const [nodeRevision, setNodeRevision] = useState<number | null>(null);
  const [nodeStatus, setNodeStatus] = useState<NodeStatusResponse | null>(null);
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
  const [enrollUrl, setEnrollUrl] = useState(() =>
    releaseServer ? RELEASE_SERVER_URL : DEV_DEFAULT_SERVER_URL,
  );
  const [enrollCode, setEnrollCode] = useState("");
  const [enrollBusy, setEnrollBusy] = useState(false);

  // Server account
  const [serverUrl, setServerUrl] = useState(() =>
    releaseServer ? RELEASE_SERVER_URL : "",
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
  const [connectingKeyId, setConnectingKeyId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [showManualKey, setShowManualKey] = useState(false);
  const [showPassword, setShowPassword] = useState(false);
  const [showClaimInput, setShowClaimInput] = useState(false);
  const initializedServer = useRef(false);

  useEffect(() => transport.subscribeConnection(setConnection), []);
  useEffect(() => subscribeSidecarConnectionState(setSidecarState), []);

  const capabilities = useMemo(
    () => (connection ? transport.capabilities() : null),
    [connection],
  );
  const localBootstrap =
    connection?.local === true && connection.tokenKind === "bootstrap";
  const canManageLocalKeys = Boolean(
    connection?.local &&
      (connection.manageToken || connection.tokenKind === "bootstrap"),
  );

  useEffect(() => {
    if (!open) return;
    if (!isTauri) {
      setTab((current) => (current === "local" ? "manual" : current));
      return;
    }
    if (localBootstrap) setTab("local");
  }, [open, isTauri, localBootstrap]);

  // Non-blocking panel: Esc and a mask click dismiss it. Blocking mode has no
  // close affordance so an offline user cannot dismiss the connection gate.
  useEffect(() => {
    if (!open || blocking) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      onClose?.();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, blocking, onClose]);

  // Restore Server session / prefs once when the panel opens.
  useEffect(() => {
    if (!open || initializedServer.current) return;
    initializedServer.current = true;
    void (async () => {
      if (isTauri) {
        const savedUrl = releaseServer
          ? RELEASE_SERVER_URL
          : (await desktop.prefGet("server_url"))?.trim() || DEV_DEFAULT_SERVER_URL;
        setServerUrl(savedUrl);
        setEnrollUrl(savedUrl);
        const token = await desktop.secureStoreGet("server_session");
        if (!token) return;
        setServerBearer(token);
        try {
          const client = new ServerClient({
            baseUrl: savedUrl,
            bearer: token,
            useCookies: false,
          });
          const me = await client.me();
          setServerUser(me.user);
          const keys = await client.listKeys();
          setClaimedKeys(keys.keys ?? []);
        } catch (error) {
          if (error instanceof ServerClientError && error.status === 401) {
            setServerBearer(null);
            await desktop.secureStoreDelete("server_session").catch(() => {});
          }
        }
      } else {
        try {
          const client = new ServerClient({ baseUrl: "", useCookies: true });
          const me = await client.me();
          setServerUser(me.user);
          const keys = await client.listKeys();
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

  const loadLocalNode = useCallback(async () => {
    if (!connection?.local) return;
    const token = connection.manageToken || (connection.tokenKind === "bootstrap" ? connection.token : null);
    if (!token) return;
    setKeyError(null);
    try {
      const list = await transport.nodeKeys();
      setNodeKeys(list.keys ?? []);
      setNodeRevision(list.revision);
      try {
        setNodeStatus(await transport.nodeStatus());
      } catch {
        setNodeStatus(null);
      }
    } catch (error) {
      setKeyError(describeConnectError(error));
    }
  }, [connection]);

  useEffect(() => {
    if (!open || !canManageLocalKeys) return;
    void loadLocalNode();
  }, [open, canManageLocalKeys, loadLocalNode, connection?.origin, connection?.tokenKind]);

  useEffect(() => {
    if (open) setKeyError(null);
  }, [open, tab]);

  const copyText = async (text: string, id: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((current) => (current === id ? null : current)), 1200);
    } catch {
      setKeyError(L("复制失败：请手动选择文本复制", "Copy failed: select the text manually"));
    }
  };

  const connectManual = async () => {
    setManualError(null);
    setManualBusy(true);
    try {
      const origin = normalizeNodeOrigin(manualAddress);
      const token = manualKey.trim();
      if (!token) throw new Error(L("请输入节点 key", "Enter a node key"));
      const tokenKind = token.startsWith("xgb_") ? "bootstrap" : "api";
      const local = isLoopbackOrigin(origin);
      await transport.configureNode({
        origin,
        token,
        tokenKind,
        local,
        label: origin,
        source: "manual",
        manageToken: tokenKind === "bootstrap" ? token : null,
        skipMetaVerify: tokenKind === "bootstrap" && local,
      });
      setManualKey("");
      if (!blocking) onClose?.();
    } catch (error) {
      setManualError(describeConnectError(error));
    } finally {
      setManualBusy(false);
    }
  };

  const connectLocalSidecar = async () => {
    setSidecarRestarting(true);
    try {
      await syncSidecarConnection();
    } finally {
      setSidecarRestarting(false);
    }
  };

  const restartLocalSidecar = async () => {
    setSidecarRestarting(true);
    try {
      await restartSidecarAndConnect();
    } finally {
      setSidecarRestarting(false);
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
        manageToken: connection.manageToken ?? sidecarState.info?.manage_token ?? null,
      });
      setCreatedToken(null);
      if (!blocking) onClose?.();
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const enrollLocalNode = async () => {
    if (enrollBusy) return;
    setKeyBusy(true);
    setEnrollBusy(true);
    setKeyError(null);
    setKeyNotice(null);
    try {
      const origin = normalizeNodeOrigin(
        releaseServer ? RELEASE_SERVER_URL : enrollUrl,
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
      setKeyNotice(
        L(
          "节点登记成功，将开始上传该节点所有业务 key（包括未认领项）并定期校准。",
          "Node enrolled; it will upload every business key (including unclaimed ones) and calibrate periodically.",
        ),
      );
      await loadLocalNode();
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setEnrollBusy(false);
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

  const submitAuth = async () => {
    if (serverBusy) return;
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const client = serverClient();
      if (isTauri) {
        if (releaseServer) {
          client.setBaseUrl(RELEASE_SERVER_URL);
          setServerUrl(RELEASE_SERVER_URL);
        } else {
          const origin = normalizeNodeOrigin(serverUrl);
          client.setBaseUrl(origin);
          setServerUrl(origin);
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
      setServerUser(result.user);
      setPassword("");
      if (authMode === "register") setInviteCode("");
      const keys = await client.listKeys();
      setClaimedKeys(keys.keys ?? []);
      setServerNotice(
        L(
          "已登录。粘贴一个节点 key 进行认领，或直接连接已认领的节点。",
          "Signed in. Paste a node key to claim, or connect a claimed node.",
        ),
      );
    } catch (error) {
      setServerError(describeServerError(error));
    } finally {
      setServerBusy(false);
    }
  };

  const logoutServer = async () => {
    setServerBusy(true);
    setServerError(null);
    setServerNotice(null);
    try {
      const client = serverClient();
      await client.logout().catch(() => {});
    } finally {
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
      setServerNotice(L("已注销账号并清理账号关联连接。", "Signed out and cleared account-linked connections."));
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
      setClaimedKeys(keys.keys ?? []);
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

  const refreshClaimedKeys = async () => {
    if (!serverUser) return;
    setServerBusy(true);
    setServerError(null);
    try {
      const client = serverClient();
      const keys = await client.listKeys();
      setClaimedKeys(keys.keys ?? []);
    } catch (error) {
      setServerError(describeServerError(error));
      if (error instanceof ServerClientError && error.status === 401) {
        setServerUser(null);
      }
    } finally {
      setServerBusy(false);
    }
  };

  const connectClaimedKey = async (key: ClaimedKey) => {
    setServerError(null);
    setServerNotice(null);
    setConnectingKeyId(key.id);
    try {
      const shell = isTauri ? "tauri" : ("web" as const);
      const sidecarInfo: SidecarInfo | null =
        isTauri && sidecarState.info?.status === "ready" && sidecarState.info.origin
          ? sidecarState.info
          : null;
      const sidecar =
        sidecarInfo && sidecarInfo.harness_id === key.harness_id
          ? { harnessId: sidecarInfo.harness_id, origin: sidecarInfo.origin }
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
          const verdict = await desktop.lanVerify(candidate.origin);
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
      const candidates = planCandidates({
        shell: shell as "tauri" | "web",
        selectedNode: {
          id: key.harness_id,
          name: key.name,
          frpEndpoint: key.frp_endpoint,
          localHint: key.local,
        },
        sidecar,
        lanCandidates,
      });
      if (candidates.length === 0) {
        throw new Error(
          L(
            "该节点没有可用地址：尚未公布 FRP 端点，局域网也未发现可信节点；可用手填直连。",
            "This node has no usable address yet: no FRP endpoint and no trusted LAN candidate; use manual direct connect.",
          ),
        );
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
            label: key.name,
            local: candidate.kind === "sidecar",
            source: candidate.kind === "frp" ? "frp" : candidate.kind === "lan" ? "lan" : candidate.kind === "sidecar" ? "sidecar" : "manual",
            manageToken:
              candidate.kind === "sidecar" ? sidecarInfo?.manage_token ?? null : null,
          });
          lastError = null;
          if (!blocking) onClose?.();
          return;
        } catch (error) {
          lastError = error;
          const network = error instanceof HarnessError && error.network;
          if (network && candidate.kind === "sidecar") {
            // Loopback sidecar not reachable: continue to LAN/FRP candidate.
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
          // Auth, identity, protocol, cert or FRP failures are terminal.
          throw error;
        }
      }
      if (lastError) throw lastError;
    } catch (error) {
      setServerError(describeConnectError(error));
    } finally {
      setConnectingKeyId(null);
    }
  };

  if (!open) return null;

  const currentLabel = connection
    ? `${connection.label} · ${connection.origin}${connection.local ? L("（本机）", " (local)") : ""}`
    : L("未连接", "Not connected");

  const content = (
    <div className="connection-panel" role="dialog" aria-modal={blocking || undefined} aria-label={L("连接与账号", "Connections & account")}>
      <header className="connection-panel-head">
        <div className="connection-brand">
          <span className="connection-brand-mark" aria-hidden="true">
            <BrandMark size={56} />
          </span>
          <h2>Xgrass</h2>
          <p>{L("连接节点与账号", "Connect node & account")}</p>
        </div>
        <p className="connection-panel-current" title={currentLabel}>
          {L("当前节点", "Current node")}：{currentLabel}
        </p>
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

      <nav
        className="connection-tabs"
        aria-label={L("连接方式", "Connection method")}
        style={{ gridTemplateColumns: `repeat(${isTauri ? 3 : 2}, 1fr)` }}
      >
        {isTauri ? (
          <button
            type="button"
            className={tab === "local" ? "connection-tab active" : "connection-tab"}
            onClick={() => setTab("local")}
          >
            <Laptop size={14} /> {L("这台电脑", "This computer")}
          </button>
        ) : null}
        <button
          type="button"
          className={tab === "manual" ? "connection-tab active" : "connection-tab"}
          onClick={() => setTab("manual")}
        >
          <KeyRound size={14} /> {L("手填直连", "Manual direct")}
        </button>
        <button
          type="button"
          className={tab === "server" ? "connection-tab active" : "connection-tab"}
          onClick={() => setTab("server")}
        >
          <Server size={14} /> {L("登录 Server", "Sign in to Server")}
        </button>
      </nav>

      {connectionError ? <div className="connection-error">{connectionError}</div> : null}
      {connection?.tokenKind === "bootstrap" ? (
        <div className="connection-warning">
          {L(
            "本机当前使用临时管理凭据（所有业务 key 已撤销或不存在）。请创建并复制新 key 后连接；bootstrap 不能聊天。",
            "This computer is using a temporary management credential (all business keys are revoked or absent). Create and copy a new key to connect; bootstrap cannot chat.",
          )}
        </div>
      ) : null}

      {tab === "local" && isTauri ? (
        <section className="connection-section">
          {!isTauri && !canManageLocalKeys ? (
            <div className="connection-muted">
              {L(
                "Web 壳不启动本机 sidecar，也不扫描局域网；请使用「手填直连」或「登录 Server」。",
                "The Web shell does not launch a local sidecar or scan LAN; use Manual direct or Server sign-in.",
              )}
            </div>
          ) : (
            <>
              {!isTauri ? (
                <div className="connection-muted">
                  {L(
                    "本机 bootstrap 临时管理凭据：只能在下方创建/复制新 key 后连接。",
                    "Local bootstrap credential: create and copy a new key below before connecting.",
                  )}
                </div>
              ) : null}
              {isTauri && sidecarState.phase === "connecting" ? (
                <div className="connection-muted">{L("正在启动本机服务…", "Starting local service…")}</div>
              ) : null}
              {isTauri && sidecarState.phase === "failed" ? (
                <div className="connection-error">
                  {sidecarState.error || L("本机 sidecar 启动失败", "Local sidecar failed to start")}
                </div>
              ) : null}
              <div className="connection-row">
                {isTauri ? (
                  <button
                    type="button"
                    className="connection-primary connection-submit"
                    disabled={sidecarRestarting || Boolean(connection?.local)}
                    onClick={() => void connectLocalSidecar()}
                  >
                    {sidecarRestarting ? (
                      <LoaderCircle size={16} className="connection-spin" />
                    ) : (
                      <RefreshCw size={16} />
                    )}
                    {L("连接这台电脑", "Connect this computer")}
                  </button>
                ) : null}
                {isTauri && sidecarState.phase === "failed" ? (
                  <button
                    type="button"
                    className="connection-secondary"
                    disabled={sidecarRestarting}
                    onClick={() => void restartLocalSidecar()}
                  >
                    {L("重试启动 sidecar", "Retry sidecar")}
                  </button>
                ) : null}
                {connection?.local ? (
                  <button
                    type="button"
                    className="connection-secondary"
                    onClick={() => transport.disconnectNode("disconnect")}
                  >
                    <Unplug size={14} /> {L("断开节点", "Disconnect")}
                  </button>
                ) : null}
              </div>
              {isTauri &&
              sidecarState.phase === "failed" &&
              sidecarState.error?.includes("already_running") ? (
                <div className="connection-muted">
                  {L(
                    "已有独立 xgrass-harness 实例占用数据目录，不会自动接管；请在「手填直连」输入该实例的地址与 key。",
                    "An independent xgrass-harness instance already owns the data directory; it will not be taken over. Use Manual direct with its address and key.",
                  )}
                </div>
              ) : null}
              {nodeStatus ? (
                <div className="connection-status-line">
                  {L("节点状态", "Node status")}：revision {nodeStatus.revision} ·{" "}
                  {nodeStatus.enrolled
                    ? `${L("已登记 Server", "enrolled")}${nodeStatus.last_sync_error ? `（${L("同步异常", "sync error")}：${nodeStatus.last_sync_error}）` : ""}`
                    : L("未登记 Server（仅本机可用）", "not enrolled (local only)")} ·{" "}
                  {nodeStatus.frp_running ? "FRP on" : "FRP off"}
                </div>
              ) : null}
              {canManageLocalKeys ? (
                <div className="connection-keys">
                  <h3>
                    {L("本机节点 key", "Local node keys")}
                    {nodeRevision !== null ? ` · rev ${nodeRevision}` : ""}
                  </h3>
                  {createdToken ? (
                    <div className="connection-created">
                      <div className="connection-created-title">
                        <Check size={14} /> {L("新 key 原值（仅显示一次）", "New key value (shown once)")}：{createdToken.name}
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
                              {key.default ? <em> {L("默认", "default")}</em> : null}
                              {key.revoked_at ? <em className="revoked"> {L("已撤销", "revoked")}</em> : null}
                            </span>
                          )}
                          <span className="connection-key-meta">
                            {key.created_at}
                            {key.revoked_at ? ` · ${L("撤销于", "revoked")} ${key.revoked_at}` : ""}
                          </span>
                        </div>
                        <div className="connection-key-actions">
                          {renamingId === key.id ? (
                            <>
                              <button type="button" disabled={keyBusy} onClick={() => void commitRename(key)}>
                                {L("保存", "Save")}
                              </button>
                              <button type="button" onClick={() => setRenamingId(null)}>
                                {L("取消", "Cancel")}
                              </button>
                            </>
                          ) : (
                            <>
                              {!key.revoked_at ? (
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
                                  <button
                                    type="button"
                                    className="danger"
                                    title={L("撤销 key", "Revoke key")}
                                    disabled={keyBusy}
                                    onClick={() => void revokeLocalKey(key)}
                                  >
                                    <Trash2 size={13} /> {L("撤销", "Revoke")}
                                  </button>
                                </>
                              ) : null}
                            </>
                          )}
                        </div>
                      </li>
                    ))}
                    {nodeKeys.length === 0 && !keyError ? (
                      <li className="connection-muted">{L("暂无 key", "No keys")}</li>
                    ) : null}
                  </ul>
                  {nodeStatus?.server_url ? (
                    <div className="connection-muted">
                      {L("Server 登记", "Server enrollment")}：{nodeStatus.server_url} ·{" "}
                      {nodeStatus.last_synced_revision !== null
                        ? `synced rev ${nodeStatus.last_synced_revision}`
                        : L("尚未同步", "not synced yet")}
                    </div>
                  ) : (
                    <div className="connection-muted">
                      {releaseServer
                        ? L(
                            "启用 Server 同步会向 Server 上传该节点所有业务 key（包括未认领项）。正式版 Server 地址固定为 https://chat-server.example.com。",
                            "Enabling Server sync uploads every business key on this node, including unclaimed ones. The release Server URL is fixed to https://chat-server.example.com.",
                          )
                        : L(
                            "启用 Server 同步会向 Server 上传该节点所有业务 key（包括未认领项）。请先设置上方登记地址或在「登录 Server」中填写 Server 地址（本地调试默认 http://127.0.0.1:3100）。",
                            "Enabling Server sync uploads every business key on this node, including unclaimed ones. Set the enrollment address above or the Server URL under Sign in to Server (local dev default: http://127.0.0.1:3100).",
                          )}
                    </div>
                  )}
                  {!nodeStatus?.enrolled ? (
                    <div className="connection-row">
                      {!releaseServer ? (
                        <input
                          className="connection-input"
                          value={enrollUrl}
                          onChange={(event) => setEnrollUrl(event.target.value)}
                          placeholder={DEV_DEFAULT_SERVER_URL}
                          autoComplete="off"
                        />
                      ) : null}
                      <input
                        className="connection-input"
                        value={enrollCode}
                        onChange={(event) => setEnrollCode(event.target.value)}
                        placeholder={L("一次性登记码 xe_…", "one-time code xe_…")}
                        autoComplete="off"
                      />
                      <button
                        type="button"
                        className="connection-secondary"
                        disabled={enrollBusy || keyBusy}
                        onClick={() => void enrollLocalNode()}
                      >
                        {L("登记到 Server", "Enroll to Server")}
                      </button>
                    </div>
                  ) : null}
                </div>
              ) : connection?.local ? (
                <div className="connection-muted">
                  {L(
                    "当前连接没有本机管理凭据，无法在此创建/撤销 key；可使用 xgrass-harness keys 本地命令。",
                    "This connection has no local management credential; use the local `xgrass-harness keys` command.",
                  )}
                </div>
              ) : null}
            </>
          )}
        </section>
      ) : null}

      {tab === "manual" ? (
        <section className="connection-section">
          <label className="connection-field">
            <span>{L("节点地址", "Node address")}</span>
            <div className="connection-input-wrap">
              <Globe className="connection-input-icon" size={16} />
              <input
                className="connection-input"
                value={manualAddress}
                onChange={(event) => setManualAddress(event.target.value)}
                placeholder="https://node.example.com  /  http://127.0.0.1:3000"
                autoComplete="off"
              />
            </div>
          </label>
          <label className="connection-field">
            <span>{L("节点 key（xg_…）", "Node key (xg_…)")}</span>
            <div className="connection-input-wrap">
              <KeyRound className="connection-input-icon" size={16} />
              <input
                className="connection-input"
                type={showManualKey ? "text" : "password"}
                value={manualKey}
                onChange={(event) => setManualKey(event.target.value)}
                placeholder="xg_..."
                autoComplete="off"
                onKeyDown={(event) => {
                  if (event.key === "Enter") void connectManual();
                }}
              />
              <button
                type="button"
                className="connection-reveal"
                onClick={() => setShowManualKey((value) => !value)}
                aria-label={showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                title={showManualKey ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
              >
                {showManualKey ? <EyeOff size={16} /> : <Eye size={16} />}
              </button>
            </div>
          </label>
          {manualError ? <div className="connection-error">{manualError}</div> : null}
          <div className="connection-row">
            <button
              type="button"
              className="connection-primary connection-submit"
              disabled={manualBusy}
              onClick={() => void connectManual()}
            >
              {manualBusy ? (
                <LoaderCircle size={16} className="connection-spin" />
              ) : (
                <LogIn size={16} />
              )}
              {manualBusy ? L("连接中…", "Connecting…") : L("连接", "Connect")}
            </button>
            {connection ? (
              <button
                type="button"
                className="connection-secondary"
                onClick={() => transport.disconnectNode("disconnect")}
              >
                <Unplug size={14} /> {L("断开节点", "Disconnect")}
              </button>
            ) : null}
          </div>
          <div className="connection-muted">
            {L(
              "离线模式只需要地址与 key，不会强制登录 Server；浏览器只会向该地址发送此节点的 key。远程地址需使用可信 HTTPS 证书。",
              "Offline mode only needs the address and key and never forces a Server login. The browser sends this key only to that address; remote addresses need a trusted HTTPS certificate.",
            )}
          </div>
        </section>
      ) : null}

      {tab === "server" ? (
        <section className="connection-section">
          {isTauri ? (
            releaseServer ? (
              <div className="connection-muted">
                {L("Server 地址（正式版固定）", "Server URL (fixed in release)")}：
                {RELEASE_SERVER_URL}
              </div>
            ) : (
              <label className="connection-field">
                <span>{L("Server 地址", "Server URL")}</span>
                <div className="connection-input-wrap">
                  <Globe className="connection-input-icon" size={16} />
                  <input
                    className="connection-input"
                    value={serverUrl}
                    onChange={(event) => setServerUrl(event.target.value)}
                    placeholder={DEV_DEFAULT_SERVER_URL}
                    autoComplete="off"
                  />
                </div>
              </label>
            )
          ) : (
            <div className="connection-muted">
              {L("当前 Web 由 Server 托管：", "This Web UI is hosted by the Server: ")}
              {typeof window !== "undefined" ? window.location.origin : ""}
            </div>
          )}
          {serverUser ? (
            <div className="connection-account">
              <div className="connection-row">
                <span>
                  <strong>{serverUser.email}</strong>
                </span>
                <button
                  type="button"
                  className="connection-secondary"
                  disabled={serverBusy}
                  onClick={() => void refreshClaimedKeys()}
                >
                  <RefreshCw size={13} /> {L("刷新列表", "Refresh")}
                </button>
                <button
                  type="button"
                  className="connection-secondary"
                  disabled={serverBusy}
                  onClick={() => void logoutServer()}
                >
                  <LogOut size={13} /> {L("注销账号", "Sign out")}
                </button>
              </div>
              <div className="connection-row">
                <div className="connection-input-wrap">
                  <KeyRound className="connection-input-icon" size={16} />
                  <input
                    className="connection-input"
                    type={showClaimInput ? "text" : "password"}
                    value={claimInput}
                    onChange={(event) => setClaimInput(event.target.value)}
                    placeholder={L("粘贴节点 key 进行认领（xg_…）", "Paste a node key to claim (xg_…)")}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void claimKey();
                    }}
                  />
                  <button
                    type="button"
                    className="connection-reveal"
                    onClick={() => setShowClaimInput((value) => !value)}
                    aria-label={showClaimInput ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                    title={showClaimInput ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                  >
                    {showClaimInput ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
                <button
                  type="button"
                  className="connection-primary"
                  disabled={serverBusy || !claimInput.trim()}
                  onClick={() => void claimKey()}
                >
                  {L("认领", "Claim")}
                </button>
              </div>
              <div className="connection-keys">
                <h3>{L("已认领节点", "Claimed nodes")}</h3>
                {claimedKeys.length === 0 ? (
                  <div className="connection-muted">
                    {L("还没有已认领的有效 key。", "No active claimed keys yet.")}
                  </div>
                ) : null}
                <ul className="connection-key-list">
                  {claimedKeys.map((key) => (
                    <li key={`${key.harness_id}:${key.id}`}>
                      <div className="connection-key-main">
                        <span className="connection-key-name">
                          {key.name}
                          {key.local ? <em> {L("可能在本机", "maybe local")}</em> : null}
                        </span>
                        <span className="connection-key-meta">
                          {key.harness_id} · {key.frp_endpoint ?? L("未公布远程端点", "no FRP endpoint")}
                          {key.last_seen ? ` · ${L("最近在线", "last seen")} ${key.last_seen}` : ""}
                        </span>
                        <code className="connection-token connection-token-inline">{key.token}</code>
                      </div>
                      <div className="connection-key-actions">
                        <button
                          type="button"
                          onClick={() => void copyText(key.token, key.id)}
                        >
                          <Copy size={13} />{" "}
                          {copiedId === key.id ? L("已复制", "Copied") : L("复制 key", "Copy key")}
                        </button>
                        <button
                          type="button"
                          className="connection-primary"
                          disabled={connectingKeyId === key.id}
                          onClick={() => void connectClaimedKey(key)}
                        >
                          {connectingKeyId === key.id ? (
                            <LoaderCircle size={13} className="connection-spin" />
                          ) : (
                            <LogIn size={13} />
                          )}
                          {connectingKeyId === key.id ? L("连接中…", "Connecting…") : L("连接", "Connect")}
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
                <div className="connection-muted">
                  {L(
                    "撤销在节点本机进行；Server 列表可能滞后到下一次同步，Harness 始终作最终判定。",
                    "Revoke on the node machine; the Server list may lag until the next sync, and the Harness always has the final say.",
                  )}
                </div>
              </div>
            </div>
          ) : (
            <>
              <div className="connection-auth-toggle-row">
                <button
                  type="button"
                  className={authMode === "login" ? "connection-auth-toggle active" : "connection-auth-toggle"}
                  onClick={() => setAuthMode("login")}
                >
                  <LogIn size={14} /> {L("登录", "Sign in")}
                </button>
                <button
                  type="button"
                  className={authMode === "register" ? "connection-auth-toggle active" : "connection-auth-toggle"}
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
              <label className="connection-field">
                <span>{L("密码（至少 8 位）", "Password (8+ chars)")}</span>
                <div className="connection-input-wrap">
                  <LockKeyhole className="connection-input-icon" size={16} />
                  <input
                    className="connection-input"
                    type={showPassword ? "text" : "password"}
                    value={password}
                    onChange={(event) => setPassword(event.target.value)}
                    autoComplete={authMode === "register" ? "new-password" : "current-password"}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void submitAuth();
                    }}
                  />
                  <button
                    type="button"
                    className="connection-reveal"
                    onClick={() => setShowPassword((value) => !value)}
                    aria-label={showPassword ? L("隐藏密码", "Hide password") : L("显示密码", "Show password")}
                    title={showPassword ? L("隐藏密码", "Hide password") : L("显示密码", "Show password")}
                  >
                    {showPassword ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
              </label>
              <div className="connection-row">
                <button
                  type="button"
                  className="connection-primary connection-submit"
                  disabled={serverBusy}
                  onClick={() => void submitAuth()}
                >
                  {serverBusy ? (
                    <LoaderCircle size={16} className="connection-spin" />
                  ) : authMode === "register" ? (
                    <UserPlus size={16} />
                  ) : (
                    <LogIn size={16} />
                  )}
                  {serverBusy
                    ? L("请稍候…", "Please wait…")
                    : authMode === "register"
                      ? L("注册并登录", "Register & sign in")
                      : L("登录", "Sign in")}
                </button>
              </div>
            </>
          )}
          {serverError ? <div className="connection-error">{serverError}</div> : null}
          {serverNotice ? <div className="connection-notice">{serverNotice}</div> : null}
        </section>
      ) : null}

      <p className="connection-footer">
        {L(
          "仅向可信人员分发 key：知晓有效 key 即可直连，工具在节点机器执行；不承诺不可信多租户隔离。",
          "Share keys only with trusted people: anyone with a valid key can connect directly and tools execute on the node machine. Untrusted multi-tenant isolation is not promised.",
        )}
      </p>
    </div>
  );

  if (blocking) {
    return <div className="connection-gate">{content}</div>;
  }
  return (
    <div
      className="connection-overlay"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose?.();
      }}
    >
      {content}
    </div>
  );
}
