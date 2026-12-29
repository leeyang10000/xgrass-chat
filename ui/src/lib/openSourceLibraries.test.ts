import test from "node:test";
import assert from "node:assert/strict";
import { OPEN_SOURCE_LIBRARIES } from "./openSourceLibraries.ts";

test("open source notices list well-known shipped libraries", () => {
  const names = OPEN_SOURCE_LIBRARIES.map((library) => library.name);
  assert.equal(new Set(names).size, names.length);
  for (const library of OPEN_SOURCE_LIBRARIES) {
    assert.ok(library.name);
    assert.ok(library.license);
    assert.match(library.url, /^https:\/\//);
  }
  for (const required of ["Tauri", "React", "xterm.js", "SQLite"]) {
    assert.ok(names.includes(required), `missing ${required}`);
  }
  for (const excluded of ["Rust", "Geist", "OpenHowNet", "Princeton WordNet 3.0"]) {
    assert.equal(names.includes(excluded), false, `should omit ${excluded}`);
  }
});
