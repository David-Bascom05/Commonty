import assert from "node:assert/strict";
import { beside, moved, drawn, whole100, widths } from "./nest.js";
import { test } from "node:test";
import { along, behind, boxes, depths, folded, numbers, over, shifted, under, border, columnAt, columns } from "./nest.js";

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

test("a line moves with what stands inside it", () => {
  const page = () => [["a", 0], ["b", 0], ["c", 1], ["d", 0], ["e", 1], ["f", 2]].map(([id, depth]) => ({ id, type: "text", depth }));
  const at = (i, gap, depth) => { const m = moved(page(), i, gap, depth); return m && [m.list.map((b) => b.id).join(""), m.at, m.depths]; };
  assert.deepEqual(at(1, 0, 0), ["bcadef", 0, [0, 1]]);
  assert.deepEqual(at(1, 6, 0), ["adefbc", 4, [0, 1]]);
  assert.deepEqual(at(1, 5, 2), ["adebcf", 3, [2, 3]]);
  assert.deepEqual(at(5, 5, 1), ["abcdef", 5, [1]]);
  // into itself, to where it is, and too deep
  for (const [i, gap, depth] of [[1, 2, 1], [1, 1, 0], [1, 3, 0], [3, 6, 7]]) assert.equal(at(i, gap, depth), null);
  assert.deepEqual([beside(page(), 1, -1), beside(page(), 1, 1), beside(page(), 2, -1), beside(page(), 0, -1), beside(page(), 3, 1)],
    [{ gap: 0, depth: 0, column: null }, { gap: 6, depth: 0, column: null }, { gap: 1, depth: 0, column: null }, null, null]);
});

test("a heading folds what stands below it, up to the next one as big", () => {
  const p = [["h1", "A"], ["text", "a"], ["h2", "B"], ["text", "b"], ["toggle", "t"], ["h1", "in", 1], ["text", "c"], ["h2", "C"], ["h1", "D"], ["text", "d"]].map(([type, id, depth]) => ({ type, id, depth }));
  const gone = (...ids) => [...folded(p, new Set(ids))].map((i) => p[i].id).join();
  assert.equal(gone("A"), "a,B,b,t,in,c,C");
  assert.equal(gone("B"), "b,t,in,c");
  assert.equal(gone("t"), "in");
  assert.equal(gone("in"), "", "one inside a toggle ends with it");
  assert.equal(gone("C"), "");
  assert.equal(gone("D", "B"), "b,t,in,c,d");
  assert.equal(under(p, 7), 8);
  assert.deepEqual(over(p, 5).map((b) => b.id), ["t", "B", "A"]);
  assert.deepEqual(over(p, 8), []);
});

test("a shut heading moves with what it hides, and is passed as a whole", () => {
  const p = [["text", "x"], ["h1", "A"], ["text", "a"], ["h1", "B"], ["text", "b"]].map(([type, id]) => ({ type, id }));
  const shut = new Set(["A"]), ids = (m) => m.list.map((b) => b.id).join("");
  assert.equal(along(p, 1, shut), 3);
  assert.equal(along(p, 1, new Set()), 2);
  assert.equal(ids(moved(p, 1, 0, 0, shut)), "AaxBb");
  assert.equal(ids(moved(p, 1, 0, 0)), "AxaBb");
  assert.deepEqual([beside(p, 3, -1, shut), beside(p, 3, -1), beside(p, 0, 1, shut), beside(p, 1, 1, shut)], [{ gap: 1, depth: 0, column: null }, { gap: 2, depth: 0, column: null }, { gap: 3, depth: 0, column: null }, { gap: 4, depth: 0, column: null }]);
});

const cols = () => [["top"], ["a", 1], ["in", undefined, 1], ["b", 1], ["c", 2], ["d", 3], ["e", 3], ["end"]].map(([id, column, depth]) => ({ id, type: "text", column, depth }));
const shape = (l) => columns(l).map((g) => g.cols.map((c) => `${c.n}:${l.slice(c.from, c.to).map((b) => b.id).join("")}`).join(" "));

