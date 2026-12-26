import React, { useCallback, useEffect, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, str } from '../../core/json';
import { sanitizeProxySummary, validateProxyUrl } from '../../core/settings';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { Field } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Proxy'>;

export function ProxyScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const insets = useSafeAreaInsets();
  const [saved, setSaved] = useState('');
  const [draft, setDraft] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await services.settings.getSettings();
      const value = str(raw, 'httpProxy').trim();
      setSaved(value);
      setDraft(value);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const dirty = draft.trim() !== saved;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const persist = async (value: string) => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    setFieldError(null);
    try {
      const raw = await services.settings.applySettings({ httpProxy: value.trim() });
      const next = str(raw, 'httpProxy').trim();
      setSaved(next);
      setDraft(next);
      guard.markClean();
      setNotice({
        tone: 'success',
        message: next ? t('proxy.saved') : t('proxy.cleared'),
      });
    } catch (err) {
      setDraft(saved);
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('proxy.saveFailed'),
      });
    } finally {
      setBusy(false);
    }
  };

  const save = () => {
    const invalid = validateProxyUrl(draft);
    if (invalid) {
      setFieldError(t(invalid));
      return;
    }
    void persist(draft);
  };

  const summary = sanitizeProxySummary(saved);

  return (
    <Screen testID="proxy.screen">
      <TopBar
        title={t('proxy.title')}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('action.save')}
            compact
            disabled={!dirty || busy}
            submitting={busy}
            submittingLabel={t('action.saving')}
            onPress={save}
            testID="proxy.save.top"
          />
        }
        testID="proxy.topbar"
      />
      {loading ? (
        <LoadingPane />
      ) : error ? (
        <View style={{ padding: 16 }}>
          <Notice
            tone="error"
            message={error}
            actionLabel={t('action.retry')}
            onAction={() => void load()}
            testID="proxy.error"
          />
        </View>
      ) : (
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{
            width: '100%',
            maxWidth: 560,
            alignSelf: 'center',
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: insets.bottom + 32,
          }}
        >
          {guard.dialog}
          {notice ? (
            <View style={{ marginBottom: 10 }}>
              <Notice tone={notice.tone} message={notice.message} testID="proxy.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('browser.remoteNotice')} />
          <View style={{ height: 8 }} />
          <AppText variant="caption" tone="secondary" style={{ marginBottom: 10 }}>
            {t('settings.remoteNode')}
          </AppText>
          <AppText variant="formBody" style={{ marginBottom: 12 }} testID="proxy.summary">
            {saved
              ? `${t('proxy.currentProxy')} · ${summary || t('models.emptyValue')}`
              : t('proxy.currentDirect')}
          </AppText>
          <Field
            label={t('proxy.address')}
            value={draft}
            onChangeText={text => {
              setDraft(text);
              setFieldError(null);
            }}
            placeholder={t('proxy.placeholder')}
            autoCapitalize="none"
            autoCorrect={false}
            keyboardType="url"
            error={fieldError}
            editable={!busy}
            testID="proxy.address"
          />
          <AppText variant="caption" tone="tertiary" style={{ marginBottom: 12 }}>
            {t('proxy.localNotice', { name: session.ref.label })}
          </AppText>
          {dirty ? (
            <View style={{ marginBottom: 8 }}>
              <Notice
                tone="warning"
                message={t('settings.unsavedTitle')}
                testID="proxy.dirtyNotice"
              />
            </View>
          ) : null}
          <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
            <Button
              label={t('action.save')}
              disabled={!dirty || busy}
              submitting={busy}
              submittingLabel={t('action.saving')}
              onPress={save}
              testID="proxy.save"
            />
            <Button
              variant="secondary"
              label={t('proxy.clear')}
              onPress={() => {
                if (saved) setConfirmClear(true);
                else {
                  setDraft('');
                  setFieldError(null);
                }
              }}
              disabled={busy || (!saved && !draft)}
              testID="proxy.clear"
            />
          </View>
        </ScrollView>
      )}
      <ConfirmDialog
        visible={confirmClear}
        title={t('proxy.clearTitle')}
        body={
          saved && dirty
            ? t('proxy.discardBody')
            : t('proxy.clearDialogBody')
        }
        confirmLabel={t('proxy.clear')}
        destructive
        submitting={busy}
        onConfirm={() => {
          setConfirmClear(false);
          void persist('');
        }}
        onCancel={() => setConfirmClear(false)}
        testID="proxy.clearConfirm"
      />
    </Screen>
  );
}
