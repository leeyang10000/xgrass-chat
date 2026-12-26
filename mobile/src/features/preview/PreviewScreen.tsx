import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Image,
  ScrollView,
  View,
} from 'react-native';
import { WebView } from 'react-native-webview';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { HarnessError } from '../../core/errors';
import {
  PreparedPreview,
} from '../../core/previewRepository';
import { PreviewSource } from '../../core/models';
import {
  MAX_TEXT_PREVIEW_CHARS,
  extensionOf,
  humanFileSize,
  mimeForExtension,
} from '../../core/previewKind';
import { buildSandboxDocument } from '../../core/previewSandbox';
import {
  isMarkdown,
} from '../../core/previewKind';
import { stripFrontmatter } from '../../core/markdown';
import { Screen, LoadingPane, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice, Sheet } from '../../design/components/Feedback';
import { SegmentedChoice } from '../../design/components/Field';
import { ActionRow } from '../../design/components/SettingRow';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { MarkdownView } from '../chat/MarkdownView';
import { ImageViewer } from './ImageViewer';
import { MediaViewer } from './MediaViewer';
import { PdfViewer } from './PdfViewer';
import { DocxView, PptxView, XlsxView } from './OfficeViews';
import { platformShareFile } from '../../platform/nativeBridge';

type Props = NativeStackScreenProps<RootStackParamList, 'Preview'>;

function previewErrorKey(error: unknown): string {
  if (error instanceof HarnessError) {
    if (error.status === 403) return 'preview.forbidden';
    if (error.status === 404) return 'preview.notFound';
    if (error.code === 'too_large') return 'preview.tooLarge';
    if (error.code === 'corrupt' || error.code === 'invalid_archive') return 'preview.corrupt';
    if (error.code === 'encrypted_archive') return 'preview.archiveEncrypted';
    if (error.network || error.code === 'network_error') return 'preview.networkError';
    if (/25 MiB|external/i.test(error.message)) return 'preview.externalImageLimit';
    return error.message && error.message.startsWith('preview.') ? error.message : 'preview.corrupt';
  }
  return 'preview.corrupt';
}

