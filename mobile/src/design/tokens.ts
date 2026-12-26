export type PaletteId =
  | 'neutral'
  | 'warm'
  | 'forest'
  | 'ocean'
  | 'dusk'
  | 'graphite';

export type ThemeMode = 'system' | 'light' | 'dark';
export type ThemeDarkness = 'light' | 'dark';

export interface ColorTokens {
  /** Page canvas (figure 03/04). */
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

const neutralLight: PaletteDefinition = {
  canvas: '#F6F8F7',
  surface: '#FFFFFF',
  surfaceStrong: '#EEF2EF',
  text: '#17241E',
  secondary: '#52635A',
  tertiary: '#5F7067',
  border: '#DCE4DF',
  borderStrong: '#C7D3CC',
  bubble: '#DFF3E7',
  primary: '#08764B',
  primaryPressed: '#065E3B',
  onPrimary: '#FFFFFF',
  primarySoft: '#E7F4ED',
  primaryBorder: '#B9DEC9',
  danger: '#B42318',
  dangerSoft: '#FDECEA',
  warning: '#8A5300',
  warningSoft: '#FFF4DE',
  success: '#08764B',
  successSoft: '#E7F4ED',
  codeBg: '#F1F4F2',
};

const neutralDark: PaletteDefinition = {
  canvas: '#101412',
  surface: '#1A211E',
  surfaceStrong: '#232C28',
  text: '#EDF4F0',
  secondary: '#B0BFB6',
  tertiary: '#98AAA0',
  border: '#34423A',
  borderStrong: '#45564C',
  bubble: '#183A2B',
  primary: '#74DCA7',
  primaryPressed: '#5EC78F',
  onPrimary: '#102619',
  primarySoft: '#173326',
  primaryBorder: '#2A5942',
  danger: '#FFB4AB',
  dangerSoft: '#3C1F1E',
  warning: '#F2C14E',
  warningSoft: '#3A2F16',
  success: '#74DCA7',
  successSoft: '#173326',
  codeBg: '#141A17',
};

const paletteDefinitions: Record<
  PaletteId,
  { light: PaletteDefinition; dark: PaletteDefinition }
> = {
  neutral: { light: neutralLight, dark: neutralDark },
  warm: {
    light: {
      canvas: '#F6EFDF',
      surface: '#FFFCF4',
      surfaceStrong: '#EDE1CC',
      text: '#251D14',
      secondary: '#6C5A45',
      tertiary: '#76624C',
      border: '#E6DBC7',
      borderStrong: '#D3C3A8',
      bubble: '#F0E6D2',
      primary: '#7A451A',
      primaryPressed: '#633614',
      onPrimary: '#FFFFFF',
      primarySoft: '#F3E6D1',
      primaryBorder: '#DDC7A3',
      danger: '#B42318',
      dangerSoft: '#FBE8E4',
      warning: '#8A5300',
      warningSoft: '#FAEED8',
      success: '#3F6220',
      successSoft: '#E8F0D8',
      codeBg: '#F5EEDF',
    },
    dark: {
      canvas: '#221B15',
      surface: '#2B221A',
      surfaceStrong: '#3A2E22',
      text: '#F2E9DC',
      secondary: '#B8A891',
      tertiary: '#A69580',
      border: '#3B2F24',
      borderStrong: '#4F4030',
      bubble: '#33291F',
      primary: '#E0B07A',
      primaryPressed: '#C9975F',
      onPrimary: '#2B1A0A',
      primarySoft: '#3A2B1C',
      primaryBorder: '#5A452C',
      danger: '#FFB4AB',
      dangerSoft: '#3F211E',
      warning: '#F2C14E',
      warningSoft: '#3A2F16',
      success: '#B4D58B',
      successSoft: '#2B3A1C',
      codeBg: '#2D241B',
    },
  },
  forest: {
    light: {
      canvas: '#E9EFE4',
      surface: '#FBFDF8',
      surfaceStrong: '#D8E4CE',
      text: '#16201A',
      secondary: '#4F6054',
      tertiary: '#5C6E60',
      border: '#D8E2CF',
      borderStrong: '#C0D0B3',
      bubble: '#E2EAD9',
      primary: '#315438',
      primaryPressed: '#27452D',
      onPrimary: '#FFFFFF',
      primarySoft: '#E2EFDF',
      primaryBorder: '#BCD3B9',
      danger: '#B42318',
      dangerSoft: '#FBE8E4',
      warning: '#7D4D00',
      warningSoft: '#F7EED6',
      success: '#315438',
      successSoft: '#E2EFDF',
      codeBg: '#EEF3E9',
    },
    dark: {
      canvas: '#171F18',
      surface: '#1D271E',
      surfaceStrong: '#2A362C',
      text: '#E8F0E8',
      secondary: '#A7B8A9',
      tertiary: '#93A695',
      border: '#2B362D',
      borderStrong: '#3E4F40',
      bubble: '#253027',
      primary: '#9ECBA4',
      primaryPressed: '#86B88D',
      onPrimary: '#102619',
      primarySoft: '#223528',
      primaryBorder: '#36533C',
      danger: '#FFB4AB',
      dangerSoft: '#3F211E',
      warning: '#F2C14E',
      warningSoft: '#3A2F16',
      success: '#9ECBA4',
      successSoft: '#223528',
      codeBg: '#20291F',
    },
  },
  ocean: {
    light: {
      canvas: '#E4EEF2',
      surface: '#FAFDFE',
      surfaceStrong: '#D3E4EA',
      text: '#102026',
      secondary: '#47616A',
      tertiary: '#536E77',
      border: '#D2E0E6',
      borderStrong: '#B7CCD5',
      bubble: '#DCE9EE',
      primary: '#244F5B',
      primaryPressed: '#1B3E48',
      onPrimary: '#FFFFFF',
      primarySoft: '#DCEEF4',
      primaryBorder: '#B4D3DE',
      danger: '#B42318',
      dangerSoft: '#FBE8E4',
      warning: '#7D4D00',
      warningSoft: '#F7EED6',
      success: '#244F5B',
      successSoft: '#DCEEF4',
      codeBg: '#EBF2F5',
    },
    dark: {
      canvas: '#131E23',
      surface: '#18262C',
      surfaceStrong: '#22323A',
      text: '#E6F1F5',
      secondary: '#A0B6BE',
      tertiary: '#8DA5AE',
      border: '#2C3D45',
      borderStrong: '#3C525D',
      bubble: '#1E323A',
      primary: '#7EC9DC',
      primaryPressed: '#66B4C8',
      onPrimary: '#062026',
      primarySoft: '#17303A',
      primaryBorder: '#2D5361',
      danger: '#FFB4AB',
      dangerSoft: '#3F211E',
      warning: '#F2C14E',
      warningSoft: '#3A2F16',
      success: '#7EC9DC',
      successSoft: '#17303A',
      codeBg: '#16242A',
    },
  },
  dusk: {
    light: {
      canvas: '#F2E9EE',
      surface: '#FDF9FB',
      surfaceStrong: '#E4D3DD',
      text: '#241820',
      secondary: '#65505C',
      tertiary: '#725C68',
      border: '#E3D5DD',
      borderStrong: '#CFBAC6',
      bubble: '#EBDFE6',
      primary: '#633A4E',
      primaryPressed: '#4F2E3E',
      onPrimary: '#FFFFFF',
      primarySoft: '#F4E3EC',
      primaryBorder: '#DFBFD0',
      danger: '#B42318',
      dangerSoft: '#FBE8E4',
      warning: '#7D4D00',
      warningSoft: '#F7EED6',
      success: '#4C3A60',
      successSoft: '#EAE1F1',
      codeBg: '#F5EDF2',
    },
    dark: {
      canvas: '#21181D',
      surface: '#2A1F25',
      surfaceStrong: '#392A32',
      text: '#F3E8EE',
      secondary: '#C2AAB6',
      tertiary: '#AD96A2',
      border: '#3A2B34',
      borderStrong: '#503D49',
      bubble: '#392A32',
      primary: '#E5B4CC',
      primaryPressed: '#CE9DB5',
      onPrimary: '#2A1420',
      primarySoft: '#3A2531',
      primaryBorder: '#5C3E50',
      danger: '#FFB4AB',
      dangerSoft: '#3F211E',
      warning: '#F2C14E',
      warningSoft: '#3A2F16',
      success: '#D7B6D9',
      successSoft: '#35243A',
      codeBg: '#281D23',
    },
  },
  graphite: {
    light: {
      canvas: '#E7EAEF',
      surface: '#FAFBFC',
      surfaceStrong: '#D6DDE6',
      text: '#141A22',
      secondary: '#4C5966',
      tertiary: '#586674',
      border: '#D7DDE4',
      borderStrong: '#BEC9D5',
      bubble: '#DFE4EA',
      primary: '#2E3746',
      primaryPressed: '#222A36',
      onPrimary: '#FFFFFF',
      primarySoft: '#E2E8EF',
      primaryBorder: '#C2CCD9',
      danger: '#B42318',
      dangerSoft: '#FBE8E4',
      warning: '#7D4D00',
      warningSoft: '#F7EED6',
      success: '#2E3746',
      successSoft: '#E2E8EF',
      codeBg: '#EEF1F5',
    },
    dark: {
      canvas: '#15181C',
      surface: '#1C2025',
      surfaceStrong: '#272C33',
      text: '#EDF1F5',
      secondary: '#A9B4C0',
      tertiary: '#95A1AE',
      border: '#2C333B',
      borderStrong: '#3F4852',
      bubble: '#262C33',
      primary: '#B8C7D9',
      primaryPressed: '#9FB1C6',
      onPrimary: '#111820',
      primarySoft: '#222A33',
      primaryBorder: '#3A4654',
      danger: '#FFB4AB',
      dangerSoft: '#3F211E',
      warning: '#F2C14E',
      warningSoft: '#3A2F16',
      success: '#B8C7D9',
      successSoft: '#222A33',
      codeBg: '#191D22',
    },
  },
};

export const BRAND_GREEN = '#07C160';

export function buildColors(
  dark: boolean,
  palette: PaletteId = 'neutral',
): AppColors {
  const def = paletteDefinitions[palette] ?? paletteDefinitions.neutral;
  const raw = dark ? def.dark : def.light;
  return {
    ...raw,
    brand: BRAND_GREEN,
    overlay: dark ? 'rgba(0,0,0,0.58)' : 'rgba(0,0,0,0.32)',
    scrimText: '#FFFFFF',
    focus: dark ? '#9CF0C6' : '#08764B',
    inputBg: raw.surface,
    dark,
    palette,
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

export const PALETTE_LABELS: Record<PaletteId, { zh: string; en: string }> = {
  neutral: { zh: '中性', en: 'Neutral' },
  warm: { zh: '暖色', en: 'Warm' },
  forest: { zh: '森林', en: 'Forest' },
  ocean: { zh: '海洋', en: 'Ocean' },
  dusk: { zh: '暮色', en: 'Dusk' },
  graphite: { zh: '石墨', en: 'Graphite' },
};
