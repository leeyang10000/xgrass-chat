import { useState } from "react";
import type { ProviderInput } from "../../types";
import { useLocale } from "../../lib/locale";
import { PROVIDER_CATALOG } from "./providerCatalog";
import {
  draftFromCatalog,
  draftToInput,
  emptyCustomDraft,
  ProviderForm,
  validateProviderDraft,
} from "./ProviderEditor";
import type { ProviderDraft } from "./ProviderEditor";

type AddMode = "catalog" | "custom";

/** The one add card behind "+ 添加模型提供商". */
export function AddProviderCard({
  taken,
  busy,
  error,
  onCancel,
  onSave,
}: {
  taken: string[];
  busy: boolean;
  error: string;
  onCancel: () => void;
  onSave: (input: ProviderInput) => Promise<void> | void;
}) {
  const { t } = useLocale();
  const available = PROVIDER_CATALOG.filter(
    (catalog) => !taken.includes(catalog.id),
  );
  const [mode, setMode] = useState<AddMode>(
    available.length > 0 ? "catalog" : "custom",
  );
  const [selectedId, setSelectedId] = useState(available[0]?.id ?? "");
  const [catalogDraft, setCatalogDraft] = useState<ProviderDraft>(() =>
    available.length > 0
      ? draftFromCatalog(available[0])
      : emptyCustomDraft(),
  );
  const [customDraft, setCustomDraft] = useState<ProviderDraft>(() =>
    emptyCustomDraft(),
  );
  const [localError, setLocalError] = useState("");

  const draft = mode === "catalog" ? catalogDraft : customDraft;

  const pickCatalog = (id: string) => {
    const picked = available.find((catalog) => catalog.id === id);
    if (!picked) return;
    setSelectedId(picked.id);
    setCatalogDraft(draftFromCatalog(picked));
  };

  const submit = () => {
    const message = validateProviderDraft(draft, taken, t);
    if (message) {
      setLocalError(message);
      return;
    }
    setLocalError("");
    void onSave(draftToInput(draft));
  };

  return (
    <div className="models-add-card">
      <div
        className="models-add-modes"
        role="group"
        aria-label={t("models.addMethod")}
      >
        <button
          type="button"
          className="models-add-mode"
          aria-pressed={mode === "catalog"}
          disabled={available.length === 0}
          title={available.length === 0 ? t("models.catalogAllAdded") : undefined}
          onClick={() => setMode("catalog")}
        >
          {t("models.addCatalog")}
        </button>
        <button
          type="button"
          className="models-add-mode"
          aria-pressed={mode === "custom"}
          onClick={() => setMode("custom")}
        >
          {t("models.addCustom")}
        </button>
      </div>

      {mode === "catalog" ? (
        <>
          <p className="models-add-hint">{t("models.catalogHint")}</p>
          {available.length > 0 ? (
            <>
              <label className="settings-field">
                <span>{t("models.provider")}</span>
                <select
                  value={selectedId}
                  onChange={(event) => pickCatalog(event.target.value)}
                >
                  {available.map((catalog) => (
                    <option key={catalog.id} value={catalog.id}>
                      {catalog.displayName}
                    </option>
                  ))}
                </select>
              </label>
              <ProviderForm
                draft={catalogDraft}
                onChange={setCatalogDraft}
                hasSavedKey={false}
                lockId
                showModels={false}
              />
            </>
          ) : (
            <div className="models-add-empty">{t("models.catalogEmpty")}</div>
          )}
        </>
      ) : (
        <>
          <p className="models-add-hint">{t("models.customHint")}</p>
          <ProviderForm
            draft={customDraft}
            onChange={setCustomDraft}
            hasSavedKey={false}
            lockId={false}
          />
        </>
      )}

      {localError || error ? (
        <div className="settings-error">{localError || error}</div>
      ) : null}
      <div className="settings-actions">
        <button type="button" className="settings-cancel" onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button
          type="button"
          className="settings-save"
          disabled={busy || (mode === "catalog" && available.length === 0)}
          onClick={submit}
        >
          {busy ? t("common.saving") : t("common.save")}
        </button>
      </div>
    </div>
  );
}
