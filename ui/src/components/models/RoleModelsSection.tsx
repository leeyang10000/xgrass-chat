import { useMemo, useState } from "react";
import type { ProviderView, ProvidersPayload, SettingsView, WorkerModelRef } from "../../types";
import { transport } from "../../transport";
import { useLocale } from "../../lib/locale";
import { formatModelName } from "../composer/ModelPicker";
import { resolveProviderModels } from "./providerCatalog";

function routeKey(entry: WorkerModelRef): string {
  return `${entry.provider}\u0000${entry.model}`;
}

function modelLabel(model: { id: string; name: string }): string {
  const name = model.name.trim();
  return name && name !== model.id ? name : formatModelName(model.id);
}

/**
 * Chat-model radio and worker-model checklist, placed after the provider
 * list. The chat model reuses `select_model`; worker models save through their
 * own endpoint and never rebuild the runtime.
 */
export function RoleModelsSection({
  payload,
  onProvidersChange,
  onSettingsSaved,
}: {
  payload: ProvidersPayload;
  onProvidersChange: (payload: ProvidersPayload) => void;
  onSettingsSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [busy, setBusy] = useState<string | null>(null);
  const [effortBusy, setEffortBusy] = useState(false);
  const [error, setError] = useState("");

  const groups = useMemo(
    () =>
      payload.providers
        .map((provider: ProviderView) => ({
          provider,
          models: resolveProviderModels(provider),
        }))
        .filter((group) => group.models.length > 0),
    [payload.providers],
  );

  const activeKey = payload.activeModel
    ? `${payload.activeProvider ?? ""}\u0000${payload.activeModel}`
    : "";
  const selectedWorkers = useMemo(
    () => new Set((payload.workerModels ?? []).map(routeKey)),
    [payload.workerModels],
  );
  const workers = payload.workerModels ?? [];
  const chat =
    payload.activeProvider && payload.activeModel
      ? routeKey({ provider: payload.activeProvider, model: payload.activeModel })
      : "";

  const reasoning =
    payload.reasoning && payload.reasoning.efforts.length > 0
      ? payload.reasoning
      : null;

  const pickChat = async (key: string) => {
    if (!key || busy) return;
    const [provider, model] = key.split("\u0000");
    setBusy(key);
    setError("");
    try {
      const next = await transport.selectModel(provider, model);
      onProvidersChange(next);
    } catch (pickError) {
      setError((pickError as Error)?.message || String(pickError));
    } finally {
      setBusy(null);
    }
  };

  const toggleWorker = async (provider: string, model: string) => {
    if (busy) return;
    const entry = { provider, model };
    const key = routeKey(entry);
    const next = selectedWorkers.has(key)
      ? workers.filter((item) => routeKey(item) !== key)
      : [...workers, entry];
    setBusy(`worker:${key}`);
    setError("");
    try {
      const saved = await transport.setWorkerModels(next);
      onProvidersChange(saved);
    } catch (toggleError) {
      setError((toggleError as Error)?.message || String(toggleError));
    } finally {
      setBusy(null);
    }
  };

  const pickEffort = async (value: string) => {
    if (effortBusy) return;
    setEffortBusy(true);
    setError("");
    try {
      const saved = await transport.applySettings(
        value ? { thinking: value } : { thinkingClear: true },
      );
      onSettingsSaved(saved);
      const refreshed = await transport.providers();
      onProvidersChange(refreshed);
    } catch (effortError) {
      setError((effortError as Error)?.message || String(effortError));
    } finally {
      setEffortBusy(false);
    }
  };

  return (
    <section className="role-models">
      <header className="role-models-head">
        <h3 className="settings-section-title">{t("roleModels.title")}</h3>
        <p className="settings-hint">{t("roleModels.intro")}</p>
      </header>
      {error ? <div className="settings-error">{error}</div> : null}
      {groups.length === 0 ? (
        <p className="settings-hint">{t("roleModels.empty")}</p>
      ) : (
        <>
          <div className="settings-row role-models-row">
            <div className="settings-row-text">
              <h4 className="settings-row-title">{t("roleModels.chat")}</h4>
              <p className="settings-hint">{t("roleModels.chatHint")}</p>
            </div>
            <div className="role-models-controls">
              <select
                className="settings-select"
                aria-label={t("roleModels.chat")}
                value={activeKey}
                disabled={busy !== null}
                onChange={(event) => void pickChat(event.target.value)}
              >
                {groups.map((group) => (
                  <optgroup key={group.provider.id} label={group.provider.displayName}>
                    {group.models.map((model) => (
                      <option
                        key={model.id}
                        value={`${group.provider.id}\u0000${model.id}`}
                      >
                        {modelLabel(model)}
                      </option>
                    ))}
                  </optgroup>
                ))}
              </select>
              {reasoning ? (
                <select
                  className="settings-select"
                  aria-label={t("roleModels.effort")}
                  title={t("roleModels.effort")}
                  value={payload.thinking ?? ""}
                  disabled={effortBusy}
                  onChange={(event) => void pickEffort(event.target.value)}
                >
                  <option value="">{t("roleModels.effortDefault")}</option>
                  {reasoning.efforts.map((effort) => (
                    <option key={effort.id} value={effort.id}>
                      {effort.name}
                    </option>
                  ))}
                </select>
              ) : null}
            </div>
          </div>

          <div className="role-models-worker">
            <div className="role-models-worker-head">
              <h4 className="settings-row-title">{t("roleModels.worker")}</h4>
              <span className="role-models-count">
                {workers.length > 0
                  ? t("roleModels.selected", { count: workers.length })
                  : t("roleModels.none")}
              </span>
            </div>
            <p className="settings-hint">{t("roleModels.workerHint")}</p>
            <div className="role-models-groups">
              {groups.map((group) => (
                <div className="role-models-group" key={group.provider.id}>
                  <div className="role-models-group-title">{group.provider.displayName}</div>
                  {group.models.map((model) => {
                    const key = `${group.provider.id}\u0000${model.id}`;
                    const checked = selectedWorkers.has(key);
                    const isChat = key === chat;
                    return (
                      <label
                        className={`role-models-option${checked ? " role-models-option-on" : ""}`}
                        key={model.id}
                      >
                        <input
                          type="checkbox"
                          checked={checked}
                          disabled={busy !== null}
                          onChange={() => void toggleWorker(group.provider.id, model.id)}
                        />
                        <span className="role-models-option-name">{modelLabel(model)}</span>
                        {isChat ? (
                          <span className="role-models-tag">{t("roleModels.chat")}</span>
                        ) : null}
                        {busy === `worker:${key}` ? (
                          <span className="role-models-busy">{t("roleModels.saving")}</span>
                        ) : null}
                      </label>
                    );
                  })}
                </div>
              ))}
            </div>
          </div>
        </>
      )}
    </section>
  );
}
