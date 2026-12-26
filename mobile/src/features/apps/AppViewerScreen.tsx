import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { View } from 'react-native';
import { WebView } from 'react-native-webview';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useFocusEffect } from '@react-navigation/native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList, navigate } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { AppUrlPolicy } from '../../core/apps';
import {
  TASKS_PATH_PREFIX,
  TASKS_TYPE_ACTIVE,
  validateTasksBridgeMessage,
} from '../../core/tasksBridge';
import { Screen } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { LoadingPane } from '../../design/components/Screen';

type Props = NativeStackScreenProps<RootStackParamList, 'AppViewer'>;

const TASKS_SHIM = `
(function(){
  if (window.top !== window) return;
  if (window.__xgrassTasksShimInstalled) return;
  window.__xgrassTasksShimInstalled = true;
  var bridge = {
    onmessage: null,
    postMessage: function(message) {
      try {
        if (window.top !== window) return;
        window.ReactNativeWebView.postMessage(String(message));
      } catch (e) {}
    }
  };
  try {
    Object.defineProperty(window, 'xgrassTasksNative', {
      value: bridge,
      configurable: false,
      writable: false,
      enumerable: true
    });
  } catch (e) {
    window.xgrassTasksNative = bridge;
  }
  try {
    window.open = function(){ return null; };
    document.addEventListener('click', function(event){
      var el = event.target;
      while (el && el !== document) {
        if (el.tagName === 'A' && (el.hasAttribute('download') || (el.target && el.target !== '_self'))) {
          event.preventDefault();
          return;
        }
        el = el.parentElement;
      }
    }, true);
  } catch (e) {}
})();
true;
`;

function activeInjection(active: boolean): string {
  const message = JSON.stringify({ type: TASKS_TYPE_ACTIVE, active });
  return `(function(){try{var b=window.xgrassTasksNative;if(b&&typeof b.onmessage==='function'){b.onmessage({data:${JSON.stringify(message)}});}}catch(e){}})();true;`;
}

