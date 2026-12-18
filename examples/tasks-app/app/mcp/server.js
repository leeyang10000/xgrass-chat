"use strict";

// Minimal stdio MCP server (newline-delimited JSON-RPC 2.0) that calls the
// same shared business layer as the UI service.
const readline = require("readline");
const path = require("path");
const store = require(path.join(__dirname, "..", "lib", "store.js"));

const send = (value) => process.stdout.write(JSON.stringify(value) + "\n");

const TOOLS = [
  {
    name: "list_tasks",
    description: "List every task with the current shared revision.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
  },
  {
    name: "get_task",
    description: "Read one task by its stable id.",
    inputSchema: {
      type: "object",
      properties: { id: { type: "string" } },
      required: ["id"],
      additionalProperties: false,
    },
  },
  {
    name: "create_task",
    description:
      "Create a task. Pass a client-chosen id to make retries idempotent.",
    inputSchema: {
      type: "object",
      properties: {
        title: { type: "string" },
        id: { type: "string" },
      },
      required: ["title"],
      additionalProperties: false,
    },
  },
  {
    name: "update_task",
    description:
      "Update a task title or done flag. Returns CONFLICT when expectedRevision is stale.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string" },
        title: { type: "string" },
        done: { type: "boolean" },
        expectedRevision: { type: "integer" },
      },
      required: ["id"],
      additionalProperties: false,
    },
  },
];

function callTool(name, args) {
  switch (name) {
    case "list_tasks":
      return store.list();
    case "get_task":
      return store.get(args);
    case "create_task":
      return store.create(args);
    case "update_task":
      return store.update(args);
    default:
      throw store.appError("UNKNOWN_TOOL", "unknown tool " + name);
  }
}

function handleRequest(request) {
  const id = request.id;
  if (request.method === "initialize") {
    send({
      jsonrpc: "2.0",
      id,
      result: {
        protocolVersion: "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "tasks", version: "0.1.0" },
      },
    });
    return;
  }
  if (request.method === "tools/list") {
    send({ jsonrpc: "2.0", id, result: { tools: TOOLS } });
    return;
  }
  if (request.method === "tools/call") {
    const params = request.params || {};
    const name = params.name;
    const args = params.arguments || {};
    try {
      const result = callTool(name, args);
      send({
        jsonrpc: "2.0",
        id,
        result: {
          content: [{ type: "text", text: JSON.stringify(result) }],
        },
      });
    } catch (error) {
      const payload = {
        error: {
          code: error.code || "INTERNAL",
          message: error.message || String(error),
        },
      };
      send({
        jsonrpc: "2.0",
        id,
        result: {
          isError: true,
          content: [{ type: "text", text: JSON.stringify(payload) }],
        },
      });
    }
    return;
  }
  if (id !== undefined) {
    send({ jsonrpc: "2.0", id, result: {} });
  }
}

const rl = readline.createInterface({ input: process.stdin });
rl.on("line", (line) => {
  let request;
  try {
    request = JSON.parse(line);
  } catch (_error) {
    return;
  }
  handleRequest(request);
});
