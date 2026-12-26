import { useEffect } from 'react';
import { useNavigation } from '@react-navigation/native';
import { useI18n } from '../i18n';

/**
 * Shared unsaved-form guard for back button, Android hardware back, iOS edge
 * swipe and navigation beforeRemove. The screen supplies a confirm callback
 * that renders the destructive ConfirmDialog.
 */
export function useUnsavedGuard(
  dirty: boolean,
  requestConfirm: (proceed: () => void) => void,
) {
  const navigation = useNavigation();
  const { t } = useI18n();
  useEffect(() => {
    if (!dirty) return;
    return navigation.addListener('beforeRemove', (event: any) => {
      if (event.data?.action?.type === 'RESET') return;
      event.preventDefault();
      requestConfirm(() => navigation.dispatch(event.data.action));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [navigation, dirty, requestConfirm, t]);
}
