import React, { useEffect, useMemo, useState } from 'react';
import { RefreshControl, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList, resetToChat } from '../../app/navigation';
import {
  useAccountState,
  useConnectionUi,
  useCurrentSession,
  useServices,
} from '../../app/AppContext';
import { useStore } from '../../core/store';
import { dedupeClaimedKeys } from '../../core/accountDeviceSelector';
import { ClaimedKey, claimDisplayName } from '../../core/models';
import { Screen, EmptyState, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, IconButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, Sheet, StatusLabel } from '../../design/components/Feedback';
import { SettingRow, ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'AccountDevices'>;

export function AccountDevicesScreen({ navigation, route }: Props) {
  const services = useServices();
  const account = useAccountState();
  const connection = useConnectionUi();
  const session = useCurrentSession();
  const bindings = useStore(services.connection.bindings);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [menuOpen, setMenuOpen] = useState(false);
  const [logoutOpen, setLogoutOpen] = useState(false);
  const [loggingOut, setLoggingOut] = useState(false);
  const autoEnter = route.params?.autoEnter === true;

  useEffect(() => {
    void services.connection.refreshServerStatus();
    services.connection.startLanScan('account-devices');
    return () => {
      services.connection.stopLanScan('account-devices');
    };
  }, [services]);

  useEffect(() => {
    if (autoEnter && session) resetToChat();
  }, [autoEnter, session]);

  const uniqueKeys = useMemo(() => dedupeClaimedKeys(account.keys), [account.keys]);

  const sourceLabel = (key: ClaimedKey): string => {
    if (session && session.ref.harnessId === key.harnessId) return t('accountDevices.connected');
    if (key.relayStatus === 'disabled' || key.relayStatus === 'unsupported') {
      return t('accountDevices.lanOnly');
    }
    if (key.relayEndpoint || key.relayStatus === 'ready' || !key.relayStatus) {
      return t('accountDevices.relayReady');
    }
    if (key.relayStatus === 'offline' || key.relayStatus === 'revoked') {
      return t('accountDevices.lanOnly');
    }
    return t('accountDevices.lanOnly');
  };

  const connectKey = async (key: ClaimedKey) => {
    const outcome = await services.connection.connectClaimedNode(key);
    if (outcome.kind === 'success') resetToChat();
  };

  const logout = async () => {
    setLoggingOut(true);
    await services.connection.logout();
    setLoggingOut(false);
    setLogoutOpen(false);
    navigation.reset({ index: 0, routes: [{ name: 'Login' }] });
  };

  const sessionLabel = session
    ? `${session.ref.label} · ${t(`source.${session.ref.source}`)}`
    : t('common.notConnected');

  const serverKnown = account.serverReachable != null;
  return (
    <Screen testID="accountDevices.screen">
      <TopBar
        title={t('accountDevices.title')}
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
          else if (session) resetToChat();
          else navigation.replace('Login');
        }}
        right={
          <IconButton
            icon="more"
            accessibilityLabel={t('action.more')}
            onPress={() => setMenuOpen(true)}
            testID="accountDevices.more"
          />
        }
        testID="accountDevices.topbar"
      />
      <ScrollView
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
        refreshControl={
          <RefreshControl
            refreshing={account.keysLoading}
            onRefresh={() => void services.connection.refreshKeys()}
            tintColor={colors.primary}
          />
        }
      >
        <View style={{ paddingHorizontal: 16, paddingTop: 12, paddingBottom: 8 }}>
          <AppText variant="navTitle" numberOfLines={1} testID="accountDevices.email">
            {account.user?.email ?? ''}
          </AppText>
          <View style={{ marginTop: 4, flexDirection: 'row', alignItems: 'center', gap: 10 }}>
            <StatusLabel
              label={
                !serverKnown
                  ? '…'
                  : account.serverReachable
                    ? t('accountDevices.serverReachable')
                    : t('accountDevices.serverUnreachable')
              }
              tone={!serverKnown ? 'neutral' : account.serverReachable ? 'success' : 'danger'}
              testID="accountDevices.serverStatus"
            />
            {account.serverHealthError ? (
              <AppText variant="caption" tone="danger" numberOfLines={1} style={{ flex: 1 }}>
                {account.serverHealthError}
              </AppText>
            ) : null}
          </View>
          <View style={{ marginTop: 12 }}>
            <AppText variant="caption" tone="secondary">
              {t('accountDevices.currentConnection')}
            </AppText>
            <AppText variant="formBody" style={{ marginTop: 2 }} testID="accountDevices.current">
              {sessionLabel}
            </AppText>
          </View>
        </View>

        {account.notice ? (
          <View style={{ paddingHorizontal: 16, marginBottom: 8 }}>
            <Notice tone="info" message={account.notice} testID="accountDevices.notice" />
          </View>
        ) : null}
        {account.error ? (
          <View style={{ paddingHorizontal: 16, marginBottom: 8 }}>
            <Notice
              tone="error"
              message={account.error}
              actionLabel={account.keysError || account.restoring ? t('action.retry') : undefined}
              onAction={() => void services.connection.retryRestore()}
              testID="accountDevices.error"
            />
          </View>
        ) : null}
        {connection.error ? (
          <View style={{ paddingHorizontal: 16, marginBottom: 8 }}>
            <Notice tone="error" message={connection.error} testID="accountDevices.connectionError" />
          </View>
        ) : null}
        {account.targetLabel ? (
          <View style={{ paddingHorizontal: 16, marginBottom: 8 }}>
            <Notice
              tone="warning"
              message={t('accountDevices.targetConnecting', {
                name: account.targetLabel,
                via: t('accountDevices.viaRelay'),
              })}
              testID="accountDevices.target"
            />
          </View>
        ) : null}

        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: 4,
          }}
        >
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {t('accountDevices.accountDevices')}
          </AppText>
          <Button
            variant="ghost"
            label={t('action.refresh')}
            icon="refresh"
            compact
            onPress={() => void services.connection.refreshKeys()}
            disabled={account.keysLoading}
            testID="accountDevices.refresh"
          />
        </View>

        {account.keysLoading && uniqueKeys.length === 0 ? (
          <LoadingPane label={t('settings.loading')} testID="accountDevices.loading" />
        ) : account.keysError ? (
          <View style={{ paddingHorizontal: 16, marginBottom: 8 }}>
            <Notice
              tone="error"
              message={account.keysError}
              actionLabel={t('action.retry')}
              onAction={() => void services.connection.refreshKeys()}
              testID="accountDevices.keysError"
            />
          </View>
        ) : uniqueKeys.length === 0 ? (
          <EmptyState
            title={t('accountDevices.noKeysTitle')}
            body={accountDevicesBody(t)}
            testID="accountDevices.empty"
          />
        ) : (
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
            {uniqueKeys.map((key, index) => {
              const connecting = connection.connectingKey === key.id;
              const connected = session?.ref.harnessId === key.harnessId;
              return (
                <View key={key.id}>
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      minHeight: 68,
                      paddingLeft: 16,
                      paddingRight: 12,
                      paddingVertical: 10,
                      gap: 8,
                    }}
                  >
                    <View style={{ flex: 1, minWidth: 0 }}>
                      <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                        {claimDisplayName(key)}
                      </AppText>
                      <View style={{ marginTop: 4 }}>
                        <StatusLabel
                          label={sourceLabel(key)}
                          tone={connected ? 'success' : key.relayStatus === 'ready' ? 'primary' : 'neutral'}
                          testID={`accountDevices.row.${key.id}.status`}
                        />
                      </View>
                    </View>
                    {connecting ? (
                      <Button
                        variant="secondary"
                        label={t('accountDevices.cancelConnect')}
                        compact
                        onPress={() => services.connection.cancelConnect(key.id)}
                        testID={`accountDevices.row.${key.id}.cancel`}
                      />
                    ) : connected ? (
                      <AppText variant="caption" tone="success" style={{ fontWeight: '600' }}>
                        {t('accountDevices.connected')}
                      </AppText>
                    ) : (
                      <Button
                        variant="secondary"
                        label={
                          connection.connectingKey != null
                            ? t('action.connecting')
                            : t('action.connect')
                        }
                        compact
                        disabled={connection.connectingKey != null}
                        onPress={() => void connectKey(key)}
                        testID={`connection.device.connect.${key.id}`}
                      />
                    )}
                  </View>
                  {index < uniqueKeys.length - 1 ? <Hairline inset={16} /> : null}
                </View>
              );
            })}
          </View>
        )}

        {connection.connectingKey != null ? (
          <View style={{ paddingHorizontal: 16, marginTop: 10 }}>
            <Notice
              tone="info"
              message={`${connection.connectingLabel ?? t('action.connecting')}…`}
              actionLabel={t('accountDevices.cancelConnect')}
              onAction={() => services.connection.cancelConnect(connection.connectingKey!)}
              testID="accountDevices.connecting"
            />
          </View>
        ) : null}

        <View style={{ marginTop: 16, marginHorizontal: 16, flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
          <Button
            variant="secondary"
            label={t('accountDevices.claimKey')}
            icon="link"
            onPress={() => navigation.navigate('Auth')}
            testID="accountDevices.claimKey"
          />
          <Button
            variant="secondary"
            label={t('accountDevices.otherWays')}
            icon="wifi"
            onPress={() => navigation.navigate('OtherConnections')}
            testID="accountDevices.otherWays"
          />
          <Button
            variant="secondary"
            label={t('accountDevices.settings')}
            icon="settings"
            onPress={() => navigation.navigate('Settings')}
            testID="accountDevices.settings"
          />
        </View>

        <View style={{ marginTop: 16 }}>
          <AppText variant="caption" tone="tertiary" style={{ paddingHorizontal: 16 }}>
            {t('accountDevices.keysEmptyHint')}
          </AppText>
        </View>
        <View style={{ height: 8, backgroundColor: colors.canvas }} />
        <SettingRow
          title={t('accountDevices.otherWays')}
          subtitle={
            bindings.length > 0
              ? t(`source.lan`) + ` / ${t(`source.manual`)}`
              : t('otherConnections.manualDirect')
          }
          icon="wifi"
          onPress={() => navigation.navigate('OtherConnections')}
          testID="accountDevices.bindings"
        />
      </ScrollView>

      <Sheet
        visible={menuOpen}
        onClose={() => setMenuOpen(false)}
        title={t('action.more')}
        testID="accountDevices.menu"
      >
        <ActionRow
          icon="user"
          label={t('accountDevices.logout')}
          tone="danger"
          onPress={() => {
            setMenuOpen(false);
            setLogoutOpen(true);
          }}
          testID="accountDevices.logout"
        />
      </Sheet>
      <ConfirmDialog
        visible={logoutOpen}
        title={t('accountDevices.logoutTitle')}
        body={t('accountDevices.logoutBody')}
        confirmLabel={t('accountDevices.logout')}
        destructive
        submitting={loggingOut}
        onConfirm={() => void logout()}
        onCancel={() => setLogoutOpen(false)}
        testID="accountDevices.logoutConfirm"
      />
    </Screen>
  );
}

function accountDevicesBody(t: (key: string) => string): string {
  return `${t('accountDevices.noKeysBody')} · ${t('login.lanOrManual')}`;
}
