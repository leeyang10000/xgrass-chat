import { useMemo } from 'react';
import { useAppTheme } from './ThemeProvider';

/**
 * Motion specification from figure 08.
 * Durations are milliseconds. Reduced motion removes movement, springs,
 * flashing and loops and keeps only short fades ≤ 100ms.
 */
export const MOTION = {
  buttonPress: 80,
  buttonRelease: 120,
  buttonScale: 0.98,
  drawerOpen: 240,
  sheetIn: 220,
  sheetOut: 180,
  dialogIn: 160,
  processToggle: 160,
  reducedFade: 80,
  drawerEdgeWidth: 24,
  drawerCompleteFraction: 0.35,
  drawerCompleteVelocity: 700,
  followBottomThreshold: 48,
  copyFeedbackMs: 1400,
} as const;

export function useMotion() {
  const { reducedMotion } = useAppTheme();
  return useMemo(
    () => ({
      reducedMotion,
      durations: {
        drawer: reducedMotion ? MOTION.reducedFade : MOTION.drawerOpen,
        sheetIn: reducedMotion ? MOTION.reducedFade : MOTION.sheetIn,
        sheetOut: reducedMotion ? MOTION.reducedFade : MOTION.sheetOut,
        dialog: reducedMotion ? MOTION.reducedFade : MOTION.dialogIn,
        process: reducedMotion ? MOTION.reducedFade : MOTION.processToggle,
        press: MOTION.buttonPress,
        release: MOTION.buttonRelease,
      },
      scale: reducedMotion ? 1 : MOTION.buttonScale,
    }),
    [reducedMotion],
  );
}
