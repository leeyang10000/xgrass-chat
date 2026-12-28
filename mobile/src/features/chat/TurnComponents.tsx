import React, { useMemo, useState } from 'react';
import { Pressable, View } from 'react-native';
import {
  AssistantEntry,
  ChatEntry,
  CompactEntry,
  ReminderEntry,
  ToolUi,
  UserEntry,
} from '../../core/chatDomain';
import {
  PresentedFile,
  ScheduleRecord,
  TaskCard,
  TaskReportCard,
} from '../../core/models';
import { TurnFooterTarget, turnFootnoteLabel } from '../../core/turnActions';
import { humanFileSize, mimeForExtension } from '../../core/previewKind';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { AppText } from '../../design/components/AppText';
import { Button, FileRow, Hairline } from '../../design/components';
import { Icon } from '../../design/icons';
import { MarkdownView } from './MarkdownView';
import { useServices } from '../../app/AppContext';
import { navigate } from '../../app/navigation';
import { platformCopyText, platformShareText } from '../../platform/nativeBridge';

export function openPreviewSource(source: Parameters<ReturnType<typeof useServices>['preview']['registry']['register']>[0]) {
  const id = getRegistry().register(source);
  navigate('Preview', { sourceId: id });
}

let activeRegistry: ReturnType<typeof useServices>['preview']['registry'] | null = null;
export function setActivePreviewRegistry(registry: ReturnType<typeof useServices>['preview']['registry']) {
  activeRegistry = registry;
}
function getRegistry() {
  if (!activeRegistry) throw new Error('preview registry not ready');
  return activeRegistry;
}

function formatClock(ms: number | null, locale: string): string {
  if (ms == null) return '';
  try {
    const d = new Date(ms);
    return d.toLocaleTimeString(locale === 'en' ? 'en-US' : 'zh-CN', {
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    });
  } catch {
    return '';
  }
}

function splitFileSize(name: string): string {
  const ext = name.includes('.') ? `.${name.slice(name.lastIndexOf('.') + 1)}` : '';
  return ext;
}

