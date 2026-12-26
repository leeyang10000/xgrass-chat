import React, { useEffect, useState } from 'react';
import { View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { AppText } from '../../design/components/AppText';
import { Hairline } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { BrandMark } from '../../design/icons';
import { SettingsPageShell } from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'About'>;

export function AboutScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const caps = services.capabilities;
  const [serverUrl, setServerUrl] = useState('');

  useEffect(() => {
    void services.connection.currentServerUrl().then(url => setServerUrl(url));
  }, [services]);

  const rows: Array<{ label: string; value: string; testID: string }> = [
    {
      label: t('about.appVersion'),
      value: `${caps.appVersion} (${caps.buildNumber})`,
      testID: 'about.version',
    },
    {
      label: t('about.appBuild'),
      value: caps.applicationId || 'top.xgrass.chat',
      testID: 'about.applicationId',
    },
    {
      label: t('about.appPlatform'),
      value: `${caps.platform === 'ios' ? 'iOS' : 'Android'} · ${caps.buildType === 'release' ? 'Release' : 'Debug'}`,
      testID: 'about.platform',
    },
    {
      label: t('about.serverAddress'),
      value: serverUrl || caps.serverUrl,
      testID: 'about.server',
    },
    {
      label: t('about.relayOrigin'),
      value: caps.relayWebOrigin,
      testID: 'about.relayOrigin',
    },
    {
      label: t('about.nodeProtocol'),
      value: session
        ? `${session.meta.protocolVersion} · ${session.meta.provider}/${session.meta.model}`
        : t('about.noNode'),
      testID: 'about.nodeModel',
    },
  ];

  const nodeRows: Array<{ label: string; value: string }> = session
    ? [
        { label: t('about.nodeId'), value: session.ref.harnessId },
        { label: t('about.nodePermission'), value: session.meta.permission || t('common.unknown') },
        { label: t('about.nodeWorkdir'), value: session.meta.workdir || t('common.unknown') },
      ]
    : [];

  return (
    <SettingsPageShell
      title={t('about.title')}
      onBack={() => navigation.goBack()}
      testID="about.screen"
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 12, marginVertical: 8 }}>
        <BrandMark size={44} />
        <View>
          <AppText variant="navTitle">{t('appName')}</AppText>
          <AppText variant="caption" tone="tertiary">
            {t('about.nativeClient')}
          </AppText>
        </View>
      </View>

      <View
        style={{
          marginTop: 12,
          borderRadius: 16,
          borderWidth: 1,
          borderColor: colors.border,
          backgroundColor: colors.surface,
          overflow: 'hidden',
        }}
      >
        {rows.map((row, index) => (
          <View key={row.testID}>
            <View
              style={{
                paddingHorizontal: 16,
                paddingVertical: 10,
                minHeight: 52,
                flexDirection: 'row',
                alignItems: 'center',
                gap: 12,
              }}
            >
              <AppText variant="formBody" tone="secondary" style={{ width: 132 }}>
                {row.label}
              </AppText>
              <AppText
                variant="formBody"
                selectable
                style={{ flex: 1, textAlign: 'right' }}
                testID={row.testID}
              >
                {row.value}
              </AppText>
            </View>
            {index < rows.length - 1 ? <Hairline inset={16} /> : null}
          </View>
        ))}
      </View>

      {nodeRows.length > 0 ? (
        <View
          style={{
            marginTop: 16,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          {nodeRows.map((row, index) => (
            <View key={row.label}>
              <View
                style={{
                  paddingHorizontal: 16,
                  paddingVertical: 10,
                  minHeight: 52,
                  flexDirection: 'row',
                  alignItems: 'center',
                  gap: 12,
                }}
              >
                <AppText variant="formBody" tone="secondary" style={{ width: 132 }}>
                  {row.label}
                </AppText>
                <AppText variant="formBody" selectable style={{ flex: 1, textAlign: 'right' }}>
                  {row.value}
                </AppText>
              </View>
              {index < nodeRows.length - 1 ? <Hairline inset={16} /> : null}
            </View>
          ))}
        </View>
      ) : null}

      <View style={{ height: 16 }} />
      <Notice tone="info" message={t('about.note1')} />
      <View style={{ height: 8 }} />
      <Notice tone="info" message={t('about.note2')} />
    </SettingsPageShell>
  );
}
