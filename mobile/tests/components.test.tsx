import React from 'react';
import AsyncStorage from '@react-native-async-storage/async-storage';
import { fireEvent, render, waitFor } from '@testing-library/react-native';
import { AppThemeProvider, useAppTheme } from '../src/design/ThemeProvider';
import { ServicesProvider } from '../src/app/AppContext';
import { AppServices } from '../src/app/services';
import { PlatformCapabilities } from '../src/core/models';
import { MemoryPrefsStore, MemorySecureStore } from '../src/core/secureStore';
import { MockTransport } from './support/mockTransport';
import { Button } from '../src/design/components/Controls';
import { Field, SegmentedChoice, SwitchControl } from '../src/design/components/Field';
import { SettingRow } from '../src/design/components/SettingRow';
import { ConfirmDialog, FileRow, Sheet, StatusLabel } from '../src/design/components/Feedback';
import { TopBar } from '../src/design/components/TopBar';
import { AppText } from '../src/design/components/AppText';
import { Screen } from '../src/design/components/Screen';
import { ApprovalPanel, PlanReviewPanel, QuestionPanel } from '../src/features/chat/ChatPanels';
import { MarkdownView, resetFenceExpansionForTests } from '../src/features/chat/MarkdownView';
import { MessageRow } from '../src/features/chat/TurnComponents';
import { ChatComposer } from '../src/features/chat/ChatComposer';
import { AppearanceScreen } from '../src/features/settings/AppearanceScreen';
import { NotificationsScreen } from '../src/features/settings/NotificationsScreen';

const activeServices: AppServices[] = [];

function makeServices(transport = new MockTransport()) {
  const caps: PlatformCapabilities = {
    platform: 'android',
    appVersion: '0.1.0',
    buildNumber: '1',
    buildType: 'debug',
    applicationId: 'top.xgrass.chat',
    serverUrl: 'http://127.0.0.1:3100',
    relayWebOrigin: 'https://chat.example.com',
    hasNativeTransport: false,
    hasLanDiscovery: false,
    hasNotifications: false,
    hasVoice: false,
    hasRemotePush: false,
    hasPdfRenderer: false,
    deviceId: 'android-test',
    pushProvider: 'none',
    pushToken: null,
  };
  const services = new AppServices({
    capabilities: caps,
    secure: new MemorySecureStore(),
    prefs: new MemoryPrefsStore(),
    transport,
    getLocale: () => 'zh',
    now: () => 1000,
  });
  activeServices.push(services);
  return services;
}

afterEach(async () => {
  for (const service of activeServices.splice(0)) service.dispose();
  resetFenceExpansionForTests();
});

async function wrap(ui: React.ReactElement, services = makeServices()) {
  return render(
    <AppThemeProvider initialPreference={{ locale: 'zh', mode: 'light', palette: 'neutral', fontSize: 16 }}>
      <ServicesProvider services={services}>{ui}</ServicesProvider>
    </AppThemeProvider>,
  );
}

