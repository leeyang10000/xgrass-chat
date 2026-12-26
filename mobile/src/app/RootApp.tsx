import React, { useEffect, useRef, useState } from 'react';
import {
  ActivityIndicator,
  AppState,
  StatusBar,
  View,
} from 'react-native';
import {
  DarkTheme,
  DefaultTheme,
  NavigationContainer,
  type Theme,
} from '@react-navigation/native';
import { createNativeStackNavigator } from '@react-navigation/native-stack';
import { GestureHandlerRootView } from 'react-native-gesture-handler';
import { SafeAreaProvider } from 'react-native-safe-area-context';
import { AppThemeProvider, useAppTheme } from '../design/ThemeProvider';
import { useI18n } from '../design/i18n';
import { BrandMark } from '../design/icons';
import { AppText } from '../design/components/AppText';
import { AsyncStoragePrefs, KeychainSecureStore } from '../core/secureStore';
import {
  hasNativeBridge,
  nativeModuleOrNull,
  readPlatformBuildInfo,
  subscribeNativeEvent,
} from '../platform/nativeBridge';
import { PlatformCapabilities } from '../core/models';
import { AppServices, ensureDeviceId } from './services';
import { ServicesProvider, useServices } from './AppContext';
import { navigationRef, RootStackParamList } from './navigation';

import { LaunchScreen } from '../features/connection/LaunchScreen';
import { LoginScreen } from '../features/connection/LoginScreen';
import { RegisterScreen } from '../features/connection/RegisterScreen';
import { AccountDevicesScreen } from '../features/connection/AccountDevicesScreen';
import { OtherConnectionsScreen } from '../features/connection/OtherConnectionsScreen';
import { ManualConnectScreen } from '../features/connection/ManualConnectScreen';
import { KeyEntryScreen } from '../features/connection/KeyEntryScreen';
import { TrustConfirmScreen } from '../features/connection/TrustConfirmScreen';
import { AuthScreen } from '../features/connection/AuthScreen';
import { CreateKeyScreen } from '../features/connection/CreateKeyScreen';
import { ChatScreen } from '../features/chat/ChatScreen';
import { TaskDetailScreen } from '../features/chat/TaskDetailScreen';
import { FullTextScreen } from '../features/chat/FullTextScreen';
import { SettingsScreen } from '../features/settings/SettingsScreen';
import { AppearanceScreen } from '../features/settings/AppearanceScreen';
import { ModelsScreen } from '../features/settings/ModelsScreen';
import { ProviderEditScreen } from '../features/settings/ProviderEditScreen';
import { WorkerModelsScreen } from '../features/settings/WorkerModelsScreen';
import { SearchSettingsScreen } from '../features/settings/SearchSettingsScreen';
import { GeneralScreen } from '../features/settings/GeneralScreen';
import { BrowserScreen } from '../features/settings/BrowserScreen';
import { DesktopScreen } from '../features/settings/DesktopScreen';
import { ProxyScreen } from '../features/settings/ProxyScreen';
import { SkillsScreen } from '../features/settings/SkillsScreen';
import { McpScreen } from '../features/settings/McpScreen';
import { McpEditScreen } from '../features/settings/McpEditScreen';
import { NotificationsScreen } from '../features/settings/NotificationsScreen';
import { AboutScreen } from '../features/settings/AboutScreen';
import { AppsScreen } from '../features/apps/AppsScreen';
import { AppViewerScreen } from '../features/apps/AppViewerScreen';
import { PreviewScreen } from '../features/preview/PreviewScreen';

const Stack = createNativeStackNavigator<RootStackParamList>();

function RootNavigator() {
  const { colors, dark } = useAppTheme();
  const services = useServices();
  const base = dark ? DarkTheme : DefaultTheme;
  const navTheme: Theme = {
    ...base,
    dark,
    colors: {
      ...base.colors,
      primary: colors.primary,
      background: colors.canvas,
      card: colors.canvas,
      text: colors.text,
      border: colors.border,
      notification: colors.primary,
    },
  };

  return (
    <NavigationContainer
      ref={navigationRef}
      theme={navTheme}
      onReady={() => {
        const route = navigationRef.getCurrentRoute();
        if (route && services) {
          services.apps.setUiVisible(route.name === 'Apps' || route.name === 'AppViewer');
        }
      }}
      onStateChange={() => {
        if (!services || !navigationRef.isReady()) return;
        const route = navigationRef.getCurrentRoute();
        if (!route) return;
        services.apps.setUiVisible(route.name === 'Apps' || route.name === 'AppViewer');
        services.setOverlayVisible(route.name !== 'Chat');
      }}
    >
      <Stack.Navigator
        initialRouteName="Launch"
        screenOptions={{
          headerShown: false,
          contentStyle: { backgroundColor: colors.canvas },
          animation: 'default',
        }}
      >
        <Stack.Screen name="Launch" component={LaunchScreen} />
        <Stack.Screen name="Login" component={LoginScreen} />
        <Stack.Screen name="Register" component={RegisterScreen} />
        <Stack.Screen name="AccountDevices" component={AccountDevicesScreen} />
        <Stack.Screen name="OtherConnections" component={OtherConnectionsScreen} />
        <Stack.Screen name="ManualConnect" component={ManualConnectScreen} />
        <Stack.Screen name="KeyEntry" component={KeyEntryScreen} />
        <Stack.Screen name="TrustConfirm" component={TrustConfirmScreen} />
        <Stack.Screen name="Auth" component={AuthScreen} />
        <Stack.Screen name="CreateKey" component={CreateKeyScreen} />
        <Stack.Screen name="Chat" component={ChatScreen} />
        <Stack.Screen name="Task" component={TaskDetailScreen} />
        <Stack.Screen name="FullText" component={FullTextScreen} />
        <Stack.Screen name="Apps" component={AppsScreen} />
        <Stack.Screen name="AppViewer" component={AppViewerScreen} />
        <Stack.Screen name="Settings" component={SettingsScreen} />
        <Stack.Screen name="Appearance" component={AppearanceScreen} />
        <Stack.Screen name="Models" component={ModelsScreen} />
        <Stack.Screen name="ProviderEdit" component={ProviderEditScreen} />
        <Stack.Screen name="WorkerModels" component={WorkerModelsScreen} />
        <Stack.Screen name="SearchSettings" component={SearchSettingsScreen} />
        <Stack.Screen name="General" component={GeneralScreen} />
        <Stack.Screen name="Browser" component={BrowserScreen} />
        <Stack.Screen name="Desktop" component={DesktopScreen} />
        <Stack.Screen name="Proxy" component={ProxyScreen} />
        <Stack.Screen name="Skills" component={SkillsScreen} />
        <Stack.Screen name="Mcp" component={McpScreen} />
        <Stack.Screen name="McpEdit" component={McpEditScreen} />
        <Stack.Screen name="Notifications" component={NotificationsScreen} />
        <Stack.Screen name="About" component={AboutScreen} />
        <Stack.Screen name="Preview" component={PreviewScreen} />
      </Stack.Navigator>
    </NavigationContainer>
  );
}

