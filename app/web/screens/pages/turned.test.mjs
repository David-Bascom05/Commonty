import { test } from "node:test";
import assert from "node:assert/strict";
import { becomes, turned, worded } from "./turned.js";
import { startOf } from "./fields.js";

const rows = (...l) => l.map((v, i) => ({ id: `r${i}`, cells: { c: v } }));
const cells = (edits) => edits.slice(1).map((e) => [e.row, e.value]);
const day = Date.parse("2026-03-04T00:00:00Z");

test("words become numbers, and what is none is counted", () => {
  const col = { id: "c", name: "Cost", type: "text", about: "With tax" };
  const t = turned(col, { type: "number" }, rows("$1,200", "soon", null, "7"));
  assert.deepEqual(t.edits[0], { do: "set_column", column: "c", def: { name: "Cost", about: "With tax", type: "number" } });
  assert.deepEqual([cells(t.edits), t.left], [[["r0", 1200], ["r1", null], ["r3", 7]], 1]);
  assert.deepEqual(t.back[0].def, { name: "Cost", type: "text", about: "With tax" });
  assert.deepEqual(cells(t.back), [["r0", "$1,200"], ["r1", "soon"], ["r3", "7"]]);
});

test("words become choices, which are its options", () => {
  const one = turned({ id: "c", name: "Room", type: "text" }, { type: "select" }, rows("Bath", "Hall", "Bath", null));
  assert.deepEqual([one.edits[0].def.options, one.edits.length], [["Bath", "Hall"], 1], "the cells stay as they are");
  const many = turned({ id: "c", name: "Room", type: "select", options: ["Bath", "Attic"], colours: { Bath: "red" } }, { type: "text", as: "choices" }, rows("Bath", null));
  assert.deepEqual(many.edits, [{ do: "set_column", column: "c", def: { name: "Room", type: "text", as: "choices", options: ["Bath", "Attic"], colours: { Bath: "red" } } }, { do: "set_cell", row: "r0", prop: "c", value: ["Bath"] }]);
  assert.throws(() => turned({ id: "c", name: "Id", type: "text" }, { type: "select" }, rows(...Array.from({ length: 101 }, (_, i) => `n${i}`))), /more than 100/);
});

test("dates, ticks and people in words, and back", () => {
  assert.deepEqual([worded({ date: day }), worded(true), worded(false), worded(0.5), worded([{ id: "x", name: "ann" }, { id: "y", name: "ben" }]), worded(["a", "b"])], ["2026-03-04", "Yes", "", "0.5", "ann, ben", "a, b"]);
  assert.deepEqual(cells(turned({ id: "c", name: "Due", type: "text" }, { type: "date" }, rows("2026-03-04", "x")).edits), [["r0", { date: day }], ["r1", null]]);
  assert.deepEqual(cells(turned({ id: "c", name: "Due", type: "date" }, { type: "text" }, rows({ date: day })).edits), [["r0", "2026-03-04"]]);
  assert.deepEqual(cells(turned({ id: "c", name: "Paid", type: "number", format: "usd" }, { type: "checkbox" }, rows(3, 0)).edits), [["r0", true], ["r1", false]]);
  const people = turned({ id: "c", name: "Who", type: "text", as: "people" }, { type: "text" }, rows([{ id: "x", name: "ann" }]));
  assert.deepEqual([people.edits[0].def, cells(people.edits), cells(people.back)], [{ name: "Who", type: "text" }, [["r0", "ann"]], [["r0", [{ id: "x", name: "ann" }]]]]);
});

test("what is worked out or linked stays what it is", () => {
  for (const type of ["formula", "relation", "rollup"]) assert.deepEqual(becomes({ type }), []);
  assert.deepEqual(becomes({ type: "text", unknown: true }), []);
  assert.ok(!becomes({ type: "number" }).includes("number") && becomes({ type: "text", as: "people" }).includes("text"));
});

test("a select becomes a status and back, its cells as they are", () => {
  const start = startOf("status"), col = { id: "c", name: "Step", type: "select", options: ["Idea", "Doing", "Done"], colours: { Done: "pink" } };
  assert.ok(becomes(col).includes("status") && !becomes({ ...start, id: "c" }).includes("status") && becomes({ ...start, id: "c" }).includes("select"));
  const t = turned(col, start, rows("Doing", null));
  assert.deepEqual(t.edits, [{ do: "set_column", column: "c", def: { name: "Step", type: "select", options: ["Idea", "Doing", "Done"], colours: { Done: "pink" }, groups: { Doing: "doing", Done: "done" } } }]);
  assert.equal("groups" in turned({ ...t.edits[0].def, id: "c" }, startOf("select"), rows("Doing")).edits[0].def, false);
  assert.deepEqual(turned({ id: "c", name: "Step", type: "text" }, start, rows(null)).edits[0].def, { name: "Step", ...start }, "without a word in it, the first three");
});
