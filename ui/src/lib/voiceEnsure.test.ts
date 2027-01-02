import assert from "node:assert/strict";
import test from "node:test";
import { toast, toastStore } from "./toastStore.ts";
import { withVoiceEnsure } from "./voiceEnsure.ts";

function watchToasts() {
  const seen: string[] = [];
  const stop = toastStore.subscribe(() => {
    seen.splice(0, seen.length, ...toastStore.getSnapshot().map((item) => item.text));
  });
  return {
    seen,
    stop() {
      stop();
      for (const item of toastStore.getSnapshot()) toast.dismiss(item.id);
    },
  };
}

test("voice ensure toasts ready after a slow prepare", async () => {
  const watch = watchToasts();
  try {
    await withVoiceEnsure(
      async () => {
        await new Promise((resolve) => setTimeout(resolve, 250));
        return { prepared: true };
      },
      { preparing: "preparing", ready: "ready" },
    );
    assert.ok(watch.seen.includes("ready"), `expected ready toast, got ${watch.seen.join(",")}`);
    assert.ok(!watch.seen.includes("preparing"), "preparing toast should be dismissed");
  } finally {
    watch.stop();
  }
});

test("voice ensure still toasts ready when the host omits prepared", async () => {
  const watch = watchToasts();
  try {
    await withVoiceEnsure(
      async () => {
        await new Promise((resolve) => setTimeout(resolve, 250));
        return { prepared: false, loaded: true, ready: true };
      },
      { preparing: "preparing", ready: "ready" },
    );
    assert.ok(watch.seen.includes("ready"), `expected ready toast, got ${watch.seen.join(",")}`);
  } finally {
    watch.stop();
  }
});

test("voice ensure with immediate always toasts preparing then ready", async () => {
  const watch = watchToasts();
  try {
    await withVoiceEnsure(
      async () => ({ prepared: false, loaded: true, ready: true }),
      { preparing: "preparing", ready: "ready" },
      undefined,
      { immediate: true },
    );
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.ok(watch.seen.includes("ready"), `expected ready toast, got ${watch.seen.join(",")}`);
  } finally {
    watch.stop();
  }
});

test("voice ensure stays quiet when the model is already ready", async () => {
  const watch = watchToasts();
  try {
    const result = await withVoiceEnsure(async () => ({ prepared: false, loaded: true }), {
      preparing: "preparing",
      ready: "ready",
    });
    assert.equal(result.prepared, false);
    assert.deepEqual(watch.seen, []);
  } finally {
    watch.stop();
  }
});

test("voice ensure toasts ready from probe while ensure is still running", async () => {
  const watch = watchToasts();
  let loaded = false;
  let settle: (value: { prepared: boolean; loaded: boolean }) => void = () => {};
  const pending = new Promise<{ prepared: boolean; loaded: boolean }>((resolve) => {
    settle = resolve;
  });
  try {
    const done = withVoiceEnsure(
      () => pending,
      { preparing: "preparing", ready: "ready" },
      async () => ({ loaded, ready: loaded }),
    );
    await new Promise((resolve) => setTimeout(resolve, 250));
    loaded = true;
    const result = await done;
    assert.equal(result.loaded, true);
    assert.equal(result.prepared, true);
    assert.ok(watch.seen.includes("ready"), `expected ready toast, got ${watch.seen.join(",")}`);
    settle({ prepared: true, loaded: true });
  } finally {
    watch.stop();
  }
});
