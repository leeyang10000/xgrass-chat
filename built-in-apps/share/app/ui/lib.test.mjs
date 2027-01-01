import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");
const I18n = require("./i18n.js");
const here = dirname(fileURLToPath(import.meta.url));

test("host API paths resolve beside /ui/ for release and nested entries", () => {
  const nested = "/apps/release/share/ui/ui/index.html";
  assert.equal(Lib.hostCapabilityBase(nested, "share"), "/apps/release/share/share");
  assert.equal(
    Lib.hostCapabilityBase("/apps/release/share/ui/index.html", "share"),
    "/apps/release/share/share",
  );
  assert.equal(
    Lib.hostCapabilityBase("/apps/dev/7/share/ui/ui/index.html", "share"),
    "/apps/dev/7/share/share",
  );
  assert.equal(Lib.buildQuery({ name: "a b" }), "?name=a%20b");
  assert.equal(Lib.buildQuery({}), "");
});

test("sanitizeFileName strips paths and empty names", () => {
  assert.equal(Lib.sanitizeFileName("../../etc/passwd"), "passwd");
  assert.equal(Lib.sanitizeFileName("notes.txt"), "notes.txt");
  assert.equal(Lib.sanitizeFileName("."), "");
  assert.equal(Lib.sanitizeFileName(".."), "");
  assert.equal(Lib.sanitizeFileName(""), "");
});

test("filterFiles searches names and sorts newest first", () => {
  const files = [
    { id: "a", name: "old.txt", updatedAt: 1 },
    { id: "b", name: "Notes.md", updatedAt: 3 },
    { id: "c", name: "photo.png", updatedAt: 2 },
  ];
  assert.deepEqual(Lib.filterFiles(files, "").map((file) => file.id), ["b", "c", "a"]);
  assert.deepEqual(Lib.filterFiles(files, "note").map((file) => file.id), ["b"]);
});

test("shouldApplyRemotePad ignores older or dirty local edits", () => {
  assert.equal(Lib.shouldApplyRemotePad({ rev: 1, dirty: false, text: "a" }, { rev: 2, text: "b" }), true);
  assert.equal(Lib.shouldApplyRemotePad({ rev: 2, dirty: false, text: "a" }, { rev: 2, text: "b" }), false);
  assert.equal(Lib.shouldApplyRemotePad({ rev: 1, dirty: true, text: "local" }, { rev: 3, text: "remote" }), false);
  assert.equal(Lib.shouldApplyRemotePad({ rev: 1, dirty: true, text: "same" }, { rev: 3, text: "same" }), true);
});

test("formatBytes uses binary steps", () => {
  assert.equal(Lib.formatBytes(0), "0 B");
  assert.equal(Lib.formatBytes(512), "512 B");
  assert.equal(Lib.formatBytes(2048), "2 KB");
});

test("createSseParser splits events across chunks", () => {
  const events = [];
  const parser = Lib.createSseParser((event) => events.push(event));
  parser.push("event: pad\ndata: {\"rev\":1}\n\neve");
  parser.push("nt: files\ndata: {}\n\n");
  parser.flush();
  assert.deepEqual(events, [
    { event: "pad", data: '{"rev":1}' },
    { event: "files", data: "{}" },
  ]);
});

test("zh and en cover the same keys", () => {
  assert.deepEqual(Object.keys(I18n.zh).sort(), Object.keys(I18n.en).sort());
  assert.equal(I18n.t("zh", "title"), "共享");
  assert.equal(I18n.t("en", "files.upload"), "Upload");
});

test("index.html loads the theme before styles and app.js uses live host sync", () => {
  const html = readFileSync(join(here, "index.html"), "utf8");
  const head = html.slice(0, html.indexOf("<body"));
  assert.ok(head.includes('href="theme.css"'));
  assert.ok(head.includes('href="style.css"'));
  assert.ok(head.indexOf('href="theme.css"') < head.indexOf('href="style.css"'));
  assert.ok(head.includes('<script src="theme.js"></script>'));
  assert.ok(html.includes("viewport-fit=cover"));

  const app = readFileSync(join(here, "app.js"), "utf8");
  assert.ok(app.includes("XgrassTheme"));
  assert.match(app, /Theme\.start\(/);
  assert.ok(app.includes("Theme.onChange"));
  assert.ok(app.includes('hostCapabilityBase(window.location.pathname, "share")'));
  assert.ok(!app.includes("/messages"));
  assert.ok(!app.includes("XGRASS_APP_MESSAGE_TOKEN"));
});
