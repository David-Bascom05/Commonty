import test from "node:test";
import assert from "node:assert/strict";
import { placed, removed, renamed } from "./options.js";

const col = { id: "s", name: "Status", type: "select", options: ["Idea", "Doing", "Done"], colours: { Done: "pink" }, groups: { Doing: "doing", Done: "done" } };
const rows = [["a", "Doing"], ["b", null], ["c", "Done"]].map(([id, v]) => ({ id, cells: { s: v } }));
const cells = (l) => l.filter((e) => e.do === "set_cell").map((e) => [e.row, e.value]);

test("a new name goes to the column, the rows and the views that ask for it", () => {
  const views = [{ id: "v1", group: "s", lanes: ["Done", "Doing"], filter: [{ prop: "s", how: "is", value: "Doing" }, { prop: "n", how: "is", value: "Doing" }, { how: "any", value: 1, of: [{ prop: "s", how: "is", value: "Doing" }] }] }, { id: "v2", group: "x", shut: ["Doing"] }];
  const { edits, back } = renamed(col, rows, views, "Doing", "Under way");
  assert.deepEqual(edits[0].def, { name: "Status", type: "select", options: ["Idea", "Under way", "Done"], colours: { Done: "pink" }, groups: { "Under way": "doing", Done: "done" } });
  assert.deepEqual([cells(edits), cells(back)], [[["a", "Under way"]], [["a", "Doing"]]]);
  const set = edits.filter((e) => e.do === "set_view");
  assert.deepEqual(set, [{ do: "set_view", view: "v1", set: { filter: [{ prop: "s", how: "is", value: "Under way" }, { prop: "n", how: "is", value: "Doing" }, { how: "any", value: 1, of: [{ prop: "s", how: "is", value: "Under way" }] }], lanes: ["Done", "Under way"] } }]);
  assert.deepEqual(back.at(-1).set.lanes, ["Done", "Doing"]);
  assert.throws(() => renamed(col, rows, [], "Doing", "Done"), /already/);
});

test("one deleted leaves the rows, and the others keep their colours", () => {
  const { edits, back } = removed(col, rows, "Idea");
  assert.deepEqual([edits[0].def.options, edits[0].def.colours, cells(edits)], [["Doing", "Done"], { Doing: "blue", Done: "pink" }, []]);
  assert.deepEqual(cells(removed(col, rows, "Done").edits), [["c", null]]);
  assert.deepEqual(back[0].def.options, col.options);
});

test("one moved keeps every colour", () => {
  const { edits } = placed(col, "Done", -1);
  assert.deepEqual([edits[0].def.options, edits[0].def.colours, edits.length], [["Idea", "Done", "Doing"], { Idea: "grey", Doing: "blue", Done: "pink" }, 1]);
  assert.deepEqual(placed(col, "Idea", -1).edits[0].def.options, col.options);
});

test("in a column of several, only that one is changed", () => {
  const many = { id: "s", name: "Tags", type: "text", as: "choices", options: ["a", "b"] }, r = [{ id: "x", cells: { s: ["a", "b"] } }, { id: "y", cells: { s: ["b"] } }];
  assert.deepEqual(cells(renamed(many, r, [], "a", "c").edits), [["x", ["c", "b"]]]);
  assert.deepEqual(cells(removed(many, r, "b").edits), [["x", ["a"]], ["y", []]]);
});
