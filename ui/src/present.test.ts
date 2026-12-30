import test from "node:test";
import assert from "node:assert/strict";
import {
  fileBasename,
  mergePresentedFiles,
  presentedFromDetails,
  presentedPathsMatch,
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

test("relative and absolute spellings of the same file collapse", () => {
  const merged = mergePresentedFiles(
    [
      {
        path: "guji.html",
        description: "《咕叽创世纪》单文件像素复刻",
        taskId: 11,
      },
    ],
    [
      {
        path: "D:\\work\\tasks\\11\\guji.html",
        description: "《咕叽创世纪》像素风单文件复刻",
      },
    ],
  );
  assert.deepEqual(merged, [
    {
      path: "D:\\work\\tasks\\11\\guji.html",
      description: "《咕叽创世纪》像素风单文件复刻",
      taskId: 11,
    },
  ]);
});

test("a files array with mixed slash and relative paths is unique", () => {
  assert.deepEqual(
    presentedFromDetails({
      files: [
        { path: "guji.html", description: "draft" },
        { path: "C:/work/guji.html", description: "final" },
        { path: "C:\\work\\guji.html", description: "final" },
      ],
    }),
    [{ path: "C:/work/guji.html", description: "final" }],
  );
});

test("windows drive letters and long-path prefixes match", () => {
  assert.equal(
    presentedPathsMatch("C:\\work\\out.md", "c:/work/out.md"),
    true,
  );
  assert.equal(
    presentedPathsMatch("\\\\?\\C:\\work\\out.md", "C:/work/out.md"),
    true,
  );
  assert.equal(presentedPathsMatch("a/out.md", "b/out.md"), false);
});

test("windows absolute and relative declarations of the same task collapse", () => {
  const merged = mergePresentedFiles(
    [
      {
        path: "pelican-cycling.svg",
        description: "鹈鹕骑行",
        taskId: 1,
      },
    ],
    [
      {
        path: "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
        description: "鹈鹕骑行 SVG",
      },
    ],
  );
  assert.deepEqual(merged, [
    {
      path: "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
      description: "鹈鹕骑行 SVG",
      taskId: 1,
    },
  ]);
});

test("slash and backslash spellings of the same absolute path collapse", () => {
  const merged = mergePresentedFiles(
    [
      {
        path: "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
        taskId: 1,
      },
    ],
    [
      {
        path: "C:/Users/SKU1/.xgrass-chat/workspace/tasks/1/pelican-cycling.svg",
        taskId: 1,
      },
    ],
  );
  assert.equal(merged.length, 1);
  assert.equal(
    merged[0].path,
    "C:\\Users\\SKU1\\.xgrass-chat\\workspace\\tasks\\1\\pelican-cycling.svg",
  );
});

test("same file name under different task ids stays separate", () => {
  const merged = mergePresentedFiles(
    [
      {
        path: "C:\\work\\tasks\\1\\pelican-cycling.svg",
        taskId: 1,
      },
      {
        path: "C:/work/tasks/2/pelican-cycling.svg",
        taskId: 2,
      },
      {
        path: "pelican-cycling.svg",
        taskId: 2,
      },
    ],
    [],
  );
  assert.equal(merged.length, 2);
  assert.deepEqual(
    merged.map((file) => file.taskId),
    [1, 2],
  );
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
