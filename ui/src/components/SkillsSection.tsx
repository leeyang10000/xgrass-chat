import { useCallback, useEffect, useRef, useState } from "react";
import { isAppSourcedSkill, isBuiltinSkill } from "../apps";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { transport } from "../transport";
import type { Meta, SkillInfo } from "../types";

/** `…/abc/SKILL.md` becomes `abc`, the row label for an unreadable skill. */
function skillFolderName(filePath: string): string {
  const parts = filePath.split(/[\\/]+/).filter(Boolean);
  const last = parts[parts.length - 1] ?? filePath;
  if (/^SKILL\.md$/i.test(last) && parts.length > 1) {
    return parts[parts.length - 2];
  }
  return last;
}

/** Skills settings pane: list, create, toggle and open the skills folder. */
export function SkillsSection() {
  const { t } = useLocale();
  const [meta, setMeta] = useState<Meta | null>(null);
  const [skillName, setSkillName] = useState("");
  const [skillBusy, setSkillBusy] = useState(false);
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

  const createSkill = async () => {
    if (skillBusy) return;
    const name = skillName.trim();
    if (!name) {
      toast.error(t("agent.skillNameRequired"));
      return;
    }
    setSkillBusy(true);
    try {
      const next = await transport.createSkill(name);
      setMeta(next);
      setSkillName("");
    } catch (createError) {
      toast.error(errorText(createError));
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
            disabled={skillBusy}
            onClick={() => void createSkill()}
          >
            {skillBusy ? t("agent.skillCreating") : t("agent.skillCreate")}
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
    </div>
  );
}
