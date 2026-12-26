import React, { useEffect, useMemo, useState } from 'react';
import {
  Linking,
  RefreshControl,
  ScrollView,
  View,
} from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList, resetToChat } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import {
  emptyLanDiscoveryState,
  LanDiscoveryState,
} from '../../core/lanDiscovery';
import { LanBinding, nodeRouteOrigin } from '../../core/models';
import { ConnectOutcome, LanConnectTarget } from '../../core/connectionController';
import { Screen, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Notice, Sheet, StatusLabel } from '../../design/components/Feedback';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar, ScreenHeaderHint } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Store } from '../../core/store';

type Props = NativeStackScreenProps<RootStackParamList, 'OtherConnections'>;

const fallbackDiscovery = new Store<LanDiscoveryState>(emptyLanDiscoveryState(false));

function bindingRoutes(binding: LanBinding) {
  const routes = [...binding.routes];
  const primary = nodeRouteOrigin({
    scheme: binding.scheme,
    host: binding.host,
    port: binding.port,
    manual: false,
  });
  if (!routes.some(r => nodeRouteOrigin(r) === primary)) {
    routes.unshift({
      scheme: binding.scheme,
      host: binding.host,
      port: binding.port,
      manual: binding.routes.some(r => r.manual),
    });
  }
  return routes;
}

function isManualBinding(binding: LanBinding): boolean {
  return binding.routes.some(route => route.manual);
}

