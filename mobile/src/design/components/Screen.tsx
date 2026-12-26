import React from 'react';
import {
  ActivityIndicator,
  View,
  ViewStyle,
  StyleProp,
} from 'react-native';
import { useAppTheme } from '../ThemeProvider';
import { AppText } from './AppText';
import { useI18n } from '../i18n';

export interface ScreenProps {
  children: React.ReactNode;
  style?: StyleProp<ViewStyle>;
  testID?: string;
  /** Background override; defaults to canvas. */
  background?: string;
}

/**
 * Full-screen canvas. Safe-area padding is managed by `ScreenSafe` / TopBar
 * so the keyboard inset is counted once by the platform.
 */
export function Screen({ children, style, testID, background }: ScreenProps) {
  const { colors } = useAppTheme();
  return (
    <View
      testID={testID}
      style={[
        { flex: 1, backgroundColor: background ?? colors.canvas },
        style,
      ]}
    >
      {children}
    </View>
  );
}

export function LoadingPane({
  label,
  delay = 200,
  testID = 'state.loading',
}: {
  label?: string;
  delay?: number;
  testID?: string;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const [visible, setVisible] = React.useState(delay <= 0);
  React.useEffect(() => {
    if (delay <= 0) {
      setVisible(true);
      return;
    }
    const timer = setTimeout(() => setVisible(true), delay);
    return () => clearTimeout(timer);
  }, [delay]);
  if (!visible) return <View style={{ flex: 1 }} testID={`${testID}.pending`} />;
  return (
    <View
      testID={testID}
      style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24 }}
    >
      <ActivityIndicator size="small" color={colors.primary} />
      <AppText variant="caption" tone="secondary" style={{ marginTop: 12 }}>
        {label ?? t('settings.loading')}
      </AppText>
    </View>
  );
}

export function EmptyState({
  title,
  body,
  action,
  testID = 'state.empty',
  icon,
}: {
  title: string;
  body?: string;
  action?: React.ReactNode;
  testID?: string;
  icon?: React.ReactNode;
}) {
  const { colors } = useAppTheme();
  return (
    <View
      testID={testID}
      style={{ alignItems: 'center', paddingHorizontal: 24, paddingVertical: 32 }}
    >
      {icon ? <View style={{ marginBottom: 12 }}>{icon}</View> : null}
      <AppText variant="navTitle" style={{ textAlign: 'center' }}>
        {title}
      </AppText>
      {body ? (
        <AppText
          variant="formBody"
          tone="secondary"
          style={{ textAlign: 'center', marginTop: 8, maxWidth: 320 }}
        >
          {body}
        </AppText>
      ) : null}
      {action ? (
        <View style={{ marginTop: 16, flexDirection: 'row', flexWrap: 'wrap', gap: 8, justifyContent: 'center' }}>
          {action}
        </View>
      ) : null}
      <View
        pointerEvents="none"
        style={{ width: 0, height: 0, backgroundColor: colors.canvas }}
      />
    </View>
  );
}
