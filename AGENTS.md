# Agent notes

## Cargo `target/`

Use the default workspace `target/` directory. Do not pass `--target-dir`, do not set `CARGO_TARGET_DIR`, and do not create extra trees such as `target-http`, `target-tests`, or `target-agent`.

A second target dir misses incremental caches, duplicates gigabytes of artifacts, and leaves junk in the repo tree.

If `target/debug/xgrass-harness.exe` is locked (usually `npm run tauri dev` / a running sidecar), do not work around it with another target dir. Skip that binary-linked test, or ask to stop the sidecar first.
