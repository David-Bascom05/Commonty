import test from "node:test";
import assert from "node:assert/strict";
import { pinsOf } from "./pinsof.js";

const at = (x) => ({ coordinates: [x, 0] });
test("each group and each photo once, though a tile beside gives it again", () => {
  const group = { properties: { cluster: true, cluster_id: 7, point_count: 12, newest: 3 }, geometry: at(1) };
  const one = { properties: { id: "ab", newest: 9 }, geometry: at(2) };
  const got = [...pinsOf([group, one, group, one]).values()];
  assert.deepEqual(got, [{ key: "g7", at: [1, 0], count: 12, newest: 3, group: 7 }, { key: "ab", at: [2, 0], count: 1, newest: 9, group: null }]);
});
test("no more than asked for", () => {
  assert.equal(pinsOf(Array.from({ length: 50 }, (_, i) => ({ properties: { id: String(i), newest: i }, geometry: at(i) })), 20).size, 20);
});
