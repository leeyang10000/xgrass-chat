import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { KeyboardAvoidingView, Platform, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import {
  ProviderModel,
  ProviderView,
  ProvidersPayload,
  providerModelFromJson,
} from '../../core/models';
import {
  buildProviderPayload,
  providerFetchesRemote,
  providerIsEditable,
  validateProviderForm,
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
  SettingsPageShell,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'ProviderEdit'>;

interface FormState {
  id: string | null;
  displayName: string;
  baseUrl: string;
  apiKey: string;
  hasSavedKey: boolean;
  models: ProviderModel[];
  source: string;
  env: string[];
  baseUrlEnv: string[];
  retryMode: string | null;
}

function formFromProvider(provider: ProviderView): FormState {
  return {
    id: provider.id,
    displayName: provider.displayName,
    baseUrl: provider.baseUrl,
    apiKey: '',
    hasSavedKey: provider.hasApiKey,
    models: provider.models.map(model => ({ ...model })),
    source: provider.source,
    env: provider.env,
    baseUrlEnv: provider.baseUrlEnv,
    retryMode: provider.retryMode,
  };
}

function emptyForm(): FormState {
  return {
    id: null,
    displayName: '',
    baseUrl: '',
    apiKey: '',
    hasSavedKey: false,
    models: [],
    source: 'custom',
    env: [],
    baseUrlEnv: [],
    retryMode: null,
  };
}

function formSnapshot(form: FormState): string {
  return JSON.stringify({
    id: form.id,
    displayName: form.displayName,
    baseUrl: form.baseUrl,
    apiKey: form.apiKey,
    hasSavedKey: form.hasSavedKey,
    models: form.models,
    source: form.source,
    env: form.env,
    baseUrlEnv: form.baseUrlEnv,
    retryMode: form.retryMode,
  });
}

export function ProviderEditScreen({ navigation, route }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const providerId = route.params?.providerId;
  const [payload, setPayload] = useState<ProvidersPayload | null>(null);
  const [form, setForm] = useState<FormState | null>(null);
  const [initialSnapshot, setInitialSnapshot] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [fetching, setFetching] = useState(false);
  const [envStatus, setEnvStatus] = useState<Record<string, boolean>>({});
  const [confirmDelete, setConfirmDelete] = useState(false);
  const generation = session?.ref.generation ?? 0;
  const seq = useRef(0);

  const load = useCallback(async () => {
    if (!session) return;
    const current = ++seq.current;
    setLoading(true);
    setError(null);
    try {
      const data = await services.settings.getProviders();
      if (seq.current !== current) return;
      setPayload(data);
      if (providerId) {
        const provider = data.providers.find(p => p.id === providerId);
        if (!provider) {
          setError(t('common.notFound'));
          return;
        }
        const next = formFromProvider(provider);
        setForm(next);
        setInitialSnapshot(formSnapshot(next));
        if (provider.env.length) {
          services.settings
            .envStatus(provider.env)
            .then(status => {
              if (seq.current === current) setEnvStatus(status);
            })
            .catch(() => undefined);
        }
      } else {
        const next = emptyForm();
        setForm(next);
        setInitialSnapshot(formSnapshot(next));
      }
    } catch (err) {
      if (seq.current !== current) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq.current === current) setLoading(false);
    }
  }, [services, session, providerId, generation, t]);

  useEffect(() => {
    setForm(null);
    void load();
    return () => {
      seq.current += 1;
    };
  }, [load]);

  const dirty = form != null && formSnapshot(form) !== initialSnapshot;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const editable = providerIsEditable({ source: form?.source ?? 'custom' });
  const isNew = !providerId;

  const update = (patch: Partial<FormState>) => {
    setForm(prev => (prev ? { ...prev, ...patch } : prev));
    setFieldError(null);
    setNotice(null);
  };

  const validateAndBuild = (): { payload: Record<string, unknown> | null; error: string | null } => {
    if (!form) return { payload: null, error: t('common.error') };
    const errorKey = validateProviderForm({
      displayName: form.displayName,
      baseUrl: form.baseUrl,
      source: form.source,
      models: form.models,
      apiKey: form.apiKey,
    });
    if (errorKey) return { payload: null, error: t(errorKey) };
    const existing = payload?.providers ?? [];
    let id = form.id;
    if (!id) {
      const baseId =
        form.displayName
          .trim()
          .toLowerCase()
          .replace(/[^a-z0-9]+/g, '-')
          .replace(/^-+|-+$/g, '') || 'provider';
      let candidate = baseId;
      let n = 2;
      while (existing.some(p => p.id === candidate)) candidate = `${baseId}-${n++}`;
      id = candidate;
    }
    const batch = buildProviderPayload({
      id,
      displayName: form.displayName,
      baseUrl: form.baseUrl,
      source: form.source,
      apiKey: form.apiKey,
      models: form.models.filter(model => model.id.trim()),
      env: form.env,
      baseUrlEnv: form.baseUrlEnv,
      retryMode: form.retryMode,
    });
    return { payload: batch as Record<string, unknown>, error: null };
  };

  const save = async () => {
    if (saving || !form) return;
    const { payload: body, error: validationError } = validateAndBuild();
    if (!body) {
      setFieldError(validationError);
      return;
    }
    setSaving(true);
    setFieldError(null);
    setNotice(null);
    try {
      await services.settings.saveProvider(body);
      setInitialSnapshot(formSnapshot(form));
      guard.markClean();
      navigation.goBack();
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('models.saveFailed'),
      });
    } finally {
      setSaving(false);
    }
  };

  const fetchModels = async () => {
    if (!form || fetching) return;
    const base = form.baseUrl.trim();
    if (!base && !providerFetchesRemote(form.id)) {
      setFieldError(t('models.urlRequired'));
      return;
    }
    setFetching(true);
    setNotice(null);
    try {
      const remote = await services.settings.listRemoteModels(
        base,
        form.apiKey.trim() || null,
        form.id,
      );
      if (!remote.length) {
        setNotice({ tone: 'info', message: t('models.fetchEmpty') });
        return;
      }
      setForm(prev => {
        if (!prev) return prev;
        const merged = [...prev.models];
        for (const model of remote) {
          if (!merged.some(existing => existing.id === model.id)) merged.push(model);
        }
        return { ...prev, models: merged };
      });
      setNotice({
        tone: 'success',
        message: t('models.fetchSuccess', { count: remote.length }),
      });
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('models.fetchFailed'),
      });
    } finally {
      setFetching(false);
    }
  };

  const removeProvider = async () => {
    if (!form?.id) return;
    setConfirmDelete(false);
    setSaving(true);
    try {
      await services.settings.deleteProvider(form.id);
      setInitialSnapshot(formSnapshot(form));
      guard.markClean();
      navigation.goBack();
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('models.saveFailed'),
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Screen testID="providerEdit.screen">
      <TopBar
        title={isNew ? t('models.addProvider') : t('models.editProvider')}
        subtitle={`${t('settings.remoteNode')} · ${form?.displayName || t('models.addProvider')}`}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('action.save')}
            compact
            disabled={saving || !form || !dirty}
            submitting={saving}
            submittingLabel={t('action.saving')}
            onPress={() => void save()}
            testID="providerEdit.save.top"
          />
        }
        testID="providerEdit.topbar"
      />
      {loading && !form ? (
        <LoadingPane label={t('settings.loading')} />
      ) : !form ? (
        <View style={{ padding: 16 }}>
          <Notice
            tone="error"
            message={error ?? t('common.loadFailed')}
            actionLabel={t('action.retry')}
            onAction={() => void load()}
            testID="providerEdit.error"
          />
        </View>
      ) : (
        <KeyboardAvoidingView
          style={{ flex: 1 }}
          behavior={Platform.OS === 'ios' ? 'padding' : undefined}
        >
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
            <SeeGuard guard={guard} />
            {notice ? (
              <View style={{ marginBottom: 10 }}>
                <Notice tone={notice.tone} message={notice.message} testID="providerEdit.notice" />
              </View>
            ) : null}
            <AppText variant="caption" tone="tertiary" style={{ marginBottom: 10 }}>
              {t('settings.remoteNode')}
            </AppText>
            {form.env.length > 0 ? (
              <View style={{ marginBottom: 12 }}>
                <Notice
                  tone="info"
                  message={
                    Object.values(envStatus).some(Boolean)
                      ? t('models.envDetectedSummary', {
                          names: form.env.filter(name => envStatus[name]).join(', '),
                        })
                      : t('models.envMissingSummary', { names: form.env.join(', ') })
                  }
                />
              </View>
            ) : null}
            {!isNew && !editable.canEditName ? (
              <View style={{ marginBottom: 12 }}>
                <Notice
                  tone="info"
                  message={`${t('models.builtin')} / ${t('models.catalog')} · ${t('common.readOnly')}`}
                />
              </View>
            ) : null}
            <Field
              label={t('models.providerName')}
              value={form.displayName}
              onChangeText={text => update({ displayName: text })}
              placeholder="DeepSeek"
              editable={editable.canEditName && !saving}
              testID="providerEdit.name"
            />
            <Field
              label={t('models.baseUrl')}
              value={form.baseUrl}
              onChangeText={text => update({ baseUrl: text })}
              placeholder="https://api.example.com"
              autoCapitalize="none"
              autoCorrect={false}
              keyboardType="url"
              editable={editable.canEditUrl && !saving}
              testID="providerEdit.baseUrl"
            />
            <Field
              label={t('models.apiKey')}
              value={form.apiKey}
              onChangeText={text => update({ apiKey: text })}
              placeholder={
                form.hasSavedKey ? t('models.apiKeyKeep') : t('models.apiKey')
              }
              hint={form.hasSavedKey ? t('models.keyStored') : t('models.keyMissing')}
              secret
              autoCapitalize="none"
              autoCorrect={false}
              editable={!saving}
              testID="providerEdit.apiKey"
            />

            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                marginTop: 4,
                marginBottom: 4,
              }}
            >
              <AppText variant="label" tone="secondary" style={{ fontWeight: '600' }}>
                {t('models.models')}
              </AppText>
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}>
                {fetching ? (
                  <AppText variant="caption" tone="secondary">
                    {t('common.loading')}
                  </AppText>
                ) : null}
                <Button
                  variant="ghost"
                  label={t('models.fetch')}
                  compact
                  disabled={saving || fetching || (!form.baseUrl.trim() && !providerFetchesRemote(form.id))}
                  onPress={() => void fetchModels()}
                  testID="providerEdit.fetchModels"
                />
              </View>
            </View>

            {form.models.map((model, index) => (
              <View
                key={`${index}-${model.id}`}
                style={{
                  borderRadius: 12,
                  borderWidth: 1,
                  borderColor: colors.border,
                  backgroundColor: colors.surface,
                  padding: 10,
                  marginBottom: 8,
                }}
                testID={`providerEdit.model.${index}`}
              >
                <Field
                  label={t('models.modelId')}
                  value={model.id}
                  onChangeText={text => {
                    const next = [...form.models];
                    next[index] = {
                      ...model,
                      id: text,
                      name: model.name === model.id ? text : model.name,
                    };
                    update({ models: next });
                  }}
                  placeholder="deepseek-chat"
                  editable={editable.canEditModels && !saving}
                  containerStyle={{ marginBottom: 8 }}
                  testID={`providerEdit.model.${index}.id`}
                />
                <Field
                  label={t('models.contextWindow')}
                  value={model.contextWindow != null ? String(model.contextWindow) : ''}
                  onChangeText={text => {
                    const digits = text.replace(/[^\d]/g, '');
                    const next = [...form.models];
                    next[index] = {
                      ...model,
                      contextWindow: digits ? Number(digits) : null,
                    };
                    update({ models: next });
                  }}
                  placeholder={t('models.contextWindow')}
                  keyboardType="number-pad"
                  editable={editable.canEditModels && !saving}
                  hint={
                    model.detectedContextWindow != null
                      ? `${t('models.contextWindow')}: ${model.detectedContextWindow} tokens`
                      : undefined
                  }
                  containerStyle={{ marginBottom: 4 }}
                  testID={`providerEdit.model.${index}.context`}
                />
                {editable.canEditModels ? (
                  <Button
                    variant="ghost"
                    label={t('models.removeModel')}
                    compact
                    disabled={saving}
                    onPress={() =>
                      update({ models: form.models.filter((_, i) => i !== index) })
                    }
                    testID={`providerEdit.model.${index}.remove`}
                  />
                ) : null}
              </View>
            ))}
            {editable.canEditModels ? (
              <Button
                variant="ghost"
                label={t('models.addModel')}
                icon="plus"
                compact
                disabled={saving}
                onPress={() =>
                  update({
                    models: [
                      ...form.models,
                      {
                        id: '',
                        name: '',
                        contextWindow: null,
                        detectedContextWindow: null,
                        reasoningEfforts: null,
                      },
                    ],
                  })
                }
                style={{ alignSelf: 'flex-start' }}
                testID="providerEdit.addModel"
              />
            ) : null}

            {fieldError ? (
              <View style={{ marginTop: 8 }}>
                <Notice tone="error" message={fieldError} testID="providerEdit.fieldError" />
              </View>
            ) : null}

            <View style={{ height: 16 }} />
            <Button
              label={t('action.save')}
              submitting={saving}
              submittingLabel={t('action.saving')}
              disabled={!dirty}
              onPress={() => void save()}
              fullWidth
              testID="settings.model.save"
            />
            {!isNew && form.source === 'custom' ? (
              <View style={{ marginTop: 20 }}>
                <Button
                  variant="danger"
                  label={t('models.deleteCustom')}
                  disabled={saving}
                  onPress={() => setConfirmDelete(true)}
                  fullWidth
                  testID="providerEdit.delete"
                />
              </View>
            ) : null}
          </ScrollView>
        </KeyboardAvoidingView>
      )}
      {guard.dialog}
      <ConfirmDialog
        visible={confirmDelete}
        title={t('models.deleteProviderTitle', { name: form?.displayName ?? '' })}
        body={t('models.deleteProviderBody')}
        confirmLabel={t('action.delete')}
        destructive
        submitting={saving}
        onConfirm={() => void removeProvider()}
        onCancel={() => setConfirmDelete(false)}
        testID="providerEdit.deleteConfirm"
      />
    </Screen>
  );
}

function SeeGuard({ guard }: { guard: ReturnType<typeof useUnsavedLeave> }) {
  useEffect(() => {
    return () => {
      guard.resetBypass();
    };
  }, [guard]);
  return null;
}