describe('design system components', () => {
  test('Button disables interaction, shows submitting label and respects accessibility', async () => {
    const onPress = jest.fn();
    const { getByTestId, getByText } = await wrap(
      <Button label="保存" testID="btn" onPress={onPress} disabled />,
    );
    await fireEvent.press(getByTestId('btn'));
    expect(onPress).not.toHaveBeenCalled();
    expect(getByTestId('btn').props.accessibilityState.disabled).toBe(true);

    const second = await wrap(
      <Button label="保存" testID="btn2" onPress={onPress} submitting submittingLabel="正在保存…" />,
    );
    expect(second.getByText('正在保存…')).toBeTruthy();
    await fireEvent.press(second.getByTestId('btn2'));
    expect(onPress).not.toHaveBeenCalled();
  });

  test('Field shows error below input and toggles password visibility', async () => {
    const onChangeText = jest.fn();
    const { getByTestId, getByLabelText } = await wrap(
      <>
        <Field label="代理地址" value="" onChangeText={onChangeText} error="请输入完整地址" testID="field" />
        <Field label="密码" value="secret" onChangeText={onChangeText} secret testID="secret" />
      </>,
    );
    expect(getByTestId('field.error').props.children).toBe('请输入完整地址');
    const input = getByTestId('field');
    expect(input.props.accessibilityLabel).toBe('代理地址');
    await fireEvent.changeText(input, 'abc');
    expect(onChangeText).toHaveBeenCalledWith('abc');
    expect(getByTestId('secret').props.secureTextEntry).toBe(true);
    await fireEvent.press(getByLabelText('显示'));
    expect(getByTestId('secret').props.secureTextEntry).toBe(false);
  });

  test('SegmentedChoice, SwitchControl, SettingRow, StatusLabel and FileRow expose state', async () => {
    const onChange = jest.fn();
    const { getByTestId, getByLabelText } = await wrap(
      <>
        <SegmentedChoice
          testID="seg"
          value="a"
          onChange={onChange}
          options={[
            { value: 'a', label: 'A' },
            { value: 'b', label: 'B' },
          ]}
        />
        <SwitchControl value={false} onValueChange={jest.fn()} accessibilityLabel="开关" testID="sw" />
        <SettingRow title="模型" value="当前模型" onPress={jest.fn()} testID="row" />
        <StatusLabel label="已连接" tone="success" testID="status" />
        <FileRow name="a-very-long-file-name.pdf" sizeLabel="1.2 MB" onPress={jest.fn()} testID="file" />
      </>,
    );
    expect(getByTestId('seg.a').props.accessibilityState.checked).toBe(true);
    await fireEvent.press(getByTestId('seg.b'));
    expect(onChange).toHaveBeenCalledWith('b');
    expect(getByTestId('sw').props.accessibilityState.checked).toBe(false);
    expect(getByLabelText('模型 当前模型')).toBeTruthy();
    expect(getByTestId('status').props.accessibilityLabel).toBe('已连接');
    expect(getByTestId('file').props.accessibilityLabel).toContain('a-very-long-file-name.pdf');
  });

  test('ConfirmDialog and Sheet show content and support cancel/confirm/close', async () => {
    const onConfirm = jest.fn();
    const onCancel = jest.fn();
    const onClose = jest.fn();
    const { getByTestId, getByText } = await wrap(
      <>
        <ConfirmDialog
          visible
          title="删除“工作室”？"
          body="仅清除本机保存的凭据"
          confirmLabel="删除记录"
          destructive
          onConfirm={onConfirm}
          onCancel={onCancel}
          testID="dialog"
        />
        <Sheet visible title="队列" onClose={onClose} testID="sheet">
          <AppText variant="formBody">条目</AppText>
        </Sheet>
      </>,
    );
    expect(getByText('删除“工作室”？')).toBeTruthy();
    expect(getByText('仅清除本机保存的凭据')).toBeTruthy();
    await fireEvent.press(getByTestId('dialog.cancel'));
    expect(onCancel).toHaveBeenCalled();
    await fireEvent.press(getByTestId('dialog.confirm'));
    expect(onConfirm).toHaveBeenCalled();
    expect(getByText('条目')).toBeTruthy();
    await fireEvent.press(getByTestId('sheet.close'));
    expect(onClose).toHaveBeenCalled();
  });

  test('Screen and TopBar provide accessible navigation controls', async () => {
    const onBack = jest.fn();
    const onAction = jest.fn();
    const { getByTestId, getByLabelText } = await wrap(
      <Screen testID="screen">
        <TopBar
          title="外观"
          onBack={onBack}
          actions={[{ icon: 'refresh', label: '刷新', onPress: onAction, testID: 'refresh' }]}
          testID="bar"
        />
        <AppText variant="chatBody">正文</AppText>
      </Screen>,
    );
    expect(getByTestId('screen')).toBeTruthy();
    expect(getByLabelText('返回')).toBeTruthy();
    await fireEvent.press(getByTestId('bar.back'));
    expect(onBack).toHaveBeenCalled();
    await fireEvent.press(getByTestId('refresh'));
    expect(onAction).toHaveBeenCalled();
  });

  test('Theme provider ignores a stored palette but preserves mode and font size', async () => {
    jest.mocked(AsyncStorage.getItem).mockResolvedValueOnce(
      JSON.stringify({ mode: 'dark', palette: 'forest', fontSize: 14 }),
    );
    const Probe = () => {
      const { preference, colors, type, systemFontScale } = useAppTheme();
      return (
        <AppText testID="probe" variant="chatBody">
          {`${preference.palette}|${colors.canvas}|${preference.fontSize}|${type.chatBody.fontSize}|${systemFontScale}`}
        </AppText>
      );
    };
    const { getByTestId } = await wrap(<Probe />);
    await waitFor(() => expect(getByTestId('probe').props.children).toMatch(/^neutral\|#0A0A0A\|14\|14\|\d+(\.\d+)?$/));
  });
});

describe('chat panels and markdown', () => {
  test('ApprovalPanel hides always option unless rememberable, toggles primary label and guards errors', async () => {
    const services = makeServices();
    const base = {
      requestId: 'r1',
      toolName: 'write',
      permissions: 'fs.write',
      justification: '需要写入报告',
      command: 'echo hi',
      rememberable: true,
    };
    const screen = await wrap(
      <ApprovalPanel entry={base} count={2} nodeLabel="工作室 Mac" />,
      services,
    );
    expect(screen.getByText('还有 1 项')).toBeTruthy();
    expect(screen.getByText('需要写入报告')).toBeTruthy();
    expect(screen.getByText('允许一次')).toBeTruthy();
    await fireEvent.press(screen.getByTestId('chat.approval.details.toggle'));
    expect(screen.getByTestId('chat.approval.details')).toBeTruthy();
    expect(screen.getByText(/echo hi/)).toBeTruthy();
    await fireEvent.press(screen.getByTestId('chat.approval.remember'));
    expect(screen.getByTestId('chat.approval.allow').props.accessibilityLabel).toBe('总是允许');
    await fireEvent.press(screen.getByTestId('chat.approval.allow'));
    await waitFor(() => expect(screen.getByTestId('chat.approval.error')).toBeTruthy());
    expect(screen.queryByTestId('chat.approval.remember')).toBeTruthy();

    const second = await wrap(
      <ApprovalPanel entry={{ ...base, rememberable: false, requestId: 'r2' }} count={1} nodeLabel="工作室 Mac" />,
      services,
    );
    expect(second.queryByTestId('chat.approval.remember')).toBeNull();
  });

  test('QuestionPanel supports multi-select, free text and error recovery', async () => {
    const services = makeServices();
    const entry = {
      requestId: 'q1',
      questions: [
        {
          id: 'q1',
          question: '请选择目标平台（多选）',
          header: null,
          multiSelect: true,
          options: [{ label: 'Android', description: null }, { label: 'iOS', description: null }],
        },
      ],
    };
    const { getByTestId, getByText } = await wrap(<QuestionPanel entry={entry} count={1} />, services);
    await fireEvent.press(getByTestId('chat.question.q1.option.Android'));
    await fireEvent.press(getByTestId('chat.question.q1.option.iOS'));
    expect(getByTestId('chat.question.q1.option.Android').props.accessibilityState.checked).toBe(true);
    await fireEvent.changeText(getByTestId('chat.question.q1.other'), '其他说明');
    await fireEvent.press(getByTestId('chat.question.submit'));
    await waitFor(() => expect(getByTestId('chat.question.error')).toBeTruthy());
    expect(getByText('操作失败')).toBeTruthy();
  });

  test('PlanReviewPanel edits feedback, validates empty feedback and keeps draft on failure', async () => {
    const services = makeServices();
    const entry = { requestId: 'p1', plan: '# 计划\n\n1. A\n2. B\n3. C\n4. D\n5. E\n6. F', title: '双端验收计划', path: null };
    const { getByTestId, getByText, queryByTestId } = await wrap(
      <PlanReviewPanel entry={entry} count={1} />,
      services,
    );
    expect(getByText('双端验收计划')).toBeTruthy();
    expect(getByTestId('chat.planReview.viewFull')).toBeTruthy();
    await fireEvent.press(getByTestId('chat.planReview.requestChanges'));
    expect(getByTestId('chat.planReview.feedback')).toBeTruthy();
    await fireEvent.press(getByTestId('chat.planReview.submitFeedback'));
    await waitFor(() => expect(getByTestId('chat.planReview.error')).toBeTruthy());
    expect(getByText('此项为必填')).toBeTruthy();
    await fireEvent.press(getByTestId('chat.planReview.back'));
    expect(queryByTestId('chat.planReview.feedback')).toBeNull();
    await fireEvent.press(getByTestId('chat.planReview.approve'));
    await waitFor(() => expect(getByTestId('chat.planReview.error')).toBeTruthy());
  });

  test('MarkdownView renders tables/lists/quotes and collapses long code with stable expansion', async () => {
    const services = makeServices();
    const markdown = '# 标题\n\n- [x] 完成\n- [ ] 待办\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n```ts\nline1\nline2\nline3\nline4\nline5\n```\n\n[外链](https://example.test)';
    const { getByTestId, getByText, queryByText } = await wrap(
      <MarkdownView text={markdown} entryId="m1" defaultCodeCollapsed />,
      services,
    );
    expect(getByText('标题')).toBeTruthy();
    expect(getByText('完成')).toBeTruthy();
    expect(getByText('待办')).toBeTruthy();
    expect(getByText('A')).toBeTruthy();
    expect(queryByText(/line5/)).toBeNull();
    expect(getByTestId('markdown.code.0')).toBeTruthy();
    await fireEvent.press(getByTestId('markdown.code.0.toggle'));
    expect(queryByText(/line5/)).toBeTruthy();
    await fireEvent.press(getByTestId('markdown.code.0.preview'));
    expect(services.preview.registry.get('fence:m1:0')).not.toBeNull();
  });

  test('MessageRow renders user bubble, task cards, files and footer actions', async () => {
    const services = makeServices();
    const onOpenTask = jest.fn();
    const userEntry: any = {
      kind: 'user',
      id: 'u1',
      text: '帮我整理',
      timestamp: 1,
      attachments: [{ name: '需求.md', path: '/workspace/需求.md', size: 8192, previewUrl: null }],
      reminder: null,
      plan: true,
      serverId: 's1',
    };
    const assistantEntry: any = {
      kind: 'assistant',
      id: 'a1',
      timestamp: 1,
      thinking: '',
      thinkingRunning: false,
      text: '三项重点如下',
      tools: [{ id: 't1', name: 'read', title: null, args: {}, content: '', isError: false, running: false, todos: [] }],
      planCards: [{ id: 'plan-1', title: '移动验收计划.md', path: null, plan: '# P' }],
      taskCards: [{ taskId: 17, sessionId: null, subAgentId: 1, subAgentName: '', classId: 1, className: '', task: '核对接口', status: 'running', capability: null, capabilityApp: null }],
      taskReports: [],
      presented: [{ path: '/workspace/验收报告.pdf', description: '报告' }],
      cards: [],
      error: null,
      stopReason: 'stop',
      durationMs: 2000,
      live: false,
      finalized: true,
      retryText: null,
      notice: null,
    };
    const footer = { entryId: 'a1', text: '三项重点如下', durationMs: 2000, toolSteps: 1, hasProcess: true };
    const { getByTestId, getByText } = await wrap(
      <>
        <MessageRow entry={userEntry} nodeLabel="工作室 Mac" defaultCodeCollapsed onOpenTask={onOpenTask} />
        <MessageRow entry={assistantEntry} nodeLabel="工作室 Mac" defaultCodeCollapsed footer={footer} onOpenTask={onOpenTask} />
      </>,
      services,
    );
    expect(getByText('帮我整理')).toBeTruthy();
    expect(getByText('需求.md')).toBeTruthy();
    expect(getByText('三项重点如下')).toBeTruthy();
    await fireEvent.press(getByTestId('chat.taskCard.17'));
    expect(onOpenTask).toHaveBeenCalledWith(17);
    expect(getByTestId('chat.action.copy.a1')).toBeTruthy();
    expect(getByTestId('chat.action.share.a1')).toBeTruthy();
    expect(getByTestId('chat.action.fullText.a1')).toBeTruthy();
    expect(getByTestId('chat.footnote.a1')).toBeTruthy();
    expect(getByText('移动验收计划.md')).toBeTruthy();
  });

  test('MessageRow renders a completed task report as one compact row without summary body', async () => {
    const services = makeServices();
    const onOpenTask = jest.fn();
    const summary = '这是一整篇不应出现在主会话卡片里的天气报告正文。';
    const reportEntry: any = {
      kind: 'assistant',
      id: 'r1',
      timestamp: 1,
      thinking: '',
      thinkingRunning: false,
      text: '',
      tools: [],
      planCards: [],
      taskCards: [],
      taskReports: [{
        taskId: 7,
        sessionId: null,
        subAgentId: 1,
        subAgentName: 'snake',
        task: '查西安明天天气',
        shortTitle: '查西安明天天气',
        title: '西安天气',
        summary,
        citations: [],
        status: 'completed',
      }],
      presented: [],
      cards: [],
      error: null,
      stopReason: 'stop',
      durationMs: 1000,
      live: false,
      finalized: true,
      retryText: null,
      notice: null,
    };
    const { getByTestId, getByText, queryByText } = await wrap(
      <MessageRow entry={reportEntry} nodeLabel="工作室 Mac" defaultCodeCollapsed onOpenTask={onOpenTask} />,
      services,
    );
    expect(getByTestId('chat.taskReport.7')).toBeTruthy();
    expect(getByText('查西安明天天气')).toBeTruthy();
    expect(queryByText(summary)).toBeNull();
    await fireEvent.press(getByText('查西安明天天气'));
    expect(onOpenTask).toHaveBeenCalledWith(7);
  });

  test('ChatComposer shows disabled send without voice, enables with draft and shows unknown context', async () => {
    const services = makeServices();
    const { getByTestId, queryByTestId } = await wrap(<ChatComposer />, services);
    expect(getByTestId('chat.composer.send').props.accessibilityState.disabled).toBe(true);
    expect(queryByTestId('chat.composer.voice')).toBeNull();
    await fireEvent.changeText(getByTestId('chat.composer.input'), 'hello');
    expect(services.chat.store.getSnapshot().draft).toBe('hello');
    expect(getByTestId('chat.composer.send').props.accessibilityState.disabled).toBe(false);
    expect(getByTestId('chat.contextUsage').props.children).toBe('上下文 --');
  });
});

describe('settings local screens', () => {
  test('AppearanceScreen changes theme and font size locally without palette chips', async () => {
    const services = makeServices();
    const navigation = { goBack: jest.fn() } as any;
    const route = { key: 'appearance', name: 'Appearance', params: undefined } as any;
    const { getByTestId, queryByTestId } = await wrap(
      <AppearanceScreen navigation={navigation} route={route} />,
      services,
    );
    expect(getByTestId('appearance.font.value').props.children).toBe(16);
    expect(queryByTestId('appearance.palettes')).toBeNull();
    await fireEvent.press(getByTestId('appearance.font.increase'));
    await waitFor(() => expect(getByTestId('appearance.font.value').props.children).toBe(17));
    await fireEvent.press(getByTestId('appearance.theme.dark'));
    await waitFor(() => expect(getByTestId('appearance.theme.dark').props.accessibilityState.checked).toBe(true));
  });

  test('NotificationsScreen toggles device-local settings and shows platform hints', async () => {
    const services = makeServices();
    const navigation = { goBack: jest.fn() } as any;
    const route = { key: 'notifications', name: 'Notifications', params: undefined } as any;
    const { getByTestId } = await wrap(
      <NotificationsScreen navigation={navigation} route={route} />,
      services,
    );
    expect(getByTestId('notifications.permissionStatus').props.accessibilityLabel).toBe('未授权');
    await fireEvent(getByTestId('notifications.enabled'), 'valueChange', false);
    await waitFor(() => expect(services.notifications.settings.getSnapshot().enabled).toBe(false));
    await fireEvent(getByTestId('notifications.androidBackground'), 'valueChange', true);
    await waitFor(() => expect(services.notifications.settings.getSnapshot().androidBackground).toBe(true));
    expect(getByTestId('notifications.androidBackground')).toBeTruthy();
  });
});
