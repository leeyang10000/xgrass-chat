import React, { useEffect, useMemo, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList, resetToChat } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { Screen, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { describeCertificate } from '../../core/x509';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'TrustConfirm'>;

export function TrustConfirmScreen({ navigation }: Props) {
  const services = useServices();
  const pending = useStore(services.pendingTrust);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    return () => {
      // Clear sensitive pending key whenever this screen leaves the stack.
      services.clearTrust();
    };
  }, [services]);

  const info = useMemo(
    () => (pending ? describeCertificate(pending.trust.certificatePem) : null),
    [pending],
  );

  if (!pending || !info) {
    return (
      <Screen testID="trust.empty">
        <TopBar title={t('trust.title')} onBack={() => navigation.goBack()} />
        <EmptyState
          title={t('trust.title')}
          body={t('trust.changedBody')}
          action={
            <Button
              label={t('action.back')}
              onPress={() => navigation.goBack()}
              testID="trust.empty.back"
            />
          }
        />
      </Screen>
    );
  }

  const cancel = () => {
    services.clearTrust();
    navigation.goBack();
  };

  const confirm = async () => {
    setSubmitting(true);
    setError(null);
    const trust = { ...pending.trust };
    const apiKey = pending.apiKey;
    const remember = pending.remember;
    try {
      if (!apiKey) {
        await services.connection.trustCertificate(trust.origin, trust.certificatePem);
        services.clearTrust();
        if (trust.harnessId && trust.host && trust.port) {
          navigation.navigate('KeyEntry', {
            target: {
              harnessId: trust.harnessId,
              name: trust.name || trust.host,
              host: trust.host,
              port: trust.port,
              scheme: trust.scheme || 'https',
            },
            mode: 'new',
          });
        } else {
          navigation.navigate('ManualConnect', {
            origin: trust.origin,
            name: trust.name,
          });
        }
        return;
      }
      const outcome = await services.connection.confirmTrustAndRetry(
        trust,
        apiKey,
        remember,
      );
      if (outcome.kind === 'success') {
        services.clearTrust();
        resetToChat();
        return;
      }
      if (outcome.kind === 'cancelled') return;
      if (outcome.kind === 'need-trust') {
        services.openTrust({
          trust: {
            origin: outcome.origin,
            certificatePem: outcome.certificatePem,
            harnessId: outcome.harnessId ?? trust.harnessId,
            name: outcome.name || trust.name,
            host: outcome.host ?? trust.host,
            port: outcome.port ?? trust.port,
            scheme: outcome.scheme ?? trust.scheme,
          },
          apiKey,
          remember,
        });
        setError(outcome.message);
        return;
      }
      if (outcome.kind === 'need-key') {
        services.clearTrust();
        const target = trust.harnessId && trust.host && trust.port
          ? {
              harnessId: trust.harnessId,
              name: trust.name || trust.host,
              host: trust.host,
              port: trust.port,
              scheme: trust.scheme || 'https',
            }
          : null;
        if (target) {
          navigation.navigate('KeyEntry', {
            target,
            mode: 'reauth',
            reason: outcome.message,
          });
        } else {
          setError(outcome.message ?? t('keyEntry.verifyFailed'));
        }
        return;
      }
      setError(outcome.message);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Screen testID="trust.screen">
      <TopBar title={t('trust.title')} onBack={cancel} testID="trust.topbar" />
      <ScrollView
        contentContainerStyle={{
          padding: 16,
          paddingBottom: insets.bottom + 24,
          alignItems: 'center',
        }}
      >
        <View style={{ width: '100%', maxWidth: 440 }}>
          {error ? (
            <View style={{ marginBottom: 12 }}>
              <Notice tone="error" message={error} testID="trust.error" />
            </View>
          ) : null}
          <AppText variant="pageTitle">{t('trust.title')}</AppText>
          <View style={{ height: 16 }} />
          <InfoRow label={t('trust.address')} value={pending.trust.origin} testID="trust.address" />
          <InfoRow
            label={t('trust.subject')}
            value={info.subject || t('common.unknown')}
            testID="trust.subject"
          />
          <InfoRow
            label={t('trust.issuer')}
            value={info.issuer || t('common.unknown')}
            testID="trust.issuer"
          />
          <InfoRow
            label={t('trust.validity')}
            value={
              info.validFrom && info.validTo
                ? `${info.validFrom} → ${info.validTo}`
                : t('common.unknown')
            }
            testID="trust.validity"
          />
          <View style={{ marginTop: 12 }}>
            <AppText variant="caption" tone="secondary">
              {t('trust.fingerprintValue')}
            </AppText>
            <View
              style={{
                marginTop: 6,
                padding: 12,
                borderRadius: 12,
                backgroundColor: colors.codeBg,
                borderWidth: 1,
                borderColor: colors.border,
              }}
            >
              <AppText variant="code" mono selectable testID="trust.fingerprint">
                {info.fingerprint || t('common.unknown')}
              </AppText>
            </View>
          </View>
          <View style={{ height: 12 }} />
          <Notice tone="info" message={t('trust.scope')} icon="shield" testID="trust.scope" />
          <Hairline />
          <View
            style={{
              flexDirection: 'row',
              justifyContent: 'flex-end',
              gap: 8,
              marginTop: 16,
              flexWrap: 'wrap',
            }}
          >
            <Button
              variant="secondary"
              label={t('trust.cancel')}
              onPress={cancel}
              disabled={submitting}
              testID="trust.cancel"
            />
            <Button
              label={t('trust.confirm')}
              submitting={submitting}
              submittingLabel={t('action.connecting')}
              onPress={() => void confirm()}
              testID="trust.confirm"
            />
          </View>
        </View>
      </ScrollView>
    </Screen>
  );
}

function InfoRow({ label, value, testID }: { label: string; value: string; testID?: string }) {
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        paddingVertical: 10,
        borderBottomWidth: 1,
        borderBottomColor: colors.border,
      }}
    >
      <AppText variant="caption" tone="secondary">
        {label}
      </AppText>
      <AppText variant="formBody" selectable style={{ marginTop: 2 }} testID={testID}>
        {value}
      </AppText>
    </View>
  );
}
