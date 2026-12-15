import { useEffect, useRef, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { SettingsView } from "../types";
import { SettingsSwitch } from "./SettingsSwitch";

/**
 * Worker-only capabilities: the per-task browser and desktop control.
 * Everything here is off by default and only ever reaches workers.
 */
export function CapabilitiesSection({
  settings,
  onSaved,
}: {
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
  const [cuaStatus, setCuaStatus] = useState(settings.cuaStatus);
  const [allowedApps, setAllowedApps] = useState(settings.cuaAllowedApps ?? []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [status, setStatus] = useState(settings.browserStatus);
  const [profileBusy, setProfileBusy] = useState(
    settings.browserProfileBusy ?? false,
  );
  const busyRef = useRef(false);

  useEffect(() => {
    setBrowserEnabled(settings.browserEnabled ?? false);
    setBrowserHeadless(settings.browserHeadless ?? true);
    setExecutablePath(settings.browserExecutablePath || "");
    setPersistLogin(settings.browserPersistLogin ?? true);
    setBrowserAutoApprove(
      settings.browserAutoApprove === "ask" ? "ask" : "always",
    );
    setCuaEnabled(settings.cuaEnabled ?? false);
    setCuaSystemInput(settings.cuaAllowSystemInput ?? false);
    setCuaAutoApprove(
      settings.cuaAutoApprove === "always" ? "always" : "ask",
    );
    setStatus(settings.browserStatus);
    setProfileBusy(settings.browserProfileBusy ?? false);
    setCuaStatus(settings.cuaStatus);
    setAllowedApps(settings.cuaAllowedApps ?? []);
  }, [
    settings.browserEnabled,
    settings.browserHeadless,
    settings.browserExecutablePath,
    settings.browserPersistLogin,
    settings.browserAutoApprove,
    settings.browserProfileBusy,
    settings.cuaEnabled,
    settings.cuaAllowSystemInput,
    settings.cuaAutoApprove,
    settings.browserStatus,
    settings.cuaStatus,
    settings.cuaAllowedApps,
  ]);

  // Poll while the installer runs so the status line settles without a reopen.
  useEffect(() => {
    if (status?.state !== "installing" && cuaStatus?.state !== "installing") {
      return;
    }
    let disposed = false;
    const timer = window.setInterval(() => {
      void transport
        .getSettings()
        .then((next) => {
          if (disposed) return;
          setStatus(next.browserStatus);
          setCuaStatus(next.cuaStatus);
          if (
            next.browserStatus?.state !== "installing" &&
            next.cuaStatus?.state !== "installing"
          ) {
            window.clearInterval(timer);
          }
        })
        .catch(() => {});
    }, 2000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [status?.state, cuaStatus?.state]);

  const persist = async (
    patch: Parameters<typeof transport.applySettings>[0],
  ) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const saved = await transport.applySettings(patch);
      onSaved(saved);
      setStatus(saved.browserStatus);
      setBrowserEnabled(saved.browserEnabled ?? false);
      setBrowserHeadless(saved.browserHeadless ?? true);
      setExecutablePath(saved.browserExecutablePath || "");
      setPersistLogin(saved.browserPersistLogin ?? true);
      setBrowserAutoApprove(
        saved.browserAutoApprove === "ask" ? "ask" : "always",
      );
      setProfileBusy(saved.browserProfileBusy ?? false);
      setCuaEnabled(saved.cuaEnabled ?? false);
      setCuaSystemInput(saved.cuaAllowSystemInput ?? false);
      setCuaAutoApprove(
        saved.cuaAutoApprove === "always" ? "always" : "ask",
      );
      setCuaStatus(saved.cuaStatus);
      setAllowedApps(saved.cuaAllowedApps ?? []);
    } catch (saveError) {
      setError((saveError as Error)?.message || String(saveError));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const clearProfile = async () => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const saved = await transport.clearBrowserProfile();
      if (saved) {
        onSaved(saved);
        setStatus(saved.browserStatus);
        setPersistLogin(saved.browserPersistLogin ?? true);
        setProfileBusy(saved.browserProfileBusy ?? false);
      }
      setNotice(t("settings.capabilities.browser.clearProfileDone"));
    } catch (clearError) {
      setError((clearError as Error)?.message || String(clearError));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const state = status?.state || "not-installed";
  const statusLabel = t(`settings.capabilities.browser.state.${state}`);

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">
          {t("settings.capabilities.title")}
        </h3>
        <p className="settings-hint">{t("settings.capabilities.hint")}</p>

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
                  {t("settings.capabilities.browser.persistLoginHint")}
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
              <button
                type="button"
                className="settings-cancel"
                disabled={busy || profileBusy}
                onClick={() => void clearProfile()}
              >
                {t("settings.capabilities.browser.clearProfile")}
              </button>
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
              </div>
              <button
                type="button"
                className="settings-cancel"
                disabled={busy || state === "installing"}
                onClick={() =>
                  void persist({
                    browserEnabled: true,
                    browserExecutablePath: executablePath.trim(),
                  }).then(() => setNotice(t("settings.capabilities.browser.retryStarted")))
                }
              >
                {state === "ready"
                  ? t("settings.capabilities.browser.recheck")
                  : t("settings.capabilities.browser.install")}
              </button>
            </div>

            <label className="settings-field">
              <span>{t("settings.capabilities.browser.executable")}</span>
              <input
                value={executablePath}
                placeholder={t("settings.capabilities.browser.executablePlaceholder")}
                spellCheck={false}
                onChange={(event) => setExecutablePath(event.target.value)}
                onBlur={() => {
                  if (executablePath !== (settings.browserExecutablePath || "")) {
                    void persist({
                      browserExecutablePath: executablePath.trim(),
                    });
                  }
                }}
              />
            </label>
            <p className="settings-hint">
              {t("settings.capabilities.browser.executableHint")}
            </p>
          </>
        ) : null}
      </section>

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
            checked={cuaEnabled}
            disabled={busy}
            label={t("settings.capabilities.cua.title")}
            onChange={(next) => {
              setCuaEnabled(next);
              void persist({ cuaEnabled: next });
            }}
          />
        </div>

        {cuaEnabled ? (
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
                  const next = event.target.value === "always" ? "always" : "ask";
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
                  {t("settings.capabilities.cua.status")}
                </h3>
                <p className="settings-hint">
                  {t(
                    `settings.capabilities.cua.state.${cuaStatus?.state || "not-installed"}`,
                  )}
                  {cuaStatus?.reason ? ` — ${cuaStatus.reason}` : ""}
                </p>
              </div>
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
                <button
                  type="button"
                  className="settings-cancel"
                  onClick={() => {
                    void transport
                      .revokeCua()
                      .then(async (next) => {
                        setCuaStatus(next);
                        setAllowedApps([]);
                        try {
                          const saved = await transport.getSettings();
                          onSaved(saved);
                          setAllowedApps(saved.cuaAllowedApps ?? []);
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
            ) : null}
            <p className="settings-hint">
              {t("settings.capabilities.cua.platformHint")}
            </p>
          </>
        ) : null}
      </section>

      {error ? <div className="settings-error">{error}</div> : null}
      {notice ? <p className="settings-hint settings-notice">{notice}</p> : null}
    </div>
  );
}
