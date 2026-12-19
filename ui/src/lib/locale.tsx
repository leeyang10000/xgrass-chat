import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ReactNode } from "react";
import { transport } from "../transport";
import {
  detectLocale,
  LOCALE_KEY,
  normalizeLocale,
  translate,
} from "../locale/translate";
import type { Locale, Translator } from "../locale/translate";

interface LocaleContextValue {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: Translator;
}

const LocaleContext = createContext<LocaleContextValue | null>(null);

/**
 * Lightweight i18n: localStorage keeps the switch instant on the next launch,
 * the database is the durable copy (same contract as the theme provider).
 */
export function LocaleProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(detectLocale);
  const localeRef = useRef(locale);
  localeRef.current = locale;
  // The first DB read wins over localStorage; only after that may local
  // changes be written back.
  const hydrated = useRef(false);
  const hydratedGeneration = useRef<number | null>(null);

  useEffect(() => {
    let disposed = false;
    const hydrate = () => {
      const connection = transport.getConnection();
      if (!connection || connection.tokenKind !== "api") return;
      const generation = transport.getConnectionGeneration();
      if (hydratedGeneration.current === generation) return;
      hydratedGeneration.current = generation;
      transport
        .getSettings()
        .then((view) => {
          if (disposed || transport.getConnectionGeneration() !== generation) {
            return;
          }
          if (view.locale) setLocaleState(normalizeLocale(view.locale));
          hydrated.current = true;
          if (!view.locale) {
            void transport
              .saveAppearance({ locale: localeRef.current })
              .catch(() => {});
          }
        })
        .catch(() => {
          // Node unavailable: keep local storage for this generation.
          if (!disposed) hydrated.current = true;
        });
    };
    hydrate();
    const unsubscribe = transport.subscribeConnection(() => {
      hydrated.current = false;
      hydrate();
    });
    return () => {
      disposed = true;
      unsubscribe();
    };
  }, []);

  useEffect(() => {
    document.documentElement.lang = locale === "en" ? "en" : "zh-CN";
    try {
      localStorage.setItem(LOCALE_KEY, locale);
    } catch {
      // Storage can be unavailable in private modes.
    }
    if (!hydrated.current) return;
    void transport.saveAppearance({ locale }).catch(() => {});
  }, [locale]);

  const setLocale = useCallback(
    (next: Locale) => setLocaleState(normalizeLocale(next)),
    [],
  );

  const t = useMemo<Translator>(
    () => (key, vars) => translate(locale, key, vars),
    [locale],
  );

  const value = useMemo(
    () => ({ locale, setLocale, t }),
    [locale, setLocale, t],
  );

  return (
    <LocaleContext.Provider value={value}>{children}</LocaleContext.Provider>
  );
}

export function useLocale() {
  const context = useContext(LocaleContext);
  if (!context) throw new Error("useLocale must be used inside LocaleProvider");
  return context;
}
