import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  BackHandler,
  FlatList,
  KeyboardAvoidingView,
  Platform,
  Pressable,
  RefreshControl,
  View,
  useWindowDimensions,
} from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useFocusEffect } from '@react-navigation/native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList, navigate } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import {
  allTasks,
  ChatEntry,
  contextPercent,
} from '../../core/chatDomain';
import { deriveTurnFooters } from '../../core/turnActions';
import { ScheduleRecord } from '../../core/models';
import { Screen, LoadingPane } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Hairline } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { TopBar } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { MessageRow } from './TurnComponents';
import {
  ApprovalPanel,
  PlanReviewPanel,
  QuestionPanel,
  QueuePanel,
  TaskStrip,
} from './ChatPanels';
import { ChatComposer } from './ChatComposer';
import { ChatDrawer } from './ChatDrawer';

type Props = NativeStackScreenProps<RootStackParamList, 'Chat'>;

export function ChatScreen({ navigation }: Props) {
  const services = useServices();
  const session = useCurrentSession();
  const chat = useStore(services.chat.store);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const listRef = useRef<FlatList<ChatEntry>>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [defaultCodeCollapsed, setDefaultCodeCollapsed] = useState(true);
  const [showBackToLatest, setShowBackToLatest] = useState(false);
  const atBottomRef = useRef(true);
  const userDraggingRef = useRef(false);
  const lastOffsetRef = useRef(0);
  const initialScrollDone = useRef<number | null>(null);

  useFocusEffect(
    useCallback(() => {
      let alive = true;
      services.settings
        .getSettings()
        .then(raw => {
          if (!alive) return;
          setDefaultCodeCollapsed(raw.codeBlockCollapsed !== false);
        })
        .catch(() => undefined);
      return () => {
        alive = false;
      };
    }, [services, session?.ref.generation]),
  );

  useEffect(() => {
    services.setOverlayVisible(drawerOpen);
    return () => {
      services.setOverlayVisible(false);
    };
  }, [drawerOpen, services]);

  useEffect(() => {
    const sub = BackHandler.addEventListener('hardwareBackPress', () => {
      if (drawerOpen) {
        setDrawerOpen(false);
        return true;
      }
      return false;
    });
    return () => sub.remove();
  }, [drawerOpen]);

  useEffect(() => {
    if (
      !chat.loadingHistory &&
      chat.entries.length > 0 &&
      initialScrollDone.current !== chat.streamGeneration
    ) {
      initialScrollDone.current = chat.streamGeneration;
      atBottomRef.current = true;
      requestAnimationFrame(() => {
        listRef.current?.scrollToEnd({ animated: false });
      });
    }
  }, [chat.loadingHistory, chat.entries.length, chat.streamGeneration]);

  const footers = useMemo(
    () =>
      deriveTurnFooters(
        chat.entries.map(entry => ({
          kind: entry.kind,
          id: entry.id,
          text: entry.kind === 'assistant' ? entry.text : undefined,
          live: entry.kind === 'assistant' ? entry.live : undefined,
          taskReports: entry.kind === 'assistant' ? entry.taskReports : undefined,
          thinking: entry.kind === 'assistant' ? entry.thinking : undefined,
          tools: entry.kind === 'assistant' ? entry.tools : undefined,
          durationMs: entry.kind === 'assistant' ? entry.durationMs : undefined,
        })),
      ),
    [chat.entries],
  );

  const tasks = useMemo(() => allTasks(chat), [chat.entries]);

  const scrollToLatest = useCallback((animated = true) => {
    atBottomRef.current = true;
    setShowBackToLatest(false);
    listRef.current?.scrollToEnd({ animated });
  }, []);

  const onScroll = useCallback((event: any) => {
    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
    const offset = contentOffset.y;
    const distance =
      contentSize.height - layoutMeasurement.height - offset;
    const atBottom = distance <= 48;
    if (offset < lastOffsetRef.current - 2 && distance > 48) {
      userDraggingRef.current = true;
    }
    lastOffsetRef.current = offset;
    atBottomRef.current = atBottom;
    setShowBackToLatest(!atBottom && distance > 48);
  }, []);

  const onContentSizeChange = useCallback(() => {
    if (atBottomRef.current && !userDraggingRef.current) {
      requestAnimationFrame(() => {
        listRef.current?.scrollToEnd({ animated: false });
      });
    }
  }, []);

  const empty = chat.entries.length === 0 && !chat.loadingHistory;
  const nodeLabel = session?.ref.label ?? t('common.notConnected');
  const sourceLabel = session ? t(`source.${session.ref.source}`) : '';
  const statusLine =
    chat.streamStatus === 'open'
      ? `${t('common.connected')}${sourceLabel ? ` · ${sourceLabel}` : ''}`
      : chat.streamStatus === 'reconnecting' || chat.streamStatus === 'connecting'
        ? t('common.reconnecting')
        : chat.streamStatus === 'forbidden'
          ? t('common.forbidden')
          : t('common.notConnected');

  const activeApproval = chat.approvals[0] ?? null;
  const activeQuestion = chat.questions[0] ?? null;
  const activePlanReview = chat.planReviews[0] ?? null;
  const horizontalPadding = window.width >= 768 ? 24 : 16;

  const renderItem = useCallback(
    ({ item }: { item: ChatEntry }) => (
      <View
        style={{
          width: '100%',
          maxWidth: 720,
          alignSelf: 'center',
        }}
      >
        <MessageRow
          entry={item}
          nodeLabel={nodeLabel}
          footer={footers[item.id]}
          defaultCodeCollapsed={defaultCodeCollapsed}
          onOpenTask={taskId => navigate('Task', { taskId })}
        />
      </View>
    ),
    [nodeLabel, footers, defaultCodeCollapsed],
  );

  const listHeader = (
    <View style={{ width: '100%', maxWidth: 720, alignSelf: 'center' }}>
      {chat.hasMore || chat.loadingOlder || (chat.historyError && chat.entries.length > 0) ? (
        <View style={{ alignItems: 'center', paddingVertical: 8 }}>
          {chat.loadingOlder ? (
            <AppText variant="caption" tone="secondary" testID="chat.history.loadingOlder">
              {t('chat.loadingOlder')}
            </AppText>
          ) : chat.hasMore ? (
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('chat.loadOlder')}
              onPress={() => void services.chat.loadOlder()}
              style={{
                minHeight: 44,
                paddingHorizontal: 12,
                justifyContent: 'center',
                borderRadius: 12,
              }}
              testID="chat.history.loadOlder"
            >
              <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
                {t('chat.loadOlder')}
              </AppText>
            </Pressable>
          ) : null}
          {chat.historyError && chat.entries.length > 0 ? (
            <Notice
              tone="error"
              message={chat.historyError}
              actionLabel={t('action.retry')}
              onAction={() => services.chat.retryHistory()}
              testID="chat.history.error"
            />
          ) : null}
        </View>
      ) : null}
    </View>
  );

  const listEmpty = () => {
    if (chat.loadingHistory || chat.historyError) return null;
    return (
      <View
        style={{
          width: '100%',
          maxWidth: 720,
          alignSelf: 'center',
          paddingTop: Math.max(48, window.height * 0.12),
          alignItems: 'center',
        }}
        testID="chat.empty"
      >
        <AppText variant="navTitle" style={{ textAlign: 'center' }}>
          {t('chat.emptyTitle')}
        </AppText>
        <View style={{ height: 16 }} />
        {[
          { key: 'chat.suggestionPlan', label: t('chat.suggestionPlan') },
          { key: 'chat.suggestionSummary', label: t('chat.suggestionSummary') },
        ].map(suggestion => (
          <Pressable
            key={suggestion.key}
            accessibilityRole="button"
            accessibilityLabel={suggestion.label}
            onPress={() => services.chat.updateDraft(suggestion.label)}
            style={{
              minHeight: 48,
              marginTop: 8,
              paddingHorizontal: 16,
              borderRadius: 16,
              borderWidth: 1,
              borderColor: colors.border,
              backgroundColor: colors.surface,
              flexDirection: 'row',
              alignItems: 'center',
              gap: 10,
              width: '100%',
              maxWidth: 420,
            }}
            testID={`chat.empty.${suggestion.key.split('.')[1]}`}
          >
            <AppText variant="formBody" style={{ flex: 1 }}>
              {suggestion.label}
            </AppText>
            <Icon name="chevron-right" size={18} color={colors.tertiary} />
          </Pressable>
        ))}
      </View>
    );
  };

  const promptPanel = activeApproval ? (
    <ApprovalPanel
      entry={activeApproval}
      count={chat.approvals.length}
      nodeLabel={nodeLabel}
    />
  ) : activeQuestion ? (
    <QuestionPanel entry={activeQuestion} count={chat.questions.length} />
  ) : activePlanReview ? (
    <PlanReviewPanel entry={activePlanReview} count={chat.planReviews.length} />
  ) : null;

  return (
    <Screen testID="chat.screen">
      <View
        style={{ flex: 1 }}
        pointerEvents={drawerOpen ? 'none' : 'auto'}
        accessibilityElementsHidden={drawerOpen}
        importantForAccessibility={drawerOpen ? 'no-hide-descendants' : 'auto'}
      >
        <TopBar
          title={nodeLabel}
          subtitle={statusLine}
          onMenu={() => setDrawerOpen(true)}
          onTitlePress={() => navigate('AccountDevices', { autoEnter: false })}
          titleAccessibilityLabel={`${nodeLabel} ${statusLine}`}
          bare
          testID="chat.topbar"
          right={
            <Pressable
              accessibilityRole="button"
              accessibilityLabel={t('chat.apps')}
              onPress={() => navigate('Apps')}
              hitSlop={4}
              style={{
                width: 48,
                height: 48,
                alignItems: 'center',
                justifyContent: 'center',
                borderRadius: 24,
              }}
              testID="chat.topbar.apps"
            >
              <Icon name="apps" size={22} color={colors.text} />
            </Pressable>
          }
        />
        <Hairline />
        {!chat.loadingHistory && chat.streamStatus !== 'open' && chat.streamStatus !== 'idle' ? (
          <View style={{ paddingHorizontal: 12, paddingTop: 8 }}>
            <Notice
              tone="warning"
              message={
                chat.streamStatus === 'forbidden'
                  ? t('common.forbidden')
                  : t('chat.reconnecting')
              }
              actionLabel={t('chat.connectionDetails')}
              onAction={() => navigate('AccountDevices', { autoEnter: false })}
              testID="chat.reconnectingBanner"
            />
          </View>
        ) : null}
        <KeyboardAvoidingView
          style={{ flex: 1 }}
          behavior={Platform.OS === 'ios' ? 'padding' : undefined}
        >
          <View style={{ flex: 1 }}>
            {chat.loadingHistory && chat.entries.length === 0 ? (
              <LoadingPane label={t('common.loading')} testID="chat.loading" />
            ) : (
              <View style={{ flex: 1 }}>
                <FlatList
                  ref={listRef}
                  testID="chat.list"
                  data={chat.entries}
                  keyExtractor={item => item.id}
                  renderItem={renderItem}
                  ListHeaderComponent={listHeader}
                  ListEmptyComponent={listEmpty}
                  contentContainerStyle={{
                    paddingHorizontal: horizontalPadding,
                    paddingTop: 12,
                    paddingBottom: 12,
                    flexGrow: empty ? 1 : undefined,
                  }}
                  onScroll={onScroll}
                  scrollEventThrottle={16}
                  onScrollBeginDrag={() => {
                    userDraggingRef.current = true;
                  }}
                  onMomentumScrollEnd={() => {
                    userDraggingRef.current = false;
                  }}
                  onScrollEndDrag={() => {
                    userDraggingRef.current = false;
                  }}
                  onContentSizeChange={onContentSizeChange}
                  maintainVisibleContentPosition={{ minIndexForVisible: 0 }}
                  keyboardShouldPersistTaps="handled"
                  keyboardDismissMode="on-drag"
                  refreshControl={
                    chat.historyError ? (
                      <RefreshControl
                        refreshing={chat.loadingHistory}
                        onRefresh={() => services.chat.retryHistory()}
                        tintColor={colors.primary}
                      />
                    ) : undefined
                  }
                />
                {showBackToLatest ? (
                  <Pressable
                    accessibilityRole="button"
                    accessibilityLabel={t('chat.backToLatest')}
                    onPress={() => scrollToLatest(true)}
                    style={{
                      position: 'absolute',
                      right: 16,
                      bottom: 12,
                      minHeight: 44,
                      paddingHorizontal: 14,
                      borderRadius: 22,
                      backgroundColor: colors.surface,
                      borderWidth: 1,
                      borderColor: colors.borderStrong,
                      flexDirection: 'row',
                      alignItems: 'center',
                      gap: 6,
                    }}
                    testID="chat.backToLatest"
                  >
                    <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
                      {t('chat.backToLatest')}
                    </AppText>
                    <Icon name="chevron-down" size={16} color={colors.primary} />
                  </Pressable>
                ) : null}
              </View>
            )}
          </View>

          <View
            style={{
              width: '100%',
              maxWidth: 696 + 24,
              alignSelf: 'center',
            }}
          >
            <TaskStrip tasks={tasks} />
            <QueuePanel queued={chat.queued} />
            {promptPanel ? (
              <View
                style={{
                  paddingBottom: Math.max(4, insets.bottom + 4),
                }}
              >
                {promptPanel}
              </View>
            ) : (
              <ChatComposer onSent={() => scrollToLatest(false)} />
            )}
          </View>
        </KeyboardAvoidingView>
      </View>
      <ChatDrawer
        visible={drawerOpen}
        onOpen={() => setDrawerOpen(true)}
        onClose={() => setDrawerOpen(false)}
      />
    </Screen>
  );
}

// Keep type import referenced for consumers.
export type { ScheduleRecord };
