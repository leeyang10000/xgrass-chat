export type ToastKind = "success" | "error" | "info" | "warning" | "loading";

export interface ToastItem {
  id: number;
  kind: ToastKind;
  text: string;
}

export interface ToastPatch {
  kind?: ToastKind;
  text?: string;
  durationMs?: number;
}

export interface ToastStore {
  show(kind: ToastKind, text: string, durationMs?: number): number | null;
  update(id: number, patch: ToastPatch): boolean;
  dismiss(id: number): void;
  subscribe(listener: () => void): () => void;
  getSnapshot(): ToastItem[];
}

const DEFAULT_DURATION_MS = 2400;
const DEFAULT_MAX = 3;

function armTimer(
  timers: Map<number, ReturnType<typeof setTimeout>>,
  dismiss: (id: number) => void,
  id: number,
  durationMs: number,
) {
  if (durationMs <= 0) return;
  const timer = setTimeout(() => dismiss(id), durationMs);
  (timer as unknown as { unref?: () => void }).unref?.();
  timers.set(id, timer);
}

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
    armTimer(timers, dismiss, item.id, durationMs ?? (kind === "loading" ? 0 : duration));
    emit();
    return item.id;
  };

  const update = (id: number, patch: ToastPatch) => {
    const current = items.find((item) => item.id === id);
    if (!current) return false;
    const text = patch.text ?? current.text;
    if (!text.trim()) return false;
    const kind = patch.kind ?? current.kind;
    items = items.map((item) => (item.id === id ? { ...item, kind, text } : item));
    clearTimer(id);
    const nextDuration =
      patch.durationMs ?? (kind === "loading" ? 0 : duration);
    armTimer(timers, dismiss, id, nextDuration);
    emit();
    return true;
  };

  return {
    show,
    update,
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
  warning(text: string, durationMs?: number) {
    return toastStore.show("warning", text, durationMs);
  },
  loading(text: string) {
    return toastStore.show("loading", text, 0);
  },
  update(id: number | null | undefined, patch: ToastPatch) {
    if (id == null) return false;
    return toastStore.update(id, patch);
  },
  dismiss(id: number | null | undefined) {
    if (id == null) return;
    toastStore.dismiss(id);
  },
};
