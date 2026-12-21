import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  LoaderCircle,
  LogIn,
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
import {
  describeConnectError,
  describeServerError,
} from "../connectionErrors";
import { HarnessError } from "../harnessClient";
import type {
  NodeKeyMeta,
  NodeRelayStatus,
  NodeStatusResponse,
} from "../serverClient";
import type { NodeConnection } from "../connection";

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
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [relayBusy, setRelayBusy] = useState(false);
  const [relayError, setRelayError] = useState<string | null>(null);
  const [enrollCode, setEnrollCode] = useState("");
  const [enrollBusy, setEnrollBusy] = useState(false);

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

  const resetSensitive = useCallback(() => {
    setNodeKeys([]);
    setNodeStatus(null);
    setRelayStatus(null);
    setLocalError(null);
    setKeyError(null);
    setKeyNotice(null);
    setNewKeyName("");
    setCreatedToken(null);
    setRenamingId(null);
    setRenameValue("");
    setCopiedId(null);
    setRelayError(null);
    setEnrollCode("");
    setClaimInput("");
    setShowClaim(false);
    setClaimError(null);
    setClaimNotice(null);
    setClaimBusy(false);
    setKeyBusy(false);
    setRelayBusy(false);
    setEnrollBusy(false);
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

  const copyText = async (text: string, id: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((current) => (current === id ? null : current)), 1200);
    } catch {
      setKeyError(L("复制失败：请手动选择文本复制", "Copy failed: select the text manually"));
    }
  };

  const createLocalKey = async () => {
    if (keyBusy || !context) return;
    const startIdentity = identityRef.current;
    const startContext = context;
    setKeyBusy(true);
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
      if (sameIdentity(startIdentity)) setKeyError(describeConnectError(error));
    } finally {
      if (sameIdentity(startIdentity)) setKeyBusy(false);
    }
  };

  const useCreatedKey = async () => {
    if (!createdToken || !context || keyBusy) return;
    const startIdentity = identityRef.current;
    setKeyBusy(true);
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
      onClose?.();
    } catch (error) {
      if (sameIdentity(startIdentity)) setKeyError(describeConnectError(error));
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

  const startRename = (key: NodeKeyMeta) => {
    setRenamingId(key.id);
    setRenameValue(key.name);
    setKeyError(null);
  };

  const commitRename = async (key: NodeKeyMeta) => {
    if (!context || keyBusy) return;
    const next = renameValue.trim();
    if (!next || next === key.name) {
      setRenamingId(null);
      return;
    }
    setKeyBusy(true);
    setKeyError(null);
    try {
      await transport.nodeRenameKey(key.id, next, context);
      setRenamingId(null);
      await loadLocal(context);
    } catch (error) {
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const revokeLocalKey = async (key: NodeKeyMeta) => {
    if (!context || keyBusy) return;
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
      await transport.nodeRevokeKey(key.id, context);
      setKeyNotice(
        L(
          "已撤销该 key；新请求和事件流会立即被拒绝。",
          "Key revoked; new requests and event streams are rejected immediately.",
        ),
      );
      await loadLocal(context);
      const current = transport.getConnection();
      if (
        current?.local &&
        current.origin === context.origin &&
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
      setKeyError(describeConnectError(error));
    } finally {
      setKeyBusy(false);
    }
  };

  const toggleRelay = async () => {
    if (!context || !relayStatus || relayBusy || relayStatus.managed_by_env) return;
    setRelayBusy(true);
    setRelayError(null);
    try {
      const next = await transport.nodeSetRelayEnabled(!relayStatus.enabled, context);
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
      setLocalError(L("请输入一次性登记码", "Enter the one-time enrollment code"));
      return;
    }
    setEnrollBusy(true);
    setLocalError(null);
    try {
      await transport.nodeEnroll({ server_url: sessionState.serverUrl, code }, context);
      setEnrollCode("");
      setKeyNotice(L("已登记这台电脑。", "This computer enrolled."));
      await loadLocal(context);
    } catch (error) {
      setLocalError(describeConnectError(error));
    } finally {
      setEnrollBusy(false);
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
    setClaimNotice(
      L(
        "认领成功，账号设备列表已刷新；当前聊天连接不会被自动切换。",
        "Key claimed and the account device list refreshed; the current chat connection was not switched.",
      ),
    );
  };

  const localStageLabel = (key: NodeKeyMeta) => {
    if (key.revoked_at) return L("已撤销", "revoked");
    if (key.default) return L("默认 · 不可撤销", "Default · protected");
    return key.created_at;
  };

  return (
    <div className="settings-form auth-pane">
      <section className="settings-section">
        <h3 className="settings-section-title">{L("本机 Key", "Local keys")}</h3>
        {!isTauri ? (
          <p className="settings-hint">
            {L("本机 Key 管理仅在桌面应用可用。", "Local key management is only available in the desktop app.")}
          </p>
        ) : !context ? (
          <div className="connection-error">
            {sidecarState.phase === "failed" && sidecarState.error
              ? sidecarState.error
              : L(
                  "当前没有本机管理权限（sidecar 未就绪或未提供本机管理凭据），无法管理本机 Key。",
                  "No local management permission is available (the sidecar is not ready or exposes no management credential).",
                )}
          </div>
        ) : (
          <>
            {localError ? <div className="connection-error">{localError}</div> : null}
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
                    onClick={() => void useCreatedKey()}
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
                disabled={keyBusy}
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
                        {key.default && !key.revoked_at ? (
                          <em> {L("默认 · 不可撤销", "Default · protected")}</em>
                        ) : null}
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
                        <button type="button" disabled={keyBusy} onClick={() => void commitRename(key)}>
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
                        <button type="button" title={L("改名", "Rename")} onClick={() => startRename(key)}>
                          {L("改名", "Rename")}
                        </button>
                        {!key.default ? (
                          <button
                            type="button"
                            className="danger"
                            title={L("撤销 key", "Revoke key")}
                            disabled={keyBusy}
                            onClick={() => void revokeLocalKey(key)}
                          >
                            <Trash2 size={13} /> {L("撤销", "Revoke")}
                          </button>
                        ) : null}
                      </>
                    ) : null}
                  </div>
                </li>
              ))}
              {nodeKeys.length === 0 && !localError ? (
                <li className="connection-empty">
                  {localLoading ? L("正在加载本机 Key…", "Loading local keys…") : L("暂无 key", "No keys")}
                </li>
              ) : null}
            </ul>

            <div className="connection-field">
              <span className="connection-field-label">
                {L("允许远程访问（原生中继）", "Allow remote access (native relay)")}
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
                  {relayStatus.public_origin ? (
                    <div className="connection-key-meta">{relayStatus.public_origin}</div>
                  ) : null}
                  <button
                    type="button"
                    className="connection-secondary"
                    disabled={relayBusy || relayStatus.managed_by_env}
                    onClick={() => void toggleRelay()}
                  >
                    {relayBusy ? <LoaderCircle size={13} className="connection-spin" /> : null}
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

            <div className="connection-field">
              <span className="connection-field-label">
                {L("登记码（xe_…）", "Enrollment code (xe_…)")}
              </span>
              <div className="connection-row">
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
                <button
                  type="button"
                  className="connection-secondary"
                  disabled={enrollBusy}
                  onClick={() => void enrollLocalNode()}
                >
                  {enrollBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
                  {L("登记", "Enroll")}
                </button>
              </div>
            </div>
          </>
        )}
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">{L("Server 认领", "Server claim")}</h3>
        {!sessionState.user ? (
          <>
            <p className="settings-hint">
              {L("登录 Server 账号后可在此认领节点 Key。", "Sign in to a Server account to claim a node key here.")}
            </p>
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
          </>
        ) : (
          <>
            <div className="connection-key-meta">
              {L("当前账号：", "Signed in as: ")}
              {sessionState.user.email}
            </div>
            <div className="connection-field">
              <span className="connection-field-label">{L("认领节点 key", "Claim node key")}</span>
              <div className="connection-row">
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
                <button
                  type="button"
                  className="connection-primary"
                  disabled={claimBusy || !claimInput.trim()}
                  onClick={() => void submitClaim()}
                >
                  {claimBusy ? <LoaderCircle size={14} className="connection-spin" /> : null}
                  {L("认领", "Claim")}
                </button>
              </div>
            </div>
            {claimError ? <div className="connection-error">{claimError}</div> : null}
            {claimNotice ? <div className="connection-notice">{claimNotice}</div> : null}
            <button
              type="button"
              className="connection-secondary"
              disabled={sessionState.keysLoading}
              onClick={() => void session.refreshKeys()}
            >
              <RefreshCw size={13} className={sessionState.keysLoading ? "connection-spin" : undefined} />{" "}
              {L("刷新账号设备", "Refresh account devices")}
            </button>
          </>
        )}
      </section>
    </div>
  );
}
