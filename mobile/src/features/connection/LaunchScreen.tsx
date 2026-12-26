import React, { useEffect, useRef, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { resetToAccountDevices, resetToChat } from '../../app/navigation';
import { useAccountState, useConnectionUi, useCurrentSession, useServices } from '../../app/AppContext';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { BrandMark } from '../../design/icons';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'Launch'>;

export function LaunchScreen({ navigation }: Props) {
  const services = useServices();
  const account = useAccountState();
  const session = useCurrentSession();
  const connection = useConnectionUi();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [booting, setBooting] = useState(true);
  const decided = useRef(false);

  useEffect(() => {
    let mounted = true;
    services
      .bootstrap()
      .catch(() => undefined)
      .finally(() => {
        if (mounted) setBooting(false);
      });
    return () => {
      mounted = false;
      decided.current = false;
    };
  }, [services]);

  const restoring =
    booting ||
    account.restoring ||
    account.busy ||
    connection.connectingKey != null;

  useEffect(() => {
    if (restoring || decided.current) return;
    decided.current = true;
    if (session) {
      resetToChat();
      return;
    }
    if (!account.hasSession) {
      navigation.reset({ index: 0, routes: [{ name: 'Login' }] });
      return;
    }
    if (account.error) return; // show restore-failure view
    if (account.keysLoading) {
      decided.current = false;
      return;
    }
    if (account.keys.length === 0 || account.keys.length > 1 || account.targetHarnessId) {
      resetToAccountDevices();
      return;
    }
    if (account.keys.length === 1) {
      // Auto-connect was attempted; if it failed, account.error or connection error is set.
      if (connection.error) return;
      resetToAccountDevices();
    }
  }, [restoring, session, account, connection, navigation]);

  if (restoring) {
    return (
      <Screen testID="launch.checking">
        <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center' }}>
          <BrandMark size={48} />
          <View style={{ height: 16 }} />
          <AppText variant="navTitle">{t('appName')}</AppText>
          <View style={{ height: 8 }} />
          <AppText variant="formBody" tone="secondary">
            {t('launch.checking')}
          </AppText>
        </View>
      </Screen>
    );
  }

  const errorMessage = account.error || connection.error || t('launch.restoreFailed');
  return (
    <Screen testID="launch.failed">
      <ScrollView
        contentContainerStyle={{
          flexGrow: 1,
          alignItems: 'center',
          justifyContent: 'center',
          padding: 24,
          paddingTop: insets.top + 24,
          paddingBottom: insets.bottom + 24,
        }}
      >
        <BrandMark size={48} />
        <View style={{ height: 16 }} />
        <Notice
          tone="error"
          message={errorMessage}
          testID="launch.failed.notice"
        />
        <View style={{ height: 16 }} />
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8, justifyContent: 'center' }}>
          <Button
            label={t('action.retry')}
            onPress={() => {
              decided.current = false;
              void services.connection.retryRestore();
            }}
            testID="launch.retry"
          />
          <Button
            variant="secondary"
            label={t('launch.otherWays')}
            onPress={() => {
              decided.current = true;
              navigation.navigate('OtherConnections');
            }}
            testID="launch.otherWays"
          />
          <Button
            variant="ghost"
            label={t('launch.logout')}
            onPress={() => {
              decided.current = true;
              void services.connection.logout().then(() => {
                navigation.reset({ index: 0, routes: [{ name: 'Login' }] });
              });
            }}
            testID="launch.logout"
          />
        </View>
        {account.targetLabel ? (
          <AppText variant="caption" tone="secondary" style={{ marginTop: 16 }}>
            {account.targetLabel}
          </AppText>
        ) : null}
        <View style={{ height: 8, backgroundColor: colors.canvas }} />
      </ScrollView>
    </Screen>
  );
}

// Keep LoadingPane referenced for design parity.
void LoadingPane;
