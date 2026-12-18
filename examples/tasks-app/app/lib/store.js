"use strict";

// One shared business layer used by both the HTTP service (UI clicks) and the
// stdio MCP server (worker tool calls). All durable state lives in
// XGRASS_APP_DATA/tasks.json; processes never share in-memory state.

const fs = require("fs");
const path = require("path");
const crypto = require("crypto");

function dataDir() {
  const dir = process.env.XGRASS_APP_DATA;
  if (!dir) throw new Error("XGRASS_APP_DATA is not set");
  fs.mkdirSync(dir, { recursive: true });
  return dir;
}

function storeFile() {
  return path.join(dataDir(), "tasks.json");
}

function lockFile() {
  return path.join(dataDir(), "tasks.lock");
}

function sleep(ms) {
  const buffer = new SharedArrayBuffer(4);
  Atomics.wait(new Int32Array(buffer), 0, 0, ms);
}

function withLock(fn) {
  const lock = lockFile();
  const deadline = Date.now() + 3000;
  let fd = null;
  while (fd === null) {
    try {
      fd = fs.openSync(lock, "wx");
    } catch (error) {
      if (Date.now() > deadline) {
        throw appError("BUSY", "task store is busy; try again");
      }
      sleep(20);
    }
  }
  try {
    return fn();
  } finally {
    try {
      fs.closeSync(fd);
    } catch (_error) {
      // ignore
    }
    try {
      fs.unlinkSync(lock);
    } catch (_error) {
      // ignore
    }
  }
}

function appError(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

function readState() {
  const file = storeFile();
  if (!fs.existsSync(file)) {
    return { revision: 0, tasks: [] };
  }
  const raw = fs.readFileSync(file, "utf8");
  const parsed = JSON.parse(raw);
  return {
    revision: Number(parsed.revision) || 0,
    tasks: Array.isArray(parsed.tasks) ? parsed.tasks : [],
  };
}

function writeState(state) {
  const file = storeFile();
  const temp = file + ".tmp-" + process.pid + "-" + crypto.randomUUID();
  fs.writeFileSync(temp, JSON.stringify(state, null, 2), "utf8");
  fs.renameSync(temp, file);
}

function normalizeTitle(value) {
  const title = typeof value === "string" ? value.trim() : "";
  if (!title) throw appError("INVALID_ARGUMENTS", "title must not be empty");
  if (title.length > 500) {
    throw appError("INVALID_ARGUMENTS", "title must be at most 500 characters");
  }
  return title;
}

function list() {
  return withLock(() => readState());
}

function get(input) {
  const id = input && typeof input.id === "string" ? input.id.trim() : "";
  if (!id) throw appError("INVALID_ARGUMENTS", "id is required");
  return withLock(() => {
    const state = readState();
    const task = state.tasks.find((item) => item.id === id);
    if (!task) throw appError("NOT_FOUND", "task " + id + " was not found");
    return { revision: state.revision, task };
  });
}

function create(input) {
  const title = normalizeTitle(input && input.title);
  const requestedId =
    input && typeof input.id === "string" ? input.id.trim() : "";
  return withLock(() => {
    const state = readState();
    if (requestedId) {
      // Idempotent write: retrying with the same client id returns the
      // already committed entity instead of creating a duplicate.
      const existing = state.tasks.find((item) => item.id === requestedId);
      if (existing) {
        return { revision: state.revision, task: existing, created: false };
      }
    }
    const now = new Date().toISOString();
    const task = {
      id: requestedId || "task-" + crypto.randomUUID(),
      title,
      done: false,
      createdAt: now,
      updatedAt: now,
    };
    state.tasks.push(task);
    state.revision += 1;
    writeState(state);
    return { revision: state.revision, task, created: true };
  });
}

function update(input) {
  const id = input && typeof input.id === "string" ? input.id.trim() : "";
  if (!id) throw appError("INVALID_ARGUMENTS", "id is required");
  return withLock(() => {
    const state = readState();
    if (
      input.expectedRevision !== undefined &&
      input.expectedRevision !== null &&
      Number(input.expectedRevision) !== state.revision
    ) {
      throw appError(
        "CONFLICT",
        "revision changed; reading the latest state is required"
      );
    }
    const index = state.tasks.findIndex((item) => item.id === id);
    if (index === -1) throw appError("NOT_FOUND", "task " + id + " was not found");
    const current = state.tasks[index];
    const nextTitle =
      input.title === undefined ? current.title : normalizeTitle(input.title);
    const nextDone =
      input.done === undefined ? current.done : Boolean(input.done);
    if (nextTitle === current.title && nextDone === current.done) {
      return { revision: state.revision, task: current, changed: false };
    }
    const task = {
      ...current,
      title: nextTitle,
      done: nextDone,
      updatedAt: new Date().toISOString(),
    };
    state.tasks[index] = task;
    state.revision += 1;
    writeState(state);
    return { revision: state.revision, task, changed: true };
  });
}

module.exports = { list, get, create, update, appError };
