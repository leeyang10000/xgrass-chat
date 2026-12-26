import React from 'react';
import {
  Modal,
  Pressable,
  ScrollView,
  StyleProp,
  View,
  ViewStyle,
  Animated,
  useWindowDimensions,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useAppTheme } from '../ThemeProvider';
import { RADII, SPACING } from '../tokens';
import { AppText } from './AppText';
import { Button, IconButton } from './Controls';
import { Icon, IconName } from '../icons';
import { useI18n } from '../i18n';
import { useMotion } from '../motion';

export type StatusTone = 'neutral' | 'success' | 'warning' | 'danger' | 'primary';

export function StatusLabel({
  label,
  tone = 'neutral',
  testID,
  dot = true,
}: {
  label: string;
  tone?: StatusTone;
  testID?: string;
  dot?: boolean;
}) {
  const { colors } = useAppTheme();
  const color =
    tone === 'success'
      ? colors.success
      : tone === 'warning'
        ? colors.warning
        : tone === 'danger'
          ? colors.danger
          : tone === 'primary'
            ? colors.primary
            : colors.secondary;
  return (
    <View
      testID={testID}
      style={{ flexDirection: 'row', alignItems: 'center', gap: 6 }}
      accessibilityLabel={label}
    >
      {dot ? (
        <View
          style={{ width: 7, height: 7, borderRadius: 4, backgroundColor: color }}
        />
      ) : null}
      <AppText variant="caption" style={{ color }}>
        {label}
      </AppText>
    </View>
  );
}

export type NoticeTone = 'info' | 'warning' | 'error' | 'success';

export function Notice({
  tone = 'info',
  message,
  actionLabel,
  onAction,
  testID,
  icon,
}: {
  tone?: NoticeTone;
  message: string;
  actionLabel?: string;
  onAction?: () => void;
  testID?: string;
  icon?: IconName;
}) {
  const { colors } = useAppTheme();
  const color =
    tone === 'error'
      ? colors.danger
      : tone === 'warning'
        ? colors.warning
        : tone === 'success'
          ? colors.success
          : colors.primary;
  const bg =
    tone === 'error'
      ? colors.dangerSoft
      : tone === 'warning'
        ? colors.warningSoft
        : tone === 'success'
          ? colors.successSoft
          : colors.primarySoft;
  const iconName: IconName =
    icon ?? (tone === 'error' ? 'alert' : tone === 'warning' ? 'alert' : tone === 'success' ? 'check-circle' : 'info');
  return (
    <View
      testID={testID}
      accessibilityRole={tone === 'error' ? 'alert' : undefined}
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        gap: 8,
        paddingHorizontal: 12,
        paddingVertical: 10,
        borderRadius: RADII.md,
        backgroundColor: bg,
        borderWidth: 1,
        borderColor: colors.border,
      }}
    >
      <Icon name={iconName} size={18} color={color} />
      <AppText variant="caption" style={{ color: colors.text, flex: 1 }}>
        {message}
      </AppText>
      {actionLabel && onAction ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={actionLabel}
          onPress={onAction}
          style={{ minHeight: 36, justifyContent: 'center', paddingHorizontal: 6 }}
        >
          <AppText variant="caption" style={{ color, fontWeight: '600' }}>
            {actionLabel}
          </AppText>
        </Pressable>
      ) : null}
    </View>
  );
}

export function SkeletonBlock({
  height = 16,
  width = '100%',
  radius = RADII.sm,
}: {
  height?: number;
  width?: number | `${number}%`;
  radius?: number;
}) {
  const { colors } = useAppTheme();
  return (
    <View
      style={{
        height,
        width,
        borderRadius: radius,
        backgroundColor: colors.surfaceStrong,
      }}
    />
  );
}

export interface SheetProps {
  visible: boolean;
  onClose: () => void;
  title?: string;
  children: React.ReactNode;
  testID?: string;
  footer?: React.ReactNode;
  /** Bottom sheets slide from bottom over 220ms; dialogs use fade. */
  scroll?: boolean;
}

