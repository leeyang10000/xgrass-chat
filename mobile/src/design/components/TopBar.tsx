import React from 'react';
import { View, Pressable } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useAppTheme } from '../ThemeProvider';
import { AppText } from './AppText';
import { Hairline, IconButton } from './Controls';
import { Icon, IconName } from '../icons';
import { useI18n } from '../i18n';

export interface TopBarProps {
  title?: string;
  subtitle?: string;
  onBack?: () => void;
  onMenu?: () => void;
  onTitlePress?: () => void;
  titleAccessibilityLabel?: string;
  right?: React.ReactNode;
  actions?: Array<{
    icon: IconName;
    label: string;
    onPress: () => void;
    testID?: string;
    disabled?: boolean;
  }>;
  /** Hide bottom hairline (chat root). */
  bare?: boolean;
  testID?: string;
  /** For root screens with top safe area. */
  applyTopInset?: boolean;
}

export function TopBar({
  title,
  subtitle,
  onBack,
  onMenu,
  onTitlePress,
  titleAccessibilityLabel,
  right,
  actions,
  bare = false,
  testID = 'topbar',
  applyTopInset = true,
}: TopBarProps) {
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const { t } = useI18n();
  const titleBlock = (
    <View style={{ flex: 1, minWidth: 0, justifyContent: 'center' }}>
      <AppText variant="navTitle" numberOfLines={1} ellipsizeMode="tail">
        {title}
      </AppText>
      {subtitle ? (
        <AppText variant="caption" tone="secondary" numberOfLines={1}>
          {subtitle}
        </AppText>
      ) : null}
    </View>
  );
  return (
    <View
      testID={testID}
      style={{
        paddingTop: applyTopInset ? insets.top : 0,
        backgroundColor: colors.canvas,
      }}
    >
      <View
        style={{
          minHeight: 56,
          flexDirection: 'row',
          alignItems: 'center',
          paddingHorizontal: 4,
        }}
      >
        {onBack ? (
          <IconButton
            icon="arrow-left"
            accessibilityLabel={t('action.back')}
            onPress={onBack}
            testID={testID ? `${testID}.back` : undefined}
          />
        ) : onMenu ? (
          <IconButton
            icon="menu"
            accessibilityLabel={t('chat.menu')}
            onPress={onMenu}
            testID={testID ? `${testID}.menu` : undefined}
          />
        ) : (
          <View style={{ width: onBack || onMenu ? 0 : 12 }} />
        )}
        {onTitlePress ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={titleAccessibilityLabel ?? `${title ?? ''} ${subtitle ?? ''}`.trim()}
            onPress={onTitlePress}
            hitSlop={6}
            style={({ pressed }) => ({
              flex: 1,
              minWidth: 0,
              minHeight: 48,
              justifyContent: 'center',
              paddingHorizontal: 4,
              borderRadius: 12,
              backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
            })}
          >
            {titleBlock}
          </Pressable>
        ) : (
          <View style={{ flex: 1, minWidth: 0, paddingHorizontal: 4 }}>{titleBlock}</View>
        )}
        {actions?.map(action => (
          <IconButton
            key={action.label}
            icon={action.icon}
            accessibilityLabel={action.label}
            onPress={action.onPress}
            testID={action.testID}
            disabled={action.disabled}
          />
        ))}
        {right}
      </View>
      {bare ? null : <Hairline />}
    </View>
  );
}

export function SectionHeader({
  title,
  right,
  hint,
}: {
  title: string;
  right?: React.ReactNode;
  hint?: string;
}) {
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        paddingHorizontal: 16,
        paddingTop: 20,
        paddingBottom: 6,
        backgroundColor: colors.canvas,
      }}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', flex: 1 }}>
          {title}
        </AppText>
        {right}
      </View>
      {hint ? (
        <AppText variant="caption" tone="tertiary" style={{ marginTop: 4 }}>
          {hint}
        </AppText>
      ) : null}
    </View>
  );
}

export function ScreenHeaderHint({
  icon = 'info',
  text,
  tone = 'secondary',
}: {
  icon?: IconName;
  text: string;
  tone?: 'secondary' | 'warning' | 'primary';
}) {
  const { colors } = useAppTheme();
  const color = tone === 'warning' ? colors.warning : tone === 'primary' ? colors.primary : colors.secondary;
  return (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'flex-start',
        gap: 8,
        paddingHorizontal: 16,
        paddingVertical: 10,
      }}
    >
      <Icon name={icon} size={18} color={color} />
      <AppText variant="caption" style={{ color, flex: 1 }}>
        {text}
      </AppText>
    </View>
  );
}
