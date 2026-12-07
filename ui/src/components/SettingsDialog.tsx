import { useCallback, useEffect, useState } from "react";
import {
  Bot,
  Monitor,
  Moon,
  Palette as PaletteIcon,
  Sun,
  X,
} from "lucide-react";
import { PALETTES } from "../lib/palettes";
import type { PaletteId } from "../lib/palettes";
import { isAppearanceTransitioning, useTheme } from "../lib/theme";
import type { ThemePreference, ThemeTransitionOrigin } from "../lib/theme";
import { transport } from "../transport";
import type { ProvidersPayload, SettingsView } from "../types";
import { ModelsSection } from "./ModelsSection";

const THEME_OPTIONS: Array<{
  id: ThemePreference;
  label: string;
  icon: typeof Sun;
}> = [
  { id: "light", label: "亮色", icon: Sun },
  { id: "dark", label: "暗色", icon: Moon },
  { id: "system", label: "跟随", icon: Monitor },
];

type SettingsSection = "appearance" | "model";

export function SettingsDialog({
  open,
  onOpenChange,
  toast,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  toast: (message: string) => void;
}) {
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

  if (!open) return null;

  return (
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
        aria-label="设置"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="dialog-head">
          <span className="dialog-title">设置</span>
          <button
            type="button"
            className="dialog-close"
            aria-label="关闭设置"
            title="关闭"
            onClick={close}
          >
            <X size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        </header>

        <div className="dialog-body">
          <nav className="dialog-nav" aria-label="设置">
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "appearance" ? "page" : undefined}
              onClick={() => setSection("appearance")}
            >
              <PaletteIcon size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>外观</span>
            </button>
            <button
              type="button"
              className="dialog-nav-item"
              aria-current={section === "model" ? "page" : undefined}
              onClick={() => setSection("model")}
            >
              <Bot size={14} strokeWidth={1.75} aria-hidden="true" />
              <span>模型</span>
            </button>
          </nav>

          <div className="dialog-panel">
            {section === "appearance" ? (
              <AppearancePane />
            ) : loading ? (
              <div className="settings-loading">正在读取设置…</div>
            ) : view && providers ? (
              <ModelsSection
                payload={providers}
                settings={view}
                toast={toast}
                onProvidersChange={setProviders}
                onSettingsSaved={setView}
              />
            ) : (
              <div className="settings-error">
                {error || "读取设置失败，请重试。"}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

function AppearancePane() {
  const {
    theme,
    resolvedTheme,
    runThemeTransition,
    palette,
    runPaletteTransition,
  } = useTheme();

  return (
    <div className="settings-form">
      <section className="settings-section">
        <h3 className="settings-section-title">主题</h3>
        <div className="theme-group" role="group" aria-label="主题">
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
                <span>{option.label}</span>
              </button>
            );
          })}
        </div>
      </section>

      <section className="settings-section">
        <h3 className="settings-section-title">配色</h3>
        <div className="palette-grid" role="radiogroup" aria-label="配色">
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
                <span className="palette-label">{option.label}</span>
              </button>
            );
          })}
        </div>
      </section>
    </div>
  );
}

function originOf(element: Element): ThemeTransitionOrigin {
  const rect = element.getBoundingClientRect();
  return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
}
