import React from 'react';
import {
  Pressable,
  StyleProp,
  View,
  ViewStyle,
  ActivityIndicator,
} from 'react-native';
import { Icon, IconName } from '../icons';
import { useAppTheme } from '../ThemeProvider';
import { HIT_TARGET, RADII, SPACING } from '../tokens';
import { AppText } from './AppText';

export interface IconButtonProps {
  icon: IconName;
  accessibilityLabel: string;
  onPress?: () => void;
  testID?: string;
  disabled?: boolean;
  color?: string;
  size?: number;
  style?: StyleProp<ViewStyle>;
  selected?: boolean;
}

export function IconButton({
  icon,
  accessibilityLabel,
  onPress,
  testID,
  disabled = false,
  color,
  size = 22,
  style,
  selected,
}: IconButtonProps) {
  const { colors } = useAppTheme();
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel}
      accessibilityState={{ disabled, selected }}
      disabled={disabled}
      onPress={onPress}
      hitSlop={4}
      style={({ pressed }) => [
        {
          width: HIT_TARGET,
          height: HIT_TARGET,
          borderRadius: RADII.xl,
          alignItems: 'center',
          justifyContent: 'center',
          opacity: disabled ? 0.38 : 1,
          backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
        },
        style,
      ]}
    >
      <Icon name={icon} size={size} color={disabled ? colors.tertiary : color ?? colors.text} />
    </Pressable>
  );
}

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';

export interface ButtonProps {
  label: string;
  onPress?: () => void;
  variant?: ButtonVariant;
  disabled?: boolean;
  submitting?: boolean;
  submittingLabel?: string;
  testID?: string;
  icon?: IconName;
  style?: StyleProp<ViewStyle>;
  accessibilityLabel?: string;
  compact?: boolean;
  /** Keep 48 target even in narrow layouts; buttons wrap via parent layout. */
  fullWidth?: boolean;
}

export function Button({
  label,
  onPress,
  variant = 'primary',
  disabled = false,
  submitting = false,
  submittingLabel,
  testID,
  icon,
  style,
  accessibilityLabel,
  compact = false,
  fullWidth = false,
}: ButtonProps) {
  const { colors } = useAppTheme();
  const inactive = disabled || submitting;
  const palette: Record<ButtonVariant, { bg: string; pressed: string; fg: string; border?: string }> = {
    primary: {
      bg: colors.primary,
      pressed: colors.primaryPressed,
      fg: colors.onPrimary,
    },
    secondary: {
      bg: colors.surface,
      pressed: colors.surfaceStrong,
      fg: colors.text,
      border: colors.borderStrong,
    },
    ghost: {
      bg: 'transparent',
      pressed: colors.surfaceStrong,
      fg: colors.primary,
    },
    danger: {
      bg: colors.danger,
      pressed: colors.danger,
      fg: colors.dark ? '#3C0E0A' : '#FFFFFF',
    },
  };
  const p = palette[variant];
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel ?? label}
      accessibilityState={{ disabled: inactive, busy: submitting }}
      disabled={inactive}
      onPress={onPress}
      style={({ pressed }) => [
        {
          minHeight: compact ? 40 : 48,
          paddingHorizontal: compact ? 12 : 18,
          borderRadius: RADII.md,
          alignItems: 'center',
          justifyContent: 'center',
          flexDirection: 'row',
          gap: 8,
          backgroundColor: pressed ? p.pressed : p.bg,
          borderWidth: p.border ? 1 : 0,
          borderColor: p.border,
          opacity: disabled ? 0.42 : submitting ? 0.8 : 1,
          alignSelf: fullWidth ? 'stretch' : 'auto',
        },
        style,
      ]}
    >
      {submitting ? (
        <ActivityIndicator size="small" color={p.fg} />
      ) : icon ? (
        <Icon name={icon} size={18} color={p.fg} />
      ) : null}
      <AppText
        variant="button"
        style={{ color: p.fg, flexShrink: 1 }}
        numberOfLines={2}
      >
        {submitting ? submittingLabel ?? label : label}
      </AppText>
    </Pressable>
  );
}

export function TextButton({
  label,
  onPress,
  testID,
  color,
  disabled,
  accessibilityLabel,
}: {
  label: string;
  onPress?: () => void;
  testID?: string;
  color?: string;
  disabled?: boolean;
  accessibilityLabel?: string;
}) {
  const { colors } = useAppTheme();
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel ?? label}
      accessibilityState={{ disabled: Boolean(disabled) }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => ({
        minHeight: 40,
        paddingHorizontal: SPACING.sm,
        justifyContent: 'center',
        opacity: disabled ? 0.4 : 1,
        backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
        borderRadius: RADII.sm,
      })}
    >
      <AppText variant="formBody" style={{ color: color ?? colors.primary, fontWeight: '600' }}>
        {label}
      </AppText>
    </Pressable>
  );
}

/** A hairline using the device pixel width. */
export function Hairline({ inset = 0 }: { inset?: number }) {
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        height: 1,
        marginLeft: inset,
        backgroundColor: colors.border,
      }}
    />
  );
}
