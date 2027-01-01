#!/usr/bin/env node
// Protocol smoke test for the offline DeepSeek CUA runtime:
// initialize -> tools/list (exactly three tools) -> API reference ->
// cross-call variable persistence without touching the desktop -> reset clears
// variables -> clean stdin-EOF shutdown.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const EXPECTED_TOOLS = [
  "cua_get_api_reference",
  "cua_run_code",
  "cua_reset",
];

class RpcClient {
  constructor(child) {
    this.child = child;
    this.nextId = 1;
    this.pending = new Map();
    this.stderr = "";
    let buffer = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      buffer += chunk;
      let index;
      while ((index = buffer.indexOf("\n")) >= 0) {
        const line = buffer.slice(0, index).trim();
        buffer = buffer.slice(index + 1);
        if (!line) continue;
        let message;
        try {
          message = JSON.parse(line);
        } catch (error) {
          this.failAll(new Error(`invalid JSON from CUA runtime: ${line.slice(0, 200)} (${error})`));
          continue;
        }
        if (message.id !== undefined && this.pending.has(message.id)) {
          const { resolve: settle, reject, timer } = this.pending.get(message.id);
          clearTimeout(timer);
          this.pending.delete(message.id);
          if (message.error) reject(new Error(JSON.stringify(message.error)));
          else settle(message.result);
        }
      }
    });
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (chunk) => {
      this.stderr += chunk;
      if (this.stderr.length > 16000) this.stderr = this.stderr.slice(-8000);
    });
    child.once("exit", (code, signal) => {
      this.failAll(new Error(`CUA runtime exited early (code=${code}, signal=${signal}): ${this.stderr}`));
    });
  }

  failAll(error) {
    for (const { reject, timer } of this.pending.values()) {
      clearTimeout(timer);
      reject(error);
    }
    this.pending.clear();
  }

  request(method, params, timeoutMs = 90000) {
    const id = this.nextId++;
    return new Promise((settle, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CUA runtime timed out on ${method}: ${this.stderr}`));
      }, timeoutMs);
      this.pending.set(id, { resolve: settle, reject, timer });
      this.child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    });
  }

  notify(method, params) {
    this.child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method, params })}\n`);
  }
}

function textOf(result) {
  if (!result || !Array.isArray(result.content)) return "";
  return result.content
    .filter((item) => item.type === "text")
    .map((item) => item.text)
    .join("\n");
}

export async function runSmoke(runtimeDir) {
  const root = resolve(runtimeDir);
  for (const required of ["launch.mjs", "manifest.json", "package.json"]) {
    if (!existsSync(join(root, required))) {
      throw new Error(`CUA runtime is missing ${required} in ${root}`);
    }
  }
  const manifest = JSON.parse(readFileSync(join(root, "manifest.json"), "utf8"));
  if (manifest.profile !== "cua-mcp" || manifest.entry !== "launch.mjs") {
    throw new Error("CUA runtime manifest does not describe the cua-mcp launcher");
  }
  const home = mkdtempSync(join(tmpdir(), "xgrass-cua-home-"));
  const workspace = mkdtempSync(join(tmpdir(), "xgrass-cua-ws-"));
  const child = spawn(process.execPath, [join(root, "launch.mjs")], {
    cwd: workspace,
    env: {
      ...process.env,
      DSH_HOME: home,
      DSH_CUA_WORKSPACE: workspace,
      DSH_CUA_CONSENT: "elicit",
      DSH_TELEMETRY_DISABLED: "1",
    },
    stdio: ["pipe", "pipe", "pipe"],
  });
  const rpc = new RpcClient(child);
  try {
    const init = await rpc.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: { elicitation: { form: {} } },
      clientInfo: { name: "xgrass-cua-smoke", version: "1.0.0" },
    });
    if (init?.serverInfo?.name !== "dsh_cua") {
      throw new Error(`unexpected MCP server identity: ${JSON.stringify(init?.serverInfo)}`);
    }
    rpc.notify("notifications/initialized", {});
    const list = await rpc.request("tools/list", {});
    const names = (list?.tools ?? []).map((tool) => tool.name).sort();
    if (JSON.stringify(names) !== JSON.stringify([...EXPECTED_TOOLS].sort())) {
      throw new Error(`unexpected CUA tools: ${JSON.stringify(names)}`);
    }
    const reference = await rpc.request("tools/call", {
      name: "cua_get_api_reference",
      arguments: {},
    });
    const referenceText = textOf(reference);
    if (referenceText.length < 4000 || !referenceText.includes("cua.getApp")) {
      throw new Error("cua_get_api_reference did not return the complete API reference");
    }
    const set = await rpc.request("tools/call", {
      name: "cua_run_code",
      arguments: {
        description: "persist a variable without touching the desktop",
        code: "globalThis.__xgrassCuaSmokeValue = 41; inspect('set')",
      },
    });
    if (!textOf(set).includes("set")) {
      throw new Error(`first cua_run_code failed: ${JSON.stringify(set)}`);
    }
    const read = await rpc.request("tools/call", {
      name: "cua_run_code",
      arguments: {
        description: "read the persisted variable",
        code: "inspect(globalThis.__xgrassCuaSmokeValue + 1)",
      },
    });
    if (!textOf(read).includes("42")) {
      throw new Error(`cross-call variable did not persist: ${JSON.stringify(read)}`);
    }
    const reset = await rpc.request("tools/call", { name: "cua_reset", arguments: {} });
    if (reset?.isError || !textOf(reset).includes("Program environment cleared")) {
      throw new Error(`cua_reset failed: ${JSON.stringify(reset)}`);
    }
    const after = await rpc.request("tools/call", {
      name: "cua_run_code",
      arguments: {
        description: "verify reset discarded the variable",
        code: "inspect(typeof globalThis.__xgrassCuaSmokeValue)",
      },
    });
    if (!textOf(after).includes("undefined")) {
      throw new Error(`cua_reset kept old variables: ${JSON.stringify(after)}`);
    }
    const exitCode = await new Promise((settle, reject) => {
      const timer = setTimeout(() => reject(new Error("CUA runtime did not exit on stdin EOF")), 15000);
      child.once("exit", (code) => {
        clearTimeout(timer);
        settle(code);
      });
      child.stdin.end();
    });
    if (exitCode !== 0) {
      throw new Error(`CUA runtime exited with ${exitCode}: ${rpc.stderr}`);
    }
    return { manifest, tools: names, referenceLength: referenceText.length };
  } catch (error) {
    if (!child.killed) child.kill();
    throw error;
  } finally {
    rmSync(home, { recursive: true, force: true });
    rmSync(workspace, { recursive: true, force: true });
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const arg = process.argv[2];
  if (!arg) {
    console.error("usage: node scripts/cua-runtime-smoke.mjs <cua-runtime-dir>");
    process.exit(2);
  }
  runSmoke(arg)
    .then((result) => {
      console.log(
        `[cua-smoke] ok: ${result.tools.join(", ")} (reference ${result.referenceLength} chars)`,
      );
    })
    .catch((error) => {
      console.error(`[cua-smoke] ${error instanceof Error ? error.message : String(error)}`);
      process.exit(1);
    });
}
