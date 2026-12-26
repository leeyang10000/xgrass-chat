import { JsonObject, parseJsonObject } from './json';
import { PREF_KEYS, PrefsStore } from './secureStore';
import { Store } from './store';

export type NotificationKind = 'chat_done' | 'schedule_reminder' | 'approval_ask';
export type NotificationPermission = 'granted' | 'denied' | 'not_determined' | 'unavailable';

export interface NotificationSettings {
  enabled: boolean;
  chatDone: boolean;
  reminderDue: boolean;
  approvalWaiting: boolean;
  androidBackground: boolean;
}

export interface LocalNotificationPayload {
  id: string;
  /** Coordinates for dedupe and tap routing only; never shown in the body. */
  kind: NotificationKind;
  harnessId: string;
  eventId: string;
  title: string;
  body: string;
  channel: 'done' | 'reminder' | 'approval';
}

export interface NotificationPort {
  permissionStatus: () => Promise<NotificationPermission>;
  requestPermission: () => Promise<NotificationPermission>;
  openSettings: () => Promise<void>;
  showLocal: (payload: LocalNotificationPayload) => Promise<void>;
  cancelLocal: (id: string) => Promise<void>;
  startForeground: (title: string, body: string) => Promise<void>;
  stopForeground: () => Promise<void>;
  isAndroid: boolean;
}

export type NotificationClickDecision =
  | { action: 'chat-sync'; harnessId: string; kind: NotificationKind }
  | { action: 'connection-panel'; harnessId: string; kind: NotificationKind; reason: string };

export const DEDUPE_WINDOW_MS = 10 * 60 * 1000;

const DEFAULT_SETTINGS: NotificationSettings = {
  enabled: true,
  chatDone: true,
  reminderDue: true,
  approvalWaiting: true,
  androidBackground: false,
};

