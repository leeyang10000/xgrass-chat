import { useEffect, useState } from "react";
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

  const errorText = (value: unknown) =>
    (value as Error)?.message || String(value);

  useEffect(() => {
    const next = (settings.httpProxy ?? "").trim();
    setEnabled(next !== "");
    setAddress(next);
  }, [settings.httpProxy]);

  const save = async () => {
    if (saving) return;
    const trimmed = address.trim();
    if (enabled && !trimmed) {
      setError(t("proxy.addressRequired"));
      return;
    }
    setSaving(true);
    setError("");
    try {
      const next = await transport.applySettings({
        httpProxy: enabled ? trimmed : "",
      });
      onSaved(next);
      setAddress((next.httpProxy ?? "").trim());
      setEnabled((next.httpProxy ?? "").trim() !== "");
    } catch (saveError) {
      setError(errorText(saveError));
    } finally {
      setSaving(false);
    }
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
            onChange={setEnabled}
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
            disabled={!enabled || saving}
            onChange={(event) => setAddress(event.target.value)}
          />
        </label>
        <p className="settings-hint">{t("proxy.addressHint")}</p>
        <p className="settings-hint">{t("proxy.hint")}</p>
        {error ? <div className="settings-error">{error}</div> : null}
        <div className="settings-actions">
          <button
            type="button"
            className="settings-save"
            disabled={saving}
            onClick={() => void save()}
          >
            {saving ? t("proxy.saving") : t("proxy.save")}
          </button>
        </div>
      </section>
    </div>
  );
}
