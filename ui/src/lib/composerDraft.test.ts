import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import {
  chatComposerDraftKey,
  cloneMentions,
  cloneQuotes,
  createMemoryComposerDraftStore,
  emptyComposerDraft,
  filesSignature,
  isEmptyComposerDraft,
  loadComposerDraft,
  persistComposerDraft,
  readLocalComposerDraft,
  setComposerDraftLocalStorage,
  setComposerDraftStore,
  storedFilesToFiles,
  taskComposerDraftKey,
} from "./composerDraft.ts";

function memoryLocalStorage() {
  const data = new Map<string, string>();
  return {
    getItem(key: string) {
      return data.has(key) ? data.get(key)! : null;
    },
    setItem(key: string, value: string) {
      data.set(key, value);
    },
    removeItem(key: string) {
      data.delete(key);
    },
  };
}

afterEach(() => {
  setComposerDraftStore(null);
  setComposerDraftLocalStorage(undefined);
});

describe("composer draft keys", () => {
  it("scopes chat and task drafts separately", () => {
    assert.equal(chatComposerDraftKey("http://127.0.0.1:9"), "chat:http://127.0.0.1:9");
    assert.equal(taskComposerDraftKey("node-a", 12), "task:node-a:12");
  });
});

describe("composer draft emptiness", () => {
  it("treats whitespace as a real draft", () => {
    assert.equal(isEmptyComposerDraft(emptyComposerDraft()), true);
    assert.equal(isEmptyComposerDraft({ ...emptyComposerDraft(), text: " " }), false);
  });

  it("counts files, mentions, and quotes", () => {
    const file = new File([new Uint8Array([1, 2, 3])], "shot.png", {
      type: "image/png",
    });
    assert.equal(isEmptyComposerDraft({ ...emptyComposerDraft(), files: [file] }), false);
    assert.equal(
      isEmptyComposerDraft({
        ...emptyComposerDraft(),
        mentions: [{ path: "src/a.ts", kind: "file" }],
      }),
      false,
    );
    assert.equal(
      isEmptyComposerDraft({ ...emptyComposerDraft(), quotes: ["quoted"] }),
      false,
    );
  });
});

describe("composer draft cloning", () => {
  it("keeps only file/dir mentions and string quotes", () => {
    assert.deepEqual(
      cloneMentions([
        { path: "src", kind: "dir" },
        { path: "a.ts", kind: "file" },
        { path: "bad", kind: "link" as "file" },
      ]),
      [
        { path: "src", kind: "dir" },
        { path: "a.ts", kind: "file" },
      ],
    );
    assert.deepEqual(cloneQuotes(["a", undefined as unknown as string, "b"]), ["a", "b"]);
  });
});

describe("composer draft persistence", () => {
  it("round-trips text, mentions, quotes, and file bytes", async () => {
    const store = createMemoryComposerDraftStore();
    const local = memoryLocalStorage();
    setComposerDraftStore(store);
    setComposerDraftLocalStorage(local);
    const file = new File([new Uint8Array([9, 8, 7, 6])], "note.txt", {
      type: "text/plain",
      lastModified: 1_700_000_000_000,
    });
    const key = chatComposerDraftKey("node-1");
    await persistComposerDraft(key, {
      text: "please look at this",
      files: [file],
      mentions: [{ path: "README.md", kind: "file" }],
      quotes: ["> earlier"],
    });
    const localDraft = readLocalComposerDraft(key);
    assert.equal(localDraft?.text, "please look at this");
    assert.equal(localDraft?.files.length, 0);
    const loaded = await loadComposerDraft(key);
    assert.equal(loaded?.text, "please look at this");
    assert.deepEqual(loaded?.mentions, [{ path: "README.md", kind: "file" }]);
    assert.deepEqual(loaded?.quotes, ["> earlier"]);
    assert.equal(loaded?.files.length, 1);
    assert.equal(loaded?.files[0]?.name, "note.txt");
    assert.equal(loaded?.files[0]?.type, "text/plain");
    assert.deepEqual(
      [...new Uint8Array(await loaded!.files[0]!.arrayBuffer())],
      [9, 8, 7, 6],
    );
  });

  it("clears both stores when the composer is emptied", async () => {
    const store = createMemoryComposerDraftStore();
    const local = memoryLocalStorage();
    setComposerDraftStore(store);
    setComposerDraftLocalStorage(local);
    const key = taskComposerDraftKey("node-1", 4);
    await persistComposerDraft(key, {
      text: "temp",
      files: [],
      mentions: [],
      quotes: [],
    });
    await persistComposerDraft(key, emptyComposerDraft());
    assert.equal(readLocalComposerDraft(key), null);
    assert.equal(await loadComposerDraft(key), null);
  });

  it("reuses stored file blobs when only text changes", async () => {
    const store = createMemoryComposerDraftStore();
    const local = memoryLocalStorage();
    setComposerDraftStore(store);
    setComposerDraftLocalStorage(local);
    const key = chatComposerDraftKey("node-2");
    const file = new File([new Uint8Array([1, 2])], "a.png", { type: "image/png" });
    await persistComposerDraft(
      key,
      { text: "one", files: [file], mentions: [], quotes: [] },
      { filesChanged: true },
    );
    await persistComposerDraft(
      key,
      { text: "two", files: [], mentions: [], quotes: [] },
      { filesChanged: false },
    );
    const loaded = await loadComposerDraft(key);
    assert.equal(loaded?.text, "two");
    assert.equal(loaded?.files[0]?.name, "a.png");
  });

  it("rebuilds File objects from stored blobs", () => {
    const blob = new Blob([new Uint8Array([4, 5])], { type: "image/jpeg" });
    const files = storedFilesToFiles([
      { name: "shot.jpg", type: "image/jpeg", lastModified: 12, blob },
    ]);
    assert.equal(files.length, 1);
    assert.equal(files[0]?.name, "shot.jpg");
    assert.equal(files[0]?.type, "image/jpeg");
    assert.equal(files[0]?.lastModified, 12);
  });

  it("signatures files by name, size, and timestamp", () => {
    const left = new File([new Uint8Array([1])], "a.txt", { lastModified: 10 });
    const right = new File([new Uint8Array([1])], "a.txt", { lastModified: 11 });
    assert.notEqual(filesSignature([left]), filesSignature([right]));
    assert.equal(filesSignature([left]), filesSignature([left]));
  });
});
