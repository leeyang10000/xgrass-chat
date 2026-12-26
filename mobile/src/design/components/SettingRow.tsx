import React from 'react';
import { Pressable, View } from 'react-native';
import { useAppTheme } from '../ThemeProvider';
import { RADII } from '../tokens';
import { AppText } from './AppText';
import { Hairline } from './Controls';
import { Icon, IconName } from '../icons';
import { useI18n } from '../i18n';

export interface SettingRowProps {
  title: string;
  subtitle?: string;
  value?: string;
  icon?: IconName;
  onPress?: () => void;
  right?: React.ReactNode;
  testID?: string;
  disabled?: boolean;
  danger?: boolean;
  last?: boolean;
  accessibilityLabel?: string;
}

export function SettingRow({
  title,
  subtitle,
  value,
  icon,
  onPress,
  right,
  testID,
  disabled,
  danger,
  last,
  accessibilityLabel,
}: SettingRowProps) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const content = (
    <>
      <View style={{ flexDirection: 'row', alignItems: 'center', minHeight: subtitle ? 68 : 52 }}>
        {icon ? (
          <View style={{ width: 32, alignItems: 'flex-start', justifyContent: 'center' }}>
            <Icon name={icon} size={20} color={danger ? colors.danger : colors.secondary} />
          </View>
        ) : null}
        <View style={{ flex: 1, minWidth: 0, paddingVertical: 10, paddingRight: 8 }}>
          <AppText
            variant="formBody"
            style={{ color: danger ? colors.danger : colors.text, fontWeight: '500' }}
            numberOfLines={2}
          >
            {title}
          </AppText>
          {subtitle ? (
            <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
              {subtitle}
            </AppText>
          ) : null}
        </View>
        {value ? (
          <AppText
            variant="formBody"
            tone="secondary"
            numberOfLines={1}
            style={{ maxWidth: 136, marginRight: 4 }}
          >
            {value}
          </AppText>
        ) : null}
        {right ?? (onPress ? <Icon name="chevron-right" size={18} color={colors.tertiary} /> : null)}
      </View>
      {!last ? <Hairline inset={icon ? 32 : 0} /> : null}
    </>
  );
  if (!onPress) {
    return (
      <View testID={testID} style={{ paddingHorizontal: 16, opacity: disabled ? 0.5 : 1 }}>
        {content}
      </View>
    );
  }
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={accessibilityLabel ?? `${title}${value ? ` ${value}` : ''}${subtitle ? ` ${subtitle}` : ''}`}
      accessibilityHint={!right ? t('action.open') : undefined}
      accessibilityState={{ disabled: Boolean(disabled) }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => ({
        paddingHorizontal: 16,
        backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
        opacity: disabled ? 0.45 : 1,
      })}
    >
      {content}
    </Pressable>
  );
}

export function ActionRow({
  icon,
  label,
  onPress,
  testID,
  disabled,
  tone,
}: {
  icon: IconName;
  label: string;
  onPress: () => void;
  testID?: string;
  disabled?: boolean;
  tone?: 'primary' | 'danger' | 'text';
}) {
  const { colors } = useAppTheme();
  const color =
    tone === 'danger' ? colors.danger : tone === 'primary' ? colors.primary : colors.text;
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled: Boolean(disabled) }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => ({
        minHeight: 48,
        paddingHorizontal: 16,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 10,
        backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
        opacity: disabled ? 0.45 : 1,
      })}
    >
      <Icon name={icon} size={20} color={color} />
      <AppText variant="formBody" style={{ color, fontWeight: '500', flex: 1 }}>
        {label}
      </AppText>
    </Pressable>
  );
}