function AppRootInner() {
  const { colors, dark, locale, loaded } = useAppTheme();
  const { t } = useI18n();
  const localeRef = useRef(locale);
  localeRef.current = locale;
  const [services, setServices] = useState<AppServices | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const secure = new KeychainSecureStore();
        const prefs = new AsyncStoragePrefs();
        const baseCaps = await readPlatformBuildInfo();
        const deviceId = baseCaps.deviceId || (await ensureDeviceId(prefs, baseCaps.platform));
        const capabilities: PlatformCapabilities = {
          ...baseCaps,
          deviceId,
          applicationId: baseCaps.applicationId || 'top.xgrass.chat',
        };
        if (!alive) return;
        const created = new AppServices({
          capabilities,
          secure,
          prefs,
          getLocale: () => localeRef.current,
        });
        setServices(created);
        // Warm native capabilities check (no-op when the bridge is absent in tests).
        void hasNativeBridge();
      } catch (error) {
        if (alive) setBootError(error instanceof Error ? error.message : String(error));
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    if (!services) return;
    const sub = AppState.addEventListener('change', state => {
      void services.handleAppStateChange(state === 'active');
    });
    const handleTap = (event: Record<string, unknown>) => {
      const kind = typeof event.kind === 'string' ? event.kind : '';
      const harnessId = typeof event.harnessId === 'string' ? event.harnessId : '';
      const eventId = typeof event.eventId === 'string' ? event.eventId : '';
      if (!kind || !harnessId || !eventId) return;
      const session = services.session.getSnapshot();
      const decision = services.notifications.resolveTap(
        { kind, harnessId, eventId },
        {
          sameAccount: services.connection.account.getSnapshot().hasSession,
          sessionHarnessId: session?.ref.harnessId ?? null,
          sessionValid: Boolean(session),
          generationValid: Boolean(session),
        },
      );
      if (decision.action === 'chat-sync') {
        if (navigationRef.isReady()) {
          navigationRef.navigate('Chat');
        }
        services.chat.refreshSameSession();
      } else if (navigationRef.isReady()) {
        navigationRef.navigate('AccountDevices', { autoEnter: false });
      }
    };
    const unsubTap = subscribeNativeEvent('XgrassNotificationTap', handleTap);
    const unsubPush = subscribeNativeEvent('XgrassRemotePush', event => {
      void services.notifications.handleRemotePush(event);
    });
    const unsubPushToken = subscribeNativeEvent('XgrassRemotePushToken', event => {
      const token = typeof event.token === 'string' && event.token ? event.token : null;
      services.connection.updatePushToken(token);
    });
    const mod = nativeModuleOrNull();
    void mod?.getPendingNotificationTap?.()
      .then(pending => {
        if (pending) handleTap(pending);
      })
      .catch(() => undefined);
    return () => {
      sub.remove();
      unsubTap();
      unsubPush();
      unsubPushToken();
    };
  }, [services]);

  useEffect(() => {
    if (!services) return undefined;
    return () => {
      services.dispose();
    };
  }, [services]);

  if (bootError) {
    return (
      <View
        style={{
          flex: 1,
          backgroundColor: colors.canvas,
          alignItems: 'center',
          justifyContent: 'center',
          padding: 24,
        }}
      >
        <BrandMark size={44} />
        <View style={{ height: 12 }} />
        <AppText variant="navTitle">{t('appName')}</AppText>
        <View style={{ height: 8 }} />
        <AppText variant="formBody" tone="danger" style={{ textAlign: 'center' }}>
          {bootError}
        </AppText>
      </View>
    );
  }

  if (!services || !loaded) {
    return (
      <View
        style={{
          flex: 1,
          backgroundColor: colors.canvas,
          alignItems: 'center',
          justifyContent: 'center',
        }}
      >
        <BrandMark size={44} />
        <View style={{ height: 12 }} />
        <ActivityIndicator size="small" color={colors.primary} />
      </View>
    );
  }

  return (
    <ServicesProvider services={services}>
      <StatusBar barStyle={dark ? 'light-content' : 'dark-content'} />
      <RootNavigator />
    </ServicesProvider>
  );
}

export default function RootApp() {
  return (
    <GestureHandlerRootView style={{ flex: 1 }}>
      <SafeAreaProvider>
        <AppThemeProvider>
          <AppRootInner />
        </AppThemeProvider>
      </SafeAreaProvider>
    </GestureHandlerRootView>
  );
}