test("neighbours that name a column stand side by side, each with what is inside it", () => {
  assert.deepEqual(shape(cols()), ["1:ainb 2:c 3:de"]);
  assert.deepEqual(columns([{}, { depth: 1, column: 2 }]), []);
  // one alone is none; a smaller number begins others; no number that is none
  const of = (...n) => shape(n.map((column, i) => ({ id: String(i), type: "text", column })));
  assert.deepEqual(of(1, 1, undefined), []);
  assert.deepEqual(of(1, 2, 1, 3), ["1:0 2:1", "1:2 3:3"]);
  assert.deepEqual(of(2, 5, 0, "3", 1), []);
  // a line an older app put between them
  assert.deepEqual(of(1, undefined, 2, undefined, undefined, 2, undefined), ["1:01 2:2345"]);
  assert.deepEqual(of(1, 2, undefined, 1, 2), ["1:0 2:1", "1:3 2:4"]);
  assert.deepEqual([0, 1, 2, 4, 6, 7].map((i) => columnAt(cols(), i)?.n ?? null), [null, 1, 1, 2, 3, null]);
  assert.deepEqual(cols().map((_, i) => border(cols(), i)), [false, true, false, false, true, true, false, true]);
});

test("a line goes from column to column, in and out", () => {
  const to = (i, by) => { const g = beside(cols(), i, by); return g && [g.gap, g.depth, g.column]; };
  assert.deepEqual([to(0, 1), to(1, -1), to(3, 1), to(4, -1), to(4, 1), to(6, 1), to(7, -1)],
    [[0, 0, 1], [1, 0, null], [3, 0, 2], [4, 0, 1], [4, 0, 3], [6, 0, null], [7, 0, 3]]);
  assert.deepEqual([to(3, -1), to(1, 1), to(5, 1)], [[1, 0, 1], [4, 0, 1], [7, 0, 3]]);
  assert.equal(to(0, -1), null);
  const last = cols().slice(0, 7);
  assert.deepEqual(beside(last, 6, 1), { gap: 6, depth: 0, column: null });
  // the same place is another one when the column is
  assert.equal(moved(cols(), 4, 4, 0), null);
  assert.deepEqual(moved(cols(), 4, 4, 0, undefined, true).list.map((b) => b.id), cols().map((b) => b.id));
  // it goes into no line of the column before it
  assert.deepEqual([shifted(cols(), 4, 1), shifted(cols(), 7, 1)], [null, null]);
  assert.deepEqual(shifted(cols(), 6, 1), [[6, 1]]);
});

test("a heading in a column folds that column, one above them all of them", () => {
  const p = [["h1", "A"], ["h1", "B", 1], ["text", "b", 1], ["h2", "C", 2], ["number", "c", 2], ["text", "d"], ["h1", "E"]].map(([type, id, column]) => ({ type, id, column }));
  const gone = (id) => [...folded(p, new Set([id]))].map((i) => p[i].id).join("");
  assert.deepEqual([gone("A"), gone("B"), gone("C")], ["BbCcd", "b", "c"]);
  assert.deepEqual(numbers([{ type: "number", column: 1 }, { type: "number", column: 1 }, { type: "number", column: 2 }, { type: "number" }]), [1, 2, 1, 1]);
});

test("how wide columns are", () => {
  const l = cols(), of = () => widths(l, columns(l)[0]);
  assert.equal(of(), null);
  l[1].colwidth = 50;
  l[6].colwidth = 20;
  assert.deepEqual(of(), [49, 32, 19]);
  // the first line that says it, not one inside another, and nothing that is none
  Object.assign(l[2], { colwidth: 90 });
  Object.assign(l[4], { colwidth: 400 });
  l[5].colwidth = 30;
  assert.deepEqual(of(), [45, 29, 26]);
  assert.deepEqual(whole100([1, 1, 98]), [10, 10, 80]);
  assert.deepEqual([drawn([50, 50], 0, 20), drawn([50, 30, 20], 1, 40), drawn([50, 50], 0, -90)], [[70, 30], [50, 40, 10], [10, 90]]);
});

test("lines inside a callout stand in its box, up to its last one in sight", () => {
  const l = [{ type: "callout", tone: "blue" }, { type: "text", depth: 1 }, { type: "toggle", depth: 1 }, { type: "text", depth: 2 }, { type: "text" }, { type: "callout" }];
  const of = (gone) => [...boxes(l, gone)].sort((a, b) => a[0] - b[0]);
  assert.deepEqual(of(), [[0, { opens: true }], [1, { tone: "blue", steps: 1, last: false }], [2, { tone: "blue", steps: 1, last: false }], [3, { tone: "blue", steps: 2, last: true }]]);
  assert.equal(boxes(l, new Set([3])).get(2).last, true);
  // one in another: the inner one's lines are its own
  const two = [{ type: "callout" }, { type: "callout", tone: "red", depth: 1 }, { type: "text", depth: 2 }];
  assert.deepEqual(boxes(two).get(2), { tone: "red", steps: 1, last: true });
  assert.equal(boxes(two).get(1).opens, true);
});
