import { test } from "node:test";
import assert from "node:assert/strict";
import { lines } from "./lines.js";
import { adds } from "./adds.js";

test("a button's Markdown as lines for the page", () => {
  assert.deepEqual(adds("## Week\n\n- [ ] Shop\n- [x] **Cook** well\n  - soup"), [
    { type: "h2", text: "Week" }, { type: "todo", text: "Shop", checked: false },
    { type: "todo", text: "Cook well", checked: true, spans: [{ text: "Cook", marks: ["bold"] }, { text: " well", marks: [] }] },
    { type: "bullet", text: "soup", depth: 1 }]);
  assert.deepEqual(adds(""), []);
  assert.equal(lines("| a |\n|---|\n| b |").blocks[0].type, "table");
  assert.deepEqual(adds("| a |\n|---|\n| b |"), []);
});
