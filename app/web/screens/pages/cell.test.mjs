import test from "node:test";
import assert from "node:assert/strict";
import { cell } from "./cell.js";

function one(was) {
  const c = { shown: was, said: [], answers: [] };
  const save = cell(was, () => new Promise((ok, no) => c.answers.push([ok, no])), (v) => { c.shown = v; }, (t) => c.said.push(t));
  c.type = (v) => { c.shown = v; save(v, String(v)); };
  c.answer = async (n, why) => { c.answers[n][why ? 1 : 0](why); for (let i = 0; i < 4; i++) await null; };
  return c;
}

test("not saved: the cell shows what is saved again, and the words are named", async () => {
  const c = one("old");
  c.type("new");
  await c.answer(0, "no space");
  assert.deepEqual([c.shown, c.said], ["old", ["Not saved: new (no space)"]]);
  c.type("x".repeat(500));
  await c.answer(1, "no space");
  assert.equal(c.said[1], `Not saved: ${"x".repeat(200)}… (no space)`);
});

test("saved: it stays, and a later one that is not goes back to it", async () => {
  const c = one("a");
  c.type("b");
  c.type("c");
  await c.answer(0);
  await c.answer(1, "no");
  assert.deepEqual([c.shown, c.said], ["b", ["Not saved: c (no)"]]);
});

test("a newer one stands over an older one that is refused", async () => {
  const c = one("a");
  c.type("b");
  c.type("c");
  await c.answer(0, "no");
  assert.deepEqual([c.shown, c.said], ["c", ["Not saved: b (no)"]]);
  await c.answer(1);
  assert.equal(c.shown, "c");
});

test("answers the other way round", async () => {
  const c = one("a");
  c.type("b");
  c.type("c");
  await c.answer(1);
  await c.answer(0);
  c.type("d");
  await c.answer(2, "no");
  assert.equal(c.shown, "c");
});
