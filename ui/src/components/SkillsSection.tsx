import { useCallback, useEffect, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { Meta, SkillInfo } from "../types";

/** Skills settings pane: list, create, toggle and open the skills folder. */
export function SkillsSection() {
  const { t } = useLocale();
  const [meta, setMeta] = useState<Meta | null>(null);
  const [metaError, setMetaError] = useState("");
  const [skillName, setSkillName] = useState("");
  const [skillBusy, setSkillBusy] = useState(false);
  const [skillError, setSkillError] = useState("");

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
  }, [refresh]);

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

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

  const skills = meta?.skills ?? [];

  return (
    <div className="settings-form">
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
    </div>
  );
}
