import { test } from "node:test";
import assert from "node:assert/strict";
import { filling, goes, kindOf, namesOf, numbered, toneOf, typed, valueOf } from "./grid.js";

const columns = [{ id: "name", type: "text", name: "Name" }, { id: "n", type: "number", name: "Cost" }, { id: "s", type: "select", name: "Status", options: ["To do"] }, { id: "f", type: "formula", name: "Double" }, { id: "d", type: "date", name: "Due" }];
const rows = [{ id: "r1", cells: { name: "Tiles", n: 3 } }, { id: "r2", cells: { name: "Paint", s: "To do" } }];

test("a key leads to the next cell, or stays the field's own", () => {
  const mid = { start: false, end: false }, end = { start: false, end: true };
  assert.deepEqual(goes("Enter", 0, 1, 2, 5, mid), [1, 1]);
  assert.equal(goes("Enter", 1, 1, 2, 5, mid), null);
  assert.equal(goes("ArrowRight", 0, 1, 2, 5, mid), null);
  assert.deepEqual(goes("ArrowRight", 0, 1, 2, 5, end), [0, 2]);
  assert.equal(goes("ArrowUp", 0, 1, 2, 5, end), null);
  assert.equal(goes("a", 0, 1, 2, 5, end), null);
});

test("words become what the column holds", () => {
  const as = (type, w) => valueOf({ type }, w, [{ id: "x", name: "Tiles" }]);
  assert.deepEqual([as("number", "1,200.5"), as("number", "$40"), as("number", "many"), as("number", " ")], [1200.5, 40, undefined, null]);
  assert.deepEqual([as("checkbox", "Yes"), as("checkbox", "no"), as("checkbox", "maybe")], [true, false, undefined]);
  assert.deepEqual([as("date", "2026-12-26"), as("date", "Dec 26, 2026"), as("date", "soon")], [{ date: Date.UTC(2026, 11, 26) }, { date: Date.UTC(2026, 11, 26) }, undefined]);
  assert.deepEqual([as("relation", "Tiles"), as("relation", "Nothing"), as("formula", "3")], [["x"], undefined, undefined]);
});

test("cells put in from one on: over what is there, on new rows, and taken back", () => {
  let n = 0;
  const f = filling({ rows, columns }, 1, 0, [["Brush", "7", "Done", "x", "soon"], ["Tape", "", "Done"]], () => `new${++n}`);
  assert.deepEqual(f.edits, [
    { do: "set_column", column: "s", def: { type: "select", name: "Status", options: ["To do", "Done"] } },
    { do: "set_cell", row: "r2", prop: "name", value: "Brush" }, { do: "set_cell", row: "r2", prop: "n", value: 7 }, { do: "set_cell", row: "r2", prop: "s", value: "Done" },
    { do: "add_row", row: "new1" }, { do: "set_cell", row: "new1", prop: "name", value: "Tape" }, { do: "set_cell", row: "new1", prop: "s", value: "Done" }]);
  assert.deepEqual(f.back, [{ do: "set_cell", row: "r2", prop: "name", value: "Paint" }, { do: "set_cell", row: "r2", prop: "n", value: null }, { do: "set_cell", row: "r2", prop: "s", value: "To do" }, { do: "delete_row", row: "new1" }]);
  assert.deepEqual([f.made, f.left], [["new1"], 2]);
  // wider than the table: what has no column is left out and counted
  assert.equal(filling({ rows, columns }, 0, 4, [["2026-01-01", "more"]], () => "").left, 1);
});

test("each option has a colour of its own", () => {
  assert.deepEqual(["To do", "Doing", "Done", "?"].map((v) => toneOf({ options: ["To do", "Doing", "Done"] }, v)), ["grey", "blue", "green", "grey"]);
});

test("a later kind is told from its text, and one not known is only read", () => {
  const tags = { type: "text", as: "choices", options: ["a"] };
  assert.deepEqual([kindOf(tags), kindOf({ type: "text" }), kindOf({ type: "text", as: "map", unknown: true }), kindOf({ type: "number" })], ["choices", "text", "unknown", "number"]);
  assert.deepEqual(valueOf(tags, " a, b,, a "), ["a", "b"]);
  assert.equal(valueOf({ type: "text", as: "map", unknown: true }, "x"), undefined);
  const { edits } = filling({ rows, columns: [{ id: "t", ...tags }] }, 0, 0, [["a, b"], ["c"]], () => "n");
  assert.deepEqual(edits[0].def.options, ["a", "b", "c"]);
  assert.deepEqual([namesOf([{ id: 1, name: "ann" }]), namesOf("ben"), namesOf(null), namesOf(["x"])], [["ann"], ["ben"], [], ["x"]]);
});

test("a colour that was chosen stands before the one of the place", () => {
  const col = { options: ["a", "b"], colours: { b: "pink", a: "mud" } };
  assert.deepEqual([toneOf(col, "a"), toneOf(col, "b"), toneOf({ options: ["constructor"], colours: {} }, "constructor")], ["grey", "pink", "grey"]);
});

test("an ID and a button are not typed", () => {
  const id = { id: "k", type: "number", as: "id", prefix: "T" }, b = { id: "b", type: "text", as: "button" };
  assert.deepEqual([kindOf(id), kindOf(b), typed(id), typed(b), typed({ type: "text" }), typed({ type: "text", as: "x", unknown: true })], ["id", "button", false, false, true, false]);
  assert.deepEqual([numbered(id, 12), numbered({ ...id, prefix: undefined }, 3), numbered(id, null)], ["T-12", "3", ""]);
  assert.equal(valueOf(id, "5"), undefined);
});

test("who made a row stands in it as a person, by the name that is known", async () => {
  const { stamped, typed, writersIn } = await import("./grid.js");
  const by = { id: "w", type: "text", as: "madeby" }, at = { id: "t", type: "text", as: "changedat" };
  const d = { columns: [{ id: "name", type: "text" }, by, at], rows: [{ id: "a", cells: { w: { peer: 5, page: "p", mine: false } } }, { id: "b", cells: { w: { peer: 6, page: "p", mine: true } } }, { id: "c", cells: { w: { peer: 7, page: "q", mine: false } } }, { id: "d", cells: {} }] };
  writersIn(d, (page, peer) => (page === "p" && peer === 5 ? { name: "Ravi" } : undefined));
  assert.deepEqual(d.rows.map((r) => r.cells.w?.[0].name), ["Ravi", "You", "Someone else", undefined]);
  assert.deepEqual([by, at, d.columns[0]].map((c) => [stamped(c), typed(c)]), [[true, false], [true, false], [false, true]]);
});
