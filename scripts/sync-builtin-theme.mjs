#!/usr/bin/env node
// Copies the canonical built-in app theme files (kept in the knowledge app)
// into every other built-in app (library, tasks, browser, terminal) so all
// copies stay byte-identical.
//
//   node scripts/sync-builtin-theme.mjs          # copy
//   node scripts/sync-builtin-theme.mjs --check  # exit 1 when a copy has drifted
import { copyFileSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const source = join(root, "built-in-apps", "knowledge", "app", "ui");
const targets = ["library", "tasks", "browser", "terminal"].map((id) => join(root, "built-in-apps", id, "app", "ui"));
const files = ["theme.css", "theme.js"];
const check = process.argv.includes("--check");

let drifted = false;
for (const file of files) {
  const canonical = readFileSync(join(source, file));
  for (const dir of targets) {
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
if (check && drifted) process.exit(1);
