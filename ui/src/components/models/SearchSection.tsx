import { useEffect, useState } from "react";
import { useLocale } from "../../lib/locale";
import { transport } from "../../transport";
import type { SettingsView } from "../../types";

const PROVIDERS = ["off", "bocha", "brave", "deepseek", "duckduckgo"] as const;
const MODES = ["speed", "balanced", "quality"] as const;
const DEEPSEEK_DOCS = "https://api-docs.deepseek.com/zh-cn/guides/search";

/** Search engine settings shown under the model list, aligned with ai-mate. */
export function SearchSection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [provider, setProvider] = useState(settings.webSearchProvider || "off");
  const [mode, setMode] = useState(settings.webSearchMode || "balanced");
  const [apiKey, setApiKey] = useState("");
  const [hasKey, setHasKey] = useState(settings.webSearchHasKey);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  useEffect(() => {
    setProvider(settings.webSearchProvider || "off");
    setMode(settings.webSearchMode || "balanced");
    setHasKey(settings.webSearchHasKey);
  }, [
    settings.webSearchProvider,
    settings.webSearchMode,
    settings.webSearchHasKey,
  ]);

  const save = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const saved = await transport.applySettings({
        webSearchProvider: provider,
        webSearchMode: mode,
        ...(apiKey.trim() ? { webSearchApiKey: apiKey.trim() } : {}),
      });
      onSaved(saved);
      setApiKey("");
      setHasKey(saved.webSearchHasKey);
      setProvider(saved.webSearchProvider || "off");
      setMode(saved.webSearchMode || "balanced");
      setNotice(t("settings.webSearch.saved"));
    } catch (saveError) {
      setError((saveError as Error)?.message || String(saveError));
    } finally {
      setBusy(false);
    }
  };

  const clearKey = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const saved = await transport.applySettings({ webSearchClearKey: true });
      onSaved(saved);
      setApiKey("");
      setHasKey(saved.webSearchHasKey);
      setNotice(t("settings.webSearch.cleared"));
    } catch (saveError) {
      setError((saveError as Error)?.message || String(saveError));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="models-footer web-search-section">
      <h3 className="settings-section-title">{t("settings.webSearch.title")}</h3>
      <p className="settings-hint">{t("settings.webSearch.hint")}</p>

      <label className="settings-field">
        <span>{t("settings.webSearch.provider")}</span>
        <select
          value={provider}
          disabled={busy}
          onChange={(event) => {
            setProvider(event.target.value);
            setNotice("");
          }}
        >
          {PROVIDERS.map((value) => (
            <option key={value} value={value}>
              {t(`settings.webSearch.${value}`)}
            </option>
          ))}
        </select>
      </label>

      {provider === "off" ? null : (
        <>
          <label className="settings-field">
            <span>{t("settings.webSearch.mode")}</span>
            <select
              value={mode}
              disabled={busy}
              onChange={(event) => setMode(event.target.value)}
            >
              {MODES.map((value) => (
                <option key={value} value={value}>
                  {t(`settings.webSearch.mode.${value}`)}
                </option>
              ))}
            </select>
          </label>
          <p className="settings-hint">{t("settings.webSearch.modeHint")}</p>

          {provider === "duckduckgo" ? (
            <p className="settings-hint">{t("settings.webSearch.duckHint")}</p>
          ) : (
            <>
              {provider === "deepseek" ? (
                <p className="settings-hint">
                  {t("settings.webSearch.deepseekHint")}{" "}
                  <a
                    href={DEEPSEEK_DOCS}
                    target="_blank"
                    rel="noreferrer"
                    className="settings-link"
                  >
                    {t("settings.webSearch.deepseekDocs")}
                  </a>
                </p>
              ) : null}
              <label className="settings-field">
                <span>{t("settings.webSearch.key")}</span>
                <input
                  type="password"
                  value={apiKey}
                  disabled={busy}
                  placeholder={
                    hasKey
                      ? t("settings.webSearch.keyKept")
                      : t("settings.webSearch.keyPlaceholder")
                  }
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => setApiKey(event.target.value)}
                />
              </label>
            </>
          )}
        </>
      )}

      {error ? <div className="settings-error">{error}</div> : null}
      {notice ? <p className="settings-hint settings-notice">{notice}</p> : null}

      <div className="settings-actions">
        {hasKey ? (
          <button
            type="button"
            className="settings-cancel"
            disabled={busy}
            onClick={() => void clearKey()}
          >
            {t("settings.webSearch.clear")}
          </button>
        ) : null}
        <button
          type="button"
          className="settings-save"
          disabled={busy}
          onClick={() => void save()}
        >
          {busy ? t("settings.webSearch.saving") : t("settings.webSearch.save")}
        </button>
      </div>
    </section>
  );
}
