import React from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList, navigate } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { SettingRow } from '../../design/components/SettingRow';
import { TopBar, SectionHeader } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { PALETTE_LABELS } from '../../design/tokens';
import { IconName } from '../../design/icons';

type Props = NativeStackScreenProps<RootStackParamList, 'Settings'>;

interface DirectoryEntry {
  key: keyof RootStackParamList;
  titleKey: string;
  hintKey: string;
  icon: IconName;
  remote: boolean;
  testID: string;
}

const ACCOUNT_ENTRIES: DirectoryEntry[] = [
  { key: 'Auth', titleKey: 'settings.auth', hintKey: 'settings.authHint', icon: 'lock', remote: false, testID: 'settings.entry.auth' },
  { key: 'Appearance', titleKey: 'settings.appearance', hintKey: 'settings.appearanceHint', icon: 'sun', remote: false, testID: 'settings.entry.appearance' },
  { key: 'Notifications', titleKey: 'settings.notifications', hintKey: 'settings.notificationsHint', icon: 'bell', remote: false, testID: 'settings.entry.notifications' },
];

const NODE_ENTRIES: DirectoryEntry[] = [
  { key: 'Models', titleKey: 'settings.models', hintKey: 'settings.modelsHint', icon: 'device', remote: true, testID: 'settings.entry.models' },
  { key: 'SearchSettings', titleKey: 'settings.search', hintKey: 'settings.searchHint', icon: 'search', remote: true, testID: 'settings.entry.search' },
  { key: 'General', titleKey: 'settings.general', hintKey: 'settings.generalHint', icon: 'settings', remote: true, testID: 'settings.entry.general' },
  { key: 'Browser', titleKey: 'settings.browser', hintKey: 'settings.browserHint', icon: 'monitor', remote: true, testID: 'settings.entry.browser' },
  { key: 'Desktop', titleKey: 'settings.desktop', hintKey: 'settings.desktopHint', icon: 'monitor', remote: true, testID: 'settings.entry.desktop' },
  { key: 'Proxy', titleKey: 'settings.proxy', hintKey: 'settings.proxyHint', icon: 'link', remote: true, testID: 'settings.entry.proxy' },
  { key: 'Skills', titleKey: 'settings.skills', hintKey: 'settings.skillsHint', icon: 'files', remote: true, testID: 'settings.entry.skills' },
  { key: 'Mcp', titleKey: 'settings.mcp', hintKey: 'settings.mcpHint', icon: 'link', remote: true, testID: 'settings.entry.mcp' },
];

