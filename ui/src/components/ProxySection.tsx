import { useEffect, useRef, useState } from "react";
import { useLocale } from "../lib/locale";
import { transport } from "../transport";
import type { SettingsView } from "../types";
import { SettingsSwitch } from "./SettingsSwitch";

/** Outbound proxy shared by model requests, web search and model lists. */
export function ProxySection({
  settings,
  onSaved,
}: {
  settings: SettingsView;
  onSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const saved = (settings.httpProxy ?? "").trim();
  const [enabled, setEnabled] = useState(saved !== "");
  const [address, setAddress] = useState(saved);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const persistSeq = useRef(0);

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  useEffect(() => {
    const next = (settings.httpProxy ?? "").trim();
    setEnabled(next !== "");
    if (next) setAddress(next);
  }, [settings.httpProxy]);

  const persist = async (nextEnabled: boolean, nextAddress: string) => {
    const trimmed = nextAddress.trim();
    if (nextEnabled && !trimmed) {
      setError(t("proxy.addressRequired"));
      return;
    }
    const value = nextEnabled ? trimmed : "";
    const current = (settings.httpProxy ?? "").trim();
    if (value === current) {
      setError("");
      return;
    }
    const seq = ++persistSeq.current;
    setSaving(true);
    setError("");
    try {
      const next = await transport.applySettings({ httpProxy: value });
      if (seq !== persistSeq.current) return;
      onSaved(next);
      const stored = (next.httpProxy ?? "").trim();
      if (stored) setAddress(stored);
      setEnabled(stored !== "");
    } catch (saveError) {
      if (seq !== persistSeq.current) return;
      setError(errorText(saveError));
      const stored = (settings.httpProxy ?? "").trim();
      setEnabled(stored !== "");
      if (stored) setAddress(stored);
    } finally {
      if (seq === persistSeq.current) setSaving(false);
    }
  };

  const commitAddress = () => {
    if (!enabled) return;
    void persist(true, address);
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("proxy.enabled")}</h3>
            <p className="settings-hint">{t("proxy.enabledHint")}</p>
          </div>
          <SettingsSwitch
            checked={enabled}
            disabled={saving}
            label={t("proxy.enabled")}
            onChange={(next) => {
              setEnabled(next);
              if (next) {
                if (address.trim()) void persist(true, address);
                else setError("");
              } else {
                void persist(false, address);
              }
            }}
          />
        </div>
      </section>

      <section className="settings-section">
        <label className="settings-field">
          <span>{t("proxy.address")}</span>
          <input
            value={address}
            placeholder={t("proxy.placeholder")}
            autoComplete="off"
            spellCheck={false}
            disabled={!enabled}
            onChange={(event) => setAddress(event.target.value)}
            onBlur={commitAddress}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                (event.currentTarget as HTMLInputElement).blur();
              }
            }}
          />
        </label>
        <p className="settings-hint">{t("proxy.addressHint")}</p>
        <p className="settings-hint">{t("proxy.hint")}</p>
        {error ? <div className="settings-error">{error}</div> : null}
      </section>
    </div>
  );
}
