import React, { useCallback, useEffect, useState } from 'react';
import { ScrollView, View, Pressable } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { JsonObject, arr, bool, obj, str, strOrNull, strings } from '../../core/json';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, Sheet } from '../../design/components/Feedback';
import { SwitchControl } from '../../design/components/Field';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { NodeRequiredScreen } from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Mcp'>;

interface McpItem {
  name: string;
  transport: string;
  enabled: boolean;
  source: string;
  appName: string | null;
  command: string;
  args: string[];
  url: string;
  error: string | null;
}

function parseServers(meta: JsonObject): { servers: McpItem[]; tools: string[]; configPath: string | null; configError: string | null } {
  const mcp = obj(meta, 'mcp') ?? {};
  const servers = arr(mcp, 'servers')
    .filter((item): item is JsonObject => Boolean(item) && typeof item === 'object' && !Array.isArray(item))
    .map(item => ({
      name: str(item, 'name'),
      transport: str(item, 'transport', 'stdio') || 'stdio',
      enabled: bool(item, 'enabled', true),
      source: str(item, 'source', 'config') || 'config',
      appName: strOrNull(item, 'appName') ?? strOrNull(item, 'appKey'),
      command: str(item, 'command'),
      args: strings(item, 'args'),
      url: str(item, 'url'),
      error: strOrNull(item, 'error'),
    }))
    .filter(item => item.name);
  return {
    servers,
    tools: strings(mcp, 'tools'),
    configPath: strOrNull(mcp, 'configPath'),
    configError: strOrNull(mcp, 'error'),
  };
}

