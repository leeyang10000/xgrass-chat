import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Image, Pressable, View } from 'react-native';
import Animated, {
  runOnJS,
  useAnimatedStyle,
  useSharedValue,
  withTiming,
} from 'react-native-reanimated';
import {
  GestureDetector,
  usePanGesture,
  usePinchGesture,
  useSimultaneousGestures,
} from 'react-native-gesture-handler';
import { AppText } from '../../design/components/AppText';
import { Button } from '../../design/components/Controls';
import { useI18n } from '../../design/i18n';
import { useAppTheme } from '../../design/ThemeProvider';
import { useMotion } from '../../design/motion';

export function ImageViewer({
  uri,
  accessibilityLabel,
}: {
  uri: string;
  accessibilityLabel?: string;
}) {
  const { t } = useI18n();
  const { colors } = useAppTheme();
  const { reducedMotion } = useMotion();
  const scale = useSharedValue(1);
  const baseScale = useSharedValue(1);
  const tx = useSharedValue(0);
  const ty = useSharedValue(0);
  const baseX = useSharedValue(0);
  const baseY = useSharedValue(0);
  const [zoomLabel, setZoomLabel] = useState(100);
  const [chromeVisible, setChromeVisible] = useState(true);
  const lastTap = useRef(0);

  const updateZoomLabel = useCallback(() => {
    setZoomLabel(Math.round(scale.value * 100));
  }, [scale]);

  const reset = useCallback(() => {
    scale.value = withTiming(1, { duration: reducedMotion ? 0 : 180 });
    baseScale.value = 1;
    tx.value = withTiming(0, { duration: reducedMotion ? 0 : 180 });
    ty.value = withTiming(0, { duration: reducedMotion ? 0 : 180 });
    baseX.value = 0;
    baseY.value = 0;
    setZoomLabel(100);
  }, [reducedMotion, scale, baseScale, tx, ty, baseX, baseY]);

  const pinch = usePinchGesture({
    enabled: !reducedMotion,
    onUpdate: event => {
      'worklet';
      const next = Math.max(1, Math.min(5, baseScale.value * event.scale));
      scale.value = next;
      if (next <= 1.01) {
        tx.value = 0;
        ty.value = 0;
      }
    },
    onDeactivate: () => {
      'worklet';
      baseScale.value = scale.value;
      if (scale.value <= 1.01) {
        tx.value = 0;
        ty.value = 0;
        baseX.value = 0;
        baseY.value = 0;
      } else {
        baseX.value = tx.value;
        baseY.value = ty.value;
      }
      runOnJS(updateZoomLabel)();
    },
  });

  const pan = usePanGesture({
    enabled: !reducedMotion,
    onUpdate: event => {
      'worklet';
      if (scale.value <= 1.01) return;
      const maxX = 240 * (scale.value - 1);
      const maxY = 320 * (scale.value - 1);
      tx.value = Math.max(-maxX, Math.min(maxX, baseX.value + event.translationX));
      ty.value = Math.max(-maxY, Math.min(maxY, baseY.value + event.translationY));
    },
    onDeactivate: () => {
      'worklet';
      baseX.value = tx.value;
      baseY.value = ty.value;
    },
  });

  const gesture = useSimultaneousGestures(pinch, pan);

  const style = useAnimatedStyle(() => ({
    transform: [
      { translateX: tx.value },
      { translateY: ty.value },
      { scale: scale.value },
    ],
  }));

  const onTap = () => {
    const now = Date.now();
    if (now - lastTap.current < 300) {
      lastTap.current = 0;
      reset();
      return;
    }
    lastTap.current = now;
    setTimeout(() => {
      if (Date.now() - lastTap.current >= 300) {
        setChromeVisible(value => !value);
      }
    }, 300);
  };

  return (
    <View
      style={{ flex: 1, backgroundColor: '#000000' }}
      testID="preview.imageViewer"
    >
      <GestureDetector gesture={gesture}>
        <View style={{ flex: 1, alignItems: 'center', justifyContent: 'center' }}>
          <Pressable
            accessibilityRole="imagebutton"
            accessibilityLabel={accessibilityLabel ?? t('preview.title')}
            onPress={onTap}
            style={{ width: '100%', height: '100%', alignItems: 'center', justifyContent: 'center' }}
          >
            <Animated.View style={[{ width: '100%', height: '100%' }, style]}>
              <Image
                source={{ uri }}
                resizeMode="contain"
                accessibilityLabel={accessibilityLabel}
                style={{ width: '100%', height: '100%' }}
              />
            </Animated.View>
          </Pressable>
        </View>
      </GestureDetector>
      {chromeVisible ? (
        <View
          style={{
            position: 'absolute',
            left: 0,
            right: 0,
            bottom: 12,
            flexDirection: 'row',
            alignItems: 'center',
            justifyContent: 'center',
            gap: 14,
          }}
          testID="preview.imageChrome"
        >
          <View
            style={{
              flexDirection: 'row',
              alignItems: 'center',
              gap: 12,
              paddingHorizontal: 14,
              minHeight: 44,
              borderRadius: 22,
              backgroundColor: 'rgba(0,0,0,0.55)',
            }}
          >
            <Button
              variant="secondary"
              label={t('preview.imageReset')}
              compact
              onPress={reset}
              testID="preview.image.reset"
            />
            <AppText variant="caption" style={{ color: '#FFFFFF' }} testID="preview.image.zoom">
              {t('preview.imageZoom')} {zoomLabel}%
            </AppText>
          </View>
          <View style={{ backgroundColor: colors.surface, borderRadius: 18, paddingHorizontal: 8 }}>
            <AppText variant="caption" tone="secondary">
              {accessibilityLabel ?? ''}
            </AppText>
          </View>
        </View>
      ) : null}
    </View>
  );
}

void useMemo;