function parseSettings(raw: string | null): NotificationSettings {
  if (!raw) return DEFAULT_SETTINGS;
  try {
    const parsed = parseJsonObject(raw);
    if (!parsed) return DEFAULT_SETTINGS;
    return {
      enabled: parsed.enabled !== false,
      chatDone: parsed.chatDone !== false,
      reminderDue: parsed.reminderDue !== false,
      approvalWaiting: parsed.approvalWaiting !== false,
      androidBackground: parsed.androidBackground === true,
    };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export interface NotificationControllerDeps {
  prefs: PrefsStore;
  port: NotificationPort;
  now?: () => number;
  foregroundTitle: string;
  foregroundBody: string;
  defaultChannel: string;
}

/**
 * Local notification permission/settings, 10-minute dedupe across SSE and
 * push, foreground suppression and safe tap routing (figure 54–55).
 */
export class NotificationController {
  readonly settings: Store<NotificationSettings>;
  readonly permission = new Store<NotificationPermission>('not_determined');
  readonly foregroundActive = new Store<boolean>(false);
  private readonly deps: NotificationControllerDeps;
  private readonly seen = new Map<string, number>();
  private appFocused = false;
  private activeHarnessId: string | null = null;
  private overlayVisible = false;

  constructor(deps: NotificationControllerDeps) {
    this.deps = deps;
    this.settings = new Store<NotificationSettings>(DEFAULT_SETTINGS);
  }

  private now(): number {
    return (this.deps.now ?? Date.now)();
  }

  async initialize() {
    this.settings.setState(parseSettings(await this.deps.prefs.get(PREF_KEYS.notificationSettings)));
    try {
      this.permission.setState(await this.deps.port.permissionStatus());
    } catch {
      this.permission.setState('unavailable');
    }
    await this.syncForegroundService();
  }

  private async persist(next: NotificationSettings) {
    this.settings.setState(next);
    await this.deps.prefs.set(PREF_KEYS.notificationSettings, JSON.stringify(next));
    await this.syncForegroundService();
  }

  async updateSettings(patch: Partial<NotificationSettings>) {
    const next = { ...this.settings.getSnapshot(), ...patch };
    await this.persist(next);
  }

  async refreshPermission() {
    try {
      this.permission.setState(await this.deps.port.permissionStatus());
    } catch {
      this.permission.setState('unavailable');
    }
  }

  async requestPermission(): Promise<NotificationPermission> {
    try {
      const result = await this.deps.port.requestPermission();
      this.permission.setState(result);
      return result;
    } catch {
      this.permission.setState('denied');
      return 'denied';
    }
  }

  async openSystemSettings(): Promise<boolean> {
    try {
      await this.deps.port.openSettings();
      return true;
    } catch {
      return false;
    }
  }

  setAppState(options: {
    focused: boolean;
    harnessId: string | null;
    overlayVisible: boolean;
  }) {
    this.appFocused = options.focused;
    this.activeHarnessId = options.harnessId;
    this.overlayVisible = options.overlayVisible;
    void this.syncForegroundService();
  }

  private kindEnabled(kind: NotificationKind): boolean {
    const s = this.settings.getSnapshot();
    if (!s.enabled) return false;
    if (kind === 'chat_done') return s.chatDone;
    if (kind === 'schedule_reminder') return s.reminderDue;
    return s.approvalWaiting;
  }

  private dedupeKey(harnessId: string, kind: string, eventId: string): string {
    return `${harnessId}:${kind}:${eventId}`;
  }

  /** Returns false for duplicate deliveries within the 10-minute window. */
  private claimDedupe(harnessId: string, kind: string, eventId: string): boolean {
    const now = this.now();
    for (const [key, at] of this.seen) {
      if (now - at > DEDUPE_WINDOW_MS) this.seen.delete(key);
    }
    const key = this.dedupeKey(harnessId, kind, eventId);
    if (this.seen.has(key)) return false;
    this.seen.set(key, now);
    return true;
  }

  private isSuppressedByForeground(harnessId: string): boolean {
    return (
      this.appFocused &&
      this.activeHarnessId === harnessId &&
      !this.overlayVisible
    );
  }

  /**
   * Handle an SSE or remote-push event. `alreadyDisplayedBySystem` is true for
   * a remote push notification the OS already rendered; we only record dedupe
   * and never show a second local notification.
   */
  async handleEvent(
    kind: string,
    harnessId: string,
    eventId: string,
    options: { alreadyDisplayedBySystem?: boolean } = {},
  ): Promise<boolean> {
    if (kind !== 'chat_done' && kind !== 'schedule_reminder' && kind !== 'approval_ask') {
      return false;
    }
    if (!harnessId || !eventId) return false;
    if (!this.claimDedupe(harnessId, kind, eventId)) return false;
    if (!this.kindEnabled(kind)) return false;
    if (this.isSuppressedByForeground(harnessId)) return false;
    if (options.alreadyDisplayedBySystem) return false;
    const permission = this.permission.getSnapshot();
    if (permission !== 'granted') return false;
    const payload = buildNotificationPayload(kind, harnessId, eventId, {
      title: this.deps.foregroundTitle,
      doneBody: 'notification.chatDoneBody',
      reminderBody: 'notification.reminderBody',
      approvalBody: 'notification.approvalBody',
    });
    try {
      await this.deps.port.showLocal(payload);
      return true;
    } catch {
      return false;
    }
  }

  /** Remote push data envelope carries only kind/harness_id/event_id. */
  async handleRemotePush(data: JsonObject): Promise<void> {
    const kind = typeof data.kind === 'string' ? data.kind : '';
    const harnessId = typeof data.harness_id === 'string' ? data.harness_id : '';
    const eventId = typeof data.event_id === 'string' ? data.event_id : '';
    await this.handleEvent(kind, harnessId, eventId, { alreadyDisplayedBySystem: true });
  }

  resolveTap(
    notification: { kind: string; harnessId: string; eventId: string },
    context: {
      sameAccount: boolean;
      sessionHarnessId: string | null;
      sessionValid: boolean;
      generationValid: boolean;
    },
  ): NotificationClickDecision {
    const kind = (
      notification.kind === 'chat_done' ||
      notification.kind === 'schedule_reminder' ||
      notification.kind === 'approval_ask'
        ? notification.kind
        : 'chat_done'
    ) as NotificationKind;
    if (
      context.sameAccount &&
      context.sessionValid &&
      context.generationValid &&
      context.sessionHarnessId === notification.harnessId
    ) {
      return { action: 'chat-sync', harnessId: notification.harnessId, kind };
    }
    let reason = 'not_connected';
    if (!context.sameAccount) reason = 'account_mismatch';
    else if (!context.sessionValid) reason = 'session_invalid';
    else if (context.sessionHarnessId !== notification.harnessId) reason = 'node_mismatch';
    else if (!context.generationValid) reason = 'generation_changed';
    return {
      action: 'connection-panel',
      harnessId: notification.harnessId,
      kind,
      reason,
    };
  }

  async syncForegroundService() {
    if (!this.deps.port.isAndroid) return;
    const settings = this.settings.getSnapshot();
    const wanted = settings.enabled && settings.androidBackground;
    const currentlyActive = this.foregroundActive.getSnapshot();
    try {
      if (wanted) {
        if (!currentlyActive) {
          await this.deps.port.startForeground(
            this.deps.foregroundTitle,
            this.deps.foregroundBody,
          );
        }
        this.foregroundActive.setState(true);
      } else if (currentlyActive) {
        await this.deps.port.stopForeground();
        this.foregroundActive.setState(false);
      }
    } catch {
      this.foregroundActive.setState(false);
    }
  }

  async clearNotification(id: string) {
    try {
      await this.deps.port.cancelLocal(id);
    } catch {
      // ignore
    }
  }

  /** Logout: unbind local notification registration/foreground service. */
  async unbindOnLogout() {
    this.seen.clear();
    try {
      await this.deps.port.stopForeground();
    } catch {
      // ignore
    }
    this.foregroundActive.setState(false);
  }

  dispose() {
    this.seen.clear();
  }
}

export function buildNotificationPayload(
  kind: NotificationKind,
  harnessId: string,
  eventId: string,
  copy: {
    title: string;
    doneBody: string;
    reminderBody: string;
    approvalBody: string;
  },
): LocalNotificationPayload {
  const bodyKey =
    kind === 'chat_done'
      ? copy.doneBody
      : kind === 'schedule_reminder'
        ? copy.reminderBody
        : copy.approvalBody;
  return {
    id: `${harnessId}:${kind}:${eventId}`,
    kind,
    harnessId,
    eventId,
    title: copy.title,
    body: bodyKey,
    channel: kind === 'chat_done' ? 'done' : kind === 'schedule_reminder' ? 'reminder' : 'approval',
  };
}

export { DEFAULT_SETTINGS as DEFAULT_NOTIFICATION_SETTINGS };
