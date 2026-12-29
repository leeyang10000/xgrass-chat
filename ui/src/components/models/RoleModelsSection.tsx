import { useEffect, useMemo, useState } from "react";
import type {
  ProviderModel,
  ProviderView,
  ProvidersPayload,
  SettingsView,
  WorkerModelRef,
} from "../../types";
import { transport } from "../../transport";
import { useLocale } from "../../lib/locale";
import { toast } from "../../lib/toast";
import { formatModelName } from "../composer/ModelPicker";
import { resolveProviderModels } from "./providerCatalog";
import { modelEffortOptions } from "./reasoningEfforts";
import {
  clampContextSizeK,
  DEFAULT_CONTEXT_SIZE_K,
} from "./contextWindow";

function routeKey(entry: WorkerModelRef): string {
  return `${entry.provider}\u0000${entry.model}`;
}

function modelLabel(model: { id: string; name: string }): string {
  const name = model.name.trim();
  return name && name !== model.id ? name : formatModelName(model.id);
}

function ContextSizeField({
  label,
  hint,
  value,
  saving,
  onCommit,
}: {
  label: string;
  hint: string;
  value: number;
  saving: boolean;
  onCommit: (next: number) => void;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState(String(value));
  useEffect(() => {
    setDraft(String(value));
  }, [value]);

  const commit = () => {
    const parsed = Number.parseInt(draft.trim(), 10);
    if (!Number.isFinite(parsed)) {
      setDraft(String(value));
      return;
    }
    const next = clampContextSizeK(parsed);
    setDraft(String(next));
    if (next === value || saving) return;
    onCommit(next);
  };

  return (
    <div className="settings-row role-models-context">
      <div className="settings-row-text">
        <h4 className="settings-row-title">{label}</h4>
        <p className="settings-hint">{hint}</p>
      </div>
      <div className="settings-k-input-wrap">
        <input
          className="settings-k-input"
          type="text"
          inputMode="numeric"
          autoComplete="off"
          spellCheck={false}
          value={draft}
          aria-label={label}
          disabled={saving}
          onChange={(event) => setDraft(event.target.value)}
          onBlur={() => commit()}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              (event.currentTarget as HTMLInputElement).blur();
            }
          }}
        />
        <span className="settings-k-suffix">{t("agent.contextSizeUnit")}</span>
      </div>
    </div>
  );
}

/**
 * Two cards after the provider list: the chat model (route plus its own effort
 * menu) and the enabled worker routes. A worker row carries its own reasoning
 * level; the list saves through `set_worker_models` and never rebuilds the
 * runtime.
 */
