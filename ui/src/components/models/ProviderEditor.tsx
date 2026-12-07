import { useEffect, useId, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { ChevronRight, Eye, EyeOff, X } from "lucide-react";
import { transport } from "../../transport";
import type {
  EnvStatus,
  ProviderInput,
  ProviderModel,
  ProviderSource,
  ProviderView,
} from "../../types";
import type { CatalogProvider } from "./providerCatalog";
import {
  catalogCanResolveUrl,
  catalogDefaultBaseUrl,
  catalogModels,
  inheritsCatalogModels,
} from "./providerCatalog";

export interface ProviderDraft {
  id: string;
  displayName: string;
  baseUrl: string;
  apiKey: string;
  models: ProviderModel[];
  env: string[];
  baseUrlEnv: string[];
  /** `""` keeps the default policy (transient errors only). */
  retryMode: string;
  source: ProviderSource;
}

export function draftFromView(provider: ProviderView): ProviderDraft {
  return {
    id: provider.id,
    displayName: provider.displayName,
    baseUrl: provider.baseUrl,
    apiKey: "",
    models: provider.models.map((model) => ({ ...model })),
    env: [...(provider.env ?? [])],
    baseUrlEnv: [...(provider.baseUrlEnv ?? [])],
    retryMode: provider.retryMode ?? "",
    source: provider.source,
  };
}

/**
 * A catalog row is added with no models of its own: an empty list means the
 * route serves the installed catalog, so saving never copies that list into
 * storage.
 */
export function draftFromCatalog(catalog: CatalogProvider): ProviderDraft {
  return {
    id: catalog.id,
    displayName: catalog.displayName,
    // A catalog route's URL comes from the directory: the provider default or
    // the selected model's own endpoint. Leaving the field empty keeps the
    // snapshot authoritative instead of freezing today's URL into storage.
    baseUrl: "",
    apiKey: "",
    models: [],
    env: [...catalog.env],
    baseUrlEnv: [...catalog.baseUrlEnv],
    retryMode: "",
    source: "catalog",
  };
}

export function emptyCustomDraft(): ProviderDraft {
  return {
    id: "",
    displayName: "",
    baseUrl: "",
    apiKey: "",
    models: [],
    env: [],
    baseUrlEnv: [],
    retryMode: "",
    source: "custom",
  };
}

/** Mirrors the backend: an empty model list is valid. */
export function validateProviderDraft(
  draft: ProviderDraft,
  taken: string[] = [],
): string {
  const id = draft.id.trim();
  if (!id) return "提供商 ID 不能为空";
  if (!/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/.test(id)) {
    return "提供商 ID 只能是小写字母开头的 kebab-case";
  }
  if (taken.includes(id)) return "该提供商 ID 已存在";
  if (!draft.displayName.trim()) return "显示名不能为空";
  const baseUrl = draft.baseUrl.trim();
  // A custom route has no catalog default. A catalog entry may resolve its
  // endpoint from the provider default, an environment variable, or the model
  // that will be sent, so an empty URL is valid there.
  if (!baseUrl && draft.source === "custom") return "自定义模型 API 需要填写 API 地址";
  if (
    !baseUrl &&
    !draft.baseUrlEnv.some((name) => name.trim()) &&
    !catalogCanResolveUrl(draft.id, draft.models)
  ) {
    return "请先在设置中填写 API 地址";
  }
  if (baseUrl && !/^https?:\/\//i.test(baseUrl)) {
    return "API 地址需要以 http:// 或 https:// 开头";
  }
  return "";
}

/** Strip paste artifacts that would make `Authorization` unencodable. */
function sanitizeApiKey(raw: string): string {
  return raw
    .replace(/[\s\uFEFF]+/g, "")
    .replace(/^['"`]+|['"`]+$/g, "");
}

export function draftToInput(draft: ProviderDraft): ProviderInput {
  return {
    id: draft.id.trim(),
    displayName: draft.displayName.trim() || draft.id.trim(),
    baseUrl: draft.baseUrl.trim(),
    apiKey: sanitizeApiKey(draft.apiKey) || undefined,
    models: draft.models
      .filter((model) => model.id.trim())
      .map((model) => ({
        id: model.id.trim(),
        name: model.name.trim() || model.id.trim(),
      })),
    source: draft.source,
    env: draft.env,
    baseUrlEnv: draft.baseUrlEnv,
    retryMode: draft.retryMode || null,
  };
}

const RETRY_MODES: Array<{ value: string; label: string }> = [
  { value: "", label: "默认（仅临时错误）" },
  { value: "normal", label: "仅临时错误" },
  { value: "always", label: "所有错误" },
];

function errorText(error: unknown): string {
  return (error as Error)?.message || String(error);
}

/** A titled editor section whose heading folds the body, DSH style. */
function ProviderFold({
  title,
  open,
  onToggle,
  actions,
  notice,
  children,
}: {
  title: string;
  open: boolean;
  onToggle: (open: boolean) => void;
  actions?: ReactNode;
  notice?: ReactNode;
  children: ReactNode;
}) {
  const body = useId();
  return (
    <section className="provider-fold" aria-label={title}>
      <div className="provider-fold-head">
        <button
          type="button"
          className="provider-fold-toggle"
          aria-expanded={open}
          aria-controls={body}
          onClick={() => onToggle(!open)}
        >
          <ChevronRight
            size={13}
            strokeWidth={1.9}
            aria-hidden="true"
            className={`provider-fold-chevron${open ? " provider-fold-chevron-open" : ""}`}
          />
          <span>{title}</span>
        </button>
        {actions ? <span className="provider-fold-actions">{actions}</span> : null}
      </div>
      {notice}
      <div id={body} className="provider-fold-body" hidden={!open}>
        {children}
      </div>
    </section>
  );
}

/**
 * The shared API key / advanced settings / model catalog fields.
 *
 * Catalog rows and inline editors hide the identity fields; a custom API pays
 * for them because it declares its own route. Catalog routes store no model
 * list of their own unless the user edits one, so an empty list shows the
 * installed catalog and stays empty until a row is touched.
 */
export function ProviderForm({
  draft,
  onChange,
  hasSavedKey,
  lockId,
  showModels = true,
}: {
  draft: ProviderDraft;
  onChange: (draft: ProviderDraft) => void;
  hasSavedKey: boolean;
  lockId: boolean;
  /** The add card's catalog mode hides the catalog: empty means inherit. */
  showModels?: boolean;
}) {
  const [envStatus, setEnvStatus] = useState<EnvStatus | null>(null);
  const [fetching, setFetching] = useState(false);
  const [fetchError, setFetchError] = useState("");
  const [candidates, setCandidates] = useState<ProviderModel[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [query, setQuery] = useState("");
  const [keyRevealed, setKeyRevealed] = useState(false);
  const [customOpen, setCustomOpen] = useState(draft.source === "custom");
  const [modelsOpen, setModelsOpen] = useState(true);

  const envKey = draft.env.join("|");
  const inherited = inheritsCatalogModels(draft);
  const inheritedModels = useMemo(
    () => (inherited ? catalogModels(draft.id) : []),
    [inherited, draft.id],
  );
  const shownModels = inherited ? inheritedModels : draft.models;

  useEffect(() => {
    let active = true;
    if (!envKey) {
      setEnvStatus({});
      return () => {
        active = false;
      };
    }
    setEnvStatus(null);
    transport
      .envStatus(draft.env)
      .then((status) => {
        if (active) setEnvStatus(status);
      })
      .catch(() => {
        if (active) setEnvStatus(null);
      });
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [envKey]);

  // A different catalog row must not inherit the previous row's popup.
  useEffect(() => {
    setCandidates(null);
    setPicked(new Set());
    setQuery("");
    setFetchError("");
    setKeyRevealed(false);
  }, [draft.id]);

  const update = (patch: Partial<ProviderDraft>) =>
    onChange({ ...draft, ...patch });

  const updateModel = (index: number, patch: Partial<ProviderModel>) => {
    // Editing an inherited row materializes the catalog list in the draft;
    // that is the user customizing the route, not a save-time copy.
    const models = shownModels.map((model, position) =>
      position === index ? { ...model, ...patch } : model,
    );
    onChange({ ...draft, models });
  };

  const removeModel = (index: number) => {
    onChange({
      ...draft,
      models: shownModels.filter((_, position) => position !== index),
    });
  };

  const detected = draft.env.find((name) => envStatus?.[name]);
  const missing =
    envStatus !== null &&
    draft.env.length > 0 &&
    draft.env.every((name) => envStatus[name] === false);
  const keyHint = draft.env[0];

  const openCandidates = (found: ProviderModel[]) => {
    const unique = [...new Map(found.map((model) => [model.id, model])).values()];
    if (unique.length === 0) {
      setFetchError("该提供商没有列出任何模型，请手动添加。");
      return;
    }
    // An inherited catalog is not a configured list: DSH checks every
    // candidate. A customized list starts from the ids it already names.
    const existing = new Set(
      (inherited ? [] : shownModels).map((model) => model.id.trim()).filter(Boolean),
    );
    setPicked(
      existing.size === 0
        ? new Set(unique.map((model) => model.id))
        : new Set(unique.filter((model) => existing.has(model.id)).map((model) => model.id)),
    );
    setQuery("");
    setModelsOpen(true);
    setCandidates(unique);
  };

  const fetchModels = async () => {
    const baseUrl = draft.baseUrl.trim();
    if (!baseUrl) {
      // A catalog route answers from its installed catalog without network I/O.
      if (draft.source === "custom") {
        setFetchError("请先填写 API 地址，再获取。");
        return;
      }
      const local = catalogModels(draft.id);
      if (local.length === 0) {
        setFetchError("内置目录没有为这个提供商提供模型，请手动添加。");
        return;
      }
      setFetchError("");
      openCandidates(local);
      return;
    }
    setFetching(true);
    setFetchError("");
    try {
      const found = await transport.listRemoteModels({
        baseUrl,
        apiKey: draft.apiKey.trim() || undefined,
        providerId: draft.id.trim() || undefined,
      });
      openCandidates(found);
    } catch (error) {
      setFetchError(errorText(error));
    } finally {
      setFetching(false);
    }
  };

  const closeCandidates = () => {
    setCandidates(null);
    setPicked(new Set());
    setQuery("");
  };

  const listed = useMemo(() => {
    if (!candidates) return [];
    const needle = query.trim().toLowerCase();
    if (!needle) return candidates;
    return candidates.filter(
      (model) =>
        model.id.toLowerCase().includes(needle) ||
        model.name.toLowerCase().includes(needle),
    );
  }, [candidates, query]);

  const allListedPicked =
    listed.length > 0 && listed.every((model) => picked.has(model.id));

  const toggleCandidate = (id: string) => {
    setPicked((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  };

  const toggleListed = () => {
    setPicked((current) => {
      const next = new Set(current);
      for (const model of listed) {
        if (allListedPicked) next.delete(model.id);
        else next.add(model.id);
      }
      return next;
    });
  };

  const adoptedModels = useMemo(() => {
    if (!candidates) return null;
    const listedIds = new Set(candidates.map((model) => model.id));
    const configured = inherited ? [] : shownModels;
    // Rows the provider did not mention stay: they may be hand-typed ids.
    const kept = configured.filter(
      (model) => model.id.trim() && !listedIds.has(model.id.trim()),
    );
    const existingNames = new Map(
      configured.map((model) => [model.id.trim(), model.name.trim()]),
    );
    const added = candidates
      .filter((model) => picked.has(model.id))
      .map((model) => ({
        id: model.id,
        name: existingNames.get(model.id) || model.name.trim() || model.id,
      }));
    return [...kept, ...added];
  }, [candidates, picked, shownModels, inherited]);

  const adoptCandidates = () => {
    if (!adoptedModels || adoptedModels.length === 0) return;
    update({ models: adoptedModels });
    closeCandidates();
  };

  const customNeedsUrl =
    draft.source === "custom" && !draft.baseUrl.trim();
  const defaultBaseUrl =
    draft.source === "custom" ? "" : catalogDefaultBaseUrl(draft.id);
  const fetchDisabled = fetching || customNeedsUrl;

  return (
    <div className="provider-form">
      {lockId ? null : (
        <>
          <label className="settings-field">
            <span>Provider ID</span>
            <input
              value={draft.id}
              placeholder="my-provider"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => update({ id: event.target.value })}
            />
          </label>
          <label className="settings-field">
            <span>显示名称</span>
            <input
              value={draft.displayName}
              placeholder="我的模型提供商"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => update({ displayName: event.target.value })}
            />
          </label>
          <label className="settings-field">
            <span>API 协议</span>
            <select
              value="openai-completions"
              disabled
              title="当前版本只支持 OpenAI Completions"
            >
              <option value="openai-completions">OpenAI Chat Completions</option>
            </select>
          </label>
        </>
      )}

      <div className="settings-field">
        <span className="provider-field-label">
          API 密钥
          <button
            type="button"
            className="provider-help"
            aria-label="认证说明"
            title={
              draft.env.length > 0
                ? `优先使用已保存的凭据。环境后备按以下顺序：${draft.env.join(" / ")}。`
                : "优先使用已保存的凭据；该提供商没有环境变量后备。"
            }
          >
            ?
          </button>
        </span>
        <div className="provider-key-field">
          <input
            type={keyRevealed ? "text" : "password"}
            value={draft.apiKey}
            placeholder={
              hasSavedKey
                ? "已保存（留空保持不变）"
                : keyHint
                  ? `留空使用环境认证（${keyHint}）`
                  : "输入 API 密钥"
            }
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => update({ apiKey: event.target.value })}
          />
          {draft.apiKey.trim() ? (
            <button
              type="button"
              className="provider-key-toggle"
              aria-label={keyRevealed ? "隐藏 API 密钥" : "显示 API 密钥"}
              aria-pressed={keyRevealed}
              title={keyRevealed ? "隐藏 API 密钥" : "显示 API 密钥"}
              onClick={() => setKeyRevealed((value) => !value)}
            >
              {keyRevealed ? (
                <EyeOff size={14} strokeWidth={1.7} aria-hidden="true" />
              ) : (
                <Eye size={14} strokeWidth={1.7} aria-hidden="true" />
              )}
            </button>
          ) : null}
        </div>
        {draft.apiKey.trim() || hasSavedKey ? null : draft.env.length === 0 ? null : detected ? (
          <p className="provider-env provider-env-ok">
            已检测到环境变量（{detected}）
          </p>
        ) : missing ? (
          <p className="provider-env provider-env-missing">
            未检测到环境变量。请填写 API 密钥，或设置环境变量 {keyHint}。
          </p>
        ) : null}
      </div>

      <ProviderFold
        title="自定义设置"
        open={customOpen}
        onToggle={setCustomOpen}
      >
        <label className="settings-field">
          <span>API 地址</span>
          <input
            value={draft.baseUrl}
            placeholder={
              draft.source === "custom"
                ? "https://gateway.example/v1"
                : defaultBaseUrl || "由提供方配置地址"
            }
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => update({ baseUrl: event.target.value })}
          />
          {draft.source !== "custom" && defaultBaseUrl ? (
            <span className="provider-field-hint">
              留空使用目录默认地址：{defaultBaseUrl}
            </span>
          ) : null}
          {draft.source !== "custom" &&
          !defaultBaseUrl &&
          catalogCanResolveUrl(draft.id, draft.models) ? (
            <span className="provider-field-hint">
              留空使用目录中各模型的地址
            </span>
          ) : null}
          {draft.baseUrlEnv.length > 0 ? (
            <span className="provider-field-hint">
              提供方地址配置：{draft.baseUrlEnv.join(", ")}
            </span>
          ) : null}
        </label>
        <label className="settings-field">
          <span>重试策略</span>
          <select
            value={draft.retryMode}
            onChange={(event) => update({ retryMode: event.target.value })}
          >
            {RETRY_MODES.map((mode) => (
              <option key={mode.value} value={mode.value}>
                {mode.label}
              </option>
            ))}
          </select>
          {draft.retryMode === "always" ? (
            <span className="provider-field-hint">
              失败的请求会持续重试，直到成功或本轮被停止。
            </span>
          ) : null}
        </label>
      </ProviderFold>

      {showModels ? (
        <div className="provider-models">
          <ProviderFold
            title="模型目录"
            open={modelsOpen}
            onToggle={setModelsOpen}
            actions={
              <button
                type="button"
                className="provider-fetch"
                disabled={fetchDisabled}
                title={
                  customNeedsUrl
                    ? "请先填写 API 地址，再获取。"
                    : draft.baseUrl.trim()
                      ? undefined
                      : "使用内置目录的模型列表。"
                }
                onClick={() => void fetchModels()}
              >
                {fetching ? "正在询问提供商…" : "获取可用模型"}
              </button>
            }
            notice={
              fetchError ? (
                <p className="provider-fetch-error">{fetchError}</p>
              ) : customNeedsUrl ? (
                <p className="provider-field-hint">
                  请先填写 API 地址，再获取。
                </p>
              ) : null
            }
          >
            {inherited ? (
              <p className="provider-models-note">
                {shownModels.length > 0
                  ? "正在使用内置目录的全部模型；挑选或添加模型后，只提供列表中的模型。"
                  : "内置目录没有为这个提供商提供模型；获取或手动添加后，选择器才会列出模型。"}
              </p>
            ) : null}

            {!inherited && shownModels.length > 0 ? (
              <div className="model-list">
                {shownModels.map((model, index) => (
                  <div className="model-row" key={index}>
                    <input
                      value={model.id}
                      placeholder="模型 ID"
                      aria-label="模型 ID"
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) =>
                        updateModel(index, { id: event.target.value })
                      }
                    />
                    <input
                      value={model.name}
                      placeholder="显示名（可选）"
                      aria-label="模型显示名"
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) =>
                        updateModel(index, { name: event.target.value })
                      }
                    />
                    <button
                      type="button"
                      className="model-remove"
                      aria-label="移除模型"
                      title="移除模型"
                      onClick={() => removeModel(index)}
                    >
                      <X size={13} strokeWidth={1.9} aria-hidden="true" />
                    </button>
                  </div>
                ))}
              </div>
            ) : inherited ? null : (
              <div className="provider-models-empty">
                还没有模型；添加或获取后，选择器会列出它们。
              </div>
            )}

            <button
              type="button"
              className="model-add"
              onClick={() =>
                onChange({
                  ...draft,
                  // Adding a row while inheriting starts a custom list; the
                  // catalog is no longer the whole offer.
                  models: inherited
                    ? [{ id: "", name: "" }]
                    : [...draft.models, { id: "", name: "" }],
                })
              }
            >
              + 添加模型
            </button>

            {candidates ? (
              <div
                className="provider-fetch-pop"
                role="dialog"
                aria-label="选择模型"
              >
                <div className="provider-fetch-head">
                  <span>选择模型</span>
                  <button
                    type="button"
                    className="provider-fetch-close"
                    aria-label="关闭"
                    title="关闭"
                    onClick={closeCandidates}
                  >
                    <X size={13} strokeWidth={1.9} aria-hidden="true" />
                  </button>
                </div>
                <p className="provider-fetch-desc">
                  以下是可用模型，勾选的模型即为模型列表。
                </p>
                <div className="provider-fetch-toolbar">
                  <input
                    type="search"
                    value={query}
                    placeholder="搜索模型"
                    aria-label="搜索模型"
                    onChange={(event) => setQuery(event.target.value)}
                  />
                  <button
                    type="button"
                    className="provider-fetch-toggle"
                    disabled={listed.length === 0}
                    onClick={toggleListed}
                  >
                    {allListedPicked ? "取消全选" : "全选"}
                  </button>
                </div>
                {listed.length === 0 ? (
                  <p className="provider-fetch-empty">没有匹配的模型。</p>
                ) : (
                  <ul className="provider-fetch-list">
                    {listed.map((model) => (
                      <li key={model.id}>
                        <label>
                          <input
                            type="checkbox"
                            checked={picked.has(model.id)}
                            onChange={() => toggleCandidate(model.id)}
                          />
                          <span title={model.name}>{model.id}</span>
                        </label>
                      </li>
                    ))}
                  </ul>
                )}
                <div className="provider-fetch-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    onClick={closeCandidates}
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    className="settings-save"
                    disabled={!adoptedModels || adoptedModels.length === 0}
                    title={
                      adoptedModels && adoptedModels.length === 0
                        ? "至少保留一个模型。"
                        : undefined
                    }
                    onClick={adoptCandidates}
                  >
                    更新列表
                  </button>
                </div>
              </div>
            ) : null}
          </ProviderFold>
        </div>
      ) : null}
    </div>
  );
}

/** The inline editor that replaces a provider row. */
export function ProviderEditor({
  provider,
  busy,
  error,
  onCancel,
  onSave,
}: {
  provider: ProviderView;
  busy: boolean;
  error: string;
  onCancel: () => void;
  onSave: (input: ProviderInput) => Promise<void> | void;
}) {
  const [draft, setDraft] = useState<ProviderDraft>(() =>
    draftFromView(provider),
  );
  const [localError, setLocalError] = useState("");

  const submit = () => {
    const message = validateProviderDraft(draft);
    if (message) {
      setLocalError(message);
      return;
    }
    setLocalError("");
    void onSave(draftToInput(draft));
  };

  return (
    <div className="provider-editor">
      <div className="provider-editor-head">
        <span className="provider-editor-title">编辑 {provider.displayName}</span>
        <span className="provider-editor-route">{provider.id}</span>
      </div>
      <ProviderForm
        draft={draft}
        onChange={setDraft}
        hasSavedKey={provider.hasApiKey}
        lockId
      />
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
          disabled={busy}
          onClick={submit}
        >
          {busy ? "保存中…" : "保存"}
        </button>
      </div>
    </div>
  );
}
