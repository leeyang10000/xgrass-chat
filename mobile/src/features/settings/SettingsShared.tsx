import React, { useCallback, useEffect, useRef, useState } from 'react';
import { ScrollView, View } from 'react-native';
import { useNavigation } from '@react-navigation/native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { Screen, LoadingPane, EmptyState } from '../../design/components/Screen';
import { TopBar } from '../../design/components/TopBar';
import { ConfirmDialog, Notice } from '../../design/components/Feedback';
import { Button } from '../../design/components/Controls';
import { AppText } from '../../design/components/AppText';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';

export function SettingsPageShell({
  title,
  subtitle,
  onBack,
  right,
  children,
  testID,
  maxWidth = 560,
  scroll = true,
}: {
  title: string;
  subtitle?: string;
  onBack: () => void;
  right?: React.ReactNode;
  children: React.ReactNode;
  testID?: string;
  maxWidth?: number;
  scroll?: boolean;
}) {
  const insets = useSafeAreaInsets();
  const content = (
    <View
      style={{
        width: '100%',
        maxWidth,
        alignSelf: 'center',
        paddingHorizontal: 16,
        paddingTop: 8,
        paddingBottom: insets.bottom + 24,
      }}
    >
      {children}
    </View>
  );
  return (
    <Screen testID={testID}>
      <TopBar title={title} subtitle={subtitle} onBack={onBack} right={right} testID={`${testID ?? 'settings'}.topbar`} />
      {scroll ? (
        <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={{ paddingBottom: 8 }}>
          {content}
        </ScrollView>
      ) : (
        <View style={{ flex: 1 }}>{content}</View>
      )}
    </Screen>
  );
}

export function SettingsAsyncState({
  loading,
  error,
  onRetry,
  children,
  testID,
}: {
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  children: () => React.ReactNode;
  testID?: string;
}) {
  const { t } = useI18n();
  if (loading) {
    return <LoadingPane label={t('settings.loading')} testID={testID ? `${testID}.loading` : undefined} />;
  }
  if (error) {
    return (
      <EmptyState
        title={t('common.error')}
        body={error}
        testID={testID ? `${testID}.error` : undefined}
        action={
          <Button
            label={t('action.retry')}
            onPress={onRetry}
            testID={testID ? `${testID}.retry` : undefined}
          />
        }
      />
    );
  }
  return <>{children()}</>;
}

export function useUnsavedLeave(dirty: boolean) {
  const navigation = useNavigation();
  const { t } = useI18n();
  const bypass = useRef(false);
  const pending = useRef<any>(null);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    if (!dirty) return;
    const unsub = navigation.addListener('beforeRemove', (event: any) => {
      if (bypass.current || event.data?.action?.type === 'RESET') return;
      event.preventDefault();
      pending.current = event.data.action;
      setVisible(true);
    });
    return unsub;
  }, [navigation, dirty]);

  const confirmDiscard = () => {
    bypass.current = true;
    setVisible(false);
    const action = pending.current;
    pending.current = null;
    if (action) navigation.dispatch(action);
    setTimeout(() => {
      bypass.current = false;
    }, 0);
  };

  const dialog = (
    <ConfirmDialog
      visible={visible}
      title={t('settings.unsavedTitle')}
      body={t('settings.unsavedBody')}
      confirmLabel={t('action.discard')}
      cancelLabel={t('action.continueEdit')}
      destructive
      onConfirm={confirmDiscard}
      onCancel={() => {
        setVisible(false);
        pending.current = null;
      }}
      testID="settings.unsavedDialog"
    />
  );
  return { dialog, markClean: () => { bypass.current = true; }, resetBypass: () => { bypass.current = false; } };
}

export function useRemotePage<T>(
  loader: () => Promise<T>,
  deps: React.DependencyList,
): {
  data: T | null;
  loading: boolean;
  error: string | null;
  reload: () => void;
  setData: React.Dispatch<React.SetStateAction<T | null>>;
} {
  const [data, setData] = useState<T | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const seq = useRef(0);

  const reload = useCallback(() => {
    const current = ++seq.current;
    setLoading(true);
    setError(null);
    loader()
      .then(result => {
        if (seq.current !== current) return;
        setData(result);
      })
      .catch(err => {
        if (seq.current !== current) return;
        setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (seq.current === current) setLoading(false);
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);

  useEffect(() => {
    setData(null);
    reload();
    return () => {
      seq.current += 1;
    };
  }, [reload]);

  return { data, loading, error, reload, setData };
}

export function FormNotice({
  tone,
  message,
  testID,
}: {
  tone: 'success' | 'error' | 'warning' | 'info';
  message: string | null;
  testID?: string;
}) {
  if (!message) return null;
  return (
    <View style={{ marginBottom: 12 }}>
      <Notice tone={tone} message={message} testID={testID} />
    </View>
  );
}

export function NodeRequiredScreen({
  onBack,
}: {
  onBack: () => void;
}) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const navigation = useNavigation<any>();
  return (
    <Screen>
      <TopBar title={t('settings.title')} onBack={onBack} />
      <View style={{ padding: 16, alignItems: 'center' }}>
        <View
          style={{
            width: '100%',
            maxWidth: 440,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            padding: 16,
          }}
        >
          <AppText variant="navTitle">{t('settings.noNode')}</AppText>
          <View style={{ height: 6 }} />
          <AppText variant="formBody" tone="secondary">
            {t('settings.noNodeHint')}
          </AppText>
        </View>
        <View style={{ height: 12 }} />
        <Button
          label={t('settings.connectNode')}
          icon="wifi"
          onPress={() => navigation.navigate('AccountDevices', { autoEnter: false })}
          testID="settings.nodeRequired.connect"
        />
        <AppText variant="caption" tone="tertiary" style={{ marginTop: 8, textAlign: 'center' }}>
          {t('settings.noNodeHint')}
        </AppText>
      </View>
    </Screen>
  );
}

export function useSessionOrRedirect(onBack: () => void) {
  const session = useCurrentSession();
  const services = useServices();
  const chat = useStore(services.chat.store);
  return { session, generation: session?.ref.generation ?? 0, chat };
}

export function SettingsLocalBadge() {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        marginRight: 12,
        paddingHorizontal: 8,
        paddingVertical: 3,
        borderRadius: 8,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surfaceStrong,
      }}
    >
      <AppText variant="caption" tone="secondary">
        {t('common.local')}
      </AppText>
    </View>
  );
}
