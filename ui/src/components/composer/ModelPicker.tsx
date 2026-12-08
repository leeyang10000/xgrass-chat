import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
} from "lucide-react";
import type { ProviderModel, ProvidersPayload } from "../../types";
import { useLocale } from "../../lib/locale";
import { resolveProviderModels } from "../models/providerCatalog";
import { useDismiss } from "./useDismiss";

type Pane = "root" | "model" | "effort";

/** Brands that hide the conventional `off` level unless it is the default. */
const OFF_HIDDEN_PROVIDERS = new Set([
  "deepseek",
  "deepseek-official",
  "deepseek-account",
]);

const EFFORT_LABELS: Record<string, string> = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "XHigh",
  max: "Max",
};

/** Brands whose conventional casing a plain title-case would mangle. */
const WORD_CASES: Record<string, string> = {
  deepseek: "DeepSeek",
  minimax: "MiniMax",
  openai: "OpenAI",
  xai: "xAI",
  github: "GitHub",
  glm: "GLM",
  gpt: "GPT",
  ai: "AI",
};

/**
 * Turn a model id into a readable label: `claude-haiku-5-5` becomes
 * `Claude Haiku 5.5`, `deepseek-v4.1-flash` becomes `DeepSeek-V4.1-Flash`.
 * @param id - the provider's model id.
 * @returns the label shown in the picker; storage still uses the id.
 */
export function formatModelName(id: string): string {
  const base = id.split("/").filter(Boolean).pop() ?? id;
  const tokens = base.split(/[-_\s]+/).filter(Boolean);
  if (tokens.length === 0) return id;

  const cased = tokens.map(caseToken);
  // Ids that spell a version with dots (or a `v` prefix) keep their hyphens.
  if (tokens.some((token) => /\d\.\d/.test(token) || /^v\d/i.test(token))) {
    return cased.join("-");
  }

  const parts: string[] = [];
  for (const token of cased) {
    const previous = parts[parts.length - 1];
    if (previous && /^\d+$/.test(previous) && /^\d+$/.test(token)) {
      parts[parts.length - 1] = `${previous}.${token}`;
    } else {
      parts.push(token);
    }
  }
  return parts.join(" ");
}

function caseToken(token: string): string {
  const known = WORD_CASES[token.toLowerCase()];
  if (known) return known;
  if (/^v\d/i.test(token)) return `V${token.slice(1)}`;
  if (/^\d/.test(token)) return token;
  return token.charAt(0).toUpperCase() + token.slice(1);
}

/** A model row's label: the stored name when a custom API supplied one. */
function modelLabel(model: ProviderModel): string {
  const name = model.name.trim();
  if (name && name !== model.id) return name;
  return formatModelName(model.id);
}

/**
 * The composer's model seat: a two-level menu for the model and the session's
 * reasoning level, mirroring the DSH `ModelSelect` shape.
 */
