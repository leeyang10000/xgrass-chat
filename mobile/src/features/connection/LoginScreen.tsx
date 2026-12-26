import React, { useEffect, useState } from 'react';
import { KeyboardAvoidingView, Platform, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useAccountState, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, TextButton } from '../../design/components/Controls';
import { Field } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { BrandMark } from '../../design/icons';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { isLoopbackHost, parseBaseUrl } from '../../core/url';

type Props = NativeStackScreenProps<RootStackParamList, 'Login'>;

export function LoginScreen({ navigation }: Props) {
  const services = useServices();
  const account = useAccountState();
  const connection = useStore(services.connection.connection);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [emailError, setEmailError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: 'error' | 'success' | 'info'; message: string } | null>(null);
  const [testing, setTesting] = useState(false);
  const [serverUrl, setServerUrl] = useState('');
  const [debugOpen, setDebugOpen] = useState(false);
  const [serverError, setServerError] = useState<string | null>(null);
  const [serverMessage, setServerMessage] = useState<string | null>(null);
  const isDebug = services.capabilities.buildType !== 'release';

  useEffect(() => {
    void services.connection.currentServerUrl().then(url => setServerUrl(url));
  }, [services]);

  const submit = async () => {
    let invalid = false;
    if (!email.trim() || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) {
      setEmailError(t('login.email') + ' ' + t('common.required'));
      invalid = true;
    } else setEmailError(null);
    if (!password) {
      setPasswordError(t('common.required'));
      invalid = true;
    } else setPasswordError(null);
    if (invalid) return;
    setNotice(null);
    const error = await services.connection.login(email.trim(), password);
    if (error) {
      setNotice({ tone: 'error', message: error });
      return;
    }
    setPassword('');
    navigation.replace('AccountDevices', { autoEnter: true });
  };

  const testConnection = async () => {
    setTesting(true);
    setNotice(null);
    try {
      const result = await services.connection.testServer();
      if (result.ok) {
        setNotice({
          tone: 'success',
          message: t('login.debugDraftOk', { ms: result.latencyMs }),
        });
      } else {
        setNotice({
          tone: 'error',
          message: t('login.debugDraftFailed', { error: result.error ?? t('common.unknownError') }),
        });
      }
    } finally {
      setTesting(false);
    }
  };

  const testDraft = async () => {
    setServerError(null);
    setServerMessage(null);
    if (!serverUrl.trim()) {
      setServerError(t('common.required'));
      return;
    }
    const result = await services.connection.testServer(serverUrl.trim());
    if (result.ok) {
      setServerMessage(t('login.debugDraftOk', { ms: result.latencyMs }));
    } else {
      setServerMessage(
        t('login.debugDraftFailed', { error: result.error ?? t('common.unknownError') }),
      );
    }
  };

  const saveServer = async () => {
    setServerError(null);
    setServerMessage(null);
    const result = await services.connection.setDebugServerOverride(serverUrl);
    if (result.error) {
      setServerError(result.error);
      return;
    }
    if (result.changed) {
      setServerMessage(t('login.savedServer'));
      await services.connection.currentServerUrl().then(url => setServerUrl(url));
    } else {
      setServerMessage(t('login.savedServer'));
    }
  };

  const serverLine = serverUrl.replace(/^https?:\/\//, '');
  return (
    <Screen testID="login.screen" background={colors.canvas}>
      <KeyboardAvoidingView
        style={{ flex: 1 }}
        behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      >
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{
            paddingTop: insets.top + 32,
            paddingBottom: insets.bottom + 24,
            paddingHorizontal: 20,
            alignItems: 'center',
          }}
        >
          <View style={{ width: '100%', maxWidth: 440 }}>
            <View style={{ alignItems: 'center', marginBottom: 24 }}>
              <BrandMark size={40} />
              <View style={{ height: 12 }} />
              <AppText variant="pageTitle">{t('appName')}</AppText>
              <View style={{ height: 4 }} />
              <AppText variant="formBody" tone="secondary">
                {t('login.subtitle')}
              </AppText>
            </View>

            {account.notice ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone="info" message={account.notice} testID="login.accountNotice" />
              </View>
            ) : null}
            {notice ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone={notice.tone} message={notice.message} testID="login.notice" />
              </View>
            ) : null}
            {connection.error ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone="error" message={connection.error} testID="login.connectionError" />
              </View>
            ) : null}

            <Field
              label={t('login.email')}
              value={email}
              onChangeText={text => {
                setEmail(text);
                setEmailError(null);
              }}
              placeholder={t('login.emailPlaceholder')}
              keyboardType="email-address"
              autoCapitalize="none"
              autoCorrect={false}
              autoComplete="email"
              textContentType="emailAddress"
              error={emailError}
              editable={!account.busy}
              testID="login.email"
            />
            <Field
              label={t('login.password')}
              value={password}
              onChangeText={text => {
                setPassword(text);
                setPasswordError(null);
              }}
              placeholder={t('login.passwordPlaceholder')}
              secret
              autoCapitalize="none"
              autoCorrect={false}
              autoComplete="current-password"
              textContentType="password"
              error={passwordError}
              editable={!account.busy}
              testID="login.password"
              onSubmitEditing={() => void submit()}
            />
            <Button
              label={t('login.submit')}
              submittingLabel={t('login.submitting')}
              submitting={account.busy}
              onPress={() => void submit()}
              fullWidth
              testID="login.submit"
            />
            <View
              style={{
                flexDirection: 'row',
                justifyContent: 'space-between',
                alignItems: 'center',
                marginTop: 8,
                flexWrap: 'wrap',
              }}
            >
              <TextButton
                label={t('login.testConnection')}
                onPress={() => void testConnection()}
                testID="login.testConnection"
                disabled={testing || account.busy}
              />
              <TextButton
                label={t('login.inviteRegister')}
                onPress={() => navigation.navigate('Register')}
                testID="login.register"
              />
            </View>

            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                marginVertical: 16,
                gap: 12,
              }}
            >
              <View style={{ flex: 1, height: 1, backgroundColor: colors.border }} />
              <AppText variant="caption" tone="tertiary">
                {t('login.or')}
              </AppText>
              <View style={{ flex: 1, height: 1, backgroundColor: colors.border }} />
            </View>
            <Button
              variant="secondary"
              label={t('login.lanOrManual')}
              icon="wifi"
              onPress={() => navigation.navigate('OtherConnections')}
              fullWidth
              testID="login.otherWays"
            />

            {isDebug ? (
              <View style={{ marginTop: 20 }}>
                <TextButton
                  label={`${debugOpen ? '▾' : '▸'} ${t('login.serverAddressDebug')}`}
                  onPress={() => setDebugOpen(open => !open)}
                  testID="login.debug.toggle"
                />
                {debugOpen ? (
                  <View
                    style={{
                      marginTop: 8,
                      padding: 12,
                      borderRadius: 12,
                      borderWidth: 1,
                      borderColor: colors.border,
                      backgroundColor: colors.surface,
                    }}
                  >
                    <AppText variant="caption" tone="secondary" style={{ marginBottom: 8 }}>
                      {serverLine}
                    </AppText>
                    <Field
                      label={t('login.serverAddress')}
                      value={serverUrl}
                      onChangeText={setServerUrl}
                      autoCapitalize="none"
                      autoCorrect={false}
                      keyboardType="url"
                      error={serverError}
                      hint={t('login.serverAddressDebug')}
                      testID="login.server.address"
                    />
                    <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8 }}>
                      <Button
                        variant="secondary"
                        label={t('login.testDraft')}
                        onPress={() => void testDraft()}
                        testID="login.server.test"
                        compact
                      />
                      <Button
                        label={t('login.saveServer')}
                        onPress={() => void saveServer()}
                        testID="login.server.save"
                        compact
                      />
                    </View>
                    {serverMessage ? (
                      <AppText variant="caption" tone="secondary" style={{ marginTop: 8 }}>
                        {serverMessage}
                      </AppText>
                    ) : null}
                  </View>
                ) : null}
              </View>
            ) : null}
            <AppText variant="caption" tone="tertiary" style={{ textAlign: 'center', marginTop: 20 }}>
              {serverLine}
            </AppText>
          </View>
        </ScrollView>
      </KeyboardAvoidingView>
    </Screen>
  );
}

export function debugAllowsHttpForTest(url: string, isRelease: boolean): boolean {
  if (isRelease) return false;
  try {
    const parsed = parseBaseUrl(url, { allowHttp: true });
    return parsed.scheme === 'http' && isLoopbackHost(parsed.host);
  } catch {
    return false;
  }
}
