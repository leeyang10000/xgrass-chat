import test from "node:test";
import assert from "node:assert/strict";
import { filterSkills, slashQuery, stripSlashToken } from "./skills.ts";
import {
  filterBuiltinCommands,
  isComposerCommand,
  parseCompactCommand,
  parseModeCommand,
} from "./skills.ts";
import type { SkillInfo } from "./types.ts";

const skills: SkillInfo[] = [
  { name: "review", description: "Review code changes", disableModelInvocation: false },
  { name: "release-notes", description: "Write release notes", disableModelInvocation: true },
];

test("slash menu stays open while the draft starts with a command token", () => {
  assert.equal(slashQuery("/"), "");
  assert.equal(slashQuery("/rev"), "rev");
  assert.equal(slashQuery("/review the diff"), "review");
  assert.equal(slashQuery("/plan 改一下2D版本的那个"), "plan");
  assert.equal(slashQuery("/usr/bin"), null);
  assert.equal(slashQuery("hello /rev"), null);
  assert.equal(slashQuery("https://example.com"), null);
});

test("choosing a builtin strips only its leading token", () => {
  assert.equal(stripSlashToken("/plan 改一下"), "改一下");
  assert.equal(stripSlashToken("/agent"), "");
  assert.equal(stripSlashToken("/pl some task"), "some task");
  assert.equal(stripSlashToken("plain"), "plain");
});

test("filter matches names and descriptions", () => {
  assert.deepEqual(
    filterSkills(skills, "rev").map((skill) => skill.name),
    ["review"],
  );
  assert.deepEqual(
    filterSkills(skills, "notes").map((skill) => skill.name),
    ["release-notes"],
  );
  assert.deepEqual(filterSkills(skills, ""), skills);
  assert.deepEqual(filterSkills(skills, "missing"), []);
});

test("user-only skills stay selectable", () => {
  const picked = filterSkills(skills, "release");
  assert.equal(picked.length, 1);
  assert.equal(picked[0].disableModelInvocation, true);
});

test("built-in mode commands sort ahead of skills", () => {
  assert.deepEqual(
    filterBuiltinCommands("p").map((command) => command.name),
    ["plan"],
  );
  assert.deepEqual(
    filterBuiltinCommands("a").map((command) => command.name),
    ["agent"],
  );
  assert.deepEqual(
    filterBuiltinCommands("").map((command) => command.name),
    ["plan", "agent", "compact"],
  );
  assert.deepEqual(
    filterBuiltinCommands("c").map((command) => command.name),
    ["compact"],
  );
});

test("/plan switches mode, optionally sending the body", () => {
  assert.deepEqual(parseModeCommand("/plan"), { active: true, text: "" });
  assert.deepEqual(parseModeCommand("  /plan 写方案 "), {
    active: true,
    text: "写方案",
  });
  assert.deepEqual(parseModeCommand("/plan off"), { active: false, text: "" });
  assert.deepEqual(parseModeCommand("/agent"), { active: false, text: "" });
  assert.equal(parseModeCommand("/agent now"), null);
  assert.equal(parseModeCommand("/review"), null);
  assert.equal(parseModeCommand("plan"), null);
});

test("/compact accepts no arguments", () => {
  assert.deepEqual(parseCompactCommand("/compact"), { usage: false });
  assert.deepEqual(parseCompactCommand("  /compact  "), { usage: false });
  assert.deepEqual(parseCompactCommand("/compact now"), { usage: true });
  assert.equal(parseCompactCommand("/compactx"), null);
  assert.equal(parseCompactCommand("/review"), null);
  assert.equal(parseCompactCommand("compact"), null);
});

test("composer gestures are never wrapped in another /plan", () => {
  assert.equal(isComposerCommand("/agent"), true);
  assert.equal(isComposerCommand("/plan"), true);
  assert.equal(isComposerCommand("/plan off"), true);
  assert.equal(isComposerCommand("/plan 写方案"), true);
  assert.equal(isComposerCommand("/compact"), true);
  assert.equal(isComposerCommand("/agent now"), false);
  assert.equal(isComposerCommand("/review"), false);
  assert.equal(isComposerCommand("plain task"), false);
});
