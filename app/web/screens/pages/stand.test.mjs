import assert from "node:assert/strict";
import { test } from "node:test";
import { widened } from "./stand.js";

test("a picture's edge is drawn", () => {
  const w = (by, more = {}) => widened({ from: 400, room: 800, by, edge: 1, ...more });
  assert.deepEqual([w(0), w(80), w(-80), w(80, { edge: -1 }), w(80, { align: "center" }), w(9999), w(-9999)], [50, 60, 40, 40, 70, 100, 10]);
});
