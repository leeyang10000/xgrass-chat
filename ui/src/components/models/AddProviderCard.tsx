import { useState } from "react";
import type { ProviderInput } from "../../types";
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
    const message = validateProviderDraft(draft, taken);
    if (message) {
      setLocalError(message);
      return;
    }
    setLocalError("");
    void onSave(draftToInput(draft));
  };

  return (
    <div className="models-add-card">
      <div className="models-add-modes" role="group" aria-label="添加方式">
        <button
          type="button"
          className="models-add-mode"
          aria-pressed={mode === "catalog"}
          disabled={available.length === 0}
          title={available.length === 0 ? "目录中的提供商都已添加" : undefined}
          onClick={() => setMode("catalog")}
        >
          第三方模型提供商
        </button>
        <button
          type="button"
          className="models-add-mode"
          aria-pressed={mode === "custom"}
          onClick={() => setMode("custom")}
        >
          自定义模型 API
        </button>
      </div>

      {mode === "catalog" ? (
        <>
          <p className="models-add-hint">
            从内置目录中选择 OpenAI、Anthropic、Kimi 等提供商，填入其 API 密钥即可使用。
            保存后会自动使用该提供商的内置模型列表。
          </p>
          {available.length > 0 ? (
            <>
              <label className="settings-field">
                <span>提供商</span>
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
            <div className="models-add-empty">
              目录中的提供商都已添加，可以改用自定义模型 API。
            </div>
          )}
        </>
      ) : (
        <>
          <p className="models-add-hint">
            连接中转站、自部署服务或其他兼容 OpenAI / Anthropic / Gemini
            协议的接口，需填写 API 地址、协议和模型。
          </p>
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
          取消
        </button>
        <button
          type="button"
          className="settings-save"
          disabled={busy || (mode === "catalog" && available.length === 0)}
          onClick={submit}
        >
          {busy ? "保存中…" : "保存"}
        </button>
      </div>
    </div>
  );
}
