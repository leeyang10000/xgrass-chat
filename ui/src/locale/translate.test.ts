import test from "node:test";
import assert from "node:assert/strict";
import { normalizeLocale, translate } from "./translate.ts";

test("unknown locales fall back to Chinese", () => {
  assert.equal(normalizeLocale("en"), "en");
  assert.equal(normalizeLocale("zh"), "zh");
  assert.equal(normalizeLocale("fr"), "zh");
  assert.equal(normalizeLocale(undefined), "zh");
});

test("missing keys fall back to Chinese then the key itself", () => {
  assert.equal(translate("en", "usage.title"), "Turn usage");
  assert.equal(translate("zh", "process.row.thinkingDone"), "思考完成");
  assert.equal(translate("en", "process.row.thinkingDone"), "Thought");
  assert.equal(translate("en", "no.such.key"), "no.such.key");
});

test("count selects one/other forms", () => {
  assert.equal(translate("en", "counts.commands", { count: 1 }), "1 command");
  assert.equal(translate("en", "counts.commands", { count: 9 }), "9 commands");
  assert.equal(translate("zh", "counts.commands", { count: 1 }), "1 条命令");
  assert.equal(translate("zh", "counts.thoughts", { count: 22 }), "22 次思考");
});
