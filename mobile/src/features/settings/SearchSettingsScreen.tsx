import React, { useCallback, useEffect, useState } from 'react';
import { RefreshControl, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, bool, str } from '../../core/json';
import {
  SEARCH_MODE_OPTIONS,
  SEARCH_PROVIDER_OPTIONS,
} from '../../core/settings';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { Field, SegmentedChoice } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'SearchSettings'>;

export function SearchSettingsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [settings, setSettings] = useState<JsonObject>({});
  const [provider, setProvider] = useState('off');
  const [mode, setMode] = useState('balanced');
  const [hasKey, setHasKey] = useState(false);
  const [apiKey, setApiKey] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const generation = session?.ref.generation ?? 0;

  const apply = (raw: JsonObject) => {
    setSettings(raw);
    setProvider(str(raw, 'webSearchProvider', 'off') || 'off');
    setMode(str(raw, 'webSearchMode', 'balanced') || 'balanced');
    setHasKey(bool(raw, 'webSearchHasKey'));
    setApiKey('');
  };

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      apply(await services.settings.getSettings());
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const dirty = apiKey.trim().length > 0;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const persist = async (
    patch: JsonObject,
    rollback: { provider: string; mode: string; hasKey: boolean },
    successMessage: string,
  ) => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const saved = await services.settings.applySettings(patch);
      apply(saved);
      setNotice({ tone: 'success', message: successMessage });
    } catch (err) {
      setProvider(rollback.provider);
      setMode(rollback.mode);
      setHasKey(rollback.hasKey);
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('search.saveFailed'),
      });
    } finally {
      setBusy(false);
    }
  };

  const selectProvider = (next: string) => {
    if (busy || next === provider) return;
    const previous = { provider, mode, hasKey };
    const patch: JsonObject = { webSearchProvider: next, webSearchMode: mode };
    if (apiKey.trim()) patch.webSearchApiKey = apiKey.trim();
    setProvider(next);
    void persist(patch, previous, t('search.keySaved'));
  };

  const selectMode = (next: string) => {
    if (busy || next === mode) return;
    const previous = { provider, mode, hasKey };
    setMode(next);
    void persist(
      { webSearchProvider: provider, webSearchMode: next },
      previous,
      t('search.keySaved'),
    );
  };

  const saveKey = () => {
    if (!apiKey.trim()) return;
    const previous = { provider, mode, hasKey };
    void persist(
      {
        webSearchProvider: provider,
        webSearchMode: mode,
        webSearchApiKey: apiKey.trim(),
      },
      previous,
      t('search.keySaved'),
    );
  };

  const clearKey = async () => {
    setConfirmClear(false);
    const previous = { provider, mode, hasKey };
    await persist({ webSearchClearKey: true }, previous, t('search.keyCleared'));
  };

  const modeLabel = (value: string) => {
    const entry = SEARCH_MODE_OPTIONS.find(item => item.value === value);
    if (value === 'speed') return t('search.modeSpeed');
    if (value === 'quality') return t('search.modeQuality');
    return t('search.modeBalanced');
  };
  void modeLabel;

  return (
    <Screen testID="searchSettings.screen">
      <TopBar
        title={t('search.title')}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('action.save')}
            compact
            disabled={!apiKey.trim() || busy || provider === 'off' || provider === 'duckduckgo'}
            submitting={busy}
            submittingLabel={t('action.saving')}
            onPress={() => void saveKey()}
            testID="searchSettings.save.top"
          />
        }
        testID="searchSettings.topbar"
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
            testID="searchSettings.error"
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
          refreshControl={
            <RefreshControl
              refreshing={loading}
              onRefresh={() => void load()}
              tintColor={colors.primary}
            />
          }
        >
          {guard.dialog}
          {notice ? (
            <View style={{ marginBottom: 10 }}>
              <Notice tone={notice.tone} message={notice.message} testID="searchSettings.notice" />
            </View>
          ) : null}
          <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
            {t('search.service')}
          </AppText>
          <SegmentedChoice
            testID="searchSettings.provider"
            wrap
            value={provider}
            onChange={next => selectProvider(next)}
            disabled={busy}
            options={SEARCH_PROVIDER_OPTIONS.map(option => ({
              value: option.value,
              label:
                option.value === 'off'
                  ? t('search.serviceDisabled')
                  : option.value === 'bocha'
                    ? t('search.serviceBocha')
                    : option.value === 'brave'
                      ? t('search.serviceBrave')
                      : option.value === 'deepseek'
                        ? t('search.serviceDeepSeek')
                        : t('search.serviceDuckDuckGo'),
            }))}
          />
          {provider !== 'off' ? (
            <>
              <View style={{ height: 16 }} />
              <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
                {t('search.mode')}
              </AppText>
              <SegmentedChoice
                testID="searchSettings.mode"
                value={mode}
                onChange={next => selectMode(next)}
                disabled={busy}
                options={[
                  { value: 'speed', label: t('search.modeSpeed') },
                  { value: 'balanced', label: t('search.modeBalanced') },
                  { value: 'quality', label: t('search.modeQuality') },
                ]}
              />
              <View style={{ height: 16 }} />
              {provider === 'duckduckgo' ? (
                <Notice tone="info" message={t('search.duckNoKey')} testID="searchSettings.duckNoKey" />
              ) : (
                <>
                  <Field
                    label={t('search.apiKey')}
                    value={apiKey}
                    onChangeText={text => {
                      setApiKey(text);
                      setNotice(null);
                    }}
                    placeholder={
                      hasKey ? t('search.keyPlaceholder') : t('search.keyPlaceholder')
                    }
                    hint={hasKey ? t('search.keyHintSaved') : t('models.keyMissing')}
                    secret
                    autoCapitalize="none"
                    autoCorrect={false}
                    editable={!busy}
                    testID="searchSettings.apiKey"
                  />
                  <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                    <Button
                      label={t('search.save')}
                      onPress={() => void saveKey()}
                      disabled={!apiKey.trim() || busy}
                      testID="searchSettings.save"
                    />
                    <Button
                      variant="secondary"
                      label={t('search.clearKey')}
                      onPress={() => setConfirmClear(true)}
                      disabled={!hasKey || busy}
                      testID="searchSettings.clearKey"
                    />
                  </View>
                </>
              )}
            </>
          ) : null}
          {dirty ? (
            <AppText variant="caption" tone="warning" style={{ marginTop: 10 }}>
              {t('search.keyHintSaved')}
            </AppText>
          ) : null}
        </ScrollView>
      )}
      <ConfirmDialog
        visible={confirmClear}
        title={t('search.clearConfirm')}
        body={t('search.clearKeyBody')}
        confirmLabel={t('search.clearKey')}
        destructive
        onConfirm={() => void clearKey()}
        onCancel={() => setConfirmClear(false)}
        testID="searchSettings.clearConfirm"
      />
    </Screen>
  );
}
