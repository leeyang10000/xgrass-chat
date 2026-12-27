#!/usr/bin/env node
// Copies the canonical built-in app shared UI files (kept in the knowledge
// app) so every copy stays byte-identical:
//   theme.css, theme.js   -> library, tasks, browser, terminal
//   hoststate.js          -> library, browser, terminal (the apps that keep
//                            persistent preferences on the host; tasks and
//                            knowledge do not need it)
//
//   node scripts/sync-builtin-theme.mjs          # copy
//   node scripts/sync-builtin-theme.mjs --check  # exit 1 when a copy has drifted
import { copyFileSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const source = join(root, "built-in-apps", "knowledge", "app", "ui");
const uiDir = (id) => join(root, "built-in-apps", id, "app", "ui");
const plan = [
  { files: ["theme.css", "theme.js"], targets: ["library", "tasks", "browser", "terminal"] },
  { files: ["hoststate.js"], targets: ["library", "browser", "terminal"] },
];
const check = process.argv.includes("--check");

let drifted = false;
for (const { files, targets } of plan) {
  for (const file of files) {
    const canonical = readFileSync(join(source, file));
    for (const dir of targets.map(uiDir)) {
      const target = join(dir, file);
      let same = false;
      try {
        same = canonical.equals(readFileSync(target));
      } catch {
        same = false;
      }
      if (same) continue;
      if (check) {
        drifted = true;
        console.error(`drifted: ${target}`);
      } else {
        copyFileSync(join(source, file), target);
        console.log(`synced: ${target}`);
      }
    }
  }
}
if (check && drifted) process.exit(1);