export function RoleModelsSection({
  payload,
  settings,
  onProvidersChange,
  onSettingsSaved,
}: {
  payload: ProvidersPayload;
  settings: SettingsView;
  onProvidersChange: (payload: ProvidersPayload) => void;
  onSettingsSaved: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [busy, setBusy] = useState<string | null>(null);
  const [effortBusy, setEffortBusy] = useState(false);
  const [addKey, setAddKey] = useState("");
  const [chatContextSaving, setChatContextSaving] = useState(false);
  const [workerContextSaving, setWorkerContextSaving] = useState(false);
  const chatContextK = settings.contextSizeK ?? DEFAULT_CONTEXT_SIZE_K;
  const workerContextK =
    settings.workerContextSizeK ?? settings.contextSizeK ?? DEFAULT_CONTEXT_SIZE_K;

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

  const modelIndex = useMemo(() => {
    const index = new Map<string, ProviderModel>();
    for (const group of groups) {
      for (const model of group.models) {
        index.set(`${group.provider.id}\u0000${model.id}`, model);
      }
    }
    return index;
  }, [groups]);

  const activeKey = payload.activeModel
    ? `${payload.activeProvider ?? ""}\u0000${payload.activeModel}`
    : "";
  const workers = payload.workerModels ?? [];
  const selectedWorkers = useMemo(() => new Set(workers.map(routeKey)), [workers]);
  const chat =
    payload.activeProvider && payload.activeModel
      ? routeKey({ provider: payload.activeProvider, model: payload.activeModel })
      : "";

  const availableGroups = useMemo(
    () =>
      groups
        .map((group) => ({
          provider: group.provider,
          models: group.models.filter(
            (model) =>
              !selectedWorkers.has(`${group.provider.id}\u0000${model.id}`),
          ),
        }))
        .filter((group) => group.models.length > 0),
    [groups, selectedWorkers],
  );

  const reasoning =
    payload.reasoning && payload.reasoning.efforts.length > 0
      ? payload.reasoning
      : null;

  const pickChat = async (key: string) => {
    if (!key || busy) return;
    const [provider, model] = key.split("\u0000");
    setBusy(key);
    try {
      const next = await transport.selectModel(provider, model);
      onProvidersChange(next);
    } catch (pickError) {
      toast.error((pickError as Error)?.message || String(pickError));
    } finally {
      setBusy(null);
    }
  };

  const saveWorkers = async (
    next: WorkerModelRef[],
    busyKey: string,
  ): Promise<boolean> => {
    if (busy) return false;
    setBusy(busyKey);
    try {
      const saved = await transport.setWorkerModels(next);
      onProvidersChange(saved);
      return true;
    } catch (saveError) {
      toast.error((saveError as Error)?.message || String(saveError));
      return false;
    } finally {
      setBusy(null);
    }
  };

  const addWorker = async () => {
    if (!addKey) return;
    const [provider, model] = addKey.split("\u0000");
    if (await saveWorkers([...workers, { provider, model }], "worker:add")) {
      setAddKey("");
    }
  };

  const removeWorker = (key: string) => {
    void saveWorkers(
      workers.filter((item) => routeKey(item) !== key),
      `worker:${key}`,
    );
  };

  const pickWorkerEffort = (key: string, level: string) => {
    const next = workers.map((item) =>
      routeKey(item) === key
        ? level
          ? { ...item, thinking: level }
          : { provider: item.provider, model: item.model }
        : item,
    );
    void saveWorkers(next, `effort:${key}`);
  };

  const saveContextSize = async (
    patch: { contextSizeK?: number; workerContextSizeK?: number },
    setSaving: (value: boolean) => void,
  ) => {
    setSaving(true);
    try {
      const saved = await transport.applySettings(patch);
      onSettingsSaved(saved);
    } catch (saveError) {
      toast.error((saveError as Error)?.message || String(saveError));
    } finally {
      setSaving(false);
    }
  };

  const pickEffort = async (value: string) => {
    if (effortBusy) return;
    setEffortBusy(true);
    try {
      const saved = await transport.applySettings(
        value ? { thinking: value } : { thinkingClear: true },
      );
      onSettingsSaved(saved);
      const refreshed = await transport.providers();
      onProvidersChange(refreshed);
    } catch (effortError) {
      toast.error((effortError as Error)?.message || String(effortError));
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
      {groups.length === 0 ? (
        <p className="settings-hint">{t("roleModels.empty")}</p>
      ) : (
        <>
          <div className="role-models-card">
            <div className="role-models-card-head">
              <h4 className="settings-row-title">{t("roleModels.chat")}</h4>
              <p className="settings-hint">{t("roleModels.chatHint")}</p>
            </div>
            <div className="role-models-chat-row">
              <select
                className="settings-select role-models-model"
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
                  className="settings-select role-models-effort"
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
            <ContextSizeField
              label={t("roleModels.chatContext")}
              hint={t("roleModels.chatContextHint")}
              value={chatContextK}
              saving={chatContextSaving}
              onCommit={(next) =>
                void saveContextSize({ contextSizeK: next }, setChatContextSaving)
              }
            />
          </div>

          <div className="role-models-card">
            <div className="role-models-card-head">
              <div className="role-models-worker-head">
                <h4 className="settings-row-title">{t("roleModels.worker")}</h4>
                {workers.length > 0 ? (
                  <span className="role-models-count">
                    {t("roleModels.selected", { count: workers.length })}
                  </span>
                ) : null}
              </div>
              <p className="settings-hint">{t("roleModels.workerHint")}</p>
            </div>

            <div className="role-models-add">
              <select
                className="settings-select role-models-model"
                aria-label={t("roleModels.addPlaceholder")}
                value={addKey}
                disabled={busy !== null || availableGroups.length === 0}
                onChange={(event) => setAddKey(event.target.value)}
              >
                <option value="">{t("roleModels.addPlaceholder")}</option>
                {availableGroups.map((group) => (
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
              <button
                type="button"
                className="role-models-add-button"
                disabled={!addKey || busy !== null}
                onClick={() => void addWorker()}
              >
                {t("roleModels.add")}
              </button>
            </div>

            {workers.length === 0 ? (
              <p className="settings-hint role-models-empty">{t("roleModels.none")}</p>
            ) : (
              <ul className="role-models-workers">
                {workers.map((entry) => {
                  const key = routeKey(entry);
                  const model = modelIndex.get(key);
                  const options = model
                    ? modelEffortOptions(entry.provider, model)
                    : [];
                  const name = model ? modelLabel(model) : entry.model;
                  return (
                    <li className="role-models-worker-row" key={key}>
                      <span className="role-models-worker-name" title={name}>
                        {name}
                        {key === chat ? (
                          <span className="role-models-tag">{t("roleModels.chat")}</span>
                        ) : null}
                      </span>
                      {options.length > 0 ? (
                        <select
                          className="settings-select role-models-effort"
                          aria-label={`${t("roleModels.effort")} · ${name}`}
                          title={t("roleModels.effort")}
                          value={entry.thinking ?? ""}
                          disabled={busy !== null}
                          onChange={(event) =>
                            pickWorkerEffort(key, event.target.value)
                          }
                        >
                          <option value="">{t("roleModels.effortDefault")}</option>
                          {options.map((option) => (
                            <option key={option.id} value={option.id}>
                              {option.name}
                            </option>
                          ))}
                        </select>
                      ) : null}
                      <button
                        type="button"
                        className="role-models-remove"
                        disabled={busy !== null}
                        onClick={() => removeWorker(key)}
                      >
                        {busy === `worker:${key}`
                          ? t("roleModels.saving")
                          : t("roleModels.remove")}
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
            <ContextSizeField
              label={t("roleModels.workerContext")}
              hint={t("roleModels.workerContextHint")}
              value={workerContextK}
              saving={workerContextSaving}
              onCommit={(next) =>
                void saveContextSize(
                  { workerContextSizeK: next },
                  setWorkerContextSaving,
                )
              }
            />
          </div>
        </>
      )}
    </section>
  );
}
