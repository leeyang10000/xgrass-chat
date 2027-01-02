import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const APPS = ["knowledge", "library", "tasks", "browser", "terminal", "schedule", "local-models", "share"];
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

test("isolated app frames bundle the host Geist font and its license", () => {
  assert.match(read("knowledge", "theme.css"), /@font-face\s*\{[^}]+url\("\.\/Geist-Variable\.woff2"\)/);
  for (const file of ["Geist-Variable.woff2", "Geist-OFL.txt"]) {
    const source = readFileSync(join(here, "../ui/src/assets/fonts", file));
    for (const id of APPS) {
      assert.ok(source.equals(readFileSync(ui(id, file))), `${id}/${file} differs from the host`);
    }
  }
});

function canvasTokens(css) {
  const light = new Map();
  const dark = new Map();
  for (const [, selector, block] of css.matchAll(/^(:root|html\.dark)\s*\{([^{}]*)\}/gm)) {
    const target = selector === ":root" ? light : dark;
    for (const [, name, value] of block.matchAll(/(--[\w-]+):\s*([^;]+);/g)) {
      target.set(name, value.trim().replace(/\s+/g, " "));
    }
  }
  return { light, dark: new Map([...light, ...dark]) };
}

function tokenBlock(css, selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`^${escaped}\\s*\\{([^{}]*)\\}`, "m"));
  if (!match) return null;
  const tokens = new Map();
  for (const [, name, value] of match[1].matchAll(/(--[\w-]+):\s*([^;]+);/g)) {
    tokens.set(name, value.trim().replace(/\s+/g, " "));
  }
  return tokens;
}

test("theme.css mirrors the host light and dark canvas and every host palette overlay", () => {
  const css = read("knowledge", "theme.css");
  const hostCss = readFileSync(join(here, "../ui/src/styles.css"), "utf8");
  assert.deepEqual(
    Array.from(Theme.PALETTES),
    ["neutral", "warm", "forest", "ocean", "dusk", "graphite"],
  );
  const host = canvasTokens(hostCss);
  const app = canvasTokens(css);
  for (const mode of ["light", "dark"]) {
    for (const name of [
      "--bg", "--bg-soft", "--surface", "--surface-strong", "--text", "--secondary", "--tertiary", "--caption",
      "--border", "--border-strong", "--input", "--ring", "--hover", "--primary", "--primary-foreground",
      "--blue", "--blue-strong", "--blue-soft", "--blue-border", "--red", "--green", "--amber", "--on-danger",
      "--code-bg", "--radius", "--sans", "--mono", "--card-shadow", "--card-shadow-hover", "--focus-ring",
      "--menu-shadow", "--dialog-shadow", "--dialog-mask", "--selected-mix",
    ]) {
      assert.ok(host[mode].has(name), `missing host ${mode} ${name}`);
      assert.equal(app[mode].get(name), host[mode].get(name), `${mode} ${name}`);
    }
    assert.equal(app[mode].get("--app-font-size"), "13px");
    assert.equal(app[mode].get("--fs-base"), "var(--app-font-size)");
    assert.equal(app[mode].get("--fs-sm"), "calc(var(--app-font-size) - 1px)");
  }
  assert.equal(tokenBlock(css, 'html[data-palette="neutral"]'), null);
  for (const palette of Theme.PALETTES.filter((id) => id !== "neutral")) {
    for (const selector of [
      `html[data-palette="${palette}"]`,
      `html.dark[data-palette="${palette}"]`,
    ]) {
      const hostBlock = tokenBlock(hostCss, selector);
      assert.ok(hostBlock && hostBlock.size > 0, `missing host ${selector}`);
      assert.equal(hostBlock.has("--primary"), false, `${selector} must keep Orca --primary`);
      assert.equal(hostBlock.has("--primary-foreground"), false, `${selector} must keep Orca --primary-foreground`);
      const appBlock = tokenBlock(css, selector);
      assert.ok(appBlock, `missing app ${selector}`);
      assert.deepEqual(Array.from(appBlock), Array.from(hostBlock), selector);
    }
  }
});

