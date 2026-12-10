import test from "node:test";
import assert from "node:assert/strict";
import { imageSrc } from "./image-src.ts";

test("absolute local image paths resolve for every supported format", () => {
  for (const name of ["a.png", "a.jpeg", "a.webp", "a.svg", "角色 设定.ico"]) {
    const src = imageSrc(`/Users/me/作品/${name}`);
    assert.ok(src, name);
    assert.match(src, /^\/api\/attachment\?path=/u, name);
  }
});

test("Windows and file URLs resolve to the same attachment route", () => {
  assert.ok(imageSrc("C:\\Users\\me\\shot.PNG"));
  assert.ok(imageSrc("file:///Users/me/photo%20one.webp"));
  assert.match(imageSrc("file:///Users/me/photo%20one.webp") ?? "", /photo%20one\.webp/u);
});

test("remote images pass through untouched", () => {
  assert.equal(
    imageSrc("https://example.com/a.png"),
    "https://example.com/a.png",
  );
  assert.equal(
    imageSrc("http://example.com/b.svg?raw=1"),
    "http://example.com/b.svg?raw=1",
  );
});

test("local non-images are not treated as markdown images or links", () => {
  assert.equal(imageSrc("/Users/me/notes.txt"), undefined);
  assert.equal(imageSrc("C:\\Users\\me\\report.pdf"), undefined);
  assert.equal(imageSrc("file:///Users/me/archive.zip"), undefined);
  assert.equal(imageSrc("javascript:alert(1)"), undefined);
});
