import React, { useState } from 'react';
import { KeyboardAvoidingView, Platform, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useAccountState, useServices } from '../../app/AppContext';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, TextButton } from '../../design/components/Controls';
import { Field } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';

type Props = NativeStackScreenProps<RootStackParamList, 'Register'>;

export function RegisterScreen({ navigation }: Props) {
  const services = useServices();
  const account = useAccountState();
  const { t } = useI18n();
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [inviteCode, setInviteCode] = useState('');
  const [emailError, setEmailError] = useState<string | null>(null);
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [inviteError, setInviteError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const submit = async () => {
    let invalid = false;
    if (!email.trim() || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) {
      setEmailError(t('common.required'));
      invalid = true;
    } else setEmailError(null);
    if (password.length < 8) {
      setPasswordError(t('register.passwordHint'));
      invalid = true;
    } else setPasswordError(null);
    if (!inviteCode.trim()) {
      setInviteError(t('common.required'));
      invalid = true;
    } else setInviteError(null);
    if (invalid) return;
    setNotice(null);
    const error = await services.connection.register(
      email.trim(),
      password,
      inviteCode.trim(),
    );
    if (error) {
      setNotice(error);
      return;
    }
    setPassword('');
    navigation.replace('AccountDevices', { autoEnter: true });
  };

  return (
    <Screen testID="register.screen">
      <TopBar
        title={t('register.title')}
        subtitle={t('register.subtitle')}
        onBack={() => navigation.goBack()}
        testID="register.topbar"
      />
      <KeyboardAvoidingView
        style={{ flex: 1 }}
        behavior={Platform.OS === 'ios' ? 'padding' : undefined}
      >
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{ padding: 20, alignItems: 'center' }}
        >
          <View style={{ width: '100%', maxWidth: 440 }}>
            {notice ? (
              <View style={{ marginBottom: 12 }}>
                <Notice tone="error" message={notice} testID="register.error" />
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
              error={emailError}
              editable={!account.busy}
              testID="register.email"
            />
            <Field
              label={t('login.password')}
              value={password}
              onChangeText={text => {
                setPassword(text);
                setPasswordError(null);
              }}
              placeholder={t('login.password')}
              secret
              hint={t('register.passwordHint')}
              error={passwordError}
              autoCapitalize="none"
              autoCorrect={false}
              editable={!account.busy}
              testID="register.password"
            />
            <Field
              label={t('register.inviteCode')}
              value={inviteCode}
              onChangeText={text => {
                setInviteCode(text);
                setInviteError(null);
              }}
              placeholder={t('register.invitePlaceholder')}
              autoCapitalize="none"
              autoCorrect={false}
              error={inviteError}
              editable={!account.busy}
              testID="register.invite"
            />
            <Button
              label={t('register.submit')}
              submittingLabel={t('register.submitting')}
              submitting={account.busy}
              onPress={() => void submit()}
              fullWidth
              testID="register.submit"
            />
            <View style={{ alignItems: 'center', marginTop: 8 }}>
              <TextButton
                label={t('register.backToLogin')}
                onPress={() => navigation.replace('Login')}
                testID="register.backToLogin"
              />
            </View>
            <AppText variant="caption" tone="tertiary" style={{ textAlign: 'center', marginTop: 12 }}>
              {t('login.subtitle')}
            </AppText>
          </View>
        </ScrollView>
      </KeyboardAvoidingView>
    </Screen>
  );
}
