(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  }
  root.XgrassTerminalGeometry = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // True only when the measured content box can hold at least the minimum
  // visible grid. Sizes are already content-box measurements (after CSS
  // padding/border are excluded) and cell sizes come from the rendered screen.
  function canFitGrid(availableWidth, availableHeight, cellWidth, cellHeight, minCols, minRows) {
    var minC = typeof minCols === "number" ? minCols : 2;
    var minR = typeof minRows === "number" ? minRows : 1;
    if (
      !(availableWidth > 0) ||
      !(availableHeight > 0) ||
      !(cellWidth > 0) ||
      !(cellHeight > 0)
    ) {
      return false;
    }
    var cols = Math.floor((availableWidth + 0.001) / cellWidth);
    var rows = Math.floor((availableHeight + 0.001) / cellHeight);
    return cols >= minC && rows >= minR;
  }

  function cellSizeFromScreen(screenWidth, screenHeight, cols, rows) {
    if (
      !(screenWidth > 0) ||
      !(screenHeight > 0) ||
      !(cols > 0) ||
      !(rows > 0)
    ) {
      return null;
    }
    return {
      width: screenWidth / cols,
      height: screenHeight / rows,
    };
  }

  // Mirrors FitAddon.proposeDimensions: parseInt of the *parent* CSS size,
  // minus the xterm element's own padding and optional scrollbar. Host
  // padding on that parent is therefore counted as usable grid space.
  function fitAddonGrid(
    parentWidth,
    parentHeight,
    cellWidth,
    cellHeight,
    scrollbarWidth,
    xtermPadX,
    xtermPadY
  ) {
    if (!(cellWidth > 0) || !(cellHeight > 0)) return null;
    var height = parseInt(parentHeight, 10);
    var width = Math.max(0, parseInt(parentWidth, 10));
    if (!(height >= 0) || isNaN(height) || isNaN(width)) return null;
    var rowsPx = height - (xtermPadY || 0);
    var colsPx = width - (xtermPadX || 0) - (scrollbarWidth || 0);
    return {
      cols: Math.max(2, Math.floor(colsPx / cellWidth)),
      rows: Math.max(1, Math.floor(rowsPx / cellHeight)),
    };
  }

  function gridPixelOverflow(availableWidth, availableHeight, cellWidth, cellHeight, cols, rows) {
    if (!(cellWidth > 0) || !(cellHeight > 0) || !(cols > 0) || !(rows > 0)) {
      return null;
    }
    return {
      x: Math.max(0, cols * cellWidth - availableWidth),
      y: Math.max(0, rows * cellHeight - availableHeight),
    };
  }

  // Public xterm buffer state: viewportY === baseY while following the bottom.
  function isViewportFollowingBottom(buffer) {
    if (
      !buffer ||
      typeof buffer.viewportY !== "number" ||
      typeof buffer.baseY !== "number"
    ) {
      return true;
    }
    return buffer.viewportY >= buffer.baseY;
  }

  return {
    canFitGrid: canFitGrid,
    cellSizeFromScreen: cellSizeFromScreen,
    fitAddonGrid: fitAddonGrid,
    gridPixelOverflow: gridPixelOverflow,
    isViewportFollowingBottom: isViewportFollowingBottom,
  };
});
