import React, { useEffect } from 'react';
import { Platform, Pressable, ScrollView, View, useWindowDimensions } from 'react-native';
import Animated, {
  Easing,
  runOnJS,
  useAnimatedStyle,
  useSharedValue,
  withSpring,
  withTiming,
} from 'react-native-reanimated';
import { GestureDetector, usePanGesture } from 'react-native-gesture-handler';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import { useAccountState, useCurrentSession, useServices } from '../../app/AppContext';
import { useStore } from '../../core/store';
import { navigate } from '../../app/navigation';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useMotion, MOTION } from '../../design/motion';
import { AppText } from '../../design/components/AppText';
import { Hairline, IconButton } from '../../design/components/Controls';
import { SettingRow } from '../../design/components/SettingRow';
import { BrandMark, Icon } from '../../design/icons';

export interface ChatDrawerProps {
  visible: boolean;
  onOpen: () => void;
  onClose: () => void;
}

export function ChatDrawer({ visible, onOpen, onClose }: ChatDrawerProps) {
  const services = useServices();
  const session = useCurrentSession();
  const account = useAccountState();
  const chat = useStore(services.chat.store);
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const { reducedMotion, durations } = useMotion();
  const drawerWidth = Math.min(window.width * 0.86, 344);
  const translateX = useSharedValue(-drawerWidth);
  const overlayOpacity = useSharedValue(0);

  useEffect(() => {
    if (reducedMotion) {
      translateX.value = 0;
      overlayOpacity.value = withTiming(visible ? 1 : 0, {
        duration: MOTION.reducedFade,
      });
      return;
    }
    translateX.value = withTiming(visible ? 0 : -drawerWidth, {
      duration: visible ? durations.drawer : 180,
      easing: visible ? Easing.out(Easing.cubic) : Easing.in(Easing.cubic),
    });
    overlayOpacity.value = withTiming(visible ? 1 : 0, {
      duration: visible ? MOTION.drawerOpen : 180,
    });
  }, [visible, drawerWidth, reducedMotion, translateX, overlayOpacity, durations]);

  const edgePan = usePanGesture({
    enabled: !visible && !reducedMotion,
    activeOffsetX: [-10000, 8],
    failOffsetY: [-18, 18],
    onUpdate: event => {
      'worklet';
      const next = Math.max(0, Math.min(drawerWidth, event.translationX));
      translateX.value = -drawerWidth + next;
      overlayOpacity.value = next / drawerWidth;
    },
    onDeactivate: event => {
      'worklet';
      const shouldOpen =
        event.translationX > drawerWidth * MOTION.drawerCompleteFraction ||
        event.velocityX > MOTION.drawerCompleteVelocity;
      if (shouldOpen) {
        translateX.value = withTiming(0, { duration: durations.drawer });
        overlayOpacity.value = withTiming(1, { duration: durations.drawer });
        runOnJS(onOpen)();
      } else {
        translateX.value = withTiming(-drawerWidth, { duration: 160 });
        overlayOpacity.value = withTiming(0, { duration: 160 });
      }
    },
  });

  const panelStyle = useAnimatedStyle(() => ({
    transform: [{ translateX: reducedMotion ? 0 : translateX.value }],
  }));
  const overlayStyle = useAnimatedStyle(() => ({
    opacity: overlayOpacity.value,
  }));

  const go = (action: () => void) => {
    onClose();
    action();
  };

  const statusLabel =
    chat.streamStatus === 'open'
      ? t('common.connected')
      : chat.streamStatus === 'reconnecting' || chat.streamStatus === 'connecting'
        ? t('common.reconnecting')
        : t('common.notConnected');

  return (
    <View
      pointerEvents="box-none"
      style={{ position: 'absolute', left: 0, right: 0, top: 0, bottom: 0, zIndex: 50 }}
    >
      {!visible && !reducedMotion ? (
        <View
          pointerEvents="box-none"
          style={{
            position: 'absolute',
            left: 0,
            top: insets.top,
            bottom: 0,
            width: MOTION.drawerEdgeWidth,
            zIndex: 20,
          }}
        >
          <GestureDetector gesture={edgePan}>
            <View style={{ flex: 1 }} testID="drawer.edge" />
          </GestureDetector>
        </View>
      ) : null}
      <Animated.View
        pointerEvents={visible ? 'auto' : 'none'}
        style={[
          {
            position: 'absolute',
            left: 0,
            right: 0,
            top: 0,
            bottom: 0,
            backgroundColor: 'rgba(0,0,0,0.32)',
          },
          overlayStyle,
        ]}
        testID="drawer.overlay"
      >
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={t('action.close')}
          onPress={onClose}
          style={{ flex: 1 }}
          testID="drawer.scrim"
        />
      </Animated.View>
      <Animated.View
        accessibilityViewIsModal={visible}
        importantForAccessibility={visible ? 'yes' : 'no-hide-descendants'}
        accessibilityElementsHidden={!visible}
        pointerEvents={visible ? 'auto' : 'none'}
        style={[
          {
            position: 'absolute',
            left: 0,
            top: 0,
            bottom: 0,
            width: drawerWidth,
            backgroundColor: colors.surface,
            borderRightWidth: 1,
            borderRightColor: colors.border,
            paddingTop: insets.top,
          },
          panelStyle,
        ]}
        testID="drawer.panel"
      >
        <View
          style={{
            flexDirection: 'row',
            alignItems: 'center',
            gap: 10,
            paddingLeft: 16,
            paddingRight: 8,
            minHeight: 56,
          }}
        >
          <BrandMark size={28} />
          <AppText variant="navTitle" style={{ flex: 1 }}>
            {t('appName')}
          </AppText>
          <IconButton
            icon="close"
            accessibilityLabel={t('action.close')}
            onPress={onClose}
            testID="drawer.close"
          />
        </View>
        <ScrollView
          style={{ flex: 1 }}
          contentContainerStyle={{ paddingBottom: 12 }}
          showsVerticalScrollIndicator={false}
        >
          <View style={{ paddingHorizontal: 16, paddingTop: 8, paddingBottom: 12 }}>
            <AppText variant="caption" tone="secondary">
              {t('drawer.currentNode')}
            </AppText>
            <View
              style={{
                flexDirection: 'row',
                alignItems: 'center',
                minHeight: 52,
                gap: 8,
              }}
            >
              <View style={{ flex: 1, minWidth: 0 }}>
                <AppText variant="formBody" weight="600" numberOfLines={1}>
                  {session?.ref.label ?? t('common.notConnected')}
                </AppText>
                <AppText
                  variant="caption"
                  tone={chat.streamStatus === 'open' ? 'success' : 'warning'}
                >
                  {statusLabel}
                  {session ? ` · ${t(`source.${session.ref.source}`)}` : ''}
                </AppText>
              </View>
              <Icon
                name="chevron-right"
                size={18}
                color={colors.tertiary}
                accessibilityLabel={t('chat.switchNode')}
              />
            </View>
          </View>
          <Hairline inset={16} />
          <SettingRow
            icon="device"
            title={t('drawer.accountDevices')}
            onPress={() =>
              go(() => navigate('AccountDevices', session ? undefined : { autoEnter: false }))
            }
            testID="drawer.accountDevices"
          />
          <SettingRow
            icon="link"
            title={t('drawer.otherConnections')}
            onPress={() => go(() => navigate('OtherConnections'))}
            testID="drawer.otherConnections"
          />
          <SettingRow
            icon="apps"
            title={t('drawer.apps')}
            onPress={() => go(() => navigate('Apps'))}
            testID="drawer.apps"
          />
        </ScrollView>
        <View style={{ paddingBottom: Math.max(12, insets.bottom + 8) }}>
          <Hairline inset={16} />
          <SettingRow
            icon="settings"
            title={t('drawer.settings')}
            onPress={() => go(() => navigate('Settings'))}
            testID="drawer.settings"
          />
          <Pressable
            accessibilityRole={account.user ? undefined : 'button'}
            accessibilityLabel={
              account.user ? account.user.email : t('drawer.login')
            }
            onPress={account.user ? undefined : () => go(() => navigate('Login'))}
            style={{ paddingHorizontal: 16, paddingTop: 8, paddingBottom: 4 }}
            testID="drawer.identity"
          >
            <AppText variant="caption" tone="secondary" numberOfLines={1}>
              {account.user?.email ?? t('drawer.login')}
            </AppText>
            {!account.user ? (
              <AppText variant="caption" tone="tertiary">
                {t('drawer.loggedInHint')}
              </AppText>
            ) : null}
          </Pressable>
        </View>
      </Animated.View>
    </View>
  );
}

// Unused platform import retained intentionally for RN build parity.
void Platform;
void withSpring;
