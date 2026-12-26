import React from 'react';
import Svg, { Circle, Path, Polyline, Rect } from 'react-native-svg';
import { useAppTheme } from './ThemeProvider';

export type IconName =
  | 'menu'
  | 'close'
  | 'chevron-right'
  | 'chevron-left'
  | 'chevron-down'
  | 'chevron-up'
  | 'arrow-left'
  | 'apps'
  | 'plus'
  | 'plan'
  | 'compact'
  | 'mic'
  | 'send'
  | 'stop'
  | 'copy'
  | 'share'
  | 'more'
  | 'refresh'
  | 'check'
  | 'alert'
  | 'info'
  | 'files'
  | 'folder'
  | 'settings'
  | 'device'
  | 'link'
  | 'user'
  | 'lock'
  | 'eye'
  | 'eye-off'
  | 'search'
  | 'trash'
  | 'edit'
  | 'download'
  | 'play'
  | 'pause'
  | 'expand'
  | 'collapse'
  | 'file'
  | 'image'
  | 'archive'
  | 'task'
  | 'bell'
  | 'sun'
  | 'moon'
  | 'monitor'
  | 'check-circle'
  | 'x-circle'
  | 'circle'
  | 'clock'
  | 'wifi'
  | 'shield';

interface IconProps {
  name: IconName;
  size?: number;
  color?: string;
  strokeWidth?: number;
  accessibilityLabel?: string;
}

