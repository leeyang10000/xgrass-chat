import { toast } from "./toastStore.ts";

const PREPARING_DELAY_MS = 200;
const PROBE_MS = 400;

export type VoiceEnsureStatus = {
  prepared?: boolean;
  loaded?: boolean;
  ready?: boolean;
  busy?: boolean;
  voice?: string;
};

function isUsable(status: VoiceEnsureStatus | null | undefined): boolean {
  return status?.loaded === true || status?.ready === true;
}

function shouldAnnounce(
  status: VoiceEnsureStatus,
  waited: number,
  immediate: boolean,
): boolean {
  return immediate || waited >= PREPARING_DELAY_MS || status.prepared === true;
}

export async function withVoiceEnsure<T extends VoiceEnsureStatus>(
  run: () => Promise<T>,
  copy: { preparing: string; ready: string },
  probe?: () => Promise<VoiceEnsureStatus>,
  options?: { immediate?: boolean },
): Promise<T> {
  let preparingId: number | null = null;
  let readyShown = false;
  let settled = false;
  const started = Date.now();
  const immediate = options?.immediate === true;

  const showReady = () => {
    if (readyShown) return;
    readyShown = true;
    if (toast.update(preparingId, { kind: "success", text: copy.ready })) {
      preparingId = null;
      return;
    }
    toast.dismiss(preparingId);
    preparingId = null;
    toast.success(copy.ready);
  };

  const slow = setTimeout(
    () => {
      if (readyShown || settled) return;
      preparingId = toast.loading(copy.preparing);
    },
    immediate ? 0 : PREPARING_DELAY_MS,
  );

  let polling = true;

  const done = new Promise<T>((resolve, reject) => {
    const finish = (value: T, announce: boolean) => {
      if (settled) return;
      settled = true;
      polling = false;
      if (announce) showReady();
      else toast.dismiss(preparingId);
      preparingId = null;
      resolve(announce ? { ...value, prepared: true } : value);
    };

    void run().then(
      (result) => {
        finish(result, shouldAnnounce(result, Date.now() - started, immediate));
      },
      (error) => {
        if (settled) return;
        settled = true;
        polling = false;
        toast.dismiss(preparingId);
        preparingId = null;
        reject(error);
      },
    );

    void (async () => {
      if (!probe) return;
      while (polling && !settled) {
        await new Promise((resolveSleep) => setTimeout(resolveSleep, PROBE_MS));
        if (!polling || settled) return;
        try {
          const status = await probe();
          if (!isUsable(status)) continue;
          finish({ ...status, prepared: true } as T, true);
        } catch {
          // Ensure is still in flight; status may fail until the engine is up.
        }
      }
    })();
  });

  try {
    return await done;
  } finally {
    polling = false;
    clearTimeout(slow);
  }
}
