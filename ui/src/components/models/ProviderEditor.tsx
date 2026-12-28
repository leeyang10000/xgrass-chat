import { useEffect, useId, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { ChevronRight, Eye, EyeOff, X } from "lucide-react";
import { transport } from "../../transport";
import { useLocale } from "../../lib/locale";
import { translate } from "../../locale/translate";
import type { Translator } from "../../locale/translate";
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
  catalogFetchesRemote,
  catalogModel,
  catalogModels,
  inheritsCatalogModels,
} from "./providerCatalog";
import {
  DEFAULT_CONTEXT_WINDOW,
  adoptModelWindow,
  formatTokenWindow,
} from "./contextWindow";
import {
  INITIAL_REASONING_LEVELS,
  THINKING_LEVELS,
  acceptedValue,
  catalogReasoningEntries,
  defaultValue,
  isReasoningDisabled,
  levelsOnlyApi,
  outsideLevels,
  readEntries,
  validateReasoningEfforts,
  type ReasoningEntries,
} from "./reasoningEfforts";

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

const defaultTranslator: Translator = (key, vars) => translate("zh", key, vars);

/** Mirrors the backend: an empty model list is valid. */
export function validateProviderDraft(
  draft: ProviderDraft,
  taken: string[] = [],
  t: Translator = defaultTranslator,
): string {
  const id = draft.id.trim();
  if (!id) return t("provider.validation.idRequired");
  if (!/^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/.test(id)) {
    return t("provider.validation.idFormat");
  }
  if (taken.includes(id)) return t("provider.validation.idTaken");
  if (!draft.displayName.trim()) return t("provider.validation.nameRequired");
  const baseUrl = draft.baseUrl.trim();
  // A custom route has no catalog default. A catalog entry may resolve its
  // endpoint from the provider default, an environment variable, or the model
  // that will be sent, so an empty URL is valid there.
  if (!baseUrl && draft.source === "custom") return t("provider.validation.urlRequired");
  if (
    !baseUrl &&
    !draft.baseUrlEnv.some((name) => name.trim()) &&
    !catalogCanResolveUrl(draft.id, draft.models)
  ) {
    return t("provider.validation.urlMissing");
  }
  if (baseUrl && !/^https?:\/\//i.test(baseUrl)) {
    return t("provider.validation.urlScheme");
  }
  for (const model of draft.models) {
    if (!model.id.trim()) continue;
    const message = validateReasoningEfforts(
      model,
      modelApi(draft.id, model.id),
      t,
    );
    if (message) return message;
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
        ...(model.reasoningEfforts === undefined
          ? {}
          : { reasoningEfforts: model.reasoningEfforts }),
        ...(model.contextWindow === undefined
          ? {}
          : { contextWindow: model.contextWindow }),
        ...(model.detectedContextWindow === undefined
          ? {}
          : { detectedContextWindow: model.detectedContextWindow }),
      })),
    source: draft.source,
    env: draft.env,
    baseUrlEnv: draft.baseUrlEnv,
    retryMode: draft.retryMode || null,
  };
}

/** The protocol of one model row, defaulting to the custom route's. */
function modelApi(providerId: string, modelId: string): string {
  return catalogModel(providerId, modelId.trim())?.api ?? "openai-completions";
}

