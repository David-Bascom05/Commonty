import test from "node:test";
import assert from "node:assert/strict";
import { asks, given, howsOf, inForce, textOf, valueOf } from "./filter.js";

const columns = [{ id: "name", type: "text" }, { id: "n", type: "number" }, { id: "d", type: "date" }, { id: "s", type: "select" }, { id: "t", type: "checkbox" }, { id: "r", type: "relation" }, { id: "f", type: "formula" }];

test("every kind of column has conditions, and one that is new has words' own", () => {
  for (const c of columns) assert.ok(howsOf(c.type).length >= 2, c.type);
  assert.deepEqual(howsOf("later"), howsOf("text"));
  assert.equal(asks("is") && !asks("empty") && !asks("on"), true);
});

test("a value is the cell it is held against, and reads back the same", () => {
  assert.equal(valueOf("number", "is", "12.5"), 12.5);
  assert.equal(valueOf("number", "is", "0"), 0);
  assert.equal(valueOf("text", "is", "12"), "12");
  assert.equal(valueOf("formula", "above", "3"), 3);
  assert.deepEqual(valueOf("date", "is", "2026-12-25"), { date: Date.UTC(2026, 11, 25) });
  assert.equal(textOf(valueOf("date", "is", "2026-12-25")), "2026-12-25");
  for (const [type, text] of [["number", ""], ["number", "x"], ["date", "soon"], ["text", ""]]) assert.equal(valueOf(type, "is", text), null, `${type} ${text}`);
  assert.equal(textOf(0), "0");
});

test("one without its value, or on a column that is gone, holds nothing back", () => {
  const all = [{ prop: "name", how: "has", value: null }, { prop: "n", how: "is", value: 0 }, { prop: "s", how: "empty", value: null }, { prop: "gone", how: "is", value: "x" }];
  assert.deepEqual(inForce(all, columns).map((f) => f.prop), ["n", "s"]);
});

test("a new row has what the filters ask for, where that is one value", () => {
  assert.deepEqual(given([
    { prop: "s", how: "is", value: "Done" }, { prop: "s", how: "is", value: "Later" }, { prop: "t", how: "on", value: null }, { prop: "r", how: "is", value: "r1" },
    { prop: "n", how: "above", value: 3 }, { prop: "f", how: "is", value: "x" }, { prop: "name", how: "has", value: "a" }], columns),
  [{ prop: "s", value: "Done" }, { prop: "t", value: true }, { prop: "r", value: ["r1"] }]);
});
