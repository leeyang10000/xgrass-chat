/* eslint-env jest */
/* global jest */
global.__DEV__ = true;

jest.mock('@react-native-async-storage/async-storage', () => {
  const store = new Map();
  return {
    __esModule: true,
    default: {
      getItem: jest.fn(async key => (store.has(key) ? store.get(key) : null)),
      setItem: jest.fn(async (key, value) => {
        store.set(key, value);
      }),
      removeItem: jest.fn(async key => {
        store.delete(key);
      }),
      clear: jest.fn(async () => {
        store.clear();
      }),
    },
  };
});

jest.mock('react-native-keychain', () => ({
  setGenericPassword: jest.fn(async () => true),
  getGenericPassword: jest.fn(async () => false),
  resetGenericPassword: jest.fn(async () => true),
}));

jest.mock('react-native-reanimated', () => {
  const Reanimated = require('react-native-reanimated/mock');
  Reanimated.default.call = () => {};
  return Reanimated;
});

jest.mock('react-native-gesture-handler', () => {
  const React = require('react');
  const { View } = require('react-native');
  const Chainable = () => {
    const chain = {};
    const methods = [
      'enabled',
      'onBegin',
      'onStart',
      'onUpdate',
      'onEnd',
      'onFinalize',
      'onDeactivate',
      'onActivate',
      'activeOffsetX',
      'activeOffsetY',
      'failOffsetX',
      'failOffsetY',
      'numberOfTaps',
      'maxDistance',
      'minDistance',
      'simultaneousWithExternalGesture',
    ];
    for (const method of methods) {
      chain[method] = () => chain;
    }
    return chain;
  };
  return {
    GestureHandlerRootView: ({ children, ...props }) =>
      React.createElement(View, props, children),
    GestureDetector: ({ children }) => children,
    Gesture: {
      Pan: Chainable,
      Tap: Chainable,
      Pinch: Chainable,
      Simultaneous: Chainable,
      Exclusive: Chainable,
    },
    usePanGesture: () => Chainable(),
    usePinchGesture: () => Chainable(),
    useTapGesture: () => Chainable(),
    useLongPressGesture: () => Chainable(),
    useSimultaneousGestures: () => Chainable(),
    useExclusiveGestures: () => Chainable(),
    useCompetingGestures: () => Chainable(),
    PanGestureHandler: ({ children }) =>
      React.createElement(View, null, children),
    ScrollView: require('react-native').ScrollView,
  };
});

jest.mock('react-native-webview', () => {
  const React = require('react');
  const { View } = require('react-native');
  return {
    WebView: React.forwardRef((props, ref) =>
      React.createElement(View, { ...props, ref, testID: props.testID ?? 'mockWebView' }),
    ),
  };
});

jest.mock('react-native-svg', () => {
  const React = require('react');
  const { View } = require('react-native');
  const mock = name => props => React.createElement(View, { ...props, testID: props.testID ?? name });
  return {
    __esModule: true,
    default: mock('Svg'),
    Svg: mock('Svg'),
    Circle: mock('Circle'),
    Path: mock('Path'),
    Polyline: mock('Polyline'),
    Rect: mock('Rect'),
    Line: mock('Line'),
    G: mock('G'),
  };
});

jest.mock('react-native-safe-area-context', () => {
  const React = require('react');
  const { View } = require('react-native');
  const insets = { top: 0, bottom: 0, left: 0, right: 0 };
  return {
    SafeAreaProvider: ({ children }) => React.createElement(View, null, children),
    SafeAreaView: ({ children, ...props }) => React.createElement(View, props, children),
    useSafeAreaInsets: () => insets,
    SafeAreaInsetsContext: React.createContext(insets),
    initialWindowMetrics: { insets, frame: { x: 0, y: 0, width: 390, height: 844 } },
  };
});

jest.mock('react-native-share', () => ({
  __esModule: true,
  default: {
    open: jest.fn(async () => ({ success: true })),
    shareSingle: jest.fn(async () => ({ success: true })),
  },
}));

jest.mock('@react-native-documents/picker', () => ({
  pick: jest.fn(async () => []),
}));

jest.mock('@react-navigation/native', () => {
  const React = require('react');
  const makeRef = () => ({
    isReady: () => false,
    navigate: jest.fn(),
    reset: jest.fn(),
    dispatch: jest.fn(),
    getCurrentRoute: () => null,
    addListener: () => () => undefined,
  });
  return {
    createNavigationContainerRef: () => makeRef(),
    useNavigation: () => ({
      addListener: () => () => undefined,
      goBack: jest.fn(),
      dispatch: jest.fn(),
      navigate: jest.fn(),
      popTo: jest.fn(),
      popToTop: jest.fn(),
      canGoBack: () => false,
    }),
    useFocusEffect: cb => {
      React.useEffect(() => cb(), [cb]);
    },
    NavigationContainer: ({ children }) => children,
    DefaultTheme: { dark: false, colors: {} },
    DarkTheme: { dark: true, colors: {} },
    StackActions: { popToTop: () => ({ type: 'POP_TO_TOP' }) },
  };
});

jest.mock('@react-navigation/native-stack', () => {
  const React = require('react');
  const { View } = require('react-native');
  return {
    createNativeStackNavigator: () => ({
      Navigator: ({ children }) => React.createElement(View, null, children),
      Screen: ({ component: Component, ...props }) =>
        Component ? React.createElement(Component, props) : null,
    }),
  };
});

jest.mock('react-native-screens', () => {
  const React = require('react');
  const { View } = require('react-native');
  return {
    enableScreens: jest.fn(),
    screensEnabled: () => false,
    Screen: ({ children, ...props }) => React.createElement(View, props, children),
    ScreenContainer: ({ children, ...props }) => React.createElement(View, props, children),
    ScreenStack: ({ children, ...props }) => React.createElement(View, props, children),
    ScreenStackItem: ({ children, ...props }) => React.createElement(View, props, children),
    SafeAreaProviderCompat: ({ children }) => children,
  };
});
