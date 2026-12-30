import test from "node:test";
import assert from "node:assert/strict";
import { hlsPathFromUrl, hlsPlaylistPath } from "./hlsPreview.ts";

test("hls playlist path stays a relative node route", () => {
  assert.equal(
    hlsPlaylistPath("C%3A%2Fwork%2Fclip.mp4"),
    "/api/attachment/hls?path=C%3A%2Fwork%2Fclip.mp4",
  );
});

test("hls loader extracts the node path from page-origin and lan-proxy URLs", () => {
  assert.equal(
    hlsPathFromUrl("/api/attachment/hls?path=clip.mp4"),
    "/api/attachment/hls?path=clip.mp4",
  );
  assert.equal(
    hlsPathFromUrl("http://localhost:1420/api/attachment/hls/seg?path=clip.mp4&name=seg_00000.ts"),
    "/api/attachment/hls/seg?path=clip.mp4&name=seg_00000.ts",
  );
  assert.equal(
    hlsPathFromUrl(
      "http://127.0.0.1:9/lan-proxy?origin=https://node.example&path=%2Fapi%2Fattachment%2Fhls%3Fpath%3Dclip.mp4",
    ),
    "/api/attachment/hls?path=clip.mp4",
  );
});
