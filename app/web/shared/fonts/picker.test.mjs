import assert from "node:assert/strict";
import { test } from "node:test";

globalThis.HTMLElement = class {};
globalThis.customElements = { get: () => null, define: () => {} };
globalThis.window = { addEventListener: () => {} };
globalThis.document = { adoptedStyleSheets: [], createElement: () => ({ style: {}, dataset: {}, append() {}, addEventListener() {} }), createTextNode: (t) => t, addEventListener() {}, head: { append() {} } };
globalThis.CSSStyleSheet = class { replaceSync() {} };
const { lines } = await import("./picker.js");
const { holds } = await import("./fonts.js");

const font = (id, kind, letters, here = true) => ({ id, name: id, kind, letters, weights: [400, 700], here, bytes: here ? 0 : 17_772_300 });
const ALL = [font("sans", "sans", ["latin"]), font("serif", "serif", ["latin", "cyrillic"]), font("brush", "handwriting", ["latin", "chinese"], false), font("mine", "own", [])];

test("the ones that have what is typed come first, and the others are said to lack it", () => {
  assert.deepEqual([holds(ALL[0], "Hi"), holds(ALL[1], "Hi привет"), holds(ALL[2], "你好"), holds(ALL[0], "你好")], [1, 2, 1, 0]);
  const of = (text, last = []) => lines(ALL, text, last).map((l) => `${l.group}: ${l.label}`);
  assert.deepEqual(of("Hi"), ["Yours: mine", "Plain: sans", "Serif: serif", "Handwriting: brush", " : Add a font file…"]);
  assert.deepEqual(of("你好"), ["Yours: mine", "Handwriting: brush", "Without some of these letters: sans", "Without some of these letters: serif", " : Add a font file…"]);
  assert.deepEqual(of("Hi", ["serif", "gone"]).slice(0, 2), ["Recent: serif", "Yours: mine"]);
});

test("a large one says how large it is and is not drawn before it is here", () => {
  const l = lines(ALL, "", []).find((x) => x.value === "brush");
  assert.deepEqual([l.hint, l.drawn], ["18 MB", null]);
});
