import test from "node:test";
import assert from "node:assert/strict";

// the little of a browser the two functions ask for
globalThis.HTMLElement = class {};
globalThis.document = { createElement: () => ({ append() {} }) };
const { el, focusFirst } = await import("./dom.js");
const finger = (on) => { globalThis.matchMedia = () => ({ matches: on }); };
const focused = (marked, input = true) => {
  let on = false;
  focusFirst({ matches: () => input && !marked, focus: () => { on = true; } });
  return on;
};

test("under a finger a search field does not ask for the keyboard, with a mouse it does", () => {
  finger(true);
  assert.equal(el("input", { type: "search", autofocus: true }).autofocus, undefined);
  assert.equal(el("c-pin", { autofocus: true }).autofocus, true);
  assert.equal(el("input", { type: "text", autofocus: true }).autofocus, true);
  finger(false);
  assert.equal(el("input", { type: "search", autofocus: true }).autofocus, true);
});

test("under a finger a panel's first field waits for a tap, one that is asked for does not", () => {
  finger(true);
  assert.deepEqual([focused(false), focused(true), focused(false, false)], [false, true, true]);
  finger(false);
  assert.equal(focused(false), true);
  focusFirst(null);
});
