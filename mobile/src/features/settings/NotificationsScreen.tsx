import React, { useEffect } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice, StatusLabel } from '../../design/components/Feedback';
import { SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { SettingsLocalBadge, SettingsPageShell } from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Notifications'>;

export function NotificationsScreen({ navigation }: Props) {
  const services = useServices();
  const settings = useStore(services.notifications.settings);
  const permission = useStore(services.notifications.permission);
  const foregroundActive = useStore(services.notifications.foregroundActive);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const isAndroid = services.capabilities.platform === 'android';
  const hasRemotePush = services.capabilities.hasRemotePush;

  useEffect(() => {
    void services.notifications.refreshPermission();
  }, [services]);

  const permissionLabel =
    permission === 'granted'
      ? t('notifications.granted')
      : permission === 'denied'
        ? t('notifications.denied')
        : t('notifications.notGranted');

  const request = async () => {
    await services.notifications.requestPermission();
  };

  const openSettings = async () => {
    const ok = await services.notifications.openSystemSettings();
    if (!ok) {
      // No toast system in shell; request permission remains available.
    }
  };

  const row = (
    title: string,
    subtitle: string | undefined,
    value: boolean,
    onValueChange: (next: boolean) => void,
    testID: string,
    disabled?: boolean,
    icon?: React.ReactNode,
  ) => (
    <View>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          minHeight: subtitle ? 68 : 52,
          paddingHorizontal: 16,
          paddingVertical: 8,
          gap: 10,
        }}
      >
        {icon ? <View style={{ width: 32 }}>{icon}</View> : null}
        <View style={{ flex: 1, minWidth: 0 }}>
          <AppText variant="formBody" weight="500">
            {title}
          </AppText>
          {subtitle ? (
            <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
              {subtitle}
            </AppText>
          ) : null}
        </View>
        <SwitchControl
          value={value}
          onValueChange={onValueChange}
          accessibilityLabel={title}
          testID={testID}
          disabled={disabled}
        />
      </View>
      <Hairline inset={icon ? 32 : 0} />
    </View>
  );

  return (
    <SettingsPageShell
      title={t('notifications.title')}
      onBack={() => navigation.goBack()}
      right={<SettingsLocalBadge />}
      testID="notifications.screen"
    >
      <AppText variant="caption" tone="tertiary" style={{ marginBottom: 10 }}>
        {t('notifications.description')}
      </AppText>

      <View
        style={{
          borderRadius: 16,
          borderWidth: 1,
          borderColor: colors.border,
          backgroundColor: colors.surface,
          padding: 14,
        }}
        testID="notifications.permissionCard"
      >
        <AppText variant="caption" tone="secondary">
          {t('notifications.systemPermission')}
        </AppText>
        <View style={{ flexDirection: 'row', alignItems: 'center', marginTop: 6, gap: 8 }}>
          <StatusLabel
            label={permissionLabel}
            tone={
              permission === 'granted'
                ? 'success'
                : permission === 'denied'
                  ? 'danger'
                  : 'warning'
            }
            testID="notifications.permissionStatus"
          />
          <View style={{ flex: 1 }} />
          {permission !== 'granted' ? (
            <Button
              variant="secondary"
              label={permission === 'denied' ? t('notifications.openSettings') : t('notifications.grantAction')}
              compact
              onPress={() =>
                void (permission === 'denied' ? openSettings() : request())
              }
              testID="notifications.requestPermission"
            />
          ) : (
            <Button
              variant="ghost"
              label={t('notifications.openSettings')}
              compact
              onPress={() => void openSettings()}
              testID="notifications.openSettings"
            />
          )}
        </View>
        {permission !== 'granted' ? (
          <AppText variant="caption" tone="tertiary" style={{ marginTop: 6 }}>
            {t('notifications.permissionDeniedHint')}
          </AppText>
        ) : null}
      </View>

      <View style={{ height: 14 }} />
      <View
        style={{
          borderRadius: 16,
          borderWidth: 1,
          borderColor: colors.border,
          backgroundColor: colors.surface,
          overflow: 'hidden',
        }}
      >
        {row(
          t('notifications.enable'),
          t('notifications.enableHint'),
          settings.enabled,
          next => void services.notifications.updateSettings({ enabled: next }),
          'notifications.enabled',
        )}
        {row(
          t('notifications.chatDone'),
          t('notifications.chatDoneDesc'),
          settings.enabled && settings.chatDone,
          next => void services.notifications.updateSettings({ chatDone: next }),
          'notifications.chatDone',
          !settings.enabled,
        )}
        {row(
          t('notifications.reminderDue'),
          t('notifications.reminderDueDesc'),
          settings.enabled && settings.reminderDue,
          next => void services.notifications.updateSettings({ reminderDue: next }),
          'notifications.reminderDue',
          !settings.enabled,
        )}
        {row(
          t('notifications.approvalWaiting'),
          t('notifications.approvalWaitingDesc'),
          settings.enabled && settings.approvalWaiting,
          next => void services.notifications.updateSettings({ approvalWaiting: next }),
          'notifications.approvalWaiting',
          !settings.enabled,
        )}
      </View>

      <View style={{ height: 14 }} />
      {isAndroid ? (
        <View
          style={{
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              minHeight: 68,
              paddingHorizontal: 16,
              paddingVertical: 8,
              gap: 10,
            }}
          >
            <View style={{ flex: 1 }}>
              <AppText variant="formBody" weight="500">
                {t('notifications.androidForeground')}
              </AppText>
              <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
                {t('notifications.androidForegroundHint')}
              </AppText>
              <AppText variant="caption" tone="tertiary" style={{ marginTop: 2 }}>
                {t('notifications.backgroundDesc')}
              </AppText>
            </View>
            <SwitchControl
              value={settings.androidBackground}
              onValueChange={next =>
                void services.notifications.updateSettings({ androidBackground: next })
              }
              accessibilityLabel={t('notifications.androidForeground')}
              testID="notifications.androidBackground"
            />
          </View>
        </View>
      ) : (
        <View
          style={{
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            padding: 14,
            gap: 6,
          }}
          testID="notifications.iosPush"
        >
          <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
            <AppText variant="formBody" weight="500" style={{ flex: 1 }}>
              {t('notifications.iosPush')}
            </AppText>
            <StatusLabel
              label={
                hasRemotePush
                  ? t('notifications.iosPushAvailable')
                  : t('notifications.iosPushUnconfigured')
              }
              tone={hasRemotePush ? 'success' : 'warning'}
            />
          </View>
          <AppText variant="caption" tone="tertiary">
            {t('notifications.iosSyncHint')}
          </AppText>
          {!hasRemotePush ? (
            <AppText variant="caption" tone="tertiary">
              {t('notifications.remoteUnavailable')}
            </AppText>
          ) : null}
        </View>
      )}
      <View style={{ height: 12 }} />
      <Notice
        tone={settings.enabled && settings.androidBackground && foregroundActive ? 'success' : 'info'}
        message={t('notifications.dedupeHint')}
      />
      <View style={{ height: 8, backgroundColor: colors.canvas }} />
      <ScrollView
        style={{ maxHeight: 1, opacity: 0, marginBottom: -insets.bottom }}
        pointerEvents="none"
      />
    </SettingsPageShell>
  );
}
