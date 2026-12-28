import assert from "node:assert/strict";
import test from "node:test";
import { catalogFetchesRemote } from "./providerCatalog.ts";

test("only opencode-go fetches the live model listing without a typed URL", () => {
  assert.equal(catalogFetchesRemote("opencode-go"), true);
  assert.equal(catalogFetchesRemote(" opencode-go "), true);
  assert.equal(catalogFetchesRemote("opencode"), false);
  assert.equal(catalogFetchesRemote("openai"), false);
  assert.equal(catalogFetchesRemote(""), false);
});
