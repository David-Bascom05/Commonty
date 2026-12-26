import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

// (the kit's parts need a window: only what is worked out is tried here)
const text = await readFile(new URL("./table.js", import.meta.url), "utf8");
const { step, lines, place } = await import(`data:text/javascript,${encodeURIComponent(text.replace(/^import .*$/gm, ""))}`);

const c = (id) => ({ id });
const t = { cols: ["x", "y"], rows: [{ id: "1", cells: [c("a"), c("b")] }, { id: "2", cells: [c(null), c("d")] }, { id: "3", cells: [c("e"), c("f")] }] };
const go = (r, i, key, shift = false, at = { first: true, last: true, start: true, end: true }) => { const to = step(t, r, i, key, shift, at); return to?.id ?? to; };

test("Tab goes cell by cell, and makes a row at the end", () => {
  assert.deepEqual([go(0, 0, "Tab"), go(0, 1, "Tab"), go(2, 1, "Tab"), go(1, 1, "Tab", true), go(0, 0, "Tab", true)], ["b", "d", "row", "b", "before"]);
});

test("Enter and the arrows go down and up a column, past a place that is no cell", () => {
  assert.deepEqual([go(0, 0, "Enter"), go(2, 0, "Enter"), go(2, 0, "ArrowUp"), go(0, 1, "ArrowUp"), go(1, 1, "ArrowDown")], ["e", "behind", "a", "before", "f"]);
  assert.equal(go(0, 0, "Enter", true), null);
});

test("inside its text a cell keeps the arrows", () => {
  const in_ = { first: false, last: false, start: false, end: false };
  for (const key of ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "a"]) assert.equal(go(1, 1, key, false, in_), null);
  assert.deepEqual([go(1, 1, "ArrowLeft"), go(0, 1, "ArrowRight"), go(0, 1, "ArrowRight", true)], ["b", "d", null]);
});

test("cells are lines of the page", () => {
  const line = { id: "l" }, b = { id: "t", table: t };
  assert.deepEqual(lines([line, b]).map((x) => x.id), ["l", "t", "a", "b", null, "d", "e", "f"]);
  assert.deepEqual(place([line, b], t.rows[2].cells[1]), { b, r: 2, c: 1 });
  assert.equal(place([line, b], line), null);
});

const { sheet, dropped, tooMuch } = await import(`data:text/javascript,${encodeURIComponent(text.replace(/^import .*$/gm, ""))}`);
const HTML = "<meta charset='utf-8'><style>td { x: y }</style><google-sheets-html-origin><table><tr><td>a</td></tr></table>";

test("cells copied from a spreadsheet are rows of words", () => {
  assert.deepEqual(sheet("Item\tCost\r\nTiles\t300\r\n", HTML, false), [["Item", "Cost"], ["Tiles", "300"]]);
  // an empty cell, also at the end; a line break, a tab and quotes in a cell
  assert.deepEqual(sheet("a\t\t\n\t\tb", "", true), [["a", "", ""], ["", "", "b"]]);
  assert.deepEqual(sheet('"two\nlines"\t"a ""word"" with\ta tab"\nlast\t', "", true), [["two\nlines", 'a "word" with\ta tab'], ["last", ""]]);
  // quotes that are the person's own stay
  assert.deepEqual(sheet('"yes"\t"no', "", true), [['"yes"', '"no']]);
  // one column has no tabs: what came with it says that it is a table
  assert.deepEqual(sheet("one\ntwo\n", HTML, false), [["one"], ["two"]]);
});

test("other text is pasted as it is", () => {
  assert.equal(sheet("one\ntwo", "", true), null);
  assert.equal(sheet("a line\twith a tab", "", false), null, "on a line of the page a tab alone is no table");
  assert.equal(sheet("Before\na\tb\nafter", "<p>Before</p><table><tr><td>a</td><td>b</td></tr></table><p>after</p>", false), null, "words around a table would go into it");
  assert.equal(sheet("one", HTML, true), null, "one cell is its words");
  assert.equal(sheet("", "", true), null);
});

test("a row dropped beside itself stays, and a paste is held to what a table holds", () => {
  assert.deepEqual([dropped(1, 0), dropped(1, 1), dropped(1, 2), dropped(1, 3)], [0, null, null, 2]);
  const words = Array.from({ length: 50 }, () => Array(100).fill(""));
  assert.deepEqual([tooMuch(words), tooMuch(words, 1), tooMuch(words, 0, 1)], [false, true, true]);
});
