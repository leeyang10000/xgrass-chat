import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { isAppSourcedMcp } from "../apps";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { transport } from "../transport";
import type {
  McpKeyValueInfo,
  McpKeyValueInput,
  McpServerInfo,
  McpServerInput,
  Meta,
} from "../types";

type McpDraft = {
  original?: string;
  name: string;
  transport: "stdio" | "http" | "sse";
  enabled: boolean;
  command: string;
  args: string;
  cwd: string;
  env: string;
  url: string;
  headers: string;
};

function envLines(items: McpKeyValueInfo[] | undefined): string {
  return (items ?? [])
    .map((item) => `${item.key}=${item.value ?? ""}`)
    .join("\n");
}

function headerLines(items: McpKeyValueInfo[] | undefined): string {
  return (items ?? [])
    .map((item) => `${item.key}: ${item.value ?? ""}`)
    .join("\n");
}

function parsePairs(text: string, separator: "=" | ":"): McpKeyValueInput[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const index = line.indexOf(separator);
      if (index <= 0) return { key: line, value: "" };
      return {
        key: line.slice(0, index).trim(),
        value: line.slice(index + 1).trim(),
      };
    })
    .filter((pair) => pair.key);
}

function draftFrom(server: McpServerInfo): McpDraft {
  return {
    original: server.name,
    name: server.name,
    transport:
      server.transport === "sse"
        ? "sse"
        : server.transport === "http"
          ? "http"
          : "stdio",
    enabled: server.enabled,
    command: server.command ?? "",
    args: (server.args ?? []).join("\n"),
    cwd: server.cwd ?? "",
    env: envLines(server.env),
    url: server.url ?? "",
    headers: headerLines(server.headers),
  };
}

function blankDraft(): McpDraft {
  return {
    name: "",
    transport: "stdio",
    enabled: true,
    command: "",
    args: "",
    cwd: "",
    env: "",
    url: "",
    headers: "",
  };
}

