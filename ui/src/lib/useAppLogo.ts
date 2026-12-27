import { useCallback, useSyncExternalStore } from "react";
import { appLogoStore } from "./appLogo.ts";
import { APP_LOGO_IDLE, normalizeLogoRev } from "./appLogoCore.ts";

const noopUnsubscribe = () => {};

/**
 * Blob URL of the app's host logo, or null while loading / failed / when the
 * host reports no verified logo (`rev` missing or invalid). Never throws and
 * never blocks rendering; callers keep showing the emoji until a URL arrives.
 */
export function useAppLogoUrl(
  key: string | null | undefined,
  rev: string | null | undefined,
): string | null {
  const safeRev = normalizeLogoRev(rev);
  const active = Boolean(key) && safeRev !== null;
  const subscribe = useCallback(
    (listener: () => void) =>
      active ? appLogoStore.subscribe(key as string, safeRev as string, listener) : noopUnsubscribe,
    [active, key, safeRev],
  );
  const getSnapshot = useCallback(
    () => (active ? appLogoStore.getSnapshot(key as string, safeRev as string) : APP_LOGO_IDLE),
    [active, key, safeRev],
  );
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot).url;
}

export function reportAppLogoBroken(key: string, rev: string): void {
  appLogoStore.reportBroken(key, rev);
}
