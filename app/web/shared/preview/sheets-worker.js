// Reads a spreadsheet away from the page (open.js): what sheets it has, each
// when it is looked at, and of it the cells in view (sheets.js).
"use strict";

import { regional } from "./read/format.js";
import { serve } from "./read/given.js";
import { ods } from "./read/ods.js";
import { xlsx } from "./read/xlsx.js";

const books = {}, told = {};
const date = regional();

async function look(side, no) {
  const book = books[side];
  // each is read once: from one to another and back is at once
  const read = book.read ??= new Map(), had = read.get(no) ?? await book.sheet(no);
  read.set(no, had);
  const { rows, columns, shown, lefts, tops, frozen, lines, left } = had;
  return { side, no, rows, columns, shown, lefts, tops, frozen, lines, left: [...book.left, ...left] };
}

serve(["xlsx", "ods"], async ({ kind, old, now }) => {
  for (const [side, b] of [["old", old], ["now", now]]) if (b) { books[side] = await (kind === "ods" ? ods(b) : xlsx(b, date)); told[side] = new Set(); }
  const about = (book) => book && { names: book.names, first: book.first }, side = books.now ? "now" : "old";
  postMessage({ is: "done", old: about(books.old), now: about(books.now), sheet: await look(side, books[side].first) });
}, async ({ side, no, block }) => {
  if (!block) { postMessage({ is: "sheet", sheet: await look(side, no) }); return; }
  const book = books[side], [from, to, left, right] = block, cells = book.read.get(no).grid.block(from, to, left, right), looks = [];
  for (const { look: n } of cells) if (!told[side].has(n)) { told[side].add(n); const { write, format, seen, ...l } = book.looks[n] ?? {}; void write; void format; void seen; looks.push([n, l]); }
  postMessage({ is: "cells", side, no, key: `${from} ${left}`, cells, looks });
});
