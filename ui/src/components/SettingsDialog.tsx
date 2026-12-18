import { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  BookOpen,
  Bot,
  Globe,
  Info,
  Laptop,
  Monitor,
  Moon,
  Network,
  Palette as PaletteIcon,
  Plug,
  Search,
  SlidersHorizontal,
  Sun,
  X,
} from "lucide-react";
import { getName, getVersion } from "@tauri-apps/api/app";
import {
  CHAT_FONT_SIZES,
  detectChatFontSize,
  normalizeChatFontSize,
  saveChatFontSize,
} from "../lib/chatFont";
import type { ChatFontSize } from "../lib/chatFont";
import { useLocale } from "../lib/locale";
import { PALETTES } from "../lib/palettes";
import type { PaletteId } from "../lib/palettes";
import { isAppearanceTransitioning, useTheme } from "../lib/theme";
import type { ThemePreference, ThemeTransitionOrigin } from "../lib/theme";
import { transport } from "../transport";
import { BrandMark } from "../brand/BrandMark";
import type { ProvidersPayload, SettingsView } from "../types";
import { ModelsSection } from "./ModelsSection";
import { SearchSection } from "./models/SearchSection";
import { GeneralSection } from "./GeneralSection";
import { CapabilitiesSection } from "./CapabilitiesSection";
import { SkillsSection } from "./SkillsSection";
import { McpSection } from "./McpSection";
import { ProxySection } from "./ProxySection";

const THEME_OPTIONS: Array<{
  id: ThemePreference;
  key: string;
  icon: typeof Sun;
}> = [
  { id: "light", key: "appearance.theme.light", icon: Sun },
  { id: "dark", key: "appearance.theme.dark", icon: Moon },
  { id: "system", key: "appearance.theme.system", icon: Monitor },
];

type SettingsSection =
  | "appearance"
  | "model"
  | "search"
  | "general"
  | "browser"
  | "desktop"
  | "proxy"
  | "skills"
  | "mcp"
  | "about";

