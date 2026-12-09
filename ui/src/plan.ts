import type { HistoryTool, PlanCard } from "./types";

/** First markdown heading, matching the harness `exit_plan_mode` title rule. */
export function firstPlanHeading(markdown: string | undefined): string | undefined {
  if (!markdown) return undefined;
  for (const line of markdown.split(/\r?\n/)) {
    const match = /^#{1,6}\s+(.+?)\s*$/.exec(line);
    if (match) return match[1];
  }
  return undefined;
}

function cardFromDetails(
  details: Record<string, unknown> | null | undefined,
  id: string,
): PlanCard | null {
  if (!details) return null;
  const title = typeof details.title === "string" ? details.title : undefined;
  const path = typeof details.path === "string" ? details.path : undefined;
  const plan = typeof details.plan === "string" ? details.plan : undefined;
  if (!title && !path && !plan) return null;
  return {
    id: `plan-${id}`,
    title: title || firstPlanHeading(plan) || "",
    path,
    plan,
  };
}

/**
 * Rebuild the plan file card from one stored `exit_plan_mode` tool call. Older
 * transcripts may only carry the call arguments (no meta/path); those still get
 * a card and preview the embedded markdown.
 */
export function planCardFromTool(tool: HistoryTool): PlanCard | null {
  if (tool.name !== "exit_plan_mode") return null;
  const details = (tool.details as Record<string, unknown> | null | undefined) || null;
  const stored = cardFromDetails(details, tool.id);
  const argPlan = typeof tool.args?.plan === "string" ? tool.args.plan : undefined;
  if (stored) {
    return {
      ...stored,
      title: stored.title || firstPlanHeading(argPlan) || "",
      plan: stored.plan ?? argPlan,
    };
  }
  const title = firstPlanHeading(argPlan);
  if (!argPlan && !title) return null;
  return {
    id: `plan-${tool.id}`,
    title: title || "",
    plan: argPlan,
  };
}

/** Live `tool-end` metadata carries the same `{ title, path, plan }` shape. */
export function planCardFromDetails(
  details: Record<string, unknown> | null | undefined,
  id: string,
): PlanCard | null {
  return cardFromDetails(details, id);
}
