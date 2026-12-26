import React from 'react';
import {
  StyleProp,
  Text,
  TextProps,
  TextStyle,
  useWindowDimensions,
} from 'react-native';
import { useAppTheme } from '../ThemeProvider';
import { AppTypography } from '../tokens';

export type TextTone =
  | 'text'
  | 'secondary'
  | 'tertiary'
  | 'primary'
  | 'danger'
  | 'warning'
  | 'success'
  | 'onPrimary'
  | 'inverse';

export interface AppTextProps extends TextProps {
  variant?: keyof AppTypography;
  tone?: TextTone;
  mono?: boolean;
  /** Override the base font size from tokens (still scaled by system font scale). */
  size?: number;
  lineHeight?: number;
  weight?: TextStyle['fontWeight'];
  style?: StyleProp<TextStyle>;
}

export function AppText({
  variant = 'formBody',
  tone = 'text',
  mono = false,
  size,
  lineHeight,
  weight,
  style,
  children,
  ...rest
}: AppTextProps) {
  const { colors, type, systemFontScale } = useAppTheme();
  const window = useWindowDimensions();
  const scale =
    systemFontScale ||
    (Number.isFinite(window.fontScale) ? Math.min(2, Math.max(0.85, window.fontScale)) : 1);
  const token = type[variant];
  const baseSize = size ?? token.fontSize;
  const baseLineHeight = lineHeight ?? token.lineHeight;
  const toneColor: Record<TextTone, string> = {
    text: colors.text,
    secondary: colors.secondary,
    tertiary: colors.tertiary,
    primary: colors.primary,
    danger: colors.danger,
    warning: colors.warning,
    success: colors.success,
    onPrimary: colors.onPrimary,
    inverse: colors.scrimText,
  };
  return (
    <Text
      allowFontScaling={false}
      {...rest}
      style={[
        {
          color: toneColor[tone],
          fontSize: Math.round(baseSize * scale * 100) / 100,
          lineHeight: Math.round(baseLineHeight * scale * 100) / 100,
          fontWeight: weight ?? token.fontWeight,
          fontFamily: mono ? 'Menlo' : undefined,
        },
        style,
      ]}
    >
      {children}
    </Text>
  );
}
