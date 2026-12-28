import test from "node:test";
import assert from "node:assert/strict";
import { applyChatFontSize, CHAT_FONT_SIZES, normalizeChatFontSize } from "./chatFont.ts";
import { applyPalette, normalizePalette } from "./palettes.ts";

test("host palette ids normalize while unknown values collapse to neutral", () => {
  for (const palette of ["neutral", "warm", "forest", "ocean", "dusk", "graphite"]) {
    assert.equal(normalizePalette(palette), palette);
  }
  for (const palette of [null, undefined, "", "unknown"]) {
    assert.equal(normalizePalette(palette), "neutral");
  }
  assert.equal(normalizeChatFontSize(null), 13);
  assert.equal(normalizeChatFontSize(17), 13);
  assert.equal(normalizeChatFontSize("14"), 14);
});

test("neutral clears data-palette while tinted palettes set it", (t) => {
  const original = Object.getOwnPropertyDescriptor(globalThis, "document");
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "document", original);
    else Reflect.deleteProperty(globalThis, "document");
  });
  const attrs = new Map<string, string>();
  Object.defineProperty(globalThis, "document", {
    configurable: true,
    value: {
      documentElement: {
        dataset: {
          set palette(value: string) {
            attrs.set("data-palette", value);
          },
          get palette() {
            return attrs.get("data-palette");
          },
        },
        removeAttribute(name: string) {
          attrs.delete(name);
        },
      },
    },
  });
  applyPalette("ocean");
  assert.equal(attrs.get("data-palette"), "ocean");
  applyPalette("neutral");
  assert.equal(attrs.has("data-palette"), false);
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
