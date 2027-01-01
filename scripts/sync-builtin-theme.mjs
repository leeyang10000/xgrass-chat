#!/usr/bin/env node
// Keep the host font assets and knowledge's shared UI files byte-identical:
//   Geist font and OFL    -> all built-in apps (including local-models and share)
//   theme.css, theme.js   -> library, tasks, browser, terminal, schedule, local-models, share
//   hoststate.js          -> library, browser, terminal (the apps that keep
//                            persistent preferences on the host; tasks,
//                            knowledge and schedule do not need it)
//
// After changing theme.css / theme.js, bump every built-in app.json version
// so seed upgrades $XGRASS_HOME copies, then run this script.
//
//   node scripts/sync-builtin-theme.mjs          # copy
//   node scripts/sync-builtin-theme.mjs --check  # exit 1 when a copy has drifted
import { copyFileSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const uiDir = (id) => join(root, "built-in-apps", id, "app", "ui");
const copies = ["library", "tasks", "browser", "terminal", "schedule", "local-models", "share"];
const plan = [
  // App frames have their own font sets and can run on a different origin.
  {
    source: join(root, "ui", "src", "assets", "fonts"),
    files: ["Geist-Variable.woff2", "Geist-OFL.txt"],
    targets: ["knowledge", ...copies],
  },
  { files: ["theme.css", "theme.js"], targets: copies },
  { files: ["hoststate.js"], targets: ["library", "browser", "terminal"] },
];
const check = process.argv.includes("--check");

let drifted = false;
for (const { source = uiDir("knowledge"), files, targets } of plan) {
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
