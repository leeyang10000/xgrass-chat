import React, { useRef, useState } from 'react';
import {
  Pressable,
  StyleProp,
  TextInput,
  TextInputProps,
  View,
  ViewStyle,
  Switch,
} from 'react-native';
import { useAppTheme } from '../ThemeProvider';
import { RADII, SPACING } from '../tokens';
import { AppText } from './AppText';
import { Icon } from '../icons';
import { useI18n } from '../i18n';

export interface FieldProps extends Omit<TextInputProps, 'style'> {
  label: string;
  error?: string | null;
  helper?: string;
  secret?: boolean;
  labelAlways?: boolean;
  containerStyle?: StyleProp<ViewStyle>;
  inputStyle?: TextInputProps['style'];
  right?: React.ReactNode;
  hint?: string;
}

export const Field = React.forwardRef<React.ComponentRef<typeof TextInput>, FieldProps>(function Field(
  {
    label,
    error,
    helper,
    secret = false,
    labelAlways = true,
    containerStyle,
    inputStyle,
    right,
    hint,
    secureTextEntry,
    onFocus,
    onBlur,
    editable = true,
    multiline,
    ...rest
  },
  ref,
) {
  const { colors, type, systemFontScale } = useAppTheme();
  const { t } = useI18n();
  const [focused, setFocused] = useState(false);
  const [hidden, setHidden] = useState(secret || Boolean(secureTextEntry));
  const scale = systemFontScale;
  const fontSize = Math.round(type.formBody.fontSize * scale * 100) / 100;
  const lineHeight = Math.round(type.formBody.lineHeight * scale * 100) / 100;
  return (
    <View style={[{ marginBottom: 14 }, containerStyle]}>
      {labelAlways ? (
        <AppText
          variant="label"
          tone={error ? 'danger' : 'secondary'}
          style={{ marginBottom: 6 }}
        >
          {label}
        </AppText>
      ) : null}
      <View
        style={{
          minHeight: 48,
          borderRadius: RADII.md,
          borderWidth: 1.5,
          borderColor: error ? colors.danger : focused ? colors.focus : colors.border,
          backgroundColor: editable ? colors.inputBg : colors.surfaceStrong,
          flexDirection: 'row',
          alignItems: multiline ? 'flex-start' : 'center',
          paddingHorizontal: 12,
        }}
      >
        <TextInput
          ref={ref}
          testID={rest.testID}
          accessibilityLabel={label}
          accessibilityState={{ disabled: !editable }}
          placeholderTextColor={colors.tertiary}
          selectionColor={colors.primary}
          allowFontScaling={false}
          secureTextEntry={secret ? hidden : secureTextEntry}
          editable={editable}
          multiline={multiline}
          onFocus={event => {
            setFocused(true);
            onFocus?.(event);
          }}
          onBlur={event => {
            setFocused(false);
            onBlur?.(event);
          }}
          {...rest}
          style={[
            {
              flex: 1,
              minHeight: multiline ? 84 : 46,
              paddingVertical: multiline ? 10 : 8,
              fontSize,
              lineHeight,
              color: editable ? colors.text : colors.secondary,
              textAlignVertical: multiline ? 'top' : 'center',
            },
            inputStyle,
          ]}
        />
        {secret ? (
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={hidden ? t('action.show') : t('action.hide')}
            onPress={() => setHidden(value => !value)}
            hitSlop={8}
            style={{ width: 40, height: 44, alignItems: 'center', justifyContent: 'center' }}
          >
            <Icon name={hidden ? 'eye' : 'eye-off'} size={20} color={colors.secondary} />
          </Pressable>
        ) : (
          right
        )}
      </View>
      {error ? (
        <AppText
          testID={rest.testID ? `${rest.testID}.error` : undefined}
          variant="caption"
          tone="danger"
          style={{ marginTop: 6 }}
          accessibilityLiveRegion="polite"
        >
          {error}
        </AppText>
      ) : hint || helper ? (
        <AppText variant="caption" tone="tertiary" style={{ marginTop: 6 }}>
          {hint ?? helper}
        </AppText>
      ) : null}
    </View>
  );
});

