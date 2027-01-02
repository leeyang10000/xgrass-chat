export type ToastKind = "success" | "error" | "info";

export interface ToastItem {
  id: number;
  kind: ToastKind;
  text: string;
}

export interface ToastStore {
  show(kind: ToastKind, text: string, durationMs?: number): number | null;
  dismiss(id: number): void;
  subscribe(listener: () => void): () => void;
  getSnapshot(): ToastItem[];
}

const DEFAULT_DURATION_MS = 2400;
const DEFAULT_MAX = 3;

/** A tiny in-memory toast queue: newest last, capped, auto-dismissing. */
export function createToastStore(options?: {
  durationMs?: number;
  max?: number;
}): ToastStore {
  const duration = options?.durationMs ?? DEFAULT_DURATION_MS;
  const max = Math.max(1, options?.max ?? DEFAULT_MAX);
  let items: ToastItem[] = [];
  let nextId = 1;
  const timers = new Map<number, ReturnType<typeof setTimeout>>();
  const listeners = new Set<() => void>();

  const emit = () => {
    for (const listener of listeners) listener();
  };

  const clearTimer = (id: number) => {
    const timer = timers.get(id);
    if (timer === undefined) return;
    clearTimeout(timer);
    timers.delete(id);
  };

  const dismiss = (id: number) => {
    if (!items.some((item) => item.id === id)) return;
    items = items.filter((item) => item.id !== id);
    clearTimer(id);
    emit();
  };

  const show = (kind: ToastKind, text: string, durationMs?: number) => {
    if (!text.trim()) return null;
    const item: ToastItem = { id: nextId++, kind, text };
    let next = [...items, item];
    while (next.length > max) {
      const dropped = next[0];
      next = next.slice(1);
      clearTimer(dropped.id);
    }
    items = next;
    const timer = setTimeout(() => dismiss(item.id), durationMs ?? duration);
    (timer as unknown as { unref?: () => void }).unref?.();
    timers.set(item.id, timer);
    emit();
    return item.id;
  };

  return {
    show,
    dismiss,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    getSnapshot: () => items,
  };
}

export const toastStore = createToastStore();

export const toast = {
  success(text: string, durationMs?: number) {
    return toastStore.show("success", text, durationMs);
  },
  error(text: string) {
    return toastStore.show("error", text);
  },
  info(text: string, durationMs?: number) {
    return toastStore.show("info", text, durationMs);
  },
  dismiss(id: number | null | undefined) {
    if (id == null) return;
    toastStore.dismiss(id);
  },
};
