(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.KnowledgeIcons = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var SVG_NS = "http://www.w3.org/2000/svg";
  var CIRCLE = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z";
  var FOLDER = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";

  // 24x24 stroke icons, drawn with currentColor so they follow host tokens.
  var PATHS = {
    back: ["M15 18l-6-6 6-6"],
    sidebar: ["M4 5h16v14H4z", "M9 5v14"],
    search: ["M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14z", "M20 20l-4-4"],
    close: ["M6 6l12 12M18 6L6 18"],
    upload: ["M12 16V4", "M7 9l5-5 5 5", "M4 20h16"],
    command: ["M9 6a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v12a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3z"],
    help: [CIRCLE, "M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.4-1 .9-1 1.7", "M12 17h.01"],
    folder: [FOLDER],
    layers: ["M12 3l9 5-9 5-9-5z", "M3 13l9 5 9-5"],
    clock: [CIRCLE, "M12 7v5l3 2"],
    file: ["M6 3h8l5 5v13H6z", "M14 3v5h5"],
    chevronRight: ["M9 6l6 6-6 6"],
    chevronDown: ["M6 9l6 6 6-6"],
    chevronUp: ["M6 15l6-6 6 6"],
    check: ["M5 12l5 5 9-10"],
    checkCircle: [CIRCLE, "M8 12l3 3 5-6"],
    alert: ["M12 3l10 18H2z", "M12 10v5", "M12 18h.01"],
    refresh: ["M20 11a8 8 0 1 0-2.3 5.7", "M20 5v6h-6"],
    sync: ["M20 11a8 8 0 0 0-14-4", "M4 5v4h4", "M4 13a8 8 0 0 0 14 4", "M20 19v-4h-4"],
    trash: ["M4 7h16", "M9 7V4h6v3", "M6 7l1 13h10l1-13", "M10 11v6M14 11v6"],
    edit: ["M4 20h4L19 9l-4-4L4 16z", "M13 7l4 4"],
    move: [FOLDER, "M10 13h6", "M13 10l3 3-3 3"],
    plus: ["M12 5v14M5 12h14"],
    info: [CIRCLE, "M12 11v6", "M12 7.5h.01"],
    package: ["M3 8l9-5 9 5v8l-9 5-9-5z", "M3 8l9 5 9-5", "M12 13v8"],
    replace: ["M4 8h13", "M14 4l4 4-4 4", "M20 16H7", "M10 12l-4 4 4 4"],
    more: ["M5 12h.01M12 12h.01M19 12h.01"],
    stop: [CIRCLE, "M9 9h6v6H9z"],
  };

  function make(name, size) {
    var paths = PATHS[name] || PATHS.file;
    var svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", name === "more" ? "2.6" : "1.7");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("focusable", "false");
    svg.setAttribute("class", "kb-svg");
    if (size) {
      svg.setAttribute("width", String(size));
      svg.setAttribute("height", String(size));
    }
    paths.forEach(function (d) {
      var path = document.createElementNS(SVG_NS, "path");
      path.setAttribute("d", d);
      svg.appendChild(path);
    });
    return svg;
  }

  // Fill every [data-icon] placeholder under root that is still empty.
  function hydrate(rootNode) {
    var scope = rootNode || document;
    var nodes = scope.querySelectorAll("[data-icon]");
    Array.prototype.forEach.call(nodes, function (node) {
      if (node.firstChild) return;
      node.appendChild(make(node.getAttribute("data-icon")));
    });
  }

  return { PATHS: PATHS, make: make, hydrate: hydrate };
});