export function SearchField({
  value,
  onChangeText,
  placeholder,
  testID,
}: {
  value: string;
  onChangeText: (text: string) => void;
  placeholder: string;
  testID?: string;
}) {
  const { colors, type } = useAppTheme();
  const { systemFontScale } = useAppTheme();
  const ref = useRef<React.ComponentRef<typeof TextInput>>(null);
  return (
    <View
      style={{
        flexDirection: 'row',
        alignItems: 'center',
        gap: 8,
        minHeight: 48,
        marginHorizontal: 16,
        marginVertical: 8,
        paddingHorizontal: 12,
        borderRadius: RADII.md,
        borderWidth: 1.5,
        borderColor: colors.border,
        backgroundColor: colors.surface,
      }}
    >
      <Icon name="search" size={20} color={colors.secondary} />
      <TextInput
        ref={ref}
        testID={testID}
        accessibilityLabel={placeholder}
        value={value}
        onChangeText={onChangeText}
        placeholder={placeholder}
        placeholderTextColor={colors.tertiary}
        allowFontScaling={false}
        returnKeyType="search"
        style={{
          flex: 1,
          fontSize: Math.round(type.formBody.fontSize * systemFontScale * 100) / 100,
          color: colors.text,
          paddingVertical: 8,
        }}
      />
      {value.length > 0 ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel="Clear"
          onPress={() => onChangeText('')}
          hitSlop={8}
        >
          <Icon name="close" size={18} color={colors.secondary} />
        </Pressable>
      ) : null}
    </View>
  );
}

export function SwitchControl({
  value,
  onValueChange,
  accessibilityLabel,
  testID,
  disabled,
}: {
  value: boolean;
  onValueChange: (next: boolean) => void;
  accessibilityLabel: string;
  testID?: string;
  disabled?: boolean;
}) {
  const { colors } = useAppTheme();
  return (
    <Switch
      testID={testID}
      accessibilityLabel={accessibilityLabel}
      accessibilityRole="switch"
      accessibilityState={{ checked: value, disabled: Boolean(disabled) }}
      disabled={disabled}
      value={value}
      onValueChange={onValueChange}
      trackColor={{ false: colors.borderStrong, true: colors.primary }}
      thumbColor={colors.surface}
      ios_backgroundColor={colors.borderStrong}
    />
  );
}

export function SegmentedChoice<T extends string>({
  options,
  value,
  onChange,
  testID,
  accessibilityLabel,
  disabled,
  wrap = false,
}: {
  options: Array<{ value: T; label: string; testID?: string }>;
  value: T;
  onChange: (value: T) => void;
  testID?: string;
  accessibilityLabel?: string;
  disabled?: boolean;
  wrap?: boolean;
}) {
  const { colors } = useAppTheme();
  return (
    <View
      testID={testID}
      accessibilityRole="radiogroup"
      accessibilityLabel={accessibilityLabel}
      style={{
        flexDirection: wrap ? 'row' : undefined,
        flexWrap: wrap ? 'wrap' : 'nowrap',
        gap: 8,
      }}
    >
      {options.map(option => {
        const selected = option.value === value;
        return (
          <Pressable
            key={option.value}
            testID={option.testID ?? (testID ? `${testID}.${option.value}` : undefined)}
            accessibilityRole="radio"
            accessibilityLabel={option.label}
            accessibilityState={{ checked: selected, disabled: Boolean(disabled) }}
            disabled={disabled}
            onPress={() => onChange(option.value)}
            style={({ pressed }) => ({
              minHeight: 40,
              paddingHorizontal: 12,
              paddingVertical: 8,
              borderRadius: RADII.sm,
              borderWidth: 1.5,
              borderColor: selected ? colors.primary : colors.borderStrong,
              backgroundColor: selected
                ? colors.primarySoft
                : pressed
                  ? colors.surfaceStrong
                  : colors.surface,
              flexDirection: 'row',
              alignItems: 'center',
              gap: 6,
              opacity: disabled ? 0.45 : 1,
            })}
          >
            {selected ? (
              <Icon name="check" size={15} color={colors.primary} />
            ) : null}
            <AppText
              variant="formBody"
              style={{
                color: selected ? colors.primary : colors.text,
                fontWeight: selected ? '600' : '400',
              }}
            >
              {option.label}
            </AppText>
          </Pressable>
        );
      })}
    </View>
  );
}
