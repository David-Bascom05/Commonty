import assert from "node:assert/strict";
import { test } from "node:test";
import { blank, mine } from "./templates.js";

const tree = [{ id: "a", section: "private" }, { id: "t", section: "private", template: true }, { id: "u", section: "o1", template: true }, { id: "r", section: "private", row: true }, { id: "in", parent: "b", section: "private" }];

test("an empty page is offered the templates of its own part", () => {
  assert.deepEqual(mine(tree, "a").map((n) => n.id), ["t"]);
  assert.deepEqual([mine(tree, "t"), mine(tree, "r"), mine(tree, "gone")], [[], [], []]);
  assert.equal(blank({ id: "a", blocks: [{ type: "text", text: " " }] }, tree), true);
  assert.equal(blank({ id: "b", blocks: [] }, tree), false);
  for (const b of [{ type: "text", text: "x" }, { type: "divider" }]) assert.equal(blank({ id: "a", blocks: [b] }, tree), false);
});
