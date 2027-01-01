import assert from "node:assert/strict";
import test from "node:test";
import { DEFAULT_LINK_OPEN, normalizeLinkOpen } from "./linkOpen.ts";

test("link open defaults to an in-app tab and only external is the other mode", () => {
  assert.equal(DEFAULT_LINK_OPEN, "app");
  assert.equal(normalizeLinkOpen(undefined), "app");
  assert.equal(normalizeLinkOpen(null), "app");
  assert.equal(normalizeLinkOpen("app"), "app");
  assert.equal(normalizeLinkOpen("external"), "external");
  assert.equal(normalizeLinkOpen("popup"), "app");
});
