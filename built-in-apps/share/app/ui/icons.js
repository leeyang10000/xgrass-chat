(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.ShareIcons = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var ICONS = {
    share: [
      "M8 3.5h12a2 2 0 012 2v10a2 2 0 01-2 2H8a2 2 0 01-2-2v-10a2 2 0 012-2z",
      "M16 17.5v1a2 2 0 01-2 2H4.5a2 2 0 01-2-2v-9a2 2 0 012-2H8",
    ],
    upload: ["M12 16V5", "M7.5 9.5L12 5l4.5 4.5", "M5 19h14"],
    search: ["M11 4a7 7 0 100 14 7 7 0 000-14z", "M20 20l-4-4"],
    close: ["M6 6l12 12", "M18 6L6 18"],
    download: ["M12 5v11", "M7.5 11.5L12 16l4.5-4.5", "M5 19h14"],
    trash: ["M4 7h16", "M9 7V5h6v2", "M6 7l1 13h10l1-13", "M10 11v5", "M14 11v5"],
    file: ["M7 4h7l5 5v11a2 2 0 01-2 2H7a2 2 0 01-2-2V6a2 2 0 012-2z", "M14 4v5h5"],
  };

  function svg(name) {
    var paths = ICONS[name] || ICONS.share;
    var body = paths.map(function (d) {
      return '<path d="' + d + '" />';
    }).join("");
    return '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">' + body + "</svg>";
  }

  function hydrate(root) {
    if (!root || !root.querySelectorAll) return;
    var nodes = root.querySelectorAll("[data-icon]");
    for (var i = 0; i < nodes.length; i += 1) {
      if (nodes[i].classList) nodes[i].classList.add("sh-ico");
      if (!nodes[i].firstChild) nodes[i].innerHTML = svg(nodes[i].getAttribute("data-icon"));
    }
  }

  return { svg: svg, hydrate: hydrate, NAMES: Object.keys(ICONS) };
});
