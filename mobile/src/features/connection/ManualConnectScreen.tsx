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
import { Button } from '../../design/components/Controls';
import { Field } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'ManualConnect'>;

export function ManualConnectScreen({ navigation, route }: Props) {
  const services = useServices();
  const { t } = useI18n();
  const insets = useSafeAreaInsets();
  const [name, setName] = useState(route.params?.name ?? '');
  const [origin, setOrigin] = useState(route.params?.origin ?? '');
  const [apiKey, setApiKey] = useState('');
  const [nameError, setNameError] = useState<string | null>(null);
  const [originError, setOriginError] = useState<string | null>(null);
  const [keyError, setKeyError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const submit = async () => {
    let invalid = false;
    const trimmedOrigin = origin.trim();
    if (!trimmedOrigin || !/^(https:\/\/|http:\/\/127\.0\.0\.1|http:\/\/localhost|http:\/\/10\.0\.2\.2)/i.test(trimmedOrigin)) {
      setOriginError(t('manual.addressInvalid'));
      invalid = true;
    } else setOriginError(null);
    if (!apiKey.trim()) {
      setKeyError(t('manual.keyRequired'));
      invalid = true;
    } else setKeyError(null);
    if (invalid) return;
    setSubmitting(true);
    setNotice(null);
    try {
      const outcome = await services.connection.connectManual(
        name.trim(),
        trimmedOrigin,
        apiKey,
        route.params?.existingBindingId ?? null,
        true,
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
            harnessId: outcome.harnessId,
            name: name.trim() || outcome.name || outcome.origin,
            host: outcome.host,
            port: outcome.port,
            scheme: outcome.scheme,
          },
          apiKey,
          remember: true,
        });
        setApiKey('');
        navigation.navigate('TrustConfirm');
        return;
      }
      if (outcome.kind === 'need-key') {
        setKeyError(outcome.message ?? t('manual.keyRequired'));
        return;
      }
      setNotice(outcome.message);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Screen testID="manualConnect.screen">
      <TopBar
        title={t('manual.title')}
        onBack={() => navigation.goBack()}
        testID="manualConnect.topbar"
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
            {notice ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone="error" message={notice} testID="manualConnect.error" />
              </View>
            ) : null}
            <Field
              label={t('manual.name')}
              value={name}
              onChangeText={text => {
                setName(text);
                setNameError(null);
              }}
              placeholder={t('manual.namePlaceholder')}
              error={nameError}
              editable={!submitting}
              testID="manualConnect.name"
            />
            <Field
              label={t('manual.address')}
              value={origin}
              onChangeText={text => {
                setOrigin(text);
                setOriginError(null);
              }}
              placeholder={t('manual.addressPlaceholder')}
              autoCapitalize="none"
              autoCorrect={false}
              keyboardType="url"
              error={originError}
              editable={!submitting}
              testID="manualConnect.address"
            />
            <Field
              label={t('manual.apiKey')}
              value={apiKey}
              onChangeText={text => {
                setApiKey(text);
                setKeyError(null);
              }}
              placeholder={t('keyEntry.placeholder')}
              secret
              autoCapitalize="none"
              autoCorrect={false}
              error={keyError}
              editable={!submitting}
              testID="manualConnect.key"
              onSubmitEditing={() => void submit()}
            />
            <Button
              label={t('manual.verifyAndSave')}
              submitting={submitting}
              submittingLabel={t('action.connecting')}
              onPress={() => void submit()}
              fullWidth
              testID="manualConnect.submit"
            />
          </View>
        </ScrollView>
      </KeyboardAvoidingView>
    </Screen>
  );
}
