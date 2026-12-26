import React, { useEffect, useMemo, useState } from 'react';
import {
  Image,
  Linking,
  Pressable,
  ScrollView,
  View,
} from 'react-native';
import { useServices } from '../../app/AppContext';
import { navigate } from '../../app/navigation';
import {
  InlineToken,
  isFenceLongEnoughToCollapse,
  isHtmlPreviewLang,
  isSafeExternalLink,
  MarkdownBlock,
  parseInlineMarkdown,
  parseMarkdown,
  peekFenceLiteral,
  fencePreviewName,
  resolveMarkdownImage,
  attachmentDestination,
} from '../../core/markdown';
import { bytesToBase64 } from '../../core/bytes';
import { mimeForExtension } from '../../core/previewKind';
import { PreviewSource } from '../../core/models';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { AppText } from '../../design/components/AppText';
import { Icon } from '../../design/icons';
import { useCurrentSession } from '../../app/AppContext';

const expansionState = new Map<string, boolean>();

export function resetFenceExpansionForTests() {
  expansionState.clear();
}

function openInlinePreview(services: ReturnType<typeof useServices>, source: PreviewSource) {
  const id = services.preview.registry.register(source);
  navigate('Preview', { sourceId: id });
}

function renderInlineTokens(
  tokens: InlineToken[],
  colors: ReturnType<typeof useAppTheme>['colors'],
  options: {
    onOpenPreview: (source: PreviewSource) => void;
    textStyle?: object;
  },
  keyPrefix = 't',
): React.ReactNode[] {
  return tokens.map((token, index) => {
    const key = `${keyPrefix}-${index}`;
    if (token.kind === 'text') {
      return (
        <AppText key={key} variant="chatBody" style={options.textStyle} selectable>
          {token.text}
        </AppText>
      );
    }
    if (token.kind === 'code') {
      return (
        <AppText
          key={key}
          variant="code"
          mono
          selectable
          style={[
            options.textStyle,
            {
              backgroundColor: colors.codeBg,
              borderRadius: 6,
              paddingHorizontal: 4,
            },
          ]}
        >
          {token.text}
        </AppText>
      );
    }
    if (token.kind === 'strong') {
      return (
        <AppText
          key={key}
          variant="chatBody"
          weight="600"
          selectable
          style={options.textStyle}
        >
          {renderInlineTokens(token.children, colors, options, key)}
        </AppText>
      );
    }
    if (token.kind === 'em') {
      return (
        <AppText
          key={key}
          variant="chatBody"
          style={[options.textStyle, { fontStyle: 'italic' }]}
          selectable
        >
          {renderInlineTokens(token.children, colors, options, key)}
        </AppText>
      );
    }
    if (token.kind === 'strike') {
      return (
        <AppText
          key={key}
          variant="chatBody"
          style={[options.textStyle, { textDecorationLine: 'line-through' }]}
          selectable
        >
          {renderInlineTokens(token.children, colors, options, key)}
        </AppText>
      );
    }
    if (token.kind === 'link') {
      const href = token.href;
      const safe = isSafeExternalLink(href);
      return (
        <AppText
          key={key}
          variant="chatBody"
          selectable
          accessibilityRole={safe ? 'link' : undefined}
          onPress={
            safe
              ? () => {
                  void Linking.openURL(href).catch(() => undefined);
                }
              : undefined
          }
          style={[
            options.textStyle,
            {
              color: safe ? colors.primary : colors.text,
              textDecorationLine: safe ? 'underline' : 'none',
            },
          ]}
        >
          {renderInlineTokens(token.children, colors, options, key)}
        </AppText>
      );
    }
    if (token.kind === 'image') {
      return (
        <MarkdownImage
          key={key}
          alt={token.alt}
          src={token.src}
          onOpenPreview={options.onOpenPreview}
        />
      );
    }
    return null;
  });
}

