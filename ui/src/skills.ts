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

/** Built-in slash commands that take priority over skills with the same name. */
export interface BuiltinSlashCommand {
  name: "plan" | "agent" | "compact";
  descriptionKey: string;
}

export const BUILTIN_SLASH_COMMANDS: readonly BuiltinSlashCommand[] = [
  { name: "plan", descriptionKey: "composer.builtinPlan" },
  { name: "agent", descriptionKey: "composer.builtinAgent" },
  { name: "compact", descriptionKey: "composer.builtinCompact" },
];

export function filterBuiltinCommands(query: string): BuiltinSlashCommand[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [...BUILTIN_SLASH_COMMANDS];
  return BUILTIN_SLASH_COMMANDS.filter((command) =>
    command.name.startsWith(needle),
  );
}

/** A parsed `/plan` / `/plan off` / `/agent` gesture. */
export interface ModeCommand {
  active: boolean;
  /** Text to send after switching, if any. */
  text: string;
}

/**
 * Parse a first-word mode gesture. `/plan` alone switches without sending;
 * `/plan <body>` switches and sends the body; `/plan off` and `/agent` leave
 * Plan mode without sending anything.
 */
export function parseModeCommand(draft: string): ModeCommand | null {
  const trimmed = draft.trim();
  if (!trimmed.startsWith("/")) return null;
  const head = trimmed.split(/\s+/, 1)[0];
  const name = head.slice(1).toLowerCase();
  const rest = trimmed.slice(head.length).trim();

  if (name === "agent") {
    return rest ? null : { active: false, text: "" };
  }
  if (name !== "plan") return null;
  if (!rest) return { active: true, text: "" };
  if (rest.toLowerCase() === "off") return { active: false, text: "" };
  return { active: true, text: rest };
}

/**
 * Whether the draft is one of the composer's own gestures rather than a task
 * description: `/plan`, `/plan off`, `/plan <body>`, `/agent` or `/compact`.
 * Plan mode must not wrap these in another `/plan …` command.
 */
export function isComposerCommand(draft: string): boolean {
  if (parseModeCommand(draft)) return true;
  return parseCompactCommand(draft) !== null;
}

/** A parsed `/compact` gesture. The command takes no arguments. */
export interface CompactCommand {
  /** Extra words after `/compact`; the caller reports usage. */
  usage: boolean;
}

/** Recognize only an exact first-word `/compact`, with no arguments. */
export function parseCompactCommand(draft: string): CompactCommand | null {
  const trimmed = draft.trim();
  if (!trimmed.startsWith("/")) return null;
  const head = trimmed.split(/\s+/, 1)[0];
  if (head.slice(1).toLowerCase() !== "compact") return null;
  return { usage: trimmed.slice(head.length).trim().length > 0 };
}
