import React, { useMemo, useState } from 'react';
import { Pressable, ScrollView, TextInput, View } from 'react-native';
import { ApprovalAsk, PlanReviewAsk, QuestionAsk, TaskCard } from '../../core/models';
import { QueuedMessage } from '../../core/chatDomain';
import { useServices } from '../../app/AppContext';
import { navigate } from '../../app/navigation';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { AppText } from '../../design/components/AppText';
import { Button, Hairline, IconButton } from '../../design/components/Controls';
import { Notice } from '../../design/components/Feedback';
import { Icon } from '../../design/icons';
import { humanFileSize } from '../../core/previewKind';

export function ApprovalPanel({
  entry,
  count,
  nodeLabel,
}: {
  entry: ApprovalAsk;
  count: number;
  nodeLabel: string;
}) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const [expanded, setExpanded] = useState(false);
  const [always, setAlways] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const detailLines = [
    entry.justification,
    entry.permissions ? `权限：${entry.permissions}` : '',
    entry.command ? `命令：${entry.command}` : '',
  ].filter(Boolean);

  const answer = async (allowed: boolean) => {
    if (submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      const ok = await services.chat.answerApproval(
        entry.requestId,
        allowed,
        allowed && entry.rememberable ? always : false,
      );
      if (!ok) {
        setError(t('chat.approvalExpired'));
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <View
      style={{
        marginHorizontal: 12,
        marginBottom: 8,
        borderRadius: 24,
        borderWidth: 1.5,
        borderColor: colors.primaryBorder,
        backgroundColor: colors.surface,
        padding: 14,
      }}
      testID="chat.approval.panel"
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <AppText variant="navTitle" style={{ flex: 1 }}>
          {t('chat.approvalTitle')}
        </AppText>
        {count > 1 ? (
          <AppText variant="caption" tone="secondary">
            {t('chat.approvalMore', { count: count - 1 })}
          </AppText>
        ) : null}
      </View>
      <AppText variant="caption" tone="secondary" style={{ marginTop: 4 }}>
        {nodeLabel} · {entry.toolName || t('chat.approvalTitle')}
      </AppText>
      {entry.justification ? (
        <AppText variant="formBody" style={{ marginTop: 8 }} selectable>
          {entry.justification}
        </AppText>
      ) : null}
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={expanded ? t('action.seeLess') : t('action.seeMore')}
        onPress={() => setExpanded(value => !value)}
        style={{ flexDirection: 'row', alignItems: 'center', gap: 6, minHeight: 44 }}
        testID="chat.approval.details.toggle"
      >
        <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
          {expanded ? t('action.seeLess') : t('action.seeMore')}
        </AppText>
        <AppText variant="caption" tone="secondary" style={{ flex: 1 }} numberOfLines={1}>
          {entry.permissions || entry.toolName}
        </AppText>
        <Icon name={expanded ? 'chevron-up' : 'chevron-down'} size={16} color={colors.secondary} />
      </Pressable>
      {expanded ? (
        <View
          style={{
            borderRadius: 12,
            backgroundColor: colors.codeBg,
            padding: 10,
            gap: 4,
            marginBottom: 6,
          }}
          testID="chat.approval.details"
        >
          {detailLines.length ? (
            detailLines.map((line, index) => (
              <AppText key={index} variant="caption" selectable>
                {line}
              </AppText>
            ))
          ) : (
            <AppText variant="caption" tone="secondary">
              {entry.toolName}
            </AppText>
          )}
        </View>
      ) : null}
      {entry.rememberable ? (
        <Pressable
          accessibilityRole="checkbox"
          accessibilityLabel={t('chat.approvalAlways')}
          accessibilityState={{ checked: always }}
          onPress={() => setAlways(value => !value)}
          style={{ flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 44 }}
          testID="chat.approval.remember"
        >
          <View
            style={{
              width: 20,
              height: 20,
              borderRadius: 5,
              borderWidth: 1.5,
              borderColor: always ? colors.primary : colors.borderStrong,
              backgroundColor: always ? colors.primary : colors.surface,
              alignItems: 'center',
              justifyContent: 'center',
            }}
          >
            {always ? <Icon name="check" size={14} color={colors.onPrimary} /> : null}
          </View>
          <AppText variant="formBody">{t('chat.approvalAlways')}</AppText>
        </Pressable>
      ) : null}
      {error ? (
        <View style={{ marginBottom: 6 }}>
          <Notice tone="error" message={error} testID="chat.approval.error" />
        </View>
      ) : null}
      <View
        style={{
          flexDirection: 'row',
          justifyContent: 'flex-end',
          gap: 8,
          flexWrap: 'wrap',
          marginTop: 6,
        }}
      >
        <Button
          variant="secondary"
          label={t('chat.approvalDeny')}
          onPress={() => void answer(false)}
          disabled={submitting}
          testID="chat.approval.deny"
        />
        <Button
          label={always ? t('chat.approvalAlwaysAllow') : t('chat.approvalAllowOnce')}
          onPress={() => void answer(true)}
          submitting={submitting}
          submittingLabel={t('action.saving')}
          testID="chat.approval.allow"
        />
      </View>
    </View>
  );
}

export function QuestionPanel({
  entry,
  count,
}: {
  entry: QuestionAsk;
  count: number;
}) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const [selected, setSelected] = useState<Record<string, string[]>>({});
  const [others, setOthers] = useState<Record<string, string>>({});
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const toggleOption = (questionId: string, label: string, multi: boolean) => {
    setSelected(prev => {
      const current = prev[questionId] ?? [];
      if (multi) {
        return {
          ...prev,
          [questionId]: current.includes(label)
            ? current.filter(item => item !== label)
            : [...current, label],
        };
      }
      return { ...prev, [questionId]: current.includes(label) ? [] : [label] };
    });
  };

  const submit = async () => {
    if (submitting) return;
    setSubmitting(true);
    setError(null);
    try {
      const answers = entry.questions.map(question => {
        const selectedValues = selected[question.id] ?? [];
        const other = (others[question.id] ?? '').trim();
        return {
          id: question.id,
          selected: [...selectedValues, ...(other ? [other] : [])],
        };
      });
      const ok = await services.chat.answerQuestion(entry.requestId, answers);
      if (!ok) setError(t('common.error'));
    } finally {
      setSubmitting(false);
    }
  };

  const cancel = async () => {
    if (submitting) return;
    setSubmitting(true);
    try {
      await services.chat.cancelQuestion(entry.requestId);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <View
      style={{
        marginHorizontal: 12,
        marginBottom: 8,
        borderRadius: 24,
        borderWidth: 1.5,
        borderColor: colors.primaryBorder,
        backgroundColor: colors.surface,
        padding: 14,
      }}
      testID="chat.question.panel"
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <AppText variant="navTitle" style={{ flex: 1 }}>
          {t('chat.questionTitle')}
        </AppText>
        {count > 1 ? (
          <AppText variant="caption" tone="secondary">
            {t('chat.approvalMore', { count: count - 1 })}
          </AppText>
        ) : null}
      </View>
      <ScrollView style={{ maxHeight: 300, marginTop: 8 }} nestedScrollEnabled>
        {entry.questions.map(question => {
          const current = selected[question.id] ?? [];
          return (
            <View key={question.id} style={{ marginBottom: 14 }}>
              <AppText variant="formBody" style={{ fontWeight: '600' }}>
                {question.question}
              </AppText>
              {question.header ? (
                <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
                  {question.header}
                </AppText>
              ) : null}
              <View style={{ marginTop: 6, gap: 6 }}>
                {question.options.map(option => {
                  const active = current.includes(option.label);
                  return (
                    <Pressable
                      key={option.label}
                      accessibilityRole={question.multiSelect ? 'checkbox' : 'radio'}
                      accessibilityLabel={option.label}
                      accessibilityState={{ checked: active }}
                      onPress={() =>
                        toggleOption(question.id, option.label, question.multiSelect)
                      }
                      style={{
                        minHeight: 46,
                        borderRadius: 10,
                        borderWidth: 1.5,
                        borderColor: active ? colors.primary : colors.borderStrong,
                        backgroundColor: active ? colors.primarySoft : colors.surface,
                        paddingHorizontal: 12,
                        paddingVertical: 8,
                        flexDirection: 'row',
                        alignItems: 'center',
                        gap: 8,
                      }}
                      testID={`chat.question.${question.id}.option.${option.label}`}
                    >
                      <Icon
                        name={active ? 'check' : 'circle'}
                        size={16}
                        color={active ? colors.primary : colors.tertiary}
                      />
                      <View style={{ flex: 1 }}>
                        <AppText variant="formBody">{option.label}</AppText>
                        {option.description ? (
                          <AppText variant="caption" tone="secondary">
                            {option.description}
                          </AppText>
                        ) : null}
                      </View>
                    </Pressable>
                  );
                })}
                <TextInput
                  testID={`chat.question.${question.id}.other`}
                  accessibilityLabel={t('chat.questionOther')}
                  value={others[question.id] ?? ''}
                  onChangeText={text =>
                    setOthers(prev => ({ ...prev, [question.id]: text }))
                  }
                  placeholder={t('chat.questionOther')}
                  placeholderTextColor={colors.tertiary}
                  multiline
                  allowFontScaling={false}
                  style={{
                    minHeight: 48,
                    borderRadius: 12,
                    borderWidth: 1.5,
                    borderColor: colors.border,
                    backgroundColor: colors.inputBg,
                    paddingHorizontal: 12,
                    paddingVertical: 8,
                    color: colors.text,
                  }}
                />
              </View>
            </View>
          );
        })}
      </ScrollView>
      {error ? (
        <View style={{ marginBottom: 6 }}>
          <Notice tone="error" message={error} testID="chat.question.error" />
        </View>
      ) : null}
      <View
        style={{
          flexDirection: 'row',
          justifyContent: 'flex-end',
          gap: 8,
          flexWrap: 'wrap',
          marginTop: 6,
        }}
      >
        <Button
          variant="secondary"
          label={t('chat.questionCancel')}
          onPress={() => void cancel()}
          disabled={submitting}
          testID="chat.question.cancel"
        />
        <Button
          label={t('chat.questionSubmit')}
          onPress={() => void submit()}
          submitting={submitting}
          submittingLabel={t('action.saving')}
          testID="chat.question.submit"
        />
      </View>
    </View>
  );
}

export function PlanReviewPanel({
  entry,
  count,
}: {
  entry: PlanReviewAsk;
  count: number;
}) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const [editing, setEditing] = useState(false);
  const [feedback, setFeedback] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const previewLines = useMemo(
    () =>
      entry.plan
        .split(/\r?\n/)
        .map(line => line.trim())
        .filter(Boolean)
        .slice(0, 5)
        .join('\n'),
    [entry.plan],
  );

  const openFull = () => {
    const id = services.preview.registry.register({
      kind: 'inline-text',
      id: `planreview:${entry.requestId}`,
      displayName: `${entry.title || 'plan'}.md`,
      text: entry.plan,
      mime: 'text/markdown',
    });
    navigate('Preview', { sourceId: id });
  };

  const respond = async (approved: boolean, withFeedback?: string) => {
    if (submitting) return;
    if (!approved && withFeedback != null && !withFeedback.trim()) {
      setError(t('common.required'));
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      const ok = await services.chat.answerPlanReview(
        entry.requestId,
        approved,
        withFeedback ?? null,
      );
      if (!ok) setError(t('common.error'));
      else if (!approved) {
        setEditing(false);
        setFeedback('');
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <View
      style={{
        marginHorizontal: 12,
        marginBottom: 8,
        borderRadius: 24,
        borderWidth: 1.5,
        borderColor: colors.primaryBorder,
        backgroundColor: colors.surface,
        padding: 14,
      }}
      testID="chat.planReview.panel"
    >
      <View style={{ flexDirection: 'row', alignItems: 'center', gap: 8 }}>
        <AppText variant="navTitle" style={{ flex: 1 }}>
          {t('chat.planReviewTitle')}
        </AppText>
        {count > 1 ? (
          <AppText variant="caption" tone="secondary">
            {t('chat.approvalMore', { count: count - 1 })}
          </AppText>
        ) : null}
      </View>
      <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
        {t('chat.planReviewTitle')} · Markdown
      </AppText>
      <AppText variant="formBody" style={{ fontWeight: '600', marginTop: 6 }}>
        {entry.title || t('chat.planReviewTitle')}
      </AppText>
      <View
        style={{
          marginTop: 6,
          padding: 10,
          borderRadius: 12,
          backgroundColor: colors.codeBg,
        }}
      >
        <AppText variant="caption" tone="secondary" numberOfLines={6}>
          {previewLines}
        </AppText>
      </View>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={t('chat.viewFull')}
        onPress={openFull}
        style={{ minHeight: 40, justifyContent: 'center', alignSelf: 'flex-start' }}
        testID="chat.planReview.viewFull"
      >
        <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
          {t('chat.viewFull')}
        </AppText>
      </Pressable>
      {editing ? (
        <View style={{ marginTop: 4 }}>
          <AppText variant="label" tone="secondary" style={{ marginBottom: 4 }}>
            {t('chat.planReviewFeedback')}
          </AppText>
          <TextInput
            testID="chat.planReview.feedback"
            accessibilityLabel={t('chat.planReviewFeedback')}
            value={feedback}
            onChangeText={text => {
              setFeedback(text);
              setError(null);
            }}
            placeholder={t('chat.planReviewFeedback')}
            placeholderTextColor={colors.tertiary}
            multiline
            allowFontScaling={false}
            style={{
              minHeight: 84,
              borderRadius: 12,
              borderWidth: 1.5,
              borderColor: error ? colors.danger : colors.border,
              backgroundColor: colors.inputBg,
              paddingHorizontal: 12,
              paddingVertical: 8,
              color: colors.text,
              textAlignVertical: 'top',
            }}
          />
        </View>
      ) : null}
      {error ? (
        <View style={{ marginTop: 6 }}>
          <Notice tone="error" message={error} testID="chat.planReview.error" />
        </View>
      ) : null}
      <View
        style={{
          flexDirection: 'row',
          justifyContent: 'flex-end',
          gap: 8,
          flexWrap: 'wrap',
          marginTop: 8,
        }}
      >
        {editing ? (
          <>
            <Button
              variant="secondary"
              label={t('chat.planReviewBack')}
              onPress={() => {
                setEditing(false);
                setError(null);
              }}
              disabled={submitting}
              testID="chat.planReview.back"
            />
            <Button
              label={t('chat.planReviewSubmitFeedback')}
              onPress={() => void respond(false, feedback)}
              submitting={submitting}
              submittingLabel={t('action.saving')}
              testID="chat.planReview.submitFeedback"
            />
          </>
        ) : (
          <>
            <Button
              variant="secondary"
              label={t('chat.planReviewRequestChanges')}
              onPress={() => setEditing(true)}
              disabled={submitting}
              testID="chat.planReview.requestChanges"
            />
            <Button
              label={t('chat.planReviewApprove')}
              onPress={() => void respond(true)}
              submitting={submitting}
              submittingLabel={t('action.saving')}
              testID="chat.planReview.approve"
            />
          </>
        )}
      </View>
    </View>
  );
}

export function QueuePanel({ queued }: { queued: QueuedMessage[] }) {
  const services = useServices();
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const [expanded, setExpanded] = useState(true);
  if (queued.length === 0) return null;
  return (
    <View
      style={{
        marginHorizontal: 12,
        marginBottom: 6,
        borderRadius: 16,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        paddingHorizontal: 12,
        paddingVertical: 6,
      }}
      testID="chat.queue.panel"
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={t('chat.queued', { count: queued.length })}
        onPress={() => setExpanded(value => !value)}
        style={{ flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 36 }}
        testID="chat.queue.toggle"
      >
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', flex: 1 }}>
          {t('chat.queued', { count: queued.length })}
        </AppText>
        <Icon name={expanded ? 'chevron-up' : 'chevron-down'} size={16} color={colors.secondary} />
      </Pressable>
      {expanded
        ? queued.map((message, index) => (
            <View
              key={message.id}
              style={{ flexDirection: 'row', alignItems: 'center', minHeight: 44, gap: 8 }}
              testID={`chat.queue.${message.id}`}
            >
              <AppText variant="caption" tone="tertiary" style={{ minWidth: 16 }}>
                {index + 1}
              </AppText>
              <AppText variant="formBody" numberOfLines={1} style={{ flex: 1 }}>
                {message.text ||
                  message.attachments.map(att => att.name).join(', ') ||
                  t('chat.emptyAssistant')}
              </AppText>
              {message.attachments.length > 0 && message.text ? (
                <AppText variant="caption" tone="secondary">
                  {humanFileSize(message.attachments.reduce((sum, a) => sum + a.size, 0))}
                </AppText>
              ) : null}
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={t('chat.removeQueued')}
                onPress={() => services.chat.removeQueued(message.id)}
                style={{ minHeight: 40, justifyContent: 'center', paddingHorizontal: 6 }}
                testID={`chat.queue.${message.id}.remove`}
              >
                <AppText variant="caption" style={{ color: colors.primary, fontWeight: '600' }}>
                  {t('chat.removeQueued')}
                </AppText>
              </Pressable>
            </View>
          ))
        : null}
    </View>
  );
}

export function TaskStrip({ tasks }: { tasks: TaskCard[] }) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const [expanded, setExpanded] = useState(false);
  const active = tasks.filter(task =>
    ['pending', 'running', 'waiting_user', 'sleeping'].includes(task.status),
  );
  if (active.length === 0) return null;
  const statusLabel = (status: string) => {
    if (status === 'running' || status === 'working') return t('chat.stepRunning');
    if (status === 'waiting_user') return t('task.waitingAnswer');
    if (status === 'failed') return t('chat.stepFailed');
    if (status === 'completed') return t('chat.stepDone');
    return t('chat.stepPending');
  };
  return (
    <View
      style={{
        marginHorizontal: 12,
        marginBottom: 6,
        borderRadius: 16,
        borderWidth: 1,
        borderColor: colors.border,
        backgroundColor: colors.surface,
        paddingHorizontal: 12,
        paddingVertical: 4,
      }}
      testID="chat.tasks.panel"
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={t('chat.runningTasks', { count: active.length })}
        onPress={() => setExpanded(value => !value)}
        style={{ flexDirection: 'row', alignItems: 'center', gap: 8, minHeight: 40 }}
        testID="chat.tasks.toggle"
      >
        <AppText variant="caption" tone="secondary" style={{ fontWeight: '600', flex: 1 }}>
          {t('chat.runningTasks', { count: active.length })}
        </AppText>
        <AppText variant="caption" tone="secondary">
          {expanded ? t('action.seeLess') : t('action.seeMore')}
        </AppText>
        <Icon name="chevron-right" size={16} color={colors.tertiary} />
      </Pressable>
      {expanded
        ? active.map(card => (
            <Pressable
              key={card.taskId}
              accessibilityRole="button"
              accessibilityLabel={`${t('chat.taskCard', { id: card.taskId })} ${card.task}`}
              onPress={() => navigate('Task', { taskId: card.taskId })}
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                minHeight: 48,
                gap: 8,
                borderTopWidth: 1,
                borderTopColor: colors.border,
              }}
              testID={`chat.tasks.row.${card.taskId}`}
            >
              <AppText variant="formBody" numberOfLines={1} style={{ flex: 1 }}>
                {card.task || card.subAgentName || `#${card.taskId}`}
              </AppText>
              <AppText variant="caption" tone="secondary">
                {statusLabel(card.status)}
              </AppText>
              <Icon name="chevron-right" size={16} color={colors.tertiary} />
            </Pressable>
          ))
        : null}
    </View>
  );
}

// Keep unused imports referenced to avoid accidental tree-shaking of design tokens in tests.
void Hairline;
void IconButton;
