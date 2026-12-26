import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Platform,
  Pressable,
  ScrollView,
  TextInput,
  View,
  useWindowDimensions,
  Keyboard,
} from 'react-native';
import { useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { contextPercent, ChatState } from '../../core/chatDomain';
import {
  MAX_ATTACHMENT_BYTES,
  MAX_DRAFT_ATTACHMENTS,
  humanFileSize,
} from '../../core/previewKind';
import { PREF_KEYS } from '../../core/secureStore';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { AppText } from '../../design/components/AppText';
import { Button, IconButton } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { Icon } from '../../design/icons';
import {
  nativeModuleOrNull,
  platformPickFile,
  platformReadFileBase64,
  subscribeNativeEvent,
  readPlatformBuildInfo,
} from '../../platform/nativeBridge';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { navigate } from '../../app/navigation';
import { useCurrentSession } from '../../app/AppContext';

export function ChatComposer({ onSent }: { onSent?: () => void }) {
  const services = useServices();
  const state = useStore(services.chat.store);
  const session = useCurrentSession();
  const { t } = useI18n();
  const { colors, type, systemFontScale } = useAppTheme();
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const [inputHeight, setInputHeight] = useState(44);
  const [compacting, setCompacting] = useState(false);
  const [busyPolicy, setBusyPolicy] = useState<'queue' | 'now'>('queue');
  const [voiceActive, setVoiceActive] = useState(false);
  const [transcript, setTranscript] = useState('');
  const [keyboardVisible, setKeyboardVisible] = useState(false);
  const [picking, setPicking] = useState(false);
  const [voiceSupported, setVoiceSupported] = useState(services.capabilities.hasVoice);
  const voiceSub = useRef<(() => void) | null>(null);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      voiceSub.current?.();
      voiceSub.current = null;
      if (voiceActive) {
        void nativeModuleOrNull()?.stopVoice?.().catch(() => undefined);
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    void services.prefs
      .get(PREF_KEYS.busySend)
      .then(value => {
        if (alive.current) setBusyPolicy(value === 'now' ? 'now' : 'queue');
      })
      .catch(() => undefined);
  }, [services, state.busy, state.draft.length]);

  useEffect(() => {
    const showEvent = Platform.OS === 'ios' ? 'keyboardWillShow' : 'keyboardDidShow';
    const hideEvent = Platform.OS === 'ios' ? 'keyboardWillHide' : 'keyboardDidHide';
    const showSub = Keyboard.addListener(showEvent, () => setKeyboardVisible(true));
    const hideSub = Keyboard.addListener(hideEvent, () => setKeyboardVisible(false));
    return () => {
      showSub.remove();
      hideSub.remove();
    };
  }, []);

  useEffect(() => {
    if (!services.capabilities.hasVoice) {
      void readPlatformBuildInfo()
        .then(caps => {
          if (alive.current) setVoiceSupported(caps.hasVoice);
        })
        .catch(() => undefined);
    }
  }, [services]);

  const lineHeight = Math.round(type.chatBody.lineHeight * systemFontScale);
  const fontSize = Math.round(type.chatBody.fontSize * systemFontScale * 100) / 100;
  const minInputHeight = Math.max(48, lineHeight + 20);
  const maxInputHeight = Math.min(
    Math.round(window.height * 0.4),
    Math.max(lineHeight * 2, lineHeight * 6) + 20,
  );

  const pickAttachment = async () => {
    if (picking) return;
    setPicking(true);
    try {
      const picked = await platformPickFile();
      if (!picked) return;
      if (picked.size != null && picked.size > MAX_ATTACHMENT_BYTES) {
        services.chat.setNotice(t('chat.attachmentTooLarge'));
        return;
      }
      const bytes = await platformReadFileBase64(picked.uri, MAX_ATTACHMENT_BYTES + 1);
      if (bytes.byteLength > MAX_ATTACHMENT_BYTES) {
        services.chat.setNotice(t('chat.attachmentTooLarge'));
        return;
      }
      services.chat.addAttachment({
        name: picked.name || 'file',
        bytes,
        mime: picked.mime,
        uri: picked.uri,
        size: bytes.byteLength,
      });
    } catch {
      services.chat.setNotice(t('common.error'));
    } finally {
      setPicking(false);
    }
  };

  const openPendingAttachment = (index: number) => {
    const att = state.draftAttachments[index];
    if (!att) return;
    const id = services.preview.registry.register({
      kind: 'pending-local',
      id: `pending:${att.name}:${index}:${att.size}`,
      displayName: att.name,
      mime: att.mime,
      bytes: att.bytes,
    });
    navigate('Preview', { sourceId: id });
  };

  const send = async () => {
    const sent = await services.chat.sendCurrentDraft();
    if (sent) {
      setInputHeight(minInputHeight);
      onSent?.();
    }
  };

  const compact = async () => {
    if (compacting) return;
    setCompacting(true);
    try {
      await services.chat.compact();
    } catch {
      // Controller stores submitError.
    } finally {
      setCompacting(false);
    }
  };

  const startVoice = async () => {
    const mod = nativeModuleOrNull();
    if (!mod?.startVoice) {
      services.chat.setNotice(t('chat.voiceUnavailable'));
      return;
    }
    setTranscript('');
    setVoiceActive(true);
    voiceSub.current?.();
    voiceSub.current = subscribeNativeEvent('XgrassVoice', event => {
      if (!alive.current) return;
      const typeValue = typeof event.type === 'string' ? event.type : '';
      if (typeValue === 'partial' || typeValue === 'result' || typeValue === 'final') {
        if (typeof event.text === 'string') setTranscript(event.text);
      } else if (typeValue === 'error') {
        const code = typeof event.code === 'string' ? event.code : '';
        services.chat.setNotice(
          /permission|denied|not_allowed/i.test(code)
            ? t('chat.voicePermissionDenied')
            : t('chat.voiceUnavailable'),
        );
        setVoiceActive(false);
      }
    });
    try {
      await mod.startVoice();
    } catch {
      services.chat.setNotice(t('chat.voicePermissionDenied'));
      setVoiceActive(false);
    }
  };

  const finishVoice = async () => {
    try {
      await nativeModuleOrNull()?.stopVoice?.();
    } catch {
      // ignore
    }
    voiceSub.current?.();
    voiceSub.current = null;
    const latest = services.chat.store.getSnapshot().draft;
    if (transcript.trim()) {
      services.chat.updateDraft(latest + transcript);
    }
    setVoiceActive(false);
    setTranscript('');
  };

  const cancelVoice = async () => {
    try {
      await nativeModuleOrNull()?.stopVoice?.();
    } catch {
      // ignore
    }
    voiceSub.current?.();
    voiceSub.current = null;
    setVoiceActive(false);
    setTranscript('');
  };

  const context = contextPercent(state);
  const hasContent =
    state.draft.trim().length > 0 || state.draftAttachments.length > 0;
  const bottomPad = keyboardVisible ? 8 : Math.max(4, insets.bottom + 4);
  const feedback = state.submitError || state.notice;

  return (
    <View style={{ paddingBottom: bottomPad }} testID="chat.composer">
      {feedback ? (
        <View style={{ marginHorizontal: 12, marginBottom: 6 }}>
          <Notice
            tone={state.submitError ? 'error' : 'info'}
            message={feedback}
            actionLabel={t('action.dismiss')}
            onAction={() => {
              services.chat.clearSubmitError();
              services.chat.setNotice(null);
            }}
            testID="chat.composer.notice"
          />
        </View>
      ) : null}
      <View
        style={{
          marginHorizontal: 12,
          borderRadius: 24,
          borderWidth: 1.5,
          borderColor: colors.border,
          backgroundColor: colors.surface,
          paddingHorizontal: 8,
          paddingTop: 8,
          paddingBottom: 6,
        }}
      >
        {state.draftAttachments.length > 0 ? (
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            contentContainerStyle={{
              gap: 8,
              paddingHorizontal: 4,
              paddingBottom: 6,
            }}
            testID="chat.composer.attachments"
          >
            {state.draftAttachments.map((att, index) => (
              <View
                key={`${att.name}-${index}`}
                style={{
                  flexDirection: 'row',
                  alignItems: 'center',
                  borderRadius: 12,
                  borderWidth: 1,
                  borderColor: colors.border,
                  backgroundColor: colors.surfaceStrong,
                  paddingLeft: 10,
                  maxWidth: 220,
                }}
              >
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={`${att.name} ${humanFileSize(att.size)}`}
                  onPress={() => openPendingAttachment(index)}
                  style={{ flexDirection: 'row', alignItems: 'center', gap: 6, minHeight: 44, flexShrink: 1 }}
                  testID={`chat.composer.attachment.${index}.open`}
                >
                  <Icon name="file" size={16} color={colors.secondary} />
                  <AppText variant="caption" numberOfLines={1} style={{ maxWidth: 120 }}>
                    {att.name}
                  </AppText>
                  <AppText variant="caption" tone="tertiary">
                    {humanFileSize(att.size)}
                  </AppText>
                </Pressable>
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel={`${t('action.remove')} ${att.name}`}
                  onPress={() => services.chat.removeAttachment(index)}
                  hitSlop={4}
                  style={{ width: 40, height: 44, alignItems: 'center', justifyContent: 'center' }}
                  testID={`chat.composer.attachment.${index}.remove`}
                >
                  <Icon name="close" size={16} color={colors.secondary} />
                </Pressable>
              </View>
            ))}
          </ScrollView>
        ) : null}

        {voiceActive ? (
          <View
            style={{
              minHeight: 52,
              flexDirection: 'row',
              alignItems: 'center',
              gap: 8,
              paddingHorizontal: 4,
            }}
            testID="chat.composer.voicePanel"
          >
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('chat.voiceCancel')}
              onPress={() => void cancelVoice()}
              style={{ minHeight: 44, paddingHorizontal: 8, justifyContent: 'center' }}
              testID="chat.composer.voiceCancel"
            >
              <AppText variant="formBody" tone="secondary">
                {t('chat.voiceCancel')}
              </AppText>
            </Pressable>
            <AppText variant="formBody" tone="secondary" style={{ flex: 1 }} numberOfLines={1}>
              {transcript || t('chat.voiceListening')}
            </AppText>
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('chat.voiceComplete')}
              onPress={() => void finishVoice()}
              style={{
                minHeight: 44,
                paddingHorizontal: 12,
                justifyContent: 'center',
                borderRadius: 12,
                backgroundColor: colors.primarySoft,
              }}
              testID="chat.composer.voiceDone"
            >
              <AppText variant="formBody" style={{ color: colors.primary, fontWeight: '600' }}>
                {t('chat.voiceComplete')}
              </AppText>
            </Pressable>
          </View>
        ) : (
          <TextInput
            testID="chat.composer.input"
            accessibilityLabel={t('chat.replyPlaceholder')}
            value={state.draft}
            onChangeText={text => services.chat.updateDraft(text)}
            placeholder={t('chat.replyPlaceholder')}
            placeholderTextColor={colors.tertiary}
            multiline
            allowFontScaling={false}
            selectionColor={colors.primary}
            scrollEnabled={inputHeight >= maxInputHeight}
            onContentSizeChange={event => {
              const next = Math.max(
                minInputHeight,
                Math.min(maxInputHeight, event.nativeEvent.contentSize.height + 20),
              );
              if (Math.abs(next - inputHeight) > 1) setInputHeight(next);
            }}
            style={{
              minHeight: minInputHeight,
              height: inputHeight,
              maxHeight: maxInputHeight,
              paddingHorizontal: 10,
              paddingTop: 8,
              paddingBottom: 8,
              fontSize,
              lineHeight,
              color: colors.text,
              textAlignVertical: 'top',
            }}
          />
        )}

        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            gap: 2,
            marginTop: 2,
          }}
        >
          <IconButton
            icon="plus"
            accessibilityLabel={t('chat.add')}
            onPress={() => void pickAttachment()}
            disabled={picking || voiceActive}
            testID="chat.composer.add"
            size={20}
          />
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('chat.plan')}
            accessibilityState={{
              selected: state.planModeActive,
              disabled: state.planModePending || voiceActive,
            }}
            disabled={state.planModePending || voiceActive}
            onPress={() => void services.chat.setMode(!state.planModeActive).catch(() => undefined)}
            style={{
              minHeight: 44,
              paddingHorizontal: 10,
              justifyContent: 'center',
              borderRadius: 12,
              backgroundColor: state.planModeActive ? colors.primarySoft : 'transparent',
              borderWidth: 1,
              borderColor: state.planModeActive ? colors.primaryBorder : 'transparent',
              opacity: state.planModePending ? 0.5 : 1,
            }}
            testID="chat.composer.plan"
          >
            <AppText
              variant="caption"
              style={{
                color: state.planModeActive ? colors.primary : colors.secondary,
                fontWeight: state.planModeActive ? '600' : '400',
              }}
            >
              {t('chat.plan')}
            </AppText>
          </Pressable>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('chat.compact')}
            accessibilityState={{ disabled: compacting || voiceActive }}
            disabled={compacting || voiceActive}
            onPress={() => void compact()}
            style={{
              minHeight: 44,
              paddingHorizontal: 10,
              justifyContent: 'center',
              opacity: compacting ? 0.5 : 1,
            }}
            testID="chat.composer.compact"
          >
            <AppText variant="caption" tone="secondary">
              {compacting ? t('chat.compacting') : t('chat.compact')}
            </AppText>
          </Pressable>
          <View style={{ flex: 1 }} />
          {!voiceActive && state.busy && !hasContent && !state.submitting ? (
            <IconButton
              icon="stop"
              accessibilityLabel={t('chat.stop')}
              onPress={() => void services.chat.abort().catch(() => undefined)}
              testID="chat.composer.stop"
              color={colors.danger}
            />
          ) : !voiceActive && !hasContent && !state.busy ? (
            voiceSupported ? (
              <IconButton
                icon="mic"
                accessibilityLabel={t('chat.voice')}
                onPress={() => void startVoice()}
                testID="chat.composer.voice"
              />
            ) : (
              <Button
                label={t('chat.send')}
                icon="send"
                compact
                disabled
                testID="chat.composer.send"
              />
            )
          ) : (
            <Button
              label={
                state.busy
                  ? busyPolicy === 'now'
                    ? t('chat.steer')
                    : t('chat.addToQueue')
                  : t('chat.send')
              }
              icon="send"
              compact
              submitting={state.submitting}
              submittingLabel={t('action.saving')}
              disabled={!hasContent || state.submitting || voiceActive}
              onPress={() => void send()}
              testID="chat.composer.send"
            />
          )}
        </View>
      </View>
      <View style={{ alignItems: 'center', paddingTop: 4 }}>
        <AppText
          variant="caption"
          tone="tertiary"
          testID="chat.contextUsage"
        >
          {context != null
            ? t('chat.contextUsage', { percent: context })
            : t('chat.contextUnknown')}
        </AppText>
      </View>
    </View>
  );
}
