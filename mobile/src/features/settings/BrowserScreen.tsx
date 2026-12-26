import React, { useCallback, useEffect, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, bool, obj, str, strOrNull, strings } from '../../core/json';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { Field, SegmentedChoice, SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Browser'>;

export function BrowserScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [settings, setSettings] = useState<JsonObject>({});
  const [pathDraft, setPathDraft] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await services.settings.getSettings();
      setSettings(raw);
      setPathDraft(str(raw, 'browserExecutablePath'));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const savedPath = str(settings, 'browserExecutablePath').trim();
  const dirty = pathDraft.trim() !== savedPath;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const save = async (patch: JsonObject, successMessage?: string, onDone?: () => void) => {
    if (busy) return;
    const previous = settings;
    setBusy(true);
    setNotice(null);
    setSettings(prev => ({ ...prev, ...patch }));
    try {
      const saved = await services.settings.applySettings(patch);
      setSettings(prev => ({ ...prev, ...saved, ...patch }));
      if (Object.prototype.hasOwnProperty.call(patch, 'browserExecutablePath')) {
        setPathDraft(str(saved, 'browserExecutablePath', str(patch, 'browserExecutablePath')));
      }
      setNotice({ tone: 'success', message: successMessage ?? t('browser.saved') });
      onDone?.();
    } catch (err) {
      setSettings(previous);
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('general.saveFailed'),
      });
    } finally {
      setBusy(false);
    }
  };

  const clearProfile = async () => {
    setConfirmClear(false);
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const saved = await services.settings.clearBrowserProfile();
      setSettings(saved);
      setPathDraft(str(saved, 'browserExecutablePath'));
      setNotice({ tone: 'success', message: t('browser.cleared') });
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('common.error'),
      });
    } finally {
      setBusy(false);
    }
  };

  const status = obj(settings, 'browserStatus');
  const enabled = bool(settings, 'browserEnabled');
  const approval = str(settings, 'browserAutoApprove', 'always') || 'always';
  const origins = strings(settings, 'browserAlwaysAllowOrigins');

  return (
    <Screen testID="browser.screen">
      <TopBar
        title={t('browser.title')}
        subtitle={session.ref.label}
        onBack={() => navigation.goBack()}
        testID="browser.topbar"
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
            testID="browser.error"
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
              <Notice tone={notice.tone} message={notice.message} testID="browser.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('browser.remoteNotice')} testID="browser.remoteNotice" />

          <View
            style={{
              marginTop: 12,
              borderRadius: 12,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              padding: 12,
              gap: 4,
            }}
            testID="browser.status"
          >
            <AppText variant="formBody" weight="600">
              {t('browser.status')}
            </AppText>
            {status ? (
              <>
                <AppText
                  variant="caption"
                  tone={bool(status, 'ready') ? 'success' : 'warning'}
                >
                  {bool(status, 'ready') ? t('browser.statusReady') : t('browser.statusUnavailable')}
                  {' · '}
                  {str(status, 'state', 'unknown')}
                  {strOrNull(status, 'brand') ? ` · ${strOrNull(status, 'brand')}` : ''}
                </AppText>
                {strOrNull(status, 'reason') ? (
                  <AppText variant="caption" tone="warning">
                    {t('browser.statusReason', { reason: strOrNull(status, 'reason') ?? '' })}
                  </AppText>
                ) : null}
                {strOrNull(status, 'executablePath') ? (
                  <AppText variant="caption" tone="tertiary">
                    {t('browser.executablePath', { path: strOrNull(status, 'executablePath') ?? '' })}
                  </AppText>
                ) : null}
                {strOrNull(status, 'headlessNote') ? (
                  <AppText variant="caption" tone="tertiary">
                    {strOrNull(status, 'headlessNote')}
                  </AppText>
                ) : null}
              </>
            ) : (
              <AppText variant="caption" tone="secondary">
                {t('browser.statusUnavailable')}
              </AppText>
            )}
            {bool(settings, 'browserRestartRequired') ? (
              <AppText variant="caption" tone="warning">
                {t('browser.restartRequired')}
              </AppText>
            ) : null}
          </View>

          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              marginTop: 14,
              minHeight: 68,
            }}
          >
            <View style={{ flex: 1, paddingRight: 12 }}>
              <AppText variant="formBody" weight="500">
                {t('browser.enable')}
              </AppText>
              <AppText variant="caption" tone="secondary">
                {t('browser.enableHint')}
              </AppText>
            </View>
            <SwitchControl
              value={enabled}
              disabled={busy}
              onValueChange={next => void save({ browserEnabled: next })}
              accessibilityLabel={t('browser.enable')}
              testID="browser.enabled"
            />
          </View>

          {enabled ? (
            <>
              <Hairline />
              <View style={{ marginTop: 14 }}>
                <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
                  {t('browser.approvalPolicy')}
                </AppText>
                <SegmentedChoice
                  testID="browser.approvalPolicy"
                  value={approval}
                  disabled={busy}
                  onChange={next => void save({ browserAutoApprove: next })}
                  options={[
                    { value: 'always', label: t('browser.alwaysAllow') },
                    { value: 'ask', label: t('browser.alwaysAsk') },
                  ]}
                />
                {origins.length > 0 ? (
                  <AppText variant="caption" tone="secondary" style={{ marginTop: 6 }}>
                    {t('browser.alwaysAllowOrigins', { origins: origins.join(', ') })}
                  </AppText>
                ) : null}
              </View>

              <View
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  marginTop: 12,
                  minHeight: 60,
                }}
              >
                <View style={{ flex: 1, paddingRight: 12 }}>
                  <AppText variant="formBody" weight="500">
                    {t('browser.headless')}
                  </AppText>
                  <AppText variant="caption" tone="secondary">
                    {t('browser.headlessHint')}
                  </AppText>
                </View>
                <SwitchControl
                  value={bool(settings, 'browserHeadless', true)}
                  disabled={busy}
                  onValueChange={next => void save({ browserHeadless: next })}
                  accessibilityLabel={t('browser.headless')}
                  testID="browser.headless"
                />
              </View>

              <View
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  minHeight: 60,
                }}
              >
                <View style={{ flex: 1, paddingRight: 12 }}>
                  <AppText variant="formBody" weight="500">
                    {t('browser.keepProfile')}
                  </AppText>
                  <AppText variant="caption" tone="secondary">
                    {t('browser.persistLoginHint')}
                  </AppText>
                </View>
                <SwitchControl
                  value={bool(settings, 'browserPersistLogin', true)}
                  disabled={busy}
                  onValueChange={next => void save({ browserPersistLogin: next })}
                  accessibilityLabel={t('browser.keepProfile')}
                  testID="browser.persistLogin"
                />
              </View>

              <Field
                label={t('browser.enginePath')}
                value={pathDraft}
                onChangeText={setPathDraft}
                placeholder={t('browser.enginePlaceholder')}
                hint={t('browser.pathHint')}
                autoCapitalize="none"
                autoCorrect={false}
                editable={!busy}
                testID="browser.enginePath"
              />
              <Button
                label={t('browser.savePath')}
                compact
                disabled={!dirty || busy}
                onPress={() =>
                  void save(
                    { browserExecutablePath: pathDraft.trim() },
                    t('browser.pathSaved'),
                  )
                }
                testID="browser.savePath"
              />
              <View style={{ height: 16 }} />
              <Button
                variant="secondary"
                label={t('browser.clearProfile')}
                icon="trash"
                disabled={busy}
                onPress={() => setConfirmClear(true)}
                testID="browser.clearProfile"
              />
            </>
          ) : (
            <AppText variant="caption" tone="tertiary" style={{ marginTop: 8 }}>
              {t('browser.disabledHint')}
            </AppText>
          )}
        </ScrollView>
      )}
      <ConfirmDialog
        visible={confirmClear}
        title={t('browser.clearConfirm')}
        body={t('browser.clearConfirmBody')}
        confirmLabel={t('browser.clear')}
        destructive
        submitting={busy}
        onConfirm={() => void clearProfile()}
        onCancel={() => setConfirmClear(false)}
        testID="browser.clearConfirm"
      />
    </Screen>
  );
}
