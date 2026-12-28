import React from 'react';
import { View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useAppTheme } from '../../design/ThemeProvider';
import { useI18n } from '../../design/i18n';
import {
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
  ThemeMode,
} from '../../design/tokens';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { SegmentedChoice } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { MarkdownView } from '../chat/MarkdownView';
import {
  SettingsLocalBadge,
  SettingsPageShell,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Appearance'>;

export function AppearanceScreen({ navigation }: Props) {
  const { preference, colors, setMode, setLocale, setFontSize } = useAppTheme();
  const { t, locale } = useI18n();

  return (
    <SettingsPageShell
      title={t('appearance.title')}
      onBack={() => navigation.goBack()}
      right={<SettingsLocalBadge />}
      testID="appearance.screen"
    >
      <View
        style={{
          borderRadius: 16,
          borderWidth: 1,
          borderColor: colors.border,
          backgroundColor: colors.surface,
          padding: 14,
          marginBottom: 16,
        }}
        testID="appearance.preview"
      >
        <AppText variant="caption" tone="tertiary" style={{ marginBottom: 8 }}>
          {t('appearance.title')}
        </AppText>
        <View style={{ alignItems: 'flex-end', marginBottom: 10 }}>
          <View
            style={{
              maxWidth: '82%',
              borderRadius: 16,
              paddingHorizontal: 12,
              paddingVertical: 8,
              backgroundColor: colors.bubble,
            }}
          >
            <AppText variant="chatBody">{t('appearance.previewMessage')}</AppText>
          </View>
        </View>
        <MarkdownView
          text={`${t('appearance.previewReply')}\n\n\`${locale === 'en' ? 'const result = 42;' : 'const 结果 = 42;'}\``}
          entryId="appearance-preview"
          defaultCodeCollapsed={false}
        />
      </View>

      <FieldLabel label={t('appearance.theme')} />
      <SegmentedChoice<ThemeMode>
        testID="appearance.theme"
        value={preference.mode}
        onChange={mode => void setMode(mode)}
        options={[
          { value: 'system', label: t('appearance.themeSystem') },
          { value: 'light', label: t('appearance.themeLight') },
          { value: 'dark', label: t('appearance.themeDark') },
        ]}
      />

      <View style={{ height: 16 }} />
      <FieldLabel label={`${t('appearance.fontSize')} 12–20`} />
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          gap: 12,
          minHeight: 52,
        }}
      >
        <Button
          variant="secondary"
          label={t('appearance.decrease')}
          icon="chevron-down"
          compact
          disabled={preference.fontSize <= FONT_SIZE_MIN}
          onPress={() => void setFontSize(preference.fontSize - 1)}
          testID="appearance.font.decrease"
        />
        <AppText variant="navTitle" testID="appearance.font.value" style={{ minWidth: 36, textAlign: 'center' }}>
          {preference.fontSize}
        </AppText>
        <Button
          variant="secondary"
          label={t('appearance.increase')}
          icon="chevron-up"
          compact
          disabled={preference.fontSize >= FONT_SIZE_MAX}
          onPress={() => void setFontSize(preference.fontSize + 1)}
          testID="appearance.font.increase"
        />
      </View>

      <View style={{ height: 16 }} />
      <FieldLabel label={t('appearance.language')} />
      <SegmentedChoice
        testID="appearance.language"
        value={locale}
        onChange={next => void setLocale(next as 'zh' | 'en')}
        options={[
          { value: 'zh', label: t('appearance.zh') },
          { value: 'en', label: t('appearance.en') },
        ]}
      />
      <View style={{ height: 16 }} />
      <Notice tone="info" message={t('appearance.localOnly')} testID="appearance.localOnly" />
    </SettingsPageShell>
  );
}

function FieldLabel({ label }: { label: string }) {
  return (
    <AppText variant="label" tone="secondary" style={{ marginBottom: 6 }}>
      {label}
    </AppText>
  );
}
