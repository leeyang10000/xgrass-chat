import { useEffect, useState } from "react";
import { Plus } from "lucide-react";
import type {
  ProviderInput,
  ProvidersPayload,
  SettingsInput,
  SettingsView,
} from "../types";
import { transport } from "../transport";
import { AddProviderCard } from "./models/AddProviderCard";
import { ProviderEditor } from "./models/ProviderEditor";
import { catalogModels } from "./models/providerCatalog";

/** The model settings pane: provider rows, one inline editor, add card. */
export function ModelsSection({
  payload,
  settings,
  toast,
  onProvidersChange,
  onSettingsSaved,
}: {
  payload: ProvidersPayload;
  settings: SettingsView;
  toast: (message: string) => void;
  onProvidersChange: (payload: ProvidersPayload) => void;
  onSettingsSaved: (settings: SettingsView) => void;
}) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [deleteId, setDeleteId] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [workdir, setWorkdir] = useState(settings.workdir);
  const [savingApp, setSavingApp] = useState(false);

  useEffect(() => {
    setWorkdir(settings.workdir);
  }, [settings.workdir]);

  const activeProvider = payload.activeProvider ?? "";

  const closeCards = () => {
    setEditingId(null);
    setAdding(false);
    setDeleteId(null);
    setError("");
  };

  const handleError = (value: unknown) => {
    setError((value as Error)?.message || String(value));
  };

  const saveProvider = async (input: ProviderInput) => {
    if (busy) return;
    setBusy(input.id || "new");
    setError("");
    try {
      const saved = await transport.saveProvider(input);
      let next = saved;
      // A catalog route may be saved with no models of its own; the picker
      // inherits the built-in catalog. Select its first model once so the
      // rebuilt agent has a target without writing the inherited list back.
      if (!saved.activeModel && input.source !== "custom" && input.models.length === 0) {
        const first = catalogModels(input.id)[0];
        if (first) {
          try {
            next = await transport.selectModel(input.id, first.id);
          } catch {
            // The provider is saved; a failed default selection leaves the
            // user free to pick a model from the inherited list.
          }
        }
      }
      onProvidersChange(next);
      setEditingId(null);
      setAdding(false);
      toast("提供商已保存");
    } catch (saveError) {
      handleError(saveError);
    } finally {
      setBusy(null);
    }
  };

  const removeProvider = async (id: string) => {
    if (busy) return;
    setBusy(id);
    setError("");
    try {
      const next = await transport.deleteProvider(id);
      onProvidersChange(next);
      setDeleteId(null);
      if (editingId === id) setEditingId(null);
      toast("提供商已删除");
    } catch (deleteError) {
      handleError(deleteError);
    } finally {
      setBusy(null);
    }
  };

  const saveAppSettings = async () => {
    if (savingApp) return;
    setSavingApp(true);
    setError("");
    try {
      const input: SettingsInput = {
        workdir: workdir.trim(),
      };
      const saved = await transport.applySettings(input);
      onSettingsSaved(saved);
      setWorkdir(saved.workdir);
      toast("设置已保存");
    } catch (saveError) {
      handleError(saveError);
    } finally {
      setSavingApp(false);
    }
  };

  return (
    <div className="models-section">
      <header className="models-head">
        <h2 className="models-title">模型</h2>
        <p className="models-intro">填入各提供商的 API 密钥即可使用其模型。</p>
      </header>

      {error && !editingId && !adding ? (
        <div className="settings-error">{error}</div>
      ) : null}

      <ul className="provider-list">
        {payload.providers.map((provider) => {
          const active = provider.id === activeProvider;
          const editing = provider.id === editingId;
          const confirmingDelete = provider.id === deleteId;
          return (
            <li
              key={provider.id}
              className={`provider-card${active ? " provider-card-active" : ""}`}
            >
              <div className="provider-row">
                <div className="provider-identity">
                  <span className="provider-name">{provider.displayName}</span>
                  {provider.source === "custom" ? (
                    <span className="provider-tag">自定义</span>
                  ) : null}
                  {provider.hasApiKey ? (
                    <span
                      className="provider-key-dot"
                      role="img"
                      aria-label="已配置 API 密钥"
                      title="已配置 API 密钥"
                    />
                  ) : (
                    <span className="provider-missing">
                      <span
                        className="provider-key-dot provider-key-dot-missing"
                        aria-hidden="true"
                      />
                      未配置 API 密钥
                    </span>
                  )}
                  {active ? <span className="provider-active">使用中</span> : null}
                </div>
                {editing ? null : (
                  <div className="provider-actions">
                    <button
                      type="button"
                      className="provider-action"
                      disabled={busy !== null}
                      onClick={() => {
                        setError("");
                        setAdding(false);
                        setDeleteId(null);
                        setEditingId(provider.id);
                      }}
                    >
                      编辑
                    </button>
                    {provider.builtin ? null : (
                      <button
                        type="button"
                        className="provider-action provider-action-danger"
                        disabled={busy !== null}
                        onClick={() => {
                          setError("");
                          setEditingId(null);
                          setDeleteId(
                            deleteId === provider.id ? null : provider.id,
                          );
                        }}
                      >
                        删除
                      </button>
                    )}
                  </div>
                )}
              </div>

              {confirmingDelete ? (
                <div className="provider-delete-confirm">
                  <span>删除「{provider.displayName}」及其保存的密钥？</span>
                  <div className="provider-delete-actions">
                    <button
                      type="button"
                      className="provider-action"
                      disabled={busy !== null}
                      onClick={() => setDeleteId(null)}
                    >
                      取消
                    </button>
                    <button
                      type="button"
                      className="provider-action provider-action-danger"
                      disabled={busy !== null}
                      onClick={() => void removeProvider(provider.id)}
                    >
                      {busy === provider.id ? "删除中…" : "确认删除"}
                    </button>
                  </div>
                </div>
              ) : null}

              {editing ? (
                <ProviderEditor
                  key={provider.id}
                  provider={provider}
                  busy={busy === provider.id}
                  error={error}
                  onCancel={() => {
                    setEditingId(null);
                    setError("");
                  }}
                  onSave={saveProvider}
                />
              ) : null}
            </li>
          );
        })}
      </ul>

      {adding ? (
        <AddProviderCard
          taken={payload.providers.map((provider) => provider.id)}
          busy={busy === "new"}
          error={error}
          onCancel={() => {
            setAdding(false);
            setError("");
          }}
          onSave={saveProvider}
        />
      ) : (
        <button
          type="button"
          className="models-add-button"
          disabled={busy !== null}
          onClick={() => {
            closeCards();
            setAdding(true);
          }}
        >
          <Plus size={14} strokeWidth={1.75} aria-hidden="true" />
          添加模型提供商
        </button>
      )}

      <section className="models-footer">
        <h3 className="settings-section-title">工作区</h3>
        <label className="settings-field">
          <span>工作目录</span>
          <input
            value={workdir}
            placeholder="~/.xgrass-chat/agents/main/workspace"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setWorkdir(event.target.value)}
          />
        </label>
        <div className="settings-actions">
          <button
            type="button"
            className="settings-save"
            disabled={savingApp}
            onClick={() => void saveAppSettings()}
          >
            {savingApp ? "保存中…" : "保存工作区设置"}
          </button>
        </div>
      </section>
    </div>
  );
}