export function ModelPicker({
  providers,
  thinking,
  busy,
  thinkingBusy,
  onSelect,
  onThinking,
}: {
  providers: ProvidersPayload | null;
  thinking: string;
  busy: boolean;
  thinkingBusy: boolean;
  onSelect: (provider: string, model: string) => Promise<boolean>;
  /** `null` clears the explicit level so the model's default applies. */
  onThinking: (thinking: string | null) => Promise<boolean>;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [pane, setPane] = useState<Pane>("root");
  const [query, setQuery] = useState("");
  const [selecting, setSelecting] = useState("");
  const [savingEffort, setSavingEffort] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);

  const activeProvider = providers?.activeProvider ?? "";
  const activeModel = providers?.activeModel ?? "";
  const activeRow = providers?.providers.find((provider) => provider.id === activeProvider);
  const activeEntry = activeRow
    ? resolveProviderModels(activeRow).find((model) => model.id === activeModel)
    : undefined;
  const currentLabel = activeModel
    ? modelLabel(activeEntry ?? { id: activeModel, name: "" })
    : t("model.select");
  // Effort exists only when the resolved model declares reasoning levels. The
  // backend resolves catalog ⊕ stored `reasoningEfforts`, so the UI never has
  // to guess from a generated boolean.
  const reasoning =
    providers?.reasoning && providers.reasoning.efforts.length > 0
      ? providers.reasoning
      : null;
  const hidesOff =
    OFF_HIDDEN_PROVIDERS.has(activeProvider) &&
    reasoning?.defaultEffort !== "off";
  const effortOptions = useMemo(() => {
    if (!reasoning) return [];
    const offered = hidesOff
      ? reasoning.efforts.filter(
          (effort) => effort.id !== "off" || effort.id === reasoning.defaultEffort,
        )
      : reasoning.efforts;
    return [
      ...(reasoning.defaultEffort === undefined
        ? [{ id: "", name: t("model.effortDefault") }]
        : []),
      ...offered.map((effort) => ({ id: effort.id, name: effort.name })),
    ];
  }, [reasoning, hidesOff, t]);
  const currentEffort = reasoning
    ? effortOptions.find((option) => option.id === thinking)
    : undefined;
  const effortLabel = reasoning
    ? currentEffort?.name ??
      (thinking ? EFFORT_LABELS[thinking] ?? thinking : t("model.effortDefault"))
    : undefined;

  const groups = useMemo(
    () =>
      (providers?.providers ?? [])
        .map((provider) => ({
          provider,
          models: resolveProviderModels(provider),
        }))
        .filter((group) => group.models.length > 0),
    [providers],
  );
  const totalModels = groups.reduce((total, group) => total + group.models.length, 0);
  const showSearch = totalModels > 4;

  const normalizedQuery = query.trim().toLowerCase();
  const filteredGroups = useMemo(() => {
    if (!normalizedQuery) return groups;
    return groups
      .map((group) => ({
        provider: group.provider,
        models: group.models.filter(
          (model) =>
            model.id.toLowerCase().includes(normalizedQuery) ||
            modelLabel(model).toLowerCase().includes(normalizedQuery),
        ),
      }))
      .filter((group) => group.models.length > 0);
  }, [groups, normalizedQuery]);

  const close = useCallback(() => {
    setOpen(false);
    setPane("root");
    setQuery("");
  }, []);
  const backToRoot = useCallback(() => {
    setPane("root");
    setQuery("");
  }, []);
  useDismiss(open, root, close, () => {
    if (pane === "root") close();
    else backToRoot();
  });

  useEffect(() => {
    if (!open || pane !== "model" || !showSearch) return;
    const timer = window.setTimeout(() => search.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [open, pane, showSearch]);

  const openPane = (next: Pane) => {
    setQuery("");
    setPane(next);
  };

  const pick = async (provider: string, model: string) => {
    if (busy || selecting) return;
    setSelecting(model);
    try {
      if (await onSelect(provider, model)) close();
    } finally {
      setSelecting("");
    }
  };

  const pickEffort = async (level: string) => {
    if (thinkingBusy || savingEffort) return;
    const next = level === "" ? null : level;
    const current = thinking === "" ? null : thinking;
    if (next === current) {
      close();
      return;
    }
    setSavingEffort(level === "" ? "__default" : level);
    try {
      if (await onThinking(next)) close();
    } finally {
      setSavingEffort("");
    }
  };

  return (
    <div className={`model-picker-wrap${open ? " composer-pop-open" : ""}`} ref={root}>
      <button
        type="button"
        className="model-picker-trigger"
        title={effortLabel ? `${currentLabel} · ${effortLabel}` : currentLabel}
        aria-label={
          effortLabel
            ? t("model.current", { model: currentLabel, effort: effortLabel })
            : t("model.currentModel", { model: currentLabel })
        }
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (open) close();
          else setOpen(true);
        }}
      >
        <span className="model-picker-label">{currentLabel}</span>
        {effortLabel ? <span className="model-picker-effort">{effortLabel}</span> : null}
        <ChevronDown size={12} strokeWidth={1.75} aria-hidden="true" />
      </button>

      {open ? (
        <div
          className="composer-pop model-picker"
          role="menu"
          aria-label={t("model.menu")}
          data-pane={pane}
        >
          {pane === "root" ? (
            <>
              <button
                type="button"
                role="menuitem"
                className="model-picker-cell"
                onMouseDown={(event) => {
                  event.preventDefault();
                  event.stopPropagation();
                }}
                onClick={() => openPane("model")}
              >
                <span className="model-picker-cell-label">{t("model.model")}</span>
                <span className="model-picker-cell-value">{currentLabel}</span>
                <ChevronRight size={13} strokeWidth={1.75} aria-hidden="true" />
              </button>
              {reasoning ? (
                <button
                  type="button"
                  role="menuitem"
                  className="model-picker-cell"
                  onMouseDown={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                  }}
                  onClick={() => openPane("effort")}
                >
                  <span className="model-picker-cell-label">{t("model.effort")}</span>
                  <span className="model-picker-cell-value">{effortLabel}</span>
                  <ChevronRight size={13} strokeWidth={1.75} aria-hidden="true" />
                </button>
              ) : null}
            </>
          ) : null}

          {pane === "model" ? (
            <div className="model-picker-pane">
              <div className="model-picker-head">
                <button
                  type="button"
                  className="model-picker-back"
                  aria-label={t("common.back")}
                  title={t("common.back")}
                  onClick={backToRoot}
                >
                  <ChevronLeft size={13} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <span className="model-picker-pane-title">{t("model.model")}</span>
              </div>
              {showSearch ? (
                <input
                  ref={search}
                  className="model-picker-search"
                  type="text"
                  role="searchbox"
                  aria-label={t("model.search")}
                  placeholder={t("model.searchPlaceholder")}
                  autoComplete="off"
                  spellCheck={false}
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
              ) : null}
              <div className="model-picker-list" role="listbox" aria-label={t("model.list")}>
                {filteredGroups.length > 0 ? (
                  filteredGroups.map(({ provider, models }) => (
                    <div className="model-group" key={provider.id}>
                      <div className="model-group-title">{provider.displayName}</div>
                      {models.map((model) => {
                        const active =
                          provider.id === activeProvider && model.id === activeModel;
                        return (
                          <button
                            key={model.id}
                            type="button"
                            role="option"
                            aria-selected={active}
                            className={`model-option${active ? " model-option-active" : ""}`}
                            disabled={busy || Boolean(selecting)}
                            onMouseDown={(event) => {
                              event.preventDefault();
                              event.stopPropagation();
                            }}
                            onClick={() => void pick(provider.id, model.id)}
                          >
                            <span className="model-option-name">{modelLabel(model)}</span>
                            {selecting === model.id ? (
                              <span className="model-option-busy">{t("model.switching")}</span>
                            ) : active ? (
                              <Check size={13} strokeWidth={2} aria-hidden="true" />
                            ) : null}
                          </button>
                        );
                      })}
                    </div>
                  ))
                ) : (
                  <div className="model-group-empty">
                    {totalModels === 0 ? t("model.empty") : t("model.noMatch")}
                  </div>
                )}
              </div>
            </div>
          ) : null}

          {pane === "effort" ? (
            <div className="model-picker-pane">
              <div className="model-picker-head">
                <button
                  type="button"
                  className="model-picker-back"
                  aria-label={t("common.back")}
                  title={t("common.back")}
                  onClick={backToRoot}
                >
                  <ChevronLeft size={13} strokeWidth={1.75} aria-hidden="true" />
                </button>
                <span className="model-picker-pane-title">{t("model.effort")}</span>
              </div>
              <div className="model-picker-list" role="listbox" aria-label={t("model.effort")}>
                {effortOptions.map((option) => {
                  const active = option.id === thinking;
                  const saving = savingEffort === (option.id === "" ? "__default" : option.id);
                  return (
                    <button
                      key={option.id === "" ? "default" : option.id}
                      type="button"
                      role="option"
                      aria-selected={active}
                      className={`model-option${active ? " model-option-active" : ""}`}
                      disabled={thinkingBusy || Boolean(savingEffort)}
                      onMouseDown={(event) => {
                        event.preventDefault();
                        event.stopPropagation();
                      }}
                      onClick={() => void pickEffort(option.id)}
                    >
                      <span className="model-option-name">{option.name}</span>
                      {saving ? (
                        <span className="model-option-busy">{t("common.saving")}</span>
                      ) : active ? (
                        <Check size={13} strokeWidth={2} aria-hidden="true" />
                      ) : null}
                    </button>
                  );
                })}
              </div>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
