import test from "node:test";
import assert from "node:assert/strict";
import {
  appendUniqueAttachment,
  ingestTaskAttachment,
  registerTaskAttachmentSink,
} from "./taskAttachmentSink.ts";

test("screenshot attachments go to the open task overlay", () => {
  const received: File[] = [];
  const unregister = registerTaskAttachmentSink((file) => {
    received.push(file);
  });
  const file = new File([new Uint8Array([1, 2, 3])], "shot.png", {
    type: "image/png",
  });
  assert.equal(ingestTaskAttachment(file), true);
  assert.equal(received.length, 1);
  assert.equal(received[0], file);
  unregister();
  assert.equal(ingestTaskAttachment(file), false);
});

test("the last-mounted task overlay receives the capture", () => {
  const first: File[] = [];
  const second: File[] = [];
  const stopFirst = registerTaskAttachmentSink((file) => first.push(file));
  const stopSecond = registerTaskAttachmentSink((file) => second.push(file));
  const file = new File([new Uint8Array([9])], "later.png", {
    type: "image/png",
  });
  assert.equal(ingestTaskAttachment(file), true);
  assert.equal(first.length, 0);
  assert.equal(second.length, 1);
  stopSecond();
  assert.equal(ingestTaskAttachment(file), true);
  assert.equal(first.length, 1);
  stopFirst();
});

test("duplicate name and size are not appended twice", () => {
  const file = new File([new Uint8Array([1, 2])], "shot.png", {
    type: "image/png",
  });
  const same = new File([new Uint8Array([1, 2])], "shot.png", {
    type: "image/png",
  });
  const next = new File([new Uint8Array([1, 2, 3])], "shot.png", {
    type: "image/png",
  });
  assert.equal(appendUniqueAttachment([file], same).length, 1);
  assert.equal(appendUniqueAttachment([file], next).length, 2);
});
