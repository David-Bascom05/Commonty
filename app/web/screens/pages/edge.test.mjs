import test from "node:test";
import assert from "node:assert/strict";

globalThis.HTMLElement ??= class {};
const { within } = await import("./edge.js");

test("the list is never too narrow or too wide, and what is not a number is its usual width", () => {
  assert.deepEqual([within(10), within(300.4), within(9999), within(NaN)], [200, 300, 480, 272]);
});
