import { useCallback, useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type {
  McpKeyValueInfo,
  McpKeyValueInput,
  McpServerInfo,
  McpServerInput,
  Meta,
  SettingsView,
  SkillInfo,
} from "../types";

type McpDraft = {
  original?: string;
  name: string;
  transport: "stdio" | "http";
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
    transport: server.transport === "http" ? "http" : "stdio",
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

/** Agent settings pane: workspace, busy sends, skills and MCP servers. */
export function AgentSection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [workdir, setWorkdir] = useState(settings.workdir);
  const [busySend, setBusySend] = useState<"queue" | "now">(
    settings.busySend === "now" ? "now" : "queue",
  );
  const [saving, setSaving] = useState(false);
  const [busySaving, setBusySaving] = useState(false);
  const [workdirError, setWorkdirError] = useState("");
  const [busyError, setBusyError] = useState("");

  const [meta, setMeta] = useState<Meta | null>(null);
  const [metaError, setMetaError] = useState("");
  const [skillName, setSkillName] = useState("");
  const [skillBusy, setSkillBusy] = useState(false);
  const [skillError, setSkillError] = useState("");
  const [draft, setDraft] = useState<McpDraft | null>(null);
  const [mcpBusy, setMcpBusy] = useState(false);
  const [mcpError, setMcpError] = useState("");

  useEffect(() => {
    setWorkdir(settings.workdir);
  }, [settings.workdir]);

  useEffect(() => {
    setBusySend(settings.busySend === "now" ? "now" : "queue");
  }, [settings.busySend]);

  const refresh = useCallback(async () => {
    try {
      const next = await transport.meta();
      setMeta(next);
      setMetaError("");
    } catch (loadError) {
      setMetaError((loadError as Error)?.message || String(loadError));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, settings.workdir]);

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  const saveBusySend = async (next: "queue" | "now") => {
    if (busySaving || next === busySend) return;
    const previous = busySend;
    setBusySend(next);
    setBusySaving(true);
    setBusyError("");
    try {
      const saved = await transport.saveAppearance({ busySend: next });
      // Only take the busy field back so an unsaved workdir draft is not reset.
      onSaved({ ...settings, busySend: saved.busySend ?? next });
    } catch (saveError) {
      setBusySend(previous);
      setBusyError(errorText(saveError));
    } finally {
      setBusySaving(false);
    }
  };

  const save = async () => {
    if (saving) return;
    setSaving(true);
    setWorkdirError("");
    try {
      const saved = await transport.applySettings({ workdir: workdir.trim() });
      onSaved(saved);
      setWorkdir(saved.workdir);
    } catch (saveError) {
      setWorkdirError(errorText(saveError));
    } finally {
      setSaving(false);
    }
  };

  const createSkill = async () => {
    if (skillBusy || !skillName.trim()) return;
    setSkillBusy(true);
    setSkillError("");
    try {
      const next = await transport.createSkill(skillName.trim());
      setMeta(next);
      setSkillName("");
    } catch (createError) {
      setSkillError(errorText(createError));
    } finally {
      setSkillBusy(false);
    }
  };

  const toggleSkill = async (skill: SkillInfo) => {
    setSkillBusy(true);
    setSkillError("");
    try {
      setMeta(await transport.toggleSkill(skill.name, !skill.disableModelInvocation));
    } catch (toggleError) {
      setSkillError(errorText(toggleError));
    } finally {
      setSkillBusy(false);
    }
  };

  const openSkillsDir = async () => {
    setSkillError("");
    try {
      await transport.openSkillsDir();
    } catch (openError) {
      setSkillError(errorText(openError));
    }
  };

  const toggleMcp = async (server: McpServerInfo) => {
    setMcpBusy(true);
    setMcpError("");
    try {
      setMeta(await transport.toggleMcp(server.name, !server.enabled));
    } catch (toggleError) {
      setMcpError(errorText(toggleError));
    } finally {
      setMcpBusy(false);
    }
  };

  const deleteMcp = async (server: McpServerInfo) => {
    if (!window.confirm(t("agent.mcpDeletePrompt", { name: server.name }))) return;
    setMcpBusy(true);
    setMcpError("");
    try {
      setMeta(await transport.deleteMcp(server.name));
      if (draft?.original === server.name) setDraft(null);
    } catch (deleteError) {
      setMcpError(errorText(deleteError));
    } finally {
      setMcpBusy(false);
    }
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
    if (draft.transport === "http" && !draft.url.trim()) {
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
      setMcpError(errorText(saveError));
    } finally {
      setMcpBusy(false);
    }
  };

  const skills = meta?.skills ?? [];
  const servers = meta?.mcp?.servers ?? [];
  const tools = meta?.mcp?.tools ?? [];
  const mcpConfigPath = meta?.mcp?.configPath;

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.workspace")}</h3>
        <label className="settings-field">
          <span>{t("agent.workdir")}</span>
          <input
            value={workdir}
            placeholder={t("agent.workdirPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setWorkdir(event.target.value)}
          />
        </label>
        <p className="settings-hint">{t("agent.workdirHint")}</p>
        {workdirError ? (
          <div className="settings-error">{workdirError}</div>
        ) : null}
        <div className="settings-actions">
          <button
            type="button"
            className="settings-save"
            disabled={saving}
            onClick={() => void save()}
          >
            {saving ? t("agent.saving") : t("agent.save")}
          </button>
        </div>
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("agent.busySend")}</h3>
            <p className="settings-hint">{t("agent.busySendHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("agent.busySend")}
            value={busySend}
            disabled={busySaving}
            onChange={(event) =>
              void saveBusySend(event.target.value === "now" ? "now" : "queue")
            }
          >
            <option value="queue">{t("agent.busySend.queue")}</option>
            <option value="now">{t("agent.busySend.now")}</option>
          </select>
        </div>
        {busyError ? <div className="settings-error">{busyError}</div> : null}
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.skills")}</h3>
        <p className="settings-hint">{t("agent.skillsHint")}</p>
        {metaError ? <div className="settings-error">{metaError}</div> : null}
        {skills.length === 0 ? (
          <p className="settings-hint">{t("agent.skillsEmpty")}</p>
        ) : (
          <div className="settings-list">
            {skills.map((skill) => {
              const hidden = Boolean(skill.disableModelInvocation);
              return (
                <div className="settings-list-item" key={skill.name}>
                  <div className="settings-list-main">
                    <span className="settings-item-name">{skill.name}</span>
                    <span className="settings-item-desc">{skill.description}</span>
                    {skill.path ? (
                      <span className="settings-item-path" title={skill.path}>
                        {t("agent.skillPath")}: {skill.path}
                      </span>
                    ) : null}
                  </div>
                  <div className="settings-list-actions">
                    <span
                      className={`settings-tag${hidden ? " settings-tag-muted" : ""}`}
                    >
                      {hidden ? t("agent.skillHidden") : t("agent.skillVisible")}
                    </span>
                    <button
                      type="button"
                      className="settings-mini"
                      disabled={skillBusy}
                      onClick={() => void toggleSkill(skill)}
                    >
                      {hidden ? t("agent.skillShow") : t("agent.skillHide")}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {skillError ? <div className="settings-error">{skillError}</div> : null}
        <div className="settings-inline">
          <input
            value={skillName}
            placeholder={t("agent.skillNewPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setSkillName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                void createSkill();
              }
            }}
          />
          <button
            type="button"
            className="settings-save"
            disabled={skillBusy || !skillName.trim()}
            onClick={() => void createSkill()}
          >
            {skillBusy ? t("agent.skillCreating") : t("agent.skillCreate")}
          </button>
          <button
            type="button"
            className="settings-cancel"
            onClick={() => void openSkillsDir()}
          >
            {t("agent.skillOpenDir")}
          </button>
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">{t("agent.mcp")}</h3>
        <p className="settings-hint">{t("agent.mcpHint")}</p>
        {meta?.mcp?.error ? (
          <div className="settings-error">{meta.mcp.error}</div>
        ) : null}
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
              return (
                <div className="settings-list-item" key={server.name}>
                  <div className="settings-list-main">
                    <span className="settings-item-name">
                      {server.name}
                      <span className="settings-tag">
                        {server.transport === "http"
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
                    {server.error ? null : (
                      <span className="settings-item-path">
                        {server.transport === "http"
                          ? server.url
                          : [server.command, ...(server.args ?? [])].join(" ")}
                      </span>
                    )}
                  </div>
                  <div className="settings-list-actions">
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
                      onClick={() => void deleteMcp(server)}
                    >
                      {t("agent.mcpDelete")}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {mcpError ? <div className="settings-error">{mcpError}</div> : null}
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
                    transport: event.target.value === "http" ? "http" : "stdio",
                  })
                }
              >
                <option value="stdio">{t("agent.mcpStdio")}</option>
                <option value="http">{t("agent.mcpHttp")}</option>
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
    </div>
  );
}
