import React, { useCallback, useEffect, useState } from 'react';
import { ScrollView, TextInput, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, bool, str } from '../../core/json';
import {
  BUSY_SEND_OPTIONS,
  PERMISSION_OPTIONS,
  validateContextSizeK,
} from '../../core/settings';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { SegmentedChoice, SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'General'>;

const APPEARANCE_CHOICES: Array<{
  field: string;
  labelKey: string;
  options: Array<{ value: string; labelKey: string }>;
}> = [
  {
    field: 'afterDispatch',
    labelKey: 'general.afterDispatch',
    options: [
      { value: 'wait', labelKey: 'general.afterDispatchWait' },
      { value: 'continue', labelKey: 'general.afterDispatchContinue' },
    ],
  },
  {
    field: 'multiTask',
    labelKey: 'general.multiTask',
    options: [
      { value: 'parallel', labelKey: 'general.multiTaskParallel' },
      { value: 'serial', labelKey: 'general.multiTaskSerial' },
    ],
  },
  {
    field: 'onCrashTasks',
    labelKey: 'general.onCrashTasks',
    options: [
      { value: 'stop', labelKey: 'general.crashStop' },
      { value: 'continue', labelKey: 'general.crashContinue' },
    ],
  },
  {
    field: 'onInterrupt',
    labelKey: 'general.onInterrupt',
    options: [
      { value: 'stop', labelKey: 'general.interruptStop' },
      { value: 'message', labelKey: 'general.interruptMessage' },
    ],
  },
  {
    field: 'imageRead',
    labelKey: 'general.imageRead',
    options: [
      { value: 'tool', labelKey: 'general.imageTool' },
      { value: 'direct', labelKey: 'general.imageDirect' },
    ],
  },
  {
    field: 'transcriptView',
    labelKey: 'general.transcriptView',
    options: [
      { value: 'compact', labelKey: 'general.transcriptCompact' },
      { value: 'standard', labelKey: 'general.transcriptStandard' },
      { value: 'detailed', labelKey: 'general.transcriptDetailed' },
      { value: 'verbose', labelKey: 'general.transcriptVerbose' },
    ],
  },
  {
    field: 'collapseTiming',
    labelKey: 'general.collapseTiming',
    options: [
      { value: 'completion', labelKey: 'general.collapseCompletion' },
      { value: 'next-input', labelKey: 'general.collapseNextInput' },
    ],
  },
  {
    field: 'foldedReplies',
    labelKey: 'general.foldedReplies',
    options: [
      { value: 'all', labelKey: 'general.foldedAll' },
      { value: 'final', labelKey: 'general.foldedFinal' },
    ],
  },
];

export function GeneralScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors, type, systemFontScale } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [settings, setSettings] = useState<JsonObject>({});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [contextDraft, setContextDraft] = useState('128');
  const [contextError, setContextError] = useState<string | null>(null);
  const [confirmDanger, setConfirmDanger] = useState(false);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await services.settings.getSettings();
      setSettings(raw);
      const ctx = raw.contextSizeK;
      setContextDraft(
        typeof ctx === 'number' || typeof ctx === 'string'
          ? String(ctx)
          : '128',
      );
      setContextError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const savedContext = String(
    typeof settings.contextSizeK === 'number' || typeof settings.contextSizeK === 'string'
      ? settings.contextSizeK
      : '128',
  );
  const dirty = contextDraft.trim() !== savedContext;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const saveAppearance = async (field: string, value: string | boolean) => {
    if (busy) return;
    const previous = settings;
    setBusy(true);
    setNotice(null);
    setSettings(prev => ({ ...prev, [field]: value }));
    try {
      const saved = await services.settings.applyAppearance({ [field]: value });
      setSettings(prev => ({ ...prev, ...saved, [field]: saved[field] ?? value }));
      if (field === 'busySend') {
        await services.setBusySendPolicy(value === 'now' ? 'now' : 'queue');
      }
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

  const saveSettingsPatch = async (patch: JsonObject) => {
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
      throw err;
    } finally {
      setBusy(false);
    }
  };

  const choosePermission = (next: string) => {
    if (next === str(settings, 'permission', 'workspace-write')) return;
    if (next === 'danger-full-access') {
      setConfirmDanger(true);
      return;
    }
    void saveSettingsPatch({ permission: next }).catch(() => undefined);
  };

  const saveContext = async () => {
    const value = validateContextSizeK(contextDraft);
    if (value == null) {
      setContextError(t('general.invalidContext'));
      return;
    }
    setContextError(null);
    try {
      await saveSettingsPatch({ contextSizeK: value });
      setContextDraft(String(value));
      guard.markClean();
    } catch {
      // failure restored prior value and notice
    }
  };

  const busySend = str(settings, 'busySend', 'queue') || 'queue';
  const permission = str(settings, 'permission', 'workspace-write');

  return (
    <Screen testID="general.screen">
      <TopBar
        title={t('general.title')}
        subtitle={session.ref.label}
        onBack={() => navigation.goBack()}
        testID="general.topbar"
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
            testID="general.error"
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
              <Notice tone={notice.tone} message={notice.message} testID="general.notice" />
            </View>
          ) : null}
          <AppText variant="caption" tone="tertiary" style={{ marginBottom: 10 }}>
            {t('settings.remoteNode')}
          </AppText>

          <FieldLabel label={t('general.busySend')} />
          <SegmentedChoice
            testID="general.busySend"
            value={busySend}
            disabled={busy}
            onChange={next => void saveAppearance('busySend', next)}
            options={[
              { value: 'queue', label: t('general.busyQueue') },
              { value: 'now', label: t('general.busySteer') },
            ]}
          />

          {APPEARANCE_CHOICES.map(choice => (
            <View key={choice.field} style={{ marginTop: 14 }}>
              <FieldLabel label={t(choice.labelKey)} />
              <SegmentedChoice
                testID={`general.${choice.field}`}
                wrap
                disabled={busy}
                value={str(settings, choice.field, choice.options[0].value)}
                onChange={next => void saveAppearance(choice.field, next)}
                options={choice.options.map(option => ({
                  value: option.value,
                  label: t(option.labelKey),
                }))}
              />
            </View>
          ))}

          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              justifyContent: 'space-between',
              marginTop: 16,
              minHeight: 52,
            }}
          >
            <View style={{ flex: 1, paddingRight: 12 }}>
              <AppText variant="formBody" weight="500">
                {t('general.codeCollapsed')}
              </AppText>
              <AppText variant="caption" tone="secondary">
                {t('general.codeCollapsedHint')}
              </AppText>
            </View>
            <SwitchControl
              value={bool(settings, 'codeBlockCollapsed', true)}
              disabled={busy}
              onValueChange={next => void saveAppearance('codeBlockCollapsed', next)}
              accessibilityLabel={t('general.codeCollapsed')}
              testID="general.codeCollapsed"
            />
          </View>

          <Hairline />
          <View style={{ marginTop: 12 }}>
            <FieldLabel label={t('general.permission')} />
            <SegmentedChoice
              testID="general.permission"
              wrap
              disabled={busy}
              value={permission}
              onChange={choosePermission}
              options={PERMISSION_OPTIONS.map(option => ({
                value: option.value,
                label: t(option.labelKey),
              }))}
            />
          </View>

          <View style={{ marginTop: 16 }}>
            <FieldLabel label={`${t('general.contextLimit')} (${t('general.contextUnit')})`} />
            <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
              <TextInput
                testID="general.contextSize"
                accessibilityLabel={t('general.contextLimit')}
                value={contextDraft}
                onChangeText={text => {
                  setContextDraft(text.replace(/[^\d]/g, '').slice(0, 4));
                  setContextError(null);
                }}
                keyboardType="number-pad"
                allowFontScaling={false}
                editable={!busy}
                style={{
                  width: 90,
                  minHeight: 48,
                  borderRadius: 12,
                  borderWidth: 1.5,
                  borderColor: contextError ? colors.danger : colors.border,
                  backgroundColor: colors.inputBg,
                  paddingHorizontal: 12,
                  color: colors.text,
                  fontSize: type.formBody.fontSize * systemFontScale,
                }}
              />
              <AppText variant="formBody" tone="secondary">
                {t('general.contextUnit')}
              </AppText>
              <Button
                label={t('general.save')}
                compact
                disabled={busy || !dirty}
                submitting={busy}
                submittingLabel={t('action.saving')}
                onPress={() => void saveContext()}
                testID="general.contextSize.save"
              />
            </View>
            {contextError ? (
              <AppText variant="caption" tone="danger" style={{ marginTop: 4 }}>
                {contextError}
              </AppText>
            ) : (
              <AppText variant="caption" tone="tertiary" style={{ marginTop: 4 }}>
                {t('general.contextHint')}
              </AppText>
            )}
          </View>
        </ScrollView>
      )}
      <ConfirmDialog
        visible={confirmDanger}
        title={t('general.permissionConfirmTitle')}
        body={t('general.permissionConfirmBody')}
        confirmLabel={t('action.confirm')}
        destructive
        onConfirm={() => {
          setConfirmDanger(false);
          void saveSettingsPatch({ permission: 'danger-full-access' }).catch(() => undefined);
        }}
        onCancel={() => setConfirmDanger(false)}
        testID="general.permissionConfirm"
      />
    </Screen>
  );
}

function FieldLabel({ label }: { label: string }) {
  return (
    <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
      {label}
    </AppText>
  );
}

void BUSY_SEND_OPTIONS;
void TextButton;
