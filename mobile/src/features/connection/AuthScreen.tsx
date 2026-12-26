import React, { useEffect, useMemo, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import {
  useAccountState,
  useCurrentSession,
  useServices,
} from '../../app/AppContext';
import { useStore } from '../../core/store';
import { dedupeClaimedKeys } from '../../core/accountDeviceSelector';
import { claimDisplayName } from '../../core/models';
import { Screen, EmptyState, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, StatusLabel } from '../../design/components/Feedback';
import { Field } from '../../design/components/Field';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'Auth'>;

export function AuthScreen({ navigation }: Props) {
  const services = useServices();
  const account = useAccountState();
  const session = useCurrentSession();
  const bindings = useStore(services.connection.bindings);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [claimKey, setClaimKey] = useState('');
  const [claimError, setClaimError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [claiming, setClaiming] = useState(false);
  const [forgetTarget, setForgetTarget] = useState<typeof bindings[number] | null>(null);

  useEffect(() => {
    if (account.hasSession) void services.connection.refreshKeys();
  }, [services, account.hasSession]);

  const uniqueKeys = useMemo(() => dedupeClaimedKeys(account.keys), [account.keys]);

  const claim = async () => {
    if (!account.hasSession) {
      setNotice({ tone: 'error', message: t('auth.loginRequired') });
      return;
    }
    if (!claimKey.trim()) {
      setClaimError(t('common.required'));
      return;
    }
    setClaiming(true);
    setClaimError(null);
    setNotice(null);
    try {
      const error = await services.connection.claimKey(claimKey);
      if (error) {
        setNotice({ tone: 'error', message: error });
        return;
      }
      setClaimKey('');
      setNotice({ tone: 'success', message: t('auth.claimedSuccess') });
    } finally {
      setClaiming(false);
    }
  };

  const relayStatusLabel = (relayStatus: string | null, relayEndpoint: string | null): string => {
    if (relayEndpoint || relayStatus === 'ready' || !relayStatus) return t('accountDevices.relayReady');
    if (relayStatus === 'offline') return t('accountDevices.lanOnly');
    if (relayStatus === 'revoked') return t('accountDevices.lanOnly');
    if (relayStatus === 'disabled' || relayStatus === 'unsupported') return t('accountDevices.lanOnly');
    return relayStatus;
  };

  return (
    <Screen testID="auth.screen">
      <TopBar title={t('auth.title')} onBack={() => navigation.goBack()} testID="auth.topbar" />
      <ScrollView
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
        keyboardShouldPersistTaps="handled"
      >
        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingHorizontal: 16,
            paddingTop: 12,
          }}
        >
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {t('auth.accountSection')}
          </AppText>
          {account.hasSession ? (
            <TextButton
              label={t('action.refresh')}
              onPress={() => void services.connection.refreshKeys()}
              testID="auth.refresh"
              disabled={account.keysLoading}
            />
          ) : null}
        </View>
        {account.hasSession ? (
          <View style={{ paddingHorizontal: 16, paddingTop: 4 }}>
            <AppText variant="formBody" testID="auth.email">
              {account.user?.email ?? ''}
            </AppText>
            {notice ? (
              <View style={{ marginTop: 10 }}>
                <Notice
                  tone={notice.tone}
                  message={notice.message}
                  testID="auth.notice"
                />
              </View>
            ) : null}
            <View style={{ marginTop: 8 }}>
              <Field
                label={t('auth.nodeApiKey')}
                value={claimKey}
                onChangeText={text => {
                  setClaimKey(text);
                  setClaimError(null);
                }}
                placeholder={t('auth.claimPlaceholder')}
                hint={t('auth.nodeKeyHiddenHint')}
                secret
                autoCapitalize="none"
                autoCorrect={false}
                error={claimError}
                editable={!claiming}
                testID="auth.claimKey"
              />
              <View style={{ flexDirection: 'row', justifyContent: 'flex-end' }}>
                <Button
                  label={t('auth.claim')}
                  onPress={() => void claim()}
                  submitting={claiming}
                  submittingLabel={t('action.connecting')}
                  testID="auth.claimSubmit"
                />
              </View>
            </View>
          </View>
        ) : (
          <View style={{ paddingHorizontal: 16, paddingTop: 8 }}>
            <Notice
              tone="info"
              message={t('auth.loginRequired')}
              testID="auth.loginRequired"
            />
            <View style={{ marginTop: 8 }}>
              <Button
                label={t('auth.loginAccount')}
                icon="user"
                onPress={() => navigation.navigate('Login')}
                testID="auth.login"
                compact
              />
            </View>
          </View>
        )}

        <View style={{ height: 16 }} />
        <View style={{ paddingHorizontal: 16 }}>
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {t('auth.claimedNodes')}
          </AppText>
        </View>
        {account.keysLoading && uniqueKeys.length === 0 ? (
          <LoadingPane label={t('settings.loading')} testID="auth.loading" />
        ) : !account.hasSession ? null : uniqueKeys.length === 0 ? (
          <EmptyState
            title={t('accountDevices.noKeysTitle')}
            body={accountDevicesHint(t)}
            testID="auth.claimedEmpty"
          />
        ) : (
          <View
            style={{
              marginHorizontal: 16,
              marginTop: 8,
              borderRadius: 16,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              overflow: 'hidden',
            }}
          >
            {uniqueKeys.map((key, index) => (
              <View key={key.id}>
                <View
                  style={{
                    flexDirection: 'row',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    minHeight: 56,
                    paddingHorizontal: 16,
                    paddingVertical: 8,
                    gap: 8,
                  }}
                >
                  <View style={{ flex: 1, minWidth: 0 }}>
                    <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                      {claimDisplayName(key)}
                    </AppText>
                  </View>
                  <StatusLabel
                    label={relayStatusLabel(key.relayStatus, key.relayEndpoint)}
                    tone={key.relayEndpoint ? 'primary' : 'neutral'}
                  />
                </View>
                {index < uniqueKeys.length - 1 ? <Hairline inset={16} /> : null}
              </View>
            ))}
          </View>
        )}

        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingHorizontal: 16,
            paddingTop: 24,
            paddingBottom: 4,
          }}
        >
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {t('auth.localDirect')}
          </AppText>
          <AppText variant="caption" tone="tertiary">
            {bindings.length}
          </AppText>
        </View>
        {bindings.length === 0 ? (
          <View style={{ paddingHorizontal: 16, paddingVertical: 12 }}>
            <AppText variant="caption" tone="tertiary">
              {t('otherConnections.manualDirect')}
            </AppText>
          </View>
        ) : (
          <View
            style={{
              marginHorizontal: 16,
              marginTop: 8,
              borderRadius: 16,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              overflow: 'hidden',
            }}
          >
            {bindings.map((binding, index) => {
              const routeCount = new Set(
                [
                  ...binding.routes.map(r => `${r.scheme}://${r.host}:${r.port}`),
                  `${binding.scheme}://${binding.host}:${binding.port}`,
                ],
              ).size;
              const manual = binding.routes.some(r => r.manual);
              return (
                <View key={binding.harnessId}>
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      minHeight: 64,
                      paddingHorizontal: 16,
                      paddingVertical: 8,
                      gap: 8,
                    }}
                  >
                    <View style={{ flex: 1, minWidth: 0 }}>
                      <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                        {binding.name}
                      </AppText>
                      <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
                        {t('auth.verifiedAddressCount', { count: routeCount })}
                        {manual ? ` · ${t('auth.manual')}` : ''}
                      </AppText>
                    </View>
                    <Button
                      variant="ghost"
                      label={manual ? t('action.delete') : t('auth.forget')}
                      compact
                      onPress={() => setForgetTarget(binding)}
                      testID={`auth.binding.${binding.harnessId}.forget`}
                    />
                  </View>
                  {index < bindings.length - 1 ? <Hairline inset={16} /> : null}
                </View>
              );
            })}
          </View>
        )}

        <View style={{ height: 12 }} />
        <ActionRow
          icon="plus"
          label={t('auth.addKeyOnNode')}
          disabled={!session}
          onPress={() => navigation.navigate('CreateKey')}
          testID="auth.createKey"
        />
        {!session ? (
          <View style={{ paddingHorizontal: 16 }}>
            <AppText variant="caption" tone="tertiary">
              {t('auth.notConnected')}
            </AppText>
          </View>
        ) : null}
      </ScrollView>
      <ConfirmDialog
        visible={forgetTarget != null}
        title={
          forgetTarget
            ? (forgetTarget.routes.some(r => r.manual)
                ? t('auth.deleteTitle', { name: forgetTarget.name })
                : t('auth.forgetTitle', { name: forgetTarget.name }))
            : ''
        }
        body={
          forgetTarget?.routes.some(r => r.manual)
            ? t('auth.deleteBody')
            : t('auth.forgetBody')
        }
        confirmLabel={
          forgetTarget?.routes.some(r => r.manual) ? t('action.delete') : t('auth.forget')
        }
        destructive
        onConfirm={() => {
          const target = forgetTarget;
          setForgetTarget(null);
          if (target) void services.connection.forgetBinding(target.harnessId);
        }}
        onCancel={() => setForgetTarget(null)}
        testID="auth.forgetConfirm"
      />
    </Screen>
  );
}

function accountDevicesHint(t: (key: string) => string): string {
  return t('accountDevices.keysEmptyHint');
}
