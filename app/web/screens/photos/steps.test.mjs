import test from "node:test";
import assert from "node:assert/strict";
import { steps, plain, same, presses } from "./steps.js";

test("Revert to original is a step like the others: undone, done again, and nothing is left of the edits", () => {
  const saved = { ...plain(), turns: 1, straighten: 3.5, markup: [{ kind: "arrow" }] };
  const h = steps(saved);
  assert.ok(!h.canUndo && !h.canRedo);
  h.push({ ...saved, brightness: 0.2 });
  h.push(plain());
  assert.deepEqual(h.undo(), { ...saved, brightness: 0.2 });
  assert.deepEqual(h.undo(), saved);
  assert.equal(h.undo(), null);
  h.redo();
  assert.ok(same(h.redo(), plain()));
  assert.equal(h.redo(), null);
});

test("a new step after an undo is the last one; a step that changed nothing is none", () => {
  const h = steps(plain());
  h.push({ ...plain(), turns: 1 });
  h.push({ ...plain(), turns: 1 });
  h.undo();
  assert.ok(!h.canUndo);
  h.push({ ...plain(), flip: true });
  assert.ok(!h.canRedo && h.canUndo);
});

test("a step is not changed by what is done after it", () => {
  const r = { ...plain(), markup: [] };
  const h = steps(r);
  r.markup.push({ kind: "pen" });
  h.push(r);
  assert.deepEqual(h.undo().markup, []);
});

test("a recipe from the device, without what it left out, is the same as one with it", () => {
  assert.ok(same({ turns: 0 }, plain()));
  assert.ok(!same({ turns: 2 }, plain()));
});

test("Favourite pressed again while the last press is on its way ends as it was wanted last, on its own photo", async () => {
  const [a, b] = [{ on: false }, { on: true }], sent = [], said = [], waits = [];
  const press = presses(async (e, on) => { sent.push([e, on]); await new Promise((done) => waits.push(done)); e.on = on; }, (on) => said.push(on), () => {});
  const settled = async () => { for (let i = 0; i < 20; i++) { waits.shift()?.(); await new Promise((done) => setImmediate(done)); } };
  press(a, a.on); press(a, a.on); // on, and off again before it is saved
  press(b, b.on); // and another photo
  await settled();
  assert.deepEqual([a.on, b.on, sent, said], [false, false, [[a, true], [a, false], [b, false]], [false, false]]);
  await Promise.all([press(a, a.on), settled()]);
  assert.equal(a.on, true);
});
