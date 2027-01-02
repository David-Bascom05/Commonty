// The grid's sizes of tile (sizes.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { across, photoAt, pinched, rowOf, turns } from "./sizes.js";

test("how many beside each other", () => {
  assert.deepEqual([across(1200, false), across(1200, true), across(390, true), across(390, false), across(200, false), across(200, true)], [6, 10, 3, 2, 2, 3]);
});

test("a pinch counts once it is one", () => {
  assert.deepEqual([pinched(100, 110), pinched(100, 130), pinched(100, 85), pinched(100, 75)], [0, 1, 0, -1]);
});

test("one turn of the wheel is one change, in a notch or in crumbs", () => {
  const t = turns();
  assert.equal(t(-120, 0), 1);
  assert.equal(t(-120, 50), 0, "the same turn");
  assert.equal(t(120, 1000), -1);
  const u = turns();
  assert.deepEqual([10, 10, 10, 10].map((d, i) => u(d, i * 16)), [0, 0, -1, 0]);
});

test("the photo under the hand is found again in the other layout", () => {
  const rows = (cols, tile) => { const l = [{ kind: "head", top: 0, month: 202501 }]; for (let i = 0; i * cols < 20; i++) l.push({ kind: "row", month: 202501, start: i * cols, n: Math.min(cols, 20 - i * cols), top: 44 + i * (tile + 4) }); return l; };
  const large = rows(4, 180), small = rows(7, 110);
  const at = photoAt(large, 3, 200, 44 + 2 * 184 + 90, 180, 4); // the third row, its second
  assert.deepEqual(at, { month: 202501, index: 9, part: 0.5 });
  assert.equal(rowOf(small, at).start, 7);
  assert.equal(photoAt(large, 0, 5, 3, 180, 4).index, 0, "over a heading: the first under it");
  assert.equal(photoAt(large, 5, 5000, 44 + 4 * 184, 180, 4).index, 19, "beside the last");
  assert.equal(photoAt([], 0, 1, 1, 180, 4), null);
});
