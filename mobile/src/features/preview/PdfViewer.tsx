import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Image, ScrollView, TextInput, View, useWindowDimensions } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useServices } from '../../app/AppContext';
import { PreparedPreview } from '../../core/previewRepository';
import { nativeModuleOrNull } from '../../platform/nativeBridge';
import { Screen, LoadingPane, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice, Sheet, SkeletonBlock } from '../../design/components/Feedback';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';

export function PdfViewer({ prepared }: { prepared: PreparedPreview }) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const [dims, setDims] = useState<Array<{ width: number; height: number }>>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [currentPage, setCurrentPage] = useState(1);
  const [rendered, setRendered] = useState<Record<number, string>>({});
  const [tocOpen, setTocOpen] = useState(false);
  const [jumpOpen, setJumpOpen] = useState(false);
  const [jumpText, setJumpText] = useState('');
  const [jumpError, setJumpError] = useState<string | null>(null);
  const scrollRef = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const pageOffsets = useRef<number[]>([]);
  const renderSeq = useRef(0);

  const baseWidth = Math.max(240, Math.min(window.width - 32, 760));
  const pageWidth = Math.round(baseWidth * zoom);

  useEffect(() => {
    let alive = true;
    (async () => {
      setLoading(true);
      setError(null);
      try {
        const path = await services.preview.exportToCache(prepared);
        if (!path) throw new Error('cache_unavailable');
        const mod = nativeModuleOrNull();
        if (!mod?.pdfPageInfo || !mod.pdfRenderPage) throw new Error('pdf_native_unavailable');
        const info = await mod.pdfPageInfo(path);
        if (!alive) return;
        const rawPages = Array.isArray(info.pages) ? info.pages : [];
        const pages = rawPages
          .filter((p): p is Record<string, unknown> => Boolean(p) && typeof p === 'object')
          .slice(0, 300)
          .map(p => ({
            width: typeof p.width === 'number' && p.width > 0 ? p.width : 612,
            height: typeof p.height === 'number' && p.height > 0 ? p.height : 792,
          }));
        if (!pages.length) throw new Error('empty_pdf');
        setDims(pages);
        setCurrentPage(1);
      } catch (err) {
        if (!alive) return;
        const message = err instanceof Error ? err.message : String(err);
        setError(
          /encrypt|password/i.test(message)
            ? 'encrypted'
            : /empty_pdf/i.test(message)
              ? 'empty'
              : 'corrupt',
        );
      } finally {
        if (alive) setLoading(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, [prepared, services]);

  const pageHeights = useMemo(
    () =>
      dims.map(dim =>
        Math.round((pageWidth * dim.height) / Math.max(1, dim.width)),
      ),
    [dims, pageWidth],
  );
  const pageOffsetsDerived = useMemo(() => {
    const offsets: number[] = [];
    let y = 0;
    for (const height of pageHeights) {
      offsets.push(y);
      y += height + 12;
    }
    return offsets;
  }, [pageHeights]);
  pageOffsets.current = pageOffsetsDerived;

  const renderWindow = useCallback(
    async (page: number) => {
      const seq = ++renderSeq.current;
      const mod = nativeModuleOrNull();
      if (!mod?.pdfRenderPage) return;
      const path = await services.preview.exportToCache(prepared);
      if (!path) return;
      const targets: number[] = [];
      for (let p = Math.max(1, page - 1); p <= Math.min(dims.length, page + 1); p++) {
        targets.push(p);
      }
      for (const target of targets) {
        if (rendered[target]) continue;
        try {
          const base64 = await mod.pdfRenderPage(path, target - 1, pageWidth);
          if (seq !== renderSeq.current) return;
          setRendered(prev => {
            const next = { ...prev, [target]: `data:image/png;base64,${base64}` };
            const keys = Object.keys(next)
              .map(Number)
              .sort((a, b) => a - b);
            while (keys.length > 9) {
              const drop = keys.shift();
              if (drop != null) delete next[drop];
            }
            return next;
          });
        } catch {
          if (seq === renderSeq.current) {
            setError('corrupt');
          }
          return;
        }
      }
    },
    [dims.length, pageWidth, prepared, rendered, services],
  );

  useEffect(() => {
    if (!dims.length) return;
    setRendered({});
    void renderWindow(currentPage);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dims.length, pageWidth]);

  useEffect(() => {
    if (!dims.length) return;
    void renderWindow(currentPage);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentPage]);

  const jumpTo = useCallback(
    (page: number) => {
      const target = Math.max(1, Math.min(dims.length, page));
      const y = pageOffsets.current[target - 1] ?? 0;
      setCurrentPage(target);
      scrollRef.current?.scrollTo({ y, animated: false });
    },
    [dims.length],
  );

  if (loading) {
    return <LoadingPane label={t('preview.loading')} testID="preview.pdf.loading" />;
  }
  if (error) {
    const key =
      error === 'encrypted'
        ? 'preview.encryptedPdf'
        : error === 'empty'
          ? 'preview.emptyPdf'
          : error === 'pdf_native_unavailable'
            ? 'common.unsupported'
            : 'preview.corrupt';
    return (
      <EmptyState
        title={t(key)}
        body={t('preview.unsupportedBody')}
        testID="preview.pdf.error"
      />
    );
  }

  return (
    <View style={{ flex: 1 }} testID="preview.pdfViewer">
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          paddingHorizontal: 12,
          minHeight: 44,
          gap: 8,
          borderBottomWidth: 1,
          borderBottomColor: colors.border,
        }}
      >
        <Button
          variant="secondary"
          label={t('preview.toc')}
          compact
          onPress={() => setTocOpen(true)}
          testID="preview.pdf.toc"
        />
        <AppText variant="caption" tone="secondary" style={{ flex: 1, textAlign: 'center' }} testID="preview.pdf.page">
          {t('preview.page', { page: currentPage, total: dims.length })}
        </AppText>
        <Button
          variant="secondary"
          label={t('preview.jumpPage')}
          compact
          onPress={() => {
            setJumpText(String(currentPage));
            setJumpError(null);
            setJumpOpen(true);
          }}
          testID="preview.pdf.jump"
        />
      </View>
      <ScrollView
        ref={scrollRef}
        style={{ flex: 1, backgroundColor: colors.surfaceStrong }}
        contentContainerStyle={{ alignItems: 'center', paddingVertical: 12 }}
        onScroll={event => {
          const y = event.nativeEvent.contentOffset.y + 40;
          const offsets = pageOffsets.current;
          let page = 1;
          for (let i = 0; i < offsets.length; i++) {
            if (offsets[i] <= y) page = i + 1;
            else break;
          }
          if (page !== currentPage) setCurrentPage(page);
        }}
        scrollEventThrottle={90}
      >
        {pageHeights.map((height, index) => {
          const page = index + 1;
          const uri = rendered[page];
          return (
            <View
              key={page}
              style={{
                width: pageWidth,
                height,
                marginBottom: 12,
                backgroundColor: '#FFFFFF',
                justifyContent: 'center',
                alignItems: 'center',
              }}
            >
              {uri ? (
                <Image
                  source={{ uri }}
                  style={{ width: pageWidth, height }}
                  resizeMode="contain"
                  accessibilityLabel={t('preview.page', { page, total: dims.length })}
                />
              ) : (
                <SkeletonBlock width="90%" height={Math.min(height - 40, 60)} />
              )}
            </View>
          );
        })}
        <View style={{ height: insets.bottom }} />
      </ScrollView>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'center',
          gap: 8,
          paddingVertical: 8,
          paddingBottom: Math.max(8, insets.bottom + 4),
          borderTopWidth: 1,
          borderTopColor: colors.border,
        }}
      >
        <Button
          variant="secondary"
          label={t('preview.zoomOut')}
          compact
          disabled={zoom <= 0.6}
          onPress={() => setZoom(z => Math.max(0.5, Math.round((z - 0.25) * 100) / 100))}
          testID="preview.pdf.zoomOut"
        />
        <AppText variant="caption" tone="secondary">
          {Math.round(zoom * 100)}%
        </AppText>
        <Button
          variant="secondary"
          label={t('preview.zoomIn')}
          compact
          disabled={zoom >= 2}
          onPress={() => setZoom(z => Math.min(2.5, Math.round((z + 0.25) * 100) / 100))}
          testID="preview.pdf.zoomIn"
        />
      </View>
      <Sheet
        visible={tocOpen}
        onClose={() => setTocOpen(false)}
        title={dims.length ? t('preview.toc') : t('preview.noToc')}
        testID="preview.pdf.tocSheet"
      >
        {dims.length === 0 ? (
          <View style={{ padding: 16 }}>
            <Notice tone="info" message={t('preview.noToc')} />
          </View>
        ) : (
          dims.map((_, index) => (
            <Button
              key={index}
              variant={currentPage === index + 1 ? 'secondary' : 'ghost'}
              label={String(index + 1)}
              onPress={() => {
                jumpTo(index + 1);
                setTocOpen(false);
              }}
              testID={`preview.pdf.toc.${index + 1}`}
            />
          ))
        )}
      </Sheet>
      <Sheet
        visible={jumpOpen}
        onClose={() => setJumpOpen(false)}
        title={t('preview.jumpTitle')}
        testID="preview.pdf.jumpSheet"
        footer={
          <>
            <Button
              variant="secondary"
              label={t('action.cancel')}
              onPress={() => setJumpOpen(false)}
              testID="preview.pdf.jump.cancel"
            />
            <Button
              label={t('preview.jumpConfirm')}
              onPress={() => {
                const page = Number(jumpText.trim());
                if (!Number.isInteger(page) || page < 1 || page > dims.length) {
                  setJumpError(t('preview.jumpInvalid'));
                  return;
                }
                setJumpOpen(false);
                jumpTo(page);
              }}
              testID="preview.pdf.jump.confirm"
            />
          </>
        }
      >
        <View style={{ paddingHorizontal: 16 }}>
          <TextInput
            accessibilityLabel={t('preview.jumpTitle')}
            value={jumpText}
            onChangeText={text => {
              setJumpText(text.replace(/[^\d]/g, ''));
              setJumpError(null);
            }}
            keyboardType="number-pad"
            placeholder={t('preview.jumpPlaceholder')}
            placeholderTextColor={colors.tertiary}
            style={{
              minHeight: 48,
              borderRadius: 12,
              borderWidth: 1.5,
              borderColor: jumpError ? colors.danger : colors.border,
              backgroundColor: colors.inputBg,
              paddingHorizontal: 12,
              color: colors.text,
            }}
            testID="preview.pdf.jumpInput"
          />
          {jumpError ? (
            <AppText variant="caption" tone="danger" style={{ marginTop: 4 }}>
              {jumpError}
            </AppText>
          ) : null}
        </View>
      </Sheet>
    </View>
  );
}