export function Sheet({
  visible,
  onClose,
  title,
  children,
  testID,
  footer,
  scroll = true,
}: SheetProps) {
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const { t } = useI18n();
  const { reducedMotion, durations } = useMotion();
  const slide = React.useRef(new Animated.Value(visible ? 0 : 1)).current;
  const [rendered, setRendered] = React.useState(visible);

  React.useEffect(() => {
    if (visible) setRendered(true);
    const duration = visible
      ? reducedMotion
        ? Math.min(100, durations.sheetIn)
        : durations.sheetIn
      : reducedMotion
        ? Math.min(80, durations.sheetOut)
        : durations.sheetOut;
    Animated.timing(slide, {
      toValue: visible ? 0 : 1,
      duration,
      useNativeDriver: true,
    }).start(({ finished }) => {
      if (finished && !visible) setRendered(false);
    });
  }, [visible, reducedMotion, durations, slide]);

  const window = useWindowDimensions();
  if (!rendered && !visible) return null;
  const body = (
    <>
      {title ? (
        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            paddingLeft: 20,
            paddingRight: 8,
            paddingTop: 12,
            paddingBottom: 4,
          }}
        >
          <AppText variant="navTitle" style={{ flex: 1 }}>
            {title}
          </AppText>
          <IconButton
            icon="close"
            accessibilityLabel={t('action.close')}
            onPress={onClose}
            testID={testID ? `${testID}.close` : undefined}
          />
        </View>
      ) : null}
      {scroll ? (
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={{ paddingBottom: 12 }}
          style={{ maxHeight: Math.max(240, window.height * 0.68) }}
        >
          {children}
        </ScrollView>
      ) : (
        <View style={{ maxHeight: Math.max(240, window.height * 0.68) }}>
          {children}
        </View>
      )}
      {footer ? (
        <View
          style={{
            paddingHorizontal: 16,
            paddingTop: 8,
            paddingBottom: Math.max(16, insets.bottom + 8),
            borderTopWidth: 1,
            borderTopColor: colors.border,
            flexDirection: 'row',
            flexWrap: 'wrap',
            justifyContent: 'flex-end',
            gap: 8,
          }}
        >
          {footer}
        </View>
      ) : (
        <View style={{ height: Math.max(16, insets.bottom + 8) }} />
      )}
    </>
  );
  return (
    <Modal
      visible={visible || rendered}
      transparent
      animationType="none"
      onRequestClose={onClose}
      statusBarTranslucent
    >
      <View style={{ flex: 1, justifyContent: 'flex-end' }}>
        <Animated.View
          style={{
            ...StyleSheetAbsoluteFill,
            backgroundColor: colors.overlay,
            opacity: slide.interpolate({ inputRange: [0, 1], outputRange: [1, 0] }),
          }}
        >
          <Pressable
            accessibilityLabel={t('action.close')}
            onPress={onClose}
            style={{ flex: 1 }}
          />
        </Animated.View>
        <Animated.View
          testID={testID}
          accessibilityViewIsModal
          style={{
            backgroundColor: colors.surface,
            borderTopLeftRadius: RADII.xl,
            borderTopRightRadius: RADII.xl,
            borderWidth: 1,
            borderColor: colors.border,
            transform: [
              {
                translateY: slide.interpolate({
                  inputRange: [0, 1],
                  outputRange: [0, reducedMotion ? 0 : 32],
                }),
              },
            ],
            opacity: slide.interpolate({
              inputRange: [0, 1],
              outputRange: [1, reducedMotion ? 1 : 0.7],
            }),
          }}
        >
          {body}
        </Animated.View>
      </View>
    </Modal>
  );
}

const StyleSheetAbsoluteFill = {
  position: 'absolute' as const,
  left: 0,
  right: 0,
  top: 0,
  bottom: 0,
};

export interface ConfirmDialogProps {
  visible: boolean;
  title: string;
  body: string;
  confirmLabel: string;
  cancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
  destructive?: boolean;
  submitting?: boolean;
  testID?: string;
  extraAction?: { label: string; onPress: () => void };
}

