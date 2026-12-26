import { AppsController, AppViewHost } from '../core/appsController';
import { AppsRepository } from '../core/apps';
import { ChatController } from '../core/chatController';
import {
  ConnectionController,
  LanConnectTarget,
} from '../core/connectionController';
import {
  LanDiscoveryManager,
} from '../core/lanDiscovery';
import {
  NotificationController,
} from '../core/notificationController';
import { PreviewRepository } from '../core/previewRepository';
import {
  PREF_KEYS,
  PrefsStore,
  SECURE_KEYS,
  SecureStore,
} from '../core/secureStore';
import { SettingsRepository } from '../core/settingsRepository';
import { TaskRepository } from '../core/taskRepository';
import { NodeSession } from '../core/session';
import { Store } from '../core/store';
import { HttpTransport } from '../core/transport';
import { PlatformCapabilities } from '../core/models';
import {
  NativeTransport,
  hasNativeBridge,
  nativeModuleOrNull,
  platformClearPreviewCache,
  platformWriteCacheFile,
  subscribeNativeEvent,
} from '../platform/nativeBridge';
import { createNotificationPort } from '../platform/notificationPort';
import { FetchTransport } from '../core/transport';
import { Locale } from '../design/ThemeProvider';
import { navigationRef } from './navigation';

export interface PendingTrust {
  trust: {
    origin: string;
    certificatePem: string;
    harnessId?: string;
    name?: string;
    host?: string;
    port?: number;
    scheme?: string;
  };
  apiKey: string;
  remember: boolean;
}

export interface AppServicesOptions {
  capabilities: PlatformCapabilities;
  secure: SecureStore;
  prefs: PrefsStore;
  transport?: HttpTransport;
  getLocale: () => Locale;
  now?: () => number;
}

export class AppServices {
  readonly capabilities: PlatformCapabilities;
  readonly transport: HttpTransport;
  readonly secure: SecureStore;
  readonly prefs: PrefsStore;
  readonly session = new Store<NodeSession | null>(null);
  readonly connection: ConnectionController;
  readonly chat: ChatController;
  readonly settings: SettingsRepository;
  readonly apps: AppsController;
  readonly appsRepository: AppsRepository;
  readonly preview: PreviewRepository;
  readonly tasks: TaskRepository;
  readonly notifications: NotificationController;
  readonly pendingTrust = new Store<PendingTrust | null>(null);
  private localeRef: () => Locale;