/** MCP settings pane: list, add, edit, toggle and delete servers. */
export function McpSection() {
  const { t } = useLocale();
  const [meta, setMeta] = useState<Meta | null>(null);
  const [draft, setDraft] = useState<McpDraft | null>(null);
  const [mcpBusy, setMcpBusy] = useState(false);
  const [mcpError, setMcpError] = useState("");
  const [pendingDelete, setPendingDelete] = useState<McpServerInfo | null>(null);
  const lastLoadError = useRef("");
  const lastConfigError = useRef("");

  const refresh = useCallback(async () => {
    try {
      const next = await transport.meta();
      setMeta(next);
      lastLoadError.current = "";
    } catch (loadError) {
      const message = (loadError as Error)?.message || String(loadError);
      setMeta(null);
      if (lastLoadError.current !== message) {
        lastLoadError.current = message;
        toast.error(message);
      }
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const message = meta?.mcp?.error?.trim();
    if (!message) {
      lastConfigError.current = "";
      return;
    }
    if (lastConfigError.current === message) return;
    lastConfigError.current = message;
    toast.error(message);
  }, [meta?.mcp?.error]);

  // The panel's own Escape handler closes the whole settings dialog, so the
  // confirmation layer captures Escape first and only cancels itself.
  useEffect(() => {
    if (!pendingDelete) return;
    const handleKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      setPendingDelete(null);
    };
    document.addEventListener("keydown", handleKey, true);
    return () => document.removeEventListener("keydown", handleKey, true);
  }, [pendingDelete]);

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  const toggleMcp = async (server: McpServerInfo) => {
    if (isAppSourcedMcp(server)) return;
    setMcpBusy(true);
    try {
      setMeta(await transport.toggleMcp(server.name, !server.enabled));
    } catch (toggleError) {
      toast.error(errorText(toggleError));
    } finally {
      setMcpBusy(false);
    }
  };

  const deleteMcp = async (server: McpServerInfo) => {
    if (isAppSourcedMcp(server)) return;
    setMcpBusy(true);
    try {
      setMeta(await transport.deleteMcp(server.name));
      if (draft?.original === server.name) setDraft(null);
    } catch (deleteError) {
      toast.error(errorText(deleteError));
    } finally {
      setMcpBusy(false);
    }
  };

  const confirmDeleteMcp = () => {
    const server = pendingDelete;
    setPendingDelete(null);
    if (server) void deleteMcp(server);
  };

  const saveMcp = async () => {
    if (!draft || mcpBusy) return;
    const name = draft.name.trim();
    if (!name) {
      setMcpError(t("agent.mcpName"));
      return;
    }
    if (draft.transport === "stdio" && !draft.command.trim()) {
      setMcpError(t("agent.mcpCommand"));
      return;
    }
    if (draft.transport !== "stdio" && !draft.url.trim()) {
      setMcpError(t("agent.mcpUrl"));
      return;
    }
    const input: McpServerInput = {
      name,
      transport: draft.transport,
      enabled: draft.enabled,
    };
    if (draft.transport === "stdio") {
      input.command = draft.command.trim();
      input.args = draft.args
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter(Boolean);
      if (draft.cwd.trim()) input.cwd = draft.cwd.trim();
      input.env = parsePairs(draft.env, "=");
    } else {
      input.url = draft.url.trim();
      input.headers = parsePairs(draft.headers, ":");
    }
    setMcpBusy(true);
    setMcpError("");
    try {
      setMeta(await transport.saveMcp(input));
      setDraft(null);
    } catch (saveError) {
      toast.error(errorText(saveError));
    } finally {
      setMcpBusy(false);
    }
  };

  const servers = meta?.mcp?.servers ?? [];
  const tools = meta?.mcp?.tools ?? [];
  const mcpConfigPath = meta?.mcp?.configPath;

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.mcp")}</h3>
        <p className="settings-hint">{t("agent.mcpHint")}</p>
        {mcpConfigPath ? (
          <p className="settings-hint settings-config-path">
            {t("agent.mcpConfig")}: <code>{mcpConfigPath}</code>
          </p>
        ) : null}
        {servers.length === 0 ? (
          <p className="settings-hint">{t("agent.mcpEmpty")}</p>
        ) : (
          <div className="settings-list">
            {servers.map((server) => {
              const count = tools.filter((tool) =>
                tool.startsWith(`mcp__${server.name}__`),
              ).length;
              const fromApp = isAppSourcedMcp(server);
              return (
                <div
                  className="settings-list-item"
                  key={server.name}
                  data-source={server.source ?? "config"}
                >
                  <div className="settings-list-main">
                    <span className="settings-item-name">
                      {server.name}
                      <span className="settings-tag">
                        {fromApp
                          ? t("agent.mcpFromApp", {
                              name: server.appName || server.appKey || "",
                            })
                          : server.transport === "sse"
                            ? t("agent.mcpSse")
                            : server.transport === "http"
                              ? t("agent.mcpHttp")
                              : t("agent.mcpStdio")}
                      </span>
                    </span>
                    <span className="settings-item-desc">
                      {server.error
                        ? `${t("agent.mcpError")}: ${server.error}`
                        : count > 0
                          ? t("agent.mcpToolCount", { count })
                          : t("agent.mcpNoTools")}
                    </span>
                    {server.error ? null : fromApp ? null : (
                      <span className="settings-item-path">
                        {server.transport === "stdio"
                          ? [server.command, ...(server.args ?? [])].join(" ")
                          : server.url}
                      </span>
                    )}
                  </div>
                  <div className="settings-list-actions">
                    {fromApp ? (
                      <span className="settings-tag settings-tag-muted">
                        {t("agent.appReadOnly")}
                      </span>
                    ) : (
                      <>
                        <label className="settings-check settings-check-inline">
                          <input
                            type="checkbox"
                            checked={server.enabled}
                            disabled={mcpBusy}
                            aria-label={t("agent.mcpEnabled")}
                            onChange={() => void toggleMcp(server)}
                          />
                          <span>
                            {server.enabled
                              ? t("agent.mcpEnabled")
                              : t("agent.mcpDisabled")}
                          </span>
                        </label>
                        <button
                          type="button"
                          className="settings-mini"
                          disabled={mcpBusy}
                          onClick={() => {
                            setMcpError("");
                            setDraft(draftFrom(server));
                          }}
                        >
                          {t("agent.mcpEdit")}
                        </button>
                        <button
                          type="button"
                          className="settings-mini settings-mini-danger"
                          disabled={mcpBusy}
                          onClick={() => setPendingDelete(server)}
                        >
                          {t("agent.mcpDelete")}
                        </button>
                      </>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
        <div className="settings-actions">
          <button
            type="button"
            className="settings-save"
            disabled={mcpBusy}
            onClick={() => {
              setMcpError("");
              setDraft(blankDraft());
            }}
          >
            {t("agent.mcpAdd")}
          </button>
        </div>

        {draft ? (
          <div className="settings-mcp-editor">
            <div className="settings-form-title">
              {draft.original
                ? t("agent.mcpEditTitle", { name: draft.original })
                : t("agent.mcpNewTitle")}
            </div>
            <label className="settings-field">
              <span>{t("agent.mcpName")}</span>
              <input
                value={draft.name}
                disabled={Boolean(draft.original)}
                placeholder="my-server"
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setDraft({ ...draft, name: event.target.value })}
              />
            </label>
            {draft.original ? (
              <p className="settings-hint">{t("agent.mcpNameLocked")}</p>
            ) : null}
            <label className="settings-field">
              <span>{t("agent.mcpTransport")}</span>
              <select
                value={draft.transport}
                onChange={(event) =>
                  setDraft({
                    ...draft,
                    transport:
                      event.target.value === "sse"
                        ? "sse"
                        : event.target.value === "http"
                          ? "http"
                          : "stdio",
                  })
                }
              >
                <option value="stdio">{t("agent.mcpStdio")}</option>
                <option value="http">{t("agent.mcpHttp")}</option>
                <option value="sse">{t("agent.mcpSse")}</option>
              </select>
            </label>

            {draft.transport === "stdio" ? (
              <>
                <label className="settings-field">
                  <span>{t("agent.mcpCommand")}</span>
                  <input
                    value={draft.command}
                    placeholder="node"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, command: event.target.value })
                    }
                  />
                </label>
                <label className="settings-field">
                  <span>{t("agent.mcpArgs")}</span>
                  <textarea
                    className="settings-textarea"
                    value={draft.args}
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, args: event.target.value })
                    }
                  />
                </label>
                <label className="settings-field">
                  <span>{t("agent.mcpCwd")}</span>
                  <input
                    value={draft.cwd}
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, cwd: event.target.value })
                    }
                  />
                </label>
                <label className="settings-field">
                  <span>{t("agent.mcpEnv")}</span>
                  <textarea
                    className="settings-textarea"
                    value={draft.env}
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, env: event.target.value })
                    }
                  />
                </label>
                <p className="settings-hint">{t("agent.mcpSecretHint")}</p>
                <p className="settings-hint settings-warning">
                  {t("agent.mcpStdioWarning")}
                </p>
              </>
            ) : (
              <>
                <label className="settings-field">
                  <span>{t("agent.mcpUrl")}</span>
                  <input
                    value={draft.url}
                    placeholder="https://example.com/mcp"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, url: event.target.value })
                    }
                  />
                </label>
                <label className="settings-field">
                  <span>{t("agent.mcpHeaders")}</span>
                  <textarea
                    className="settings-textarea"
                    value={draft.headers}
                    spellCheck={false}
                    onChange={(event) =>
                      setDraft({ ...draft, headers: event.target.value })
                    }
                  />
                </label>
                <p className="settings-hint">{t("agent.mcpSecretHint")}</p>
                {draft.transport === "sse" ? (
                  <p className="settings-hint">{t("agent.mcpSseHint")}</p>
                ) : null}
              </>
            )}

            <label className="settings-check">
              <input
                type="checkbox"
                checked={draft.enabled}
                onChange={(event) =>
                  setDraft({ ...draft, enabled: event.target.checked })
                }
              />
              <span>{t("agent.mcpEnabled")}</span>
            </label>

            {mcpError ? <div className="settings-error">{mcpError}</div> : null}
            <div className="settings-actions">
              <button
                type="button"
                className="settings-cancel"
                disabled={mcpBusy}
                onClick={() => setDraft(null)}
              >
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="settings-save"
                disabled={mcpBusy}
                onClick={() => void saveMcp()}
              >
                {mcpBusy ? t("agent.mcpSaving") : t("agent.mcpSave")}
              </button>
            </div>
          </div>
        ) : null}
      </section>

      {pendingDelete
        ? createPortal(
            <div
              className="dialog-overlay settings-confirm-overlay"
              onMouseDown={(event) => {
                if (event.target === event.currentTarget) setPendingDelete(null);
              }}
            >
              <div
                className="dialog-card settings-confirm-card"
                role="alertdialog"
                aria-modal="true"
                aria-label={t("agent.mcpDelete")}
                onMouseDown={(event) => event.stopPropagation()}
              >
                <p className="settings-confirm-text">
                  {t("agent.mcpDeletePrompt", { name: pendingDelete.name })}
                </p>
                <div className="settings-actions settings-confirm-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    autoFocus
                    onClick={() => setPendingDelete(null)}
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    className="settings-save settings-confirm-delete"
                    disabled={mcpBusy}
                    onClick={confirmDeleteMcp}
                  >
                    {t("agent.mcpDelete")}
                  </button>
                </div>
              </div>
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}
