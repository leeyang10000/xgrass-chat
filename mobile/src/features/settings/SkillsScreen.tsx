import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, arr, bool, objectArray, str, strOrNull } from '../../core/json';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { Notice, Sheet, StatusLabel } from '../../design/components/Feedback';
import { Field, SwitchControl } from '../../design/components/Field';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import {
  NodeRequiredScreen,
  useUnsavedLeave,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Skills'>;

interface SkillItem {
  name: string;
  description: string;
  source: string;
  appName: string | null;
  disabled: boolean;
}

function parseSkills(meta: JsonObject): SkillItem[] {
  return arr(meta, 'skills')
    .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object' && !Array.isArray(item))
    .map(item => ({
      name: str(item, 'name'),
      description: str(item, 'description'),
      source: str(item, 'source', 'workspace') || 'workspace',
      appName: strOrNull(item, 'appName') ?? strOrNull(item, 'appKey'),
      disabled: bool(item, 'disableModelInvocation'),
    }))
    .filter(skill => skill.name);
}

export function SkillsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [meta, setMeta] = useState<JsonObject | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<{ tone: 'success' | 'error' | 'info'; message: string } | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [newName, setNewName] = useState('');
  const [newDescription, setNewDescription] = useState('');
  const [newContent, setNewContent] = useState('');
  const [createError, setCreateError] = useState<string | null>(null);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      const raw = await services.settings.getMetaPayload();
      setMeta(raw);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [services, session, generation]);

  useEffect(() => {
    void load();
  }, [load]);

  const createDirty = createOpen && (newName.trim().length > 0 || newDescription.trim().length > 0 || newContent.trim().length > 0);
  const guard = useUnsavedLeave(createDirty);

  if (!session) {
    return <NodeRequiredScreen onBack={() => navigation.goBack()} />;
  }

  const skills = meta ? parseSkills(meta) : [];
  const diagnostics = meta
    ? arr(meta, 'skillDiagnostics')
        .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object' && !Array.isArray(item))
        .map(item => `${str(item, 'path')}: ${str(item, 'message')}`)
    : [];
  const workspaceAvailable =
    !meta || !meta.capabilities || (meta.capabilities as JsonObject).workspace !== false;

  const create = async () => {
    if (busy) return;
    const name = newName.trim();
    if (!name) {
      setCreateError(t('skills.nameRequired'));
      return;
    }
    setBusy(true);
    setCreateError(null);
    setNotice(null);
    try {
      const updated = await services.settings.createSkill(
        name,
        newDescription.trim() || null,
        newContent || null,
      );
      setMeta(updated.raw);
      setNewName('');
      setNewDescription('');
      setNewContent('');
      setCreateOpen(false);
      guard.markClean();
      setNotice({ tone: 'success', message: t('skills.createSuccess', { name }) });
    } catch (err) {
      setCreateError(err instanceof Error ? err.message : t('common.error'));
    } finally {
      setBusy(false);
    }
  };

  const toggle = async (skill: SkillItem) => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    const disable = !skill.disabled;
    try {
      const updated = await services.settings.toggleSkill(skill.name, disable);
      setMeta(updated.raw);
      setNotice({
        tone: 'success',
        message: disable
          ? t('skills.toggledOff', { name: skill.name })
          : t('skills.toggledOn', { name: skill.name }),
      });
    } catch (err) {
      setNotice({
        tone: 'error',
        message: err instanceof Error ? err.message : t('common.error'),
      });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Screen testID="skills.screen">
      <TopBar
        title={t('skills.title')}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('skills.create')}
            icon="plus"
            compact
            onPress={() => {
              setCreateOpen(true);
              setCreateError(null);
            }}
            testID="skills.create"
          />
        }
        testID="skills.topbar"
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
            testID="skills.error"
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
              <Notice tone={notice.tone} message={notice.message} testID="skills.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('browser.remoteNotice')} />
          <View style={{ height: 8 }} />
          {!workspaceAvailable ? (
            <View style={{ marginBottom: 10 }}>
              <Notice
                tone="warning"
                message={t('skills.workspaceUnavailable')}
                testID="skills.noWorkspace"
              />
            </View>
          ) : null}
          {skills.length === 0 ? (
            <View style={{ paddingVertical: 24, alignItems: 'center' }}>
              <AppText variant="formBody" tone="secondary">
                {t('skills.noSkills')}
              </AppText>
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
              {skills.map((skill, index) => {
                const readOnly = skill.source === 'builtin' || skill.source === 'app';
                const sourceLabel =
                  skill.source === 'builtin'
                    ? t('skills.builtin')
                    : skill.source === 'app'
                      ? t('skills.appSource')
                      : t('skills.workspace');
                const readOnlyLabel =
                  skill.source === 'app'
                    ? t('skills.readOnlyApp', { app: skill.appName ?? '' })
                    : t('skills.readOnlyBuiltin');
                return (
                  <View key={skill.name}>
                    <View
                      style={{
                        flexDirection: 'row',
                        alignItems: 'center',
                        minHeight: 68,
                        paddingHorizontal: 16,
                        paddingVertical: 10,
                        gap: 10,
                      }}
                      testID={`skills.row.${skill.name}`}
                    >
                      <View style={{ flex: 1, minWidth: 0 }}>
                        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                          <AppText variant="formBody" weight="500" numberOfLines={1}>
                            {skill.name}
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
                              {sourceLabel}
                            </AppText>
                          </View>
                        </View>
                        {skill.description ? (
                          <AppText variant="caption" tone="secondary" numberOfLines={3} style={{ marginTop: 2 }}>
                            {skill.description}
                          </AppText>
                        ) : null}
                        {!readOnly && skill.disabled ? (
                          <AppText variant="caption" tone="warning" style={{ marginTop: 2 }}>
                            {t('mcp.disabled')}
                          </AppText>
                        ) : null}
                      </View>
                      {readOnly ? (
                        <AppText variant="caption" tone="tertiary">
                          {readOnlyLabel}
                        </AppText>
                      ) : (
                        <SwitchControl
                          value={!skill.disabled}
                          disabled={busy}
                          onValueChange={() => void toggle(skill)}
                          accessibilityLabel={skill.name}
                          testID={`skills.toggle.${skill.name}`}
                        />
                      )}
                    </View>
                    {index < skills.length - 1 ? <Hairline inset={16} /> : null}
                  </View>
                );
              })}
            </View>
          )}
          {diagnostics.length > 0 ? (
            <View style={{ marginTop: 14 }}>
              <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', marginBottom: 4 }}>
                {t('skills.diagnostics')}
              </AppText>
              {diagnostics.map(line => (
                <AppText key={line} variant="caption" tone="warning">
                  {line}
                </AppText>
              ))}
            </View>
          ) : null}
        </ScrollView>
      )}

      <Sheet
        visible={createOpen}
        onClose={() => {
          setCreateOpen(false);
          setCreateError(null);
        }}
        title={t('skills.createTitle')}
        testID="skills.createSheet"
        footer={
          <>
            <Button
              variant="secondary"
              label={t('action.cancel')}
              onPress={() => setCreateOpen(false)}
              disabled={busy}
              testID="skills.create.cancel"
            />
            <Button
              label={t('skills.createSubmit')}
              onPress={() => void create()}
              submitting={busy}
              submittingLabel={t('action.saving')}
              testID="skills.create.submit"
            />
          </>
        }
      >
        <View style={{ paddingHorizontal: 16 }}>
          {!workspaceAvailable ? (
            <View style={{ marginBottom: 8 }}>
              <Notice tone="warning" message={t('skills.workspaceUnavailableShort')} />
            </View>
          ) : null}
          <Field
            label={t('skills.name')}
            value={newName}
            onChangeText={text => {
              setNewName(text);
              setCreateError(null);
            }}
            placeholder={t('skills.createPlaceholder')}
            error={!newName.trim() && createError ? createError : null}
            editable={!busy}
            testID="skills.create.name"
          />
          <Field
            label={t('skills.description')}
            value={newDescription}
            onChangeText={setNewDescription}
            placeholder={t('skills.descPlaceholder')}
            multiline
            editable={!busy}
            testID="skills.create.description"
          />
          <Field
            label={t('skills.description')}
            value={newContent}
            onChangeText={setNewContent}
            placeholder={t('skills.descPlaceholder')}
            multiline
            editable={!busy}
            testID="skills.create.content"
          />
          {createError && newName.trim() ? (
            <Notice tone="error" message={createError} testID="skills.create.error" />
          ) : null}
        </View>
      </Sheet>
    </Screen>
  );
}

export { useMemo };
