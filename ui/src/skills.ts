import type { SkillInfo } from "./types";

/**
 * The draft query when the composer should show its `/` skill menu: the whole
 * draft is `/` followed by a name fragment with no whitespace yet. Returns
 * `null` once the user typed an argument or a space.
 */
export function slashQuery(draft: string): string | null {
  if (!draft.startsWith("/")) return null;
  const rest = draft.slice(1);
  if (!rest) return "";
  if (/\s/.test(rest)) return null;
  // A slash inside the fragment is a path, not a skill name.
  if (rest.includes("/")) return null;
  return rest;
}

/** Filter candidates by name or description, case-insensitively. */
export function filterSkills(skills: SkillInfo[], query: string): SkillInfo[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return skills;
  return skills.filter(
    (skill) =>
      skill.name.toLowerCase().includes(needle) ||
      skill.description.toLowerCase().includes(needle),
  );
}