export function AttachmentRow({
  name,
  size,
  path,
  sourceType = 'history',
  description,
  testID,
}: {
  name: string;
  size?: number | null;
  path: string;
  sourceType?: 'history' | 'presented' | 'task' | 'plan' | 'markdown' | 'user';
  description?: string | null;
  testID?: string;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const services = useServices();
  const open = () => {
    if (!path) return;
    const id = services.preview.registry.register({
      kind: 'node-attachment',
      id: `node:${path}`,
      displayName: name || path.split('/').pop() || t('chat.fileCard'),
      path,
      source: sourceType,
      size: size ?? null,
      mime: mimeForExtension(name) || null,
    });
    navigate('Preview', { sourceId: id });
  };
  return (
    <View
      style={{
        marginTop: 6,
        marginBottom: 4,
        borderRadius: 12,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        overflow: 'hidden',
        alignSelf: 'stretch',
      }}
    >
      <FileRow
        name={name}
        sizeLabel={size != null ? humanFileSize(size) : undefined}
        subtitle={description ?? undefined}
        onPress={path ? open : undefined}
        testID={testID}
        disabled={!path}
      />
    </View>
  );
}

function UserMessage({
  entry,
  onOpenPreview,
}: {
  entry: UserEntry;
  onOpenPreview: (source: any) => void;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  return (
    <View style={{ alignItems: 'flex-end', marginBottom: 16 }} testID={`chat.user.${entry.id}`}>
      {entry.attachments.length > 0 ? (
        <View style={{ alignSelf: 'stretch', maxWidth: '82%', marginLeft: '18%' }}>
          {entry.attachments.map((att, index) => (
            <Pressable
              key={`${att.name}-${index}`}
              accessibilityRole="button"
              accessibilityLabel={`${att.name}${att.size != null ? ` ${humanFileSize(att.size)}` : ''}`}
              disabled={!att.path}
              onPress={() => {
                if (!att.path) return;
                onOpenPreview({
                  kind: 'node-attachment',
                  id: `node:${att.path}`,
                  displayName: att.name || att.path.split('/').pop() || t('chat.fileCard'),
                  path: att.path,
                  source: 'user',
                  size: att.size,
                  mime: mimeForExtension(att.name) || null,
                });
              }}
              style={{
                borderRadius: 12,
                borderWidth: 1,
                borderColor: colors.border,
                backgroundColor: colors.surface,
                paddingHorizontal: 10,
                paddingVertical: 8,
                flexDirection: 'row',
                alignItems: 'center',
                gap: 8,
                marginBottom: 4,
              }}
            >
              <Icon name="file" size={18} color={colors.secondary} />
              <AppText variant="caption" numberOfLines={1} style={{ flex: 1 }}>
                {att.name}
              </AppText>
              {att.size != null ? (
                <AppText variant="caption" tone="secondary">
                  {humanFileSize(att.size)}
                </AppText>
              ) : null}
            </Pressable>
          ))}
        </View>
      ) : null}
      {entry.text ? (
        <View
          style={{
            maxWidth: '82%',
            borderRadius: 16,
            backgroundColor: colors.bubble,
            paddingHorizontal: 14,
            paddingVertical: 10,
          }}
        >
          <AppText variant="chatBody" selectable>
            {entry.text}
          </AppText>
        </View>
      ) : null}
      {entry.plan ? (
        <View
          style={{
            marginTop: 4,
            paddingHorizontal: 8,
            paddingVertical: 2,
            borderRadius: 8,
            borderWidth: 1,
            borderColor: colors.primaryBorder,
            backgroundColor: colors.primarySoft,
          }}
        >
          <AppText variant="caption" tone="primary">
            {t('chat.plan')}
          </AppText>
        </View>
      ) : null}
    </View>
  );
}

function statusText(status: string, t: (key: string) => string): string {
  if (status === 'completed' || status === 'done') return t('chat.stepDone');
  if (status === 'running' || status === 'working' || status === 'in_progress') return t('chat.stepRunning');
  if (status === 'failed' || status === 'error') return t('chat.stepFailed');
  if (status === 'waiting_user') return t('task.waitingAnswer');
  return t('chat.stepPending');
}

function ProcessBlock({ entry, nodeLabel }: { entry: AssistantEntry; nodeLabel: string }) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const hasThinking = entry.thinking.trim().length > 0;
  const tools = entry.tools;
  const hasProcess = hasThinking || tools.length > 0;
  if (!hasProcess) return null;
  const stepCount = tools.filter(tool => tool.name !== 'job').length + (hasThinking ? 1 : 0);
  const summary = entry.live
    ? t('chat.processRunning', { count: stepCount })
    : entry.error
      ? t('chat.processFailed', { count: stepCount })
      : t('chat.processDone', { count: stepCount });
  return (
    <View style={{ marginBottom: 6 }}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${expanded ? t('action.seeLess') : t('action.seeMore')} ${summary}`}
        onPress={() => setExpanded(value => !value)}
        style={{ minHeight: 44, flexDirection: 'row', alignItems: 'center', gap: 8 }}
        testID={`chat.process.${entry.id}.toggle`}
      >
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
          {expanded ? t('action.seeLess') : t('action.seeMore')}
        </AppText>
        <AppText variant="caption" tone="secondary" numberOfLines={1} style={{ flex: 1 }}>
          {summary}
        </AppText>
      </Pressable>
      {expanded ? (
        <View
          style={{
            borderRadius: 12,
            borderWidth: 1,
            borderColor: colors.border,
            backgroundColor: colors.surface,
            padding: 12,
            marginTop: 2,
            gap: 8,
            maxHeight: 320,
          }}
          testID={`chat.process.${entry.id}.details`}
        >
          {hasThinking ? (
            <View>
              <AppText variant="caption" tone="secondary" style={{ fontWeight: '600' }}>
                {t('chat.thinking')}
              </AppText>
              <AppText variant="caption" tone="secondary" selectable style={{ marginTop: 4 }}>
                {entry.thinking}
              </AppText>
            </View>
          ) : null}
          {tools.map((tool, index) => (
            <View key={`${tool.id}-${index}`}>
              {index > 0 || hasThinking ? <Hairline /> : null}
              <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8, marginTop: 4 }}>
                <AppText variant="caption" style={{ fontWeight: '600', flex: 1 }} numberOfLines={1}>
                  {tool.title || tool.name}
                </AppText>
                <AppText
                  variant="caption"
                  tone={tool.isError ? 'danger' : tool.running ? 'primary' : 'secondary'}
                >
                  {tool.running
                    ? t('chat.stepRunning')
                    : tool.isError
                      ? t('chat.stepFailed')
                      : t('chat.stepDone')}
                </AppText>
              </View>
              {tool.content ? (
                <AppText
                  variant="caption"
                  tone={tool.isError ? 'danger' : 'secondary'}
                  selectable
                  numberOfLines={4}
                  style={{ marginTop: 2 }}
                >
                  {tool.content}
                </AppText>
              ) : null}
              {tool.todos.length > 0 ? (
                <View style={{ marginTop: 4, gap: 2 }}>
                  {tool.todos.map(todo => (
                    <AppText key={todo.id} variant="caption" tone="secondary">
                      {todo.status === 'completed' ? '✓ ' : '○ '}
                      {todo.content}
                    </AppText>
                  ))}
                </View>
              ) : null}
            </View>
          ))}
          <AppText variant="caption" tone="tertiary">
            {nodeLabel}
          </AppText>
        </View>
      ) : null}
    </View>
  );
}

function PlanCardRow({ card }: { card: AssistantEntry['planCards'][number] }) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const services = useServices();
  const open = () => {
    let id: string;
    if (card.plan && card.plan.trim()) {
      id = services.preview.registry.register({
        kind: 'inline-text',
        id: `plan:${card.id}`,
        displayName: card.path?.split('/').pop() || `${card.title || 'plan'}.md`,
        text: card.plan,
        mime: 'text/markdown',
      });
    } else if (card.path) {
      id = services.preview.registry.register({
        kind: 'node-attachment',
        id: `node:${card.path}`,
        displayName: card.path.split('/').pop() || 'plan.md',
        path: card.path,
        source: 'plan',
        size: null,
        mime: 'text/markdown',
      });
    } else return;
    navigate('Preview', { sourceId: id });
  };
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${t('chat.planCard')} ${card.title}`}
      onPress={open}
      style={{
        marginTop: 8,
        borderRadius: 16,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        paddingHorizontal: 14,
        minHeight: 52,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 10,
      }}
      testID={`chat.plan.${card.id}`}
    >
      <Icon name="plan" size={20} color={colors.secondary} />
      <AppText variant="formBody" style={{ fontWeight: '500', flex: 1 }} numberOfLines={1}>
        {card.title}
      </AppText>
      <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
        {t('chat.viewFull')}
      </AppText>
    </Pressable>
  );
}

