// Where a row dragged in Projects' list lands, and the list painted then
// (app/web/screens/projects/order.js)
import test from "node:test";
import assert from "node:assert/strict";
const { landing, moved, nudge, stays } = await import("../../app/web/screens/projects/order.js");

// a, b with b1 and b2 under it, c
const rows = () => [["a", 0], ["b", 0], ["b1", 1], ["b2", 1], ["c", 0]];
const names = (g) => g.rows.map(([id, d]) => "-".repeat(d) + id).join(" ");

test("a row lands among the rows of its own level", () => {
  assert.deepEqual(landing(rows(), ["c"], null, 0), { after: undefined, before: "a" });
  assert.deepEqual(landing(rows(), ["a"], null, 3), { after: "b", before: "c" }, "let go among b's sub-issues");
  assert.deepEqual(landing(rows(), ["a"], null, 5), { after: "c", before: undefined });
  assert.deepEqual(landing(rows(), ["b2"], "b", 0), { after: undefined, before: "b1" }, "a sub-issue stays with its own");
  assert.deepEqual(landing(rows(), ["b1"], "b", 5), { after: "b2", before: undefined });
  assert.deepEqual(landing(rows(), ["x"], "gone", 1), { after: "a", before: "b" }, "from another group, its parent not here");
  assert.deepEqual(landing(rows(), ["a", "c"], null, 1), { after: undefined, before: "b" }, "none of the moved is a neighbour");
  assert.deepEqual(landing([], ["x"], null, 0), { after: undefined, before: undefined });
});

test("one step up or down, and none past the ends", () => {
  assert.deepEqual(nudge(rows(), "c", null, -1), { after: "a", before: "b" });
  assert.deepEqual(nudge(rows(), "a", null, 1), { after: "b", before: "c" });
  assert.deepEqual(nudge(rows(), "b1", "b", 1), { after: "b2", before: undefined });
  assert.equal(nudge(rows(), "a", null, -1), null);
  assert.equal(nudge(rows(), "b2", "b", 1), null);
});

test("a row let go where it was is not moved", () => {
  assert.ok(stays(rows(), ["b"], null, landing(rows(), ["b"], null, 1)));
  assert.ok(stays(rows(), ["b"], null, landing(rows(), ["b"], null, 4)));
  assert.ok(!stays(rows(), ["b"], null, landing(rows(), ["b"], null, 5)));
  assert.ok(!stays(rows(), ["a", "c"], null, landing(rows(), ["a", "c"], null, 0)));
  assert.ok(!stays(rows(), ["x"], null, landing(rows(), ["x"], null, 1)));
});

test("the list painted: sub-issues go along in their group and stay behind from another", () => {
  const g = { rows: rows(), count: 5 };
  moved([g], g, ["b"], { after: "c" });
  assert.equal(names(g), "a c b -b1 -b2");
  moved([g], g, ["b2"], { before: "b1" });
  assert.equal(names(g), "a c b -b2 -b1");
  moved([g], g, ["a"], { after: "b" });
  assert.equal(names(g), "c b -b2 -b1 a");
  const to = { rows: [["x", 0]], count: 1 };
  moved([g, to], to, ["b", "a"], { before: "x" });
  assert.equal(names(g), "c b2 b1");
  assert.equal(names(to), "b a x");
  assert.deepEqual([g.count, to.count], [3, 3]);
  const empty = { rows: [], count: 0 };
  moved([g, empty], empty, ["c"]);
  assert.equal(names(empty), "c");
});
