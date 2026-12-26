import React from 'react';
import { View } from 'react-native';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, TextButton } from '../../design/components/Controls';
import { ConfirmDialog, Sheet, Notice } from '../../design/components/Feedback';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { Field } from '../../design/components/Field';
import { useI18n } from '../../design/i18n';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { PendingTrust } from '../../app/services';

export function PendingTrustStoreView({
  children,
}: {
  children: (pending: PendingTrust | null) => React.ReactNode;
}) {
  const services = useServices();
  const pending = useStore(services.pendingTrust);
  return <>{children(pending)}</>;
}

export function LoadingErrorView({
  error,
  onRetry,
  onBack,
}: {
  error: string | null;
  onRetry: () => void;
  onBack?: () => void;
}) {
  const { t } = useI18n();
  return (
    <Screen>
      <TopBar title={t('settings.title')} onBack={onBack} />
      <View style={{ padding: 16 }}>
        <Notice
          tone="error"
          message={error ?? t('common.error')}
          actionLabel={t('action.retry')}
          onAction={onRetry}
          testID="settings.loadError"
        />
      </View>
    </Screen>
  );
}

export function NodeRequiredView({ onBack, onConnect }: { onBack: () => void; onConnect: () => void }) {
  const { t } = useI18n();
  return (
    <Screen>
      <TopBar title={t('settings.title')} onBack={onBack} />
      <View style={{ padding: 16 }}>
        <Notice
          tone="warning"
          message={`${t('settings.noNode')} · ${t('settings.noNodeHint')}`}
          actionLabel={t('settings.connectNode')}
          onAction={onConnect}
          testID="settings.nodeRequired"
        />
      </View>
    </Screen>
  );
}

export function UnsupportedPlaceholder({ title, onBack }: { title: string; onBack: () => void }) {
  const { t } = useI18n();
  return (
    <Screen>
      <TopBar title={title} onBack={onBack} />
      <View style={{ padding: 16 }}>
        <AppText variant="formBody" tone="secondary">
          {t('common.unsupported')}
        </AppText>
      </View>
    </Screen>
  );
}

// Re-exported to keep screen files concise without changing exports used by navigation.
export { Button, TextButton, ConfirmDialog, Sheet, Field, ActionRow };
