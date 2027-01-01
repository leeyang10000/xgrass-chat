import { useEffect, useRef, useState } from "react";
import { useLocale } from "../lib/locale";
import { toast } from "../lib/toast";
import { transport } from "../transport";
import type { SettingsView } from "../types";
import { SettingsSwitch } from "./SettingsSwitch";

/**
 * Worker-only capabilities: the built-in Browser (local Edge/Chrome engine)
 * and desktop control. Everything here is off by default and only ever
 * reaches workers. No engine is downloaded; only validated local engines are
 * shown, and path/headless changes never discard open tabs silently.
 */
export function CapabilitiesSection({
  pane,
  settings,
  onSaved,
}: {
  pane: "browser" | "desktop";
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [browserEnabled, setBrowserEnabled] = useState(
    settings.browserEnabled ?? false,
  );
  const [browserHeadless, setBrowserHeadless] = useState(
    settings.browserHeadless ?? true,
  );
  const [executablePath, setExecutablePath] = useState(
    settings.browserExecutablePath || "",
  );
  const [persistLogin, setPersistLogin] = useState(
    settings.browserPersistLogin ?? true,
  );
  const [browserAutoApprove, setBrowserAutoApprove] = useState<"always" | "ask">(
    settings.browserAutoApprove === "ask" ? "ask" : "always",
  );
  const [cuaEnabled, setCuaEnabled] = useState(settings.cuaEnabled ?? false);
  const [cuaSystemInput, setCuaSystemInput] = useState(
    settings.cuaAllowSystemInput ?? false,
  );
  const [cuaAutoApprove, setCuaAutoApprove] = useState<"always" | "ask">(
    settings.cuaAutoApprove === "always" ? "always" : "ask",
  );
  const [cuaShowPreview, setCuaShowPreview] = useState(
    settings.cuaShowPreview ?? true,
  );
  const [cuaShowAnimations, setCuaShowAnimations] = useState(
    settings.cuaShowAnimations ?? true,
  );
  const [cuaStatus, setCuaStatus] = useState(settings.cuaStatus);
  const cuaUnavailable = cuaStatus?.state === "unavailable";
  const [allowedApps, setAllowedApps] = useState(settings.cuaAllowedApps ?? []);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState(settings.browserStatus);
  const [restartRequired, setRestartRequired] = useState(
    settings.browserRestartRequired ??
      settings.browserStatus?.restartRequired ??
      false,
  );
  const [profileBusy, setProfileBusy] = useState(
    settings.browserProfileBusy ?? false,
  );
  const busyRef = useRef(false);

  const applySettings = (next: SettingsView) => {
    setStatus(next.browserStatus);
    setBrowserEnabled(next.browserEnabled ?? false);
    setBrowserHeadless(next.browserHeadless ?? true);
    setExecutablePath(next.browserExecutablePath || "");
    setPersistLogin(next.browserPersistLogin ?? true);
    setBrowserAutoApprove(next.browserAutoApprove === "ask" ? "ask" : "always");
    setProfileBusy(next.browserProfileBusy ?? false);
    setRestartRequired(
      next.browserRestartRequired ?? next.browserStatus?.restartRequired ?? false,
    );
    setCuaEnabled(next.cuaEnabled ?? false);
    setCuaSystemInput(next.cuaAllowSystemInput ?? false);
    setCuaAutoApprove(next.cuaAutoApprove === "always" ? "always" : "ask");
    setCuaShowPreview(next.cuaShowPreview ?? true);
    setCuaShowAnimations(next.cuaShowAnimations ?? true);
    setCuaStatus(next.cuaStatus);
    setAllowedApps(next.cuaAllowedApps ?? []);
  };

  useEffect(() => {
    applySettings(settings);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    settings.browserEnabled,
    settings.browserHeadless,
    settings.browserExecutablePath,
    settings.browserPersistLogin,
    settings.browserAutoApprove,
    settings.browserProfileBusy,
    settings.browserRestartRequired,
    settings.cuaEnabled,
    settings.cuaAllowSystemInput,
    settings.cuaAutoApprove,
    settings.cuaShowPreview,
    settings.cuaShowAnimations,
    settings.browserStatus,
    settings.cuaStatus,
    settings.cuaAllowedApps,
  ]);

  // Poll while the desktop driver installs so its status settles without a reopen.
  useEffect(() => {
    if (cuaStatus?.state !== "installing") return;
    let disposed = false;
    const timer = window.setInterval(() => {
      void transport
        .getSettings()
        .then((next) => {
          if (disposed) return;
          setCuaStatus(next.cuaStatus);
          if (next.cuaStatus?.state !== "installing") {
            window.clearInterval(timer);
          }
        })
        .catch(() => {});
    }, 2000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [cuaStatus?.state]);

  const persist = async (
    patch: Parameters<typeof transport.applySettings>[0],
  ): Promise<boolean> => {
    if (busyRef.current) return false;
    busyRef.current = true;
    setBusy(true);
    try {
      const saved = await transport.applySettings(patch);
      onSaved(saved);
      applySettings(saved);
      return true;
    } catch (saveError) {
      toast.error((saveError as Error)?.message || String(saveError));
      // Restore the server state on a rejected change (for example changing
      // login persistence while worker tasks are active).
      try {
        const current = await transport.getSettings();
        onSaved(current);
        applySettings(current);
      } catch {
        /* keep the visible error */
      }
      return false;
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const applyExecutablePath = (next?: string) => {
    const value = (next ?? executablePath).trim();
    if (value === (settings.browserExecutablePath || "").trim()) return;
    setExecutablePath(value);
    void persist({ browserExecutablePath: value }).then((saved) => {
      if (saved) toast.success(t("settings.capabilities.browser.pathSaved"));
    });
  };

  const recheck = async () => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      const current = await transport.getSettings();
      onSaved(current);
      applySettings(current);
      toast.success(t("settings.capabilities.browser.rechecked"));
    } catch (checkError) {
      toast.error((checkError as Error)?.message || String(checkError));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const clearProfile = async () => {
    if (busyRef.current) return;
    if (!window.confirm(t("settings.capabilities.browser.clearProfileConfirm"))) {
      return;
    }
    busyRef.current = true;
    setBusy(true);
    try {
      const saved = await transport.clearBrowserProfile();
      if (saved) {
        onSaved(saved);
        applySettings(saved);
      }
      toast.success(t("settings.capabilities.browser.clearProfileDone"));
    } catch (clearError) {
      toast.error((clearError as Error)?.message || String(clearError));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const state = status?.state === "ready" ? "ready" : "not-installed";
  const statusLabel = t(`settings.capabilities.browser.state.${state}`);
  const candidates = status?.candidates ?? [];
  const sourceLabel = (source: string | null | undefined) =>
    source
      ? t(`settings.capabilities.browser.source.${source}`)
      : t("settings.capabilities.browser.source.none");
  const modeKey = status?.headless
    ? status?.displayAvailable === false
      ? "settings.capabilities.browser.mode.forcedHeadless"
      : "settings.capabilities.browser.mode.headless"
    : "settings.capabilities.browser.mode.headed";
  const activeTasks = status?.activeTasks ?? 0;
  const userTabs = status?.userTabs ?? 0;
  const workerTabs = status?.workerTabs ?? 0;
  const savedExecutablePath = (settings.browserExecutablePath || "").trim();
  const nextExecutablePath = executablePath.trim();

  return (
    <div className="settings-form">
      <p className="settings-hint">{t("settings.capabilities.hint")}</p>

      {pane === "browser" ? (
        <section className="settings-section">
          <div className="settings-row">
            <div className="settings-row-text">
              <h3 className="settings-row-title">
                {t("settings.capabilities.browser.title")}
              </h3>
              <p className="settings-hint">
                {t("settings.capabilities.browser.hint")}
              </p>
            </div>
            <SettingsSwitch
              checked={browserEnabled}
              disabled={busy}
              label={t("settings.capabilities.browser.title")}
              onChange={(next) => {
                setBrowserEnabled(next);
                void persist({ browserEnabled: next });
              }}
            />
          </div>

          {browserEnabled ? (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.browser.autoApprove")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.browser.autoApproveHint")}
                  </p>
                </div>
                <select
                  className="settings-select"
                  aria-label={t("settings.capabilities.browser.autoApprove")}
                  value={browserAutoApprove}
                  disabled={busy}
                  onChange={(event) => {
                    const next = event.target.value === "ask" ? "ask" : "always";
                    setBrowserAutoApprove(next);
                    void persist({ browserAutoApprove: next });
                  }}
                >
                  <option value="always">
                    {t("settings.capabilities.autoApprove.always")}
                  </option>
                  <option value="ask">
                    {t("settings.capabilities.autoApprove.ask")}
                  </option>
                </select>
              </div>

              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.browser.headless")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.browser.headlessHint")}
                  </p>
                </div>
                <SettingsSwitch
                  checked={browserHeadless}
                  disabled={busy}
                  label={t("settings.capabilities.browser.headless")}
                  onChange={(next) => {
                    setBrowserHeadless(next);
                    void persist({ browserHeadless: next });
                  }}
                />
              </div>

              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.browser.persistLogin")}
                  </h3>
                  <p className="settings-hint">
                    {persistLogin
                      ? t("settings.capabilities.browser.persistLoginHintOn")
                      : t("settings.capabilities.browser.persistLoginHintOff")}
                  </p>
                </div>
                <SettingsSwitch
                  checked={persistLogin}
                  disabled={busy}
                  label={t("settings.capabilities.browser.persistLogin")}
                  onChange={(next) => {
                    setPersistLogin(next);
                    void persist({ browserPersistLogin: next });
                  }}
                />
              </div>

              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.browser.clearProfile")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.browser.clearProfileHint")}
                  </p>
                </div>
                <div className="settings-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    disabled={busy || profileBusy}
                    onClick={() => void clearProfile()}
                  >
                    {t("settings.capabilities.browser.clearProfileButton")}
                  </button>
                </div>
              </div>

              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.browser.status")}
                  </h3>
                  <p className="settings-hint">
                    {statusLabel}
                    {status?.reason ? ` — ${status.reason}` : ""}
                  </p>
                  {status?.ready ? (
                    <p className="settings-hint">
                      {t("settings.capabilities.browser.enginePath")}:{" "}
                      {status.executablePath || ""} ({sourceLabel(status.source)}
                      {status.brand ? ` · ${status.brand}` : ""}
                      {status.channel ? ` · ${status.channel}` : ""})
                    </p>
                  ) : null}
                  <p className="settings-hint">
                    {t("settings.capabilities.browser.mode")}: {t(modeKey)}
                    {status?.headlessNote ? ` — ${status.headlessNote}` : ""}
                  </p>
                  <p className="settings-hint">
                    {t("settings.capabilities.browser.running")}:{" "}
                    {status?.running
                      ? t("settings.capabilities.browser.running.running")
                      : t("settings.capabilities.browser.running.stopped")}
                    {" · "}
                    {t("settings.capabilities.browser.tabsSummary", {
                      tasks: activeTasks,
                      user: userTabs,
                      worker: workerTabs,
                    })}
                  </p>
                </div>
                <div className="settings-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    disabled={busy}
                    onClick={() => void recheck()}
                  >
                    {t("settings.capabilities.browser.recheck")}
                  </button>
                </div>
              </div>

              {restartRequired ? (
                <p className="settings-hint settings-warning">
                  {t("settings.capabilities.browser.restartRequired")}
                </p>
              ) : null}

              {candidates.length > 0 ? (
                <div className="settings-field">
                  <span>{t("settings.capabilities.browser.candidates")}</span>
                  <ul className="settings-candidates">
                    {candidates.map((candidate, index) => (
                      <li
                        key={`${candidate.source}-${candidate.path}-${index}`}
                        className="settings-candidate"
                      >
                        <span className="settings-candidate-source">
                          {sourceLabel(candidate.source)}
                        </span>
                        <span
                          className="settings-candidate-path"
                          title={candidate.path}
                        >
                          {candidate.path}
                        </span>
                        <span
                          className="settings-candidate-state"
                          data-ok={candidate.available || undefined}
                          title={
                            candidate.available
                              ? undefined
                              : candidate.reason ||
                                t("settings.capabilities.browser.candidate.unavailable")
                          }
                        >
                          {candidate.available
                            ? t("settings.capabilities.browser.candidate.ok")
                            : t("settings.capabilities.browser.candidate.unavailable")}
                        </span>
                      </li>
                    ))}
                  </ul>
                </div>
              ) : null}

              <label className="settings-field">
                <span>{t("settings.capabilities.browser.executable")}</span>
                <input
                  value={executablePath}
                  placeholder={t(
                    "settings.capabilities.browser.executablePlaceholder",
                  )}
                  spellCheck={false}
                  onChange={(event) => setExecutablePath(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      applyExecutablePath();
                    }
                  }}
                />
              </label>
              <p className="settings-hint">
                {t("settings.capabilities.browser.executableHint")}
              </p>
              <div className="settings-actions">
                <button
                  type="button"
                  className="settings-save"
                  disabled={busy || nextExecutablePath === savedExecutablePath}
                  onClick={() => applyExecutablePath()}
                >
                  {t("settings.capabilities.browser.applyPath")}
                </button>
                {savedExecutablePath ? (
                  <button
                    type="button"
                    className="settings-cancel"
                    disabled={busy}
                    onClick={() => applyExecutablePath("")}
                  >
                    {t("settings.capabilities.browser.clearPath")}
                  </button>
                ) : null}
              </div>
            </>
          ) : null}
        </section>
      ) : (
        <section className="settings-section">
          <div className="settings-row">
            <div className="settings-row-text">
              <h3 className="settings-row-title">
                {t("settings.capabilities.cua.title")}
              </h3>
              <p className="settings-hint">
                {t("settings.capabilities.cua.hint")}
              </p>
            </div>
            <SettingsSwitch
              checked={cuaEnabled && !cuaUnavailable}
              disabled={busy || cuaUnavailable}
              label={t("settings.capabilities.cua.title")}
              onChange={(next) => {
                setCuaEnabled(next);
                void persist({ cuaEnabled: next });
              }}
            />
          </div>

          {cuaEnabled && !cuaUnavailable ? (
            <>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.cua.autoApprove")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.cua.autoApproveHint")}
                  </p>
                </div>
                <select
                  className="settings-select"
                  aria-label={t("settings.capabilities.cua.autoApprove")}
                  value={cuaAutoApprove}
                  disabled={busy}
                  onChange={(event) => {
                    const next =
                      event.target.value === "always" ? "always" : "ask";
                    setCuaAutoApprove(next);
                    void persist({ cuaAutoApprove: next });
                  }}
                >
                  <option value="ask">
                    {t("settings.capabilities.autoApprove.ask")}
                  </option>
                  <option value="always">
                    {t("settings.capabilities.autoApprove.always")}
                  </option>
                </select>
              </div>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.cua.systemInput")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.cua.systemInputHint")}
                  </p>
                </div>
                <SettingsSwitch
                  checked={cuaSystemInput}
                  disabled={busy}
                  label={t("settings.capabilities.cua.systemInput")}
                  onChange={(next) => {
                    setCuaSystemInput(next);
                    void persist({ cuaAllowSystemInput: next });
                  }}
                />
              </div>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.cua.showPreview")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.cua.showPreviewHint")}
                  </p>
                </div>
                <SettingsSwitch
                  checked={cuaShowPreview}
                  disabled={busy}
                  label={t("settings.capabilities.cua.showPreview")}
                  onChange={(next) => {
                    setCuaShowPreview(next);
                    void persist({ cuaShowPreview: next });
                  }}
                />
              </div>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.cua.showAnimations")}
                  </h3>
                  <p className="settings-hint">
                    {t("settings.capabilities.cua.showAnimationsHint")}
                  </p>
                </div>
                <SettingsSwitch
                  checked={cuaShowAnimations}
                  disabled={busy}
                  label={t("settings.capabilities.cua.showAnimations")}
                  onChange={(next) => {
                    setCuaShowAnimations(next);
                    void persist({ cuaShowAnimations: next });
                  }}
                />
              </div>
              <div className="settings-row">
                <div className="settings-row-text">
                  <h3 className="settings-row-title">
                    {t("settings.capabilities.cua.status")}
                  </h3>
                  <p className="settings-hint">
                    {t(
                      `settings.capabilities.cua.state.${cuaStatus?.state || "not-installed"}`,
                    )}
                    {cuaStatus?.reason ? ` — ${cuaStatus.reason}` : ""}
                  </p>
                </div>
                <div className="settings-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    disabled={busy}
                    onClick={() => {
                      void transport
                        .checkCua()
                        .then((next) => setCuaStatus(next))
                        .catch(() => {});
                    }}
                  >
                    {t("settings.capabilities.cua.check")}
                  </button>
                </div>
              </div>
              {cuaStatus?.notes?.length ? (
                <ul className="settings-hint">
                  {cuaStatus.notes.map((note) => (
                    <li key={note}>{note}</li>
                  ))}
                </ul>
              ) : null}
              {allowedApps.length ? (
                <div className="settings-row">
                  <div className="settings-row-text">
                    <h3 className="settings-row-title">
                      {t("settings.capabilities.cua.allowed")}
                    </h3>
                    <ul className="settings-hint">
                      {allowedApps.map((app) => (
                        <li key={app}>{app}</li>
                      ))}
                    </ul>
                  </div>
                  <div className="settings-actions">
                    <button
                      type="button"
                      className="settings-cancel"
                      onClick={() => {
                        if (
                          cuaAutoApprove === "always" &&
                          !window.confirm(
                            t("settings.capabilities.cua.revokeAutoConfirm"),
                          )
                        ) {
                          return;
                        }
                        void transport
                          .revokeCua()
                          .then(async (next) => {
                            setCuaStatus(next);
                            setAllowedApps([]);
                            try {
                              const saved = await transport.getSettings();
                              onSaved(saved);
                              applySettings(saved);
                            } catch {
                              /* status already updated */
                            }
                          })
                          .catch(() => {});
                      }}
                    >
                      {t("settings.capabilities.cua.revoke")}
                    </button>
                  </div>
                </div>
              ) : null}
              <p className="settings-hint">
                {t("settings.capabilities.cua.platformHint")}
              </p>
            </>
          ) : null}
        </section>
      )}

    </div>
  );
}
