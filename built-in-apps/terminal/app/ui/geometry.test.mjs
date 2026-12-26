import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Geometry = require("./geometry.js");

test("canFitGrid requires at least one row and two columns in the content box", () => {
  assert.equal(Geometry.canFitGrid(626, 298, 7.8, 18, 2, 1), true);
  assert.equal(Geometry.canFitGrid(626, 17.9, 7.8, 18, 2, 1), false);
  assert.equal(Geometry.canFitGrid(15.5, 298, 7.8, 18, 2, 1), false);
  assert.equal(Geometry.canFitGrid(16, 18, 7.8, 18, 2, 1), true);
  assert.equal(Geometry.canFitGrid(0, 298, 7.8, 18, 2, 1), false);
  assert.equal(Geometry.canFitGrid(626, 298, 0, 18, 2, 1), false);
  assert.equal(Geometry.canFitGrid(626, 298, 7.8, 0, 2, 1), false);
  assert.equal(Geometry.canFitGrid(NaN, 298, 7.8, 18, 2, 1), false);
});

test("cellSizeFromScreen derives cell metrics only from valid rendered grids", () => {
  assert.deepEqual(Geometry.cellSizeFromScreen(624, 306, 80, 17), {
    width: 7.8,
    height: 18,
  });
  assert.equal(Geometry.cellSizeFromScreen(0, 306, 80, 17), null);
  assert.equal(Geometry.cellSizeFromScreen(624, 306, 0, 17), null);
  assert.equal(Geometry.cellSizeFromScreen(624, 306, 80, 0), null);
});

test("isViewportFollowingBottom only follows when viewportY reaches baseY", () => {
  assert.equal(
    Geometry.isViewportFollowingBottom({ viewportY: 120, baseY: 120 }),
    true,
  );
  assert.equal(
    Geometry.isViewportFollowingBottom({ viewportY: 119, baseY: 120 }),
    false,
  );
  assert.equal(Geometry.isViewportFollowingBottom(null), true);
  assert.equal(Geometry.isViewportFollowingBottom({}), true);
});

test("FitAddon on a padded host overcounts the content box; an inner fit box does not", () => {
  // Recorded clipping baseline: 14px host padding on a border-box parent
  // (padding: 8px 6px 6px 8px) at fontSize 14 / lineHeight 1.15.
  const hostWidth = 640;
  const hostHeight = 312;
  const padX = 14;
  const padY = 14;
  const contentWidth = hostWidth - padX;
  const contentHeight = hostHeight - padY;
  const cellWidth = 7.8;
  const cellHeight = 18;

  const oldGrid = Geometry.fitAddonGrid(
    hostWidth,
    hostHeight,
    cellWidth,
    cellHeight,
    0,
    0,
    0,
  );
  assert.deepEqual(oldGrid, { cols: 82, rows: 17 });
  const oldOverflow = Geometry.gridPixelOverflow(
    contentWidth,
    contentHeight,
    cellWidth,
    cellHeight,
    oldGrid.cols,
    oldGrid.rows,
  );
  assert.ok(oldOverflow);
  assert.ok(Math.abs(oldOverflow.x - 13.6) < 1e-9);
  assert.equal(oldOverflow.y, 8);

  const newGrid = Geometry.fitAddonGrid(
    contentWidth,
    contentHeight,
    cellWidth,
    cellHeight,
    0,
    0,
    0,
  );
  assert.deepEqual(newGrid, { cols: 80, rows: 16 });
  assert.deepEqual(
    Geometry.gridPixelOverflow(
      contentWidth,
      contentHeight,
      cellWidth,
      cellHeight,
      newGrid.cols,
      newGrid.rows,
    ),
    { x: 0, y: 0 },
  );
  assert.equal(
    Geometry.canFitGrid(contentWidth, contentHeight, cellWidth, cellHeight, 2, 1),
    true,
  );
});

test("inner fit stays inside the content box across 1px height steps", () => {
  const cellWidth = 7.8;
  const cellHeight = 18;
  const contentWidth = 626;
  const padX = 14;
  const padY = 14;
  let sawOldClip = false;
  for (let height = 280; height <= 320; height += 1) {
    const inner = Geometry.fitAddonGrid(
      contentWidth,
      height,
      cellWidth,
      cellHeight,
      0,
      0,
      0,
    );
    const innerOverflow = Geometry.gridPixelOverflow(
      contentWidth,
      height,
      cellWidth,
      cellHeight,
      inner.cols,
      inner.rows,
    );
    assert.ok(innerOverflow);
    assert.ok(innerOverflow.x < 1e-9, "inner x overflow at " + height);
    assert.equal(innerOverflow.y, 0, "inner y overflow at " + height);
    const outer = Geometry.fitAddonGrid(
      contentWidth + padX,
      height + padY,
      cellWidth,
      cellHeight,
      0,
      0,
      0,
    );
    const outerOverflow = Geometry.gridPixelOverflow(
      contentWidth,
      height,
      cellWidth,
      cellHeight,
      outer.cols,
      outer.rows,
    );
    if (outerOverflow && outerOverflow.y > 1) sawOldClip = true;
  }
  assert.equal(sawOldClip, true);
});
