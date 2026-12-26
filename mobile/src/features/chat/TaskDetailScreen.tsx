import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Pressable, ScrollView, View } from 'react-native';
import type { NativeStackScreenProps } from '@react-navigation/native-stack';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { RootStackParamList, navigate } from '../../app/navigation';
import { useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { allTasks, latestTodosFromPreview } from '../../core/chatDomain';
import { TaskPreviewPayload } from '../../core/models';
import { taskErrorKey } from '../../core/taskRepository';
import { Screen, LoadingPane, EmptyState } from '../../design/components/Screen';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline } from '../../design/components/Controls';
import { Notice, StatusLabel } from '../../design/components/Feedback';
import { SegmentedChoice } from '../../design/components/Field';
import { TopBar, ScreenHeaderHint } from '../../design/components/TopBar';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { Icon } from '../../design/icons';
import { AttachmentRow } from './TurnComponents';

type Props = NativeStackScreenProps<RootStackParamList, 'Task'>;

type ProcessTab = 'process' | 'result' | 'retries';

export function TaskDetailScreen({ navigation, route }: Props) {
  const { taskId, focusSeq } = route.params;
  const services = useServices();
  const session = useCurrentSession();
  const chat = useStore(services.chat.store);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const [preview, setPreview] = useState<TaskPreviewPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<unknown>(null);
  const [tab, setTab] = useState<ProcessTab>('process');
  const [checklistExpanded, setChecklistExpanded] = useState(false);
  const processY = useRef(0);
  const scrolledForFocus = useRef(false);
  const scrollRef = useRef<React.ComponentRef<typeof ScrollView>>(null);
  const generation = session?.ref.generation ?? 0;
  const taskState = useMemo(
    () => allTasks(chat).find(card => card.taskId === taskId),
    [chat.entries, taskId],
  );
  const liveSignature = useMemo(() => {
    const reports = chat.entries
      .filter(entry => entry.kind === 'assistant')
      .flatMap(entry => (entry.kind === 'assistant' ? entry.taskReports : []))
      .filter(report => report.taskId === taskId);
    const cards = chat.entries
      .filter(entry => entry.kind === 'assistant')
      .flatMap(entry => (entry.kind === 'assistant' ? entry.taskCards : []))
      .filter(card => card.taskId === taskId);
    return JSON.stringify({
      status: taskState?.status ?? '',
      cards: cards.map(card => [card.status, card.task]),
      reports: reports.map(report => [report.status, report.summary]),
    });
  }, [chat.entries, taskId, taskState?.status]);
  const loadedSignature = useRef<string | null>(null);

  const load = useCallback(
    async (silent = false) => {
      if (!Number.isInteger(taskId) || taskId <= 0) {
        setError(new Error('invalid_task'));
        setLoading(false);
        return;
      }
      if (!silent) setLoading(true);
      setError(null);
      try {
        const payload = await services.tasks.load(taskId);
        setPreview(payload);
        loadedSignature.current = liveSignature;
      } catch (err) {
        if (!silent) setError(err);
      } finally {
        if (!silent) setLoading(false);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [services, taskId, generation],
  );

  useEffect(() => {
    setPreview(null);
    scrolledForFocus.current = false;
    void load(false);
  }, [load]);

  useEffect(() => {
    if (!preview) return;
    if (chat.streamStatus === 'open') {
      void load(true);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.streamStatus]);

  useEffect(() => {
    if (!preview) return;
    if (loadedSignature.current != null && loadedSignature.current !== liveSignature) {
      void load(true);
    }
  }, [liveSignature, preview, load]);

  useEffect(() => {
    if (preview && focusSeq != null && !scrolledForFocus.current) {
      scrolledForFocus.current = true;
      requestAnimationFrame(() => {
        scrollRef.current?.scrollTo({
          y: Math.max(0, processY.current - 12),
          animated: false,
        });
      });
    }
  }, [preview, focusSeq]);

  const titleName = preview?.taskText?.split(/\r?\n/)[0]?.trim() || t('task.title', { id: taskId });
  const title = `${t('task.title', { id: taskId })} · ${titleName}`.slice(0, 48);
  const status = preview?.status || taskState?.status || '';
  const statusLabel = (value: string) => {
    if (value === 'running' || value === 'working') return t('chat.stepRunning');
    if (value === 'completed') return t('chat.stepDone');
    if (value === 'failed') return t('chat.stepFailed');
    if (value === 'waiting_user') return t('task.waitingAnswer');
    if (value === 'pending' || value === 'sleeping') return t('chat.stepPending');
    return value || t('common.unknown');
  };

  const todos = useMemo(
    () => (preview ? latestTodosFromPreview(preview.messages) : []),
    [preview],
  );
  const doneCount = todos.filter(todo => todo.status === 'completed').length;

  const processTools = useMemo(() => {
    if (!preview) return [];
    const tools: Array<{ id: string; name: string; content: string; isError: boolean }> = [];
    for (const message of preview.messages) {
      const rawTools = Array.isArray(message.tools) ? message.tools : [];
      for (const raw of rawTools) {
        if (!raw || typeof raw !== 'object') continue;
        const item = raw as Record<string, unknown>;
        const name = typeof item.name === 'string' ? item.name : '';
        if (!name || name === 'todo_write') continue;
        tools.push({
          id: typeof item.id === 'string' ? item.id : `tool-${tools.length}`,
          name,
          content: typeof item.content === 'string' ? item.content : '',
          isError: item.isError === true,
        });
      }
    }
    return tools;
  }, [preview]);

  const retryTools = processTools.filter(tool => tool.isError);
  const resultText = useMemo(() => {
    if (!preview) return '';
    for (let i = preview.messages.length - 1; i >= 0; i--) {
      const message = preview.messages[i];
      if (message.role === 'assistant' && typeof message.text === 'string' && message.text.trim()) {
        return message.text;
      }
    }
    return preview.summary || preview.taskText || '';
  }, [preview]);

  const deliverables = useMemo(() => {
    if (!preview) return [] as Array<{ path: string; description: string | null }>;
    const seen = new Set<string>();
    const list: Array<{ path: string; description: string | null }> = [];
    const add = (path: string, description?: string | null) => {
      if (!path || seen.has(path)) return;
      seen.add(path);
      list.push({ path, description: description ?? null });
    };
    preview.summaryFiles.forEach(file => add(file.path, file.description));
    for (const message of preview.messages) {
      const tools = Array.isArray(message.tools) ? message.tools : [];
      for (const raw of tools) {
        if (!raw || typeof raw !== 'object') continue;
        const item = raw as Record<string, unknown>;
        const details = (item.details ?? {}) as Record<string, unknown>;
        const files = Array.isArray(details.files) ? details.files : [];
        for (const file of files) {
          if (!file || typeof file !== 'object') continue;
          const f = file as Record<string, unknown>;
          if (typeof f.path === 'string') {
            add(f.path, typeof f.description === 'string' ? f.description : null);
          }
        }
      }
    }
    return list;
  }, [preview]);

  if (loading && !preview) {
    return (
      <Screen testID="task.screen">
        <TopBar
          title={t('task.title', { id: taskId })}
          onBack={() => navigation.goBack()}
          right={<ReadOnlyBadge />}
        />
        <LoadingPane label={t('common.loading')} testID="task.loading" />
      </Screen>
    );
  }

  if (!preview) {
    const key = error instanceof Error && error.message === 'invalid_task' ? 'task.noTask' : taskErrorKey(error);
    const forbidden = key === 'task.forbidden';
    return (
      <Screen testID="task.screen">
        <TopBar
          title={t('task.title', { id: taskId })}
          onBack={() => navigation.goBack()}
          right={<ReadOnlyBadge />}
        />
        <EmptyState
          title={t(key)}
          body={forbidden ? t('common.forbidden') : t('task.loadFailed')}
          testID="task.error"
          action={
            key !== 'task.noTask' && !forbidden ? (
              <Button
                label={t('action.retry')}
                onPress={() => void load(false)}
                testID="task.retry"
              />
            ) : undefined
          }
        />
      </Screen>
    );
  }

  const nodeLabel = session?.ref.label ?? t('common.notConnected');

  return (
    <Screen testID="task.screen">
      <TopBar
        title={title}
        onBack={() => navigation.goBack()}
        right={<ReadOnlyBadge />}
        testID="task.topbar"
      />
      <ScrollView
        ref={scrollRef}
        contentContainerStyle={{
          paddingHorizontal: 16,
          paddingBottom: insets.bottom + 24,
          maxWidth: 720,
          width: '100%',
          alignSelf: 'center',
        }}
      >
        <View style={{ paddingTop: 12, flexDirection: 'row', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
          <StatusLabel
            label={statusLabel(status)}
            tone={
              status === 'failed'
                ? 'danger'
                : status === 'running' || status === 'working'
                  ? 'primary'
                  : status === 'completed'
                    ? 'success'
                    : 'neutral'
            }
            testID="task.status"
          />
          <AppText variant="caption" tone="secondary">
            {nodeLabel}
          </AppText>
        </View>

        <Section title={t('task.summary')}>
          <AppText variant="formBody" selectable testID="task.summaryText">
            {preview.summary || preview.taskText || t('task.empty')}
          </AppText>
          {preview.summary && preview.taskText && preview.summary !== preview.taskText ? (
            <AppText variant="caption" tone="secondary" selectable style={{ marginTop: 6 }}>
              {preview.taskText}
            </AppText>
          ) : null}
        </Section>
        <Hairline />

        <View onLayout={event => (processY.current = event.nativeEvent.layout.y)}>
          <Section
            title={`${t('task.checklist')} ${doneCount} / ${todos.length}`}
            right={
              todos.length > 0 ? (
                <PressableText
                  label={checklistExpanded ? t('action.seeLess') : t('action.seeMore')}
                  onPress={() => setChecklistExpanded(value => !value)}
                  testID="task.checklist.toggle"
                />
              ) : null
            }
          >
            {todos.length === 0 ? (
              <AppText variant="caption" tone="tertiary">
                {t('task.empty')}
              </AppText>
            ) : checklistExpanded ? (
              <View style={{ gap: 6 }}>
                {todos.map(todo => (
                  <View key={todo.id} style={{ flexDirection: 'row', gap: 8, alignItems: 'flex-start' }}>
                    <Icon
                      name={todo.status === 'completed' ? 'check-circle' : 'circle'}
                      size={16}
                      color={todo.status === 'completed' ? colors.success : colors.tertiary}
                    />
                    <AppText
                      variant="formBody"
                      style={{
                        flex: 1,
                        textDecorationLine: todo.status === 'completed' ? 'line-through' : 'none',
                      }}
                    >
                      {todo.content}
                    </AppText>
                  </View>
                ))}
              </View>
            ) : (
              <AppText variant="caption" tone="secondary">
                {todos
                  .slice(0, 3)
                  .map(todo => `${todo.status === 'completed' ? '✓ ' : '○ '}${todo.content}`)
                  .join('  ')}
              </AppText>
            )}
          </Section>
        </View>

        <Hairline />
        <Section title={t('task.process')}>
          <SegmentedChoice
            testID="task.tabs"
            value={tab}
            onChange={setTab}
            options={[
              { value: 'process', label: t('task.process') },
              { value: 'result', label: t('task.result') },
              { value: 'retries', label: t('task.retries') },
            ]}
          />
          <View style={{ marginTop: 10 }}>
            {tab === 'process' ? (
              processTools.length === 0 ? (
                <AppText variant="caption" tone="tertiary">
                  {t('task.empty')}
                </AppText>
              ) : (
                <View style={{ gap: 8 }}>
                  {processTools.map(tool => (
                    <View
                      key={tool.id}
                      style={{
                        padding: 10,
                        borderRadius: 12,
                        backgroundColor: colors.surfaceStrong,
                      }}
                    >
                      <AppText variant="caption" weight="600">
                        {tool.name}
                      </AppText>
                      {tool.content ? (
                        <AppText variant="caption" tone="secondary" selectable numberOfLines={4}>
                          {tool.content}
                        </AppText>
                      ) : null}
                    </View>
                  ))}
                </View>
              )
            ) : tab === 'result' ? (
              <AppText variant="formBody" selectable testID="task.resultText">
                {resultText || t('task.empty')}
              </AppText>
            ) : retryTools.length === 0 ? (
              <AppText variant="caption" tone="tertiary">
                {t('task.empty')}
              </AppText>
            ) : (
              <View style={{ gap: 6 }}>
                {retryTools.map(tool => (
                  <Notice
                    key={tool.id}
                    tone="error"
                    message={`${tool.name}: ${tool.content || 'error'}`}
                  />
                ))}
              </View>
            )}
          </View>
        </Section>

        {preview.pendingQuestion ? (
          <>
            <Hairline />
            <Section title={t('task.waitingAnswer')}>
              <View
                style={{
                  padding: 10,
                  borderRadius: 12,
                  borderWidth: 1,
                  borderColor: colors.warning,
                  backgroundColor: colors.warningSoft,
                  gap: 6,
                }}
                testID="task.pendingQuestion"
              >
                {preview.pendingQuestion.questions.map((q, index) => (
                  <View key={q.id || index}>
                    <AppText variant="formBody" weight="600">
                      {q.question}
                    </AppText>
                    {q.options.map(option => (
                      <AppText key={option.label} variant="caption" tone="secondary">
                        · {option.label}
                      </AppText>
                    ))}
                  </View>
                ))}
              </View>
              <ScreenHeaderHint icon="info" text={t('task.waitingAnswerHint')} />
            </Section>
          </>
        ) : null}

        <Hairline />
        <Section title={t('task.deliverables')}>
          {deliverables.length === 0 ? (
            <AppText variant="caption" tone="tertiary">
              {t('task.empty')}
            </AppText>
          ) : (
            deliverables.map(file => (
              <View
                key={file.path}
                style={{
                  borderRadius: 12,
                  borderWidth: 1,
                  borderColor: colors.border,
                  backgroundColor: colors.surface,
                  marginBottom: 8,
                  overflow: 'hidden',
                }}
              >
                <AttachmentRow
                  name={file.path.split('/').pop() || file.path}
                  path={file.path}
                  description={file.description}
                  sourceType="task"
                  testID={`task.deliverable.${file.path}`}
                />
              </View>
            ))
          )}
        </Section>
      </ScrollView>
    </Screen>
  );
}

function ReadOnlyBadge() {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        marginRight: 8,
        paddingHorizontal: 8,
        paddingVertical: 3,
        borderRadius: 8,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surfaceStrong,
      }}
      testID="task.readOnly"
    >
      <AppText variant="caption" tone="secondary">
        {t('task.readOnly')}
      </AppText>
    </View>
  );
}

function PressableText({
  label,
  onPress,
  testID,
}: {
  label: string;
  onPress: () => void;
  testID?: string;
}) {
  const { colors } = useAppTheme();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      onPress={onPress}
      style={{ minHeight: 40, justifyContent: 'center', paddingHorizontal: 4 }}
      testID={testID}
    >
      <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
        {label}
      </AppText>
    </Pressable>
  );
}

function Section({
  title,
  right,
  children,
}: {
  title: string;
  right?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <View style={{ paddingVertical: 10 }}>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          justifyContent: 'space-between',
          marginBottom: 6,
        }}
      >
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
          {title}
        </AppText>
        {right}
      </View>
      {children}
    </View>
  );
}

// ensure navigation import used for tests via helper
void navigate;