const RETRY_MODES: Array<{ value: string; labelKey: string }> = [
  { value: "", labelKey: "provider.retry.default" },
  { value: "normal", labelKey: "provider.retry.normal" },
  { value: "always", labelKey: "provider.retry.always" },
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
 * Edit one model's `reasoningEfforts`: a switch, then one row per level pairing
 * the picker id with the wire value sent for it. Off may leave its value empty.
 *
 * A catalog model starts with its built-in DSH levels shown and the switch on,
 * without storing an override. Switching off writes `false`; switching on
 * again clears the override so the catalog applies. Editing a built-in row
 * materializes it as a stored dict.
 */
function ModelReasoningField({
  providerId,
  model,
  position,
  levelsOnly,
  disabled,
  onChange,
}: {
  providerId: string;
  model: ProviderModel;
  /** One-based row position for accessible names. */
  position: number;
  levelsOnly: boolean;
  disabled: boolean;
  onChange: (model: ProviderModel) => void;
}) {
  const { t } = useLocale();
  const stored = readEntries(model.reasoningEfforts);
  const catalogEntries = catalogReasoningEntries(providerId, model.id);
  // Absent means inherit: the catalog map is already in force, so the switch
  // reads on without a stored override. `false` stays a real disable.
  const inheritsCatalog =
    stored === undefined &&
    !isReasoningDisabled(model.reasoningEfforts) &&
    catalogEntries !== undefined;
  const entries = stored ?? (inheritsCatalog ? catalogEntries : undefined);
  const [typing, setTyping] = useState<{ level: string; text: string } | undefined>(
    undefined,
  );
  const label = `${t("provider.reasoning")} ${String(position)}`;
  const used = entries?.map(([level]) => level) ?? [];

  const write = (next: ReasoningEntries | false | undefined) => {
    if (next === false) {
      onChange({ ...model, reasoningEfforts: false });
      return;
    }
    if (next === undefined) {
      // Explicit undefined, not a deleted key: updateModel spreads the patch
      // onto the row, so a missing key would keep a stored override.
      onChange({ ...model, reasoningEfforts: undefined });
      return;
    }
    onChange({ ...model, reasoningEfforts: Object.fromEntries(next) });
  };

  const replaceAt = (
    current: ReasoningEntries,
    index: number,
    entry: [string, string | null],
  ): ReasoningEntries =>
    current.map((existing, at) => (at === index ? entry : existing));

  const changeLevel = (
    current: ReasoningEntries,
    index: number,
    from: string,
    wire: unknown,
    to: string,
  ) => {
    // A custom spelling carries between two thinking levels; crossing to or
    // from Off resets, and a levels-only protocol sends each level by name.
    const carried =
      !levelsOnly &&
      typeof wire === "string" &&
      wire.length > 0 &&
      wire !== from &&
      from !== "off" &&
      to !== "off";
    write(replaceAt(current, index, [to, carried ? (wire as string) : defaultValue(to)]));
  };

  const addLevel = (current: ReasoningEntries) => {
    const highest = Math.max(
      -1,
      ...used.map((level) => THINKING_LEVELS.indexOf(level as (typeof THINKING_LEVELS)[number])),
    );
    const level =
      THINKING_LEVELS.find(
        (candidate, index) => index > highest && !used.includes(candidate),
      ) ?? THINKING_LEVELS.find((candidate) => !used.includes(candidate));
    if (level === undefined) return;
    write([...current, [level, defaultValue(level)]]);
  };

  const editValue = (
    current: ReasoningEntries,
    index: number,
    level: string,
    text: string,
  ) => {
    setTyping({ level, text });
    const trimmed = text.trim();
    write(
      replaceAt(current, index, [
        level,
        trimmed.length === 0 ? defaultValue(level) : trimmed,
      ]),
    );
  };

  const leaveValue = (
    current: ReasoningEntries,
    index: number,
    level: string,
    wire: unknown,
  ) => {
    setTyping(undefined);
    // Leaving a field whose stored value the backend refuses repairs it.
    if (!acceptedValue(level, wire)) {
      write(replaceAt(current, index, [level, defaultValue(level)]));
    }
  };

  const choicesFor = (level: string): readonly string[] => [
    ...(THINKING_LEVELS.includes(level as (typeof THINKING_LEVELS)[number]) ? [] : [level]),
    ...THINKING_LEVELS.filter(
      (choice) => choice === level || !used.includes(choice),
    ),
  ];
  const initialEntries = INITIAL_REASONING_LEVELS.filter((level) =>
    THINKING_LEVELS.includes(level as (typeof THINKING_LEVELS)[number]),
  ).map((level) => [level, defaultValue(level)] as [string, string | null]);

  const refused =
    stored?.some(([level, wire]) => !acceptedValue(level, wire)) === true;
  const missingLevel =
    stored !== undefined && !stored.some(([level]) => level !== "off");
  const outside =
    levelsOnly &&
    stored?.some(([level, wire]) => outsideLevels(level, wire)) === true;

  return (
    <div className="model-reasoning" role="group" aria-label={label}>
      <div className="model-reasoning-head">
        <span className="model-reasoning-label">
          {t("provider.reasoning")}
          <button
            type="button"
            className="provider-help"
            aria-label={t("provider.reasoningHelp")}
            title={t("provider.reasoningHelpText")}
          >
            ?
          </button>
        </span>
        <label className="model-reasoning-switch">
          <input
            type="checkbox"
            checked={entries !== undefined}
            aria-label={label}
            disabled={disabled}
            onChange={(event) => {
              if (event.target.checked) {
                // Catalog reasoning is inherited by absence, so clearing an
                // override restores the built-in map instead of freezing it.
                write(catalogEntries === undefined ? initialEntries : undefined);
              } else {
                // A catalog-backable model is really disabled; a custom row
                // only drops its declaration.
                write(catalogEntries === undefined ? undefined : false);
              }
            }}
          />
        </label>
      </div>
      {entries === undefined ? null : (
        <>
          {entries.length > 0 ? (
            <div className="model-reasoning-row model-reasoning-header" aria-hidden="true">
              <span>{t("provider.reasoningLevel")}</span>
              <span>{t("provider.reasoningValue")}</span>
              <span />
            </div>
          ) : null}
          {entries.map(([level, wire], index) => (
            <div className="model-reasoning-row" key={index}>
              <select
                value={level}
                aria-label={`${t("provider.reasoningLevel")} ${String(index + 1)}`}
                disabled={disabled}
                onChange={(event) => {
                  changeLevel(entries, index, level, wire, event.target.value);
                }}
              >
                {choicesFor(level).map((choice) => (
                  <option key={choice} value={choice}>
                    {choice}
                  </option>
                ))}
              </select>
              <input
                type="text"
                value={
                  typing?.level === level
                    ? typing.text
                    : typeof wire === "string"
                      ? wire
                      : ""
                }
                placeholder={
                  level === "off"
                    ? t("provider.reasoningOffPlaceholder")
                    : level
                }
                aria-label={`${level} ${t("provider.reasoningValue")}`}
                aria-invalid={!acceptedValue(level, wire)}
                disabled={disabled || level === "off" || levelsOnly}
                onChange={(event) => {
                  editValue(entries, index, level, event.target.value);
                }}
                onBlur={() => {
                  leaveValue(entries, index, level, wire);
                }}
              />
              <button
                type="button"
                className="model-remove"
                aria-label={`${t("provider.reasoningRemove")} ${level}`}
                title={t("provider.reasoningRemove")}
                disabled={disabled}
                onClick={() => {
                  write(entries.filter((_entry, at) => at !== index));
                }}
              >
                <X size={13} strokeWidth={1.9} aria-hidden="true" />
              </button>
            </div>
          ))}
          {outside ? (
            <p className="provider-fetch-error">{t("provider.reasoningLevelsOnly")}</p>
          ) : refused ? (
            <p className="provider-fetch-error">{t("provider.reasoningValueRequired")}</p>
          ) : missingLevel ? (
            <p className="provider-fetch-error">{t("provider.reasoningNeedsLevel")}</p>
          ) : null}
          {inheritsCatalog ? (
            <p className="provider-field-hint">
              {t("provider.reasoningCatalog")}
            </p>
          ) : null}
          <button
            type="button"
            className="model-add"
            disabled={
              disabled ||
              THINKING_LEVELS.every((level) => used.includes(level))
            }
            onClick={() => {
              addLevel(entries);
            }}
          >
            {t("provider.reasoningAdd")}
          </button>
        </>
      )}
    </div>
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
  const { t } = useLocale();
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
      setFetchError(t("provider.noModelsListed"));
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
    if (!baseUrl && !catalogFetchesRemote(draft.id)) {
      // A catalog route answers from its installed catalog without network I/O.
      if (draft.source === "custom") {
        setFetchError(t("provider.fetchBeforeUrl"));
        return;
      }
      const local = catalogModels(draft.id);
      if (local.length === 0) {
        setFetchError(t("provider.catalogNoModels"));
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
    const existing = new Map(
      configured.map((model) => [model.id.trim(), model]),
    );
    const added = candidates
      .filter((model) => picked.has(model.id))
      .map((model) => {
        const prior = existing.get(model.id);
        return {
          id: model.id,
          name: existingNames.get(model.id) || model.name.trim() || model.id,
          ...adoptModelWindow(prior, model),
          ...(prior?.reasoningEfforts === undefined
            ? {}
            : { reasoningEfforts: prior.reasoningEfforts }),
        };
      });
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
            <span>{t("provider.displayName")}</span>
            <input
              value={draft.displayName}
              placeholder={t("provider.displayNamePlaceholder")}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => update({ displayName: event.target.value })}
            />
          </label>
          <label className="settings-field">
            <span>{t("provider.protocol")}</span>
            <select
              value="openai-completions"
              disabled
              title={t("provider.protocolTitle")}
            >
              <option value="openai-completions">OpenAI Chat Completions</option>
            </select>
          </label>
        </>
      )}

      <div className="settings-field">
        <span className="provider-field-label">
          {t("provider.apiKey")}
          <button
            type="button"
            className="provider-help"
            aria-label={t("provider.authHelp")}
            title={
              draft.env.length > 0
                ? t("provider.authHintEnv", { names: draft.env.join(" / ") })
                : t("provider.authHintNoEnv")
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
                ? t("provider.keySaved")
                : keyHint
                  ? t("provider.keyUseEnv", { name: keyHint })
                  : t("provider.keyPlaceholder")
            }
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => update({ apiKey: event.target.value })}
          />
          {draft.apiKey.trim() ? (
            <button
              type="button"
              className="provider-key-toggle"
              aria-label={keyRevealed ? t("provider.hideKey") : t("provider.showKey")}
              aria-pressed={keyRevealed}
              title={keyRevealed ? t("provider.hideKey") : t("provider.showKey")}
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
            {t("provider.envDetected", { name: detected })}
          </p>
        ) : missing ? (
          <p className="provider-env provider-env-missing">
            {t("provider.envMissing", { name: keyHint })}
          </p>
        ) : null}
      </div>

      <ProviderFold
        title={t("provider.custom")}
        open={customOpen}
        onToggle={setCustomOpen}
      >
        <label className="settings-field">
          <span>{t("provider.baseUrl")}</span>
          <input
            value={draft.baseUrl}
            placeholder={
              draft.source === "custom"
                ? "https://gateway.example/v1"
                : defaultBaseUrl || t("provider.baseUrlPlaceholder")
            }
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => update({ baseUrl: event.target.value })}
          />
          {draft.source !== "custom" && defaultBaseUrl ? (
            <span className="provider-field-hint">
              {t("provider.baseUrlDefault", { url: defaultBaseUrl })}
            </span>
          ) : null}
          {draft.source !== "custom" &&
          !defaultBaseUrl &&
          catalogCanResolveUrl(draft.id, draft.models) ? (
            <span className="provider-field-hint">{t("provider.baseUrlPerModel")}</span>
          ) : null}
          {draft.baseUrlEnv.length > 0 ? (
            <span className="provider-field-hint">
              {t("provider.baseUrlEnv", { names: draft.baseUrlEnv.join(", ") })}
            </span>
          ) : null}
        </label>
        <label className="settings-field">
          <span>{t("provider.retry")}</span>
          <select
            value={draft.retryMode}
            onChange={(event) => update({ retryMode: event.target.value })}
          >
            {RETRY_MODES.map((mode) => (
              <option key={mode.value} value={mode.value}>
                {t(mode.labelKey)}
              </option>
            ))}
          </select>
          {draft.retryMode === "always" ? (
            <span className="provider-field-hint">{t("provider.retryAlwaysHint")}</span>
          ) : null}
        </label>
      </ProviderFold>

      {showModels ? (
        <div className="provider-models">
          <ProviderFold
            title={t("provider.models")}
            open={modelsOpen}
            onToggle={setModelsOpen}
            actions={
              <button
                type="button"
                className="provider-fetch"
                disabled={fetchDisabled}
                title={
                  customNeedsUrl
                    ? t("provider.fetchBeforeUrl")
                    : draft.baseUrl.trim() || catalogFetchesRemote(draft.id)
                      ? undefined
                      : t("provider.fetchUseCatalog")
                }
                onClick={() => void fetchModels()}
              >
                {fetching ? t("provider.fetching") : t("provider.fetch")}
              </button>
            }
            notice={
              fetchError ? (
                <p className="provider-fetch-error">{fetchError}</p>
              ) : customNeedsUrl ? (
                <p className="provider-field-hint">{t("provider.fetchBeforeUrl")}</p>
              ) : null
            }
          >
            {inherited ? (
              <p className="provider-models-note">
                {shownModels.length > 0
                  ? t("provider.inheritAll")
                  : t("provider.inheritEmpty")}
              </p>
            ) : null}

            {!inherited && shownModels.length > 0 ? (
              <div className="model-list">
                {shownModels.map((model, index) => {
                  const api = modelApi(draft.id, model.id);
                  const catalogWindow = catalogModel(draft.id, model.id)?.contextWindow;
                  return (
                    <div className="model-entry" key={index}>
                      <div className="model-row">
                        <input
                          value={model.id}
                          placeholder={t("provider.modelId")}
                          aria-label={t("provider.modelId")}
                          autoComplete="off"
                          spellCheck={false}
                          onChange={(event) =>
                            updateModel(index, { id: event.target.value })
                          }
                        />
                        <input
                          value={model.name}
                          placeholder={t("provider.modelName")}
                          aria-label={t("provider.modelNameAria")}
                          autoComplete="off"
                          spellCheck={false}
                          onChange={(event) =>
                            updateModel(index, { name: event.target.value })
                          }
                        />
                        <input
                          className="model-context"
                          type="number"
                          inputMode="numeric"
                          min={1}
                          step={1}
                          value={model.contextWindow ?? ""}
                          placeholder={String(
                            catalogWindow ?? DEFAULT_CONTEXT_WINDOW,
                          )}
                          aria-label={t("provider.contextWindow")}
                          title={t("provider.contextWindowHelp")}
                          onChange={(event) => {
                            const text = event.target.value.trim();
                            const next = Number(text);
                            updateModel(index, {
                              contextWindow:
                                text && Number.isFinite(next) && next > 0
                                  ? Math.round(next)
                                  : undefined,
                            });
                          }}
                        />
                        <button
                          type="button"
                          className="model-remove"
                          aria-label={t("provider.removeModel")}
                          title={t("provider.removeModel")}
                          onClick={() => removeModel(index)}
                        >
                          <X size={13} strokeWidth={1.9} aria-hidden="true" />
                        </button>
                      </div>
                      <span className="provider-field-hint model-context-hint">
                        {model.detectedContextWindow !== undefined
                          ? t("provider.contextWindowDetected", {
                              value:
                                model.detectedContextWindow.toLocaleString(
                                  "en-US",
                                ),
                            })
                          : catalogWindow !== undefined
                            ? t("provider.contextWindowCatalog", {
                                value: catalogWindow.toLocaleString("en-US"),
                              })
                            : t("provider.contextWindowUnknown")}
                      </span>
                      <ModelReasoningField
                        providerId={draft.id}
                        model={model}
                        position={index + 1}
                        levelsOnly={levelsOnlyApi(api)}
                        disabled={false}
                        onChange={(next) => updateModel(index, next)}
                      />
                    </div>
                  );
                })}
              </div>
            ) : inherited ? null : (
              <div className="provider-models-empty">{t("provider.modelsEmpty")}</div>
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
              {t("provider.addModel")}
            </button>

            {candidates ? (
              <div
                className="provider-fetch-pop"
                role="dialog"
                aria-label={t("provider.chooseModels")}
              >
                <div className="provider-fetch-head">
                  <span>{t("provider.chooseModels")}</span>
                  <button
                    type="button"
                    className="provider-fetch-close"
                    aria-label={t("common.close")}
                    title={t("common.close")}
                    onClick={closeCandidates}
                  >
                    <X size={13} strokeWidth={1.9} aria-hidden="true" />
                  </button>
                </div>
                <p className="provider-fetch-desc">{t("provider.fetchDesc")}</p>
                <div className="provider-fetch-toolbar">
                  <input
                    type="search"
                    value={query}
                    placeholder={t("provider.searchModel")}
                    aria-label={t("provider.searchModel")}
                    onChange={(event) => setQuery(event.target.value)}
                  />
                  <button
                    type="button"
                    className="provider-fetch-toggle"
                    disabled={listed.length === 0}
                    onClick={toggleListed}
                  >
                    {allListedPicked ? t("provider.deselectAll") : t("provider.selectAll")}
                  </button>
                </div>
                {listed.length === 0 ? (
                  <p className="provider-fetch-empty">{t("provider.noMatch")}</p>
                ) : (
                  <ul className="provider-fetch-list">
                    {listed.map((model) => {
                      const window =
                        model.detectedContextWindow ?? model.contextWindow;
                      return (
                        <li key={model.id}>
                          <label>
                            <input
                              type="checkbox"
                              checked={picked.has(model.id)}
                              onChange={() => toggleCandidate(model.id)}
                            />
                            <span className="provider-fetch-name" title={model.name}>
                              {model.id}
                            </span>
                            {window !== undefined ? (
                              <span className="provider-fetch-window">
                                {formatTokenWindow(window)}
                              </span>
                            ) : null}
                          </label>
                        </li>
                      );
                    })}
                  </ul>
                )}
                <div className="provider-fetch-actions">
                  <button
                    type="button"
                    className="settings-cancel"
                    onClick={closeCandidates}
                  >
                    {t("common.cancel")}
                  </button>
                  <button
                    type="button"
                    className="settings-save"
                    disabled={!adoptedModels || adoptedModels.length === 0}
                    title={
                      adoptedModels && adoptedModels.length === 0
                        ? t("provider.keepOne")
                        : undefined
                    }
                    onClick={adoptCandidates}
                  >
                    {t("provider.updateList")}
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
  onCancel,
  onSave,
}: {
  provider: ProviderView;
  busy: boolean;
  onCancel: () => void;
  onSave: (input: ProviderInput) => Promise<void> | void;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState<ProviderDraft>(() =>
    draftFromView(provider),
  );
  const [localError, setLocalError] = useState("");

  const submit = () => {
    const message = validateProviderDraft(draft, [], t);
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
        <span className="provider-editor-title">
          {t("provider.editTitle", { name: provider.displayName })}
        </span>
        <span className="provider-editor-route">{provider.id}</span>
      </div>
      <ProviderForm
        draft={draft}
        onChange={setDraft}
        hasSavedKey={provider.hasApiKey}
        lockId
      />
      {localError ? <div className="settings-error">{localError}</div> : null}
      <div className="settings-actions">
        <button type="button" className="settings-cancel" onClick={onCancel}>
          {t("common.cancel")}
        </button>
        <button
          type="button"
          className="settings-save"
          disabled={busy}
          onClick={submit}
        >
          {busy ? t("common.saving") : t("common.save")}
        </button>
      </div>
    </div>
  );
}