test("primary buttons pair the host fill with its foreground at rest and on hover", () => {
  for (const id of APPS) {
    const css = read(id, "style.css");
    const primary = css.match(/\.\S*btn-primary\s*(?:,[^{]+)?\{([^}]+)\}/)?.[1];
    const hover = css.match(/\.\S*btn-primary:hover[^{]*\{([^}]+)\}/)?.[1];
    assert.match(primary, /background: var\(--primary\)/, id);
    assert.match(primary, /color: var\(--primary-foreground\)/, id);
    assert.match(hover, /background: color-mix\(in srgb, var\(--primary\) 90%, transparent\)/, id);
    assert.match(hover, /color: var\(--primary-foreground\)/, id);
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
    assert.match(js, /\.locale\b/, `${id}: app.js must read host locale`);
  }
});

test("every built-in app ships zh and en UI copy", () => {
  for (const id of APPS) {
    const parts = ["app.js", "i18n.js", "text.js", "messages.js"].map((file) => {
      try {
        return read(id, file);
      } catch {
        return "";
      }
    });
    const js = parts.join("\n");
    assert.match(js, /\bzh\s*[:=]\s*\{/, `${id}: missing zh copy table`);
    assert.match(js, /\ben\s*[:=]\s*\{/, `${id}: missing en copy table`);
  }
});

test("app styles use host tokens only: no raw hex colours and no prefers-color-scheme", () => {
  for (const id of APPS) {
    const css = read(id, "style.css");
    assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(css), false, `${id}/style.css has a hard-coded hex colour`);
    assert.equal(css.includes("prefers-color-scheme"), false, `${id}/style.css must follow host theme, not the OS query`);
  }
});

test("normalize() validates untrusted host settings and keeps host palettes", () => {
  const dark = Theme.normalize({ locale: "en", theme: "dark", palette: "ocean", fontSize: 16 }, false);
  assert.equal(dark.colorScheme, "dark");
  assert.equal(dark.palette, "ocean");
  assert.equal(dark.fontSize, 16);
  assert.equal(dark.locale, "en");

  const bad = Theme.normalize({ locale: "fr", theme: "neon", palette: "nope", fontSize: 99 }, true);
  assert.equal(bad.theme, "dark");
  assert.equal(bad.palette, "neutral");
  assert.equal(bad.fontSize, 13);
  assert.equal(bad.colorScheme, "dark");

  assert.equal(Theme.normalize({ theme: "system" }, false).colorScheme, "light");
  assert.equal(Theme.normalize({ theme: "light" }, true).colorScheme, "light");
  assert.equal(Theme.appRootFromPath("/apps/dev/7/hello/ui/index.html"), "/apps/dev/7/hello");
  assert.equal(Theme.appRootFromPath("/apps/release/tasks/ui/index.html"), "/apps/release/tasks");
});

function harness({ prefersDark = false, cached = null, snapshot = null, search = "" } = {}) {
  const classes = new Set();
  const props = {};
  const html = {
    classList: {
      toggle(name, on) { if (on) classes.add(name); else classes.delete(name); },
    },
    dataset: { palette: "legacy" },
    removeAttribute(name) { delete this.dataset[name.replace(/^data-/, "")]; },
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
    location: { pathname: "/apps/release/knowledge/ui/index.html", search },
    URLSearchParams,
    fetch: async (url) => {
      fetched.push(url);
      return { ok: !!snapshot, json: async () => snapshot };
    },
    EventSource: FakeEventSource,
    addEventListener() {},
  };
  vm.createContext(context);
  vm.runInContext(read("knowledge", "theme.js"), context);
  return { api: context.XgrassTheme, html, props, classes, media, sources, fetched, store };
}

test("xgTheme query paints light before host settings arrive", () => {
  const h = harness({
    search: "?xgTheme=light&xgPalette=warm&xgFontSize=16&xgLocale=zh",
    cached: { locale: "en", theme: "dark", palette: "neutral", fontSize: 13 },
  });
  assert.equal(h.api.get().theme, "light");
  assert.equal(h.api.get().colorScheme, "light");
  assert.equal(h.classes.has("dark"), false);
  assert.equal(h.html.dataset.palette, "warm");
  assert.equal(h.props["--app-font-size"], "16px");
  assert.equal(h.html.lang, "zh-CN");
});

test("cached appearance is applied before first paint", () => {
  const h = harness({ cached: { locale: "en", theme: "dark", palette: "forest", fontSize: 16 } });
  assert.equal(h.api.initialLocale(), "en");
  assert.equal(h.api.get().palette, "forest");
  assert.ok(h.classes.has("dark"));
  assert.equal(h.html.dataset.palette, "forest");
  assert.equal(h.props["--app-font-size"], "16px");
});

test("a delayed initial settings GET cannot overwrite a newer SSE frame", async () => {
  const h = harness({ snapshot: { locale: "en", theme: "light", fontSize: 14 } });
  h.api.start();
  h.sources[0].emit({ locale: "zh", theme: "dark", fontSize: 18 });
  await new Promise(setImmediate);
  assert.ok(h.classes.has("dark"));
  assert.equal(h.html.lang, "zh-CN");
  assert.equal(h.props["--app-font-size"], "18px");
  assert.equal(JSON.parse(h.store.get("xgrass.app.hostSettings")).fontSize, 18);
});

test("malformed SSE data does not suppress the initial GET or reset a stored 14px preference", async () => {
  const h = harness({ snapshot: { locale: "zh", theme: "dark", fontSize: 14 } });
  h.api.start();
  h.sources[0].emit(null);
  await new Promise(setImmediate);
  h.sources[0].emit([]);
  assert.ok(h.classes.has("dark"));
  assert.equal(h.props["--app-font-size"], "14px");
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
  assert.deepEqual(seen, ["zh:dark:warm"]);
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

  stream.emit({ locale: "en", theme: "light", palette: "neutral", fontSize: 18 });
  assert.equal(h.html.dataset.palette, undefined, "neutral clears the palette attribute");
  assert.equal(JSON.parse(h.store.get("xgrass.app.hostSettings")).palette, "neutral");
});

test("theme=system follows the OS scheme live and dispose() releases everything", () => {
  const h = harness({ prefersDark: false });
  h.api.start();
  const stream = h.sources[0];
  stream.emit({ locale: "zh", theme: "system", palette: "ocean", fontSize: 13 });
  assert.equal(h.classes.has("dark"), false);
  assert.equal(h.html.dataset.palette, "ocean");

  h.media.matches = true;
  h.media.listeners.forEach((fn) => fn());
  assert.ok(h.classes.has("dark"), "system dark must flip the app to dark");
  assert.equal(h.html.dataset.palette, "ocean");

  h.media.matches = false;
  h.media.listeners.forEach((fn) => fn());
  assert.equal(h.classes.has("dark"), false);

  h.api.dispose();
  assert.equal(stream.closed, true);
  assert.equal(h.media.listeners.length, 0);
  stream.emit({ locale: "zh", theme: "dark", palette: "neutral", fontSize: 13 });
  assert.equal(h.classes.has("dark"), false, "a disposed theme ignores late frames");
  assert.equal(h.html.dataset.palette, "ocean");
});

test("start({ base }) overrides the path-derived app root (relay node roots)", () => {
  const h = harness();
  h.api.start({ base: "/n/box/apps/release/terminal" });
  assert.equal(h.fetched[0], "/n/box/apps/release/terminal/host/settings");
  assert.equal(h.sources[0].url, "/n/box/apps/release/terminal/host/settings/events");
});
