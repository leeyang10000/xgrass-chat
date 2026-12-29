import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Pressable, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import {
  ProviderModel,
  ProvidersPayload,
  providersFromJson,
} from '../../core/models';
import { JsonObject, bool, obj, str, strOrNull } from '../../core/json';
import { validateContextSizeK } from '../../core/settings';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, Sheet } from '../../design/components/Feedback';
import { Field } from '../../design/components/Field';
import { ActionRow, SettingRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import {
  NodeRequiredScreen,
  SettingsAsyncState,
  SettingsPageShell,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Models'>;

function contextSizeDraft(
  settings: JsonObject,
  key: 'contextSizeK' | 'workerContextSizeK',
): string {
  const raw =
    settings[key] ?? (key === 'workerContextSizeK' ? settings.contextSizeK : undefined);
  return typeof raw === 'number' || typeof raw === 'string' ? String(raw) : '262';
}

export function ModelsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [payload, setPayload] = useState<ProvidersPayload | null>(null);
  const [settings, setSettings] = useState<JsonObject>({});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [modelPicker, setModelPicker] = useState(false);
  const [thinkingPicker, setThinkingPicker] = useState(false);
  const [workdirDraft, setWorkdirDraft] = useState<string | null>(null);
  const [workdirError, setWorkdirError] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ProvidersPayload['providers'][number] | null>(null);
  const [chatContext, setChatContext] = useState('');
  const [workerContext, setWorkerContext] = useState('');
  const [chatContextError, setChatContextError] = useState<string | null>(null);
  const [workerContextError, setWorkerContextError] = useState<string | null>(null);
  const seq = useRef(0);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    const current = ++seq.current;
    setLoading(true);
    setError(null);
    try {
      const [providers, rawSettings] = await Promise.all([
        services.settings.getProviders(),
        services.settings.getSettings(),
      ]);
      if (seq.current !== current) return;
      setPayload(providers);
      setSettings(rawSettings);
      setChatContext(contextSizeDraft(rawSettings, 'contextSizeK'));
      setWorkerContext(contextSizeDraft(rawSettings, 'workerContextSizeK'));
      setChatContextError(null);
      setWorkerContextError(null);
    } catch (err) {
      if (seq.current !== current) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq.current === current) setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    setPayload(null);
    setNotice(null);
    void load();
    return () => {
      seq.current += 1;
    };
  }, [load]);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const run = async (action: () => Promise<void>, successMessage?: string) => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      await action();
      if (successMessage) setNotice({ tone: 'success', message: successMessage });
    } catch (err) {
      setNotice({ tone: 'error', message: err instanceof Error ? err.message : t('models.saveFailed') });
    } finally {
      setBusy(false);
    }
  };

  const selectModel = (providerId: string, modelId: string) =>
    run(async () => {
      const next = await services.settings.selectModel(providerId, modelId);
      setPayload(next);
      setModelPicker(false);
    }, t('models.selected'));

  const chooseThinking = (effort: string | null) =>
    run(async () => {
      await services.settings.applySettings(
        effort ? { thinking: effort } : { thinkingClear: true },
      );
      const next = await services.settings.getProviders();
      setPayload(next);
      setThinkingPicker(false);
    }, effort ? t('models.reasoningSaved') : t('models.reasoningAutoSaved'));

  const saveContextSize = (
    field: 'contextSizeK' | 'workerContextSizeK',
    draft: string,
    setDraft: (value: string) => void,
    setError: (value: string | null) => void,
  ) =>
    run(async () => {
      const value = validateContextSizeK(draft);
      if (value == null) {
        setError(t('general.invalidContext'));
        return;
      }
      const current = contextSizeDraft(settings, field);
      if (String(value) === current) {
        setDraft(String(value));
        setError(null);
        return;
      }
      setError(null);
      const saved = await services.settings.applySettings({ [field]: value });
      setSettings(saved);
      setDraft(String(saved[field] ?? value));
    });

  const saveWorkdir = () =>
    run(async () => {
      if (!workdirDraft || !workdirDraft.trim()) {
        setWorkdirError(t('models.workdirRequired'));
        return;
      }
      const saved = await services.settings.applySettings({ workdir: workdirDraft.trim() });
      setSettings(saved);
      setWorkdirDraft(null);
    }, t('models.workdirSaved'));

  const deleteProvider = () =>
    run(async () => {
      if (!deleteTarget) return;
      const target = deleteTarget;
      setDeleteTarget(null);
      const next = await services.settings.deleteProvider(target.id);
      setPayload(next);
    }, t('models.providerDeleted'));

  const activeProvider = payload?.providers.find(p => p.id === payload.activeProvider);
  const providerLabel = (provider: ProvidersPayload['providers'][number]): string => {
    if (provider.source === 'builtin') return t('models.builtin');
    if (provider.source === 'catalog') return t('models.catalog');
    return t('models.custom');
  };

  return (
    <SettingsPageShell
      title={t('models.title')}
      subtitle={session.ref.label}
      onBack={() => navigation.goBack()}
      testID="models.screen"
    >
      {notice ? (
        <View style={{ marginBottom: 10 }}>
          <Notice tone={notice.tone} message={notice.message} testID="models.notice" />
        </View>
      ) : null}
      <SettingsAsyncState
        loading={loading && !payload}
        error={error}
        onRetry={() => void load()}
        testID="models.state"
      >
        {() => (
          <>
            <View
              style={{
                borderRadius: 16,
                borderWidth: 1,
                borderColor: colors.border,
                backgroundColor: colors.surface,
                overflow: 'hidden',
              }}
            >
              <SettingRow
                title={t('models.currentProvider')}
                value={activeProvider?.displayName ?? payload?.activeProvider ?? t('models.emptyValue')}
                onPress={() => setModelPicker(true)}
                testID="models.provider.select"
              />
              <SettingRow
                title={t('models.currentModel')}
                value={payload?.activeModel ?? t('models.emptyValue')}
                onPress={() => setModelPicker(true)}
                testID="models.model.select"
              />
              <SettingRow
                title={t('models.reasoning')}
                value={payload?.thinking || t('models.reasoningAuto')}
                onPress={() => setThinkingPicker(true)}
                testID="models.reasoning.select"
              />
              <SettingRow
                title={t('models.workerModels')}
                value={
                  payload && payload.workerModels.length > 0
                    ? t('models.workerRoutes', { count: payload.workerModels.length })
                    : t('models.workerDefault')
                }
                onPress={() => navigation.navigate('WorkerModels')}
                testID="models.workerModels"
                last
              />
            </View>

            <View style={{ marginTop: 16 }}>
              <Field
                label={`${t('models.chatContext')} (${t('general.contextUnit')})`}
                value={chatContext}
                helper={t('models.chatContextHint')}
                error={chatContextError}
                keyboardType="number-pad"
                editable={!busy}
                testID="models.chatContext"
                onChangeText={text => {
                  setChatContext(text.replace(/[^\d]/g, '').slice(0, 4));
                  setChatContextError(null);
                }}
                onBlur={() =>
                  void saveContextSize(
                    'contextSizeK',
                    chatContext,
                    setChatContext,
                    setChatContextError,
                  )
                }
              />
              <Field
                label={`${t('models.workerContext')} (${t('general.contextUnit')})`}
                value={workerContext}
                helper={t('models.workerContextHint')}
                error={workerContextError}
                keyboardType="number-pad"
                editable={!busy}
                testID="models.workerContext"
                onChangeText={text => {
                  setWorkerContext(text.replace(/[^\d]/g, '').slice(0, 4));
                  setWorkerContextError(null);
                }}
                onBlur={() =>
                  void saveContextSize(
                    'workerContextSizeK',
                    workerContext,
                    setWorkerContext,
                    setWorkerContextError,
                  )
                }
              />
            </View>

            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                paddingTop: 20,
                paddingBottom: 6,
              }}
            >
              <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
                {t('models.providers')}
              </AppText>
              <Button
                variant="ghost"
                label={t('models.addProvider')}
                icon="plus"
                compact
                onPress={() => navigation.navigate('ProviderEdit', {})}
                testID="models.addProvider"
              />
            </View>

            {payload && payload.providers.length === 0 ? (
              <View
                style={{
                  borderRadius: 16,
                  borderWidth: 1,
                  borderColor: colors.border,
                  backgroundColor: colors.surface,
                  padding: 16,
                  alignItems: 'center',
                  gap: 10,
                }}
                testID="models.providers.empty"
              >
                <AppText variant="formBody" tone="secondary" style={{ textAlign: 'center' }}>
                  {t('models.noProviders')}
                </AppText>
                <Button
                  label={t('models.addProvider')}
                  icon="plus"
                  onPress={() => navigation.navigate('ProviderEdit', {})}
                  testID="models.addProvider.empty"
                />
              </View>
            ) : (
              <View
                style={{
                  borderRadius: 16,
                  borderWidth: 1,
                  borderColor: colors.border,
                  backgroundColor: colors.surface,
                  overflow: 'hidden',
                }}
              >
                {(payload?.providers ?? []).map((provider, index) => {
                  const subtitle = [
                    provider.baseUrl || t('models.defaultBaseUrl'),
                    t('models.modelCount', { count: provider.models.length }),
                    provider.hasApiKey ? t('models.keyStored') : t('models.keyMissing'),
                  ].join(' · ');
                  return (
                    <View key={provider.id}>
                      <Pressable
                        accessibilityRole="button"
                        accessibilityLabel={`${provider.displayName} ${subtitle}`}
                        onPress={() => navigation.navigate('ProviderEdit', { providerId: provider.id })}
                        style={{ paddingHorizontal: 16, paddingVertical: 12, minHeight: 68 }}
                        testID={`models.provider.${provider.id}.edit`}
                      >
                        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                          <AppText variant="formBody" weight="600" numberOfLines={1} style={{ flexShrink: 1 }}>
                            {provider.displayName}
                          </AppText>
                          <View
                            style={{
                              paddingHorizontal: 6,
                              paddingVertical: 1,
                              borderRadius: 8,
                              backgroundColor: colors.surfaceStrong,
                            }}
                          >
                            <AppText variant="caption" tone="secondary">
                              {providerLabel(provider)}
                            </AppText>
                          </View>
                          <View style={{ flex: 1 }} />
                          <TextButton
                            label={t('action.edit')}
                            onPress={() => navigation.navigate('ProviderEdit', { providerId: provider.id })}
                            testID={`models.provider.${provider.id}.editButton`}
                          />
                        </View>
                        <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
                          {subtitle}
                        </AppText>
                        {provider.env.length > 0 ? (
                          <AppText variant="caption" tone="tertiary" style={{ marginTop: 2 }}>
                            {t('models.envDetected')}: {provider.env.join(', ')}
                          </AppText>
                        ) : null}
                        {!provider.ready ? (
                          <AppText variant="caption" tone="warning" style={{ marginTop: 2 }}>
                            {t('models.notReady')}
                          </AppText>
                        ) : null}
                      </Pressable>
                      {index < (payload?.providers.length ?? 0) - 1 ? <Hairline inset={16} /> : null}
                    </View>
                  );
                })}
              </View>
            )}

            <View style={{ height: 16 }} />
            <View
              style={{
                borderRadius: 16,
                borderWidth: 1,
                borderColor: colors.border,
                backgroundColor: colors.surface,
                overflow: 'hidden',
              }}
            >
              <SettingRow
                title={t('models.workdir')}
                value={str(settings, 'workdir') || t('models.nodePath')}
                onPress={() => {
                  setWorkdirDraft(str(settings, 'workdir'));
                  setWorkdirError(null);
                }}
                testID="models.workdir"
                last
              />
            </View>
            <AppText variant="caption" tone="tertiary" style={{ marginTop: 8 }}>
              {t('models.workdirHint')}
            </AppText>
          </>
        )}
      </SettingsAsyncState>

      <Sheet
        visible={modelPicker}
        onClose={() => setModelPicker(false)}
        title={t('models.selectModel')}
        testID="models.modelPicker"
      >
        {!payload || payload.providers.length === 0 ? (
          <View style={{ padding: 16 }}>
            <AppText variant="formBody" tone="secondary">
              {t('models.providerRequired')}
            </AppText>
          </View>
        ) : (
          payload.providers.map(provider => (
            <View key={provider.id}>
              <AppText variant="caption" tone="secondary" style={{ paddingHorizontal: 16, paddingTop: 8, paddingBottom: 4, fontWeight: '600' }}>
                {provider.displayName}
              </AppText>
              {provider.models.map(model => {
                const active =
                  provider.id === payload.activeProvider && model.id === payload.activeModel;
                return (
                  <SheetChoiceRow
                    key={`${provider.id}:${model.id}`}
                    label={model.name || model.id}
                    subtitle={model.name && model.name !== model.id ? model.id : undefined}
                    active={active}
                    disabled={busy}
                    onPress={() => void selectModel(provider.id, model.id)}
                    testID={`models.modelPicker.${provider.id}.${model.id}`}
                  />
                );
              })}
            </View>
          ))
        )}
      </Sheet>

      <Sheet
        visible={thinkingPicker}
        onClose={() => setThinkingPicker(false)}
        title={t('models.reasoningTitle')}
        testID="models.thinkingPicker"
      >
        <SheetChoiceRow
          label={t('models.reasoningAuto')}
          active={!payload?.thinking}
          disabled={busy}
          onPress={() => void chooseThinking(null)}
          testID="models.thinking.auto"
        />
        {(payload?.reasoning?.efforts ?? []).map(effort => (
          <SheetChoiceRow
            key={effort.id}
            label={effort.name}
            subtitle={effort.wire && effort.wire !== effort.id ? effort.wire : undefined}
            active={
              payload?.thinking === effort.id || payload?.thinking === effort.wire
            }
            disabled={busy}
            onPress={() => void chooseThinking(effort.wire ?? effort.id)}
            testID={`models.thinking.${effort.id}`}
          />
        ))}
        {payload && (payload.reasoning?.efforts?.length ?? 0) === 0 ? (
          <View style={{ padding: 16 }}>
            <AppText variant="formBody" tone="secondary">
              {t('models.noEfforts')}
            </AppText>
          </View>
        ) : null}
      </Sheet>

      <Sheet
        visible={workdirDraft != null}
        onClose={() => setWorkdirDraft(null)}
        title={t('models.workdirTitle')}
        testID="models.workdirSheet"
        footer={
          <>
            <Button
              variant="secondary"
              label={t('action.cancel')}
              onPress={() => setWorkdirDraft(null)}
              disabled={busy}
              testID="models.workdir.cancel"
            />
            <Button
              label={t('action.save')}
              submitting={busy}
              submittingLabel={t('action.saving')}
              onPress={() => void saveWorkdir()}
              testID="settings.model.save.workdir"
            />
          </>
        }
      >
        <View style={{ paddingHorizontal: 16 }}>
          <AppText variant="caption" tone="secondary" style={{ marginBottom: 8 }}>
            {t('models.workdirHint')}
          </AppText>
          <Field
            label={t('models.workdirTitle')}
            value={workdirDraft ?? ''}
            onChangeText={text => {
              setWorkdirDraft(text);
              setWorkdirError(null);
            }}
            error={workdirError}
            placeholder="/workspace"
            autoCapitalize="none"
            autoCorrect={false}
            testID="models.workdir.input"
          />
        </View>
      </Sheet>

      <ConfirmDialog
        visible={deleteTarget != null}
        title={t('models.deleteProviderTitle', { name: deleteTarget?.displayName ?? '' })}
        body={t('models.deleteProviderBody')}
        confirmLabel={t('action.delete')}
        destructive
        onConfirm={() => void deleteProvider()}
        onCancel={() => setDeleteTarget(null)}
        testID="models.deleteConfirm"
      />
    </SettingsPageShell>
  );
}

export function SheetChoiceRow({
  label,
  subtitle,
  active,
  disabled,
  onPress,
  testID,
}: {
  label: string;
  subtitle?: string;
  active?: boolean;
  disabled?: boolean;
  onPress: () => void;
  testID?: string;
}) {
  const { colors } = useAppTheme();
  return (
    <Pressable
      accessibilityRole="radio"
      accessibilityLabel={label}
      accessibilityState={{ checked: Boolean(active), disabled: Boolean(disabled) }}
      disabled={disabled}
      onPress={onPress}
      style={{
        minHeight: 48,
        paddingHorizontal: 16,
        paddingVertical: 8,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 10,
        opacity: disabled ? 0.5 : 1,
      }}
      testID={testID}
    >
      <View style={{ width: 22 }}>
        {active ? <Icon name="check" size={18} color={colors.primary} /> : null}
      </View>
      <View style={{ flex: 1, minWidth: 0 }}>
        <AppText variant="formBody">{label}</AppText>
        {subtitle ? (
          <AppText variant="caption" tone="secondary">
            {subtitle}
          </AppText>
        ) : null}
      </View>
    </Pressable>
  );
}

export { ActionRow, ScrollView, insetsOf, useMemo };
function insetsOf() {
  return 0;
}
