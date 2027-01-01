// Reads a spreadsheet away from the page (open.js): what sheets it has, each
// when it is looked at, and of it the cells in view (sheets.js).
"use strict";

import { Bad } from "./read/bytes.js";
import { now, sheetsOf } from "./read/chart.js";
import { regional } from "./read/format.js";
import { filtered, values } from "./read/filter.js";
import { serve } from "./read/given.js";
import { ods } from "./read/ods.js";
import { xlsx } from "./read/xlsx.js";

const books = {}, told = {};
let last = Promise.resolve();
let may = false; // whether cells may be changed (sheets-edit.js)
const later = new Map(); // changed on sheets not read yet, by their number, or by their name where they are hidden
const date = regional();

async function look(side, no) {
  const book = books[side];
  // each is read once: from one to another and back is at once
  const read = book.read ??= new Map(), had = read.get(no) ?? await book.sheet(no);
  if (may && !read.has(no)) { had.grid.edit = true; had.grid.put(later.get(no) ?? []); later.delete(no); Object.assign(had, had.grid.measured()); }
  read.set(no, had);
  const { rows, columns, shown, lefts, tops, frozen, lines, left, merged, charts = [], notes = [] } = had;
  return { charts: charts.length, notes, side, no, names: book.names, rows, columns, shown, lefts, tops, frozen, lines, left: [...book.left, ...left], merged: may ? merged : [], files, filtered: [...new Set(had.grid.filters.flatMap((f) => [...f.columns.keys()]))].sort((a, b) => a - b) };
}

// of the bytes shown: those changed must be the same (core/sheets, sum)
function sumOf(b) {
  const by = new Uint32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1; return c; });
  let c = 0xffffffff;
  for (let i = 0; i < b.length; i++) c = by[(c ^ b[i]) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// rows, columns or sheets came or went: the file as it is now, in place of the one read; `on`: the sheet to be shown of it
let files = 0;
async function anew({ file, on }, was) {
  const text = atob(file), b = Uint8Array.from({ length: text.length }, (_, i) => text.charCodeAt(i)), book = await xlsx(b, date);
  const at = book.names.indexOf(on), no = at < 0 ? Math.min(was, book.names.length - 1) : at;
  await book.sheet(no); // read whole before the other is let go of
  Object.assign(books, { now: book });
  told.now = new Set();
  later.clear();
  files++;
  return no;
}

// what a change came to, on every sheet; `no` is the one looked at
function changed(no, { sheets, styles }) {
  const book = books.now;
  book.read ??= new Map();
  for (const [n, like, more] of styles) if (!book.looks[n]) book.style(n, like, more);
  let grown = false;
  for (const [name, list] of Object.entries(sheets)) {
    const at = book.names.indexOf(name), had = book.read.get(at);
    if (at < 0 && book.hidden?.get(name)) { const { grid } = book.hidden.get(name); if (grid.put(list)) grid.measured(); continue; }
    if (!had) { later.set(at < 0 ? name : at, [...(later.get(at < 0 ? name : at) ?? []), ...list]); continue; }
    if (had.grid.put(list)) { Object.assign(had, had.grid.measured()); grown ||= at === no; }
    [had.rows, had.columns] = [had.grid.last[0] + 1, had.grid.last[1] + 1];
  }
  return grown;
}
function tells(no, grown) {
  const had = books.now.read.get(no);
  postMessage({ is: "changed", no, rows: had.rows, columns: had.columns, grown });
}

serve(["xlsx", "ods"], async ({ kind, old, now, edit }) => {
  may = edit;
  for (const [side, b] of [["old", old], ["now", now]]) if (b) { books[side] = await (kind === "ods" ? ods(b) : xlsx(b, date)); told[side] = new Set(); }
  if (may) books.given = now;
  const about = (book) => book && { names: book.names, first: book.first }, side = books.now ? "now" : "old";
  postMessage({ is: "done", old: about(books.old), now: about(books.now), sheet: await look(side, books[side].first) });
}, (data) => { const turn = last.then(() => answer(data)); last = turn.catch(() => {}); return turn; }); // one after the other: a file read anew takes its time

// the charts of a sheet, with what is in their cells now, on whichever sheets those are
async function charted(side, no) {
  const book = books[side], had = book.read.get(no), of = new Map();
  for (const name of new Set(had.charts.flatMap((c) => [...sheetsOf(c)]))) {
    const at = book.names.indexOf(name);
    try {
      if (at >= 0) { if (!book.read.has(at)) await look(side, at); of.set(name, book.read.get(at)); continue; }
      book.hidden ??= new Map();
      if (!book.hidden.has(name)) { const one = await book.aside(name); if (one && side === "now") { if (one.grid.put(later.get(name) ?? [])) one.grid.measured(); later.delete(name); } book.hidden.set(name, one); }
      of.set(name, book.hidden.get(name));
    } catch (e) { if (!(e instanceof Bad)) throw e; } // too large to be read beside this one: what Excel last drew stands
  }
  const code = (style) => book.looks[style]?.code, sheets = (name) => { const s = of.get(name); return s ? { grid: s.grid, code } : null; };
  return had.charts.map((c) => ({ id: c.id, from: c.from, to: c.to, size: c.size, about: c.about, is: now(c, sheets) }));
}

async function answer({ side, no, charts, block, sum, put, words, look: style, filter, fits, find }) {
  if (sum) { postMessage({ is: "sum", sum: sumOf(books.given) }); return; }
  if (charts) { postMessage({ is: "charts", side, no, from1904: books[side].read.get(no).from1904, charts: await charted(side, no) }); return; }
  if (words) { postMessage({ is: "words", of: words.join(), text: books.now.read.get(no).grid.words(...words) }); return; }
  if (style !== undefined) { const { bold, italic, under, colour, ground, across, size } = books.now.looks[style] ?? {}; postMessage({ is: "look", style, look: { bold, italic, under, colour, ground, across, size } }); return; }
  // the values of a column to choose from, or the rows hidden once some are; or what columns must have room for
  if (fits) { const of = books.now.read.get(no).grid.longest(...fits).map(([c, all]) => [c, all.map(([text, n]) => { const { bold, italic, size, indent } = books.now.looks[n] ?? {}; return [text, { bold, italic, size, indent }]; })]); postMessage({ is: "told", fits: of }); return; }
  if (find) { postMessage({ is: "told", showing: books.now.read.get(no).grid.showing(find, 100_000) }); return; }
  if (filter) {
    const { grid, from1904 } = books.now.read.get(no), { area, column, wanted } = filter;
    let said;
    try { said = wanted === undefined ? { values: values(grid, area, column, from1904) } : { ask: filtered(grid, area, column, wanted, from1904) }; } catch (e) { if (!(e instanceof Bad)) throw e; said = { why: e.message }; }
    postMessage({ is: "told", ...said });
    return;
  }
  const was = no;
  if (put?.file) no = await anew(put, no);
  if (put) { const grown = changed(no, put); if (!put.file) { tells(no, grown); return; } side = "now"; }
  if (!block) { postMessage({ is: "sheet", sheet: { ...(await look(side, no)), was } }); return; }
  const book = books[side], [from, to, left, right] = block, cells = book.read.get(no).grid.block(from, to, left, right), looks = [];
  for (const n of cells.flatMap((c) => [c.look, ...(c.rim ?? [])])) if (!told[side].has(n)) { told[side].add(n); const { write, format, seen, code, ...l } = book.looks[n] ?? {}; void write; void format; void seen; void code; looks.push([n, l]); }
  postMessage({ is: "cells", side, no, key: `${from} ${left}`, cells, looks });
}
