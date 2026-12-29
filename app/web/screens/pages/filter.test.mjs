import test from "node:test";
import assert from "node:assert/strict";
import { asks, given, group, holds, howsOf, inForce, many, paintOf, textOf, valueOf } from "./filter.js";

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

test("a group holds back as long as something in it does", () => {
  const f = [group("any", [{ prop: "s", how: "is", value: "Done" }, { prop: "n", how: "is", value: null }]), group("all", [{ prop: "gone", how: "empty", value: null }]), { prop: "t", how: "on", value: null }];
  const on = inForce(f, columns);
  assert.deepEqual([on.length, on[0].of.length, many(on)], [2, 1, 2]);
  // one of several is no value for a new row
  assert.deepEqual(given(f, columns), [{ prop: "t", value: true }]);
});

test("a row has the colour of the first condition that holds", () => {
  const view = { paint: [{ prop: "n", how: "above", value: 10, tone: "red" }, { prop: "s", how: "is", value: "done", tone: "green" }, { prop: "d", how: "empty", value: null, tone: "blue" }] }, of = (cells) => paintOf(view, { cells }, columns);
  assert.deepEqual([of({ n: 11, s: "Done" }), of({ n: 10, s: "Done" }), of({ n: 1 }), of({ d: { date: 1 } })], ["red", "green", "blue", null]);
  const h = (how, value, v) => holds({ how, value }, {}, v);
  assert.deepEqual([h("is", "a", ["b", "a"]), h("not", "a", null), h("has", "ZO", [{ id: "1", name: "Zoe" }]), h("below", { date: 5 }, { date: 4 }), h("above", 1, "2"), h("off", null, null), h("later", 1, 1)], [true, true, true, true, false, true, false]);
});

test("the time a row was made is asked for as a day, and who made it not at all", async () => {
  const { findable } = await import("./filter.js"), at = { id: "t", type: "text", as: "madeat" }, by = { id: "w", type: "text", as: "madeby" };
  assert.deepEqual(howsOf("madeat"), howsOf("date"));
  assert.deepEqual(findable([at, by]), [at]);
  assert.deepEqual(given([{ prop: "t", how: "is", value: { date: 0 } }], [at]), [], "a new row is not given one");
});
