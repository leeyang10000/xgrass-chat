import AsyncStorage from '@react-native-async-storage/async-storage';

export interface SecureStore {
  get(key: string): Promise<string | null>;
  set(key: string, value: string): Promise<void>;
  delete(key: string): Promise<void>;
}

export interface PrefsStore {
  get(key: string): Promise<string | null>;
  set(key: string, value: string): Promise<void>;
  remove(key: string): Promise<void>;
}

export const SECURE_SERVICE_PREFIX = 'top.xgrass.chat.secure.';

let keychainModule: {
  setGenericPassword?: (user: string, pass: string, options?: object) => Promise<unknown>;
  getGenericPassword?: (options?: object) => Promise<false | { password?: string }>;
  resetGenericPassword?: (options?: object) => Promise<unknown>;
} | null = null;

try {
  // eslint-disable-next-line @typescript-eslint/no-var-requires
  keychainModule = require('react-native-keychain');
} catch {
  keychainModule = null;
}

/**
 * Device-local secure storage. Each logical key gets its own Keychain service
 * (`top.xgrass.chat.secure.<key>`) / Android Keystore alias isolated from the
 * old com.xgrass.chat app and from the desktop client.
 */
export class KeychainSecureStore implements SecureStore {
  async get(key: string): Promise<string | null> {
    if (!keychainModule?.getGenericPassword) return null;
    try {
      const result = await keychainModule.getGenericPassword({
        service: SECURE_SERVICE_PREFIX + key,
      });
      if (!result || typeof result !== 'object') return null;
      return result.password ?? null;
    } catch {
      return null;
    }
  }

  async set(key: string, value: string): Promise<void> {
    if (!keychainModule?.setGenericPassword) {
      throw new Error('Secure storage is unavailable on this device');
    }
    await keychainModule.setGenericPassword('xgrass', value, {
      service: SECURE_SERVICE_PREFIX + key,
    });
  }

  async delete(key: string): Promise<void> {
    if (!keychainModule?.resetGenericPassword) return;
    try {
      await keychainModule.resetGenericPassword({
        service: SECURE_SERVICE_PREFIX + key,
      });
    } catch {
      // Absent entries are already cleared.
    }
  }
}

export class AsyncStoragePrefs implements PrefsStore {
  async get(key: string): Promise<string | null> {
    try {
      return await AsyncStorage.getItem(key);
    } catch {
      return null;
    }
  }
  async set(key: string, value: string): Promise<void> {
    await AsyncStorage.setItem(key, value);
  }
  async remove(key: string): Promise<void> {
    await AsyncStorage.removeItem(key);
  }
}

export class MemorySecureStore implements SecureStore {
  readonly values = new Map<string, string>();
  async get(key: string): Promise<string | null> {
    return this.values.has(key) ? this.values.get(key)! : null;
  }
  async set(key: string, value: string): Promise<void> {
    this.values.set(key, value);
  }
  async delete(key: string): Promise<void> {
    this.values.delete(key);
  }
}

export class MemoryPrefsStore implements PrefsStore {
  readonly values = new Map<string, string>();
  async get(key: string): Promise<string | null> {
    return this.values.has(key) ? this.values.get(key)! : null;
  }
  async set(key: string, value: string): Promise<void> {
    this.values.set(key, value);
  }
  async remove(key: string): Promise<void> {
    this.values.delete(key);
  }
}

export const SECURE_KEYS = {
  accountSession: 'account_session',
  lanBindings: 'lan_bindings',
  manualNodes: 'manual_nodes',
  lastDevices: 'last_devices',
  nodeRoutes: 'node_routes',
} as const;

export const PREF_KEYS = {
  debugServerUrl: 'xgrass.mobile.debug_server_url',
  busySend: 'xgrass.mobile.busy_send',
  notificationSettings: 'xgrass.mobile.notifications',
  deviceId: 'xgrass.mobile.device_id',
  nodeCodeCollapsed: 'xgrass.node.code_collapsed',
} as const;
