import test from "node:test";
import assert from "node:assert/strict";
import {
  approvalCardFor,
  approvalPendingCopy,
  pendingOpenTaskId,
  routeApproval,
} from "./approvalSurface.ts";

const lead = { requestId: "lead", taskId: null };
const worker = { requestId: "worker", taskId: 7 };
const other = { requestId: "other", taskId: 9 };

test("lead approvals mount the card only in the main composer", () => {
  assert.deepEqual(routeApproval(lead, null), {
    kind: "card",
    where: "composer",
  });
  assert.equal(approvalCardFor(lead, null), lead);
  assert.equal(approvalCardFor(lead, 7), null);
  assert.deepEqual(routeApproval(lead, 7), {
    kind: "pending",
    where: "task",
    reason: "lead",
  });
});

test("worker approvals mount the card only on the owning task", () => {
  assert.deepEqual(routeApproval(worker, 7), {
    kind: "card",
    where: "task",
    taskId: 7,
  });
  assert.equal(approvalCardFor(worker, 7), worker);
  assert.equal(approvalCardFor(worker, null), null);
  assert.equal(approvalCardFor(worker, 9), null);
  assert.deepEqual(routeApproval(worker, null), {
    kind: "pending",
    where: "composer",
    taskId: 7,
  });
  assert.deepEqual(routeApproval(other, 7), {
    kind: "pending",
    where: "task",
    reason: "other",
    taskId: 9,
  });
});

test("a missing approval never mounts a card on either surface", () => {
  assert.equal(routeApproval(null, null), null);
  assert.equal(routeApproval(null, 7), null);
  assert.equal(approvalCardFor(null, null), null);
});

test("pending entries open the owning task or return to chat", () => {
  assert.equal(pendingOpenTaskId(routeApproval(worker, null)!), 7);
  assert.equal(pendingOpenTaskId(routeApproval(other, 7)!), 9);
  assert.equal(pendingOpenTaskId(routeApproval(lead, 7)!), null);
  assert.equal(pendingOpenTaskId(routeApproval(worker, 7)!), null);

  const t = (key: string, vars?: Record<string, string | number>) =>
    vars?.name ? `${key}:${vars.name}` : key;
  assert.deepEqual(
    approvalPendingCopy(routeApproval(lead, 7)!, t, (id) => `#${id}`),
    {
      title: "approval.pendingLead",
      hint: "approval.pendingLeadHint",
      actionLabel: "approval.backToChat",
    },
  );
  assert.deepEqual(
    approvalPendingCopy(routeApproval(worker, null)!, t, (id) => `#${id}`),
    {
      title: "approval.pendingTask:#7",
      hint: "approval.pendingTaskHint",
      actionLabel: "approval.openTask",
    },
  );
});
