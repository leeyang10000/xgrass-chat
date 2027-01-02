import test from "node:test";
import assert from "node:assert/strict";
import {
  draftStatusAfterEvent,
  isDraftTaskStatus,
  isLiveTaskStatus,
  isRunningTaskStatus,
  isTerminalTaskStatus,
  taskListMarkStatus,
  taskStatusKey,
} from "./taskStatus.ts";

test("only live task statuses offer the interrupt action", () => {
  for (const status of ["pending", "running", "working", "retrying", "waiting_user"]) {
    assert.equal(isLiveTaskStatus(status), true, status);
  }
  for (const status of ["completed", "failed", "interrupted", "sleeping"]) {
    assert.equal(isLiveTaskStatus(status), false, status);
  }
});

test("the composer task list keeps working cards", () => {
  for (const status of ["running", "working", "retrying", "waiting_user"]) {
    assert.equal(isRunningTaskStatus(status), true, status);
  }
  assert.equal(isRunningTaskStatus("pending"), false);
  assert.equal(isRunningTaskStatus("completed"), false);
});

test("terminal task statuses stay sticky on dispatch cards", () => {
  for (const status of ["interrupted", "completed", "failed"]) {
    assert.equal(isTerminalTaskStatus(status), true, status);
  }
  for (const status of ["pending", "running", "working", "waiting_user", undefined]) {
    assert.equal(isTerminalTaskStatus(status), false, String(status));
  }
});

test("sidebar glyphs follow running, settled, and queued statuses", () => {
  assert.equal(taskListMarkStatus("working"), "in_progress");
  assert.equal(taskListMarkStatus("waiting_user"), "in_progress");
  assert.equal(taskListMarkStatus("completed"), "completed");
  assert.equal(taskListMarkStatus("failed"), "cancelled");
  assert.equal(taskListMarkStatus("pending"), "pending");
});

test("task cards map every settled status to its own label", () => {
  assert.equal(taskStatusKey("working"), "task.status.working");
  assert.equal(taskStatusKey("retrying"), "task.status.retrying");
  assert.equal(taskStatusKey("completed"), "task.status.completed");
  assert.equal(taskStatusKey("failed"), "task.status.failed");
  assert.equal(taskStatusKey("interrupted"), "task.status.interrupted");
  assert.equal(taskStatusKey("waiting_user"), "task.status.waitingUser");
});

test("a draft is idle: not running, not live, not terminal", () => {
  assert.equal(isDraftTaskStatus("draft"), true);
  assert.equal(isDraftTaskStatus("pending"), false);
  assert.equal(isDraftTaskStatus(undefined), false);
  assert.equal(taskStatusKey("draft"), "task.status.draft");
  assert.equal(isRunningTaskStatus("draft"), false);
  assert.equal(isLiveTaskStatus("draft"), false);
  assert.equal(isTerminalTaskStatus("draft"), false);
  assert.equal(taskListMarkStatus("draft"), "pending");
});

test("live worker events start a draft; mode switches do not", () => {
  assert.equal(draftStatusAfterEvent("", "working"), "working");
  assert.equal(draftStatusAfterEvent("turn-start", "working"), "working");
  assert.equal(draftStatusAfterEvent("message"), "working");
  assert.equal(draftStatusAfterEvent("message", "sleeping"), "working");
  assert.equal(draftStatusAfterEvent("waiting-user", "sleeping"), "waiting_user");
  assert.equal(draftStatusAfterEvent("retry", "retrying"), "retrying");
  assert.equal(draftStatusAfterEvent("interrupted", "interrupted"), "interrupted");
  assert.equal(draftStatusAfterEvent("mode", "working"), undefined);
  assert.equal(draftStatusAfterEvent("mode", "sleeping"), undefined);
  assert.equal(draftStatusAfterEvent("context", "working"), undefined);
  assert.equal(draftStatusAfterEvent("", "sleeping"), undefined);
  assert.equal(draftStatusAfterEvent("unknown", "draft"), undefined);
});