function TaskRow({ card, onOpenTask }: { card: TaskCard; onOpenTask: (id: number) => void }) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${t('chat.taskCard', { id: card.taskId })} ${card.title?.trim() || card.task}`}
      onPress={() => onOpenTask(card.taskId)}
      style={{
        marginTop: 8,
        borderRadius: 12,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        paddingHorizontal: 12,
        minHeight: 52,
        flexDirection: 'row',
        alignItems: 'center',
        gap: 10,
      }}
      testID={`chat.taskCard.${card.taskId}`}
    >
      <View
        style={{
          paddingHorizontal: 8,
          paddingVertical: 2,
          borderRadius: 8,
          backgroundColor: colors.surfaceStrong,
        }}
      >
        <AppText variant="caption" tone="secondary">
          {t('chat.taskCard', { id: card.taskId })}
        </AppText>
      </View>
      <AppText variant="formBody" style={{ flex: 1 }} numberOfLines={1}>
        {card.title?.trim() || card.task || card.subAgentName || `#${card.taskId}`}
      </AppText>
      <Icon name="chevron-right" size={18} color={colors.tertiary} />
    </Pressable>
  );
}

function TaskReportView({
  report,
  files,
  onOpenTask,
}: {
  report: TaskReportCard;
  files: PresentedFile[];
  onOpenTask: (id: number) => void;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  return (
    <View
      style={{
        marginTop: 8,
        borderRadius: 16,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        padding: 12,
      }}
      testID={`chat.taskReport.${report.taskId}`}
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${t('chat.taskReport')} ${report.shortTitle || report.task || report.title || ''}`}
        onPress={() => onOpenTask(report.taskId)}
        style={{ flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 32 }}
      >
        <View
          style={{
            paddingHorizontal: 8,
            paddingVertical: 2,
            borderRadius: 8,
            backgroundColor: report.status === 'failed' ? colors.dangerSoft : colors.successSoft,
          }}
        >
          <AppText
            variant="caption"
            style={{
              color: report.status === 'failed' ? colors.danger : colors.success,
              fontWeight: '600',
            }}
          >
            {statusText(report.status, t)}
          </AppText>
        </View>
        <AppText variant="formBody" style={{ fontWeight: '600', flex: 1 }} numberOfLines={1}>
          {report.shortTitle?.trim() || report.task || report.title || `#${report.taskId}`}
        </AppText>
        <Icon name="chevron-right" size={18} color={colors.tertiary} />
      </Pressable>
      {report.summary ? (
        <AppText variant="formBody" tone="secondary" style={{ marginTop: 6 }} selectable>
          {report.summary}
        </AppText>
      ) : null}
      {files.map(file => (
        <AttachmentRow
          key={file.path}
          name={file.path.split('/').pop() || file.path}
          path={file.path}
          description={file.description}
          sourceType="presented"
        />
      ))}
    </View>
  );
}

function ScheduleCard({
  schedule,
  prompt,
  occurrenceAt,
  showViewContent,
}: {
  schedule: ScheduleRecord;
  prompt?: string;
  occurrenceAt?: number | null;
  showViewContent?: boolean;
}) {
  const { colors } = useAppTheme();
  const { t, locale } = useI18n();
  const services = useServices();
  const time = formatClock(occurrenceAt ?? schedule.lastOccurrenceAt ?? schedule.nextAt ?? null, locale);
  const view = () => {
    const id = services.preview.registry.register({
      kind: 'inline-text',
      id: `reminder:${schedule.id}:${occurrenceAt ?? ''}`,
      displayName: `${schedule.title || t('chat.reminderTriggered')}.md`,
      text: prompt || schedule.prompt || schedule.title || '',
      mime: 'text/plain',
    });
    navigate('Preview', { sourceId: id });
  };
  return (
    <View
      style={{
        marginTop: 8,
        borderRadius: 16,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        padding: 12,
        gap: 4,
      }}
      testID={`chat.reminder.${schedule.id}`}
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <View
          style={{
            paddingHorizontal: 8,
            paddingVertical: 2,
            borderRadius: 8,
            backgroundColor: colors.warningSoft,
          }}
        >
          <AppText variant="caption" tone="warning" style={{ fontWeight: '600' }}>
            {t('chat.reminderTriggered')}
          </AppText>
        </View>
        <AppText variant="formBody" style={{ fontWeight: '600', flex: 1 }} numberOfLines={1}>
          {schedule.title || t('chat.reminderTriggered')}
        </AppText>
        {time ? (
          <AppText variant="caption" tone="secondary">
            {time}
          </AppText>
        ) : null}
      </View>
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <AppText variant="caption" tone="secondary" style={{ flex: 1 }}>
          {[schedule.frequency, schedule.timeZone].filter(Boolean).join(' · ')}
        </AppText>
        {showViewContent !== false ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('chat.reminderViewContent')}
            onPress={view}
            style={{ minHeight: 36, justifyContent: 'center', paddingHorizontal: 4 }}
            testID={`chat.reminder.${schedule.id}.view`}
          >
            <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
              {t('chat.reminderViewContent')}
            </AppText>
          </Pressable>
        ) : null}
      </View>
    </View>
  );
}

