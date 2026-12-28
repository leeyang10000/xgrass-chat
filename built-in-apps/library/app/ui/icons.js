/* Inline SVG icons (currentColor). Built with createElementNS: no markup strings. */
(function (root) {
  "use strict";

  var NS = "http://www.w3.org/2000/svg";

  function r(x, y, w, h, rx) { return ["rect", { x: x, y: y, width: w, height: h, rx: rx || 0 }]; }
  function p(d) { return ["path", { d: d }]; }
  function c(cx, cy, rad) { return ["circle", { cx: cx, cy: cy, r: rad }]; }

  var FILE = p("M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z");
  var FOLD = p("M14 3v5h5");

  var SHAPES = {
    grid: [r(3, 3, 7, 7, 1.5), r(14, 3, 7, 7, 1.5), r(3, 14, 7, 7, 1.5), r(14, 14, 7, 7, 1.5)],
    rows: [p("M4 6h16M4 12h16M4 18h16")],
    search: [c(11, 11, 7), p("m20 20-3.5-3.5")],
    searchx: [c(11, 11, 7), p("m20 20-3.5-3.5M8.5 8.5l5 5M13.5 8.5l-5 5")],
    filter: [p("M4 5h16l-6 7.5V19l-4 1.5v-8z")],
    command: [p("M9 6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3z")],
    more: [p("M5 12h.01M12 12h.01M19 12h.01")],
    refresh: [p("M20 11a8 8 0 0 0-14.9-3M4 5v4h4M4 13a8 8 0 0 0 14.9 3M20 19v-4h-4")],
    close: [p("M18 6 6 18M6 6l12 12")],
    chevleft: [p("m15 18-6-6 6-6")],
    chevright: [p("m9 18 6-6-6-6")],
    back: [p("M19 12H5M12 19l-7-7 7-7")],
    download: [p("M12 4v11M7 11l5 5 5-5M5 20h14")],
    task: [p("M7 17 17 7M8 7h9v9")],
    book: [p("M4 19.5v-15A2.5 2.5 0 0 1 6.5 2H20v20H6.5a2.5 2.5 0 0 1 0-5H20")],
    eye: [p("M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"), c(12, 12, 3)],
    alert: [c(12, 12, 9), p("M12 8v5M12 16.5h.01")],
    inbox: [p("M3 13l3-8h12l3 8v6a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z"), p("M3 13h5l1 3h6l1-3h5")],
    keyboard: [r(2, 6, 20, 12, 2), p("M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10")],
    check: [p("m5 12 5 5L20 7")],
    history: [p("M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5"), p("M12 8v4l3 2")],
    file: [FILE, FOLD],
    folder: [p("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")],
    link: [p("M10 13a5 5 0 0 0 7.07 0l2-2a5 5 0 0 0-7.07-7.07l-1 1"), p("M14 11a5 5 0 0 0-7.07 0l-2 2a5 5 0 0 0 7.07 7.07l1-1")],
    text: [FILE, FOLD, p("M9 13h6M9 17h6M9 9h2")],
    image: [r(3, 4, 18, 16, 2), c(9, 10, 1.6), p("m21 16-5-5-8 8")],
    pdf: [FILE, FOLD, p("M9 18v-5h1.6a1.4 1.4 0 0 1 0 2.8H9")],
    document: [FILE, FOLD, p("M9 12h6M9 15h6M9 18h4")],
    sheet: [FILE, FOLD, p("M8 12h8v7H8zM8 15.5h8M12 12v7")],
    slide: [r(4, 5, 16, 11, 1.5), p("M12 16v4M8 20h8")],
    other: [FILE, FOLD],
  };

  function icon(name, label) {
    var shapes = SHAPES[name] || SHAPES.file;
    var svg = document.createElementNS(NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.7");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("focusable", "false");
    svg.setAttribute("class", "ic");
    if (label) {
      svg.setAttribute("role", "img");
      svg.setAttribute("aria-label", label);
    } else {
      svg.setAttribute("aria-hidden", "true");
    }
    shapes.forEach(function (shape) {
      var node = document.createElementNS(NS, shape[0]);
      Object.keys(shape[1]).forEach(function (key) { node.setAttribute(key, String(shape[1][key])); });
      svg.appendChild(node);
    });
    return svg;
  }

  /** Icon for a server `kind` (text/image/pdf/document/sheet/slide/other). */
  function kindIcon(kind) {
    return icon(SHAPES[kind] ? kind : "file");
  }

  root.LibraryIcons = { icon: icon, kindIcon: kindIcon, names: Object.keys(SHAPES) };
})(window);
