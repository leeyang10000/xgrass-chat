import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  LoaderCircle,
  LogIn,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { transport } from "../transport";
import type { LocalNodeContext } from "../transport";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import * as desktop from "../desktopBridge";
import {
  getSidecarConnectionState,
  localManagementContext,
  subscribeSidecarConnectionState,
} from "../sidecarConnection";
import type { DesktopSessionController } from "../desktopSession";
import { describeConnectError } from "../connectionErrors";
import {
  accountKeyIsConnectable,
  dedupeAccountKeys,
  deviceDisplayName,
  orderAccountKeys,
} from "../connection";
import { formatDateTime } from "../format";
import { HarnessError } from "../harnessClient";
import type {
  NodeKeyMeta,
  NodeLanStatus,
  NodeRelayStatus,
  NodeStatusResponse,
} from "../serverClient";
import type { NodeConnection } from "../connection";
import { nodeLanSummary, nodeLanSummaryLabel } from "../nodeLan";
import { SettingsSwitch } from "./SettingsSwitch";

const FALLBACK_HARNESS_NAME = "Xgrass Node";

type AuthDialog =
  | { kind: "add-key" }
  | { kind: "rename-key"; key: NodeKeyMeta }
  | { kind: "delete-key"; key: NodeKeyMeta };

