import test from "node:test";
import assert from "node:assert/strict";
import {
  assignTabBlob,
  blobForTab,
  blobTypeForTab,
  openPlaceholderTab,
} from "./openInTab.ts";

test("blobTypeForTab prefers HTML and PDF so the browser renders the tab", () => {
  assert.equal(blobTypeForTab("report.html"), "text/html;charset=utf-8");
  assert.equal(blobTypeForTab("index.HTM"), "text/html;charset=utf-8");
  assert.equal(blobTypeForTab("deck.pdf"), "application/pdf");
  assert.equal(blobTypeForTab("photo.png"), "image/png");
  assert.equal(blobTypeForTab("notes.md"), "text/markdown;charset=utf-8");
  assert.equal(blobTypeForTab("data.bin"), "application/octet-stream");
  assert.equal(blobTypeForTab("clip.webm", "video/webm"), "video/webm");
});

test("blobForTab encodes text and bytes with the tab MIME", () => {
  const html = blobForTab({ name: "page.html", text: "<h1>hi</h1>" });
  assert.equal(html.type, "text/html;charset=utf-8");
  const png = blobForTab({ name: "a.png", bytes: new Uint8Array([1, 2, 3]) });
  assert.equal(png.type, "image/png");
  assert.equal(png.size, 3);
  assert.throws(() => blobForTab({ name: "empty.bin" }), /没有可打开的内容/);
});

test("openPlaceholderTab uses about:blank so the click stays a user gesture", () => {
  const calls: Array<[string, string]> = [];
  const fake = { location: { replace() {} }, close() {}, opener: {} };
  const tab = openPlaceholderTab((url, target) => {
    calls.push([url, target]);
    return fake as unknown as Window;
  });
  assert.deepEqual(calls, [["about:blank", "_blank"]]);
  assert.equal(tab, fake);
  assert.equal(
    openPlaceholderTab(() => null),
    null,
  );
});

test("assignTabBlob replaces the placeholder and drops opener", () => {
  const created: Blob[] = [];
  const revoked: string[] = [];
  const scheduled: Array<{ fn: () => void; ms: number }> = [];
  const tab = {
    location: { href: "about:blank", replace(url: string) { this.href = url; } },
    opener: {} as unknown,
  };
  const url = assignTabBlob(
    tab,
    new Blob(["<p>x</p>"], { type: "text/html" }),
    (blob) => {
      created.push(blob);
      return "blob:tab-1";
    },
    (value) => revoked.push(value),
    (fn, ms) => scheduled.push({ fn, ms }),
  );
  assert.equal(url, "blob:tab-1");
  assert.equal(tab.location.href, "blob:tab-1");
  assert.equal(tab.opener, null);
  assert.equal(created.length, 1);
  assert.equal(scheduled[0]?.ms, 60_000);
  scheduled[0]?.fn();
  assert.deepEqual(revoked, ["blob:tab-1"]);
});
