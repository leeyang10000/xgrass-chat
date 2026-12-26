import React, { useCallback, useEffect, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, bool, obj, str, strOrNull, strings } from '../../core/json';
import { HarnessError } from '../../core/errors';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { SegmentedChoice, SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { NodeRequiredScreen } from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Desktop'>;

export function DesktopScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [settings, setSettings] = useState<JsonObject>({});
  const [cuaStatus, setCuaStatus] = useState<JsonObject | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [confirmRevoke, setConfirmRevoke] = useState(false);
  const [confirmSystemInput, setConfirmSystemInput] = useState(false);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await services.settings.getSettings();
      setSettings(raw);
      setCuaStatus(obj(raw, 'cuaStatus'));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const save = async (patch: JsonObject) => {
    if (busy) return;
    const previous = settings;
    setBusy(true);
    setNotice(null);
    setSettings(prev => ({ ...prev, ...patch }));
    try {
      const saved = await services.settings.applySettings(patch);
      setSettings(prev => ({ ...prev, ...saved, ...patch }));
      setNotice({ tone: 'success', message: t('general.appearanceSaved') });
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

  const check = async () => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const result = await services.settings.checkCua();
      setCuaStatus(result);
      setNotice({ tone: 'success', message: t('desktop.checkDone') });
    } catch (err) {
      if (err instanceof HarnessError && err.status === 404) {
        try {
          const raw = await services.settings.getSettings();
          setSettings(raw);
          setCuaStatus(obj(raw, 'cuaStatus'));
          setNotice({ tone: 'info', message: t('desktop.checkDone') });
        } catch (fallbackError) {
          setNotice({
            tone: 'error',
            message: fallbackError instanceof Error ? fallbackError.message : t('common.error'),
          });
        }
      } else {
        setNotice({
          tone: 'error',
          message: err instanceof Error ? err.message : t('common.error'),
        });
      }
    } finally {
      setBusy(false);
    }
  };

  const revoke = async () => {
    setConfirmRevoke(false);
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const result = await services.settings.revokeCua();
      setCuaStatus(result);
      setNotice({ tone: 'success', message: t('desktop.revoked') });
      try {
        setSettings(await services.settings.getSettings());
      } catch {
        // keep current state
      }
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('common.error'),
      });
    } finally {
      setBusy(false);
    }
  };

  const enabled = bool(settings, 'cuaEnabled');
  const approval = str(settings, 'cuaAutoApprove', 'ask') || 'ask';
  const allowed = strings(settings, 'cuaAlwaysAllowApps');

  return (
    <Screen testID="desktop.screen">
      <TopBar
        title={t('desktop.title')}
        subtitle={session.ref.label}
        onBack={() => navigation.goBack()}
        testID="desktop.topbar"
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
            testID="desktop.error"
          />
        </View>
      ) : (
        <ScrollView
          contentContainerStyle={{
            width: '100%',
            maxWidth: 560,
            alignSelf: 'center',
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: insets.bottom + 32,
          }}
        >
          {notice ? (
            <View style={{ marginBottom: 10 }}>
              <Notice tone={notice.tone} message={notice.message} testID="desktop.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('browser.remoteNotice')} testID="desktop.remoteNotice" />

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
            testID="desktop.status"
          >
            <AppText variant="formBody" weight="600">
              {t('desktop.statusTitle')}
            </AppText>
            {!cuaStatus ? (
              <AppText variant="caption" tone="secondary">
                {t('desktop.neverChecked')}
              </AppText>
            ) : (
              <>
                <AppText variant="caption" tone={bool(cuaStatus, 'ready') ? 'success' : 'warning'}>
                  {bool(cuaStatus, 'ready') ? t('desktop.ready') : t('desktop.unavailable')}
                  {' · '}
                  {str(cuaStatus, 'state', 'unknown')}
                  {strOrNull(cuaStatus, 'version') ? ` · v${strOrNull(cuaStatus, 'version')}` : ''}
                  {strOrNull(cuaStatus, 'platform') ? ` · ${strOrNull(cuaStatus, 'platform')}` : ''}
                </AppText>
                {strOrNull(cuaStatus, 'reason') ? (
                  <AppText variant="caption" tone="warning">
                    {t('desktop.reason', { reason: strOrNull(cuaStatus, 'reason') ?? '' })}
                  </AppText>
                ) : null}
                {strings(cuaStatus, 'notes').map(note => (
                  <AppText key={note} variant="caption" tone="tertiary">
                    {note}
                  </AppText>
                ))}
              </>
            )}
            {allowed.length > 0 ? (
              <AppText variant="caption" tone="tertiary">
                {t('desktop.allowedApps', { apps: allowed.join(', ') })}
              </AppText>
            ) : null}
          </View>

          <View style={{ flexDirection: 'row', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
            <Button
              variant="secondary"
              label={busy ? t('common.loading') : t('desktop.check')}
              onPress={() => void check()}
              disabled={busy}
              testID="desktop.check"
            />
            <Button
              variant="danger"
              label={t('desktop.revoke')}
              onPress={() => setConfirmRevoke(true)}
              disabled={busy}
              testID="desktop.revoke"
            />
          </View>

          <Hairline />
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
                {t('desktop.enable')}
              </AppText>
              <AppText variant="caption" tone="secondary">
                {t('desktop.enableHint')}
              </AppText>
            </View>
            <SwitchControl
              value={enabled}
              disabled={busy}
              onValueChange={next => void save({ cuaEnabled: next })}
              accessibilityLabel={t('desktop.enable')}
              testID="desktop.enabled"
            />
          </View>

          {enabled ? (
            <>
              <View style={{ marginTop: 8 }}>
                <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
                  {t('desktop.approvalPolicy')}
                </AppText>
                <SegmentedChoice
                  testID="desktop.approvalPolicy"
                  value={approval}
                  disabled={busy}
                  onChange={next => void save({ cuaAutoApprove: next })}
                  options={[
                    { value: 'always', label: t('desktop.alwaysAllow') },
                    { value: 'ask', label: t('desktop.alwaysAsk') },
                  ]}
                />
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
                    {t('desktop.systemInput')}
                  </AppText>
                  <AppText variant="caption" tone="secondary">
                    {t('desktop.systemInputHint')}
                  </AppText>
                </View>
                <SwitchControl
                  value={bool(settings, 'cuaAllowSystemInput')}
                  disabled={busy}
                  onValueChange={next => {
                    if (next) setConfirmSystemInput(true);
                    else void save({ cuaAllowSystemInput: false });
                  }}
                  accessibilityLabel={t('desktop.systemInput')}
                  testID="desktop.systemInput"
                />
              </View>
            </>
          ) : null}
        </ScrollView>
      )}
      <ConfirmDialog
        visible={confirmSystemInput}
        title={t('desktop.systemInputConfirmTitle')}
        body={t('desktop.systemInputConfirmBody')}
        confirmLabel={t('desktop.highRiskConfirm')}
        destructive
        onConfirm={() => {
          setConfirmSystemInput(false);
          void save({ cuaAllowSystemInput: true });
        }}
        onCancel={() => setConfirmSystemInput(false)}
        testID="desktop.systemInputConfirm"
      />
      <ConfirmDialog
        visible={confirmRevoke}
        title={t('desktop.revokeTitle')}
        body={t('desktop.revokeBody')}
        confirmLabel={t('desktop.revoke')}
        destructive
        submitting={busy}
        onConfirm={() => void revoke()}
        onCancel={() => setConfirmRevoke(false)}
        testID="desktop.revokeConfirm"
      />
    </Screen>
  );
}