export function PreviewScreen({ navigation, route }: Props) {
  const { sourceId } = route.params;
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [source, setSource] = useState<PreviewSource | null>(() =>
    services.preview.registry.get(sourceId),
  );
  const [prepared, setPrepared] = useState<PreparedPreview | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const seq = useRef(0);

  useEffect(() => {
    const found = services.preview.registry.get(sourceId);
    setSource(found);
    if (!found) {
      setLoading(false);
      return;
    }
    const current = ++seq.current;
    setLoading(true);
    setError(null);
    setPrepared(null);
    services.preview
      .prepare(found)
      .then(result => {
        if (seq.current !== current) return;
        setPrepared(result);
      })
      .catch(err => {
        if (seq.current !== current) return;
        setError(err);
      })
      .finally(() => {
        if (seq.current === current) setLoading(false);
      });
    return () => {
      seq.current += 1;
    };
  }, [services, sourceId]);

  const exportable = Boolean(
    prepared && (prepared.bytes || prepared.cachePath || prepared.sourcePath),
  );

  const sharePrepared = useCallback(async () => {
    if (!prepared || actionBusy) return;
    setActionBusy(true);
    setNotice(null);
    setMenuOpen(false);
    try {
      const path = await services.preview.exportToCache(prepared);
      if (!path) {
        setNotice(t('preview.exportUnavailable'));
        return;
      }
      await platformShareFile(
        path,
        prepared.mime || mimeForExtension(prepared.displayName) || 'application/octet-stream',
        prepared.displayName,
      );
      setNotice(t('preview.saved'));
    } catch (err) {
      setNotice(err instanceof Error ? err.message : t('preview.exportUnavailable'));
    } finally {
      setActionBusy(false);
    }
  }, [actionBusy, prepared, services, t]);

  const displayName = source?.displayName || prepared?.displayName || t('preview.title');

  if (loading) {
    return (
      <Screen testID="preview.loading">
        <TopBar title={displayName} onBack={() => navigation.goBack()} testID="preview.topbar" />
        <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center', padding: 24 }}>
          <LoadingPane label={t('preview.loading')} delay={120} />
          <Button
            variant="secondary"
            label={t('preview.cancel')}
            onPress={() => navigation.goBack()}
            testID="preview.cancel"
          />
        </View>
      </Screen>
    );
  }

  if (!source || error || !prepared) {
    const key = !source ? 'preview.notFound' : previewErrorKey(error);
    return (
      <Screen testID="preview.error">
        <TopBar title={displayName} onBack={() => navigation.goBack()} testID="preview.topbar" />
        <EmptyState
          title={t(key)}
          body={t('preview.unsupportedBody')}
          testID="preview.errorState"
          action={
            <>
              <Button
                variant="secondary"
                label={t('action.back')}
                onPress={() => navigation.goBack()}
                testID="preview.error.back"
              />
              {source ? (
                <Button
                  label={t('action.retry')}
                  onPress={() => {
                    setPrepared(null);
                    setError(null);
                    setLoading(true);
                    const current = ++seq.current;
                    services.preview
                      .prepare(source)
                      .then(result => {
                        if (seq.current === current) setPrepared(result);
                      })
                      .catch(err => {
                        if (seq.current === current) setError(err);
                      })
                      .finally(() => {
                        if (seq.current === current) setLoading(false);
                      });
                  }}
                  testID="preview.error.retry"
                />
              ) : null}
            </>
          }
        />
      </Screen>
    );
  }

  const commonHeader = (
    <TopBar
      title={prepared.displayName}
      onBack={() => navigation.goBack()}
      right={
        exportable ? (
          <Button
            variant="ghost"
            label={t('action.more')}
            compact
            onPress={() => setMenuOpen(true)}
            disabled={actionBusy}
            testID="preview.more"
          />
        ) : null
      }
      testID="preview.topbar"
    />
  );

  const noticeBanner = notice ? (
    <View style={{ paddingHorizontal: 12, paddingTop: 6 }}>
      <Notice
        tone="info"
        message={notice}
        actionLabel={t('action.dismiss')}
        onAction={() => setNotice(null)}
        testID="preview.notice"
      />
    </View>
  ) : null;

  return (
    <Screen testID="preview.screen">
      {commonHeader}
      {noticeBanner}
      <View style={{ flex: 1 }}>
        {prepared.kind === 'image' ? (
          <ImageViewer
            uri={
              services.preview.dataUri(prepared) ||
              (prepared.cachePath
                ? prepared.cachePath.startsWith('file://')
                  ? prepared.cachePath
                  : `file://${prepared.cachePath}`
                : '')
            }
            accessibilityLabel={prepared.displayName}
          />
        ) : prepared.kind === 'audio' || prepared.kind === 'video' ? (
          <MediaViewer prepared={prepared} />
        ) : prepared.kind === 'pdf' ? (
          <PdfViewer prepared={prepared} />
        ) : prepared.kind === 'docx' && prepared.bytes ? (
          <DocxView bytes={prepared.bytes} />
        ) : prepared.kind === 'xlsx' && prepared.bytes ? (
          <XlsxView bytes={prepared.bytes} />
        ) : prepared.kind === 'pptx' && prepared.bytes ? (
          <PptxView bytes={prepared.bytes} />
        ) : prepared.kind === 'archive' ? (
          <ArchiveView prepared={prepared} />
        ) : prepared.kind === 'text' ||
          prepared.kind === 'markdown' ||
          prepared.kind === 'html' ||
          prepared.kind === 'svg' ? (
          <TextViewer prepared={prepared} />
        ) : (
          <UnsupportedView prepared={prepared} onExport={exportable ? () => setMenuOpen(true) : undefined} />
        )}
      </View>
      <Sheet
        visible={menuOpen}
        onClose={() => setMenuOpen(false)}
        title={prepared.displayName}
        testID="preview.moreSheet"
      >
        {exportable ? (
          <>
            <ActionRow
              icon="download"
              label={t('preview.saveAs')}
              onPress={() => void sharePrepared()}
              testID="preview.saveAs"
            />
            <ActionRow
              icon="share"
              label={t('preview.openWith')}
              onPress={() => void sharePrepared()}
              testID="preview.openWith"
            />
          </>
        ) : (
          <View style={{ padding: 16 }}>
            <AppText variant="caption" tone="tertiary">
              {t('preview.exportUnavailable')}
            </AppText>
          </View>
        )}
      </Sheet>
      <View style={{ height: Math.max(0, insets.bottom) }} />
    </Screen>
  );
}

