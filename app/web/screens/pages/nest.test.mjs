import assert from "node:assert/strict";
import { test } from "node:test";
import { behind, depths, folded, numbers, over, shifted } from "./nest.js";

const page = (t) => t.slice(1).split("\n").map((l, i) => { const [, sp, type, name] = /^(\s*)(\S+)\s*(.*)$/.exec(l.replace(/^ {2}/, "")); return { id: name || String(i), type, depth: sp.length / 2 }; });
const doc = page(`
  toggle a
    text b
      number c
    toggle d
      text e
  text f`);

test("a line stands at most one deeper than the one before it", () => {
  assert.deepEqual(depths([{ depth: 3 }, { depth: 1 }, { depth: 5 }, {}, { depth: 99 }]), [0, 1, 2, 0, 1]);
  assert.deepEqual(depths([]), []);
});

test("a shut toggle hides what stands inside it, however deep", () => {
  const d = depths(doc);
  assert.equal(behind(d, 0), 5);
  assert.deepEqual([...folded(doc, new Set(["a"]))], [1, 2, 3, 4]);
  assert.deepEqual([...folded(doc, new Set(["d"]))], [4]);
  assert.deepEqual([...folded(doc, new Set(["b", "f"]))], []);
  assert.deepEqual(over(doc, 4).map((b) => b.id), ["d", "a"]);
  assert.deepEqual(over(doc, 5), []);
});

test("a line goes in and out with what stands inside it", () => {
  assert.deepEqual(shifted(doc, 3, -1), [[3, 0], [4, 1]]);
  assert.deepEqual(shifted(doc, 5, 1), [[5, 1]]);
  assert.deepEqual(shifted(doc, 3, 1), [[3, 2], [4, 3]]);
  assert.equal(shifted(doc, 0, 1), null);
  assert.equal(shifted(doc, 1, 1), null, "already one deeper than what is above");
  assert.equal(shifted(doc, 0, -1), null);
  const deep = Array.from({ length: 10 }, (_, i) => ({ depth: Math.min(i, 8) }));
  assert.equal(shifted(deep, 9, 1), null);
});

test("each depth counts for itself", () => {
  const l = [["number", 0], ["number", 1], ["text", 2], ["number", 1], ["number", 0], ["number", 1], ["text", 0], ["number", 0]].map(([type, depth]) => ({ type, depth }));
  assert.deepEqual(numbers(l), [1, 1, 0, 2, 2, 1, 0, 1]);
});
