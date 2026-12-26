import React, { useEffect, useRef, useState } from 'react';
import { View } from 'react-native';
import { WebView } from 'react-native-webview';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useServices } from '../../app/AppContext';
import { PreparedPreview } from '../../core/previewRepository';
import { htmlEscape } from '../../core/markdown';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';

function fileUrl(path: string): string {
  if (/^file:\/\//i.test(path)) return path;
  return `file://${path}`;
}

export function MediaViewer({ prepared }: { prepared: PreparedPreview }) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [mediaPath, setMediaPath] = useState<string | null>(prepared.mediaPath);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(!prepared.mediaPath);
  const webRef = useRef<WebView>(null);
  const isAudio = prepared.kind === 'audio';

  useEffect(() => {
    let alive = true;
    if (prepared.mediaPath) {
      setMediaPath(prepared.mediaPath);
      setLoading(false);
      return;
    }
    services.preview
      .prepareMediaFile(prepared)
      .then(done => {
        if (!alive) return;
        if (!done.mediaPath) {
          setError(t('preview.mediaUnavailable', { reason: t('preview.unsupportedBody') }));
        } else {
          setMediaPath(done.mediaPath);
        }
      })
      .catch(err => {
        if (alive) {
          setError(
            t('preview.mediaUnavailable', {
              reason: err instanceof Error ? err.message : String(err),
            }),
          );
        }
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [prepared, services, t]);

  if (error) {
    return (
      <View style={{ padding: 16 }}>
        <Notice tone="error" message={error} testID="preview.media.error" />
      </View>
    );
  }

  if (loading || !mediaPath) {
    return (
      <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24 }}>
        <AppText variant="formBody" tone="secondary" testID="preview.media.loading">
          {t('preview.mediaDownloading')}
        </AppText>
      </View>
    );
  }

  const src = encodeURI(fileUrl(mediaPath));
  const html = isAudio
    ? `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>html,body{margin:0;height:100%;background:#111;display:flex;align-items:center;justify-content:center}audio{width:90%}</style></head><body><audio id="m" controls preload="metadata" src="${htmlEscape(src)}"></audio></body></html>`
    : `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>html,body{margin:0;height:100%;background:#000}video{width:100%;height:100%;object-fit:contain}</style></head><body><video id="m" controls playsinline preload="metadata" src="${htmlEscape(src)}"></video></body></html>`;

  const enterFullscreen = () => {
    webRef.current?.injectJavaScript(
      `(function(){var v=document.getElementById('m');if(!v)return;if(v.webkitEnterFullscreen){v.webkitEnterFullscreen();}else if(v.requestFullscreen){v.requestFullscreen();}else if(v.webkitRequestFullscreen){v.webkitRequestFullscreen();}})();true;`,
    );
  };
  const exitFullscreen = () => {
    webRef.current?.injectJavaScript(
      `(function(){var v=document.getElementById('m');if(v&&v.webkitExitFullscreen){v.webkitExitFullscreen();}else if(document.exitFullscreen){document.exitFullscreen();}else if(document.webkitExitFullscreen){document.webkitExitFullscreen();}})();true;`,
    );
  };

  return (
    <View style={{ flex: 1 }} testID="preview.mediaViewer">
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          gap: 8,
          paddingHorizontal: 12,
          paddingVertical: 6,
          borderBottomWidth: 1,
          borderBottomColor: colors.border,
        }}
      >
        <AppText variant="caption" tone="secondary" style={{ flex: 1 }} numberOfLines={1}>
          {isAudio ? t('preview.audioTitle') : t('preview.videoTitle')} · {prepared.mime}
        </AppText>
        {!isAudio ? (
          <>
            <Button
              variant="secondary"
              label={t('preview.fullscreen')}
              compact
              onPress={enterFullscreen}
              testID="preview.media.fullscreen"
            />
            <Button
              variant="secondary"
              label={t('preview.exitFullscreen')}
              compact
              onPress={exitFullscreen}
              testID="preview.media.exitFullscreen"
            />
          </>
        ) : null}
      </View>
      <View
        style={{
          flex: 1,
          backgroundColor: '#000000',
          justifyContent: isAudio ? 'center' : 'flex-start',
        }}
      >
        <WebView
          ref={webRef}
          testID="preview.media.webview"
          source={{ html, baseUrl: 'about:blank' }}
          originWhitelist={['file://*', 'about:blank']}
          allowFileAccess
          allowFileAccessFromFileURLs={false}
          allowUniversalAccessFromFileURLs={false}
          javaScriptEnabled
          domStorageEnabled={false}
          sharedCookiesEnabled={false}
          thirdPartyCookiesEnabled={false}
          incognito
          mixedContentMode="never"
          setSupportMultipleWindows={false}
          javaScriptCanOpenWindowsAutomatically={false}
          onShouldStartLoadWithRequest={request =>
            !request.url ||
            request.url === 'about:blank' ||
            request.url.startsWith('file://')
          }
          onError={() => setError(t('preview.playbackUnsupported'))}
          style={{
            flex: isAudio ? 0 : 1,
            height: isAudio ? 96 : undefined,
            width: '100%',
            backgroundColor: '#000000',
          }}
        />
      </View>
      <View style={{ height: Math.max(0, insets.bottom) }} />
    </View>
  );
}

void TopBar;
