import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Lib = require("./lib.js");

test("knowledge access hash, query and host paths follow the built-in capability convention", () => {
  assert.equal(Lib.parseAccessHash("#knowledgeAccess=abc123", "knowledgeAccess"), "abc123");
  assert.equal(Lib.parseAccessHash("#libraryAccess=nope", "knowledgeAccess"), "");
  assert.equal(Lib.buildQuery({ collectionId: "col-1", offset: 0 }), "?collectionId=col-1&offset=0");
  const nested = "/apps/release/knowledge/ui/ui/index.html";
  assert.equal(Lib.hostCapabilityBase(nested, "knowledge"), "/apps/release/knowledge/knowledge");
  assert.equal(Lib.hostFocusPath(nested), "/apps/release/knowledge/focus");
});

test("supported upload types are limited to PDF DOCX PPTX Markdown and TXT", () => {
  for (const name of ["a.pdf", "b.docx", "c.pptx", "d.md", "e.markdown", "f.txt", "F.TXT"]) {
    assert.equal(Lib.isSupportedFile(name), true, name);
  }
  for (const name of ["a.exe", "b.html", "c.svg", "noext", "", ".md", "dir/readme.md"]) {
    if (name === "dir/readme.md") {
      assert.equal(Lib.isSupportedFile(name), true);
      continue;
    }
    assert.equal(Lib.isSupportedFile(name), false, name);
  }
  assert.equal(Lib.fileTypeLabel("report.markdown"), "MD");
  assert.equal(Lib.fileTypeLabel("slides.pptx"), "PPTX");
});

test("chunk planning and small helpers avoid zero/NaN pagination", () => {
  assert.deepEqual(Lib.planChunks(0), { chunks: 0, chunkSize: 0 });
  assert.deepEqual(Lib.planChunks(512 * 1024), { chunks: 1, chunkSize: 512 * 1024 });
  assert.deepEqual(Lib.planChunks(512 * 1024 + 1, 512 * 1024), {
    chunks: 2,
    chunkSize: 512 * 1024,
  });
  assert.equal(Lib.pdfPageSpec(0), "1");
  assert.equal(Lib.pdfPageSpec(3), "1-3");
  assert.equal(Lib.pdfPageSpec(25), "1-8");
  assert.equal(Lib.formatBytes(2048), "2.0 KB");
  assert.equal(Lib.validateDocumentId("kb-abc_1.2"), true);
  assert.equal(Lib.validateDocumentId("../x"), false);
});

test("knowledge static UI never injects HTML and uses the access header with chunked uploads", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  assert.ok(!app.includes("innerHTML"));
  assert.ok(!app.includes("eval("));
  assert.ok(!app.includes("document.write"));
  assert.ok(!app.includes("EventSource"));
  assert.ok(app.includes("x-knowledge-access"));
  assert.ok(app.includes("knowledgeAccess"));
  assert.ok(app.includes('hostCapabilityBase(window.location.pathname, "knowledge")'));
  assert.ok(app.includes("uploads"));
  assert.ok(app.includes("chunks"));
  assert.ok(app.includes("from-artifact"));
});
