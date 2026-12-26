import React, { useEffect, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useAccountState, useCurrentSession, useServices } from '../../app/AppContext';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Field } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { platformCopyText } from '../../platform/nativeBridge';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'CreateKey'>;

const CUSTOM_TOKEN_RULE = /^xg_[A-Za-z0-9_-]{29,125}$/;

export function CreateKeyScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const account = useAccountState();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [name, setName] = useState('');
  const [customToken, setCustomToken] = useState('');
  const [nameError, setNameError] = useState<string | null>(null);
  const [customError, setCustomError] = useState<string | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [createdToken, setCreatedToken] = useState<string | null>(null);
  const [showToken, setShowToken] = useState(false);
  const [copied, setCopied] = useState(false);
  const [claiming, setClaiming] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);

  useEffect(() => {
    return () => {
      // Never leave a raw one-time token in React state after leaving the session.
      setCreatedToken(null);
    };
  }, []);

  useEffect(() => {
    if (!session) {
      // Session ended while viewing the one-time result.
      setCreatedToken(null);
    }
  }, [session]);

  const create = async () => {
    let invalid = false;
    if (!name.trim()) {
      setNameError(t('createKey.validateName'));
      invalid = true;
    } else setNameError(null);
    const custom = customToken.trim();
    if (custom && !CUSTOM_TOKEN_RULE.test(custom)) {
      setCustomError(t('createKey.customInvalid'));
      invalid = true;
    } else setCustomError(null);
    if (invalid) return;
    if (!session) {
      setFormError(t('auth.notConnected'));
      return;
    }
    setSubmitting(true);
    setFormError(null);
    setNotice(null);
    try {
      const result = await services.connection.createNodeKey(name.trim(), custom || null);
      if (result.error || !result.key) {
        setFormError(result.error ?? t('createKey.failed'));
        return;
      }
      setCreatedToken(result.key.token);
      setCustomToken('');
      setShowToken(false);
    } finally {
      setSubmitting(false);
    }
  };

  const copyToken = async () => {
    if (!createdToken) return;
    try {
      await platformCopyText(createdToken);
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    } catch {
      setNotice({ tone: 'error', message: t('common.error') });
    }
  };

  const claimCreated = async () => {
    if (!createdToken) return;
    if (!account.hasSession) {
      setNotice({ tone: 'error', message: t('auth.loginRequired') });
      return;
    }
    setClaiming(true);
    setNotice(null);
    try {
      const error = await services.connection.claimKey(createdToken);
      if (error) {
        setNotice({ tone: 'error', message: t('createKey.claimFailed', { error }) });
        return;
      }
      setNotice({ tone: 'success', message: t('createKey.claimSuccess') });
    } finally {
      setClaiming(false);
    }
  };

  const done = () => {
    setCreatedToken(null);
    setCustomToken('');
    navigation.goBack();
  };

  if (createdToken) {
    return (
      <Screen testID="createKey.result">
        <TopBar title={t('createKey.resultTitle')} testID="createKey.result.topbar" />
        <ScrollView
          contentContainerStyle={{
            padding: 20,
            paddingBottom: insets.bottom + 24,
            alignItems: 'center',
          }}
        >
          <View style={{ width: '100%', maxWidth: 440 }}>
            <AppText variant="pageTitle">{t('createKey.resultTitle')}</AppText>
            <View style={{ height: 6 }} />
            <Notice tone="warning" message={t('createKey.resultHint')} icon="lock" testID="createKey.resultHint" />
            <View
              style={{
                marginTop: 16,
                padding: 12,
                borderRadius: 12,
                borderWidth: 1,
                borderColor: colors.border,
                backgroundColor: colors.codeBg,
                minHeight: 56,
                justifyContent: 'center',
              }}
            >
              <AppText variant="code" mono selectable testID="createKey.token">
                {showToken ? createdToken : '•'.repeat(Math.min(40, createdToken.length))}
              </AppText>
            </View>
            <View style={{ flexDirection: 'row', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
              <Button
                variant="secondary"
                label={showToken ? t('action.hide') : t('action.show')}
                icon={showToken ? 'eye-off' : 'eye'}
                compact
                onPress={() => setShowToken(value => !value)}
                testID="createKey.show"
              />
              <Button
                variant="secondary"
                label={copied ? t('createKey.copied') : t('createKey.copy')}
                icon="copy"
                compact
                onPress={() => void copyToken()}
                testID="createKey.copy"
              />
            </View>
            {notice ? (
              <View style={{ marginTop: 12 }}>
                <Notice tone={notice.tone} message={notice.message} testID="createKey.notice" />
              </View>
            ) : null}
            <Hairline />
            <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', justifyContent: 'flex-end', marginTop: 16 }}>
              <Button
                variant="secondary"
                label={t('createKey.claimThisKey')}
                onPress={() => void claimCreated()}
                submitting={claiming}
                submittingLabel={t('action.connecting')}
                disabled={!account.hasSession}
                testID="createKey.claim"
              />
              <Button label={t('createKey.done')} onPress={done} testID="createKey.done" />
            </View>
          </View>
        </ScrollView>
      </Screen>
    );
  }

  return (
    <Screen testID="createKey.screen">
      <TopBar
        title={t('createKey.title')}
        onBack={() => {
          setCustomToken('');
          navigation.goBack();
        }}
        testID="createKey.topbar"
      />
      <ScrollView
        keyboardShouldPersistTaps="handled"
        contentContainerStyle={{
          padding: 20,
          paddingBottom: insets.bottom + 24,
          alignItems: 'center',
        }}
      >
        <View style={{ width: '100%', maxWidth: 440 }}>
          {!session ? (
            <View style={{ marginBottom: 12 }}>
              <Notice tone="warning" message={t('auth.notConnected')} testID="createKey.noSession" />
            </View>
          ) : null}
          {formError ? (
            <View style={{ marginBottom: 12 }}>
              <Notice tone="error" message={formError} testID="createKey.error" />
            </View>
          ) : null}
          <Field
            label={t('createKey.name')}
            value={name}
            onChangeText={text => {
              setName(text);
              setNameError(null);
            }}
            placeholder={t('createKey.namePlaceholder')}
            error={nameError}
            editable={!submitting}
            testID="createKey.name"
          />
          <Field
            label={t('createKey.customValue')}
            value={customToken}
            onChangeText={text => {
              setCustomToken(text);
              setCustomError(null);
            }}
            placeholder={t('createKey.customPlaceholder')}
            secret
            autoCapitalize="none"
            autoCorrect={false}
            error={customError}
            editable={!submitting && Boolean(session)}
            testID="createKey.custom"
          />
          <View style={{ flexDirection: 'row', justifyContent: 'flex-end', gap: 8, flexWrap: 'wrap', marginTop: 8 }}>
            <Button
              variant="secondary"
              label={t('createKey.cancel')}
              onPress={() => {
                setCustomToken('');
                navigation.goBack();
              }}
              disabled={submitting}
              testID="createKey.cancel"
            />
            <Button
              label={t('createKey.create')}
              submitting={submitting}
              submittingLabel={t('action.saving')}
              onPress={() => void create()}
              disabled={!session}
              testID="createKey.submit"
            />
          </View>
        </View>
      </ScrollView>
    </Screen>
  );
}
