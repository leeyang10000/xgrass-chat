import React, { useEffect, useMemo, useState } from 'react';
import {
  Pressable,
  ScrollView,
  View,
  useWindowDimensions,
} from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import {
  AppSummary,
  localizedAppDescription,
  localizedAppName,
} from '../../core/models';
import { Screen, EmptyState, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, Sheet, StatusLabel } from '../../design/components/Feedback';
import { SearchField } from '../../design/components/Field';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

type Props = NativeStackScreenProps<RootStackParamList, 'Apps'>;

function statusLabelKey(status: string): string {
  if (status === 'running') return 'apps.statusRunning';
  if (status === 'starting') return 'apps.statusStarting';
  if (status === 'error' || status === 'failed') return 'apps.statusError';
  return 'apps.statusStopped';
}

export function AppsScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const list = useStore(services.apps.list);
  const { t, locale } = useI18n();
  const { colors, preference } = useAppTheme();
  const window = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<string>('__all__');
  const [menuApp, setMenuApp] = useState<AppSummary | null>(null);
  const [stopTarget, setStopTarget] = useState<AppSummary | null>(null);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);

  useEffect(() => {
    services.apps.refreshList();
  }, [services, session?.ref.generation]);

  const categories = useMemo(() => {
    const set = new Set<string>();
    for (const app of list.apps) {
      if (app.category) set.add(app.category);
    }
    return Array.from(set).sort();
  }, [list.apps]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return list.apps.filter(app => {
      if (category !== '__all__' && app.category !== category) return false;
      if (!q) return true;
      const name = localizedAppName(app, locale).toLowerCase();
      const desc = localizedAppDescription(app, locale).toLowerCase();
      return name.includes(q) || desc.includes(q) || app.key.toLowerCase().includes(q);
    });
  }, [list.apps, query, category, locale]);

  const columns = useMemo(() => {
    const avail = window.width - 32;
    if (window.width < 360 || preference.fontSize >= 18) return 1;
    // Each card needs at least 152 logical units with a 12 gap.
    const maxCols = Math.max(1, Math.min(4, Math.floor((avail + 12) / (152 + 12))));
    return maxCols;
  }, [window.width, preference.fontSize]);

  const cardWidth =
    columns <= 1 ? window.width - 32 : (window.width - 32 - (columns - 1) * 12) / columns;

  const open = (app: AppSummary) => {
    services.apps.clearActionError();
    services.apps.openApp(app.key);
  };

  const toggle = async (app: AppSummary) => {
    if (app.status === 'running') {
      setStopTarget(app);
      setMenuApp(null);
      return;
    }
    setMenuApp(null);
    await services.apps.toggleApp(app.key);
  };

  const visibleError = list.error || list.actionError;
  const hasFilter = query.trim().length > 0 || category !== '__all__';

  return (
    <Screen testID="apps.screen">
      <TopBar
        title={t('apps.title')}
        onBack={() => navigation.goBack()}
        actions={[
          {
            icon: 'refresh',
            label: t('action.refresh'),
            onPress: () => services.apps.refreshList(),
            testID: 'apps.refresh',
          },
        ]}
        testID="apps.topbar"
      />
      <SearchField
        value={query}
        onChangeText={setQuery}
        placeholder={t('apps.search')}
        testID="apps.search"
      />
      <View style={{ height: 44 }}>
        <ScrollView
          horizontal
          showsHorizontalScrollIndicator={false}
          contentContainerStyle={{ paddingHorizontal: 16, gap: 8, alignItems: 'center' }}
        >
          {[{ key: '__all__', label: t('apps.all') }, ...categories.map(c => ({ key: c, label: c }))].map(
            item => {
              const active = category === item.key;
              return (
                <Pressable
                  key={item.key}
                  accessibilityRole="button"
                  accessibilityLabel={item.label}
                  accessibilityState={{ selected: active }}
                  onPress={() => setCategory(item.key)}
                  style={{
                    minHeight: 36,
                    paddingHorizontal: 12,
                    borderRadius: 18,
                    borderWidth: 1.5,
                    borderColor: active ? colors.primary : colors.border,
                    backgroundColor: active ? colors.primarySoft : colors.surface,
                    justifyContent: 'center',
                  }}
                  testID={`apps.category.${item.key}`}
                >
                  <AppText
                    variant="caption"
                    style={{
                      color: active ? colors.primary : colors.text,
                      fontWeight: active ? '600' : '400',
                    }}
                  >
                    {item.label}
                  </AppText>
                </Pressable>
              );
            },
          )}
        </ScrollView>
      </View>

      {list.notice ? (
        <View style={{ paddingHorizontal: 16, paddingTop: 6 }}>
          <Notice
            tone="info"
            message={list.notice}
            actionLabel={t('action.dismiss')}
            onAction={() => services.apps.dismissNotice()}
            testID="apps.notice"
          />
        </View>
      ) : null}
      {visibleError ? (
        <View style={{ paddingHorizontal: 16, paddingTop: 6 }}>
          <Notice
            tone="error"
            message={visibleError}
            actionLabel={t('action.retry')}
            onAction={() => {
              services.apps.clearActionError();
              services.apps.refreshList();
            }}
            testID="apps.error"
          />
        </View>
      ) : null}

      {list.loading && !list.loaded ? (
        <LoadingPane label={t('settings.loading')} testID="apps.loading" />
      ) : filtered.length === 0 ? (
        <EmptyState
          title={t('apps.noResults')}
          body={list.loaded ? (hasFilter ? t('apps.clearSearch') : undefined) : undefined}
          testID="apps.empty"
          action={
            hasFilter ? (
              <Button
                variant="secondary"
                label={t('apps.clearSearch')}
                onPress={() => {
                  setQuery('');
                  setCategory('__all__');
                }}
                testID="apps.clearSearch"
              />
            ) : undefined
          }
        />
      ) : (
        <ScrollView
          contentContainerStyle={{
            paddingHorizontal: 16,
            paddingTop: 8,
            paddingBottom: insets.bottom + 32,
          }}
        >
          <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 12 }}>
            {filtered.map(app => {
              const running = app.status === 'running';
              const busy = list.busyKey === app.key;
              const name = localizedAppName(app, locale);
              const dev = app.channel === 'dev';
              const statusLabel = t(statusLabelKey(app.status));
              return (
                <View
                  key={app.key}
                  style={{
                    width: cardWidth,
                    minHeight: 148,
                    borderRadius: 16,
                    borderWidth: 1,
                    borderColor: colors.border,
                    backgroundColor: colors.surface,
                    padding: 12,
                    gap: 8,
                  }}
                  testID={`apps.card.${app.key}`}
                >
                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 10 }}>
                    <View
                      style={{
                        width: 36,
                        height: 36,
                        borderRadius: 10,
                        backgroundColor: colors.surfaceStrong,
                        alignItems: 'center',
                        justifyContent: 'center',
                      }}
                    >
                      <Icon name="apps" size={20} color={colors.primary} />
                    </View>
                    <View style={{ flex: 1, minWidth: 0 }}>
                      <AppText variant="formBody" weight="600" numberOfLines={1}>
                        {name}
                      </AppText>
                      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6, flexWrap: 'wrap' }}>
                        <AppText variant="caption" tone="tertiary">
                          {dev ? t('apps.dev') : t('apps.builtin')}
                        </AppText>
                        <StatusLabel
                          label={statusLabel}
                          tone={
                            running
                              ? 'success'
                              : app.status === 'error' || app.status === 'failed'
                                ? 'danger'
                                : 'neutral'
                          }
                        />
                      </View>
                    </View>
                  </View>
                  {app.description ? (
                    <AppText variant="caption" tone="secondary" numberOfLines={2}>
                      {localizedAppDescription(app, locale)}
                    </AppText>
                  ) : null}
                  {app.disabledReason ? (
                    <AppText variant="caption" tone="warning" numberOfLines={2}>
                      {app.disabledReason}
                    </AppText>
                  ) : null}
                  <View style={{ flex: 1 }} />
                  <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4, flexWrap: 'wrap' }}>
                    {running ? (
                      <Button
                        label={t('apps.open')}
                        compact
                        onPress={() => open(app)}
                        disabled={busy}
                        testID={`apps.open.${app.key}`}
                      />
                    ) : (
                      <Button
                        label={busy ? t('common.loading') : t('apps.start')}
                        compact
                        onPress={() => void toggle(app)}
                        disabled={busy}
                        testID={`apps.start.${app.key}`}
                      />
                    )}
                    <TextButton
                      label={t('action.more')}
                      onPress={() => setMenuApp(app)}
                      testID={`apps.more.${app.key}`}
                    />
                  </View>
                </View>
              );
            })}
          </View>
          <View style={{ alignItems: 'center', marginTop: 20 }}>
            <Button
              variant="secondary"
              label={t('apps.globalDiagnostics')}
              icon="info"
              compact
              onPress={() => setDiagnosticsOpen(true)}
              testID="apps.globalDiagnostics"
            />
          </View>
        </ScrollView>
      )}

      <Sheet
        visible={menuApp != null}
        onClose={() => setMenuApp(null)}
        title={menuApp ? localizedAppName(menuApp, locale) : ''}
        testID="apps.moreSheet"
      >
        {menuApp ? (
          <>
            <View style={{ paddingHorizontal: 16, paddingBottom: 8, gap: 4 }}>
              <AppText variant="caption" tone="secondary">
                {t('apps.versionLabel', { version: menuApp.version || t('common.unknown') })}
              </AppText>
              <AppText variant="caption" tone="tertiary">
                {t('apps.category')}: {menuApp.category || t('common.none')}
              </AppText>
            </View>
            <Hairline />
            {menuApp.diagnostics.length > 0 ? (
              <View style={{ paddingHorizontal: 16, paddingVertical: 8, gap: 4 }}>
                <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
                  {t('apps.diagnostics')}
                </AppText>
                {menuApp.diagnostics.map((diag, index) => (
                  <AppText key={index} variant="caption" tone="warning">
                    {diag.message || diag.code}
                  </AppText>
                ))}
              </View>
            ) : null}
            {menuApp.status === 'running' ? (
              <>
                <ActionRow
                  icon="apps"
                  label={t('apps.open')}
                  onPress={() => {
                    const app = menuApp;
                    setMenuApp(null);
                    open(app);
                  }}
                  testID="apps.more.open"
                />
                <ActionRow
                  icon="stop"
                  label={t('apps.stop')}
                  tone="danger"
                  onPress={() => void toggle(menuApp)}
                  testID="apps.more.stop"
                />
              </>
            ) : (
              <ActionRow
                icon="play"
                label={t('apps.start')}
                onPress={() => void toggle(menuApp)}
                testID="apps.more.start"
              />
            )}
          </>
        ) : null}
      </Sheet>

      <Sheet
        visible={diagnosticsOpen}
        onClose={() => setDiagnosticsOpen(false)}
        title={t('apps.globalDiagnostics')}
        testID="apps.diagnosticsSheet"
      >
        <View style={{ paddingHorizontal: 16, paddingBottom: 12, gap: 6 }}>
          {list.diagnostics.length === 0 ? (
            <AppText variant="formBody" tone="secondary">
              {t('apps.diagnosticsEmpty')}
            </AppText>
          ) : (
            list.diagnostics.map((diag, index) => (
              <AppText key={index} variant="caption" tone="warning" selectable>
                {[diag.code, diag.message].filter(Boolean).join(': ')}
              </AppText>
            ))
          )}
        </View>
      </Sheet>

      <ConfirmDialog
        visible={stopTarget != null}
        title={t('apps.stopConfirmTitle', {
          name: stopTarget ? localizedAppName(stopTarget, locale) : '',
        })}
        body={t('apps.stopConfirmBody')}
        confirmLabel={t('apps.stop')}
        destructive
        submitting={list.busyKey === stopTarget?.key}
        onConfirm={() => {
          const app = stopTarget;
          setStopTarget(null);
          if (app) void services.apps.toggleApp(app.key);
        }}
        onCancel={() => setStopTarget(null)}
        testID="apps.stopConfirm"
      />
    </Screen>
  );
}
