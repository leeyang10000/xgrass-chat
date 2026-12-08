import test from "node:test";
import assert from "node:assert/strict";
import { filterSkills, slashQuery } from "./skills.ts";
import type { SkillInfo } from "./types.ts";

const skills: SkillInfo[] = [
  { name: "review", description: "Review code changes", disableModelInvocation: false },
  { name: "release-notes", description: "Write release notes", disableModelInvocation: true },
];

test("slash menu opens at the start of the draft and closes after a space", () => {
  assert.equal(slashQuery("/"), "");
  assert.equal(slashQuery("/rev"), "rev");
  assert.equal(slashQuery("/review the diff"), null);
  assert.equal(slashQuery("/usr/bin"), null);
  assert.equal(slashQuery("hello /rev"), null);
  assert.equal(slashQuery("https://example.com"), null);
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
