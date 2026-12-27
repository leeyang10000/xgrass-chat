import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const Paths = require("./paths.js");

test("terminal app base path resolves local and relay node release/dev roots with nested UI dirs", () => {
  assert.equal(
    Paths.appBasePath("/apps/release/terminal/ui/ui/index.html"),
    "/apps/release/terminal",
  );
  assert.equal(
    Paths.appBasePath("/apps/dev/42/my-app/ui/ui/index.html"),
    "/apps/dev/42/my-app",
  );
  assert.equal(
    Paths.appBasePath("/n/demo/apps/release/terminal/ui/ui/index.html"),
    "/n/demo/apps/release/terminal",
  );
  assert.equal(
    Paths.appBasePath("/n/demo/apps/release/terminal/ui/ui/index.html") +
      "/pty/sessions?view=all",
    "/n/demo/apps/release/terminal/pty/sessions?view=all",
  );
  assert.equal(
    Paths.appBasePath("/n/demo/apps/dev/42/my-app/ui/ui/index.html"),
    "/n/demo/apps/dev/42/my-app",
  );
  assert.equal(
    Paths.appBasePath("/n/node-label/apps/release/my%20app/ui/ui/index.html"),
    "/n/node-label/apps/release/my%20app",
  );
  assert.equal(
    Paths.appBasePath("/apps/dev/7/team%2Fui/ui/ui/index.html"),
    null,
  );
  assert.equal(
    Paths.appBasePath("/n/demo/apps/dev/42/%E7%BB%88%E7%AB%AF/ui/ui/index.html"),
    "/n/demo/apps/dev/42/%E7%BB%88%E7%AB%AF",
  );
});

test("terminal app base path rejects malformed or unrelated paths instead of falling back", () => {
  for (const bad of [
    "",
    "apps/release/terminal/ui/ui/index.html",
    "/",
    "/n/demo",
    "/n/demo/other/apps/release/terminal/ui/ui/index.html",
    "/n//apps/release/terminal/ui/ui/index.html",
    "/n/../apps/release/terminal/ui/ui/index.html",
    "/apps/other/terminal/ui/ui/index.html",
    "/apps/release/terminal",
    "/apps/release/terminal/",
    "/apps/release/../terminal/ui/ui/index.html",
    "/apps/dev/42/terminal",
    "/apps/dev/42/terminal//index.html",
    "/apps/dev/42/terminal/ui%2Fui/index.html",
    "/apps/release/terminal/ui/ui/index.html?x=1",
    "/apps/release/terminal/ui/ui/index.html#frag",
    "/apps/release/terminal\\ui\\ui\\index.html",
    null,
    undefined,
  ]) {
    assert.equal(Paths.appBasePath(bad), null, String(bad));
  }
});

test("terminal websocket URL keeps the parsed root, access query and HTTP/HTTPS protocol mapping", () => {
  assert.equal(
    Paths.ptyUrl({
      protocol: "https:",
      host: "chat-nodes.example.com",
      basePath: Paths.appBasePath("/n/demo/apps/release/terminal/ui/ui/index.html"),
      owner: "user",
      sessionId: "s/1",
      ptyAccess: "a+b",
    }),
    "wss://chat-nodes.example.com/n/demo/apps/release/terminal/pty?owner=user&session=s%2F1&ptyAccess=a%2Bb",
  );
  assert.equal(
    Paths.ptyUrl({
      protocol: "http:",
      host: "127.0.0.1:4310",
      basePath: Paths.appBasePath("/apps/dev/7/my%20app/ui/ui/index.html"),
      owner: "worker",
      sessionId: "abc",
      ptyAccess: "",
    }),
    "ws://127.0.0.1:4310/apps/dev/7/my%20app/pty?owner=worker&session=abc",
  );
  assert.equal(Paths.ptyAccessQuery(""), "");
  assert.equal(Paths.ptyAccessQuery("x/y"), "&ptyAccess=x%2Fy");
  assert.equal(Paths.ptyUrl({}), null);
});

test("terminal UI uses the production path helpers for every app-scoped endpoint", () => {
  const app = readFileSync(new URL("./app.js", import.meta.url), "utf8");
  const paths = readFileSync(new URL("./paths.js", import.meta.url), "utf8");
  const html = readFileSync(new URL("./index.html", import.meta.url), "utf8");
  assert.ok(html.indexOf('src="paths.js"') !== -1);
  assert.ok(html.indexOf('src="paths.js"') < html.indexOf('src="app.js"'));
  assert.ok(html.indexOf('src="geometry.js"') !== -1);
  assert.ok(html.indexOf('src="geometry.js"') < html.indexOf('src="app.js"'));
  const geometry = readFileSync(new URL("./geometry.js", import.meta.url), "utf8");
  assert.ok(geometry.includes("XgrassTerminalGeometry"));
  assert.ok(app.includes("XgrassTerminalPaths"));
  assert.ok(app.includes("XgrassTerminalGeometry"));
  assert.ok(app.includes("TerminalPaths.appBasePath"));
  assert.ok(app.includes("TerminalPaths.ptyAccessQuery"));
  assert.ok(app.includes("TerminalPaths.ptyUrl"));
  // Host appearance now comes from the shared theme layer, which owns the
  // settings endpoints; the terminal hands it the already-resolved app root.
  const theme = readFileSync(new URL("./theme.js", import.meta.url), "utf8");
  assert.ok(html.indexOf('src="theme.js"') !== -1);
  assert.ok(html.indexOf('src="theme.js"') < html.indexOf('src="app.js"'));
  assert.ok(theme.includes('"/host/settings"'));
  assert.ok(theme.includes('"/host/settings/events"'));
  assert.ok(app.includes("Theme.start({ base: appRoot })"));
  assert.ok(!app.includes('return "/apps/release/terminal"'));
  assert.ok(!app.includes("window.location.pathname.split"));
  for (const endpoint of [
    '"/host/activity/events"',
    '"/pty/sessions?view=all"',
    '"/pty/sessions"',
    '"/pty/sessions/"',
  ]) {
    assert.ok(app.includes(endpoint), endpoint);
  }
  assert.ok(paths.includes('"/pty?owner="'));
  assert.ok(paths.includes('"&session="'));
});