function MarkdownImage({
  alt,
  src,
  onOpenPreview,
}: {
  alt: string;
  src: string;
  onOpenPreview: (source: PreviewSource) => void;
}) {
  const { colors } = useAppTheme();
  const services = useServices();
  const session = useCurrentSession();
  const [dataUri, setDataUri] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const resolved = useMemo(() => resolveMarkdownImage(src), [src]);

  useEffect(() => {
    let alive = true;
    setFailed(false);
    setDataUri(null);
    if (!resolved || resolved.kind !== 'local' || !session) return;
    const gen = session.ref.generation;
    session.client
      .fetchAttachmentBytes(resolved.path, { maxBytes: 25 * 1024 * 1024 })
      .then(result => {
        if (!alive || session.ref.generation !== gen) return;
        const mime =
          result.contentType && result.contentType !== 'application/octet-stream'
            ? result.contentType.split(';')[0]
            : mimeForExtension(resolved.path) || 'image/png';
        setDataUri(`data:${mime};base64,${bytesToBase64(result.bytes)}`);
      })
      .catch(() => {
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, [resolved, session]);

  if (!resolved) {
    return (
      <AppText variant="caption" tone="tertiary" style={{ marginVertical: 4 }}>
        {alt || src}
      </AppText>
    );
  }
  const uri =
    resolved.kind === 'remote' ? resolved.url : dataUri;
  const handlePress = () => {
    if (resolved.kind === 'remote') {
      onOpenPreview({
        kind: 'external-https-image',
        id: `https:${resolved.url}`,
        displayName: alt || resolved.url.split('/').pop()?.split('?')[0] || '图片',
        url: resolved.url,
        size: null,
      });
    } else {
      onOpenPreview({
        kind: 'node-attachment',
        id: `node:${resolved.path}`,
        displayName: alt || resolved.path.split('/').pop() || '图片',
        path: resolved.path,
        source: 'markdown',
        size: null,
        mime: mimeForExtension(resolved.path) || null,
      });
    }
  };
  if (failed || (resolved.kind === 'local' && !uri)) {
    return (
      <Pressable onPress={handlePress} accessibilityRole="button" accessibilityLabel={alt || src}>
        <AppText variant="caption" tone="tertiary" style={{ marginVertical: 4 }}>
          {failed ? alt || src : '…'}
        </AppText>
      </Pressable>
    );
  }
  return (
    <Pressable
      onPress={handlePress}
      accessibilityRole="button"
      accessibilityLabel={alt || 'image'}
      style={{ marginVertical: 8 }}
    >
      <Image
        source={{ uri: uri! }}
        accessibilityLabel={alt}
        resizeMode="contain"
        style={{
          width: '100%',
          height: 180,
          borderRadius: 12,
          backgroundColor: colors.codeBg,
        }}
      />
      {alt ? (
        <AppText variant="caption" tone="tertiary" style={{ marginTop: 4 }}>
          {alt}
        </AppText>
      ) : null}
    </Pressable>
  );
}

function MarkdownTable({ block }: { block: Extract<MarkdownBlock, { kind: 'table' }> }) {
  const { colors } = useAppTheme();
  return (
    <ScrollView
      horizontal
      showsHorizontalScrollIndicator
      style={{ marginVertical: 8, maxWidth: '100%' }}
    >
      <View style={{ borderWidth: 1, borderColor: colors.border, borderRadius: 12, overflow: 'hidden' }}>
        <View style={{ flexDirection: 'row', backgroundColor: colors.surfaceStrong }}>
          {block.headers.map((header, i) => (
            <View
              key={`h-${i}`}
              style={{
                minWidth: 110,
                maxWidth: 220,
                paddingHorizontal: 10,
                paddingVertical: 8,
                borderRightWidth: i < block.headers.length - 1 ? 1 : 0,
                borderRightColor: colors.border,
              }}
            >
              <AppText variant="formBody" weight="600">
                {parseInlineTextPlain(header)}
              </AppText>
            </View>
          ))}
        </View>
        {block.rows.map((row, rowIndex) => (
          <View
            key={`r-${rowIndex}`}
            style={{
              flexDirection: 'row',
              borderTopWidth: 1,
              borderTopColor: colors.border,
            }}
          >
            {row.map((cell, cellIndex) => (
              <View
                key={`c-${rowIndex}-${cellIndex}`}
                style={{
                  minWidth: 110,
                  maxWidth: 220,
                  paddingHorizontal: 10,
                  paddingVertical: 8,
                  borderRightWidth: cellIndex < row.length - 1 ? 1 : 0,
                  borderRightColor: colors.border,
                }}
              >
                <AppText variant="formBody" selectable>
                  {parseInlineTextPlain(cell)}
                </AppText>
              </View>
            ))}
          </View>
        ))}
      </View>
    </ScrollView>
  );
}

function parseInlineTextPlain(text: string): string {
  // Table cells keep simple inline text; formatting is rendered without links/images.
  return text
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1');
}

function CodeBlock({
  block,
  entryId,
  defaultCollapsed,
  onOpenPreview,
}: {
  block: Extract<MarkdownBlock, { kind: 'code' }>;
  entryId: string;
  defaultCollapsed: boolean;
  onOpenPreview: (source: PreviewSource) => void;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const key = `${entryId}:fence-${block.index}:${block.info}`;
  const collapsible = isFenceLongEnoughToCollapse(block.code);
  const initial = collapsible ? defaultCollapsed : false;
  const [expanded, setExpanded] = useState<boolean>(() => {
    if (expansionState.has(key)) return expansionState.get(key)!;
    return !initial;
  });
  useEffect(() => {
    if (!expansionState.has(key)) expansionState.set(key, expanded);
  }, [expanded, key]);
  const toggle = () => {
    const next = !expanded;
    expansionState.set(key, next);
    setExpanded(next);
  };
  const language = block.info.trim().split(/\s+/)[0] || '';
  const previewName = fencePreviewName(block.info);
  const openPreview = () => {
    if (!block.code) return;
    onOpenPreview({
      kind: 'inline-text',
      id: `fence:${entryId}:${block.index}`,
      displayName: previewName,
      text: block.code.replace(/\n+$/, ''),
      mime: mimeForExtension(previewName) || (isHtmlPreviewLang(language) ? 'text/html' : 'text/plain'),
    });
  };
  const shown = expanded ? block.code.replace(/\n+$/, '') : peekFenceLiteral(block.code);
  return (
    <View
      style={{
        marginVertical: 8,
        borderRadius: 12,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.codeBg,
        overflow: 'hidden',
      }}
      testID={`markdown.code.${block.index}`}
    >
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          paddingHorizontal: 12,
          minHeight: 40,
          gap: 8,
          borderBottomWidth: 1,
          borderBottomColor: colors.border,
        }}
      >
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', flex: 1 }} numberOfLines={1}>
          {language || t('chat.fileCard')}
        </AppText>
        <View style={{ flexDirection: 'row', alignItems: 'center', gap: 4 }}>
          {block.code ? (
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('chat.codePreview')}
              onPress={openPreview}
              style={{ minHeight: 36, justifyContent: 'center', paddingHorizontal: 6 }}
              testID={`markdown.code.${block.index}.preview`}
            >
              <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
                {t('chat.codePreview')}
              </AppText>
            </Pressable>
          ) : null}
          {collapsible ? (
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={expanded ? t('chat.codeCollapse') : t('chat.codeExpand')}
              onPress={toggle}
              style={{ minHeight: 36, justifyContent: 'center', paddingHorizontal: 6 }}
              testID={`markdown.code.${block.index}.toggle`}
            >
              <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
                {expanded ? t('chat.codeCollapse') : t('chat.codeExpand')}
              </AppText>
            </Pressable>
          ) : null}
        </View>
      </View>
      <ScrollView horizontal showsHorizontalScrollIndicator={false}>
        <AppText
          variant="code"
          mono
          selectable
          style={{ padding: 12, color: colors.text }}
        >
          {shown}
          {!expanded && collapsible ? '\n…' : ''}
        </AppText>
      </ScrollView>
    </View>
  );
}

export interface MarkdownViewProps {
  text: string;
  entryId: string;
  defaultCodeCollapsed?: boolean;
  testID?: string;
}

export function MarkdownView({
  text,
  entryId,
  defaultCodeCollapsed = true,
  testID,
}: MarkdownViewProps) {
  const { colors } = useAppTheme();
  const services = useServices();
  const { t } = useI18n();
  const blocks = useMemo(() => parseMarkdown(text), [text]);
  const onOpenPreview = (source: PreviewSource) => {
    const id = services.preview.registry.register(source);
    navigate('Preview', { sourceId: id });
  };
  return (
    <View testID={testID}>
      {blocks.map((block, index) => {
        if (block.kind === 'heading') {
          const level = Math.min(3, Math.max(1, block.level));
          return (
            <AppText
              key={`b-${index}`}
              variant={level === 1 ? 'navTitle' : 'chatBody'}
              weight="600"
              selectable
              style={{
                marginTop: index === 0 ? 0 : 12,
                marginBottom: 4,
                fontSize: level === 1 ? undefined : level === 2 ? 17 : 16,
              }}
            >
              {parseInlineTextPlain(block.text)}
            </AppText>
          );
        }
        if (block.kind === 'paragraph') {
          return (
            <AppText
              key={`b-${index}`}
              variant="chatBody"
              selectable
              style={{ marginBottom: 4 }}
            >
              {renderInlineTokens(parseInlineMarkdown(block.text), colors, {
                onOpenPreview,
              })}
            </AppText>
          );
        }
        if (block.kind === 'code') {
          return (
            <CodeBlock
              key={`b-${index}`}
              block={block}
              entryId={entryId}
              defaultCollapsed={defaultCodeCollapsed}
              onOpenPreview={onOpenPreview}
            />
          );
        }
        if (block.kind === 'list') {
          return (
            <View key={`b-${index}`} style={{ marginVertical: 4, gap: 2 }}>
              {block.items.map((item, i) => (
                <View key={`li-${i}`} style={{ flexDirection: 'row', alignItems: 'flex-start', gap: 6 }}>
                  {item.checked != null ? (
                    <View
                      style={{
                        marginTop: 4,
                        width: 16,
                        height: 16,
                        borderRadius: 4,
                        borderWidth: 1.5,
                        borderColor: item.checked ? colors.primary : colors.borderStrong,
                        backgroundColor: item.checked ? colors.primary : colors.surface,
                        alignItems: 'center',
                        justifyContent: 'center',
                      }}
                    >
                      {item.checked ? <Icon name="check" size={11} color={colors.onPrimary} /> : null}
                    </View>
                  ) : (
                    <AppText variant="chatBody" tone="secondary" style={{ minWidth: 16 }}>
                      {block.ordered ? `${item.marker} ` : '•'}
                    </AppText>
                  )}
                  <AppText
                    variant="chatBody"
                    selectable
                    style={{
                      flex: 1,
                      textDecorationLine: item.checked ? 'line-through' : 'none',
                      color: item.checked ? colors.secondary : colors.text,
                    }}
                  >
                    {renderInlineTokens(parseInlineMarkdown(item.text), colors, {
                      onOpenPreview,
                    })}
                  </AppText>
                </View>
              ))}
            </View>
          );
        }
        if (block.kind === 'quote') {
          return (
            <View
              key={`b-${index}`}
              style={{
                borderLeftWidth: 3,
                borderLeftColor: colors.borderStrong,
                paddingLeft: 10,
                marginVertical: 6,
              }}
            >
              {block.lines.map((line, i) => (
                <AppText key={i} variant="chatBody" tone="secondary" selectable>
                  {parseInlineTextPlain(line)}
                </AppText>
              ))}
            </View>
          );
        }
        if (block.kind === 'table') {
          return <MarkdownTable key={`b-${index}`} block={block} />;
        }
        if (block.kind === 'hr') {
          return (
            <View
              key={`b-${index}`}
              style={{ height: 1, backgroundColor: colors.border, marginVertical: 12 }}
            />
          );
        }
        return null;
      })}
    </View>
  );
}
