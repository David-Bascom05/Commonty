import assert from "node:assert/strict";
import { test } from "node:test";
import { inPage, within } from "./within.js";

const page = [{ id: "a", type: "text" }, { id: "s", type: "synced", depth: 1 }, { id: "x", type: "text", depth: 2 }, { id: "y", type: "todo", depth: 3 }, { id: "z", type: "text", depth: 1 }];

test("the lines of a synced block, as if they stood alone", () => {
  const w = within(page, "s");
  assert.equal(w.base, 2);
  assert.deepEqual(w.blocks.map((b) => [b.id, b.depth]), [["x", undefined], ["y", 1]]);
  assert.equal(within(page, "x"), null);
  assert.equal(within(page, "gone"), null);
  assert.equal(page[2].depth, 2);
});

test("an edit made there is one of the page they are in", () => {
  assert.deepEqual(inPage({ do: "set_prop", block: "y", key: "depth", value: 0 }, "s", 2), [{ do: "set_prop", block: "y", key: "depth", value: 2 }]);
  assert.deepEqual(inPage({ do: "add_block", after: null, new: "n", type: "text" }, "s", 2), [{ do: "add_block", after: "s", new: "n", type: "text" }, { do: "set_prop", block: "n", key: "depth", value: 2 }]);
  assert.deepEqual(inPage({ do: "move_block", block: "y", after: "x" }, "s", 2), [{ do: "move_block", block: "y", after: "x" }]);
  assert.equal(inPage({ do: "split", block: "x", at: 1, new: "n", type: "text" }, "s", 2).length, 2);
  const e = { do: "set_text", block: "x", text: "hi" };
  assert.deepEqual(inPage(e, "s", 2), [e]);
});
