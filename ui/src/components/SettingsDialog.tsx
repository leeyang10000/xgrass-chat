import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  AudioLines,
  BookOpen,
  Bot,
  Globe,
  Info,
  KeyRound,
  Laptop,
  Monitor,
  Moon,
  Network,
  Plug,
  Scale,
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
import { toast } from "../lib/toast";
import { SettingsSkeleton } from "../lib/skeleton";
import { dialogPortalTarget, useDialogChrome, useDialogFocus } from "../lib/useDialogChrome";
import { PALETTES } from "../lib/palettes";
import type { PaletteId } from "../lib/palettes";
import { persistHostAppearance } from "../lib/hostAppearance";
import { isAppearanceTransitioning, useTheme } from "../lib/theme";
import type { ThemePreference, ThemeTransitionOrigin } from "../lib/theme";
import { transport } from "../transport";
import { BrandMark } from "../brand/BrandMark";
import { OPEN_SOURCE_LIBRARIES } from "../lib/openSourceLibraries";
import type { ProvidersPayload, SettingsView } from "../types";
import { ModelsSection } from "./ModelsSection";
import { SearchSection } from "./models/SearchSection";
import { GeneralSection } from "./GeneralSection";
import { VoiceAssistantSection } from "./VoiceAssistantSection";
import { CapabilitiesSection } from "./CapabilitiesSection";
import { SkillsSection } from "./SkillsSection";
import { McpSection } from "./McpSection";
import { ProxySection } from "./ProxySection";
import { AuthPanel } from "./AuthPanel";
import type { DesktopSessionController } from "../desktopSession";
import { connectionAllowsChat, type NodeConnection } from "../connection";

const THEME_OPTIONS: Array<{
  id: ThemePreference;
  key: string;
  icon: typeof Sun;
}> = [
  { id: "light", key: "appearance.theme.light", icon: Sun },
  { id: "dark", key: "appearance.theme.dark", icon: Moon },
  { id: "system", key: "appearance.theme.system", icon: Monitor },
];

export type SettingsSection =
  | "appearance"
  | "model"
  | "search"
  | "general"
  | "voice"
  | "browser"
  | "desktop"
  | "proxy"
  | "skills"
  | "mcp"
  | "auth"
  | "about"
  | "opensource";

