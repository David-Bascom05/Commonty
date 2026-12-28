import { test } from "node:test";
import assert from "node:assert/strict";
import { changing, common, ticks, writeable } from "./ticked.js";

const ids = ["a", "b", "c", "d"], set = (s) => [...s].sort().join("");

test("rows are ticked one by one, and from one to another with Shift", () => {
  assert.equal(set(ticks(new Set(), ids, "b")), "b");
  assert.equal(set(ticks(new Set(["b"]), ids, "b")), "");
  assert.equal(set(ticks(new Set(["b"]), ids, "d", { last: "b", range: true })), "bcd");
  assert.equal(set(ticks(new Set(["a", "b", "c"]), ids, "a", { last: "c", range: true })), "");
  assert.equal(set(ticks(new Set(), ids, "c", { last: "gone", range: true })), "c");
});

test("one value for all, and back", () => {
  const rows = [{ id: "a", cells: { n: 1 } }, { id: "b", cells: {} }, { id: "c", cells: { n: 3 } }], col = { id: "n", type: "number" };
  assert.deepEqual(changing(rows, col, 3), { edits: [{ do: "set_cell", row: "a", prop: "n", value: 3 }, { do: "set_cell", row: "b", prop: "n", value: 3 }], back: [{ do: "set_cell", row: "a", prop: "n", value: 1 }, { do: "set_cell", row: "b", prop: "n", value: null }] });
  assert.deepEqual(changing(rows.slice(0, 1), { id: "l", type: "relation" }, ["x"]).back, [{ do: "set_cell", row: "a", prop: "l", value: [] }]);
  assert.equal(common(rows, col), undefined);
  assert.equal(common(rows.slice(1, 2), col), null);
  assert.equal(common(rows.slice(0, 1), col), 1);
});

test("what is worked out or of a later version is not changed", () => {
  assert.deepEqual(writeable([{ id: "name", type: "text" }, { id: "a", type: "formula" }, { id: "b", type: "rollup" }, { id: "c", type: "text", unknown: true }, { id: "d", type: "date" }]).map((c) => c.id), ["d"]);
});
