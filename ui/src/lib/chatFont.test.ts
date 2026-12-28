import test from "node:test";
import assert from "node:assert/strict";
import { applyChatFontSize, CHAT_FONT_SIZES, normalizeChatFontSize } from "./chatFont.ts";
import { normalizePalette } from "./palettes.ts";

test("legacy palettes collapse to neutral without changing an explicit text size", () => {
  for (const palette of [null, "warm", "forest", "ocean", "dusk", "graphite", "unknown"]) {
    assert.equal(normalizePalette(palette), "neutral");
  }
  assert.equal(normalizeChatFontSize(null), 13);
  assert.equal(normalizeChatFontSize(17), 13);
  assert.equal(normalizeChatFontSize("14"), 14);
});

test("each size updates prose, code and bubble density, not shell dimensions", (t) => {
  const props = new Map<string, string>();
  const original = Object.getOwnPropertyDescriptor(globalThis, "document");
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "document", original);
    else Reflect.deleteProperty(globalThis, "document");
  });
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    value: { documentElement: { style: { setProperty: props.set.bind(props) } } },
  });
  const values = CHAT_FONT_SIZES.map((size) => {
    props.clear();
    applyChatFontSize(size);
    assert.equal(props.size, 4);
    assert.equal(props.get("--chat-font-size"), `${size}px`);
    return [props.get("--chat-line-height"), props.get("--chat-code-size"), props.get("--bubble-padding")];
  });
  assert.deepEqual(values, [
    ["18px", "10px", "8px 12px"],
    ["20px", "12px", "10px 14px"],
    ["22px", "12px", "10px 14px"],
    ["23px", "13px", "11px 15px"],
    ["25px", "13px", "12px 16px"],
    ["28px", "14px", "13px 18px"],
  ]);
});
