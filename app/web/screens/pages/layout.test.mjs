import { test } from "node:test";
import assert from "node:assert/strict";
import { laid, ordered, partsOf, placed, summed, sumsOf, wideOf } from "./layout.js";

const columns = [{ id: "name", type: "text" }, { id: "a", type: "number" }, { id: "b", type: "date" }, { id: "c", type: "checkbox" }, { id: "d", type: "text" }];
const ids = (l) => l.map((c) => c.id).join("");

test("a view's own order, and the columns it says nothing of behind", () => {
  assert.equal(ids(ordered(columns, {})), "nameabcd");
  assert.equal(ids(ordered(columns, { order: ["c", "gone", "a"] })), "namecabd");
  assert.equal(ids(ordered(columns, { order: ["c", "name"] })), "namecabd");
  assert.equal(ids(laid(columns, { order: ["c"], hide: { a: true, name: true, b: false } })), "namecbd");
});

test("a column put where another stands, the hidden ones keep their place", () => {
  assert.deepEqual(placed(columns, {}, "a", "c"), ["b", "c", "a", "d"]);
  assert.deepEqual(placed(columns, { hide: { b: true } }, "d", "a"), ["d", "a", "b", "c"]);
  assert.equal(placed(columns, {}, "name", "a"), null);
  assert.equal(placed(columns, {}, "a", "name"), null);
  assert.equal(placed(columns, {}, "a", "a"), null);
});

test("a width that can be used", () => {
  const v = { wide: { a: 120.4, b: 3, c: 9000, d: "x" } };
  assert.deepEqual(["a", "b", "c", "d", "e"].map((c) => wideOf(v, c)), [120, 60, 1200, null, null]);
});

test("a copy of a view says the same of every column", () => {
  assert.deepEqual(partsOf({ type: "table", order: ["a"], wide: { a: 90 }, hide: { b: true }, sum: { a: "sum" } }), { order: ["a"], "wide/a": 90, "hide/b": true, "sum/a": "sum" });
  assert.deepEqual(partsOf({}), {});
});

test("what stands under a column", () => {
  const rows = [{ cells: { a: 0.1, b: { date: 5 }, c: true, d: "x" } }, { cells: { a: 0.2, c: false, d: "" } }, { cells: { d: [] } }];
  const of = (how, id) => summed(how, columns.find((c) => c.id === id), rows)?.value;
  assert.deepEqual(["sum", "average", "min", "max", "filled", "empty", "rows"].map((h) => of(h, "a")), [0.3, 0.15, 0.1, 0.2, 2, 1, 3]);
  assert.deepEqual([of("min", "b"), of("max", "b")], [{ date: 5 }, { date: 5 }]);
  assert.deepEqual([of("on", "c"), of("off", "c"), of("filled", "d")], [1, 2, 1]);
  assert.equal(summed("median", columns[1], rows), null, "one of a later version");
  assert.equal(summed("sum", columns[4], rows), null);
  assert.equal(summed("min", columns[1], [])?.value, null);
  assert.ok(sumsOf(columns[2]).some(([, l]) => l === "Earliest"));
});