export function McpScreen({ navigation }: Props) {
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
  const [menuItem, setMenuItem] = useState<McpItem | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<McpItem | null>(null);
  const generation = session?.ref.generation ?? 0;

  const load = useCallback(async () => {
    if (!session) return;
    setLoading(true);
    setError(null);
    try {
      setMeta(await services.settings.getMetaPayload());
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

  const parsed = meta ? parseServers(meta) : { servers: [], tools: [], configPath: null, configError: null };

  const toggle = async (item: McpItem) => {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const updated = await services.settings.toggleMcp(item.name, !item.enabled);
      setMeta(updated.raw);
      setNotice({
        tone: 'success',
        message: item.enabled
          ? t('mcp.toggledOff', { name: item.name })
          : t('mcp.toggledOn', { name: item.name }),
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

  const remove = async () => {
    if (!deleteTarget || busy) return;
    const target = deleteTarget;
    setDeleteTarget(null);
    setBusy(true);
    setNotice(null);
    try {
      const updated = await services.settings.deleteMcp(target.name);
      setMeta(updated.raw);
      setNotice({ tone: 'success', message: t('mcp.deleted', { name: target.name }) });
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
    <Screen testID="mcp.screen">
      <TopBar
        title={t('mcp.title')}
        onBack={() => navigation.goBack()}
        right={
          <Button
            variant="ghost"
            label={t('mcp.add')}
            icon="plus"
            compact
            onPress={() => navigation.navigate('McpEdit', {})}
            testID="mcp.add"
          />
        }
        testID="mcp.topbar"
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
            testID="mcp.error"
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
              <Notice tone={notice.tone} message={notice.message} testID="mcp.notice" />
            </View>
          ) : null}
          <Notice tone="info" message={t('mcp.remoteNotice')} />
          {parsed.configPath ? (
            <AppText variant="caption" tone="tertiary" style={{ marginTop: 8 }}>
              {t('mcp.configPath', { path: parsed.configPath })}
            </AppText>
          ) : null}
          {parsed.configError ? (
            <View style={{ marginTop: 8 }}>
              <Notice
                tone="warning"
                message={t('mcp.configError', { error: parsed.configError })}
                testID="mcp.configError"
              />
            </View>
          ) : null}

          {parsed.servers.length === 0 ? (
            <View style={{ paddingVertical: 24, alignItems: 'center' }}>
              <AppText variant="formBody" tone="secondary">
                {t('mcp.noServers')}
              </AppText>
            </View>
          ) : (
            <View
              style={{
                marginTop: 12,
                borderRadius: 16,
                borderWidth: 1,
                borderColor: colors.border,
                backgroundColor: colors.surface,
                overflow: 'hidden',
              }}
            >
              {parsed.servers.map((item, index) => {
                const readOnly = item.source === 'app';
                const summary =
                  item.transport === 'stdio'
                    ? [item.command, ...item.args].filter(Boolean).join(' ')
                    : item.url;
                return (
                  <View key={item.name}>
                    <View
                      style={{
                        paddingHorizontal: 16,
                        paddingVertical: 10,
                        minHeight: 68,
                        gap: 4,
                      }}
                      testID={`mcp.row.${item.name}`}
                    >
                      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
                        <AppText variant="formBody" weight="600" numberOfLines={1} style={{ flexShrink: 1 }}>
                          {item.name}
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
                            {readOnly
                              ? t('mcp.readOnlyApp', { app: item.appName ?? '' })
                              : t('mcp.local')}
                          </AppText>
                        </View>
                        <View
                          style={{
                            paddingHorizontal: 6,
                            paddingVertical: 1,
                            borderRadius: 8,
                            backgroundColor: colors.surfaceStrong,
                          }}
                        >
                          <AppText variant="caption" tone="secondary">
                            {item.transport}
                          </AppText>
                        </View>
                        <View style={{ flex: 1 }} />
                        {readOnly ? (
                          <AppText variant="caption" tone="tertiary">
                            {item.enabled ? t('mcp.enabled') : t('mcp.disabled')}
                          </AppText>
                        ) : (
                          <SwitchControl
                            value={item.enabled}
                            disabled={busy}
                            onValueChange={() => void toggle(item)}
                            accessibilityLabel={item.name}
                            testID={`mcp.toggle.${item.name}`}
                          />
                        )}
                        {!readOnly ? (
                          <Pressable
                            accessibilityRole="button"
                            accessibilityLabel={t('action.more')}
                            onPress={() => setMenuItem(item)}
                            style={{ width: 44, height: 44, alignItems: 'center', justifyContent: 'center' }}
                            testID={`mcp.more.${item.name}`}
                          >
                            <Icon name="more" size={20} color={colors.secondary} />
                          </Pressable>
                        ) : null}
                      </View>
                      {summary ? (
                        <AppText variant="caption" tone="secondary" numberOfLines={2}>
                          {summary}
                        </AppText>
                      ) : null}
                      {item.error ? (
                        <AppText variant="caption" tone="danger" numberOfLines={2}>
                          {t('mcp.errorPrefix', { error: item.error })}
                        </AppText>
                      ) : null}
                      {!item.enabled && !readOnly ? (
                        <AppText variant="caption" tone="warning">
                          {t('mcp.disabled')}
                        </AppText>
                      ) : null}
                    </View>
                    {index < parsed.servers.length - 1 ? <Hairline inset={16} /> : null}
                  </View>
                );
              })}
            </View>
          )}

          {parsed.tools.length > 0 ? (
            <View style={{ marginTop: 16 }}>
              <AppText variant="formBody" weight="600" style={{ marginBottom: 4 }}>
                {t('mcp.toolsLoaded', { count: parsed.tools.length })}
              </AppText>
              <AppText variant="caption" tone="secondary">
                {parsed.tools.join(', ')}
              </AppText>
            </View>
          ) : null}
        </ScrollView>
      )}

      <Sheet
        visible={menuItem != null}
        onClose={() => setMenuItem(null)}
        title={menuItem ? `${menuItem.name} · ${t('otherConnections.moreActions')}` : ''}
        testID="mcp.moreSheet"
      >
        {menuItem ? (
          <>
            <ActionRow
              icon="edit"
              label={t('action.edit')}
              onPress={() => {
                const name = menuItem.name;
                setMenuItem(null);
                navigation.navigate('McpEdit', { name });
              }}
              testID="mcp.more.edit"
            />
            <ActionRow
              icon="trash"
              label={t('action.delete')}
              tone="danger"
              onPress={() => {
                setDeleteTarget(menuItem);
                setMenuItem(null);
              }}
              testID="mcp.more.delete"
            />
          </>
        ) : null}
      </Sheet>
      <ConfirmDialog
        visible={deleteTarget != null}
        title={t('mcp.deleteTitle', { name: deleteTarget?.name ?? '' })}
        body={t('mcp.deleteBody')}
        confirmLabel={t('action.delete')}
        destructive
        submitting={busy}
        onConfirm={() => void remove()}
        onCancel={() => setDeleteTarget(null)}
        testID="mcp.deleteConfirm"
      />
    </Screen>
  );
}
