// Reads a table away from the page (open.js), and hands it the rows it shows.
"use strict";

import { serve } from "./read/given.js";
import { MOST_ROWS, Sheet, compared, shape } from "./read/csv.js";

const AROUND = 2; // rows shown round a change
let old = null, now = null, rows = null, columns = null, said = null, changes = null;

serve(["csv", "tsv"], async (file) => {
  now = new Sheet(file.now, file.kind);
  if (file.old) {
    old = new Sheet(file.old, file.kind);
    ({ columns, rows, said } = compared(old, now));
    const count = { new: 0, gone: 0, changed: 0 }, near = new Uint8Array(rows.length);
    rows.forEach((r, i) => {
      const s = said(r);
      if (!s) return;
      count[s]++;
      for (let k = Math.max(1, i - AROUND); k <= Math.min(rows.length - 1, i + AROUND); k++) near[k] = 1;
    });
    // -1 stands for the rows left out there
    changes = [];
    for (let i = 1, out = false; i < rows.length; i++) {
      if (near[i]) { changes.push(i); out = false; } else if (!out) { changes.push(-1); out = true; }
    }
    const { wide, number } = shape([{ sheet: old, of: columns.map((c) => c[0]) }, { sheet: now, of: columns.map((c) => c[1]) }], columns.length);
    // a changed cell shows both
    let looked = 0;
    for (const r of rows) {
      if (said(r) !== "changed") continue;
      if (looked++ > 2000) break;
      columns.forEach(([a, b], c) => { if (a >= 0 && b >= 0 && old.hash(r[0], a) !== now.hash(r[1], b)) wide[c] = Math.max(wide[c], Math.min(64, (old.cell(r[0], a).length || 5) + (now.cell(r[1], b).length || 5) + 2)); });
    }
    postMessage({ is: "done", rows: rows.length - 1, shown: Math.min(MOST_ROWS, rows.length - 1), changes: Math.min(MOST_ROWS, changes.length), count, wide, number,
      columns: columns.map(([a, b]) => ({ name: b < 0 ? old.cell(0, a) : now.cell(0, b), said: a < 0 ? "new" : b < 0 ? "gone" : "" })) });
    return;
  }
  const { wide, number } = shape([{ sheet: now }], now.columns);
  postMessage({ is: "done", rows: now.rows - 1, shown: Math.min(MOST_ROWS, now.rows - 1), wide, number, columns: Array.from({ length: now.columns }, (_, c) => ({ name: now.cell(0, c), said: "" })) });
}, ({ way, from, to, left, right }) => {
  // rows `from` to `to`, columns `left` to `right`: [number, said, cells], a
  // cell its text, or [before, after]
  const out = [];
  for (let i = from; i < to; i++) {
    const r = way === "changes" ? changes[i] : i + 1;
    if (r === -1) { out.push(null); continue; }
    const cells = [];
    if (!old) { for (let c = left; c < right; c++) cells.push(now.cell(r, c)); out.push([r, "", cells]); continue; }
    const [a, b] = rows[r], s = said(rows[r]);
    for (let c = left; c < right; c++) {
      const [x, y] = columns[c], was = a < 0 || x < 0 ? null : old.cell(a, x), is = b < 0 || y < 0 ? null : now.cell(b, y);
      cells.push(was !== null && is !== null && s === "changed" && old.hash(a, x) !== now.hash(b, y) ? [was, is] : is ?? was ?? "");
    }
    out.push([b < 0 ? a : b, s, cells]);
  }
  postMessage({ is: "rows", way, from, left, right, rows: out });
});
