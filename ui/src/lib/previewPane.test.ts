import assert from "node:assert/strict";
import test from "node:test";
import {
  EMPTY_PREVIEW_PANE,
  adjacentPaneTabId,
  hashPreviewText,
  isPreviewTabId,
  normalizePreviewMode,
  previewPaneReducer,
  previewTabId,
} from "./previewPane.ts";

test("preview mode defaults to tab and only dialog is the other layout", () => {
  assert.equal(normalizePreviewMode(undefined), "tab");
  assert.equal(normalizePreviewMode("tab"), "tab");
  assert.equal(normalizePreviewMode("dialog"), "dialog");
  assert.equal(normalizePreviewMode("modal"), "tab");
});

test("preview ids are namespaced away from app instance ids", () => {
  assert.equal(isPreviewTabId("preview:path:/tmp/a.png"), true);
  assert.equal(isPreviewTabId("3f1c0a8e-2b11-4c22-9d44-5e6f7a8b9c0d"), false);
});

test("the same path or src reopens one tab", () => {
  assert.equal(
    previewTabId({ name: "a.png", path: "/tmp/a.png" }),
    previewTabId({ name: "a.png", path: "/tmp/a.png", src: "blob:1" }),
  );
  assert.equal(
    previewTabId({ name: "shot", src: "blob:abc" }),
    previewTabId({ name: "other", src: "blob:abc" }),
  );
});

test("embedded content identity is stable for the same body", () => {
  const first = previewTabId({ name: "preview.md", content: "# Hello" });
  const second = previewTabId({ name: "preview.md", content: "# Hello" });
  const other = previewTabId({ name: "preview.md", content: "# Hi" });
  assert.equal(first, second);
  assert.notEqual(first, other);
  assert.equal(hashPreviewText("ab"), hashPreviewText("ab"));
});

test("opening a preview coalesces and selects it", () => {
  const opened = previewPaneReducer(EMPTY_PREVIEW_PANE, {
    type: "open",
    source: { name: "notes.md", path: "/tmp/notes.md" },
  });
  assert.equal(opened.tabs.length, 1);
  assert.equal(opened.selectedId, opened.tabs[0]?.id);
  const again = previewPaneReducer(opened, {
    type: "open",
    source: { name: "notes.md", path: "/tmp/notes.md", content: "updated" },
  });
  assert.equal(again.tabs.length, 1);
  assert.equal(again.tabs[0]?.content, "updated");
  assert.equal(again.selectedId, opened.tabs[0]?.id);
});

test("selecting an app tab clears the preview selection", () => {
  const opened = previewPaneReducer(EMPTY_PREVIEW_PANE, {
    type: "open",
    source: { name: "a.png", path: "/a.png" },
  });
  const cleared = previewPaneReducer(opened, { type: "select", id: null });
  assert.equal(cleared.selectedId, null);
  assert.equal(cleared.tabs.length, 1);
});

test("closing the selected preview can fall back to another preview", () => {
  let state = EMPTY_PREVIEW_PANE;
  state = previewPaneReducer(state, {
    type: "open",
    source: { name: "a.md", path: "/a.md" },
  });
  state = previewPaneReducer(state, {
    type: "open",
    source: { name: "b.md", path: "/b.md" },
  });
  const first = state.tabs[0]?.id ?? "";
  const second = state.tabs[1]?.id ?? "";
  const closed = previewPaneReducer(state, {
    type: "close",
    id: second,
    fallbackPreviewId: first,
  });
  assert.deepEqual(
    closed.tabs.map((tab) => tab.id),
    [first],
  );
  assert.equal(closed.selectedId, first);
});

test("adjacent pane tabs prefer the neighbour on the left", () => {
  assert.equal(
    adjacentPaneTabId(["app-1", "app-2"], ["preview:a", "preview:b"], "preview:b"),
    "preview:a",
  );
  assert.equal(
    adjacentPaneTabId(["app-1"], ["preview:a"], "app-1"),
    "preview:a",
  );
  assert.equal(adjacentPaneTabId(["app-1"], [], "app-1"), null);
  assert.equal(
    adjacentPaneTabId(["app-1", "app-2"], ["preview:a"], "app-1"),
    "app-2",
  );
});
