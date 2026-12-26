import React, { useMemo, useState } from 'react';
import { Image, ScrollView, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import {
  columnLabel,
  parseDocx,
  parsePptx,
  parseXlsx,
} from '../../core/office';
import { MAX_XLSX_COLS, MAX_XLSX_ROWS } from '../../core/previewKind';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { EmptyState } from '../../design/components/Screen';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { humanFileSize } from '../../core/previewKind';

export function DocxView({ bytes }: { bytes: Uint8Array }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const parsed = useMemo(() => {
    try {
      return { data: parseDocx(bytes), error: null as string | null };
    } catch (err) {
      return { data: null, error: err instanceof Error ? err.message : 'corrupt' };
    }
  }, [bytes]);

  if (parsed.error || !parsed.data) {
    return (
      <EmptyState
        title={t('preview.docxUnsupported')}
        body={t('preview.corrupt')}
        testID="preview.docx.error"
      />
    );
  }
  const blocks = parsed.data.blocks;
  if (blocks.length === 0) {
    return (
      <EmptyState
        title={t('preview.emptyFile')}
        body={t('preview.unsupportedBody')}
        testID="preview.docx.empty"
      />
    );
  }
  return (
    <ScrollView
      testID="preview.docxViewer"
      contentContainerStyle={{
        padding: 16,
        paddingBottom: insets.bottom + 24,
        width: '100%',
        maxWidth: 720,
        alignSelf: 'center',
      }}
    >
      {blocks.map((block, index) => {
        if (block.kind === 'heading') {
          return (
            <AppText
              key={index}
              variant={block.level <= 1 ? 'pageTitle' : block.level === 2 ? 'navTitle' : 'chatBody'}
              weight="600"
              style={{ marginTop: index === 0 ? 0 : 12, marginBottom: 4 }}
              selectable
            >
              {block.text}
            </AppText>
          );
        }
        if (block.kind === 'paragraph') {
          return (
            <AppText
              key={index}
              variant="formBody"
              selectable
              style={{ marginBottom: 8 }}
            >
              {block.text}
            </AppText>
          );
        }
        if (block.kind === 'list') {
          return (
            <View key={index} style={{ marginBottom: 8, gap: 2 }}>
              {block.items.map((item, i) => (
                <View key={i} style={{ flexDirection: 'row', gap: 6 }}>
                  <AppText variant="formBody" tone="secondary">
                    {block.ordered ? `${i + 1}.` : '•'}
                  </AppText>
                  <AppText variant="formBody" selectable style={{ flex: 1 }}>
                    {item}
                  </AppText>
                </View>
              ))}
            </View>
          );
        }
        if (block.kind === 'table') {
          return (
            <ScrollView key={index} horizontal style={{ marginBottom: 10 }}>
              <View style={{ borderWidth: 1, borderColor: colors.border }}>
                {block.rows.map((row, r) => (
                  <View
                    key={r}
                    style={{
                      flexDirection: 'row',
                      borderTopWidth: r > 0 ? 1 : 0,
                      borderTopColor: colors.border,
                    }}
                  >
                    {row.map((cell, c) => (
                      <View
                        key={c}
                        style={{
                          minWidth: 100,
                          maxWidth: 220,
                          padding: 8,
                          borderRightWidth: c < row.length - 1 ? 1 : 0,
                          borderRightColor: colors.border,
                          backgroundColor: r === 0 ? colors.surfaceStrong : colors.surface,
                        }}
                      >
                        <AppText variant="caption" selectable>
                          {cell}
                        </AppText>
                      </View>
                    ))}
                  </View>
                ))}
              </View>
            </ScrollView>
          );
        }
        if (block.kind === 'image') {
          return (
            <Image
              key={index}
              source={{ uri: `data:${block.mime};base64,${block.base64}` }}
              accessibilityLabel={block.name}
              resizeMode="contain"
              style={{
                width: '100%',
                height: 220,
                marginBottom: 10,
                backgroundColor: colors.codeBg,
                borderRadius: 12,
              }}
            />
          );
        }
        return null;
      })}
    </ScrollView>
  );
}

export function XlsxView({ bytes }: { bytes: Uint8Array }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const parsed = useMemo(() => {
    try {
      return { data: parseXlsx(bytes), error: null as string | null };
    } catch (err) {
      return { data: null, error: err instanceof Error ? err.message : 'corrupt' };
    }
  }, [bytes]);
  const [selected, setSelected] = useState(0);

  if (parsed.error || !parsed.data) {
    return (
      <EmptyState
        title={t('preview.xlsxUnsupported')}
        body={t('preview.corrupt')}
        testID="preview.xlsx.error"
      />
    );
  }
  const sheets = parsed.data.sheets;
  if (sheets.length === 0) {
    return (
      <EmptyState
        title={t('preview.emptyFile')}
        body={t('preview.unsupportedBody')}
        testID="preview.xlsx.empty"
      />
    );
  }
  const sheet = sheets[Math.min(selected, sheets.length - 1)];
  const colCount = Math.min(MAX_XLSX_COLS, Math.max(1, sheet.maxCol));
  const truncated = sheet.truncated || sheet.rows.length >= MAX_XLSX_ROWS || sheet.maxCol > MAX_XLSX_COLS;

  return (
    <View style={{ flex: 1 }} testID="preview.xlsxViewer">
      <ScrollView
        horizontal
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={{ paddingHorizontal: 12, gap: 8, alignItems: 'center', minHeight: 48 }}
        style={{ flexGrow: 0, borderBottomWidth: 1, borderBottomColor: colors.border }}
      >
        {sheets.map((item, index) => (
          <Button
            key={`${item.name}-${index}`}
            variant={index === selected ? 'secondary' : 'ghost'}
            label={item.name || `Sheet${index + 1}`}
            compact
            onPress={() => setSelected(index)}
            testID={`preview.xlsx.sheet.${item.name}`}
          />
        ))}
      </ScrollView>
      <ScrollView horizontal style={{ flex: 1 }}>
        <ScrollView
          style={{ flex: 1 }}
          contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
          nestedScrollEnabled
        >
          <View
            style={{
              borderWidth: 1,
              borderColor: colors.border,
              margin: 12,
              backgroundColor: colors.surface,
            }}
          >
            <View style={{ flexDirection: 'row', backgroundColor: colors.surfaceStrong }}>
              <View style={cellHeaderStyle(colors)}>
                <AppText variant="caption" tone="secondary">
                  #
                </AppText>
              </View>
              {Array.from({ length: colCount }).map((_, index) => (
                <View key={index} style={cellHeaderStyle(colors)}>
                  <AppText variant="caption" tone="secondary" weight="600">
                    {columnLabel(index + 1)}
                  </AppText>
                </View>
              ))}
            </View>
            {sheet.rows.map(row => {
              const map = new Map(row.cells.map(cell => [cell.col, cell.value]));
              return (
                <View
                  key={row.rowNumber}
                  style={{
                    flexDirection: 'row',
                    borderTopWidth: 1,
                    borderTopColor: colors.border,
                  }}
                >
                  <View style={cellHeaderStyle(colors)}>
                    <AppText variant="caption" tone="secondary">
                      {row.rowNumber}
                    </AppText>
                  </View>
                  {Array.from({ length: colCount }).map((_, index) => (
                    <View
                      key={index}
                      style={{
                        width: 110,
                        paddingHorizontal: 8,
                        paddingVertical: 6,
                        borderRightWidth: 1,
                        borderRightColor: colors.border,
                      }}
                    >
                      <AppText variant="caption" selectable numberOfLines={2}>
                        {map.get(index + 1) ?? ''}
                      </AppText>
                    </View>
                  ))}
                </View>
              );
            })}
          </View>
          {truncated ? (
            <View style={{ paddingHorizontal: 16, paddingBottom: 8 }}>
              <Notice
                tone="info"
                message={t('preview.truncatedRows')}
                testID="preview.xlsx.truncated"
              />
            </View>
          ) : null}
        </ScrollView>
      </ScrollView>
    </View>
  );
}

function cellHeaderStyle(colors: ReturnType<typeof useAppTheme>['colors']) {
  return {
    width: 48,
    paddingHorizontal: 6,
    paddingVertical: 6,
    borderRightWidth: 1,
    borderRightColor: colors.border,
    alignItems: 'center' as const,
    justifyContent: 'center' as const,
  };
}

export function PptxView({ bytes }: { bytes: Uint8Array }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const parsed = useMemo(() => {
    try {
      return { data: parsePptx(bytes), error: null as string | null };
    } catch (err) {
      return { data: null, error: err instanceof Error ? err.message : 'corrupt' };
    }
  }, [bytes]);
  const [page, setPage] = useState(1);

  if (parsed.error || !parsed.data) {
    return (
      <EmptyState
        title={t('preview.pptxUnsupported')}
        body={t('preview.corrupt')}
        testID="preview.pptx.error"
      />
    );
  }
  const slides = parsed.data.slides;
  if (slides.length === 0) {
    return (
      <EmptyState
        title={t('preview.emptyFile')}
        body={t('preview.unsupportedBody')}
        testID="preview.pptx.empty"
      />
    );
  }
  const index = Math.min(page, slides.length) - 1;
  const slide = slides[index];
  return (
    <View style={{ flex: 1 }} testID="preview.pptxViewer">
      <ScrollView
        contentContainerStyle={{
          padding: 16,
          paddingBottom: insets.bottom + 24,
          alignItems: 'center',
        }}
      >
        <AppText variant="caption" tone="secondary" testID="preview.pptx.page">
          {t('preview.slidePage', { page: index + 1, total: slides.length })}
        </AppText>
        <View
          style={{
            width: '100%',
            maxWidth: 640,
            minHeight: 260,
            marginTop: 10,
            borderRadius: 12,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            padding: 16,
            gap: 8,
          }}
        >
          {slide.texts.length === 0 && slide.images.length === 0 ? (
            <AppText variant="caption" tone="tertiary">
              {t('preview.noPages')}
            </AppText>
          ) : null}
          {slide.texts.map((text, i) => (
            <AppText
              key={i}
              variant={i === 0 ? 'navTitle' : 'formBody'}
              selectable
            >
              {text}
            </AppText>
          ))}
          {slide.images.length > 0 ? (
            <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 8, marginTop: 4 }}>
              {slide.images.map((image, i) => (
                <Image
                  key={`${image.name}-${i}`}
                  source={{ uri: `data:${image.mime};base64,${image.base64}` }}
                  accessibilityLabel={image.name}
                  resizeMode="contain"
                  style={{
                    width: 140,
                    height: 100,
                    backgroundColor: colors.codeBg,
                    borderRadius: 8,
                  }}
                />
              ))}
            </View>
          ) : null}
          {slide.truncatedImages ? (
            <AppText variant="caption" tone="warning">
              {t('preview.truncatedChars')}
            </AppText>
          ) : null}
        </View>
        {parsed.data.truncated ? (
          <View style={{ marginTop: 10 }}>
            <Notice tone="info" message={t('preview.officePage', { page: slides.length, total: slides.length })} />
          </View>
        ) : null}
        <View style={{ flexDirection: 'row', gap: 12, marginTop: 16 }}>
          <Button
            variant="secondary"
            label={t('preview.prev')}
            disabled={index <= 0}
            onPress={() => setPage(p => Math.max(1, p - 1))}
            testID="preview.pptx.prev"
          />
          <Button
            variant="secondary"
            label={t('preview.next')}
            disabled={index >= slides.length - 1}
            onPress={() => setPage(p => Math.min(slides.length, p + 1))}
            testID="preview.pptx.next"
          />
        </View>
      </ScrollView>
    </View>
  );
}

void humanFileSize;