export function ConfirmDialog({
  visible,
  title,
  body,
  confirmLabel,
  cancelLabel,
  onConfirm,
  onCancel,
  destructive = false,
  submitting = false,
  testID = 'confirm',
  extraAction,
}: ConfirmDialogProps) {
  const { colors } = useAppTheme();
  const { t } = useI18n();
  const { reducedMotion, durations } = useMotion();
  const scale = React.useRef(new Animated.Value(visible ? 1 : 0.98)).current;
  const opacity = React.useRef(new Animated.Value(visible ? 1 : 0)).current;
  React.useEffect(() => {
    if (!visible) return;
    Animated.parallel([
      Animated.timing(opacity, {
        toValue: 1,
        duration: reducedMotion ? Math.min(80, durations.dialog) : durations.dialog,
        useNativeDriver: true,
      }),
      Animated.timing(scale, {
        toValue: 1,
        duration: reducedMotion ? Math.min(80, durations.dialog) : durations.dialog,
        useNativeDriver: true,
      }),
    ]).start();
  }, [visible, reducedMotion, durations, opacity, scale]);
  return (
    <Modal
      visible={visible}
      transparent
      animationType="none"
      onRequestClose={onCancel}
      statusBarTranslucent
    >
      <View
        style={{
          flex: 1,
          backgroundColor: colors.overlay,
          alignItems: 'center',
          justifyContent: 'center',
          padding: 20,
        }}
      >
        <Animated.View
          testID={testID}
          accessibilityViewIsModal
          style={{
            width: '100%',
            maxWidth: 360,
            borderRadius: RADII.lg,
            backgroundColor: colors.surface,
            borderWidth: 1,
            borderColor: colors.border,
            padding: 20,
            opacity,
            transform: [{ scale: reducedMotion ? 1 : scale }],
          }}
        >
          <AppText variant="navTitle" accessibilityRole="header">
            {title}
          </AppText>
          <AppText variant="formBody" tone="secondary" style={{ marginTop: 10 }}>
            {body}
          </AppText>
          <View
            style={{
              flexDirection: 'row',
              flexWrap: 'wrap',
              justifyContent: 'flex-end',
              gap: 8,
              marginTop: 20,
            }}
          >
            {extraAction ? (
              <Button
                variant="ghost"
                label={extraAction.label}
                onPress={extraAction.onPress}
                testID={`${testID}.extra`}
              />
            ) : null}
            <Button
              variant="secondary"
              label={cancelLabel ?? t('action.cancel')}
              onPress={onCancel}
              testID={`${testID}.cancel`}
              disabled={submitting}
              accessibilityLabel={cancelLabel ?? t('action.cancel')}
            />
            <Button
              variant={destructive ? 'danger' : 'primary'}
              label={confirmLabel}
              onPress={onConfirm}
              testID={`${testID}.confirm`}
              submitting={submitting}
              submittingLabel={t('action.saving')}
            />
          </View>
        </Animated.View>
      </View>
    </Modal>
  );
}

export function MiddleEllipsis({
  text,
  style,
  maxChars = 34,
}: {
  text: string;
  style?: React.ComponentProps<typeof AppText>['style'];
  maxChars?: number;
}) {
  if (text.length <= maxChars) {
    return (
      <AppText variant="formBody" style={style} numberOfLines={1}>
        {text}
      </AppText>
    );
  }
  const dot = text.lastIndexOf('.');
  const ext = dot > 0 && text.length - dot <= 8 ? text.slice(dot) : '';
  const base = ext ? text.slice(0, dot) : text;
  const keep = Math.max(6, maxChars - ext.length - 1);
  const head = Math.ceil(keep / 2);
  const tail = keep - head;
  return (
    <AppText variant="formBody" style={style} numberOfLines={1}>
      {`${base.slice(0, head)}…${base.slice(-tail)}${ext}`}
    </AppText>
  );
}

export function FileRow({
  name,
  sizeLabel,
  subtitle,
  onPress,
  right,
  testID,
  icon,
  disabled,
}: {
  name: string;
  sizeLabel?: string;
  subtitle?: string;
  onPress?: () => void;
  right?: React.ReactNode;
  testID?: string;
  icon?: IconName;
  disabled?: boolean;
}) {
  const { colors } = useAppTheme();
  const content = (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        minHeight: 56,
        paddingHorizontal: 16,
        paddingVertical: 8,
        gap: 12,
      }}
    >
      <Icon name={icon ?? 'file'} size={22} color={colors.secondary} />
      <View style={{ flex: 1, minWidth: 0 }}>
        <MiddleEllipsis text={name} style={{ fontWeight: '500' }} />
        {subtitle || sizeLabel ? (
          <AppText variant="caption" tone="secondary" style={{ marginTop: 2 }}>
            {[subtitle, sizeLabel].filter(Boolean).join(' · ')}
          </AppText>
        ) : null}
      </View>
      {right ?? (onPress ? <Icon name="chevron-right" size={18} color={colors.tertiary} /> : null)}
    </View>
  );
  if (!onPress) return <View testID={testID}>{content}</View>;
  return (
    <Pressable
      testID={testID}
      accessibilityRole="button"
      accessibilityLabel={`${name}${sizeLabel ? ` ${sizeLabel}` : ''}`}
      accessibilityState={{ disabled: Boolean(disabled) }}
      disabled={disabled}
      onPress={onPress}
      style={({ pressed }) => ({
        backgroundColor: pressed ? colors.surfaceStrong : 'transparent',
        opacity: disabled ? 0.45 : 1,
      })}
    >
      {content}
    </Pressable>
  );
}
