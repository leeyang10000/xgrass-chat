import React, { useMemo, useState } from 'react';
import { ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList } from '../../app/navigation';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { Screen, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { MarkdownView } from './MarkdownView';
import { platformCopyText, platformShareText } from '../../platform/nativeBridge';

type Props = NativeStackScreenProps<RootStackParamList, 'FullText'>;

export function FullTextScreen({ navigation, route }: Props) {
  const services = useServices();
  const chat = useStore(services.chat.store);
  const { t } = useI18n();
  const insets = useSafeAreaInsets();
  const [copied, setCopied] = useState(false);
  const { entryId, sourceId, title } = route.params ?? {};

  const text = useMemo(() => {
    if (entryId) {
      const entry = chat.entries.find(item => item.id === entryId);
      if (entry && entry.kind === 'assistant') return entry.text;
    }
    if (sourceId) {
      const source = services.preview.registry.get(sourceId);
      if (source?.kind === 'inline-text') return source.text;
    }
    return '';
  }, [chat.entries, entryId, sourceId, services]);

  const copy = async () => {
    try {
      await platformCopyText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    } catch {
      // ignore
    }
  };

  const share = async () => {
    try {
      await platformShareText(text, title || t('chat.fullTextTitle'));
    } catch {
      // ignore
    }
  };

  return (
    <Screen testID="fullText.screen">
      <TopBar
        title={title || t('chat.fullTextTitle')}
        onBack={() => navigation.goBack()}
        actions={[
          {
            icon: copied ? 'check' : 'copy',
            label: copied ? t('action.copied') : t('action.copy'),
            onPress: () => void copy(),
            testID: 'fullText.copy',
          },
          {
            icon: 'share',
            label: t('action.share'),
            onPress: () => void share(),
            testID: 'fullText.share',
          },
        ]}
        testID="fullText.topbar"
      />
      {text ? (
        <ScrollView
          contentContainerStyle={{
            paddingHorizontal: 16,
            paddingTop: 12,
            paddingBottom: insets.bottom + 24,
            width: '100%',
            maxWidth: 720,
            alignSelf: 'center',
          }}
        >
          <MarkdownView
            text={text}
            entryId={entryId ?? sourceId ?? 'full-text'}
            defaultCodeCollapsed={false}
            testID="fullText.content"
          />
          <Button
            variant="secondary"
            label={copied ? t('action.copied') : t('action.copy')}
            icon="copy"
            compact
            onPress={() => void copy()}
            style={{ alignSelf: 'flex-start', marginTop: 16 }}
            testID="fullText.copyBottom"
          />
        </ScrollView>
      ) : (
        <EmptyState
          title={t('chat.emptyAssistant')}
          body={t('common.empty')}
          testID="fullText.empty"
          action={<Button label={t('action.back')} onPress={() => navigation.goBack()} />}
        />
      )}
    </Screen>
  );
}

// Keep AppText referenced for text selection styling parity.
void AppText;