export function AuthPanel({
  session,
  onClose,
  onOpenLogin,
}: {
  session: DesktopSessionController;
  onClose?: () => void;
  onOpenLogin?: () => void;
}) {
  const { locale } = useLocale();
  const zh = locale !== "en";
  const L = useCallback((zhText: string, enText: string) => (zh ? zhText : enText), [zh]);
  const sessionState = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const [sidecarState, setSidecarState] = useState(getSidecarConnectionState());
  const [connection, setConnection] = useState<NodeConnection | null>(transport.getConnection());

  useEffect(() => subscribeSidecarConnectionState(setSidecarState), []);
  useEffect(() => transport.subscribeConnection(setConnection), []);

  const isTauri = desktop.isTauri;
  const context = useMemo(() => localManagementContext(sidecarState.info), [sidecarState.info]);
  const contextKey = context ? `${context.origin}|${context.manageToken}` : "";
  const identityKey = `${sessionState.serverUrl}|${sessionState.user?.id ?? ""}|${connection?.id ?? ""}|${connection?.origin ?? ""}|${contextKey}`;

  // Local node key management state.
  const [nodeKeys, setNodeKeys] = useState<NodeKeyMeta[]>([]);
  const [nodeStatus, setNodeStatus] = useState<NodeStatusResponse | null>(null);
  const [relayStatus, setRelayStatus] = useState<NodeRelayStatus | null>(null);
  const [lanStatus, setLanStatus] = useState<NodeLanStatus | null>(null);
  const [localLoading, setLocalLoading] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);
  const [keyBusy, setKeyBusy] = useState(false);
  const [newKeyName, setNewKeyName] = useState("");
  const [newKeyToken, setNewKeyToken] = useState("");
  const [showNewKeyToken, setShowNewKeyToken] = useState(false);
  const [createdToken, setCreatedToken] = useState<{
    id: string;
    name: string;
    token: string;
  } | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [dialog, setDialog] = useState<AuthDialog | null>(null);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [relayBusy, setRelayBusy] = useState(false);
  const [lanBusy, setLanBusy] = useState(false);

  // Machine name state.
  const [nameDraft, setNameDraft] = useState("");
  const [nameBusy, setNameBusy] = useState(false);
  const nameBusyRef = useRef(false);

  const loadGeneration = useRef(0);
  const identityRef = useRef(identityKey);
  identityRef.current = identityKey;
  const sameIdentity = (start: string) => identityRef.current === start;

  const effectiveHarnessName = nodeStatus?.harness_name?.trim() || FALLBACK_HARNESS_NAME;
  const nameDraftEffective = nameDraft.trim() || effectiveHarnessName;
  const activeNodeKeys = nodeKeys.filter((key) => !key.revoked_at);
  const accountKeys = useMemo(() => {
    const deduped = dedupeAccountKeys(sessionState.keys);
    return orderAccountKeys(deduped, {
      isConnectable: (key) =>
        accountKeyIsConnectable(key, {
          isTauri,
          localHarnessId: nodeStatus?.harness_id ?? sidecarState.info?.harness_id,
          sidecarReady: sidecarState.phase === "ready",
        }),
    });
  }, [
    sessionState.keys,
    isTauri,
    nodeStatus?.harness_id,
    sidecarState.info?.harness_id,
    sidecarState.phase,
  ]);

  useEffect(() => {
    setNameDraft(effectiveHarnessName);
  }, [effectiveHarnessName]);

  const resetSensitive = useCallback(() => {
    setNodeKeys([]);
    setNodeStatus(null);
    setRelayStatus(null);
    setLanStatus(null);
    setLocalError(null);
    setNewKeyName("");
    setNewKeyToken("");
    setShowNewKeyToken(false);
    setCreatedToken(null);
    setRenameValue("");
    setCopiedId(null);
    setDialog(null);
    setDialogError(null);
    setKeyBusy(false);
    setRelayBusy(false);
    setLanBusy(false);
    setNameDraft("");
    setNameBusy(false);
    nameBusyRef.current = false;
  }, []);

  // Sensitive inputs, revealed values and old request results are cleared
  // whenever the account, Server address, active node or local context changes.
  useEffect(() => {
    loadGeneration.current += 1;
    resetSensitive();
  }, [identityKey, resetSensitive]);

  const loadLocal = useCallback(
    async (ctx: LocalNodeContext | null) => {
      if (!ctx) return;
      const generation = ++loadGeneration.current;
      const startIdentity = identityRef.current;
      setLocalLoading(true);
      setLocalError(null);
      try {
        const list = await transport.nodeKeys(ctx);
        if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
        setNodeKeys(list.keys ?? []);
        try {
          const status = await transport.nodeStatus(ctx);
          if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
          setNodeStatus(status);
          try {
            const relay = await transport.nodeRelayStatus(ctx);
            if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
            setRelayStatus(relay);
          } catch {
            if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
            setRelayStatus(null);
          }
          try {
            const lan = await transport.nodeLanStatus(ctx);
            if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
            setLanStatus(lan);
          } catch {
            if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
            setLanStatus(null);
          }
        } catch {
          if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
          setNodeStatus(null);
        }
      } catch (error) {
        if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
        setLocalError(describeConnectError(error));
      } finally {
        if (generation === loadGeneration.current && sameIdentity(startIdentity)) setLocalLoading(false);
      }
    },
    [],
  );

  useEffect(() => {
    if (!isTauri || !context) return;
    void loadLocal(context);
    return () => {
      loadGeneration.current += 1;
    };
  }, [isTauri, contextKey, loadLocal]);

  // While the Auth panel is open on desktop, keep local node/relay status
  // fresh so the local account row converges without reopening the panel.
  useEffect(() => {
    if (!isTauri || !context) return;
    let disposed = false;
    let inFlight = false;
    const startIdentity = identityRef.current;
    const poll = async () => {
      if (disposed || inFlight) return;
      inFlight = true;
      try {
        const status = await transport.nodeStatus(context);
        if (disposed || !sameIdentity(startIdentity)) return;
        setNodeStatus(status);
        try {
          const relay = await transport.nodeRelayStatus(context);
          if (disposed || !sameIdentity(startIdentity)) return;
          setRelayStatus(relay);
        } catch {
          if (!disposed && sameIdentity(startIdentity)) setRelayStatus(null);
        }
        try {
          const lan = await transport.nodeLanStatus(context);
          if (disposed || !sameIdentity(startIdentity)) return;
          setLanStatus(lan);
        } catch {
          if (!disposed && sameIdentity(startIdentity)) setLanStatus(null);
        }
      } catch {
        // Keep the last known local status; the account polling still runs.
      } finally {
        inFlight = false;
      }
    };
    const timer = window.setInterval(() => void poll(), 12_000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [isTauri, contextKey, context]);

  const copyText = async (
    text: string,
    id: string,
    onError?: (message: string) => void,
  ): Promise<boolean> => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((current) => (current === id ? null : current)), 1200);
      return true;
    } catch {
      const message = L("复制失败：请手动选择文本复制", "Copy failed: select the text manually");
      if (onError) onError(message);
      else toast.error(message);
      return false;
    }
  };

  const closeDialog = () => {
    if (keyBusy) return;
    setDialog(null);
    setDialogError(null);
    setCreatedToken(null);
    setNewKeyName("");
    setNewKeyToken("");
    setShowNewKeyToken(false);
    setRenameValue("");
  };

  const openAddDialog = () => {
    setNewKeyName("");
    setNewKeyToken("");
    setShowNewKeyToken(false);
    setCreatedToken(null);
    setDialogError(null);
    setDialog({ kind: "add-key" });
  };

  const openRenameDialog = (key: NodeKeyMeta) => {
    if (key.default) return;
    setRenameValue(key.name);
    setDialogError(null);
    setDialog({ kind: "rename-key", key });
  };

  const openDeleteDialog = (key: NodeKeyMeta) => {
    setDialogError(null);
    setDialog({ kind: "delete-key", key });
  };

  const commitName = async () => {
    if (!context || nameBusyRef.current) return;
    const startContext = context;
    const startIdentity = identityRef.current;
    const next = nameDraftEffective;
    if (next === effectiveHarnessName) {
      setNameDraft(next);
      return;
    }
    nameBusyRef.current = true;
    setNameBusy(true);
    try {
      const result = await transport.nodeSetName(next, startContext);
      if (!sameIdentity(startIdentity)) return;
      setNodeStatus((current) =>
        current ? { ...current, harness_name: result.harness_name } : current,
      );
      setNameDraft(result.harness_name);
      toast.success(
        L(
          "已保存，将在下次同步后更新到账号设备列表。",
          "Saved; the account device list updates after the next sync.",
        ),
      );
    } catch (error) {
      if (sameIdentity(startIdentity)) toast.error(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) {
        nameBusyRef.current = false;
        setNameBusy(false);
      }
    }
  };

  const describeCreateKeyError = (error: unknown) => {
    if (error instanceof HarnessError) {
      if (error.code === "invalid_token") {
        return L(
          "API Key 格式无效，须为字母或数字",
          "Invalid API key: use letters and digits only",
        );
      }
      if (error.code === "token_conflict") {
        return L("该 API Key 已存在", "This API key already exists");
      }
    }
    return describeConnectError(error);
  };

  const createLocalKey = async () => {
    if (keyBusy || !context) return;
    const startIdentity = identityRef.current;
    const startContext = context;
    setKeyBusy(true);
    setDialogError(null);
    try {
      const name = newKeyName.trim() || L("新 key", "New key");
      const token = newKeyToken.trim();
      const created = await transport.nodeCreateKey(name, token || undefined, startContext);
      if (!sameIdentity(startIdentity)) return;
      setCreatedToken({ id: created.key.id, name: created.key.name, token: created.token });
      setNewKeyName("");
      setNewKeyToken("");
      setShowNewKeyToken(false);
      toast.success(
        L(
          "已创建 key；原值只显示这一次，请立即复制保存。",
          "Key created; its value is shown once, copy it now.",
        ),
      );
      await loadLocal(startContext);
    } catch (error) {
      if (sameIdentity(startIdentity)) setDialogError(describeCreateKeyError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const useCreatedKey = async () => {
    if (!createdToken || !context || keyBusy) return;
    const startIdentity = identityRef.current;
    setKeyBusy(true);
    setDialogError(null);
    try {
      session.cancelPendingForDirect();
      const harnessId = nodeStatus?.harness_id || sidecarState.info?.harness_id || "";
      const next: NodeConnection = await transport.configureNode({
        origin: context.origin,
        token: createdToken.token,
        tokenKind: "api",
        ...(harnessId ? { harnessId } : {}),
        local: true,
        label: "这台电脑",
        source: "sidecar",
        manageToken: context.manageToken,
      });
      if (!sameIdentity(startIdentity)) return;
      if (next.tokenKind !== "api") {
        throw new Error(L("未通过聊天 Key 校验", "Chat key verification failed"));
      }
      session.noteDirectConnection();
      setCreatedToken(null);
      setDialog(null);
      setDialogError(null);
      onClose?.();
    } catch (error) {
      if (sameIdentity(startIdentity)) setDialogError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const revealLocalKey = async (id: string) => {
    if (!context) return;
    const startIdentity = identityRef.current;
    try {
      const revealed = await transport.nodeRevealKey(id, context);
      if (!sameIdentity(startIdentity)) return;
      const copied = await copyText(revealed.token, id);
      if (!copied || !sameIdentity(startIdentity)) return;
      toast.success(
        L("已复制 key 原值（仅本机管理）", "Copied the key value (local management only)"),
      );
    } catch (error) {
      if (sameIdentity(startIdentity)) toast.error(describeConnectError(error));
    }
  };

  const commitRename = async (key: NodeKeyMeta) => {
    if (!context || keyBusy) return;
    if (key.default) {
      setDialogError(L("中继默认密钥不能改名", "The relay default key cannot be renamed"));
      return;
    }
    const next = renameValue.trim();
    if (!next) {
      setDialogError(L("名称不能为空", "Name must not be empty"));
      return;
    }
    if (next === key.name) {
      setDialog(null);
      setDialogError(null);
      return;
    }
    const startIdentity = identityRef.current;
    const startContext = context;
    setKeyBusy(true);
    setDialogError(null);
    try {
      await transport.nodeRenameKey(key.id, next, startContext);
      if (!sameIdentity(startIdentity)) return;
      setDialog(null);
      setDialogError(null);
      setRenameValue("");
      toast.success(L("已重命名 key。", "Key renamed."));
      await loadLocal(startContext);
    } catch (error) {
      if (sameIdentity(startIdentity)) setDialogError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const revokeLocalKey = async (key: NodeKeyMeta) => {
    if (!context || keyBusy) return;
    const startIdentity = identityRef.current;
    const startContext = context;
    setKeyBusy(true);
    setDialogError(null);
    try {
      await transport.nodeRevokeKey(key.id, startContext);
      if (!sameIdentity(startIdentity)) return;
      setDialog(null);
      setDialogError(null);
      toast.success(
        L(
          "已删除该 key；新请求和事件流会立即被拒绝。",
          "Key deleted; new requests and event streams are rejected immediately.",
        ),
      );
      await loadLocal(startContext);
      if (!sameIdentity(startIdentity)) return;
      await transport.nodeSyncNow(startContext).catch(() => {});
      if (!sameIdentity(startIdentity)) return;
      await session.refreshKeys();
      if (!sameIdentity(startIdentity)) return;
      const current = transport.getConnection();
      if (
        current?.local &&
        current.origin === startContext.origin &&
        current.tokenKind === "api" &&
        current.token
      ) {
        try {
          await transport.probeNodeMeta(current.origin, current.token, undefined, current.trustedCa);
        } catch (error) {
          if (error instanceof HarnessError && error.status === 401) {
            transport.disconnectNode("key_revoked");
          }
        }
      }
    } catch (error) {
      if (sameIdentity(startIdentity)) setDialogError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const toggleRelay = async (enabled: boolean) => {
    if (!context || !relayStatus || relayBusy || relayStatus.managed_by_env) return;
    setRelayBusy(true);
    try {
      const next = await transport.nodeSetRelayEnabled(enabled, context);
      setRelayStatus(next);
      void session.refreshKeys();
      const current = transport.getConnection();
      if (!next.enabled && current && current.source === "relay") {
        transport.disconnectNode("relay_disabled");
      }
    } catch (error) {
      toast.error(describeConnectError(error));
    } finally {
      setRelayBusy(false);
    }
  };

  const toggleLan = async (enabled: boolean) => {
    if (!context || !lanStatus || lanBusy || lanStatus.managed_by_cli) return;
    setLanBusy(true);
    try {
      const next = await transport.nodeSetLanEnabled(enabled, context);
      setLanStatus(next);
    } catch (error) {
      toast.error(describeConnectError(error));
    } finally {
      setLanBusy(false);
    }
  };

  const relayStatusText = (
    status: string | null | undefined,
    desired?: boolean,
    connected?: boolean,
  ) => {
    if (connected) return L("已连接", "Connected");
    switch (status) {
      case "ready":
        return L("可连接", "Available");
      case "connecting":
        return L("连接中", "Connecting");
      case "offline":
      case "disabled":
        return L("不在线", "Offline");
      case "revoked":
        return L("已撤销", "Revoked");
      case "unsupported":
        return L("协议不兼容", "Unsupported");
      default:
        return desired ? L("连接中", "Connecting") : L("不在线", "Offline");
    }
  };

  const relayReasonText = (code: string | null | undefined) => {
    switch (code) {
      case "remote_denied":
        return L("服务器未授权", "Server denied");
      case "enrollment_required":
        return L("尚未绑定账号", "Not enrolled");
      case "policy_conflict":
        return L("同步冲突", "Sync conflict");
      case "sync_failed":
      case "sync_required":
        return L("等待同步", "Waiting to sync");
      case "awaiting_ack":
        return L("等待服务器确认", "Waiting for server ack");
      default:
        return null;
    }
  };

  const formatStamp = (value: string | null | undefined) => {
    if (!value) return L("—", "—");
    const parsed = new Date(value);
    if (!Number.isFinite(parsed.getTime())) return value;
    return formatDateTime(value);
  };

  const renderDialog = (title: string, body: ReactNode, actions: ReactNode) =>
    createPortal(
      <div
        className="connection-subdialog-overlay"
        role="presentation"
        onMouseDown={(event) => {
          if (event.target === event.currentTarget) closeDialog();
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

  const addKeyDialog =
    dialog?.kind === "add-key"
      ? renderDialog(
          createdToken
            ? L("API Key 已创建", "API key created")
            : L("添加 API Key", "Add API key"),
          createdToken ? (
            <>
              <div className="connection-created">
                <div className="connection-created-title">
                  <Check size={14} />{" "}
                  {L("新 key 原值（仅显示一次）", "New key value (shown once)")}：
                  {createdToken.name}
                </div>
                <code className="connection-token">{createdToken.token}</code>
                <div className="connection-row">
                  <button
                    type="button"
                    className="connection-secondary"
                    onClick={() =>
                      void copyText(
                        createdToken.token,
                        `created:${createdToken.id}`,
                        (message) => setDialogError(message),
                      )
                    }
                  >
                    <Copy size={13} />{" "}
                    {copiedId === `created:${createdToken.id}`
                      ? L("已复制", "Copied")
                      : L("复制", "Copy")}
                  </button>
                </div>
              </div>
              <p className="settings-hint">
                {L(
                  "关闭后无法再次查看原值，请立即复制保存。",
                  "The value cannot be viewed again after closing; copy it now.",
                )}
              </p>
              {dialogError ? <div className="connection-error">{dialogError}</div> : null}
            </>
          ) : (
            <>
              <label className="connection-field">
                <span>{L("key 名称", "Key name")}</span>
                <input
                  className="connection-input"
                  value={newKeyName}
                  onChange={(event) => setNewKeyName(event.target.value)}
                  placeholder={L("新 key 名称", "New key name")}
                  maxLength={80}
                  disabled={keyBusy}
                  autoFocus
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void createLocalKey();
                  }}
                />
              </label>
              <div className="connection-field">
                <span>{L("API Key", "API Key")}</span>
                <div className="connection-input-wrap">
                  <input
                    className="connection-input"
                    aria-label={L("API Key", "API Key")}
                    type={showNewKeyToken ? "text" : "password"}
                    value={newKeyToken}
                    onChange={(event) => setNewKeyToken(event.target.value)}
                    placeholder={L("留空则自动生成", "Leave empty to auto-generate")}
                    autoComplete="off"
                    spellCheck={false}
                    disabled={keyBusy}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void createLocalKey();
                    }}
                  />
                  <button
                    type="button"
                    className="connection-reveal"
                    disabled={keyBusy}
                    onClick={() => setShowNewKeyToken((value) => !value)}
                    aria-label={
                      showNewKeyToken
                        ? L("隐藏 API Key", "Hide API key")
                        : L("显示 API Key", "Show API key")
                    }
                  >
                    {showNewKeyToken ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
                <span className="settings-hint">
                  {L(
                    "手填须为字母或数字；关闭后原值只显示一次。",
                    "Custom keys may use letters and digits; the value is shown only once after closing.",
                  )}
                </span>
              </div>
              {dialogError ? <div className="connection-error">{dialogError}</div> : null}
            </>
          ),
          createdToken ? (
            <>
              <button
                type="button"
                className="connection-secondary"
                disabled={keyBusy}
                onClick={() => void useCreatedKey()}
              >
                {keyBusy ? (
                  <LoaderCircle size={13} className="connection-spin" />
                ) : (
                  <LogIn size={13} />
                )}
                {L("使用此 key 连接", "Use this key to connect")}
              </button>
              <button
                type="button"
                className="connection-primary"
                disabled={keyBusy}
                onClick={() => closeDialog()}
              >
                {L("完成", "Done")}
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="connection-secondary"
                disabled={keyBusy}
                onClick={() => closeDialog()}
              >
                {L("取消", "Cancel")}
              </button>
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
                {L("创建", "Create")}
              </button>
            </>
          ),
        )
      : null;

  const renameDialog = (() => {
    if (dialog?.kind !== "rename-key" || dialog.key.default) return null;
    const key = dialog.key;
    return renderDialog(
      L("编辑 API Key", "Edit API key"),
      <>
        <label className="connection-field">
          <span>{L("名称", "Name")}</span>
          <input
            className="connection-input"
            value={renameValue}
            onChange={(event) => setRenameValue(event.target.value)}
            placeholder={L("key 名称", "Key name")}
            maxLength={80}
            disabled={keyBusy}
            autoFocus
            onKeyDown={(event) => {
              if (event.key === "Enter") void commitRename(key);
              if (event.key === "Escape") closeDialog();
            }}
          />
        </label>
        {dialogError ? <div className="connection-error">{dialogError}</div> : null}
      </>,
      <>
        <button
          type="button"
          className="connection-secondary"
          disabled={keyBusy}
          onClick={() => closeDialog()}
        >
          {L("取消", "Cancel")}
        </button>
        <button
          type="button"
          className="connection-primary"
          disabled={keyBusy || !renameValue.trim()}
          onClick={() => void commitRename(key)}
        >
          {keyBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
          {L("保存", "Save")}
        </button>
      </>,
    );
  })();

  const deleteDialog = (() => {
    if (dialog?.kind !== "delete-key") return null;
    const key = dialog.key;
    return renderDialog(
      L("删除 API Key", "Delete API key"),
      <>
        <p className="settings-hint">
          {L(
            `删除「${key.name}」？新请求和事件流会立即被拒绝，Server 列表可能滞后到下次同步。`,
            `Delete "${key.name}"? New requests and event streams are rejected immediately; the Server list may lag until the next sync.`,
          )}
        </p>
        {dialogError ? <div className="connection-error">{dialogError}</div> : null}
      </>,
      <>
        <button
          type="button"
          className="connection-secondary"
          disabled={keyBusy}
          onClick={() => closeDialog()}
        >
          {L("取消", "Cancel")}
        </button>
        <button
          type="button"
          className="connection-primary auth-danger-button"
          disabled={keyBusy}
          onClick={() => void revokeLocalKey(key)}
        >
          {keyBusy ? (
            <LoaderCircle size={14} className="connection-spin" />
          ) : (
            <Trash2 size={13} />
          )}
          {L("删除", "Delete")}
        </button>
      </>,
    );
  })();

  const lanSummaryKind = nodeLanSummary(lanStatus);
  const lanSummary = [
    nodeLanSummaryLabel(lanSummaryKind, zh),
    ...(lanSummaryKind === "error" && lanStatus?.error ? [lanStatus.error] : []),
  ].join(" · ");

  const relaySummary = relayStatus
    ? [
        relayStatus.enabled ? L("已开启", "On") : L("已关闭", "Off"),
        ...(relayStatus.enabled
          ? [
              relayStatusText(relayStatus.status, true),
              ...(relayReasonText(relayStatus.reason_code)
                ? [relayReasonText(relayStatus.reason_code)]
                : []),
            ]
          : []),
        ...(relayStatus.managed_by_env ? [L("环境管理", "Managed by env")] : []),
      ].join(" · ")
    : L("暂无法获取远程访问状态", "Remote access status unavailable");

  return (
    <>
      <div className="settings-form auth-pane">
        {isTauri && !context ? (
          <div className="connection-error">
            {sidecarState.phase === "failed" && sidecarState.error
              ? sidecarState.error
              : L(
                  "当前没有本机管理权限（sidecar 未就绪或未提供本机管理凭据），无法管理本机设置和 Key。",
                  "No local management permission is available (the sidecar is not ready or exposes no management credential); local settings and keys cannot be managed.",
                )}
          </div>
        ) : null}

        <section className="settings-section">
          {!isTauri ? (
            <>
              <h3 className="settings-section-title">{L("机器名称", "Machine name")}</h3>
              <p className="settings-hint">
                {L("机器名称仅桌面可用。", "Machine name is desktop-only.")}
              </p>
            </>
          ) : (
            <>
              <div className="auth-name-row">
                <label className="settings-row-title" htmlFor="auth-machine-name">
                  {L("机器名称", "Machine name")}
                </label>
                <input
                  id="auth-machine-name"
                  className="auth-inline-input"
                  value={nameDraft}
                  onChange={(event) => {
                    setNameDraft(event.target.value);
                  }}
                  onBlur={() => void commitName()}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      event.currentTarget.blur();
                    }
                    if (event.key === "Escape") {
                      setNameDraft(effectiveHarnessName);
                    }
                  }}
                  placeholder={
                    nodeStatus ? effectiveHarnessName : L("电脑名称", "Computer name")
                  }
                  maxLength={80}
                  autoComplete="off"
                  spellCheck={false}
                  disabled={!context || nameBusy || localLoading}
                />
                <button
                  type="button"
                  className="settings-save"
                  disabled={
                    !context ||
                    nameBusy ||
                    localLoading ||
                    nameDraftEffective === effectiveHarnessName
                  }
                  onClick={() => void commitName()}
                >
                  {nameBusy ? <LoaderCircle size={13} className="connection-spin" /> : null}
                  {L("保存", "Save")}
                </button>
              </div>
            </>
          )}
        </section>

        <section className="settings-section">
          <h3 className="settings-section-title">{L("远程访问", "Remote access")}</h3>
          {!isTauri ? (
            <p className="settings-hint">
              {L("远程访问开关仅桌面可用。", "Remote access is desktop-only.")}
            </p>
          ) : (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">{L("允许远程访问", "Allow remote access")}</h3>
                  <p className="settings-hint">{relaySummary}</p>
                </div>
                <SettingsSwitch
                  checked={Boolean(relayStatus?.enabled)}
                  disabled={
                    !relayStatus || !context || relayBusy || Boolean(relayStatus.managed_by_env)
                  }
                  label={L("允许远程访问", "Allow remote access")}
                  onChange={(next) => void toggleRelay(next)}
                />
              </div>
            </>
          )}
        </section>

        <section className="settings-section">
          <h3 className="settings-section-title">{L("局域网", "LAN")}</h3>
          {!isTauri ? (
            <p className="settings-hint">
              {L("局域网连接仅桌面可用。", "LAN connections are desktop-only.")}
            </p>
          ) : (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {L("允许局域网连接", "Allow LAN connections")}
                  </h3>
                  <p className="settings-hint">{lanSummary}</p>
                </div>
                <SettingsSwitch
                  checked={Boolean(lanStatus?.enabled)}
                  disabled={
                    !lanStatus || !context || lanBusy || Boolean(lanStatus.managed_by_cli)
                  }
                  label={L("允许局域网连接", "Allow LAN connections")}
                  onChange={(next) => void toggleLan(next)}
                />
              </div>
            </>
          )}
        </section>

        <section className="settings-section">
          <div className="auth-table-head">
            <h3 className="settings-section-title">{L("API Key", "API Key")}</h3>
            {isTauri && context ? (
              <button
                type="button"
                className="settings-cancel auth-add-button"
                onClick={openAddDialog}
              >
                <Plus size={13} /> {L("添加", "Add")}
              </button>
            ) : null}
          </div>
          <p className="settings-hint">
            {L(
              "节点会保留一把初始化中继密钥（不可删除），只用于远程访问，不锁局域网。局域网在未添加其他用户密钥前可免密连接。",
              "Each node keeps an initialization relay key that cannot be deleted. It is for remote access only and does not lock LAN. LAN stays open until you add another user key.",
            )}
          </p>
          {!isTauri ? (
            <p className="settings-hint">
              {L("本机 API Key 仅桌面可用。", "Local API keys are desktop-only.")}
            </p>
          ) : !context ? (
            <p className="settings-hint">
              {L(
                "本机管理权限不可用，无法管理本机 API Key。",
                "Local management permission is unavailable; local API keys cannot be managed.",
              )}
            </p>
          ) : (
            <>
              {localError ? <div className="connection-error">{localError}</div> : null}
              <table className="auth-table">
                <thead>
                  <tr>
                    <th>{L("名称", "Name")}</th>
                    <th>{L("创建时间", "Created")}</th>
                    <th className="auth-table-actions-head">{L("操作", "Actions")}</th>
                  </tr>
                </thead>
                <tbody>
                  {activeNodeKeys.map((key) => {
                    const revoked = Boolean(key.revoked_at);
                    return (
                      <tr key={key.id} data-revoked={revoked ? "true" : undefined}>
                        <td>
                          <div className="auth-key-name-row">
                            <span className="connection-key-name">{key.name}</span>
                            {key.default && !revoked ? (
                              <span
                                className="auth-key-badge relay"
                                title={L(
                                  "初始化中继密钥，不可删除，不影响局域网",
                                  "Initialization relay key; cannot be deleted; does not lock LAN",
                                )}
                              >
                                {L("中继默认", "Relay default")}
                              </span>
                            ) : null}
                            {revoked ? (
                              <span className="auth-key-badge revoked">
                                {L("已撤销", "revoked")}
                              </span>
                            ) : null}
                          </div>
                          {key.default && !revoked ? (
                            <div className="connection-key-meta">
                              {L(
                                "仅用于远程访问，不影响局域网",
                                "Remote access only; does not lock LAN",
                              )}
                            </div>
                          ) : null}
                        </td>
                        <td title={key.created_at}>
                          <span className="connection-key-meta">
                            {formatStamp(key.created_at)}
                          </span>
                          {revoked && key.revoked_at ? (
                            <div className="connection-key-meta">
                              {L("撤销于 ", "revoked ")}
                              {formatStamp(key.revoked_at)}
                            </div>
                          ) : null}
                        </td>
                        <td>
                          {!revoked ? (
                            <div className="connection-key-actions auth-table-actions">
                              <button
                                type="button"
                                title={L("复制 key 原值", "Copy key value")}
                                onClick={() => void revealLocalKey(key.id)}
                              >
                                <Copy size={13} />{" "}
                                {copiedId === key.id ? L("已复制", "Copied") : L("复制", "Copy")}
                              </button>
                              {!key.default ? (
                                <button
                                  type="button"
                                  title={L("编辑名称", "Edit name")}
                                  disabled={keyBusy}
                                  onClick={() => openRenameDialog(key)}
                                >
                                  <Pencil size={13} /> {L("编辑", "Edit")}
                                </button>
                              ) : null}
                              {!key.default ? (
                                <button
                                  type="button"
                                  className="danger"
                                  title={L("删除 key", "Delete key")}
                                  disabled={keyBusy}
                                  onClick={() => openDeleteDialog(key)}
                                >
                                  <Trash2 size={13} /> {L("删除", "Delete")}
                                </button>
                              ) : null}
                            </div>
                          ) : null}
                        </td>
                      </tr>
                    );
                  })}
                  {activeNodeKeys.length === 0 && !localError ? (
                    <tr>
                      <td colSpan={3} className="connection-empty">
                        {localLoading
                          ? L("正在加载本机 Key…", "Loading local keys…")
                          : L("暂无 key", "No keys")}
                      </td>
                    </tr>
                  ) : null}
                </tbody>
              </table>
            </>
          )}
        </section>

        <section className="settings-section">
          <div className="auth-table-head">
            <h3 className="settings-section-title">{L("账号设备", "Account devices")}</h3>
            {sessionState.user ? (
              <div className="auth-table-head-actions">
                <button
                  type="button"
                  className="connection-icon-btn"
                  title={L("刷新", "Refresh")}
                  aria-label={L("刷新账号设备", "Refresh account devices")}
                  disabled={sessionState.keysLoading}
                  onClick={() => void session.refreshKeys()}
                >
                  <RefreshCw
                    size={13}
                    className={sessionState.keysLoading ? "connection-spin" : undefined}
                  />
                </button>
              </div>
            ) : null}
          </div>
          {!sessionState.user ? (
            <>
              <p className="settings-hint">
                {L(
                  "登录 Server 账号后可查看账号设备。",
                  "Sign in to a Server account to see account devices.",
                )}
              </p>
              <div>
                <button
                  type="button"
                  className="connection-primary"
                  onClick={() => {
                    session.showOtherConnections(false);
                    onOpenLogin?.();
                  }}
                >
                  <LogIn size={14} /> {L("前往登录", "Go to sign in")}
                </button>
              </div>
            </>
          ) : (
            <>
              <div className="auth-account-line">
                <span className="connection-key-meta">
                  {L("当前账号：", "Signed in as: ")}
                  {sessionState.user.email}
                </span>
              </div>
              {sessionState.serverReachable !== null ? (
                <div
                  className={
                    sessionState.serverReachable ? "connection-key-meta" : "connection-error"
                  }
                  role="status"
                  title={
                    !sessionState.serverReachable
                      ? sessionState.serverHealthError ?? undefined
                      : undefined
                  }
                >
                  {sessionState.serverReachable
                    ? L("Server 可达", "Server reachable")
                    : L("无法连接 Server", "Cannot reach Server")}
                </div>
              ) : null}
              {sessionState.keysError ? (
                <div className="connection-error">{sessionState.keysError}</div>
              ) : null}
              <table className="auth-table">
                <thead>
                  <tr>
                    <th>{L("名称", "Name")}</th>
                    <th>{L("远程状态", "Remote status")}</th>
                    <th>{L("最近可见", "Last seen")}</th>
                  </tr>
                </thead>
                <tbody>
                  {accountKeys.map((key) => {
                    const isLocalRow = Boolean(
                      nodeStatus?.harness_id && key.harness_id === nodeStatus.harness_id,
                    );
                    const remoteStatus =
                      isLocalRow && relayStatus ? relayStatus.status : key.relay_status;
                    const remoteDesired = isLocalRow ? Boolean(relayStatus?.enabled) : undefined;
                    const connected = Boolean(
                      connection &&
                        connection.tokenKind === "api" &&
                        key.harness_id &&
                        (connection.id === key.harness_id || connection.harnessId === key.harness_id),
                    );
                    return (
                      <tr key={`${key.harness_id}:${key.id}`}>
                        <td>{deviceDisplayName(key, accountKeys)}</td>
                        <td>{relayStatusText(remoteStatus, remoteDesired, connected)}</td>
                        <td title={key.last_seen ?? undefined}>{formatStamp(key.last_seen)}</td>
                      </tr>
                    );
                  })}
                  {accountKeys.length === 0 ? (
                    <tr>
                      <td colSpan={3} className="connection-empty">
                        {sessionState.keysLoading
                          ? L("正在加载账号设备…", "Loading account devices…")
                          : L("暂无已认领设备", "No claimed devices")}
                      </td>
                    </tr>
                  ) : null}
                </tbody>
              </table>
            </>
          )}
        </section>
      </div>
      {addKeyDialog}
      {renameDialog}
      {deleteDialog}
    </>
  );
}
