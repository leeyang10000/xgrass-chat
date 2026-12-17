import test from "node:test";
import assert from "node:assert/strict";
import {
  editFilePreview,
  parseApplyPatch,
  patchFileName,
  previewPatch,
  writeFilePreview,
} from "./patch-preview.ts";

test("write previews full content as numbered additions", () => {
  const preview = writeFilePreview("one\ntwo\n");
  assert.equal(preview.added, 2);
  assert.equal(preview.deleted, 0);
  assert.equal(preview.firstChange, "one");
  assert.deepEqual(preview.hunks[0].lines, ["+one", "+two"]);
  assert.equal(preview.hunks[0].newStart, 1);
});

test("edit previews old and new strings instead of raw new text", () => {
  const preview = editFilePreview("old line\nkeep", "new line\nkeep");
  assert.equal(preview.deleted, 2);
  assert.equal(preview.added, 2);
  assert.deepEqual(preview.hunks[0].lines, [
    "-old line",
    "-keep",
    "+new line",
    "+keep",
  ]);
  assert.equal(preview.firstChange, "new line");
});

test("apply_patch parses add, update, delete, move and end-of-file", () => {
  const input = [
    "*** Begin Patch",
    "*** Add File: one.txt",
    "+hello",
    "+world",
    "*** Update File: one.txt",
    "*** Move to: renamed.txt",
    "@@",
    " hello",
    "-world",
    "+there",
    "*** End of File",
    "*** Delete File: two.txt",
    "*** End Patch",
  ].join("\n");
  const operations = parseApplyPatch(input);
  assert.deepEqual(
    operations.map((operation) => operation.kind),
    ["add", "update", "delete"],
  );
  const preview = previewPatch(input);
  assert.equal(preview.error, "");
  assert.equal(preview.files.length, 3);
  assert.equal(preview.files[0].added, 2);
  assert.equal(preview.files[1].moveTo, "renamed.txt");
  assert.equal(preview.files[1].added, 1);
  assert.equal(preview.files[1].deleted, 1);
  assert.equal(preview.files[1].firstChange, "there");
  assert.equal(patchFileName(preview.files[1]), "renamed.txt");
  assert.equal(preview.files[2].kind, "delete");
  assert.equal(preview.added, 3);
  assert.equal(preview.deleted, 1);
  assert.equal(operations[1].kind, "update");
  if (operations[1].kind === "update") {
    assert.equal(operations[1].hunks[0].endOfFile, true);
  }
});

test("malformed patches report an error instead of throwing", () => {
  const preview = previewPatch("not a patch");
  assert.match(preview.error, /Begin Patch/);
  assert.equal(preview.files.length, 0);
  assert.throws(
    () => parseApplyPatch("*** Begin Patch\n*** Update File: a.txt\n*** End Patch"),
    /no hunks/,
  );
});
