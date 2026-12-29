import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { isAppSourcedSkill, isBuiltinSkill } from "../apps";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { fileToBase64, transport } from "../transport";
import type { Meta, SkillInfo } from "../types";

function isMarkdownSkillFile(file: File): boolean {
  const name = file.name.toLowerCase();
  return (
    name.endsWith(".md") ||
    name.endsWith(".markdown") ||
    file.type === "text/markdown" ||
    file.type === "text/x-markdown"
  );
}

/** `…/abc/SKILL.md` becomes `abc`, the row label for an unreadable skill. */
function skillFolderName(filePath: string): string {
  const parts = filePath.split(/[\\/]+/).filter(Boolean);
  const last = parts[parts.length - 1] ?? filePath;
  if (/^SKILL\.md$/i.test(last) && parts.length > 1) {
    return parts[parts.length - 2];
  }
  return last;
}

/** Skills settings pane: list, import, toggle and open the skills folder. */
export function SkillsSection() {
  const { t } = useLocale();
  const [meta, setMeta] = useState<Meta | null>(null);
  const [skillBusy, setSkillBusy] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [importSource, setImportSource] = useState("");
  const [importFile, setImportFile] = useState<File | null>(null);
  const filePicker = useRef<HTMLInputElement>(null);
  const lastLoadError = useRef("");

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

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  const closeImport = () => {
    if (skillBusy) return;
    setImportOpen(false);
    setImportSource("");
    setImportFile(null);
  };

  const importSkills = async () => {
    if (skillBusy) return;
    const source = importSource.trim();
    if (!importFile && !source) {
      toast.error(t("agent.skillImportNeedSource"));
      return;
    }
    setSkillBusy(true);
    try {
      const result = await transport.importSkills(
        importFile
          ? isMarkdownSkillFile(importFile)
            ? {
                markdown: await importFile.text(),
                fileName: importFile.name,
              }
            : {
                data: await fileToBase64(importFile),
                fileName: importFile.name,
              }
          : { source },
      );
      setMeta(result.meta);
      toast.success(
        result.skipped.length > 0
          ? `${t("agent.skillImportSuccess", { count: result.imported.length })} · ${t("agent.skillImportSkipped", { names: result.skipped.join(", ") })}`
          : t("agent.skillImportSuccess", { count: result.imported.length }),
      );
      setImportOpen(false);
      setImportSource("");
      setImportFile(null);
    } catch (importError) {
      toast.error(errorText(importError));
    } finally {
      setSkillBusy(false);
    }
  };

  const toggleSkill = async (skill: SkillInfo) => {
    if (isAppSourcedSkill(skill) || isBuiltinSkill(skill)) return;
    setSkillBusy(true);
    try {
      setMeta(await transport.toggleSkill(skill.name, !skill.disableModelInvocation));
    } catch (toggleError) {
      toast.error(errorText(toggleError));
    } finally {
      setSkillBusy(false);
    }
  };

  const openSkillsDir = async () => {
    try {
      const result = await transport.openSkillsDir();
      toast.success(t("agent.skillOpened", { path: result.path }));
    } catch (openError) {
      toast.error(errorText(openError));
    }
  };

  const skills = meta?.skills ?? [];
  const diagnostics = meta?.skillDiagnostics ?? [];

  return (
    <div className="settings-form settings-skills">
      <section className="settings-section settings-skills-section">
        <h3 className="settings-section-title">{t("agent.skills")}</h3>
        <p className="settings-hint">{t("agent.skillsHint")}</p>
        <div className="settings-inline settings-skills-toolbar">
          <button
            type="button"
            className="settings-save"
            disabled={skillBusy}
            onClick={() => setImportOpen(true)}
          >
            {t("agent.skillImport")}
          </button>
          {transport.capabilities().openLocalPath ? (
            <button
              type="button"
              className="settings-cancel"
              onClick={() => void openSkillsDir()}
            >
              {t("agent.skillOpenDir")}
            </button>
          ) : null}
        </div>

        <div className="settings-list settings-skills-list">
          {skills.length === 0 && diagnostics.length === 0 ? (
            <div className="settings-empty">{t("agent.skillsEmpty")}</div>
          ) : (
            <>
              {skills.map((skill) => {
                const hidden = Boolean(skill.disableModelInvocation);
                const fromApp = isAppSourcedSkill(skill);
                const builtinSkill = isBuiltinSkill(skill);
                return (
                  <div
                    className="settings-list-item"
                    key={skill.name}
                    data-source={skill.source ?? "workspace"}
                  >
                    <div className="settings-list-main">
                      <span className="settings-item-name">
                        {skill.name}
                        {fromApp ? (
                          <span className="settings-tag">
                            {t("agent.skillFromApp", {
                              name: skill.appName || skill.appKey || "",
                            })}
                          </span>
                        ) : null}
                        {builtinSkill ? (
                          <span className="settings-tag">
                            {t("agent.skillBuiltin")}
                          </span>
                        ) : null}
                      </span>
                      <span className="settings-item-desc">{skill.description}</span>
                      {skill.path ? (
                        <span className="settings-item-path" title={skill.path}>
                          {t("agent.skillPath")}: {skill.path}
                        </span>
                      ) : null}
                    </div>
                    <div className="settings-list-actions">
                      {fromApp || builtinSkill ? (
                        <span className="settings-tag settings-tag-muted">
                          {fromApp
                            ? t("agent.appReadOnly")
                            : t("agent.skillBuiltinReadOnly")}
                        </span>
                      ) : (
                        <>
                          <span
                            className={`settings-tag${hidden ? " settings-tag-muted" : ""}`}
                          >
                            {hidden
                              ? t("agent.skillHidden")
                              : t("agent.skillVisible")}
                          </span>
                          <button
                            type="button"
                            className="settings-mini"
                            disabled={skillBusy}
                            onClick={() => void toggleSkill(skill)}
                          >
                            {hidden
                              ? t("agent.skillShow")
                              : t("agent.skillHide")}
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                );
              })}
              {diagnostics.map((diagnostic) => (
                <div
                  className="settings-list-item settings-diagnostic"
                  key={`${diagnostic.path}:${diagnostic.message}`}
                >
                  <div className="settings-list-main">
                    <span className="settings-item-name">
                      {skillFolderName(diagnostic.path)}
                      <span className="settings-tag settings-tag-muted">
                        {t("agent.skillInvalid")}
                      </span>
                    </span>
                    <span className="settings-item-desc">{diagnostic.message}</span>
                    <span className="settings-item-path" title={diagnostic.path}>
                      {diagnostic.path}
                    </span>
                  </div>
                </div>
              ))}
            </>
          )}
        </div>
      </section>

      {importOpen
        ? createPortal(
            <div
              className="dialog-overlay settings-confirm-overlay"
              onMouseDown={(event) => {
                if (event.target === event.currentTarget) closeImport();
              }}
            >
              <div
                className="dialog-card settings-confirm-card settings-skill-import-card"
                role="dialog"
                aria-modal="true"
                aria-label={t("agent.skillImportTitle")}
                onMouseDown={(event) => event.stopPropagation()}
              >
                <div className="settings-skill-import-title">
                  {t("agent.skillImportTitle")}
                </div>
                <p className="settings-confirm-text">{t("agent.skillImportHint")}</p>
                <input
                  ref={filePicker}
                  type="file"
                  accept=".zip,.md,.markdown,application/zip,text/markdown,text/x-markdown"
                  hidden
                  onChange={(event) => {
                    setImportFile(event.target.files?.[0] ?? null);
                    event.target.value = "";
                  }}
                />
                <button
                  type="button"
                  className="settings-skill-import-zip"
                  disabled={skillBusy}
                  onClick={() => filePicker.current?.click()}
                >
                  {importFile
                    ? t("agent.skillImportZipChosen", { name: importFile.name })
                    : t("agent.skillImportZip")}
                </button>
                {importFile ? (
                  <button
                    type="button"
                    className="settings-mini"
                    disabled={skillBusy}
                    onClick={() => setImportFile(null)}
                  >
                    {t("agent.skillImportClearZip")}
                  </button>
                ) : null}
                <label className="settings-skill-import-label">
                  {t("agent.skillImportCommand")}
                  <textarea
                    className="settings-textarea"
                    value={importSource}
                    disabled={skillBusy || Boolean(importFile)}
                    placeholder={t("agent.skillImportCommandPlaceholder")}
                    spellCheck={false}
                    onChange={(event) => setImportSource(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
                        event.preventDefault();
                        void importSkills();
                      }
                    }}
                  />
                </label>
                <div className="settings-actions settings-confirm-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    disabled={skillBusy}
                    onClick={closeImport}
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    className="settings-save"
                    disabled={skillBusy}
                    onClick={() => void importSkills()}
                  >
                    {skillBusy ? t("agent.skillImporting") : t("agent.skillImportSubmit")}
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
