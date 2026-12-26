import { NotificationPermission, NotificationPort, LocalNotificationPayload } from '../core/notificationController';
import { translate } from '../design/i18n';
import { Locale } from '../design/ThemeProvider';
import { nativeModuleOrNull } from './nativeBridge';

function mapPermission(value: string | null | undefined): NotificationPermission {
  if (value === 'granted' || value === 'authorized') return 'granted';
  if (value === 'denied') return 'denied';
  if (value === 'not_determined' || value === 'unknown' || !value) return 'not_determined';
  if (value === 'unavailable') return 'unavailable';
  return value === 'provisional' ? 'granted' : 'not_determined';
}

export function createNotificationPort(options: {
  isAndroid: boolean;
  getLocale: () => Locale;
}): NotificationPort {
  const mod = nativeModuleOrNull();
  const localized = (key: string) => translate(options.getLocale(), key);

  return {
    isAndroid: options.isAndroid,
    async permissionStatus() {
      if (!mod?.getNotificationPermission) return 'unavailable';
      try {
        return mapPermission(await mod.getNotificationPermission());
      } catch {
        return 'unavailable';
      }
    },
    async requestPermission() {
      if (!mod?.requestNotificationPermission) return 'unavailable';
      try {
        return mapPermission(await mod.requestNotificationPermission());
      } catch {
        return 'denied';
      }
    },
    async openSettings() {
      if (!mod?.openNotificationSettings) {
        throw new Error('notification settings unavailable');
      }
      await mod.openNotificationSettings();
    },
    async showLocal(payload: LocalNotificationPayload) {
      if (!mod?.showLocalNotification) {
        throw new Error('notifications unavailable');
      }
      const body = payload.body.startsWith('notification.')
        ? localized(payload.body)
        : payload.body;
      const title = payload.title.startsWith('notification.')
        ? localized(payload.title)
        : payload.title;
      await mod.showLocalNotification(
        JSON.stringify({
          id: payload.id,
          kind: payload.kind,
          harnessId: payload.harnessId,
          eventId: payload.eventId,
          channel: payload.channel,
          title,
          body,
        }),
      );
    },
    async cancelLocal(id: string) {
      await mod?.cancelLocalNotification?.(id);
    },
    async startForeground(title: string, body: string) {
      if (!mod?.startForegroundConnection) {
        throw new Error('foreground service unavailable');
      }
      await mod.startForegroundConnection(
        title.startsWith('notification.') ? localized(title) : title,
        body.startsWith('notification.') ? localized(body) : body,
      );
    },
    async stopForeground() {
      await mod?.stopForegroundConnection?.();
    },
  };
}
