import { toast } from "./toastStore.ts";

const PREPARING_DELAY_MS = 200;
const PREPARING_HOLD_MS = 10 * 60_000;
const READY_HOLD_MS = 6_000;

export async function withVoiceEnsure<
  T extends { prepared?: boolean; loaded?: boolean; ready?: boolean },
>(run: () => Promise<T>, copy: { preparing: string; ready: string }): Promise<T> {
  let preparingId: number | null = null;
  const slow = setTimeout(() => {
    preparingId = toast.info(copy.preparing, PREPARING_HOLD_MS);
  }, PREPARING_DELAY_MS);
  try {
    const result = await run();
    clearTimeout(slow);
    toast.dismiss(preparingId);
    const prepared =
      result.prepared === true || (result.prepared == null && preparingId != null);
    if (prepared) toast.success(copy.ready, READY_HOLD_MS);
    return result;
  } catch (error) {
    clearTimeout(slow);
    toast.dismiss(preparingId);
    throw error;
  }
}