export function AppViewerScreen({ navigation, route }: Props) {
  const { appKey } = route.params;
  const services = useServices();
  const session = useCurrentSession();
  const viewer = useStore(services.apps.viewer);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const webRef = useRef<WebView>(null);
  const currentUrlRef = useRef<string | null>(null);
  const bridgeActiveRef = useRef(true);
  const bridgeReadyRef = useRef(false);
  const bridgeStateRef = useRef({ lastFocusSeq: 0 });
  const openedRef = useRef(false);
  const focusedRef = useRef(true);

  const nodeLabel = session?.ref.label ?? t('common.notConnected');

  useEffect(() => {
    if (!openedRef.current && viewer.kind === 'closed') {
      openedRef.current = true;
      services.apps.openApp(appKey);
    }
  }, [appKey, services, viewer.kind]);

  useFocusEffect(
    useCallback(() => {
      focusedRef.current = true;
      services.apps.setUiVisible(true);
      if (bridgeReadyRef.current && bridgeActiveRef.current !== true) {
        bridgeActiveRef.current = true;
        webRef.current?.injectJavaScript(activeInjection(true));
      }
      return () => {
        focusedRef.current = false;
        services.apps.setUiVisible(false);
        if (bridgeReadyRef.current) {
          bridgeActiveRef.current = false;
          webRef.current?.injectJavaScript(activeInjection(false));
        }
      };
    }, [services]),
  );

  const showing = viewer.kind === 'showing';
  const absoluteUrl = useMemo(() => {
    if (!showing) return null;
    return `${viewer.origin.replace(/\/+$/, '')}${viewer.entry.relativeUrl}`;
  }, [showing, viewer]);

  useEffect(() => {
    if (showing) {
      currentUrlRef.current = absoluteUrl;
      bridgeReadyRef.current = false;
      bridgeActiveRef.current = focusedRef.current;
      bridgeStateRef.current = { lastFocusSeq: 0 };
    }
  }, [showing, absoluteUrl, viewer.kind === 'showing' ? (viewer as any).openId : null]);

  const closeTo = (destination: 'back' | 'chat') => {
    services.apps.closeView();
    if (destination === 'chat') {
      // Chat is the root screen; pop back to it.
      const nav: any = navigation;
      if (typeof nav.popToTop === 'function') nav.popToTop();
      else navigate('Chat');
    } else {
      navigation.goBack();
    }
  };

  const retry = () => {
    if (viewer.kind === 'failed') services.apps.retryFailed();
    else services.apps.openApp(appKey);
  };

  const onBridgeMessage = (raw: string, sourceOrigin: string) => {
    if (viewer.kind !== 'showing') return;
    if (!viewer.registerTasksBridge) return;
    const decision = validateTasksBridgeMessage(
      raw,
      {
        expectedOrigin: viewer.origin,
        documentUrl: currentUrlRef.current,
        isMainFrame: true,
        sourceOrigin,
        expectedAppKey: viewer.appKey,
        builtin: viewer.builtin,
        active: focusedRef.current && bridgeActiveRef.current,
        ready: bridgeReadyRef.current,
        generation: viewer.generation,
        openId: viewer.openId,
        pathPrefix: TASKS_PATH_PREFIX,
      },
      bridgeStateRef.current,
    );
    if (decision.kind === 'ready') {
      bridgeReadyRef.current = true;
      webRef.current?.injectJavaScript(activeInjection(focusedRef.current));
      return;
    }
    if (decision.kind === 'open-task') {
      bridgeActiveRef.current = false;
      webRef.current?.injectJavaScript(activeInjection(false));
      navigate('Task', { taskId: decision.taskId, focusSeq: decision.focusSeq });
    }
  };

  const title =
    viewer.kind === 'showing' || viewer.kind === 'opening' || viewer.kind === 'failed'
      ? `${viewer.appName || appKey} · ${nodeLabel}`
      : `${appKey} · ${nodeLabel}`;

  return (
    <Screen testID="appViewer.screen">
      <TopBar
        title={title}
        onBack={() => closeTo('back')}
        actions={[
          {
            icon: 'refresh',
            label: t('apps.refresh'),
            onPress: () => {
              if (viewer.kind === 'failed') services.apps.retryFailed();
              else services.apps.refreshActiveApp();
            },
            testID: 'appViewer.refresh',
          },
          {
            icon: 'close',
            label: t('apps.closeView'),
            onPress: () => closeTo('chat'),
            testID: 'appViewer.close',
          },
        ]}
        testID="appViewer.topbar"
      />
      <Hairline />

      {viewer.kind === 'closed' ? (
        <LoadingPane label={t('apps.opening')} testID="appViewer.opening" />
      ) : null}

      {viewer.kind === 'opening' || viewer.kind === 'closing' ? (
        <View
          style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24 }}
          testID={viewer.kind === 'opening' ? 'appViewer.opening' : 'appViewer.closing'}
        >
          <Icon name="apps" size={36} color={colors.primary} />
          <View style={{ height: 12 }} />
          <AppText variant="navTitle" style={{ textAlign: 'center' }}>
            {viewer.kind === 'opening' ? t('apps.opening') : t('apps.viewerCleaning')}
          </AppText>
          <View style={{ height: 16 }} />
          {viewer.kind === 'opening' ? (
            <Button
              variant="secondary"
              label={t('apps.openingCancel')}
              onPress={() => closeTo('back')}
              testID="appViewer.cancel"
            />
          ) : null}
        </View>
      ) : null}

      {viewer.kind === 'failed' ? (
        <View
          style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24 }}
          testID="appViewer.failed"
        >
          <Icon name="alert" size={32} color={colors.danger} />
          <View style={{ height: 12 }} />
          <AppText variant="navTitle" style={{ textAlign: 'center' }}>
            {/certificate|ssl|证书/i.test(viewer.message)
              ? t('apps.certificateFailed')
              : t('apps.openFailed', { reason: viewer.message })}
          </AppText>
          <View style={{ height: 16 }} />
          <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', justifyContent: 'center' }}>
            <Button
              variant="secondary"
              label={t('apps.backToCenter')}
              onPress={() => {
                services.apps.closeView();
                const nav: any = navigation;
                if (typeof nav.popTo === 'function') {
                  try {
                    nav.popTo('Apps');
                    return;
                  } catch {
                    // fall through
                  }
                }
                navigation.goBack();
              }}
              testID="appViewer.backToCenter"
            />
            <Button
              label={t('apps.retry')}
              onPress={retry}
              testID="appViewer.retry"
            />
          </View>
        </View>
      ) : null}

      {viewer.kind === 'showing' && absoluteUrl ? (
        <View style={{ flex: 1 }} testID="appViewer.webviewContainer">
          <WebView
            ref={webRef}
            testID="appViewer.webview"
            source={{ uri: absoluteUrl }}
            originWhitelist={[`${viewer.origin.replace(/\/+$/, '')}`]}
            onLoadStart={event => {
              if (event.nativeEvent.url) currentUrlRef.current = event.nativeEvent.url;
            }}
            onNavigationStateChange={navState => {
              currentUrlRef.current = navState.url;
            }}
            onShouldStartLoadWithRequest={request => {
              if (!request.url || request.url === 'about:blank') return true;
              if (request.url === absoluteUrl) return true;
              return AppUrlPolicy.isAllowedAbsoluteUrl(
                request.url,
                viewer.origin,
                viewer.entry.pathPrefix,
              );
            }}
            injectedJavaScriptBeforeContentLoaded={
              viewer.registerTasksBridge ? TASKS_SHIM : 'true;'
            }
            injectedJavaScriptBeforeContentLoadedForMainFrameOnly
            injectedJavaScriptForMainFrameOnly
            injectedJavaScript={
              viewer.registerTasksBridge
                ? `
                (function(){
                  try {
                    window.open=function(){return null;};
                    document.addEventListener('click', function(event){
                      var el=event.target;
                      while(el && el!==document){
                        if(el.tagName==='A' && (el.hasAttribute('download') || (el.target && el.target!=='_self'))){event.preventDefault();return;}
                        el=el.parentElement;
                      }
                    }, true);
                    window.confirm=function(){return false;};
                    window.alert=function(){};
                    window.prompt=function(){return null;};
                  } catch(e){}
                })();true;
                `
                : `
                (function(){
                  try {
                    window.open=function(){return null;};
                    window.alert=function(){};
                    window.confirm=function(){return false;};
                    window.prompt=function(){return null;};
                    document.addEventListener('click', function(event){
                      var el=event.target;
                      while(el && el!==document){
                        if(el.tagName==='A' && (el.hasAttribute('download') || (el.target && el.target!=='_self'))){event.preventDefault();return;}
                        el=el.parentElement;
                      }
                    }, true);
                  } catch(e){}
                })();true;
                `
            }
            onMessage={event => {
              // Android react-native-webview forwards WebMessageListener's
              // verified source origin as nativeEvent.url. On iOS/fallback the
              // document URL check below still enforces the allowed app path.
              const native = event.nativeEvent as { data?: string; url?: string };
              const rawUrl = typeof native.url === 'string' ? native.url : '';
              const sourceOrigin = /^https?:\/\//i.test(rawUrl) ? rawUrl : viewer.origin;
              onBridgeMessage(native.data ?? '', sourceOrigin);
            }}
            onError={event => {
              const message = event.nativeEvent.description || t('common.networkError');
              if (/ssl|certificate|ERR_CERT/i.test(message)) {
                services.apps.onWebSslError(viewer.openId);
              } else {
                services.apps.onWebLoadFailed(viewer.openId, message);
              }
            }}
            onHttpError={event => {
              const status = event.nativeEvent.statusCode;
              if (status >= 400) {
                services.apps.onWebLoadFailed(
                  viewer.openId,
                  `HTTP ${status}`,
                );
              }
            }}
            javaScriptEnabled
            domStorageEnabled
            sharedCookiesEnabled
            thirdPartyCookiesEnabled={false}
            incognito={false}
            allowFileAccess={false}
            allowFileAccessFromFileURLs={false}
            allowUniversalAccessFromFileURLs={false}
            mixedContentMode="never"
            javaScriptCanOpenWindowsAutomatically={false}
            setSupportMultipleWindows={false}
            pullToRefreshEnabled={false}
            allowsLinkPreview={false}
            mediaPlaybackRequiresUserAction
            style={{ flex: 1, backgroundColor: colors.canvas }}
          />
          <View style={{ height: Math.max(0, insets.bottom) }} />
        </View>
      ) : null}

      {viewer.kind === 'showing' && !viewer.registerTasksBridge ? (
        <View style={{ height: 0 }} />
      ) : null}
    </Screen>
  );
}

export { useMemo };
