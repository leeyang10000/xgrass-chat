import test from "node:test";
import assert from "node:assert/strict";
import {
  formatDanmakuSize,
  parseDanmakuSearch,
  validDanmakuTarget,
} from "./danmakuBox.ts";

test("rejects path-escaping danmaku download targets", () => {
  assert.equal(validDanmakuTarget("repo001", "01/aabbccddeeff00112233445566778899"), true);
  assert.equal(validDanmakuTarget("repo1", "01/aabbccddeeff00112233445566778899"), false);
  assert.equal(validDanmakuTarget("repo001", "../secret"), false);
  assert.equal(validDanmakuTarget("repo001", "01/not-a-hash"), false);
});

test("parseDanmakuSearch keeps suggested and drops invalid rows", () => {
  const parsed = parseDanmakuSearch({
    query: "进击的巨人",
    suggested: {
      id: "dmrepository/repo001/01/aabbccddeeff00112233445566778899",
      name: "进击的巨人 第01话",
      from: "bilibili",
      size: 205982,
      score: 1280,
      package: false,
      repo: "repo001",
      file: "01/aabbccddeeff00112233445566778899",
    },
    results: [
      {
        name: "进击的巨人 第01话",
        from: "bilibili",
        size: 205982,
        score: 1280,
        repo: "repo001",
        file: "01/aabbccddeeff00112233445566778899",
      },
      { name: "evil", repo: "repo001", file: "../nope" },
      { name: "missing-file", repo: "repo001" },
    ],
  });
  assert.equal(parsed.query, "进击的巨人");
  assert.equal(parsed.results.length, 1);
  assert.equal(parsed.results[0]?.name, "进击的巨人 第01话");
  assert.equal(parsed.suggested?.score, 1280);
  assert.equal(formatDanmakuSize(205982), "201.2 KB");
});
