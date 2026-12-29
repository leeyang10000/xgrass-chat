# Agent notes

## UI/UX: `ui-ux-pro-max` (required)

Any task that designs, builds, reviews, or fixes UI (pages, components, layout, styling, accessibility, interaction, typography, color, charts) **must** load and follow `@built-in-skills/ui-ux-pro-max` before writing or changing interface code.

1. Read `built-in-skills/ui-ux-pro-max/SKILL.md`.
2. For xgrass-chat apps, also read `built-in-skills/ui-ux-pro-max/xgrass.md` first — host tokens override catalog palettes and fonts.
3. Run the skill's search workflow (`scripts/search.py`) instead of inventing visual direction.

Do not skip this skill for UI work. Skip it only for pure backend, API, infrastructure, or other non-visual tasks.

## Logo and brand marks: `logo-design`

Any task that designs, redesigns, critiques, or exports a logo, wordmark, monogram, app icon, or favicon (including for an xgrass-chat app) **must** load and follow `@built-in-skills/logo-design` before producing the mark.

1. Read `built-in-skills/logo-design/SKILL.md` and follow its workflow: brief, concepts, audit, checkpoint, kit.
2. When the mark appears inside an app UI, also follow the `ui-ux-pro-max` section above, including its `xgrass.md` overlay. Prefer a one-colour SVG that uses `currentColor` or host tokens so it follows theme and palette.
3. Write outputs into the app's own `app/` tree (for example `app/ui/assets/`), never into `built-in-skills/` or `data/`. `app.json` `icon` stays a short emoji or glyph.
4. The bundled copy is the upstream lite layout: catalog metadata only, no reference logo SVGs. Do not use `--refs-industry` or `--format paths` (they point at missing files); pass your own competitor SVGs with `--refs`. Never copy, trace, or imitate a third-party mark.

Skip it for work that does not involve a logo or brand mark.

## Built-in apps: bump `app.json` version

Any change under `built-in-apps/{id}/app/` **must** bump that app's `app.json` `version` (patch is enough). Seed only replaces `$XGRASS_HOME/apps/{id}/app/` when the bundled version is newer; same version leaves the installed copy stale.

Shared `theme.css` / `theme.js` / `hoststate.js`: bump **every** built-in `app.json` that receives the copy, then run `node scripts/sync-builtin-theme.mjs`.

## Cargo `target/`

Use the default workspace `target/` directory. Do not pass `--target-dir`, do not set `CARGO_TARGET_DIR`, and do not create extra trees such as `target-http`, `target-tests`, or `target-agent`.

A second target dir misses incremental caches, duplicates gigabytes of artifacts, and leaves junk in the repo tree.

If `target/debug/xgrass-harness.exe` is locked (usually `npm run tauri dev` / a running sidecar), do not work around it with another target dir. Skip that binary-linked test, or ask to stop the sidecar first.
