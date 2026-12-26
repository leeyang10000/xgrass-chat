import React, { useCallback, useEffect, useState } from 'react';
import { KeyboardAvoidingView, Platform, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, arr, bool, obj, objectArray, str, strOrNull, strings } from '../../core/json';
import { buildMcpPayload } from '../../core/settings';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { Field, SegmentedChoice, SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'McpEdit'>;

interface Draft {
  originalName: string | null;
  name: string;
  transport: 'stdio' | 'http' | 'sse';
  enabled: boolean;
  command: string;
  args: string;
  cwd: string;
  env: string;
  url: string;
  headers: string;
}

function emptyDraft(): Draft {
  return {
    originalName: null,
    name: '',
    transport: 'stdio',
    enabled: true,
    command: '',
    args: '',
    cwd: '',
    env: '',
    url: '',
    headers: '',
  };
}

function draftSnapshot(draft: Draft): string {
  return JSON.stringify(draft);
}

export function McpEditScreen({ navigation, route }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const insets = useSafeAreaInsets();
  const name = route.params?.name;
  const [draft, setDraft] = useState<Draft | null>(null);
  const [initial, setInitial] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      if (!name) {
        const next = emptyDraft();
        setDraft(next);
        setInitial(draftSnapshot(next));
        return;
      }
      const meta = await services.settings.getMetaPayload();
      const mcp = obj(meta, 'mcp') ?? {};
      const server = objectArray(mcp, 'servers').find(item => str(item, 'name') === name);
      if (!server) {
        setError(t('common.notFound'));
        return;
      }
      const envLines = objectArray(server, 'env')
        .map(item => {
          const key = str(item, 'key');
          const value = strOrNull(item, 'value') ?? (bool(item, 'hasValue') ? t('mcp.existingSecret') : '');
          return `${key}=${value}`;
        })
        .join('\n');
      const headerLines = objectArray(server, 'headers')
        .map(item => {
          const key = str(item, 'key');
          const value = strOrNull(item, 'value') ?? (bool(item, 'hasValue') ? t('mcp.existingSecret') : '');
          return `${key}: ${value}`;
        })
        .join('\n');
      const transportRaw = str(server, 'transport', 'stdio');
      const transport: Draft['transport'] =
        transportRaw === 'http' || transportRaw === 'sse' ? transportRaw : 'stdio';
      const next: Draft = {
        originalName: name,
        name: str(server, 'name'),
        transport,
        enabled: bool(server, 'enabled', true),
        command: str(server, 'command'),
        args: strings(server, 'args').join('\n'),
        cwd: str(server, 'cwd'),
        env: envLines,
        url: str(server, 'url'),
        headers: headerLines,
      };
      setDraft(next);
      setInitial(draftSnapshot(next));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, name, generation, t]);

  useEffect(() => {
    setDraft(null);
    void load();
  }, [load]);

  const dirty = draft != null && draftSnapshot(draft) !== initial;
  const guard = useUnsavedLeave(dirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const update = (patch: Partial<Draft>) => {
    setDraft(prev => (prev ? { ...prev, ...patch } : prev));
    setFormError(null);
  };

  const save = async () => {
    if (!draft || saving) return;
    if (!draft.name.trim()) {
      setFormError(t('mcp.nameRequired'));
      return;
    }
    if (draft.transport === 'stdio' && !draft.command.trim()) {
      setFormError(t('mcp.commandRequired'));
      return;
    }
    if (draft.transport !== 'stdio' && !draft.url.trim()) {
      setFormError(t('mcp.urlRequired'));
      return;
    }
    const built = buildMcpPayload({
      name: draft.name,
      transport: draft.transport,
      enabled: draft.enabled,
      command: draft.command,
      args: draft.args,
      cwd: draft.cwd,
      env: draft.env,
      url: draft.url,
      headers: draft.headers,
    });
    if (built.error || !built.payload) {
      setFormError(t(built.error ?? 'common.error'));
      return;
    }
    setSaving(true);
    setFormError(null);
    try {
      await services.settings.saveMcp(built.payload);
      setInitial(draftSnapshot(draft));
      guard.markClean();
      navigation.navigate('Mcp');
    } catch (err) {
      setFormError(err instanceof Error ? err.message : t('common.error'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Screen testID="mcpEdit.screen">
      <TopBar
        title={name ? t('mcp.editTitle') : t('mcp.newTitle')}
        subtitle={
          draft
            ? `${t('settings.remoteNode')} · ${draft.name || t('mcp.addServer')}`
            : undefined
        }
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('action.save')}
            compact
            disabled={saving || !draft || !dirty}
            submitting={saving}
            submittingLabel={t('action.saving')}
            onPress={() => void save()}
            testID="mcpEdit.save.top"
          />
        }
        testID="mcpEdit.topbar"
      />
      {loading && !draft ? (
        <LoadingPane />
      ) : !draft ? (
        <View style={{ padding: 16 }}>
          <Notice
            tone="error"
            message={error ?? t('common.loadFailed')}
            actionLabel={t('action.retry')}
            onAction={() => void load()}
            testID="mcpEdit.error"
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
            {guard.dialog}
            {formError ? (
              <View style={{ marginBottom: 10 }}>
                <Notice tone="error" message={formError} testID="mcpEdit.formError" />
              </View>
            ) : null}
            <Field
              label={t('mcp.name')}
              value={draft.name}
              onChangeText={text => update({ name: text })}
              placeholder="server-name"
              autoCapitalize="none"
              autoCorrect={false}
              editable={!saving}
              testID="mcpEdit.name"
            />
            <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
              {t('mcp.transport')}
            </AppText>
            <SegmentedChoice
              testID="mcpEdit.transport"
              value={draft.transport}
              disabled={saving}
              onChange={next => update({ transport: next })}
              options={[
                { value: 'stdio', label: t('mcp.stdio') },
                { value: 'http', label: t('mcp.http') },
                { value: 'sse', label: t('mcp.sse') },
              ]}
            />
            <View style={{ height: 14 }} />
            {draft.transport === 'stdio' ? (
              <>
                <Field
                  label={t('mcp.command')}
                  value={draft.command}
                  onChangeText={text => update({ command: text })}
                  placeholder={t('mcp.commandPlaceholder')}
                  autoCapitalize="none"
                  autoCorrect={false}
                  editable={!saving}
                  testID="mcpEdit.command"
                />
                <Field
                  label={t('mcp.args')}
                  value={draft.args}
                  onChangeText={text => update({ args: text })}
                  placeholder={t('mcp.argsPlaceholder')}
                  multiline
                  autoCapitalize="none"
                  autoCorrect={false}
                  editable={!saving}
                  testID="mcpEdit.args"
                />
                <Field
                  label={t('mcp.workdir')}
                  value={draft.cwd}
                  onChangeText={text => update({ cwd: text })}
                  placeholder={t('mcp.workdirPlaceholder')}
                  autoCapitalize="none"
                  autoCorrect={false}
                  editable={!saving}
                  testID="mcpEdit.cwd"
                />
                <Field
                  label={t('mcp.env')}
                  value={draft.env}
                  onChangeText={text => update({ env: text })}
                  placeholder={t('mcp.envPlaceholder')}
                  multiline
                  autoCapitalize="none"
                  autoCorrect={false}
                  editable={!saving}
                  testID="mcpEdit.env"
                />
              </>
            ) : (
              <>
                <Field
                  label={t('mcp.url')}
                  value={draft.url}
                  onChangeText={text => update({ url: text })}
                  placeholder={t('mcp.urlPlaceholder')}
                  autoCapitalize="none"
                  autoCorrect={false}
                  keyboardType="url"
                  editable={!saving}
                  testID="mcpEdit.url"
                />
                <Field
                  label={t('mcp.headers')}
                  value={draft.headers}
                  onChangeText={text => update({ headers: text })}
                  placeholder={t('mcp.headersPlaceholder')}
                  multiline
                  autoCapitalize="none"
                  autoCorrect={false}
                  editable={!saving}
                  testID="mcpEdit.headers"
                />
              </>
            )}
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                justifyContent: 'space-between',
                minHeight: 52,
              }}
            >
              <AppText variant="formBody">{t('mcp.enabledLabel')}</AppText>
              <SwitchControl
                value={draft.enabled}
                disabled={saving}
                onValueChange={next => update({ enabled: next })}
                accessibilityLabel={t('mcp.enabledLabel')}
                testID="mcpEdit.enabled"
              />
            </View>
            <View style={{ height: 10 }} />
            <Button
              label={t('action.save')}
              submitting={saving}
              submittingLabel={t('action.saving')}
              disabled={!dirty}
              onPress={() => void save()}
              fullWidth
              testID="mcpEdit.save"
            />
          </ScrollView>
        </KeyboardAvoidingView>
      )}
    </Screen>
  );
}


