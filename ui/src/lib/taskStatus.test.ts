import test from "node:test";
import assert from "node:assert/strict";
import { isLiveTaskStatus, taskStatusKey } from "./taskStatus.ts";

test("only live task statuses offer the interrupt action", () => {
  for (const status of ["pending", "running", "waiting_user"]) {
    assert.equal(isLiveTaskStatus(status), true, status);
  }
  for (const status of ["completed", "failed", "interrupted", "sleeping"]) {
    assert.equal(isLiveTaskStatus(status), false, status);
  }
});

test("task cards map every settled status to its own label", () => {
  assert.equal(taskStatusKey("completed"), "task.status.completed");
  assert.equal(taskStatusKey("failed"), "task.status.failed");
  assert.equal(taskStatusKey("interrupted"), "task.status.interrupted");
  assert.equal(taskStatusKey("waiting_user"), "task.status.waitingUser");
});