function TextViewer({ prepared }: { prepared: PreparedPreview }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const text = prepared.text ?? '';
  const isMarkdownFile = prepared.kind === 'markdown' || isMarkdown(prepared.displayName);
  const canToggle =
    prepared.kind === 'markdown' ||
    prepared.kind === 'html' ||
    prepared.kind === 'svg' ||
    isMarkdownFile;
  const [mode, setMode] = useState<'preview' | 'source'>(canToggle ? 'preview' : 'source');

  if (!canToggle) {
    return (
      <ScrollView
        contentContainerStyle={{
          paddingHorizontal: 16,
          paddingTop: 12,
          paddingBottom: insets.bottom + 24,
          width: '100%',
          maxWidth: 720,
          alignSelf: 'center',
        }}
        testID="preview.textViewer"
      >
        {prepared.truncatedText ? (
          <View style={{ marginBottom: 8 }}>
            <Notice tone="info" message={t('preview.truncatedChars')} testID="preview.truncated" />
          </View>
        ) : null}
        <AppText variant="code" mono selectable testID="preview.textContent">
          {text.slice(0, MAX_TEXT_PREVIEW_CHARS)}
        </AppText>
      </ScrollView>
    );
  }

  const sandboxDoc =
    mode === 'preview' && (prepared.kind === 'html' || prepared.kind === 'svg')
      ? buildSandboxDocument(text, prepared.kind === 'svg' ? 'svg' : 'html', {
          allowHtmlScripts: false,
        })
      : null;
  const markdownPreview =
    mode === 'preview' && prepared.kind !== 'html' && prepared.kind !== 'svg'
      ? stripFrontmatter(text)
      : null;

  return (
    <View style={{ flex: 1 }} testID="preview.textViewer">
      <View
        style={{
          paddingHorizontal: 16,
          paddingVertical: 8,
          borderBottomWidth: 1,
          borderBottomColor: colors.border,
        }}
      >
        <SegmentedChoice
          testID="preview.text.mode"
          value={mode}
          onChange={next => setMode(next)}
          options={[
            { value: 'preview', label: t('preview.previewTab') },
            { value: 'source', label: t('preview.sourceTab') },
          ]}
        />
      </View>
      {mode === 'source' ? (
        <ScrollView
          contentContainerStyle={{
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: insets.bottom + 24,
            width: '100%',
            maxWidth: 720,
            alignSelf: 'center',
          }}
          testID="preview.sourceView"
        >
          {text.length > MAX_TEXT_PREVIEW_CHARS ? (
            <View style={{ marginBottom: 8 }}>
              <Notice tone="info" message={t('preview.truncatedChars')} testID="preview.truncated" />
            </View>
          ) : null}
          <AppText variant="code" mono selectable testID="preview.sourceContent">
            {text.slice(0, MAX_TEXT_PREVIEW_CHARS)}
          </AppText>
        </ScrollView>
      ) : sandboxDoc ? (
        <WebView
          testID="preview.sandboxWebView"
          source={{ html: sandboxDoc.html, baseUrl: 'about:blank' }}
          originWhitelist={['about:blank', 'data:*']}
          javaScriptEnabled={false}
          domStorageEnabled={false}
          sharedCookiesEnabled={false}
          thirdPartyCookiesEnabled={false}
          incognito
          allowFileAccess={false}
          allowFileAccessFromFileURLs={false}
          allowUniversalAccessFromFileURLs={false}
          mixedContentMode="never"
          setSupportMultipleWindows={false}
          javaScriptCanOpenWindowsAutomatically={false}
          onShouldStartLoadWithRequest={request =>
            !request.url ||
            request.url === 'about:blank' ||
            request.url.startsWith('data:')
          }
          style={{ flex: 1, backgroundColor: colors.canvas }}
        />
      ) : (
        <ScrollView
          contentContainerStyle={{
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: insets.bottom + 24,
            width: '100%',
            maxWidth: 720,
            alignSelf: 'center',
          }}
          testID="preview.markdownView"
        >
          {text.length >= MAX_TEXT_PREVIEW_CHARS || prepared.truncatedText ? (
            <View style={{ marginBottom: 8 }}>
              <Notice tone="info" message={t('preview.truncatedChars')} testID="preview.truncated" />
            </View>
          ) : null}
          <MarkdownView
            text={markdownPreview ?? text}
            entryId={`preview:${prepared.id}`}
            defaultCodeCollapsed={false}
          />
        </ScrollView>
      )}
    </View>
  );
}