export function OtherConnectionsScreen({ navigation }: Props) {
  const services = useServices();
  const discovery = services.connection.discovery;
  const discoveryStore = discovery?.store ?? fallbackDiscovery;
  const state = useStore(discoveryStore);
  const bindings = useStore(services.connection.bindings);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [notice, setNotice] = useState<{ tone: 'error' | 'info' | 'success'; message: string } | null>(null);
  const [menuBinding, setMenuBinding] = useState<LanBinding | null>(null);
  const [forgetBinding, setForgetBinding] = useState<LanBinding | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    services.connection.startLanScan('other-connections', false);
    return () => {
      services.connection.stopLanScan('other-connections', false);
    };
  }, [services]);

  const handleOutcome = (outcome: ConnectOutcome, fallbackTarget?: LanConnectTarget) => {
    if (outcome.kind === 'success') {
      resetToChat();
      return;
    }
    if (outcome.kind === 'cancelled') return;
    if (outcome.kind === 'need-trust') {
      services.openTrust({
        trust: {
          origin: outcome.origin,
          certificatePem: outcome.certificatePem,
          harnessId: outcome.harnessId ?? fallbackTarget?.harnessId,
          name: outcome.name || fallbackTarget?.name,
          host: outcome.host ?? fallbackTarget?.host,
          port: outcome.port ?? fallbackTarget?.port,
          scheme: outcome.scheme ?? fallbackTarget?.scheme,
        },
        apiKey: '',
        remember: true,
      });
      navigation.navigate('TrustConfirm');
      return;
    }
    if (outcome.kind === 'need-key') {
      if (fallbackTarget) {
        navigation.navigate('KeyEntry', {
          target: fallbackTarget,
          mode: 'reauth',
          reason: outcome.message,
        });
      } else {
        setNotice({ tone: 'error', message: outcome.message ?? t('common.required') });
      }
      return;
    }
    setNotice({ tone: 'error', message: outcome.message });
  };

  const connectRow = async (row: LanDiscoveryState['rows'][number]) => {
    if (row.conflict) {
      setNotice({ tone: 'error', message: t('otherConnections.rowConflict') });
      return;
    }
    setBusy(true);
    setNotice(null);
    try {
      const target: LanConnectTarget = {
        harnessId: row.harnessId,
        name: row.name,
        host: row.host,
        port: row.port,
        scheme: row.scheme,
      };
      const outcome = await services.connection.connectLanRow(row);
      handleOutcome(outcome, target);
    } finally {
      setBusy(false);
    }
  };

  const connectRemembered = async (binding: LanBinding) => {
    const sourceRoute = bindingRoutes(binding)[0];
    if (!sourceRoute) return;
    setBusy(true);
    setNotice(null);
    try {
      const outcome = await services.connection.connectLanRow({
        harnessId: binding.harnessId,
        name: binding.name,
        host: sourceRoute.host,
        port: sourceRoute.port,
        scheme: sourceRoute.scheme,
      });
      handleOutcome(outcome, {
        harnessId: binding.harnessId,
        name: binding.name,
        host: sourceRoute.host,
        port: sourceRoute.port,
        scheme: sourceRoute.scheme,
      });
    } finally {
      setBusy(false);
    }
  };

  const connectManualBinding = async (binding: LanBinding) => {
    if (!binding.token) {
      const route = bindingRoutes(binding)[0];
      if (route) {
        navigation.navigate('KeyEntry', {
          target: {
            harnessId: binding.harnessId,
            name: binding.name,
            host: route.host,
            port: route.port,
            scheme: route.scheme,
          },
          mode: 'reauth',
          reason: t('auth.keyHidden'),
        });
      }
      return;
    }
    const route =
      bindingRoutes(binding).find(r => r.manual) ?? bindingRoutes(binding)[0];
    if (!route) return;
    setBusy(true);
    setNotice(null);
    try {
      const outcome = await services.connection.connectLanRow({
        harnessId: binding.harnessId,
        name: binding.name,
        host: route.host,
        port: route.port,
        scheme: route.scheme,
      });
      if (outcome.kind === 'success') {
        resetToChat();
        return;
      }
      if (outcome.kind === 'need-key') {
        navigation.navigate('KeyEntry', {
          target: {
            harnessId: binding.harnessId,
            name: binding.name,
            host: route.host,
            port: route.port,
            scheme: route.scheme,
          },
          mode: 'reauth',
          reason: outcome.message,
        });
        return;
      }
      if (outcome.kind === 'need-trust') {
        handleOutcome(outcome, {
          harnessId: binding.harnessId,
          name: binding.name,
          host: route.host,
          port: route.port,
          scheme: route.scheme,
        });
        return;
      }
      if (outcome.kind === 'error') {
        // Re-verify direct binding through manual connect which supports pinned certs.
        const manual = await services.connection.connectManual(
          binding.name,
          nodeRouteOrigin(route),
          binding.token,
          binding.harnessId,
          true,
        );
        handleOutcome(manual, {
          harnessId: binding.harnessId,
          name: binding.name,
          host: route.host,
          port: route.port,
          scheme: route.scheme,
        });
      }
    } finally {
      setBusy(false);
    }
  };

  const onMore = (binding: LanBinding) => setMenuBinding(binding);

  const rows = state.rows;
  const discoveredHarnesses = new Set(rows.map(row => row.harnessId));
  const manualBindings = useMemo(() => bindings.filter(isManualBinding), [bindings]);
  const rememberedMissing = useMemo(
    () =>
      bindings.filter(
        binding => !discoveredHarnesses.has(binding.harnessId) && !isManualBinding(binding),
      ),
    [bindings, discoveredHarnesses],
  );
  const lostRows = rows.filter(row => !row.present);
  const presentRows = rows.filter(row => row.present);
  const rememberedRows = [...presentRows, ...lostRows];
  const permissionDenied = state.permissionDenied || state.notice.kind === 'permissionDenied';

  const bindingForRow = (harnessId: string) =>
    bindings.find(binding => binding.harnessId === harnessId) ?? null;

  return (
    <Screen testID="otherConnections.screen">
      <TopBar
        title={t('otherConnections.title')}
        onBack={() => navigation.goBack()}
        actions={[
          {
            icon: 'refresh',
            label: t('action.refresh'),
            onPress: () => services.connection.refreshLanScan(),
            testID: 'otherConnections.refresh',
          },
        ]}
        testID="otherConnections.topbar"
      />
      <ScrollView
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
        refreshControl={
          <RefreshControl
            refreshing={state.scanning && state.rows.length === 0 && state.startedAt != null && Date.now() - state.startedAt < 1200}
            onRefresh={() => services.connection.refreshLanScan()}
            tintColor={colors.primary}
          />
        }
      >
        {notice ? (
          <View style={{ paddingHorizontal: 16, paddingTop: 8 }}>
            <Notice
              tone={notice.tone}
              message={notice.message}
              testID="otherConnections.notice"
            />
          </View>
        ) : null}

        {!state.supported ? (
          <View style={{ paddingHorizontal: 16, paddingTop: 12 }}>
            <Notice
              tone="warning"
              message={t('otherConnections.lanUnsupported')}
              testID="otherConnections.unsupported"
            />
          </View>
        ) : null}

        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingHorizontal: 16,
            paddingTop: 16,
            paddingBottom: 4,
          }}
        >
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {state.scanning && presentRows.length === 0
              ? t('otherConnections.lanDiscovering')
              : t('otherConnections.lanTitle')}
          </AppText>
          <TextButton
            label={t('action.refresh')}
            onPress={() => services.connection.refreshLanScan()}
            testID="otherConnections.refreshInline"
            disabled={!state.supported}
          />
        </View>

        {permissionDenied ? (
          <View style={{ paddingHorizontal: 16 }}>
            <Notice
              tone="warning"
              message={t('otherConnections.noLanPermissionBody')}
              testID="otherConnections.permissionDenied"
            />
            <View style={{ flexDirection: 'row', gap: 8, marginTop: 8, flexWrap: 'wrap' }}>
              <Button
                variant="secondary"
                label={t('otherConnections.openSystemSettings')}
                compact
                icon="settings"
                onPress={() => void Linking.openSettings().catch(() => setNotice({ tone: 'error', message: t('notifications.openSystemSettingsFailed') }))}
                testID="otherConnections.openSettings"
              />
              <Button
                variant="secondary"
                label={t('otherConnections.useManual')}
                compact
                icon="link"
                onPress={() => navigation.navigate('ManualConnect')}
                testID="otherConnections.useManual"
              />
            </View>
          </View>
        ) : null}

        {state.notice.kind === 'waiting' ? (
          <View style={{ paddingHorizontal: 16, marginTop: 8 }}>
            <Notice tone="info" message={t('otherConnections.waiting')} testID="otherConnections.waiting" />
          </View>
        ) : null}
        {state.notice.kind === 'networkUnavailable' ? (
          <View style={{ paddingHorizontal: 16, marginTop: 8 }}>
            <Notice tone="warning" message={t('otherConnections.lanUnavailable')} testID="otherConnections.network" />
          </View>
        ) : null}
        {state.error ? (
          <View style={{ paddingHorizontal: 16, marginTop: 8 }}>
            <Notice tone="error" message={state.error} testID="otherConnections.discoveryError" />
          </View>
        ) : null}

        {state.supported && rememberedRows.length === 0 && rememberedMissing.length === 0 && !permissionDenied ? (
          state.scanning && state.notice.kind !== 'waiting' ? null : (
            <EmptyState
              title={t('otherConnections.lanTitle')}
              body={t('otherConnections.lanUnsupported')}
              testID="otherConnections.lanEmpty"
            />
          )
        ) : null}

        <View
          style={{
            marginHorizontal: 16,
            marginTop: 8,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          {[...rememberedRows.map(row => ({ kind: 'row' as const, row })), ...rememberedMissing.map(binding => ({ kind: 'binding' as const, binding }))].map(
            (item, index, list) => {
              if (item.kind === 'row') {
                const row = item.row;
                const binding = bindingForRow(row.harnessId);
                const remembered = Boolean(binding);
                const statusLabel = row.conflict
                  ? t('otherConnections.identityError')
                  : !row.present
                    ? t('otherConnections.notFoundRemembered')
                    : remembered
                      ? t('otherConnections.remembered')
                      : t('otherConnections.firstConnection');
                return (
                  <View key={`${row.harnessId}-${row.origin}`}>
                    <View
                      style={{
                        flexDirection: 'row',
                        alignItems: 'center',
                        minHeight: 68,
                        paddingHorizontal: 16,
                        paddingVertical: 10,
                        gap: 8,
                      }}
                    >
                      <View style={{ flex: 1, minWidth: 0 }}>
                        <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                          {binding?.name || row.name}
                        </AppText>
                        <View style={{ marginTop: 4, flexDirection: 'row', alignItems: 'center', gap: 6 }}>
                          <StatusLabel
                            label={statusLabel}
                            tone={row.conflict ? 'warning' : row.present ? 'success' : 'neutral'}
                          />
                          <AppText variant="caption" tone="tertiary" numberOfLines={1} style={{ flex: 1 }}>
                            {row.host}
                          </AppText>
                        </View>
                      </View>
                      {row.conflict ? (
                        <Button
                          variant="secondary"
                          label={t('otherConnections.viewReason')}
                          compact
                          onPress={() => setNotice({ tone: 'error', message: t('otherConnections.rowConflict') })}
                          testID={`otherConnections.row.${row.harnessId}.conflict`}
                        />
                      ) : (
                        <>
                          <Button
                            variant="secondary"
                            label={t('action.connect')}
                            compact
                            disabled={busy}
                            onPress={() =>
                              remembered
                                ? void connectRemembered(binding!)
                                : navigation.navigate('KeyEntry', {
                                    target: {
                                      harnessId: row.harnessId,
                                      name: row.name,
                                      host: row.host,
                                      port: row.port,
                                      scheme: row.scheme,
                                    },
                                    mode: 'new',
                                  })
                            }
                            testID={`otherConnections.row.${row.harnessId}.connect`}
                          />
                          {binding ? (
                            <TextButton
                              label={t('action.more')}
                              onPress={() => onMore(binding)}
                              testID={`otherConnections.row.${row.harnessId}.more`}
                            />
                          ) : null}
                        </>
                      )}
                    </View>
                    {index < list.length - 1 ? <Hairline inset={16} /> : null}
                  </View>
                );
              }
              const binding = item.binding;
              const route = bindingRoutes(binding)[0];
              return (
                <View key={binding.harnessId}>
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      minHeight: 68,
                      paddingHorizontal: 16,
                      paddingVertical: 10,
                      gap: 8,
                    }}
                  >
                    <View style={{ flex: 1, minWidth: 0 }}>
                      <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                        {binding.name}
                      </AppText>
                      <View style={{ marginTop: 4 }}>
                        <StatusLabel label={t('otherConnections.notFoundRemembered')} tone="neutral" />
                      </View>
                    </View>
                    <Button
                      variant="secondary"
                      label={t('action.connect')}
                      compact
                      disabled={busy}
                      onPress={() => void connectRemembered(binding)}
                      testID={`otherConnections.missing.${binding.harnessId}.connect`}
                    />
                    <TextButton
                      label={t('action.more')}
                      onPress={() => onMore(binding)}
                      testID={`otherConnections.missing.${binding.harnessId}.more`}
                    />
                  </View>
                  {index < list.length - 1 ? <Hairline inset={16} /> : null}
                </View>
              );
            },
          )}
        </View>

        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'space-between',
            paddingHorizontal: 16,
            paddingTop: 24,
            paddingBottom: 4,
          }}
        >
          <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
            {t('otherConnections.manualDirect')}
          </AppText>
          <Button
            variant="ghost"
            label={t('otherConnections.newManual')}
            icon="plus"
            compact
            onPress={() => navigation.navigate('ManualConnect')}
            testID="otherConnections.addManual"
          />
        </View>
        {manualBindings.length === 0 ? (
          <View style={{ paddingHorizontal: 16, paddingVertical: 12 }}>
            <AppText variant="caption" tone="tertiary">
              {t('manual.title')}
            </AppText>
          </View>
        ) : (
          <View
            style={{
              marginHorizontal: 16,
              marginTop: 8,
              borderRadius: 16,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              overflow: 'hidden',
            }}
          >
            {manualBindings.map((binding, index) => {
              const routes = bindingRoutes(binding);
              return (
                <View key={binding.harnessId}>
                  <View
                    style={{
                      flexDirection: 'row',
                      alignItems: 'center',
                      minHeight: 68,
                      paddingHorizontal: 16,
                      paddingVertical: 10,
                      gap: 8,
                    }}
                  >
                    <View style={{ flex: 1, minWidth: 0 }}>
                      <AppText variant="formBody" style={{ fontWeight: '500' }} numberOfLines={1}>
                        {binding.name}
                      </AppText>
                      <View style={{ marginTop: 4 }}>
                        <StatusLabel
                          label={
                            binding.needsReentry
                              ? t('auth.keyHidden')
                              : `${t('otherConnections.https')} · ${routes.length}`
                          }
                          tone={binding.needsReentry ? 'warning' : 'success'}
                        />
                      </View>
                    </View>
                    <Button
                      variant="secondary"
                      label={t('action.connect')}
                      compact
                      disabled={busy}
                      onPress={() => void connectManualBinding(binding)}
                      testID={`otherConnections.manual.${binding.harnessId}.connect`}
                    />
                    <TextButton
                      label={t('action.more')}
                      onPress={() => onMore(binding)}
                      testID={`otherConnections.manual.${binding.harnessId}.more`}
                    />
                  </View>
                  {index < manualBindings.length - 1 ? <Hairline inset={16} /> : null}
                </View>
              );
            })}
          </View>
        )}

        <ScreenHeaderHint icon="shield" text={t('login.lanOrManual')} />
      </ScrollView>

      <Sheet
        visible={menuBinding != null}
        onClose={() => setMenuBinding(null)}
        title={menuBinding ? `${menuBinding.name} · ${t('otherConnections.moreActions')}` : ''}
        testID="otherConnections.moreSheet"
      >
        {menuBinding ? (
          <>
            <ActionRow
              icon="lock"
              label={t('otherConnections.changeKey')}
              onPress={() => {
                const binding = menuBinding;
                setMenuBinding(null);
                const route = bindingRoutes(binding).find(r => r.manual) ?? bindingRoutes(binding)[0];
                if (!route) return;
                navigation.navigate('KeyEntry', {
                  target: {
                    harnessId: binding.harnessId,
                    name: binding.name,
                    host: route.host,
                    port: route.port,
                    scheme: route.scheme,
                    isChange: true,
                  },
                  mode: 'change',
                });
              }}
              testID="otherConnections.changeKey"
            />
            <ActionRow
              icon="trash"
              label={
                isManualBinding(menuBinding)
                  ? t('otherConnections.delete')
                  : t('otherConnections.forget')
              }
              tone="danger"
              onPress={() => {
                setForgetBinding(menuBinding);
                setMenuBinding(null);
              }}
              testID="otherConnections.forget"
            />
          </>
        ) : null}
      </Sheet>
      <ConfirmDialog
        visible={forgetBinding != null}
        title={t('otherConnections.forgetTitle', { name: forgetBinding?.name ?? '' })}
        body={t('otherConnections.forgetBody')}
        confirmLabel={
          forgetBinding && isManualBinding(forgetBinding)
            ? t('otherConnections.delete')
            : t('otherConnections.forget')
        }
        destructive
        onConfirm={() => {
          const binding = forgetBinding;
          setForgetBinding(null);
          if (binding) void services.connection.forgetBinding(binding.harnessId);
        }}
        onCancel={() => setForgetBinding(null)}
        testID="otherConnections.forgetConfirm"
      />
    </Screen>
  );
}
