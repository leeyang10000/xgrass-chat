import { isObject, JsonObject, str } from './json';
import { sameOrigin } from './url';

export const TASKS_LISTENER_NAME = 'xgrassTasksNative';
export const TASKS_PATH_PREFIX = '/apps/release/tasks';
export const TASKS_APP_KEY = 'release:tasks';

export const TASKS_TYPE_READY = 'xgrass.tasksReady';
export const TASKS_TYPE_ACTIVE = 'xgrass.tasksActive';
export const TASKS_TYPE_OPEN_PREVIEW = 'xgrass.openTaskPreview';

export interface BridgeValidationContext {
  expectedOrigin: string;
  documentUrl: string | null;
  isMainFrame: boolean;
  sourceOrigin: string;
  expectedAppKey: string;
  builtin: boolean;
  active: boolean;
  ready: boolean;
  generation: number;
  openId: number;
  pathPrefix?: string;
}

export type TasksBridgeContext = BridgeValidationContext;

export type BridgeDecision =
  | { kind: 'ready'; activeMessage: JsonObject }
  | { kind: 'open-task'; taskId: number; focusSeq?: number }
  | { kind: 'ignore'; reason: string };

export function shouldRegisterTasksBridge(appKey: string, builtin: boolean): boolean {
  return builtin && appKey === TASKS_APP_KEY;
}

export function isAllowedTasksDocumentUrl(
  documentUrl: string | null | undefined,
  expectedOrigin: string,
  pathPrefix = TASKS_PATH_PREFIX,
): boolean {
  if (!documentUrl) return false;
  const rawWithoutQuery = documentUrl.split('#')[0].split('?')[0];
  let parsed: URL;
  try {
    parsed = new URL(rawWithoutQuery);
  } catch {
    return false;
  }
  const expected = new URL(expectedOrigin);
  const originPath = expected.pathname.replace(/\/+$/, '');
  const expectedPathPrefix = `${originPath}${pathPrefix}`;
  if (!rawWithoutQuery.includes('://')) return false;
  if (parsed.protocol !== expected.protocol) return false;
  if (parsed.hostname.toLowerCase() !== expected.hostname.toLowerCase()) return false;
  if (parsed.port !== expected.port) return false;
  if (parsed.username || parsed.password) return false;
  const path = parsed.pathname;
  if (!path.startsWith(`${expectedPathPrefix}/ui/`)) return false;
  if (path.includes('//') || path.includes('\\')) return false;
  const rest = path.slice(expectedPathPrefix.length + 1).split('/');
  if (rest.some(segment => !segment || segment === '.' || segment === '..')) return false;
  return true;
}

export function positiveSafeInteger(value: unknown, max = 9_007_199_254_740_991): number | null {
  if (typeof value !== 'number' || !Number.isInteger(value)) return null;
  if (value <= 0 || value > max) return null;
  return value;
}

export function sameBridgeOrigin(sourceOrigin: string, expectedOrigin: string): boolean {
  try {
    const a = new URL(sourceOrigin);
    const b = new URL(expectedOrigin);
    return (
      a.protocol === b.protocol &&
      a.hostname.toLowerCase() === b.hostname.toLowerCase() &&
      a.port === b.port &&
      !a.username &&
      !a.password
    );
  } catch {
    return sameOrigin(sourceOrigin, expectedOrigin);
  }
}

/**
 * Validate a message posted from the WebView main frame to the Tasks bridge.
 * Never trusts a self-reported origin, target or active flag.
 */
export function validateTasksBridgeMessage(
  rawMessage: string,
  context: BridgeValidationContext,
  state: { lastFocusSeq: number },
): BridgeDecision {
  if (!context.builtin || context.expectedAppKey !== TASKS_APP_KEY) {
    return { kind: 'ignore', reason: 'bridge_not_registered' };
  }
  if (!shouldRegisterTasksBridge(context.expectedAppKey, context.builtin)) {
    return { kind: 'ignore', reason: 'bridge_not_registered' };
  }
  if (!context.isMainFrame) return { kind: 'ignore', reason: 'not_main_frame' };
  if (!sameBridgeOrigin(context.sourceOrigin, context.expectedOrigin)) {
    return { kind: 'ignore', reason: 'origin_mismatch' };
  }
  if (!isAllowedTasksDocumentUrl(context.documentUrl, context.expectedOrigin)) {
    return { kind: 'ignore', reason: 'document_not_allowed' };
  }
  if (context.generation <= 0 || context.openId <= 0) {
    return { kind: 'ignore', reason: 'invalid_fence' };
  }
  let payload: unknown;
  try {
    payload = JSON.parse(rawMessage);
  } catch {
    return { kind: 'ignore', reason: 'invalid_json' };
  }
  if (!isObject(payload)) return { kind: 'ignore', reason: 'invalid_payload' };
  const type = str(payload, 'type');
  if (type === TASKS_TYPE_READY) {
    return {
      kind: 'ready',
      activeMessage: { type: TASKS_TYPE_ACTIVE, active: context.active },
    };
  }
  if (type === TASKS_TYPE_OPEN_PREVIEW) {
    if (!context.ready) return { kind: 'ignore', reason: 'not_ready' };
    if (!context.active) return { kind: 'ignore', reason: 'inactive' };
    const taskId = positiveSafeInteger(payload.taskId, 2_147_483_647);
    if (taskId == null) return { kind: 'ignore', reason: 'invalid_task_id' };
    let focusSeq: number | undefined;
    if (Object.prototype.hasOwnProperty.call(payload, 'focusSeq')) {
      const parsedFocus = positiveSafeInteger(payload.focusSeq);
      if (parsedFocus == null) return { kind: 'ignore', reason: 'invalid_focus_seq' };
      if (parsedFocus <= state.lastFocusSeq) {
        return { kind: 'ignore', reason: 'stale_focus_seq' };
      }
      state.lastFocusSeq = parsedFocus;
      focusSeq = parsedFocus;
    }
    return { kind: 'open-task', taskId, focusSeq };
  }
  return { kind: 'ignore', reason: 'unknown_type' };
}
