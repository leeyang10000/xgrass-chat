import React from 'react';
import { Pressable, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { RootStackParamList } from '../../app/navigation';
import { useAppTheme } from '../../design/ThemeProvider';
import { useI18n } from '../../design/i18n';
import {
  buildColors,
  FONT_SIZE_MAX,
  FONT_SIZE_MIN,
  PALETTE_LABELS,
  PaletteId,
  ThemeMode,
} from '../../design/tokens';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { SegmentedChoice } from '../../design/components/Field';
import { Notice } from '../../design/components/Feedback';
import { Icon } from '../../design/icons';
import { MarkdownView } from '../chat/MarkdownView';
import {
  SettingsLocalBadge,
  SettingsPageShell,
} from './SettingsShared';

type Props = NativeStackScreenProps<RootStackParamList, 'Appearance'>;

const PALETTES: PaletteId[] = [
  'neutral',
  'warm',
  'forest',
  'ocean',
  'dusk',
  'graphite',
];

export function AppearanceScreen({ navigation }: Props) {
  const {
    preference,
    colors,
    dark,
    setMode,
    setPalette,
    setLocale,
    setFontSize,
  } = useAppTheme();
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
      <FieldLabel label={t('appearance.palette')} />
      <View
        style={{
          flexDirection: 'row',
          flexWrap: 'wrap',
          gap: 8,
        }}
        accessibilityRole="radiogroup"
        accessibilityLabel={t('appearance.palette')}
        testID="appearance.palettes"
      >
        {PALETTES.map(palette => {
          const swatch = buildColors(dark, palette);
          const selected = preference.palette === palette;
          return (
            <Pressable
              key={palette}
              accessibilityRole="radio"
              accessibilityLabel={PALETTE_LABELS[palette][locale]}
              accessibilityState={{ checked: selected }}
              onPress={() => void setPalette(palette)}
              style={{
                width: '31%',
                minWidth: 96,
                flexGrow: 1,
                borderRadius: 12,
                borderWidth: 2,
                borderColor: selected ? colors.primary : colors.border,
                backgroundColor: swatch.canvas,
                padding: 8,
                gap: 6,
              }}
              testID={`appearance.palette.${palette}`}
            >
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}>
                <View
                  style={{
                    width: 18,
                    height: 18,
                    borderRadius: 9,
                    backgroundColor: swatch.primary,
                    alignItems: 'center',
                    justifyContent: 'center',
                  }}
                >
                  {selected ? <Icon name="check" size={12} color={swatch.onPrimary} /> : null}
                </View>
                <View
                  style={{
                    flex: 1,
                    height: 18,
                    borderRadius: 9,
                    backgroundColor: swatch.bubble,
                  }}
                />
              </View>
              <View style={{ flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' }}>
                <AppText variant="caption" style={{ color: swatch.text }}>
                  {PALETTE_LABELS[palette][locale]}
                </AppText>
                <View
                  style={{
                    width: 8,
                    height: 8,
                    borderRadius: 4,
                    backgroundColor: swatch.brand,
                  }}
                />
              </View>
            </Pressable>
          );
        })}
      </View>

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
