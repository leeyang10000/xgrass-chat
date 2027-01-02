import assert from "node:assert/strict";
import test from "node:test";
import { createToastStore } from "./toastStore.ts";

test("enqueues messages in order and notifies subscribers", () => {
  const store = createToastStore({ durationMs: 60_000, max: 3 });
  let notifications = 0;
  const unsubscribe = store.subscribe(() => {
    notifications += 1;
  });
  store.show("success", "one");
  store.show("error", "two");
  assert.deepEqual(
    store.getSnapshot().map((item) => [item.kind, item.text]),
    [
      ["success", "one"],
      ["error", "two"],
    ],
  );
  assert.equal(notifications, 2);
  unsubscribe();
  store.dismiss(store.getSnapshot()[0].id);
  assert.equal(notifications, 2);
});

test("keeps at most three toasts and drops the oldest", () => {
  const store = createToastStore({ durationMs: 60_000, max: 3 });
  for (const text of ["a", "b", "c", "d"]) store.show("info", text);
  assert.deepEqual(
    store.getSnapshot().map((item) => item.text),
    ["b", "c", "d"],
  );
});

test("ignores blank messages and removes toasts after the timeout", async () => {
  const store = createToastStore({ durationMs: 10, max: 3 });
  assert.equal(store.show("success", "   "), null);
  assert.equal(store.getSnapshot().length, 0);
  store.show("success", "temporary");
  assert.equal(store.getSnapshot().length, 1);
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(store.getSnapshot().length, 0);
});

test("loading toasts stay until updated or dismissed", async () => {
  const store = createToastStore({ durationMs: 10, max: 3 });
  const id = store.show("loading", "preparing");
  assert.ok(id);
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(store.getSnapshot()[0]?.kind, "loading");
  assert.equal(store.update(id, { kind: "success", text: "ready" }), true);
  assert.equal(store.getSnapshot()[0]?.text, "ready");
  await new Promise((resolve) => setTimeout(resolve, 30));
  assert.equal(store.getSnapshot().length, 0);
});
