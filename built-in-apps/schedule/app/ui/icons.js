(function (root, factory) {
  var api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  root.ScheduleIcons = api;
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  var ICONS = {
    clock: ["M12 3a9 9 0 100 18 9 9 0 000-18z", "M12 7v5l3 2"],
    plus: ["M12 5v14", "M5 12h14"],
    chevron: ["M6 9l6 6 6-6"],
    search: ["M11 4a7 7 0 100 14 7 7 0 000-14z", "M20 20l-4-4"],
    close: ["M6 6l12 12", "M18 6L6 18"],
    more: ["M5 12h.01", "M12 12h.01", "M19 12h.01"],
    trash: ["M4 7h16", "M9 7V5h6v2", "M6 7l1 13h10l1-13", "M10 11v5", "M14 11v5"],
    pause: ["M9 6v12", "M15 6v12"],
    play: ["M8 5l11 7-11 7z"],
    back: ["M15 6l-6 6 6 6"]
  };

  function svg(name) {
    var paths = ICONS[name] || ICONS.clock;
    var body = paths.map(function (d) {
      return '<path d="' + d + '" />';
    }).join("");
    return '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">' + body + "</svg>";
  }

  function hydrate(root) {
    if (!root || !root.querySelectorAll) return;
    var nodes = root.querySelectorAll("[data-icon]");
    for (var i = 0; i < nodes.length; i += 1) {
      if (nodes[i].classList) nodes[i].classList.add("sc-ico");
      if (!nodes[i].firstChild) nodes[i].innerHTML = svg(nodes[i].getAttribute("data-icon"));
    }
  }

  return { svg: svg, hydrate: hydrate, NAMES: Object.keys(ICONS) };
});
