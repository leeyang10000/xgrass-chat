import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const APPS = ["knowledge", "library", "tasks", "browser", "terminal"];
const ui = (id, file) => join(here, id, "app", "ui", file);
const read = (id, file) => readFileSync(ui(id, file), "utf8");
const Theme = require(ui("knowledge", "theme.js"));

test("theme.css and theme.js are byte-identical in every built-in app", () => {
  for (const file of ["theme.css", "theme.js"]) {
    const canonical = read("knowledge", file);
    for (const id of APPS) {
      assert.equal(read(id, file), canonical, `${id}/${file} drifted; run node scripts/sync-builtin-theme.mjs`);
    }
  }
});

test("theme.css carries a light and a dark block for every host palette", () => {
  const css = read("knowledge", "theme.css");
  assert.match(css, /^html\.dark \{/m);
  for (const palette of Theme.PALETTES.filter((id) => id !== "neutral")) {
    assert.ok(css.includes(`html[data-palette="${palette}"] {`), `${palette} light`);
    assert.ok(css.includes(`html.dark[data-palette="${palette}"] {`), `${palette} dark`);
  }
});

test("every app loads the theme before its own styles and starts live sync", () => {
  for (const id of APPS) {
    const html = read(id, "index.html");
    const head = html.slice(0, html.indexOf("<body"));
    const themeCss = head.indexOf('href="theme.css"');
    const styleCss = head.indexOf('href="style.css"');
    assert.ok(themeCss !== -1 && styleCss !== -1 && themeCss < styleCss, `${id}: theme.css must precede style.css`);
    assert.ok(head.includes('<script src="theme.js"></script>'), `${id}: theme.js must load in <head>`);
    const js = read(id, "app.js");
    assert.ok(js.includes("window.XgrassTheme"), `${id}: app.js must use XgrassTheme`);
    assert.match(js, /Theme\.start\(/, `${id}: app.js must start host settings sync`);
    assert.ok(js.includes("Theme.onChange"), `${id}: app.js must re-render on host locale change`);
  }
});

test("app styles use host tokens only: no raw hex colours and no prefers-color-scheme", () => {
  for (const id of APPS) {
    const css = read(id, "style.css");
    assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(css), false, `${id}/style.css has a hard-coded hex colour`);
    assert.equal(css.includes("prefers-color-scheme"), false, `${id}/style.css must follow host theme, not the OS query`);
  }
});

test("normalize() validates untrusted host settings", () => {
  const dark = Theme.normalize({ locale: "en", theme: "dark", palette: "ocean", fontSize: 16 }, false);
  assert.equal(dark.colorScheme, "dark");
  assert.equal(dark.palette, "ocean");
  assert.equal(dark.fontSize, 16);
  assert.equal(dark.locale, "en");

  const bad = Theme.normalize({ locale: "fr", theme: "neon", palette: "nope", fontSize: 99 }, true);
  assert.equal(bad.theme, "system");
  assert.equal(bad.palette, "neutral");
  assert.equal(bad.fontSize, 14);
  assert.equal(bad.colorScheme, "dark");

  assert.equal(Theme.normalize({ theme: "system" }, false).colorScheme, "light");
  assert.equal(Theme.normalize({ theme: "light" }, true).colorScheme, "light");
  assert.equal(Theme.appRootFromPath("/apps/dev/7/hello/ui/index.html"), "/apps/dev/7/hello");
  assert.equal(Theme.appRootFromPath("/apps/release/tasks/ui/index.html"), "/apps/release/tasks");
});

function harness({ prefersDark = false, cached = null } = {}) {
  const classes = new Set();
  const props = {};
  const html = {
    classList: {
      toggle(name, on) { if (on) classes.add(name); else classes.delete(name); },
    },
    dataset: {},
    style: { colorScheme: "", setProperty(key, value) { props[key] = value; } },
    lang: "",
  };
  const media = {
    matches: prefersDark,
    listeners: [],
    addEventListener(_type, fn) { this.listeners.push(fn); },
    removeEventListener(_type, fn) { this.listeners = this.listeners.filter((item) => item !== fn); },
  };
  const sources = [];
  class FakeEventSource {
    constructor(url) {
      this.url = url;
      this.handlers = {};
      this.closed = false;
      sources.push(this);
    }
    addEventListener(name, fn) { this.handlers[name] = fn; }
    close() { this.closed = true; }
    emit(data) { this.handlers.settings({ data: typeof data === "string" ? data : JSON.stringify(data) }); }
  }
  const store = new Map();
  if (cached) store.set("xgrass.app.hostSettings", JSON.stringify(cached));
  const fetched = [];
  const context = {
    document: { documentElement: html },
    localStorage: {
      getItem: (key) => (store.has(key) ? store.get(key) : null),
      setItem: (key, value) => { store.set(key, value); },
    },
    matchMedia: () => media,
    navigator: { language: "en-US" },
    location: { pathname: "/apps/release/knowledge/ui/index.html" },
    fetch: (url) => { fetched.push(url); return Promise.resolve({ ok: false }); },
    EventSource: FakeEventSource,
    addEventListener() {},
  };
  vm.createContext(context);
  vm.runInContext(read("knowledge", "theme.js"), context);
  return { api: context.XgrassTheme, html, props, classes, media, sources, fetched, store };
}

test("cached appearance is applied before first paint", () => {
  const h = harness({ cached: { locale: "en", theme: "dark", palette: "forest", fontSize: 16 } });
  assert.equal(h.api.initialLocale(), "en");
  assert.ok(h.classes.has("dark"));
  assert.equal(h.html.dataset.palette, "forest");
  assert.equal(h.props["--app-font-size"], "16px");
});

test("host settings frames update theme, palette, font size and locale live", () => {
  const h = harness({ prefersDark: false });
  const seen = [];
  h.api.onChange((view) => seen.push(view.locale + ":" + view.colorScheme + ":" + view.palette));
  h.api.start();
  assert.equal(h.fetched[0], "/apps/release/knowledge/host/settings");
  assert.equal(h.sources[0].url, "/apps/release/knowledge/host/settings/events");

  const stream = h.sources[0];
  stream.emit({ locale: "zh", theme: "dark", palette: "warm", fontSize: 13 });
  assert.ok(h.classes.has("dark"));
  assert.equal(h.html.dataset.palette, "warm");
  assert.equal(h.html.style.colorScheme, "dark");
  assert.equal(h.props["--app-font-size"], "13px");
  assert.equal(h.html.lang, "zh-CN");
  assert.equal(JSON.parse(h.store.get("xgrass.app.hostSettings")).palette, "warm");

  stream.emit({ locale: "en", theme: "light", palette: "dusk", fontSize: 18 });
  assert.equal(h.classes.has("dark"), false);
  assert.equal(h.html.dataset.palette, "dusk");
  assert.equal(h.html.lang, "en");
  assert.equal(h.props["--app-font-size"], "18px");

  const before = seen.length;
  stream.emit({ locale: "en", theme: "light", palette: "dusk", fontSize: 18 });
  assert.equal(seen.length, before, "an identical snapshot must not re-render");

  stream.emit("{not json");
  assert.equal(h.html.dataset.palette, "dusk", "a malformed frame keeps the last snapshot");
});

test("theme=system follows the OS scheme live and dispose() releases everything", () => {
  const h = harness({ prefersDark: false });
  h.api.start();
  const stream = h.sources[0];
  stream.emit({ locale: "zh", theme: "system", palette: "ocean", fontSize: 14 });
  assert.equal(h.classes.has("dark"), false);

  h.media.matches = true;
  h.media.listeners.forEach((fn) => fn());
  assert.ok(h.classes.has("dark"), "system dark must flip the app to dark");

  h.media.matches = false;
  h.media.listeners.forEach((fn) => fn());
  assert.equal(h.classes.has("dark"), false);

  h.api.dispose();
  assert.equal(stream.closed, true);
  assert.equal(h.media.listeners.length, 0);
  stream.emit({ locale: "zh", theme: "dark", palette: "neutral", fontSize: 14 });
  assert.equal(h.classes.has("dark"), false, "a disposed theme ignores late frames");
});

test("start({ base }) overrides the path-derived app root (relay node roots)", () => {
  const h = harness();
  h.api.start({ base: "/n/box/apps/release/terminal" });
  assert.equal(h.fetched[0], "/n/box/apps/release/terminal/host/settings");
  assert.equal(h.sources[0].url, "/n/box/apps/release/terminal/host/settings/events");
});
