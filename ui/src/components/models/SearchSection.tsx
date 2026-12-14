import { useEffect, useRef, useState } from "react";
import { useLocale } from "../../lib/locale";
import { transport } from "../../transport";
import type { SettingsView } from "../../types";

const PROVIDERS = ["off", "bocha", "brave", "deepseek", "duckduckgo"] as const;
const MODES = ["speed", "balanced", "quality"] as const;
const DEEPSEEK_DOCS = "https://api-docs.deepseek.com/zh-cn/guides/search";

/** Search engine settings pane, aligned with ai-mate. */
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
  const persistSeq = useRef(0);

  useEffect(() => {
    setProvider(settings.webSearchProvider || "off");
    setMode(settings.webSearchMode || "balanced");
    setHasKey(settings.webSearchHasKey);
  }, [
    settings.webSearchProvider,
    settings.webSearchMode,
    settings.webSearchHasKey,
  ]);

  const persist = async (patch: {
    provider?: string;
    mode?: string;
    apiKey?: string;
  }) => {
    const seq = ++persistSeq.current;
    const nextProvider = patch.provider ?? provider;
    const nextMode = patch.mode ?? mode;
    const key = (patch.apiKey ?? "").trim();
    setError("");
    setNotice("");
    setBusy(true);
    try {
      const saved = await transport.applySettings({
        webSearchProvider: nextProvider,
        webSearchMode: nextMode,
        ...(key ? { webSearchApiKey: key } : {}),
      });
      if (seq !== persistSeq.current) return;
      onSaved(saved);
      if (key) setApiKey("");
      setHasKey(saved.webSearchHasKey);
      setProvider(saved.webSearchProvider || "off");
      setMode(saved.webSearchMode || "balanced");
    } catch (saveError) {
      if (seq !== persistSeq.current) return;
      setError((saveError as Error)?.message || String(saveError));
      setProvider(settings.webSearchProvider || "off");
      setMode(settings.webSearchMode || "balanced");
    } finally {
      if (seq === persistSeq.current) setBusy(false);
    }
  };

  const commitKey = () => {
    const trimmed = apiKey.trim();
    if (!trimmed) return;
    void persist({ apiKey: trimmed });
  };

  const clearKey = async () => {
    if (busy) return;
    const seq = ++persistSeq.current;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const saved = await transport.applySettings({ webSearchClearKey: true });
      if (seq !== persistSeq.current) return;
      onSaved(saved);
      setApiKey("");
      setHasKey(saved.webSearchHasKey);
      setNotice(t("settings.webSearch.cleared"));
    } catch (saveError) {
      if (seq !== persistSeq.current) return;
      setError((saveError as Error)?.message || String(saveError));
    } finally {
      if (seq === persistSeq.current) setBusy(false);
    }
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("settings.webSearch.title")}</h3>
        <p className="settings-hint">{t("settings.webSearch.hint")}</p>

        <label className="settings-field">
          <span>{t("settings.webSearch.provider")}</span>
          <select
            value={provider}
            onChange={(event) => {
              const next = event.target.value;
              setProvider(next);
              void persist({
                provider: next,
                ...(apiKey.trim() ? { apiKey: apiKey.trim() } : {}),
              });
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
                onChange={(event) => {
                  const next = event.target.value;
                  setMode(next);
                  void persist({ mode: next });
                }}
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
                    placeholder={
                      hasKey
                        ? t("settings.webSearch.keyKept")
                        : t("settings.webSearch.keyPlaceholder")
                    }
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) => setApiKey(event.target.value)}
                    onBlur={commitKey}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        (event.currentTarget as HTMLInputElement).blur();
                      }
                    }}
                  />
                </label>
              </>
            )}
          </>
        )}

        {error ? <div className="settings-error">{error}</div> : null}
        {notice ? <p className="settings-hint settings-notice">{notice}</p> : null}

        {hasKey ? (
          <div className="settings-actions">
            <button
              type="button"
              className="settings-cancel"
              disabled={busy}
              onClick={() => void clearKey()}
            >
              {t("settings.webSearch.clear")}
            </button>
          </div>
        ) : null}
      </section>
    </div>
  );
}
