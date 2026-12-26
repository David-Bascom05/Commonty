import { test } from "node:test";
import assert from "node:assert/strict";
import { changes, days } from "./history.js";

const l = (id, text, more = {}) => ({ id, type: "text", text, ...more });
const say = (now, was) => changes(now, was).map(({ b, how }) => `${b.id}${how && ` ${how}`}`);

test("each line says how it differs from the time before, a gone one where it stood", () => {
  const was = [l("a", "one"), l("x", "old"), l("b", "two"), l("c", "three"), l("y", "last"), l("z", "")];
  assert.deepEqual(say([l("a", "one"), l("n", "new"), l("b", "two!"), l("c", "three", { type: "h1" })], was), ["a", "x gone", "n new", "b changed", "c changed", "y gone"]);
  assert.deepEqual(say([l("b", "two")], [l("x", "old"), l("b", "two")]), ["x gone", "b"]);
  assert.deepEqual(say([l("a", "one", { spans: [{ text: "one", marks: ["bold"] }] })], [l("a", "one")]), ["a changed"]);
  assert.deepEqual(say([l("a", "one"), l("n", "")], [l("a", "one")]), ["a", "n"]);
  assert.deepEqual(say([l("a", "one")], undefined), ["a"]);
});

test("times stand under their day", () => {
  assert.deepEqual(days([{ at: 30 }, { at: 25 }, { at: 9 }], (t) => Math.floor(t / 10)).map((d) => [d.day, d.list.map((x) => x.i)]), [[3, [0]], [2, [1]], [0, [2]]]);
});
