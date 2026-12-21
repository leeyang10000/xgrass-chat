import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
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
import * as desktop from "../desktopBridge";
import {
  getSidecarConnectionState,
  localManagementContext,
  subscribeSidecarConnectionState,
} from "../sidecarConnection";
import type { DesktopSessionController } from "../desktopSession";
import { describeConnectError } from "../connectionErrors";
import { deviceDisplayName } from "../connection";
import { formatDateTime } from "../format";
import { HarnessError } from "../harnessClient";
import type {
  NodeKeyMeta,
  NodeRelayStatus,
  NodeStatusResponse,
} from "../serverClient";
import type { NodeConnection } from "../connection";
import { SettingsSwitch } from "./SettingsSwitch";

const DEFAULT_HARNESS_NAME = "Xgrass Node";

type AuthDialog =
  | { kind: "add-key" }
  | { kind: "rename-key"; key: NodeKeyMeta }
  | { kind: "delete-key"; key: NodeKeyMeta }
  | { kind: "claim" };

export function AuthPanel({
  session,
  onClose,
}: {
  session: DesktopSessionController;
  onClose?: () => void;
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
  const [localLoading, setLocalLoading] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyError, setKeyError] = useState<string | null>(null);
  const [keyNotice, setKeyNotice] = useState<string | null>(null);
  const [newKeyName, setNewKeyName] = useState("");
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
  const [relayError, setRelayError] = useState<string | null>(null);
  const [enrollCode, setEnrollCode] = useState("");
  const [enrollBusy, setEnrollBusy] = useState(false);
  const [enrollError, setEnrollError] = useState<string | null>(null);
  const [enrollNotice, setEnrollNotice] = useState<string | null>(null);

  // Machine name state.
  const [nameDraft, setNameDraft] = useState(DEFAULT_HARNESS_NAME);
  const [nameBusy, setNameBusy] = useState(false);
  const [nameError, setNameError] = useState<string | null>(null);
  const [nameNotice, setNameNotice] = useState<string | null>(null);
  const nameBusyRef = useRef(false);

  // Server claim state.
  const [claimInput, setClaimInput] = useState("");
  const [showClaim, setShowClaim] = useState(false);
  const [claimBusy, setClaimBusy] = useState(false);
  const [claimError, setClaimError] = useState<string | null>(null);
  const [claimNotice, setClaimNotice] = useState<string | null>(null);

  const loadGeneration = useRef(0);
  const identityRef = useRef(identityKey);
  identityRef.current = identityKey;
  const sameIdentity = (start: string) => identityRef.current === start;

  const effectiveHarnessName = nodeStatus?.harness_name?.trim() || DEFAULT_HARNESS_NAME;
  const nameDraftEffective = nameDraft.trim() || DEFAULT_HARNESS_NAME;

  useEffect(() => {
    setNameDraft(effectiveHarnessName);
  }, [effectiveHarnessName]);

  const resetSensitive = useCallback(() => {
    setNodeKeys([]);
    setNodeStatus(null);
    setRelayStatus(null);
    setLocalError(null);
    setKeyError(null);
    setKeyNotice(null);
    setNewKeyName("");
    setCreatedToken(null);
    setRenameValue("");
    setCopiedId(null);
    setDialog(null);
    setDialogError(null);
    setRelayError(null);
    setEnrollCode("");
    setEnrollError(null);
    setEnrollNotice(null);
    setClaimInput("");
    setShowClaim(false);
    setClaimError(null);
    setClaimNotice(null);
    setClaimBusy(false);
    setKeyBusy(false);
    setRelayBusy(false);
    setEnrollBusy(false);
    setNameDraft(DEFAULT_HARNESS_NAME);
    setNameError(null);
    setNameNotice(null);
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
            setRelayError(null);
          } catch {
            if (generation !== loadGeneration.current || !sameIdentity(startIdentity)) return;
            setRelayStatus(null);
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

  const copyText = async (
    text: string,
    id: string,
    onError?: (message: string) => void,
  ) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((current) => (current === id ? null : current)), 1200);
    } catch {
      const message = L("复制失败：请手动选择文本复制", "Copy failed: select the text manually");
      if (onError) onError(message);
      else setKeyError(message);
    }
  };

  const closeDialog = () => {
    if (keyBusy || claimBusy) return;
    setDialog(null);
    setDialogError(null);
    setCreatedToken(null);
    setNewKeyName("");
    setRenameValue("");
    setClaimInput("");
    setShowClaim(false);
    setClaimError(null);
  };

  const openAddDialog = () => {
    setNewKeyName("");
    setCreatedToken(null);
    setDialogError(null);
    setKeyNotice(null);
    setDialog({ kind: "add-key" });
  };

  const openRenameDialog = (key: NodeKeyMeta) => {
    setRenameValue(key.name);
    setDialogError(null);
    setKeyNotice(null);
    setDialog({ kind: "rename-key", key });
  };

  const openDeleteDialog = (key: NodeKeyMeta) => {
    setDialogError(null);
    setKeyNotice(null);
    setDialog({ kind: "delete-key", key });
  };

  const openClaimDialog = () => {
    setClaimInput("");
    setShowClaim(false);
    setClaimError(null);
    setClaimNotice(null);
    setDialogError(null);
    setDialog({ kind: "claim" });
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
    setNameError(null);
    setNameNotice(null);
    try {
      const result = await transport.nodeSetName(next, startContext);
      if (!sameIdentity(startIdentity)) return;
      setNodeStatus((current) =>
        current ? { ...current, harness_name: result.harness_name } : current,
      );
      setNameDraft(result.harness_name);
      setNameNotice(
        L(
          "已保存，将在下次同步后更新到账号设备列表。",
          "Saved; the account device list updates after the next sync.",
        ),
      );
    } catch (error) {
      if (sameIdentity(startIdentity)) setNameError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) {
        nameBusyRef.current = false;
        setNameBusy(false);
      }
    }
  };

  const createLocalKey = async () => {
    if (keyBusy || !context) return;
    const startIdentity = identityRef.current;
    const startContext = context;
    setKeyBusy(true);
    setDialogError(null);
    setKeyError(null);
    setKeyNotice(null);
    try {
      const name = newKeyName.trim() || L("新 key", "New key");
      const created = await transport.nodeCreateKey(name, startContext);
      if (!sameIdentity(startIdentity)) return;
      setCreatedToken({ id: created.key.id, name: created.key.name, token: created.token });
      setNewKeyName("");
      setKeyNotice(
        L(
          "已创建 key；原值只显示这一次，请立即复制保存。",
          "Key created; its value is shown once, copy it now.",
        ),
      );
      await loadLocal(startContext);
    } catch (error) {
      if (sameIdentity(startIdentity)) setDialogError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const useCreatedKey = async () => {
    if (!createdToken || !context || keyBusy) return;
    const startIdentity = identityRef.current;
    setKeyBusy(true);
    setDialogError(null);
    setKeyError(null);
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
    setKeyError(null);
    try {
      const revealed = await transport.nodeRevealKey(id, context);
      if (!sameIdentity(startIdentity)) return;
      await copyText(revealed.token, id);
      if (!sameIdentity(startIdentity)) return;
      setKeyNotice(L("已复制 key 原值（仅本机管理）", "Copied the key value (local management only)"));
    } catch (error) {
      if (sameIdentity(startIdentity)) setKeyError(describeConnectError(error));
    }
  };

  const commitRename = async (key: NodeKeyMeta) => {
    if (!context || keyBusy) return;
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
    setKeyError(null);
    try {
      await transport.nodeRenameKey(key.id, next, startContext);
      if (!sameIdentity(startIdentity)) return;
      setDialog(null);
      setDialogError(null);
      setRenameValue("");
      setKeyNotice(L("已重命名 key。", "Key renamed."));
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
    setKeyError(null);
    setKeyNotice(null);
    try {
      await transport.nodeRevokeKey(key.id, startContext);
      if (!sameIdentity(startIdentity)) return;
      setDialog(null);
      setDialogError(null);
      setKeyNotice(
        L(
          "已删除该 key；新请求和事件流会立即被拒绝。",
          "Key deleted; new requests and event streams are rejected immediately.",
        ),
      );
      await loadLocal(startContext);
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
    setRelayError(null);
    try {
      const next = await transport.nodeSetRelayEnabled(enabled, context);
      setRelayStatus(next);
      const current = transport.getConnection();
      if (!next.enabled && current && current.source === "relay") {
        transport.disconnectNode("relay_disabled");
      }
    } catch (error) {
      setRelayError(describeConnectError(error));
    } finally {
      setRelayBusy(false);
    }
  };

  const enrollLocalNode = async () => {
    if (!context || enrollBusy) return;
    const code = enrollCode.trim();
    if (!code) {
      setEnrollError(L("请输入一次性登记码", "Enter the one-time enrollment code"));
      return;
    }
    const startIdentity = identityRef.current;
    const startContext = context;
    setEnrollBusy(true);
    setEnrollError(null);
    setEnrollNotice(null);
    try {
      await transport.nodeEnroll({ server_url: sessionState.serverUrl, code }, startContext);
      if (!sameIdentity(startIdentity)) return;
      setEnrollCode("");
      setEnrollNotice(L("已登记这台电脑。", "This computer enrolled."));
      await loadLocal(startContext);
    } catch (error) {
      if (sameIdentity(startIdentity)) setEnrollError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setEnrollBusy(false);
    }
  };

  const submitClaim = async () => {
    if (claimBusy) return;
    const startIdentity = identityRef.current;
    setClaimBusy(true);
    setClaimError(null);
    setClaimNotice(null);
    const error = await session.claimKey(claimInput);
    if (!sameIdentity(startIdentity)) return;
    setClaimBusy(false);
    if (error) {
      setClaimError(error);
      return;
    }
    setClaimInput("");
    setShowClaim(false);
    setDialog(null);
    setDialogError(null);
    setClaimNotice(
      L(
        "认领成功，账号设备列表已刷新；当前聊天连接不会被自动切换。",
        "Key claimed and the account device list refreshed; the current chat connection was not switched.",
      ),
    );
  };

  const relayStatusText = (status: string | null | undefined) => {
    switch (status) {
      case "ready":
        return L("可远程访问", "Ready");
      case "connecting":
        return L("连接中", "Connecting");
      case "offline":
        return L("离线（等待重连）", "Offline (retrying)");
      case "revoked":
        return L("已撤销", "Revoked");
      case "unsupported":
        return L("协议不兼容", "Unsupported");
      default:
        return L("未启用", "Not enabled");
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
    if (dialog?.kind !== "rename-key") return null;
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

  const claimDialog =
    dialog?.kind === "claim"
      ? renderDialog(
          L("认领节点 API Key", "Claim node API key"),
          <>
            <label className="connection-field">
              <span>{L("节点 key（xg_…）", "Node key (xg_…)")}</span>
              <div className="connection-input-wrap">
                <KeyRound className="connection-input-icon" size={16} />
                <input
                  className="connection-input"
                  aria-label={L("认领节点 key", "Claim node key")}
                  type={showClaim ? "text" : "password"}
                  value={claimInput}
                  onChange={(event) => setClaimInput(event.target.value)}
                  placeholder={L("粘贴节点 key（xg_…）", "Paste node key (xg_…)")}
                  autoComplete="off"
                  autoFocus
                  disabled={claimBusy}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submitClaim();
                  }}
                />
                <button
                  type="button"
                  className="connection-reveal"
                  onClick={() => setShowClaim((value) => !value)}
                  aria-label={showClaim ? L("隐藏 key", "Hide key") : L("显示 key", "Show key")}
                >
                  {showClaim ? <EyeOff size={16} /> : <Eye size={16} />}
                </button>
              </div>
            </label>
            {claimError ? <div className="connection-error">{claimError}</div> : null}
          </>,
          <>
            <button
              type="button"
              className="connection-secondary"
              disabled={claimBusy}
              onClick={() => closeDialog()}
            >
              {L("取消", "Cancel")}
            </button>
            <button
              type="button"
              className="connection-primary"
              disabled={claimBusy || !claimInput.trim()}
              onClick={() => void submitClaim()}
            >
              {claimBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
              {L("认领", "Claim")}
            </button>
          </>,
        )
      : null;

  const relaySummary = relayStatus
    ? [
        relayStatus.enabled ? L("已开启", "Enabled") : L("已关闭", "Disabled"),
        relayStatusText(relayStatus.status),
        ...(relayStatus.managed_by_env ? [L("环境管理", "Managed by env")] : []),
        ...(relayStatus.public_origin ? [relayStatus.public_origin] : []),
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
                    setNameError(null);
                    setNameNotice(null);
                  }}
                  onBlur={() => void commitName()}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      event.currentTarget.blur();
                    }
                    if (event.key === "Escape") {
                      setNameDraft(effectiveHarnessName);
                      setNameError(null);
                      setNameNotice(null);
                    }
                  }}
                  placeholder={DEFAULT_HARNESS_NAME}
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
              <p className="settings-hint">
                {L(
                  "绑定设备时用来确认这台电脑",
                  "Used to confirm this computer when binding a device",
                )}
              </p>
              {nameError ? <div className="connection-error">{nameError}</div> : null}
              {nameNotice ? <div className="connection-notice">{nameNotice}</div> : null}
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
              {relayError ? <div className="connection-error">{relayError}</div> : null}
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
              {keyError ? <div className="connection-error">{keyError}</div> : null}
              {keyNotice ? <div className="connection-notice">{keyNotice}</div> : null}
              <table className="auth-table">
                <thead>
                  <tr>
                    <th>{L("名称", "Name")}</th>
                    <th>{L("创建时间", "Created")}</th>
                    <th className="auth-table-actions-head">{L("操作", "Actions")}</th>
                  </tr>
                </thead>
                <tbody>
                  {nodeKeys.map((key) => {
                    const revoked = Boolean(key.revoked_at);
                    return (
                      <tr key={key.id} data-revoked={revoked ? "true" : undefined}>
                        <td>
                          <span className="connection-key-name">{key.name}</span>
                          {key.default && !revoked ? (
                            <em className="auth-key-badge">
                              {" "}
                              {L("默认 · 不可删除", "Default · protected")}
                            </em>
                          ) : null}
                          {revoked ? (
                            <em className="auth-key-badge revoked"> {L("已撤销", "revoked")}</em>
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
                              <button
                                type="button"
                                title={L("编辑名称", "Edit name")}
                                disabled={keyBusy}
                                onClick={() => openRenameDialog(key)}
                              >
                                <Pencil size={13} /> {L("编辑", "Edit")}
                              </button>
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
                  {nodeKeys.length === 0 && !localError ? (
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
                <button
                  type="button"
                  className="settings-cancel auth-add-button"
                  onClick={openClaimDialog}
                >
                  <Plus size={13} /> {L("添加", "Add")}
                </button>
              </div>
            ) : null}
          </div>
          {!sessionState.user ? (
            <>
              <p className="settings-hint">
                {L(
                  "登录 Server 账号后可在此认领节点 Key。",
                  "Sign in to a Server account to claim a node key here.",
                )}
              </p>
              <div>
                <button
                  type="button"
                  className="connection-primary"
                  onClick={() => {
                    session.showOtherConnections(false);
                    onClose?.();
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
              {sessionState.keysError ? (
                <div className="connection-error">{sessionState.keysError}</div>
              ) : null}
              {claimNotice ? <div className="connection-notice">{claimNotice}</div> : null}
              <table className="auth-table">
                <thead>
                  <tr>
                    <th>{L("名称", "Name")}</th>
                    <th>{L("远程状态", "Remote status")}</th>
                    <th>{L("最近可见", "Last seen")}</th>
                  </tr>
                </thead>
                <tbody>
                  {sessionState.keys.map((key) => (
                    <tr key={`${key.harness_id}:${key.id}`}>
                      <td>{deviceDisplayName(key, sessionState.keys)}</td>
                      <td>{relayStatusText(key.relay_status)}</td>
                      <td title={key.last_seen ?? undefined}>{formatStamp(key.last_seen)}</td>
                    </tr>
                  ))}
                  {sessionState.keys.length === 0 ? (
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
              <p className="settings-hint">
                {L(
                  "连接设备或撤销远程访问请前往连接面板。",
                  "Switch devices or revoke remote access from the connection panel.",
                )}
              </p>
            </>
          )}
        </section>

        {isTauri && context ? (
          <section className="settings-section">
            <div className="auth-enroll-row">
              <input
                className="auth-inline-input"
                aria-label={L("一次性登记码", "One-time enrollment code")}
                value={enrollCode}
                onChange={(event) => {
                  setEnrollCode(event.target.value);
                  setEnrollError(null);
                  setEnrollNotice(null);
                }}
                placeholder={L("登记码（xe_…）", "Enrollment code (xe_…)")}
                autoComplete="off"
                disabled={enrollBusy}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void enrollLocalNode();
                }}
              />
              <button
                type="button"
                className="settings-cancel"
                disabled={enrollBusy}
                onClick={() => void enrollLocalNode()}
              >
                {enrollBusy ? <LoaderCircle size={13} className="connection-spin" /> : null}
                {L("登记", "Enroll")}
              </button>
            </div>
            {enrollError ? <div className="connection-error">{enrollError}</div> : null}
            {enrollNotice ? <div className="connection-notice">{enrollNotice}</div> : null}
          </section>
        ) : null}
      </div>
      {addKeyDialog}
      {renameDialog}
      {deleteDialog}
      {claimDialog}
    </>
  );
}
