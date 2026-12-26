import { createNavigationContainerRef } from '@react-navigation/native';
import type { LanConnectTarget } from '../core/connectionController';

export type RootStackParamList = {
  Launch: undefined;
  Login: undefined;
  Register: undefined;
  AccountDevices: { autoEnter?: boolean } | undefined;
  OtherConnections: undefined;
  ManualConnect: { existingBindingId?: string; name?: string; origin?: string } | undefined;
  KeyEntry: {
    target: LanConnectTarget;
    mode?: 'new' | 'change' | 'reauth';
    reason?: string;
  };
  TrustConfirm: undefined;
  Auth: undefined;
  CreateKey: undefined;
  Chat: undefined;
  Task: { taskId: number; focusSeq?: number };
  Apps: undefined;
  AppViewer: { appKey: string };
  Settings: undefined;
  Appearance: undefined;
  Models: undefined;
  ProviderEdit: { providerId?: string } | undefined;
  WorkerModels: undefined;
  SearchSettings: undefined;
  General: undefined;
  Browser: undefined;
  Desktop: undefined;
  Proxy: undefined;
  Skills: undefined;
  Mcp: undefined;
  McpEdit: { name?: string } | undefined;
  About: undefined;
  Preview: { sourceId: string; focusSeq?: number };
  FullText: { entryId?: string; sourceId?: string; title?: string };
  Notifications: undefined;
};

export const navigationRef = createNavigationContainerRef<RootStackParamList>();

export function navigate<Name extends keyof RootStackParamList>(
  name: Name,
  params?: RootStackParamList[Name],
) {
  if (navigationRef.isReady()) {
    // @ts-expect-error generic navigation params are validated by callers
    navigationRef.navigate(name, params);
  }
}

export function resetToChat() {
  if (navigationRef.isReady()) {
    navigationRef.reset({ index: 0, routes: [{ name: 'Chat' }] });
  }
}

export function resetToLogin() {
  if (navigationRef.isReady()) {
    navigationRef.reset({ index: 0, routes: [{ name: 'Login' }] });
  }
}

export function resetToAccountDevices() {
  if (navigationRef.isReady()) {
    navigationRef.reset({ index: 0, routes: [{ name: 'AccountDevices' }] });
  }
}
