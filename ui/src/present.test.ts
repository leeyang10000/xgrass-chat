import test from "node:test";
import assert from "node:assert/strict";
import {
  fileBasename,
  mergePresentedFiles,
  presentedFromDetails,
  presentedTypeLabel,
} from "./present.ts";
import type { PresentedFile } from "./types";

test("presented files keep declaration order and later paths win", () => {
  const current: PresentedFile[] = [
    { path: "C:/out/report.md", description: "Draft" },
    { path: "C:/out/chart.png" },
  ];
  const merged = mergePresentedFiles(current, [
    { path: "C:/out/notes.txt", description: "Notes" },
    { path: "C:/out/report.md", description: "Final report" },
  ]);
  assert.deepEqual(merged, [
    { path: "C:/out/report.md", description: "Final report" },
    { path: "C:/out/chart.png" },
    { path: "C:/out/notes.txt", description: "Notes" },
  ]);
  assert.equal(mergePresentedFiles(current, []), current);
});

test("later files keep an earlier task id when they omit it", () => {
  const merged = mergePresentedFiles(
    [{ path: "C:/out/report.md", description: "Draft", taskId: 7 }],
    [{ path: "C:/out/report.md", description: "Final report" }],
  );
  assert.deepEqual(merged, [
    { path: "C:/out/report.md", description: "Final report", taskId: 7 },
  ]);
});

test("tool metadata accepts only non-empty path entries", () => {
  assert.deepEqual(
    presentedFromDetails({
      files: [
        {
          path: " C:/out/report.docx ",
          description: " Final deliverable ",
          taskId: 13,
        },
        { path: "  " },
        { description: "no path" },
        "nope",
      ],
    }),
    [
      {
        path: "C:/out/report.docx",
        description: "Final deliverable",
        taskId: 13,
      },
    ],
  );
  assert.deepEqual(presentedFromDetails(null), []);
});

test("names and type labels use Windows and POSIX paths", () => {
  assert.equal(fileBasename("C:\\out\\deck.pptx"), "deck.pptx");
  assert.equal(fileBasename("/tmp/weather.py"), "weather.py");
  assert.equal(presentedTypeLabel("C:/out/deck.pptx", "File"), "PowerPoint");
  assert.equal(presentedTypeLabel("C:/out/chart.png", "File"), "Image");
  assert.equal(presentedTypeLabel("C:/out/icon.ico", "File"), "Image");
  assert.equal(presentedTypeLabel("/tmp/photo.webp", "File"), "Image");
  assert.equal(presentedTypeLabel("C:/out/model.xyz", "File"), "XYZ");
  assert.equal(presentedTypeLabel("C:/out/LICENSE", "File"), "File");
});