function TurnActions({
  target,
  onOpenFullText,
}: {
  target: TurnFooterTarget;
  onOpenFullText: () => void;
}) {
  const { colors } = useAppTheme();
  const { t, locale } = useI18n();
  const [copied, setCopied] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const copy = async () => {
    try {
      await platformCopyText(target.text);
      setCopied(true);
      setActionError(null);
      setTimeout(() => setCopied(false), 1400);
    } catch {
      setActionError(t('common.error'));
    }
  };
  const share = async () => {
    try {
      await platformShareText(target.text, t('appName'));
    } catch {
      setActionError(t('common.error'));
    }
  };
  const footnote = turnFootnoteLabel(target.durationMs, target.toolSteps, locale);
  return (
    <View style={{ marginTop: 4 }} testID={`chat.footer.${target.entryId}`}>
      <View
        style={{
          flexDirection: 'row',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: 2,
          minHeight: 44,
        }}
        accessibilityLabel={t('chat.messageActions')}
      >
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={copied ? t('action.copied') : t('action.copy')}
          onPress={() => void copy()}
          style={{ minHeight: 40, paddingHorizontal: 8, justifyContent: 'center' }}
          testID={`chat.action.copy.${target.entryId}`}
        >
          <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
            {copied ? t('action.copied') : t('action.copy')}
          </AppText>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t('action.share')}
          onPress={() => void share()}
          style={{ minHeight: 40, paddingHorizontal: 8, justifyContent: 'center' }}
          testID={`chat.action.share.${target.entryId}`}
        >
          <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
            {t('action.share')}
          </AppText>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t('action.fullText')}
          onPress={onOpenFullText}
          style={{ minHeight: 40, paddingHorizontal: 8, justifyContent: 'center' }}
          testID={`chat.action.fullText.${target.entryId}`}
        >
          <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
            {t('action.fullText')}
          </AppText>
        </Pressable>
        <View style={{ flex: 1 }} />
        {footnote ? (
          <AppText variant="caption" tone="tertiary" testID={`chat.footnote.${target.entryId}`}>
            {footnote}
          </AppText>
        ) : null}
      </View>
      {actionError ? (
        <AppText variant="caption" tone="danger">
          {actionError}
        </AppText>
      ) : null}
    </View>
  );
}