const paths: Record<IconName, React.ReactNode> = {
  menu: (
    <>
      <Path d="M4 7h16M4 12h16M4 17h16" />
    </>
  ),
  close: <Path d="M6 6l12 12M18 6L6 18" />,
  'chevron-right': <Polyline points="9 5 16 12 9 19" />,
  'chevron-left': <Polyline points="15 5 8 12 15 19" />,
  'chevron-down': <Polyline points="5 9 12 16 19 9" />,
  'chevron-up': <Polyline points="5 15 12 8 19 15" />,
  'arrow-left': <Path d="M19 12H5M11 6l-6 6 6 6" />,
  apps: (
    <>
      <Rect x="4" y="4" width="6" height="6" rx="1.5" />
      <Rect x="14" y="4" width="6" height="6" rx="1.5" />
      <Rect x="4" y="14" width="6" height="6" rx="1.5" />
      <Rect x="14" y="14" width="6" height="6" rx="1.5" />
    </>
  ),
  plus: <Path d="M12 5v14M5 12h14" />,
  plan: (
    <>
      <Path d="M6 4h9l3 3v13H6z" />
      <Path d="M9 11h6M9 15h6M9 8h3" />
    </>
  ),
  compact: <Path d="M5 8h14M5 12h14M5 16h9M17 15l3 3-3 3" />,
  mic: (
    <>
      <Rect x="9" y="3" width="6" height="11" rx="3" />
      <Path d="M5 11a7 7 0 0 0 14 0M12 18v3M9 21h6" />
    </>
  ),
  send: <Path d="M4 12l16-8-6 16-3-6-7-2z" />,
  stop: <Rect x="6" y="6" width="12" height="12" rx="1.5" />,
  copy: (
    <>
      <Rect x="8" y="8" width="11" height="11" rx="2" />
      <Path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" />
    </>
  ),
  share: (
    <>
      <Circle cx="18" cy="5" r="2.5" />
      <Circle cx="6" cy="12" r="2.5" />
      <Circle cx="18" cy="19" r="2.5" />
      <Path d="M8.2 10.8l7.6-4.4M8.2 13.2l7.6 4.4" />
    </>
  ),
  more: (
    <>
      <Circle cx="5" cy="12" r="1.2" fill="currentColor" />
      <Circle cx="12" cy="12" r="1.2" fill="currentColor" />
      <Circle cx="19" cy="12" r="1.2" fill="currentColor" />
    </>
  ),
  refresh: (
    <>
      <Path d="M20 11a8 8 0 0 0-14.5-4.5L4 8" />
      <Path d="M4 4v4h4M4 13a8 8 0 0 0 14.5 4.5L20 16" />
      <Path d="M20 20v-4h-4" />
    </>
  ),
  check: <Polyline points="5 12.5 10 17.5 19 7" />,
  alert: (
    <>
      <Path d="M12 4l9 16H3z" />
      <Path d="M12 10v4M12 17h.01" />
    </>
  ),
  info: (
    <>
      <Circle cx="12" cy="12" r="9" />
      <Path d="M12 11v5M12 8h.01" />
    </>
  ),
  files: (
    <>
      <Path d="M8 4h5l3 3v9H8z" />
      <Path d="M5 8v12h9" />
    </>
  ),
  folder: <Path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
  settings: (
    <>
      <Circle cx="12" cy="12" r="3" />
      <Path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M18.4 5.6l-2.1 2.1M7.7 16.3l-2.1 2.1" />
    </>
  ),
  device: (
    <>
      <Rect x="5" y="3" width="14" height="18" rx="2" />
      <Path d="M10 18h4" />
    </>
  ),
  link: (
    <>
      <Path d="M10 14a4 4 0 0 0 5.7 0l2.6-2.6a4 4 0 0 0-5.7-5.7L11.5 7" />
      <Path d="M14 10a4 4 0 0 0-5.7 0l-2.6 2.6a4 4 0 0 0 5.7 5.7L12.5 17" />
    </>
  ),
  user: (
    <>
      <Circle cx="12" cy="8" r="4" />
      <Path d="M4 21a8 8 0 0 1 16 0" />
    </>
  ),
  lock: (
    <>
      <Rect x="5" y="10" width="14" height="11" rx="2" />
      <Path d="M8 10V7a4 4 0 0 1 8 0v3" />
    </>
  ),
  eye: (
    <>
      <Path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z" />
      <Circle cx="12" cy="12" r="3" />
    </>
  ),
  'eye-off': (
    <>
      <Path d="M3 3l18 18M10.6 5.2A10.8 10.8 0 0 1 12 5c6 0 10 7 10 7a17 17 0 0 1-3 4M6 6.7C3.6 8.5 2 12 2 12s4 7 10 7c1.4 0 2.7-.4 3.9-1" />
      <Path d="M9.9 9.9a3 3 0 0 0 4.2 4.2" />
    </>
  ),
  search: (
    <>
      <Circle cx="11" cy="11" r="7" />
      <Path d="M16.5 16.5L21 21" />
    </>
  ),
  trash: (
    <>
      <Path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13" />
      <Path d="M10 11v5M14 11v5" />
    </>
  ),
  edit: (
    <>
      <Path d="M4 20h4l11-11-4-4L4 16z" />
      <Path d="M13.5 6.5l4 4" />
    </>
  ),
  download: <Path d="M12 4v11M7 11l5 5 5-5M5 20h14" />,
  play: <Path d="M7 4l13 8-13 8z" />,
  pause: <Path d="M8 5v14M16 5v14" />,
  expand: <Path d="M8 3H3v5M16 3h5v5M8 21H3v-5M16 21h5v-5" />,
  collapse: <Path d="M3 8h5V3M21 8h-5V3M3 16h5v5M21 16h-5v5" />,
  file: (
    <>
      <Path d="M6 3h8l4 4v14H6z" />
      <Path d="M14 3v4h4" />
    </>
  ),
  image: (
    <>
      <Rect x="3" y="4" width="18" height="16" rx="2" />
      <Circle cx="9" cy="10" r="1.5" />
      <Path d="M4 17l5-4 4 3 3-2 4 3" />
    </>
  ),
  archive: (
    <>
      <Rect x="3" y="4" width="18" height="5" rx="1.5" />
      <Path d="M5 9v10h14V9M10 13h4" />
    </>
  ),
  task: (
    <>
      <Rect x="4" y="4" width="16" height="16" rx="2" />
      <Path d="M8 9l1.5 1.5L12 8M14 9h3M8 15l1.5 1.5L12 14M14 15h3" />
    </>
  ),
  bell: (
    <>
      <Path d="M6 17V11a6 6 0 0 1 12 0v6l2 2H4z" />
      <Path d="M10 21h4" />
    </>
  ),
  sun: (
    <>
      <Circle cx="12" cy="12" r="4" />
      <Path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M19.1 4.9l-1.4 1.4M6.3 17.7l-1.4 1.4" />
    </>
  ),
  moon: <Path d="M20 15a8 8 0 0 1-11-11 9 9 0 1 0 11 11z" />,
  monitor: (
    <>
      <Rect x="3" y="4" width="18" height="12" rx="2" />
      <Path d="M8 21h8M12 16v5" />
    </>
  ),
  'check-circle': (
    <>
      <Circle cx="12" cy="12" r="9" />
      <Polyline points="8 12.5 11 15.5 16 9" />
    </>
  ),
  circle: <Circle cx="12" cy="12" r="8" />,
  'x-circle': (
    <>
      <Circle cx="12" cy="12" r="9" />
      <Path d="M9 9l6 6M15 9l-6 6" />
    </>
  ),
  clock: (
    <>
      <Circle cx="12" cy="12" r="9" />
      <Path d="M12 7v5l3 2" />
    </>
  ),
  wifi: (
    <>
      <Path d="M3 9a15 15 0 0 1 18 0M6.5 12.5a10 10 0 0 1 11 0M9.5 16a5 5 0 0 1 5 0" />
      <Circle cx="12" cy="19" r="1" />
    </>
  ),
  shield: (
    <>
      <Path d="M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z" />
      <Polyline points="8.5 12 11 14.5 15.5 9.5" />
    </>
  ),
};

export function Icon({
  name,
  size = 22,
  color,
  strokeWidth = 1.75,
  accessibilityLabel,
}: IconProps) {
  const { colors } = useAppTheme();
  const stroke = color ?? colors.text;
  return (
    <Svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={stroke}
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      accessibilityLabel={accessibilityLabel}
      accessibilityRole={accessibilityLabel ? 'image' : undefined}
      accessible={Boolean(accessibilityLabel)}
    >
      {React.isValidElement(paths[name]) ? paths[name] : null}
    </Svg>
  );
}

/** Xgrass brand mark: green rounded square with a leaf-like X. */
export function BrandMark({ size = 28 }: { size?: number }) {
  const { colors } = useAppTheme();
  return (
    <Svg width={size} height={size} viewBox="0 0 32 32" accessible={false}>
      <Rect x="1" y="1" width="30" height="30" rx="9" fill={colors.brand} />
      <Path
        d="M10 9l12 14M22 9L10 23"
        stroke="#FFFFFF"
        strokeWidth="3.2"
        strokeLinecap="round"
        fill="none"
      />
    </Svg>
  );
}
