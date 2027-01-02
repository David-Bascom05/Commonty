// The sums of the strip of small photos (strip.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { along, PITCH, sides } from "./strip.js";

test("dragged to the left it goes on, by as many as were drawn past the middle", () => {
  assert.deepEqual(along(0), { n: 0, off: 0 });
  assert.deepEqual(along(-PITCH * 0.4), { n: 0, off: -PITCH * 0.4 });
  assert.deepEqual(along(-PITCH), { n: 1, off: 0 });
  assert.deepEqual(along(PITCH * 2 + 5), { n: -2, off: 5 });
});

test("enough on each side to fill it", () => {
  for (const w of [390, 1280, 3840]) assert.ok(sides(w) * PITCH >= w / 2 + PITCH / 2, String(w));
});
