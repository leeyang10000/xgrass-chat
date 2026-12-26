import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Pressable, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { ProvidersPayload } from '../../core/models';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'WorkerModels'>;

export function WorkerModelsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [payload, setPayload] = useState<ProvidersPayload | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [initial, setInitial] = useState<Set<string>>(new Set());
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const data = await services.settings.getProviders();
      setPayload(data);
      const keys = new Set<string>();
      for (const raw of data.workerModels) {
        if (!raw || typeof raw !== 'object' || Array.isArray(raw)) continue;
        const item = raw as Record<string, unknown>;
        if (typeof item.provider === 'string' && typeof item.model === 'string') {
          keys.add(`${item.provider}\u0000${item.model}`);
        }
      }
      setSelected(new Set(keys));
      setInitial(new Set(keys));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const dirty = useMemo(
    () =>
      selected.size !== initial.size ||
      Array.from(selected).some(key => !initial.has(key)),
    [selected, initial],
  );
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const toggle = (key: string) => {
    setSelected(prev => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const save = async () => {
    if (saving) return;
    setSaving(true);
    setNotice(null);
    try {
      const models = Array.from(selected).map(key => {
        const [provider, model] = key.split('\u0000');
        return { provider, model };
      });
      await services.settings.setWorkerModels(models);
      setInitial(new Set(selected));
      guard.markClean();
      navigation.goBack();
    } catch (err) {
      setNotice(err instanceof Error ? err.message : t('models.saveFailed'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Screen testID="workerModels.screen">
      <TopBar
        title={t('models.workerTitle')}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('action.save')}
            compact
            disabled={saving || !dirty}
            submitting={saving}
            submittingLabel={t('action.saving')}
            onPress={() => void save()}
            testID="workerModels.save.top"
          />
        }
        testID="workerModels.topbar"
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
            testID="workerModels.error"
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
              <Notice tone="error" message={notice} testID="workerModels.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('models.workerDefault')} testID="workerModels.default" />
          <View style={{ height: 10 }} />
          {!payload || payload.providers.length === 0 ? (
            <AppText variant="formBody" tone="secondary">
              {t('models.providerRequired')}
            </AppText>
          ) : (
            payload.providers.map(provider => (
              <View key={provider.id} style={{ marginBottom: 12 }}>
                <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', marginBottom: 4 }}>
                  {provider.displayName}
                </AppText>
                <View
                  style={{
                    borderRadius: 16,
                    borderWidth: 1,
                    borderColor: colors.border,
                    backgroundColor: colors.surface,
                    overflow: 'hidden',
                  }}
                >
                  {provider.models.length === 0 ? (
                    <View style={{ padding: 12 }}>
                      <AppText variant="caption" tone="tertiary">
                        {t('models.noModels')}
                      </AppText>
                    </View>
                  ) : (
                    provider.models.map((model, index) => {
                      const key = `${provider.id}\u0000${model.id}`;
                      const active = selected.has(key);
                      return (
                        <Pressable
                          key={key}
                          accessibilityRole="checkbox"
                          accessibilityLabel={`${provider.displayName} ${model.name || model.id}`}
                          accessibilityState={{ checked: active }}
                          onPress={() => toggle(key)}
                          style={{
                            minHeight: 48,
                            paddingHorizontal: 14,
                            flexDirection: 'row',
                            alignItems: 'center',
                            gap: 10,
                            borderTopWidth: index > 0 ? 1 : 0,
                            borderTopColor: colors.border,
                          }}
                          testID={`workerModels.${provider.id}.${model.id}`}
                        >
                          <View
                            style={{
                              width: 20,
                              height: 20,
                              borderRadius: 5,
                              borderWidth: 1.5,
                              borderColor: active ? colors.primary : colors.borderStrong,
                              backgroundColor: active ? colors.primary : colors.surface,
                              alignItems: 'center',
                              justifyContent: 'center',
                            }}
                          >
                            {active ? <Icon name="check" size={13} color={colors.onPrimary} /> : null}
                          </View>
                          <View style={{ flex: 1 }}>
                            <AppText variant="formBody">{model.name || model.id}</AppText>
                            {model.name && model.name !== model.id ? (
                              <AppText variant="caption" tone="secondary">
                                {model.id}
                              </AppText>
                            ) : null}
                          </View>
                        </Pressable>
                      );
                    })
                  )}
                </View>
              </View>
            ))
          )}
          <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', marginTop: 8 }}>
            <Button
              variant="secondary"
              label={t('models.restoreDefault')}
              onPress={() => setSelected(new Set())}
              disabled={saving || selected.size === 0}
              testID="workerModels.restoreDefault"
            />
            <Button
              label={t('action.save')}
              submitting={saving}
              submittingLabel={t('action.saving')}
              disabled={!dirty}
              onPress={() => void save()}
              testID="workerModels.save"
            />
          </View>
        </ScrollView>
      )}
      {guard.dialog}
    </Screen>
  );
}
