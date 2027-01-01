import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { COLOURS, HUES, MOST_POINTS, colourOf, moved, pieces, plainCurve, put, straight, taken } from "./sums.js";

const rust = (p) => readFileSync(new URL(`../../../../core/photos/${p}`, import.meta.url), "utf8");

test("the mixer's colours, where they stand and a curve's most points are the device's", () => {
  const mod = rust("render/src/adjust/mod.rs"), core = rust("core/src/adjust.rs");
  assert.deepEqual(HUES, mod.match(/const EIGHT: [^=]*= \[([^\]]*)\]/)[1].split(",").map(Number));
  assert.deepEqual(COLOURS, [...core.match(/pub const COLOURS: [^=]*= \[([^\]]*)\]/)[1].matchAll(/"(\w+)"/g)].map((m) => m[1]));
  assert.equal(MOST_POINTS, Number(core.match(/MOST_POINTS: usize = (\d+)/)[1]));
});

test("a colour of the photo is the nearest of the eight, a grey none", () => {
  for (const [name, r, g, b] of [["red", 200, 30, 30], ["orange", 230, 130, 40], ["yellow", 220, 210, 40], ["green", 60, 160, 60], ["aqua", 40, 190, 200], ["blue", 70, 120, 220], ["purple", 130, 70, 220], ["magenta", 220, 60, 190], [null, 128, 128, 128], [null, 0, 0, 0]])
    assert.equal(colourOf({ r, g, b }), name);
});

test("a curve's points stay from left to right, and its ends stay", () => {
  let { points: p, i } = put(straight(), [0.4, 0.6]);
  assert.deepEqual([p, i], [[[0, 0], [0.4, 0.6], [1, 1]], 1]);
  assert.equal(put(p, [0.401, 0.5]), null, "on another");
  p = moved(p, 1, [7, -3]);
  assert.deepEqual(p[1], [0.99, 0]);
  assert.deepEqual(moved(p, 0, [0.2, 0.1])[0], [0.2, 0.1]);
  assert.deepEqual([taken(p, 0), taken(p, 2), taken(p, 1)], [p, p, straight()]);
  assert.ok(plainCurve(straight()) && !plainCurve(p));
  let many = straight();
  for (let n = 1; n < 40; n++) many = put(many, [n / 40, n / 40])?.points ?? many;
  assert.equal(many.length, MOST_POINTS);
});

// as the device's: through its points and not past them (adjust/tone.rs)
test("the line drawn goes through the points and never past them", () => {
  const p = [[0, 0], [0.3, 0.7], [0.5, 0.7], [1, 1]];
  for (const [a, b, c, d] of pieces(p)) for (let t = 0; t <= 1; t += 0.05) {
    const y = [a, b, c, d].reduce((s, q, n) => s + q[1] * [1, 3, 3, 1][n] * t ** n * (1 - t) ** (3 - n), 0);
    assert.ok(y >= a[1] - 1e-9 && y <= d[1] + 1e-9);
  }
  for (const [a, b, c, d] of pieces(straight())) for (const q of [a, b, c, d]) assert.ok(Math.abs(q[0] - q[1]) < 1e-9);
});
