import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from 'react';
import {
  AccessibilityInfo,
  Appearance,
  useColorScheme,
  useWindowDimensions,
} from 'react-native';
import AsyncStorage from '@react-native-async-storage/async-storage';
import {
  buildColors,
  buildTypography,
  PaletteId,
  ThemeMode,
  AppColors,
  AppTypography,
  FONT_SIZE_DEFAULT,
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
} from './tokens';

export type Locale = 'zh' | 'en';

export interface AppearancePreference {
  mode: ThemeMode;
  palette: PaletteId;
  locale: Locale;
  fontSize: number;
}

interface AppThemeContextValue {
  preference: AppearancePreference;
  colors: AppColors;
  type: AppTypography;
  dark: boolean;
  locale: Locale;
  fontScale: number;
  systemFontScale: number;
  reducedMotion: boolean;
  /** Preferred body size after system + application scaling. */
  bodyFontSize: number;
  loaded: boolean;
  setMode: (mode: ThemeMode) => Promise<void>;
  setPalette: (palette: PaletteId) => Promise<void>;
  setLocale: (locale: Locale) => Promise<void>;
  setFontSize: (size: number) => Promise<void>;
  updatePreference: (patch: Partial<AppearancePreference>) => Promise<void>;
}

const STORAGE_KEY = 'xgrass.mobile.appearance.v1';

const DEFAULT_PREFERENCE: AppearancePreference = {
  mode: 'system',
  palette: 'neutral',
  locale: 'zh',
  fontSize: FONT_SIZE_DEFAULT,
};

const AppThemeContext = createContext<AppThemeContextValue | null>(null);

function sanitizePreference(value: unknown): AppearancePreference {
  if (!value || typeof value !== 'object') return DEFAULT_PREFERENCE;
  const raw = value as Partial<AppearancePreference>;
  const modes: ThemeMode[] = ['system', 'light', 'dark'];
  const palettes: PaletteId[] = [
    'neutral',
    'warm',
    'forest',
    'ocean',
    'dusk',
    'graphite',
  ];
  const size = Number(raw.fontSize);
  return {
    mode: modes.includes(raw.mode as ThemeMode)
      ? (raw.mode as ThemeMode)
      : DEFAULT_PREFERENCE.mode,
    palette: palettes.includes(raw.palette as PaletteId)
      ? (raw.palette as PaletteId)
      : DEFAULT_PREFERENCE.palette,
    locale: raw.locale === 'en' ? 'en' : 'zh',
    fontSize: Number.isFinite(size)
      ? Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, Math.round(size)))
      : DEFAULT_PREFERENCE.fontSize,
  };
}

export function AppThemeProvider({
  children,
  initialPreference,
}: {
  children: React.ReactNode;
  initialPreference?: Partial<AppearancePreference>;
}) {
  const systemScheme = useColorScheme();
  const { fontScale } = useWindowDimensions();
  const [preference, setPreference] = useState<AppearancePreference>(() =>
    sanitizePreference({ ...DEFAULT_PREFERENCE, ...initialPreference }),
  );
  const [loaded, setLoaded] = useState(Boolean(initialPreference));
  const [reducedMotion, setReducedMotion] = useState(false);

  useEffect(() => {
    let alive = true;
    AsyncStorage.getItem(STORAGE_KEY)
      .then(raw => {
        if (!alive) return;
        if (raw) {
          try {
            setPreference(sanitizePreference(JSON.parse(raw)));
          } catch {
            // Keep defaults on corrupt local preferences.
          }
        }
      })
      .catch(() => undefined)
      .finally(() => {
        if (alive) setLoaded(true);
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let mounted = true;
    AccessibilityInfo.isReduceMotionEnabled()
      .then(value => {
        if (mounted) setReducedMotion(Boolean(value));
      })
      .catch(() => undefined);
    const sub = AccessibilityInfo.addEventListener(
      'reduceMotionChanged',
      value => setReducedMotion(Boolean(value)),
    );
    return () => {
      mounted = false;
      sub?.remove?.();
    };
  }, []);

  const persistedUpdate = useCallback(
    async (patch: Partial<AppearancePreference>) => {
      let nextValue: AppearancePreference = DEFAULT_PREFERENCE;
      setPreference(prev => {
        nextValue = sanitizePreference({ ...prev, ...patch });
        return nextValue;
      });
      try {
        await AsyncStorage.setItem(STORAGE_KEY, JSON.stringify(nextValue));
      } catch {
        // A failed local write keeps the in-memory selection until restart.
      }
    },
    [],
  );

  const dark =
    preference.mode === 'system'
      ? systemScheme === 'dark' ||
        (systemScheme == null && Appearance.getColorScheme() === 'dark')
      : preference.mode === 'dark';

  const colors = useMemo(
    () => buildColors(dark, preference.palette),
    [dark, preference.palette],
  );
  const type = useMemo(
    () => buildTypography(preference.fontSize),
    [preference.fontSize],
  );

  const effectiveSystemFontScale = Number.isFinite(fontScale)
    ? Math.min(2, Math.max(0.85, fontScale))
    : 1;
  const value = useMemo<AppThemeContextValue>(
    () => ({
      preference,
      colors,
      type,
      dark,
      locale: preference.locale,
      fontScale: preference.fontSize / FONT_SIZE_DEFAULT,
      systemFontScale: effectiveSystemFontScale,
      reducedMotion,
      bodyFontSize: type.chatBody.fontSize,
      loaded,
      setMode: mode => persistedUpdate({ mode }),
      setPalette: palette => persistedUpdate({ palette }),
      setLocale: locale => persistedUpdate({ locale }),
      setFontSize: fontSize =>
        persistedUpdate({
          fontSize: Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, Math.round(fontSize))),
        }),
      updatePreference: persistedUpdate,
    }),
    [
      preference,
      colors,
      type,
      dark,
      reducedMotion,
      loaded,
      effectiveSystemFontScale,
      persistedUpdate,
      fontScale,
    ],
  );

  return (
    <AppThemeContext.Provider value={value}>{children}</AppThemeContext.Provider>
  );
}

export function useAppTheme(): AppThemeContextValue {
  const ctx = useContext(AppThemeContext);
  if (!ctx) {
    throw new Error('useAppTheme must be used inside AppThemeProvider');
  }
  return ctx;
}

export { DEFAULT_PREFERENCE, STORAGE_KEY as APPEARANCE_STORAGE_KEY };