function AssistantMessage({
  entry,
  nodeLabel,
  footer,
  defaultCodeCollapsed,
  onOpenTask,
  onOpenPreview,
}: {
  entry: AssistantEntry;
  nodeLabel: string;
  footer?: TurnFooterTarget;
  defaultCodeCollapsed: boolean;
  onOpenTask: (taskId: number) => void;
  onOpenPreview: (source: any) => void;
}) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  return (
    <View style={{ marginBottom: 24 }} testID={`chat.assistant.${entry.id}`}>
      <ProcessBlock entry={entry} nodeLabel={nodeLabel} />
      {entry.retryText ? (
        <AppText variant="caption" tone="warning" style={{ marginBottom: 4 }}>
          {entry.retryText}
        </AppText>
      ) : null}
      {entry.text ? (
        <MarkdownView
          text={entry.text}
          entryId={entry.id}
          defaultCodeCollapsed={defaultCodeCollapsed}
          testID={`chat.markdown.${entry.id}`}
        />
      ) : null}
      {entry.live && !entry.text && entry.tools.length === 0 && !entry.thinking ? (
        <AppText variant="caption" tone="tertiary">
          {t('chat.emptyAssistant')}
        </AppText>
      ) : null}
      {entry.error ? (
        <View
          style={{
            marginTop: 6,
            padding: 10,
            borderRadius: 12,
            backgroundColor: colors.dangerSoft,
          }}
        >
          <AppText variant="caption" tone="danger" selectable>
            {entry.error}
          </AppText>
        </View>
      ) : null}
      {entry.notice ? (
        <AppText variant="caption" tone="secondary" style={{ marginTop: 4 }}>
          {entry.notice}
        </AppText>
      ) : null}
      {entry.planCards.map(card => (
        <PlanCardRow key={card.id} card={card} />
      ))}
      {entry.taskCards.map(card => (
        <TaskRow key={card.taskId} card={card} onOpenTask={onOpenTask} />
      ))}
      {entry.taskReports.map(report => (
        <TaskReportView
          key={`${report.taskId}-${report.title ?? ''}`}
          report={report}
          files={entry.presented}
          onOpenTask={onOpenTask}
        />
      ))}
      {entry.taskReports.length === 0
        ? entry.presented.map(file => (
            <AttachmentRow
              key={file.path}
              name={file.path.split('/').pop() || file.path}
              path={file.path}
              description={file.description}
              sourceType="presented"
              testID={`chat.presented.${file.path}`}
            />
          ))
        : null}
      {entry.cards.map(schedule => (
        <ScheduleCard key={schedule.id} schedule={schedule} showViewContent={false} />
      ))}
      {footer ? (
        <TurnActions
          target={footer}
          onOpenFullText={() => navigate('FullText', { entryId: entry.id })}
        />
      ) : null}
    </View>
  );
}