export function SettingsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const chat = useStore(services.chat.store);
  const { t, locale } = useI18n();
  const { colors, preference } = useAppTheme();
  const insets = useSafeAreaInsets();
  const connection = useStore(services.connection.connection);

  const sourceLabel = session ? t(`source.${session.ref.source}`) : '';
  const statusLine = session
    ? `${session.ref.label} · ${chat.streamStatus === 'open' ? t('common.connected') : t('accountDevices.currentConnection')}${sourceLabel ? ` · ${sourceLabel}` : ''}`
    : t('common.notConnected');

  const themeLabel =
    preference.mode === 'system'
      ? t('appearance.themeSystem')
      : preference.mode === 'light'
        ? t('appearance.themeLight')
        : t('appearance.themeDark');
  const appearanceValue = `${themeLabel} · ${PALETTE_LABELS[preference.palette][locale]}`;

  const nodeHintValue = (entry: DirectoryEntry): string => {
    if (!session) return t('settings.noNode');
    switch (entry.key) {
      case 'Models':
        return session.meta.model || t('models.currentModel');
      case 'SearchSettings':
        return t('search.title');
      case 'General':
        return t('settings.generalHint');
      case 'Browser':
      case 'Desktop':
        return t('settings.browserHint');
      case 'Proxy':
        return t('proxy.currentDirect').replace(/^当前状态：/, '').replace(/^Status:\s*/i, '');
      case 'Skills':
        return t('settings.skillsHint');
      case 'Mcp':
        return t('settings.mcpHint');
      default:
        return '';
    }
  };

  const go = (entry: DirectoryEntry) => {
    if (entry.remote && !session) return;
    (navigate as any)(entry.key);
  };

  return (
    <Screen testID="settings.screen">
      <TopBar
        title={t('settings.title')}
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
          else if (session) navigate('Chat');
        }}
        testID="settings.topbar"
      />
      <ScrollView contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}>
        <View style={{ paddingHorizontal: 16, paddingTop: 12, paddingBottom: 8 }}>
          <View
            style={{
              borderRadius: 16,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              padding: 14,
              flexDirection: 'row',
              alignItems: 'center',
              gap: 10,
            }}
          >
            <View style={{ flex: 1, minWidth: 0 }}>
              <AppText variant="formBody" weight="600" numberOfLines={1}>
                {session ? `${session.ref.label} · ${t('common.connected')}` : t('settings.noNode')}
              </AppText>
              <View style={{ height: 4 }} />
              {session ? (
                <AppText variant="caption" tone="secondary" numberOfLines={1}>
                  {statusLine}
                </AppText>
              ) : (
                <Notice
                  tone="warning"
                  message={`${t('settings.noNode')} · ${t('settings.noNodeHint')}`}
                  actionLabel={t('settings.connectNode')}
                  onAction={() => navigate('AccountDevices', { autoEnter: false })}
                  testID="settings.noNode"
                />
              )}
            </View>
            <Button
              variant="secondary"
              label={t('settings.switch')}
              compact
              onPress={() => navigate('AccountDevices', { autoEnter: false })}
              testID="settings.switch"
            />
          </View>
          {connection.error ? (
            <View style={{ marginTop: 8 }}>
              <Notice tone="error" message={connection.error} />
            </View>
          ) : null}
        </View>

        <SectionHeader title={t('settings.groupAccount')} />
        <View
          style={{
            marginHorizontal: 16,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          {ACCOUNT_ENTRIES.map((entry, index) => (
            <SettingRow
              key={entry.key}
              icon={entry.icon}
              title={t(entry.titleKey)}
              value={
                entry.key === 'Appearance'
                  ? appearanceValue
                  : entry.key === 'Auth'
                    ? t('settings.authHint')
                    : t('settings.notificationsHint')
              }
              onPress={() => go(entry)}
              testID={entry.testID}
              last={index === ACCOUNT_ENTRIES.length - 1}
            />
          ))}
        </View>

        <SectionHeader title={t('settings.groupNode')} />
        {!session ? (
          <View style={{ paddingHorizontal: 16, paddingBottom: 8 }}>
            <Notice
              tone="warning"
              message={`${t('settings.noNode')} · ${t('settings.noNodeHint')}`}
              actionLabel={t('settings.connectNode')}
              onAction={() => navigate('AccountDevices', { autoEnter: false })}
              testID="settings.remoteDisabledHint"
            />
          </View>
        ) : null}
        <View
          style={{
            marginHorizontal: 16,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
            opacity: session ? 1 : 0.55,
          }}
        >
          {NODE_ENTRIES.map((entry, index) => (
            <SettingRow
              key={entry.key}
              icon={entry.icon}
              title={t(entry.titleKey)}
              value={nodeHintValue(entry)}
              disabled={!session}
              onPress={() => go(entry)}
              testID={entry.testID}
              last={index === NODE_ENTRIES.length - 1}
            />
          ))}
        </View>

        <SectionHeader title="" />
        <View
          style={{
            marginHorizontal: 16,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          <SettingRow
            icon="info"
            title={t('settings.about')}
            onPress={() => navigate('About')}
            testID="settings.entry.about"
            last
          />
        </View>
        <Hairline />
        <View style={{ height: 8 }} />
      </ScrollView>
    </Screen>
  );
}

function prefCapitalize(value: string): string {
  return value.charAt(0).toUpperCase() + value.slice(1);
}
