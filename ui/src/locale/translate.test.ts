import test from "node:test";
import assert from "node:assert/strict";
import { normalizeLocale, translate } from "./translate.ts";

test("new interface keys reach both dictionaries", () => {
  assert.equal(translate("en", "settings.nav.about"), "About");
  assert.equal(translate("en", "settings.nav.general"), "General");
  assert.equal(translate("en", "settings.nav.skills"), "Skills");
  assert.equal(translate("en", "settings.nav.mcp"), "MCP");
  assert.equal(translate("zh", "settings.nav.general"), "通用");
  assert.equal(translate("zh", "settings.nav.skills"), "技能");
  assert.equal(translate("zh", "settings.nav.mcp"), "MCP");
  assert.equal(translate("en", "composer.placeholder"), "How can I help?");
  assert.equal(translate("en", "user.queued"), "Queued");
  assert.equal(translate("en", "queue.title", { count: 2 }), "2 queued messages");
  assert.equal(
    translate("en", "provider.validation.idRequired"),
    "Provider ID cannot be empty",
  );
  assert.notEqual(translate("zh", "settings.nav.about"), "settings.nav.about");
  assert.equal(translate("zh", "agent.skills"), "技能");
  assert.equal(translate("en", "agent.mcp"), "MCP servers");
  assert.equal(translate("en", "composer.skillUserOnly"), "User only");
  assert.equal(translate("zh", "tool.skill", { name: "review" }), "加载技能 review");
});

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