export interface MessageRowProps {
  entry: ChatEntry;
  nodeLabel: string;
  footer?: TurnFooterTarget;
  defaultCodeCollapsed: boolean;
  onOpenTask: (taskId: number) => void;
}

export const MessageRow = React.memo(function MessageRow({
  entry,
  nodeLabel,
  footer,
  defaultCodeCollapsed,
  onOpenTask,
}: MessageRowProps) {
  const services = useServices();
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const onOpenPreview = (source: any) => {
    const id = services.preview.registry.register(source);
    navigate('Preview', { sourceId: id });
  };
  if (entry.kind === 'user') {
    return <UserMessage entry={entry} onOpenPreview={onOpenPreview} />;
  }
  if (entry.kind === 'assistant') {
    return (
      <AssistantMessage
        entry={entry}
        nodeLabel={nodeLabel}
        footer={footer}
        defaultCodeCollapsed={defaultCodeCollapsed}
        onOpenTask={onOpenTask}
        onOpenPreview={onOpenPreview}
      />
    );
  }
  if (entry.kind === 'compact') {
    return (
      <View
        style={{
          marginVertical: 16,
          flexDirection: 'row',
          alignItems: 'center',
          gap: 8,
        }}
        testID={`chat.compact.${entry.id}`}
      >
        <View style={{ flex: 1, height: 1, backgroundColor: colors.border }} />
        <AppText variant="caption" tone="secondary">
          {t('chat.compacted')}
        </AppText>
        {entry.live ? (
          <AppText variant="caption" tone="tertiary">
            {t('chat.compacting')}
          </AppText>
        ) : entry.summary ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={t('chat.compactSummary')}
            onPress={() => {
              const id = services.preview.registry.register({
                kind: 'inline-text',
                id: `compact:${entry.id}`,
                displayName: 'summary.md',
                text: entry.summary,
                mime: 'text/markdown',
              });
              navigate('Preview', { sourceId: id });
            }}
            style={{ minHeight: 36, justifyContent: 'center', paddingHorizontal: 4 }}
            testID={`chat.compact.${entry.id}.summary`}
          >
            <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
              {t('chat.compactSummary')}
            </AppText>
          </Pressable>
        ) : null}
        <View style={{ flex: 1, height: 1, backgroundColor: colors.border }} />
      </View>
    );
  }
  if (entry.kind === 'reminder') {
    return (
      <View style={{ marginBottom: 16 }}>
        <ScheduleCard
          schedule={entry.schedule}
          prompt={entry.prompt}
          occurrenceAt={entry.occurrenceAt}
        />
      </View>
    );
  }
  if (entry.kind === 'job') {
    return (
      <View style={{ marginBottom: 12 }}>
        <AppText variant="caption" tone="secondary">
          {entry.label} · {entry.status}
        </AppText>
      </View>
    );
  }
  return null;
});

// re-export design primitives used by tests
export { Button };
