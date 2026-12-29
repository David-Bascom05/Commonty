import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// (the kit's elements need a window: here they only hold what they are given)
const el = (tag, is, ...kids) => ({ tag, ...is, kids, replaceChildren(...k) { this.kids = k; } });
const ai = { state: { memory: [] } };
Object.assign(globalThis, { __memory: { el, ai, mayGo: () => "all" } });
const src = readFileSync(new URL("./memory.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { remembered } = await import(`data:text/javascript;base64,${Buffer.from(`const { el, ai, mayGo } = globalThis.__memory;${src}`).toString("base64")}`);
const drawn = (m) => JSON.stringify(m.el.kids);

test("only the lines that were drawn go, in the words they were drawn in", () => {
  ai.state = { memory: [{ id: "a", text: "I cook for four", here: true }] };
  const m = remembered(false, () => {});
  assert.deepEqual(m.lines(), [], "nothing was drawn yet");
  m.draw(true);
  assert.match(drawn(m), /I cook for four/);
  // one written on the phone comes, and the other is changed there, before the page is drawn again
  ai.state = { memory: [{ id: "a", text: "I cook for six", here: true }, { id: "b", text: "Unseen", here: true }] };
  assert.deepEqual(m.lines(), [{ id: "a", text: "I cook for four" }]);
  m.draw();
  assert.match(drawn(m), /Unseen/);
  assert.deepEqual(m.lines(), [{ id: "a", text: "I cook for six" }, { id: "b", text: "Unseen" }]);
  // the last is deleted elsewhere: once that is drawn nothing goes
  ai.state = { memory: [] };
  m.draw();
  assert.deepEqual(m.lines(), []);
});

test("left out of a chat, none goes", () => {
  ai.state = { memory: [{ id: "a", text: "I cook for four", here: true }] };
  const m = remembered(true, () => {});
  m.draw(true);
  assert.equal(m.lines(), null);
});
