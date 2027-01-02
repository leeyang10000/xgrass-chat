import assert from "node:assert/strict";
import test from "node:test";
import { toast, toastStore } from "./toastStore.ts";
import { withVoiceEnsure } from "./voiceEnsure.ts";

test("voice ensure toasts ready after a slow prepare", async () => {
  const seen: string[] = [];
  const stop = toastStore.subscribe(() => {
    seen.splice(0, seen.length, ...toastStore.getSnapshot().map((item) => item.text));
  });
  try {
    await withVoiceEnsure(
      async () => {
        await new Promise((resolve) => setTimeout(resolve, 250));
        return { prepared: true };
      },
      { preparing: "preparing", ready: "ready" },
    );
    assert.ok(seen.includes("ready"), `expected ready toast, got ${seen.join(",")}`);
  } finally {
    stop();
    for (const item of toastStore.getSnapshot()) toast.dismiss(item.id);
  }
});

test("voice ensure stays quiet when the model is already ready", async () => {
  const seen: string[] = [];
  const stop = toastStore.subscribe(() => {
    seen.splice(0, seen.length, ...toastStore.getSnapshot().map((item) => item.text));
  });
  try {
    await withVoiceEnsure(async () => ({ prepared: false, loaded: true }), {
      preparing: "preparing",
      ready: "ready",
    });
    assert.deepEqual(seen, []);
  } finally {
    stop();
    for (const item of toastStore.getSnapshot()) toast.dismiss(item.id);
  }
});
