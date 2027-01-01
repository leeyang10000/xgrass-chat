/**
 * One pending approval mounts a full ApprovalCard on exactly one composer:
 * the lead chat when it has no task, or the open task that owns it. Other
 * surfaces show a pending entry that opens the owner without a second card.
 */

export type ApprovalOwner = {
  taskId?: number | null;
};

export type ApprovalRoute =
  | { kind: "card"; where: "composer" }
  | { kind: "card"; where: "task"; taskId: number }
  | { kind: "pending"; where: "composer"; taskId: number }
  | { kind: "pending"; where: "task"; reason: "lead" }
  | { kind: "pending"; where: "task"; reason: "other"; taskId: number };

export type ApprovalPendingCopy = {
  title: string;
  hint: string;
  actionLabel: string;
};

/** Where the current approval should render relative to the open task pane. */
export function routeApproval(
  approval: ApprovalOwner | null,
  openTaskId: number | null,
): ApprovalRoute | null {
  if (!approval) return null;
  const owner = approval.taskId ?? null;
  if (owner == null) {
    return openTaskId == null
      ? { kind: "card", where: "composer" }
      : { kind: "pending", where: "task", reason: "lead" };
  }
  if (openTaskId === owner) {
    return { kind: "card", where: "task", taskId: owner };
  }
  if (openTaskId == null) {
    return { kind: "pending", where: "composer", taskId: owner };
  }
  return { kind: "pending", where: "task", reason: "other", taskId: owner };
}

/** Full card only on the matching composer; otherwise null. */
export function approvalCardFor<T extends ApprovalOwner>(
  approval: T | null,
  openTaskId: number | null,
): T | null {
  const route = routeApproval(approval, openTaskId);
  return route?.kind === "card" ? approval : null;
}

/** Task to open from a pending entry; null means return to the lead chat. */
export function pendingOpenTaskId(route: ApprovalRoute): number | null {
  if (route.kind !== "pending") return null;
  if (route.where === "composer") return route.taskId;
  if (route.reason === "other") return route.taskId;
  return null;
}

export function approvalPendingCopy(
  route: ApprovalRoute,
  t: (key: string, vars?: Record<string, string | number>) => string,
  taskName: (taskId: number) => string,
): ApprovalPendingCopy | null {
  if (route.kind !== "pending") return null;
  const taskId = pendingOpenTaskId(route);
  if (taskId == null) {
    return {
      title: t("approval.pendingLead"),
      hint: t("approval.pendingLeadHint"),
      actionLabel: t("approval.backToChat"),
    };
  }
  return {
    title: t("approval.pendingTask", { name: taskName(taskId) }),
    hint: t("approval.pendingTaskHint"),
    actionLabel: t("approval.openTask"),
  };
}
