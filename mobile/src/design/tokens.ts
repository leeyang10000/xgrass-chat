export type PaletteId = 'neutral';

export type ThemeMode = 'system' | 'light' | 'dark';
export type ThemeDarkness = 'light' | 'dark';

export interface ColorTokens {
  /** Page canvas (Orca light/dark). */
  canvas: string;
  /** Cards, fields, panels. */
  surface: string;
  /** Subtle raised/selected surface. */
  surfaceStrong: string;
  text: string;
  secondary: string;
  tertiary: string;
  border: string;
  borderStrong: string;
  bubble: string;
  primary: string;
  primaryPressed: string;
  onPrimary: string;
  primarySoft: string;
  primaryBorder: string;
  danger: string;
  dangerSoft: string;
  warning: string;
  warningSoft: string;
  success: string;
  successSoft: string;
  brand: string;
  codeBg: string;
  overlay: string;
  focus: string;
  inputBg: string;
  scrimText: string;
}

export interface AppColors extends ColorTokens {
  dark: boolean;
  palette: PaletteId;
}

export const SPACING = {
  xs: 4,
  sm: 8,
  md: 12,
  lg: 16,
  xl: 20,
  xxl: 24,
  xxxl: 32,
} as const;

export const RADII = {
  sm: 8,
  md: 12,
  lg: 16,
  xl: 24,
  pill: 999,
} as const;

export const HIT_TARGET = 48;
export const ICON_SIZE = 22;

export const FONT_SIZE_MIN = 12;
export const FONT_SIZE_MAX = 20;
export const FONT_SIZE_DEFAULT = 16;

export const FONT_FAMILY = {
  /** System font on each platform. */
  sans: undefined as string | undefined,
  mono: 'Menlo',
} as const;

interface PaletteDefinition {
  canvas: string;
  surface: string;
  surfaceStrong: string;
  text: string;
  secondary: string;
  tertiary: string;
  border: string;
  borderStrong: string;
  bubble: string;
  primary: string;
  primaryPressed: string;
  onPrimary: string;
  primarySoft: string;
  primaryBorder: string;
  danger: string;
  dangerSoft: string;
  warning: string;
  warningSoft: string;
  success: string;
  successSoft: string;
  codeBg: string;
}

// Orca default light canvas. Palette presets were retired; there is only the
// single neutral light/dark pair.
const light: PaletteDefinition = {
  canvas: '#FFFFFF',
  surface: '#FFFFFF',
  surfaceStrong: '#F5F5F5',
  text: '#0A0A0A',
  secondary: '#696969',
  tertiary: '#696969',
  border: '#E5E5E5',
  borderStrong: '#D4D4D4',
  bubble: '#F0F0F0',
  primary: '#171717',
  primaryPressed: '#262626',
  onPrimary: '#FAFAFA',
  primarySoft: '#E4EEFB',
  primaryBorder: '#B4D1F2',
  danger: '#E40014',
  dangerSoft: '#FDECEA',
  warning: '#CA8A04',
  warningSoft: '#FFF4DE',
  success: '#147638',
  successSoft: '#E7F4ED',
  codeBg: '#F6F6F6',
};

const dark: PaletteDefinition = {
  canvas: '#0A0A0A',
  surface: '#171717',
  surfaceStrong: '#262626',
  text: '#F0F0F0',
  secondary: '#ACACAC',
  tertiary: '#ACACAC',
  border: '#FFFFFF12',
  borderStrong: '#FFFFFF24',
  bubble: '#2C2C2C',
  primary: '#E5E5E5',
  primaryPressed: '#D4D4D4',
  onPrimary: '#171717',
  primarySoft: '#1C2633',
  primaryBorder: '#4A6588',
  danger: '#FF6568',
  dangerSoft: '#3C1F1E',
  warning: '#EAB308',
  warningSoft: '#3A2F16',
  success: '#86EFAC',
  successSoft: '#1C2E22',
  codeBg: '#1E1E1E',
};

export const BRAND_GREEN = '#07C160';

export function buildColors(
  isDark: boolean,
  _palette: PaletteId = 'neutral',
): AppColors {
  const raw = isDark ? dark : light;
  return {
    ...raw,
    brand: BRAND_GREEN,
    overlay: isDark ? 'rgba(0,0,0,0.68)' : 'rgba(0,0,0,0.55)',
    scrimText: '#FFFFFF',
    focus: isDark ? '#737373' : '#A1A1A1',
    inputBg: raw.surface,
    dark: isDark,
    palette: 'neutral',
  };
}

export interface AppTypography {
  pageTitle: TextStyleToken;
  navTitle: TextStyleToken;
  chatBody: TextStyleToken;
  formBody: TextStyleToken;
  caption: TextStyleToken;
  code: TextStyleToken;
  button: TextStyleToken;
  label: TextStyleToken;
}

export interface TextStyleToken {
  fontSize: number;
  lineHeight: number;
  fontWeight: '400' | '500' | '600' | '700';
}

export function buildTypography(appFontSize: number): AppTypography {
  const size = Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, appFontSize));
  const scale = size / FONT_SIZE_DEFAULT;
  const s = (base: number, min = 11) => Math.max(min, Math.round(base * scale));
  return {
    pageTitle: { fontSize: s(24, 18), lineHeight: s(32, 26), fontWeight: '600' },
    navTitle: { fontSize: s(17, 14), lineHeight: s(24, 20), fontWeight: '600' },
    chatBody: { fontSize: size, lineHeight: Math.round(size * 25 / 16), fontWeight: '400' },
    formBody: {
      fontSize: s(15, 13),
      lineHeight: Math.round(s(15, 13) * 22 / 15),
      fontWeight: '400',
    },
    caption: {
      fontSize: Math.max(11, s(13, 11)),
      lineHeight: Math.max(16, s(19, 15)),
      fontWeight: '400',
    },
    code: { fontSize: Math.max(11, s(13, 11)), lineHeight: Math.max(17, s(20, 16)), fontWeight: '400' },
    button: { fontSize: s(15, 13), lineHeight: s(22, 18), fontWeight: '600' },
    label: { fontSize: s(14, 12), lineHeight: s(20, 17), fontWeight: '500' },
  };
}