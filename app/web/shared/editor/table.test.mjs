import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";

// (the kit's parts need a window: only what is worked out is tried here)
const text = await readFile(new URL("./table.js", import.meta.url), "utf8");
const table = await import(`data:text/javascript,${encodeURIComponent(text.replace(/^import .*$/gm, ""))}`);
const { asDatabase, step, lines, place } = table;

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

test("a database made of a table has its head, its kinds and its rows in order", () => {
  const w = (...rows) => ({ cols: rows[0].map((_, i) => `k${i}`), rows: rows.map((r, i) => ({ id: `r${i}`, cells: r.map((text) => ({ id: text === null ? null : "x", text })) })) });
  const make = (table) => { let n = 0; return asDatabase(table, () => `n${n++}`, (c) => `c${c}`); };
  const all = make({ ...w(["Item", "Cost", "Code", ""], ["Tiles", "300", "007", ""], ["", "-1.5", "8", ""], ["Sink", null, "", "x"]), header: true });
  assert.deepEqual(all.filter((e) => e.def).map((e) => [e.do, e.column, e.def.name, e.def.type]), [["set_column", "name", "Item", "text"], ["add_column", "c1", "Cost", "number"], ["add_column", "c2", "Code", "text"], ["add_column", "c3", "Column 4", "text"]]);
  assert.deepEqual(all.filter((e) => e.do === "add_row").map((e) => e.row), ["n0", "n1", "n2"]);
  assert.deepEqual(all.filter((e) => e.do === "set_cell").map((e) => [e.row, e.prop, e.value]), [["n0", "name", "Tiles"], ["n0", "c1", 300], ["n0", "c2", "007"], ["n1", "c1", -1.5], ["n1", "c2", "8"], ["n2", "name", "Sink"], ["n2", "c3", "x"]]);
  // without a head the first row is a row; an empty column is no number
  const plain = make(w(["1", ""], ["2", ""]));
  assert.deepEqual(plain.filter((e) => e.def).map((e) => [e.def.name, e.def.type]), [["Name", "text"], ["Column 2", "text"]]);
  assert.equal(plain.filter((e) => e.do === "add_row").length, 2);
});

test("several cells: filled from the first, down or to the right, and copied as a spreadsheet has them", () => {
  const { spanOf, wordsIn, fillOf, asSheet } = table;
  const rows = [["a", "b", "c"], ["d", "e", "f"], ["g", "h", "i"]].map((r) => ({ cells: r.map((text) => ({ text })) }));
  const s = spanOf({ r: 2, c: 1 }, { r: 0, c: 0 });
  assert.deepEqual(s, { top: 0, left: 0, bottom: 2, right: 1 });
  assert.deepEqual(wordsIn(rows, s), [["a", "b"], ["d", "e"], ["g", "h"]]);
  assert.deepEqual(fillOf(rows, s, true), { r: 1, c: 0, words: [["a", "b"], ["a", "b"]] });
  assert.deepEqual(fillOf(rows, s, false), { r: 0, c: 1, words: [["a"], ["d"], ["g"]] });
  assert.equal(fillOf(rows, spanOf({ r: 1, c: 0 }, { r: 1, c: 2 }), true), null);
  const words = [['say "hi"', "two\nlines"], ["", '"yes"'], ["a\tb", '"q\n']];
  assert.deepEqual(sheet(asSheet(words), "", true), words);
});