function ArchiveView({ prepared }: { prepared: PreparedPreview }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const archive = prepared.archive;
  if (!archive) {
    return (
      <EmptyState
        title={t('preview.corrupt')}
        body={t('preview.unsupportedBody')}
        testID="preview.archive.error"
      />
    );
  }
  const errorTitle = (() => {
    if (!archive.error) return null;
    if (archive.error === 'encrypted') return t('preview.archiveEncrypted');
    if (archive.error === 'empty' || archive.error === 'corrupt') return t('preview.archiveCorrupt');
    if (archive.error === 'unsupported') return t('preview.archiveSplit');
    return t('preview.archiveCorrupt');
  })();
  if (errorTitle) {
    return (
      <EmptyState
        title={errorTitle}
        body={t('preview.archiveReadOnly')}
        testID="preview.archive.error"
      />
    );
  }
  const hasUnsafe = archive.entries.some(entry => entry.unsafe);
  return (
    <ScrollView
      testID="preview.archiveViewer"
      contentContainerStyle={{
        paddingBottom: insets.bottom + 24,
        width: '100%',
        maxWidth: 720,
        alignSelf: 'center',
      }}
    >
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          gap: 8,
          paddingHorizontal: 16,
          paddingTop: 12,
          paddingBottom: 8,
        }}
      >
        <Icon name="archive" size={22} color={colors.secondary} />
        <AppText variant="formBody" weight="600" style={{ flex: 1 }}>
          {prepared.displayName}
        </AppText>
        <AppText variant="caption" tone="secondary">
          {t('preview.archiveReadOnly')}
        </AppText>
      </View>
      {archive.encrypted || hasUnsafe || archive.truncated ? (
        <View style={{ paddingHorizontal: 16, gap: 6, marginBottom: 8 }}>
          {archive.encrypted ? (
            <Notice tone="warning" message={t('preview.archiveEncrypted')} />
          ) : null}
          {hasUnsafe ? (
            <Notice
              tone="warning"
              message={t('preview.archiveUnsafe')}
              testID="preview.archive.unsafe"
            />
          ) : null}
          {archive.truncated ? (
            <Notice tone="info" message={t('preview.archiveTruncated')} />
          ) : null}
        </View>
      ) : null}
      {archive.entries.length === 0 ? (
        <EmptyState
          title={t('preview.emptyFile')}
          body={t('preview.unsupportedBody')}
          testID="preview.archive.empty"
        />
      ) : (
        <View
          style={{
            marginHorizontal: 16,
            borderRadius: 16,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            overflow: 'hidden',
          }}
        >
          {archive.entries.slice(0, 2048).map((entry, index) => (
            <View key={`${entry.name}-${index}`}>
              <View
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  minHeight: 48,
                  paddingHorizontal: 14,
                  paddingVertical: 6,
                  gap: 10,
                }}
                testID={`preview.archive.row.${index}`}
              >
                <Icon
                  name={entry.directory ? 'folder' : 'file'}
                  size={18}
                  color={entry.unsafe ? colors.warning : colors.secondary}
                />
                <AppText
                  variant="formBody"
                  numberOfLines={1}
                  style={{ flex: 1 }}
                >
                  {entry.name}
                </AppText>
                {entry.unsafe ? (
                  <AppText variant="caption" tone="warning">
                    !
                  </AppText>
                ) : null}
                {!entry.directory ? (
                  <AppText variant="caption" tone="secondary">
                    {humanFileSize(entry.size)}
                  </AppText>
                ) : null}
              </View>
              {index < Math.min(archive.entries.length, 2048) - 1 ? <Hairline inset={14} /> : null}
            </View>
          ))}
        </View>
      )}
    </ScrollView>
  );
}

function UnsupportedView({
  prepared,
  onExport,
}: {
  prepared: PreparedPreview;
  onExport?: () => void;
}) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const ext = extensionOf(prepared.displayName);
  return (
    <ScrollView
      contentContainerStyle={{
        flexGrow: 1,
        alignItems: 'center',
        justifyContent: 'center',
        padding: 24,
        paddingBottom: insets.bottom + 24,
      }}
      testID="preview.unsupported"
    >
      <Icon name="file" size={48} color={colors.secondary} />
      <View style={{ height: 12 }} />
      <AppText variant="navTitle" style={{ textAlign: 'center' }}>
        {prepared.displayName}
      </AppText>
      <View style={{ height: 6 }} />
      <AppText variant="caption" tone="secondary">
        {ext ? ext.toUpperCase() : t('common.unknown')}
        {prepared.size ? ` · ${humanFileSize(prepared.size)}` : ''}
      </AppText>
      <View style={{ height: 12 }} />
      <AppText variant="formBody" tone="secondary" style={{ textAlign: 'center' }}>
        {t('preview.unsupportedBody')}
      </AppText>
      {onExport ? (
        <View style={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', justifyContent: 'center', marginTop: 16 }}>
          <Button
            label={t('preview.saveAs')}
            icon="download"
            onPress={onExport}
            testID="preview.unsupported.save"
          />
          <Button
            variant="secondary"
            label={t('preview.openWith')}
            icon="share"
            onPress={onExport}
            testID="preview.unsupported.open"
          />
        </View>
      ) : null}
    </ScrollView>
  );
}

void Image;
void useMemo;