export function SettingsDialog({
  open,
  initialSection,
  session,
  onOpenChange,
  onSettingsSaved,
  onOpenLogin,
}: {
  open: boolean;
  /** Requested section when opened (e.g. "auth" from login/auth links). */
  initialSection?: SettingsSection;
  session: DesktopSessionController;
  onOpenChange: (open: boolean) => void;
  onSettingsSaved?: (settings: SettingsView) => void;
  onOpenLogin?: () => void;
}) {
  const { t } = useLocale();
  const [section, setSection] = useState<SettingsSection>("appearance");
  const [visited, setVisited] = useState<Set<SettingsSection>>(new Set());
  const [connection, setConnection] = useState<NodeConnection | null>(transport.getConnection());
  const [loading, setLoading] = useState(false);
  const [view, setView] = useState<SettingsView | null>(null);
  const [providers, setProviders] = useState<ProvidersPayload | null>(null);
  const loadGen = useRef(0);

  const close = useCallback(() => onOpenChange(false), [onOpenChange]);
  const hasChatConnection = connectionAllowsChat(connection);

  useEffect(() => transport.subscribeConnection(setConnection), []);

  const load = useCallback(async () => {
    const gen = ++loadGen.current;
    setLoading(true);
    try {
      const [next, nextProviders] = await Promise.all([
        transport.getSettings(),
        transport.providers(),
      ]);
      if (gen !== loadGen.current) return;
      setView(next);
      setProviders(nextProviders);
    } catch (loadError) {
      if (gen !== loadGen.current) return;
      toast.error((loadError as Error)?.message || String(loadError));
    } finally {
      if (gen === loadGen.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!open) {
      loadGen.current += 1;
      return;
    }
    const requested = initialSection ?? (hasChatConnection ? "appearance" : "auth");
    // Pre-login / bootstrap-only sessions expose only the Auth pane.
    const nextSection: SettingsSection =
      requested !== "auth" && !hasChatConnection ? "auth" : requested;
    setSection(nextSection);
    setVisited(new Set([nextSection]));
    if (hasChatConnection) {
      void load();
    } else {
      loadGen.current += 1;
      setView(null);
      setProviders(null);
      setLoading(false);
    }
    // Only opening/requesting a section re-initialises; a live connection
    // later is picked up by the next open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, initialSection, load]);

  useEffect(() => {
    setVisited((current) => {
      if (current.has(section)) return current;
      const next = new Set(current);
      next.add(section);
      return next;
    });
  }, [section]);

  useEffect(() => {
    if (!open) return;
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onOpenChange(false);
    };
    document.addEventListener("keydown", handleKey);
    return () => document.removeEventListener("keydown", handleKey);
  }, [open, onOpenChange]);

  // Flatten titlebar stacking and strip native drag regions so the dialog and
  // full-screen previews can paint over the Tauri titlebar.
  useDialogChrome(open);
  const dialogRef = useDialogFocus(open);

  if (!open) return null;

  const activeSection: SettingsSection =
    section !== "auth" && !hasChatConnection ? "auth" : section;
  const sectionButton = (
    id: SettingsSection,
    label: string,
    Icon: typeof Sun,
  ) => (
    <button
      key={id}
      type="button"
      className="dialog-nav-item"
      aria-current={activeSection === id ? "page" : undefined}
      disabled={id !== "auth" && !hasChatConnection}
      title={
        id !== "auth" && !hasChatConnection
          ? t("settings.authUnavailable")
          : undefined
      }
      onClick={() => {
        setVisited((current) => {
          if (current.has(id)) return current;
          const next = new Set(current);
          next.add(id);
          return next;
        });
        setSection(id);
      }}
    >
      <Icon size={14} strokeWidth={1.75} aria-hidden="true" />
      <span>{label}</span>
    </button>
  );

  const showPane = (id: SettingsSection) =>
    activeSection === id && (id === "auth" ? true : hasChatConnection);
  const needsSettings =
    activeSection !== "auth" &&
    activeSection !== "appearance" &&
    activeSection !== "about" &&
    activeSection !== "opensource" &&
    activeSection !== "skills" &&
    activeSection !== "mcp";

  const keepMounted = (id: SettingsSection, node: ReactNode) =>
    visited.has(id) && (id === "auth" || hasChatConnection) ? (
      <div
        key={id}
        className="settings-pane"
        hidden={activeSection !== id}
        aria-hidden={activeSection !== id ? "true" : undefined}
      >
        {node}
      </div>
    ) : null;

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
        ref={dialogRef}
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
            {sectionButton("appearance", t("settings.nav.appearance"), Sun)}
            {sectionButton("model", t("settings.nav.model"), Bot)}
            {sectionButton("search", t("settings.nav.search"), Search)}
            {sectionButton("general", t("settings.nav.general"), SlidersHorizontal)}
            {sectionButton("voice", t("settings.nav.voice"), AudioLines)}
            {sectionButton("auth", t("settings.nav.auth"), KeyRound)}
            {sectionButton("browser", t("settings.nav.browser"), Globe)}
            {sectionButton("desktop", t("settings.nav.desktop"), Laptop)}
            {sectionButton("proxy", t("settings.nav.proxy"), Network)}
            {sectionButton("skills", t("settings.nav.skills"), BookOpen)}
            {sectionButton("mcp", t("settings.nav.mcp"), Plug)}
            {sectionButton("about", t("settings.nav.about"), Info)}
            {sectionButton("opensource", t("settings.nav.opensource"), Scale)}
          </nav>

          <div className="dialog-panel">
            {keepMounted("auth", <AuthPanel session={session} onClose={close} onOpenLogin={onOpenLogin} />)}
            {visited.has("appearance") ? (
              <div className="settings-pane" hidden={!showPane("appearance")}>
                <AppearancePane />
              </div>
            ) : null}
            {visited.has("about") ? (
              <div className="settings-pane" hidden={!showPane("about")}>
                <AboutPane />
              </div>
            ) : null}
            {visited.has("opensource") ? (
              <div className="settings-pane" hidden={!showPane("opensource")}>
                <OpenSourcePane />
              </div>
            ) : null}
            {visited.has("skills") ? (
              <div className="settings-pane" hidden={!showPane("skills")}>
                <SkillsSection />
              </div>
            ) : null}
            {visited.has("mcp") ? (
              <div className="settings-pane" hidden={!showPane("mcp")}>
                <McpSection />
              </div>
            ) : null}
            {needsSettings && loading ? (
              <SettingsSkeleton label={t("settings.loading")} />
            ) : needsSettings && !(view && providers) ? (
              <div className="settings-form">
                <p className="settings-hint">{t("settings.error")}</p>
                <div className="settings-actions">
                  <button
                    type="button"
                    className="settings-save"
                    onClick={() => void load()}
                  >
                    {t("settings.retry")}
                  </button>
                </div>
              </div>
            ) : view && providers ? (
              <>
                {visited.has("general") ? (
                  <div className="settings-pane" hidden={!showPane("general")}>
                    <GeneralSection
                      settings={view}
                      onSaved={(next) => {
                        setView(next);
                        onSettingsSaved?.(next);
                      }}
                    />
                  </div>
                ) : null}
                {visited.has("voice") ? (
                  <div className="settings-pane" hidden={!showPane("voice")}>
                    <VoiceAssistantSection
                      settings={view}
                      onSaved={(next) => {
                        setView(next);
                        onSettingsSaved?.(next);
                      }}
                    />
                  </div>
                ) : null}
                {visited.has("proxy") ? (
                  <div className="settings-pane" hidden={!showPane("proxy")}>
                    <ProxySection settings={view} onSaved={setView} />
                  </div>
                ) : null}
                {visited.has("browser") ? (
                  <div className="settings-pane" hidden={!showPane("browser")}>
                    <CapabilitiesSection
                      pane="browser"
                      settings={view}
                      onSaved={(next) => {
                        setView(next);
                        onSettingsSaved?.(next);
                      }}
                    />
                  </div>
                ) : null}
                {visited.has("desktop") ? (
                  <div className="settings-pane" hidden={!showPane("desktop")}>
                    <CapabilitiesSection
                      pane="desktop"
                      settings={view}
                      onSaved={(next) => {
                        setView(next);
                        onSettingsSaved?.(next);
                      }}
                    />
                  </div>
                ) : null}
                {visited.has("search") ? (
                  <div className="settings-pane" hidden={!showPane("search")}>
                    <SearchSection settings={view} onSaved={setView} />
                  </div>
                ) : null}
                {visited.has("model") ? (
                  <div className="settings-pane" hidden={!showPane("model")}>
                    <ModelsSection
                      payload={providers}
                      settings={view}
                      onProvidersChange={setProviders}
                      onSettingsSaved={setView}
                    />
                  </div>
                ) : null}
              </>
            ) : null}
          </div>
        </div>
      </div>
    </div>,
    dialogPortalTarget(),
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
      <p className="about-license">
        {t("about.license")} {t("about.licenseName")}
      </p>
    </div>
  );
}

function OpenSourcePane() {
  const { t } = useLocale();

  return (
    <div
      className="open-source-panel"
      role="list"
      aria-label={t("settings.nav.opensource")}
    >
      {OPEN_SOURCE_LIBRARIES.map((library) => (
        <div key={library.name} className="open-source-item" role="listitem">
          <a
            href={library.url}
            target="_blank"
            rel="noreferrer"
            onClick={(event) => {
              event.preventDefault();
              void transport.openUrl(library.url).catch(() => {});
            }}
          >
            {library.name}
          </a>
          <span title={library.license}>{library.license}</span>
        </div>
      ))}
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
    persistHostAppearance({
      theme,
      palette,
      locale,
      fontSize: next,
    });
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
                onClick={(event) => {
                  runThemeTransition(option.id, originOf(event.currentTarget));
                  persistHostAppearance({
                    theme: option.id,
                    palette,
                    locale,
                    fontSize,
                  });
                }}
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
                onClick={(event) => {
                  runPaletteTransition(
                    option.id as PaletteId,
                    originOf(event.currentTarget),
                  );
                  persistHostAppearance({
                    theme,
                    palette: option.id,
                    locale,
                    fontSize,
                  });
                }}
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
            onClick={() => {
              setLocale("zh");
              persistHostAppearance({
                theme,
                palette,
                locale: "zh",
                fontSize,
              });
            }}
          >
            <span>{t("appearance.language.zh")}</span>
          </button>
          <button
            type="button"
            className="theme-option"
            aria-pressed={locale === "en"}
            onClick={() => {
              setLocale("en");
              persistHostAppearance({
                theme,
                palette,
                locale: "en",
                fontSize,
              });
            }}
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