export function SettingsDialog({
  open,
  onOpenChange,
  onSettingsSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSettingsSaved?: (settings: SettingsView) => void;
}) {
  const { t } = useLocale();
  const [section, setSection] = useState<SettingsSection>("appearance");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [view, setView] = useState<SettingsView | null>(null);
  const [providers, setProviders] = useState<ProvidersPayload | null>(null);

  const close = useCallback(() => onOpenChange(false), [onOpenChange]);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const [next, nextProviders] = await Promise.all([
        transport.getSettings(),
        transport.providers(),
      ]);
      setView(next);
      setProviders(nextProviders);
    } catch (loadError) {
      setError((loadError as Error).message || String(loadError));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setSection("appearance");
    void load();
  }, [open, load]);

  useEffect(() => {
    if (!open) return;
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onOpenChange(false);
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [open, onOpenChange]);

  // Flatten titlebar stacking and strip native drag regions: WebView2 keeps a
  // compositor hole for `data-tauri-drag-region` that a sibling overlay cannot
  // paint over. Restoring the attributes brings window dragging back.
  useEffect(() => {
    if (!open) return;
    const root = document.documentElement;
    root.classList.add("dialog-open");
    const dragged = [...document.querySelectorAll("[data-tauri-drag-region]")];
    for (const node of dragged) {
      node.removeAttribute("data-tauri-drag-region");
      (node as HTMLElement).style.setProperty("-webkit-app-region", "no-drag");
    }
    return () => {
      root.classList.remove("dialog-open");
      for (const node of dragged) {
        node.setAttribute("data-tauri-drag-region", "");
        (node as HTMLElement).style.removeProperty("-webkit-app-region");
      }
    };
  }, [open]);

  if (!open) return null;

  return createPortal(
    <div
      className="dialog-overlay"
      onMouseDown={(event) => {
        // The View Transition snapshot routes clicks to <html>; treating that
        // as a mask click would close the panel while the user picks a colour.
        if (isAppearanceTransitioning()) return;
        if (event.target === event.currentTarget) close();
      }}
    >
      <div
        className="dialog-card"
        role="dialog"
        aria-modal="true"
        aria-label={t("settings.title")}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="dialog-head">
          <span className="dialog-title">{t("settings.title")}</span>
          <button
            type="button"
            className="dialog-close"
            aria-label={t("settings.close")}
            title={t("settings.closeTitle")}
            onClick={close}
          >
            <X size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        </header>

        <div className="dialog-body">
          <nav className="dialog-nav" aria-label={t("settings.title")}>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "appearance" ? "page" : undefined}
              onClick={() => setSection("appearance")}
            >
              <PaletteIcon size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.appearance")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "model" ? "page" : undefined}
              onClick={() => setSection("model")}
            >
              <Bot size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.model")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "search" ? "page" : undefined}
              onClick={() => setSection("search")}
            >
              <Search size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.search")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "general" ? "page" : undefined}
              onClick={() => setSection("general")}
            >
              <SlidersHorizontal size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.general")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "browser" ? "page" : undefined}
              onClick={() => setSection("browser")}
            >
              <Globe size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.browser")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "desktop" ? "page" : undefined}
              onClick={() => setSection("desktop")}
            >
              <Laptop size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.desktop")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "proxy" ? "page" : undefined}
              onClick={() => setSection("proxy")}
            >
              <Network size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.proxy")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "skills" ? "page" : undefined}
              onClick={() => setSection("skills")}
            >
              <BookOpen size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.skills")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "mcp" ? "page" : undefined}
              onClick={() => setSection("mcp")}
            >
              <Plug size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.mcp")}</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "about" ? "page" : undefined}
              onClick={() => setSection("about")}
            >
              <Info size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>{t("settings.nav.about")}</span>
            </button>
          </nav>

          <div className="dialog-panel">
            {section === "appearance" ? (
              <AppearancePane />
            ) : section === "about" ? (
              <AboutPane />
            ) : section === "skills" ? (
              <SkillsSection />
            ) : section === "mcp" ? (
              <McpSection />
            ) : loading ? (
              <div className="settings-loading">{t("settings.loading")}</div>
            ) : view && providers ? (
              section === "general" ? (
                <GeneralSection
                  settings={view}
                  onSaved={(next) => {
                    setView(next);
                    onSettingsSaved?.(next);
                  }}
                />
              ) : section === "proxy" ? (
                <ProxySection settings={view} onSaved={setView} />
              ) : section === "browser" || section === "desktop" ? (
                <CapabilitiesSection
                  pane={section}
                  settings={view}
                  onSaved={(next) => {
                    setView(next);
                    onSettingsSaved?.(next);
                  }}
                />
              ) : section === "search" ? (
                <SearchSection settings={view} onSaved={setView} />
              ) : (
                <ModelsSection
                  payload={providers}
                  onProvidersChange={setProviders}
                  onSettingsSaved={setView}
                />
              )
            ) : (
              <div className="settings-error">
                {error || t("settings.error")}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>,
    document.querySelector(".app") ?? document.body,
  );
}

/** App identity from the shell, with the browser preview's own defaults. */
function AboutPane() {
  const { t } = useLocale();
  const [name, setName] = useState("Xgrass Chat");
  const [version, setVersion] = useState("0.1.0");

  useEffect(() => {
    if (!transport.isTauri) return;
    let disposed = false;
    void Promise.all([getName(), getVersion()])
      .then(([appName, appVersion]) => {
        if (disposed) return;
        if (appName) setName(appName);
        if (appVersion) setVersion(appVersion);
      })
      .catch(() => {
        // Keep the product defaults when the shell cannot answer.
      });
    return () => {
      disposed = true;
    };
  }, []);

  return (
    <div className="settings-form about-pane">
      <div className="about-head">
        <span className="about-mark" aria-hidden="true">
          <BrandMark size={44} />
        </span>
        <div className="about-heading">
          <h2 className="about-name">{name}</h2>
          <span className="about-version">
            {t("about.version")} {version}
          </span>
        </div>
      </div>
      <p className="about-description">{t("about.description")}</p>
    </div>
  );
}

function AppearancePane() {
  const { t, locale, setLocale } = useLocale();
  const {
    theme,
    resolvedTheme,
    runThemeTransition,
    palette,
    runPaletteTransition,
  } = useTheme();
  const [fontSize, setFontSize] = useState<ChatFontSize>(detectChatFontSize);

  const changeFontSize = (value: string) => {
    const next = normalizeChatFontSize(value);
    setFontSize(next);
    saveChatFontSize(next);
    void transport.saveAppearance({ fontSize: next }).catch(() => {});
  };

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">{t("appearance.theme")}</h3>
        <div
          className="theme-group"
          role="group"
          aria-label={t("appearance.theme")}
        >
          {THEME_OPTIONS.map((option) => {
            const Glyph = option.icon;
            return (
              <button
                key={option.id}
                type="button"
                className="theme-option"
                aria-pressed={theme === option.id}
                onClick={(event) =>
                  runThemeTransition(option.id, originOf(event.currentTarget))
                }
              >
                <Glyph size={14} strokeWidth={1.75} aria-hidden="true" />
                <span>{t(option.key)}</span>
              </button>
            );
          })}
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">{t("appearance.palette")}</h3>
        <div
          className="palette-grid"
          role="radiogroup"
          aria-label={t("appearance.palette")}
        >
          {PALETTES.map((option) => {
            const selected = option.id === palette;
            // Preview with the scheme the app is actually in, otherwise a
            // dark-mode user only ever sees bright swatches.
            const swatch = resolvedTheme === "dark" ? option.dark : option;
            return (
              <button
                key={option.id}
                type="button"
                role="radio"
                aria-checked={selected}
                className="palette-option"
                onClick={(event) =>
                  runPaletteTransition(
                    option.id as PaletteId,
                    originOf(event.currentTarget),
                  )
                }
              >
                <span
                  className="palette-swatch"
                  style={{ background: swatch.canvas }}
                >
                  <span
                    className="palette-swatch-accent"
                    style={{ background: swatch.accent }}
                  />
                  <span
                    className="palette-swatch-card"
                    style={{ background: swatch.card }}
                  />
                </span>
                <span className="palette-label">
                  {t(`appearance.palette.${option.id}`)}
                </span>
              </button>
            );
          })}
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">{t("appearance.language")}</h3>
        <div
          className="theme-group"
          role="group"
          aria-label={t("appearance.language")}
        >
          <button
            type="button"
            className="theme-option"
            aria-pressed={locale === "zh"}
            onClick={() => setLocale("zh")}
          >
            <span>{t("appearance.language.zh")}</span>
          </button>
          <button
            type="button"
            className="theme-option"
            aria-pressed={locale === "en"}
            onClick={() => setLocale("en")}
          >
            <span>{t("appearance.language.en")}</span>
          </button>
        </div>
      </section>

      <section className="settings-section">
        <div className="settings-row">
          <div className="settings-row-text">
            <h3 className="settings-row-title">{t("appearance.fontSize")}</h3>
            <p className="settings-hint">{t("appearance.fontSizeHint")}</p>
          </div>
          <select
            className="settings-select"
            aria-label={t("appearance.fontSize")}
            value={fontSize}
            onChange={(event) => changeFontSize(event.target.value)}
          >
            {CHAT_FONT_SIZES.map((size) => (
              <option key={size} value={size}>
                {t("appearance.fontSize.value", { size })}
              </option>
            ))}
          </select>
        </div>
      </section>
    </div>
  );
}

function originOf(element: Element): ThemeTransitionOrigin {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}

