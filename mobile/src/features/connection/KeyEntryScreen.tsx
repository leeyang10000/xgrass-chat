import React, { useState } from 'react';
import {
  KeyboardAvoidingView,
  Platform,
  ScrollView,
  View,
} from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList, resetToChat } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Field, SwitchControl } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { nodeRouteOrigin } from '../../core/models';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'KeyEntry'>;

export function KeyEntryScreen({ navigation, route }: Props) {
  const services = useServices();
  const { target, mode, reason } = route.params;
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [apiKey, setApiKey] = useState('');
  const [remember, setRemember] = useState(true);
  const [error, setError] = useState<string | null>(reason ?? null);
  const [notice, setNotice] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const origin = nodeRouteOrigin({
    scheme: target.scheme || 'https',
    host: target.host,
    port: target.port,
    manual: false,
  });

  const submit = async () => {
    if (!apiKey.trim()) {
      setError(t('common.required'));
      return;
    }
    setSubmitting(true);
    setError(null);
    setNotice(null);
    try {
      const outcome = await services.connection.connectLanWithKey(
        { ...target, isChange: mode === 'change' },
        apiKey,
        remember,
      );
      if (outcome.kind === 'success') {
        setApiKey('');
        resetToChat();
        return;
      }
      if (outcome.kind === 'cancelled') return;
      if (outcome.kind === 'need-trust') {
        services.openTrust({
          trust: {
            origin: outcome.origin,
            certificatePem: outcome.certificatePem,
            harnessId: outcome.harnessId ?? target.harnessId,
            name: outcome.name || target.name,
            host: outcome.host ?? target.host,
            port: outcome.port ?? target.port,
            scheme: outcome.scheme ?? target.scheme,
          },
          apiKey,
          remember,
        });
        setApiKey('');
        navigation.navigate('TrustConfirm');
        return;
      }
      if (outcome.kind === 'need-key') {
        setError(outcome.message ?? t('keyEntry.verifyFailed'));
        return;
      }
      setNotice(outcome.message);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Screen testID="keyEntry.screen">
      <TopBar
        title={t('trust.connectTitle', { name: target.name })}
        onBack={() => {
          setApiKey('');
          navigation.goBack();
        }}
        testID="keyEntry.topbar"
      />
      <KeyboardAvoidingView
        style={{ flex: 1 }}
        behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      >
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{
            padding: 20,
            paddingBottom: insets.bottom + 24,
            alignItems: 'center',
          }}
        >
          <View style={{ width: '100%', maxWidth: 440 }}>
            <AppText variant="caption" tone="secondary" style={{ marginBottom: 12 }}>
              {origin}
            </AppText>
            {mode === 'reauth' && reason ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone="warning" message={reason} testID="keyEntry.reason" />
              </View>
            ) : null}
            {notice ? (
              <View style={{ marginBottom: 12 }}>
                <Notice
                  tone="error"
                  message={notice}
                  testID="keyEntry.verifyFailed"
                />
              </View>
            ) : null}
            <Field
              label={t('trust.apiKey')}
              value={apiKey}
              onChangeText={text => {
                setApiKey(text);
                setError(null);
              }}
              placeholder={t('keyEntry.placeholder')}
              secret
              autoCapitalize="none"
              autoCorrect={false}
              error={error}
              editable={!submitting}
              testID="keyEntry.key"
              onSubmitEditing={() => void submit()}
            />
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                minHeight: 52,
              }}
            >
              <AppText variant="formBody">{t('keyEntry.remember')}</AppText>
              <SwitchControl
                value={remember}
                onValueChange={setRemember}
                accessibilityLabel={t('keyEntry.remember')}
                testID="keyEntry.remember"
              />
            </View>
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
                label={t('action.cancel')}
                onPress={() => {
                  setApiKey('');
                  navigation.goBack();
                }}
                disabled={submitting}
                testID="keyEntry.cancel"
              />
              <Button
                label={t('trust.verifyAndConnect')}
                submitting={submitting}
                submittingLabel={t('action.connecting')}
                onPress={() => void submit()}
                testID="keyEntry.submit"
              />
            </View>
            <View style={{ height: 8, backgroundColor: colors.canvas }} />
          </View>
        </ScrollView>
      </KeyboardAvoidingView>
    </Screen>
  );
}
