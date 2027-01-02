import type { TaskCard, TaskListPayload } from "../types.ts";
import { draftStatusAfterEvent, isDraftTaskStatus } from "./taskStatus.ts";

/** Waits before re-reading a started draft the host has not filled in yet. */
const RETRY_DELAYS_MS = [500, 1500, 4000];

interface TrackedDraft {
  placeholder: string;
  inflight: boolean;
  again: boolean;
  attempts: number;
  timer: ReturnType<typeof setTimeout> | null;
}

export interface DraftTaskTracker {
  /** Remember every draft on a page or from `POST /api/tasks/new`. */
  track(cards: readonly TaskCard[]): void;
  /** One live `subagent` event for `taskId`. */
  event(taskId: number, kind: string, status?: string): void;
  /** The host accepted this draft's first message. */
  started(taskId: number): void;
  /** The run settled; ignored for tasks that were never drafts. */
  refresh(taskId: number): void;
  reset(): void;
}

/**
 * Worker events carry status only. Once a draft starts, re-read its row so
 * the list and header pick up the title and text the host derived.
 */
export function createDraftTaskTracker(options: {
  fetchPage: (beforeId: number | null, signal: AbortSignal) => Promise<TaskListPayload>;
  onRefreshed: (card: TaskCard) => void;
  retryDelaysMs?: readonly number[];
}): DraftTaskTracker {
  const delays = options.retryDelaysMs ?? RETRY_DELAYS_MS;
  const drafts = new Map<number, TrackedDraft>();
  const done = new Set<number>();
  let controller = new AbortController();

  const find = async (taskId: number, signal: AbortSignal) => {
    const first = await options.fetchPage(null, signal);
    const hit = first.tasks.find((card) => card.taskId === taskId);
    if (hit || !first.hasMore) return hit;
    // An older reused draft can sit below the first page.
    const older = await options.fetchPage(taskId + 1, signal);
    return older.tasks.find((card) => card.taskId === taskId);
  };

  const run = async (taskId: number, draft: TrackedDraft) => {
    const { signal } = controller;
    draft.inflight = true;
    draft.again = false;
    let card: TaskCard | undefined;
    try {
      card = await find(taskId, signal);
    } catch {
      card = undefined;
    }
    if (signal.aborted || drafts.get(taskId) !== draft) return;
    draft.inflight = false;
    const started = card !== undefined && !isDraftTaskStatus(card.status);
    if (card && started) options.onRefreshed(card);
    const filled =
      card !== undefined &&
      started &&
      (card.task.trim() !== "" || (card.title ?? "") !== draft.placeholder);
    if (filled) {
      drafts.delete(taskId);
      done.add(taskId);
      return;
    }
    if (draft.again) {
      void run(taskId, draft);
      return;
    }
    const delay = delays[draft.attempts];
    draft.attempts += 1;
    if (delay === undefined) {
      // An unstarted draft stays tracked for the next explicit refresh.
      if (started) {
        drafts.delete(taskId);
        done.add(taskId);
      }
      return;
    }
    draft.timer = setTimeout(() => {
      draft.timer = null;
      void run(taskId, draft);
    }, delay);
    (draft.timer as unknown as { unref?: () => void }).unref?.();
  };

  const refresh = (taskId: number, explicit: boolean) => {
    const draft = drafts.get(taskId);
    if (!draft) return;
    if (draft.inflight) {
      if (explicit) draft.again = true;
      return;
    }
    // Streamed deltas must not turn into one request each.
    if (!explicit && (draft.timer !== null || draft.attempts > 0)) return;
    if (draft.timer !== null) {
      clearTimeout(draft.timer);
      draft.timer = null;
    }
    if (explicit) draft.attempts = 0;
    void run(taskId, draft);
  };

  const add = (taskId: number, placeholder: string) => {
    if (drafts.has(taskId) || done.has(taskId)) return;
    drafts.set(taskId, {
      placeholder,
      inflight: false,
      again: false,
      attempts: 0,
      timer: null,
    });
  };

  return {
    track(cards) {
      for (const card of cards) {
        if (isDraftTaskStatus(card.status)) add(card.taskId, card.title ?? "");
      }
    },
    started(taskId) {
      add(taskId, "");
      refresh(taskId, true);
    },
    event(taskId, kind, status) {
      if (drafts.size === 0 || !drafts.has(taskId)) return;
      if (draftStatusAfterEvent(kind, status)) refresh(taskId, false);
    },
    refresh(taskId) {
      refresh(taskId, true);
    },
    reset() {
      controller.abort();
      controller = new AbortController();
      for (const draft of drafts.values()) {
        if (draft.timer !== null) clearTimeout(draft.timer);
      }
      drafts.clear();
      done.clear();
    },
  };
}