  constructor(options: AppServicesOptions) {
    this.capabilities = options.capabilities;
    this.secure = options.secure;
    this.prefs = options.prefs;
    this.localeRef = options.getLocale;
    this.transport =
      options.transport ??
      (hasNativeBridge() ? new NativeTransport() : new FetchTransport());
    const now = options.now ?? Date.now;
    const transport = this.transport;

    const discoveryBridge = nativeModuleOrNull()?.startDiscovery
      ? {
          startDiscovery: () => nativeModuleOrNull()!.startDiscovery!(),
          stopDiscovery: () => nativeModuleOrNull()!.stopDiscovery!(),
          subscribe: (listener: (event: Record<string, unknown>) => void) =>
            subscribeNativeEvent('XgrassDiscovery', listener),
        }
      : null;
    const lanDiscovery = discoveryBridge
      ? new LanDiscoveryManager(discoveryBridge)
      : new LanDiscoveryManager(null);

    this.connection = new ConnectionController({
      transport,
      secure: options.secure,
      prefs: options.prefs,
      isRelease: options.capabilities.buildType === 'release',
      serverUrl: options.capabilities.serverUrl,
      relayWebOrigin: options.capabilities.relayWebOrigin,
      clientPlatform: options.capabilities.platform,
      deviceId: options.capabilities.deviceId,
      pushProvider: options.capabilities.pushProvider,
      pushToken: options.capabilities.pushToken,
      lanDiscovery,
      now,
      onSessionChanged: session => this.handleSessionChanged(session),
      onAccountLogout: async () => {
        await this.notifications.unbindOnLogout();
      },
    });

    const currentSession = () => this.connection.currentSession;
    const isSessionCurrent = (session: NodeSession) =>
      this.connection.currentSession === session;

    this.notifications = new NotificationController({
      prefs: options.prefs,
      port: createNotificationPort({
        isAndroid: options.capabilities.platform === 'android',
        getLocale: () => this.localeRef(),
      }),
      now,
      foregroundTitle: 'Xgrass Chat',
      foregroundBody: 'notification.foregroundBody',
      defaultChannel: 'xggrass',
    });

    this.chat = new ChatController({
      currentSession,
      isSessionCurrent,
      getBusySendPolicy: async () => {
        const raw = await options.prefs.get(PREF_KEYS.busySend);
        return raw === 'now' ? 'now' : 'queue';
      },
      now,
      onNotification: (kind, harnessId, eventId) => {
        void this.notifications.handleEvent(kind, harnessId, eventId);
      },
      onAuthFailure: (session, error) => {
        void this.connection.handleNodeAuthFailure(session, error);
      },
    });

    this.settings = new SettingsRepository({
      currentSession,
      isSessionCurrent,
      onAuthFailure: (session, error) => {
        void this.connection.handleNodeAuthFailure(session, error);
      },
      onMetaChanged: (_session, meta) => {
        this.chat.applyMetaSnapshot(meta.raw);
      },
    });

    this.appsRepository = new AppsRepository({
      relayWebOrigin: options.capabilities.relayWebOrigin,
      nowMs: now,
    });
    const appsHost: AppViewHost = {
      destroyCurrentView: async () => undefined,
      clearWebStorage: async origin => {
        const mod = nativeModuleOrNull();
        try {
          await mod?.clearWebViewData?.();
        } catch {
          // Native WebView data cleanup failure is surfaced by next cookie write.
        }
        void origin;
      },
      writeCookies: async (contextUrl, setCookies) => {
        const mod = nativeModuleOrNull();
        if (!mod?.setWebViewCookies) return true;
        try {
          await mod.setWebViewCookies(contextUrl, JSON.stringify(setCookies));
          return true;
        } catch {
          return false;
        }
      },
    };
    this.apps = new AppsController({
      currentSession,
      isSessionCurrent,
      repository: this.appsRepository,
      host: appsHost,
      onAuthFailure: (session, error) => {
        void this.connection.handleNodeAuthFailure(session, error);
      },
      nowMs: now,
      closeTimeoutMs: 2500,
      onOpenRequested: appKey => {
        if (!navigationRef.isReady()) return;
        const current = navigationRef.getCurrentRoute();
        if (current?.name === 'AppViewer') return;
        navigationRef.navigate('AppViewer', { appKey });
      },
    });

    this.preview = new PreviewRepository({
      currentSession,
      isSessionCurrent,
      transport,
      cachePort: {
        writeCacheFile: hasNativeBridge() ? platformWriteCacheFile : undefined,
        clearCache: hasNativeBridge() ? platformClearPreviewCache : undefined,
      },
      accountTag: () => this.connection.account.getSnapshot().user?.id ?? 'anon',
      now,
    });

    this.tasks = new TaskRepository({
      currentSession,
      isSessionCurrent,
      onAuthFailure: (session, error) => {
        void this.connection.handleNodeAuthFailure(session, error);
      },
    });

    this.chat.setNotificationHandler((event, session) => {
      const generation = session.ref.generation;
      if (event.type === 'app-open' || event.type === 'app-close') {
        this.apps.onChatEvent(generation, event);
      }
    });
  }

  private handleSessionChanged(session: NodeSession | null) {
    this.session.setState(session);
    this.chat.handleSessionReset(session);
    this.apps.onSessionReset(session?.ref.generation ?? 0);
    this.preview.onSessionReset();
    this.notifications.setAppState({
      focused: this.notifications ? true : false,
      harnessId: session?.ref.harnessId ?? null,
      overlayVisible: false,
    });
  }

  async bootstrap(): Promise<void> {
    await this.notifications.initialize();
    await this.connection.initialize();
  }

  async handleAppStateChange(active: boolean) {
    if (active) {
      this.connection.onAppForeground();
      this.notifications.setAppState({
        focused: true,
        harnessId: this.session.getSnapshot()?.ref.harnessId ?? null,
        overlayVisible: false,
      });
      await this.notifications.refreshPermission();
      if (this.session.getSnapshot()) {
        this.chat.refreshSameSession();
      }
    } else {
      this.connection.onAppBackground();
      this.notifications.setAppState({
        focused: false,
        harnessId: this.session.getSnapshot()?.ref.harnessId ?? null,
        overlayVisible: false,
      });
    }
  }

  setOverlayVisible(visible: boolean) {
    this.notifications.setAppState({
      focused: true,
      harnessId: this.session.getSnapshot()?.ref.harnessId ?? null,
      overlayVisible: visible,
    });
  }

  async setBusySendPolicy(policy: 'queue' | 'now') {
    await this.prefs.set(PREF_KEYS.busySend, policy);
  }

  openTrust(trust: PendingTrust) {
    this.pendingTrust.setState(trust);
  }

  clearTrust() {
    this.pendingTrust.setState(null);
  }

  async disconnect() {
    this.pendingTrust.setState(null);
    await this.connection.disconnectCurrent();
  }

  dispose() {
    this.chat.dispose();
    this.apps.dispose();
    this.connection.dispose();
    this.notifications.dispose();
  }
}

export async function ensureDeviceId(prefs: PrefsStore, platform: 'android' | 'ios'): Promise<string> {
  const existing = await prefs.get(PREF_KEYS.deviceId);
  if (existing && existing.trim()) return existing.trim();
  const random = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 12)}`;
  const id = `${platform}-${random}`;
  await prefs.set(PREF_KEYS.deviceId, id);
  return id;
}

export type { LanConnectTarget };
export { SECURE_KEYS };
export type { SecureStore };
