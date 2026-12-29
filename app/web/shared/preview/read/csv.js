// Tables of text: CSV, and TSV. Only where each cell begins and ends is kept,
// so a large file costs little more than itself, and the page asks for the
// rows it shows.
"use strict";

import { Bad, Grow } from "./bytes.js";

export const MOST_CELLS = 8_000_000; // of a file
export const MOST_COLUMNS = 2_000;
export const MOST_ROWS = 500_000; // more are not tall enough for a browser's page
const LONGEST = 400; // characters of a cell that are shown
const QUOTE = 34, CR = 13, LF = 10;
const TOO_MANY = "This table has more cells than can be shown here.";
const utf8 = new TextDecoder();

// text in UTF-16, as some spreadsheets write it, as UTF-8
function plain(b) {
  if (b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) return b.subarray(3);
  const wide = b[0] === 0xff && b[1] === 0xfe ? "utf-16le" : b[0] === 0xfe && b[1] === 0xff ? "utf-16be" : null;
  return wide ? new TextEncoder().encode(new TextDecoder(wide).decode(b)) : b;
}

// Lines of notes before the table, each begun with #: how many bytes they are.
// One alone, with as many cells as the line after it, names the columns
const NOTES = 64 << 10;
function noted(b) {
  let i = 0, lines = 0;
  while (b[i] === 35) { const end = b.indexOf(LF, i); if (end < 0 || end > NOTES) return 0; i = end + 1; lines++; }
  if (lines !== 1) return lines ? i : 0;
  const end = b.indexOf(LF, i), next = b.subarray(i, end < 0 ? b.length : end), cut = parting(next), cells = (l) => l.reduce((n, v) => n + (v === cut ? 1 : 0), 0);
  return cells(b.subarray(0, i)) === cells(next) ? 0 : i;
}

// What parts the cells: the one that is in the first lines most evenly
function parting(b) {
  const counts = [44, 59, 9, 124].map((c) => [c, [0]]), end = Math.min(b.length, 64 << 10);
  let quoted = false, lines = 1;
  for (let i = 0; i < end && lines <= 50; i++) {
    if (b[i] === QUOTE) quoted = !quoted;
    else if (quoted) continue;
    else if (b[i] === LF) { if (i + 1 < end) { lines++; for (const [, n] of counts) n.push(0); } } else for (const [c, n] of counts) if (b[i] === c) n[n.length - 1]++;
  }
  const worth = ([, n]) => { const first = n[0]; return first ? (n.filter((k) => k === first).length / n.length) * 1000 + Math.min(first, 100) : 0; };
  return counts.reduce((a, c) => (worth(c) > worth(a) ? c : a))[0];
}

export class Sheet {
  // cells one after the other: `from[i]` where the i-th begins, `to[i]` where
  // it ends; `row[r]` the first of row r
  constructor(bytes, kind) {
    const all = plain(bytes), begins = noted(all), b = (this.b = all.subarray(begins)), cut = kind === "tsv" ? 9 : parting(b);
    this.notes = begins ? utf8.decode(all.subarray(0, begins)).trimEnd().split(/\r?\n/) : [];
    const from = new Grow(Uint32Array, MOST_CELLS, TOO_MANY), to = new Grow(Uint32Array, MOST_CELLS, TOO_MANY), row = new Grow(Uint32Array, MOST_CELLS, TOO_MANY);
    this.columns = 0;
    let i = 0;
    while (i < b.length) {
      // a line with nothing in it is no row
      if (b[i] === LF) { i++; continue; }
      if (b[i] === CR && b[i + 1] === LF) { i += 2; continue; }
      row.push(from.n);
      const first = from.n;
      for (;;) {
        from.push(i);
        if (b[i] === QUOTE) {
          for (i++; i < b.length; i++) if (b[i] === QUOTE) { if (b[i + 1] === QUOTE) i++; else { i++; break; } }
        }
        while (i < b.length && b[i] !== cut && b[i] !== LF && b[i] !== CR) i++;
        to.push(i);
        if (b[i] !== cut || i >= b.length) break;
        i++;
      }
      if (b[i] === CR) i++;
      if (b[i] === LF) i++;
      const wide = from.n - first;
      if (wide > MOST_COLUMNS) throw new Bad("This table has more columns than can be shown here.");
      if (wide > this.columns) this.columns = wide;
    }
    row.push(from.n);
    this.from = from.done(); this.to = to.done(); this.row = row.done();
    this.rows = this.row.length - 1;
    if (!this.rows) throw new Bad("This table is empty.");
  }
  // the row a line of the file is in, both as they are counted there: lines
  // from 1, with the notes and those that are no row. -1 for a note
  on(line) {
    let left = line - this.notes.length - 1, i = 0;
    if (left < 0) return -1;
    while (left > 0 && (i = this.b.indexOf(LF, i) + 1)) left--;
    if (left) return -1;
    let lo = 0, hi = this.rows - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (this.from[this.row[mid]] <= i) lo = mid; else hi = mid - 1; }
    return lo;
  }
  at(r, c) { const i = this.row[r] + c; return r >= 0 && c >= 0 && i < this.row[r + 1] ? i : -1; }
  cell(r, c) {
    const i = this.at(r, c);
    if (i < 0) return "";
    const { b } = this;
    let from = this.from[i], to = this.to[i];
    if (b[from] !== QUOTE) return short(utf8.decode(b.subarray(from, Math.min(to, from + LONGEST * 4))));
    let s = utf8.decode(b.subarray(from + 1, Math.min(to, from + 1 + LONGEST * 8)));
    if (to <= from + 1 + LONGEST * 8) s = s.replace(/"([^"]*)$/, "$1"); // the closing one
    return short(s.replaceAll('""', '"'));
  }
  // finds where a cell's own text is, `lo` to `hi`, and whether quotes in it
  // are doubled: written with quotes or without, it is the same cell
  #lo = 0; #hi = 0; #doubled = false;
  #find(r, c) {
    const i = this.at(r, c);
    this.#doubled = false;
    if (i < 0) { this.#lo = this.#hi = 0; return; }
    this.#lo = this.from[i]; this.#hi = this.to[i];
    if (this.b[this.#lo] === QUOTE && this.b[this.#hi - 1] === QUOTE && this.#hi - this.#lo > 1) { this.#lo++; this.#hi--; this.#doubled = true; }
  }
  // a number for a cell, to find those that may be the same: two that differ
  // can have one number, so what is the same is said by `equals` alone
  hash(r, c) {
    this.#find(r, c);
    const b = this.b, from = this.#lo, to = this.#hi, doubled = this.#doubled;
    let h = 0x811c9dc5;
    for (let k = from; k < to; k++) { h = Math.imul(h ^ b[k], 0x01000193); if (doubled && b[k] === QUOTE && b[k + 1] === QUOTE && k + 1 < to) k++; }
    return h >>> 0;
  }
  // whether it is the same cell as one of another table, by every byte of both
  equals(r, c, other, r2, c2) {
    this.#find(r, c);
    const b = this.b, from = this.#lo, to = this.#hi, doubled = this.#doubled;
    other.#find(r2, c2);
    const o = other.b, from2 = other.#lo, to2 = other.#hi, doubled2 = other.#doubled;
    if (!doubled && !doubled2 && to - from !== to2 - from2) return false;
    let k = from, l = from2;
    while (k < to && l < to2) {
      const v = b[k];
      if (v !== o[l]) return false;
      if (v === QUOTE) { if (doubled && b[k + 1] === QUOTE && k + 1 < to) k++; if (doubled2 && o[l + 1] === QUOTE && l + 1 < to2) l++; }
      k++; l++;
    }
    return k >= to && l >= to2;
  }
}
const short = (s) => (s.length > LONGEST ? `${s.slice(0, LONGEST)}…` : s);

const NUMBER = /^\s*[-+(]?[$€£¥]?\s?[\d.,\s]*\d\s*[%)]?(?:e[-+]?\d+)?\s*$/i;
// how wide a column is, in letters, and whether it holds numbers: by some of its rows
export function shape(sheets, columns) {
  const wide = new Array(columns).fill(3), numbers = new Array(columns).fill(0), words = new Array(columns).fill(0);
  for (const { sheet, of } of sheets) {
    // spread unevenly: a table that repeats itself is not met at the same row each time
    const most = Math.min(sheet.rows, Math.max(20, Math.floor(20_000 / columns))), all = most === sheet.rows;
    for (let c = 0; c < columns; c++) {
      if (of && of[c] < 0) continue;
      const from = of ? of[c] : c;
      for (let n = 0; n < most; n++) {
        const r = all || n < 10 ? n : Math.floor(((n * 0.6180339887) % 1) * sheet.rows);
        const s = sheet.cell(r, from);
        if (!s) continue;
        wide[c] = Math.max(wide[c], Math.min(42, s.length));
        if (r) { if (NUMBER.test(s)) numbers[c]++; else words[c]++; }
      }
    }
  }
  return { wide, number: numbers.map((n, c) => n > 0 && n >= words[c] * 9) };
}

// Two lists put side by side: pairs of places that hold the same, in order.
// What both begin and end with, then what is once in each, then the small
// gaps between those in full
export function same(a, b) {
  const pairs = [];
  let lo = 0, ea = a.length, eb = b.length;
  while (lo < ea && lo < eb && a[lo] === b[lo]) { pairs.push([lo, lo]); lo++; }
  const tail = [];
  while (ea > lo && eb > lo && a[ea - 1] === b[eb - 1]) tail.push([--ea, --eb]);
  const middle = (la, ha, lb, hb) => {
    const n = ha - la, m = hb - lb;
    if (!n || !m) return;
    if (n * m <= 250_000) {
      const w = m + 1, len = new Uint16Array((n + 1) * w);
      for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) len[i * w + j] = a[la + i] === b[lb + j] ? len[(i + 1) * w + j + 1] + 1 : Math.max(len[(i + 1) * w + j], len[i * w + j + 1]);
      for (let i = 0, j = 0; i < n && j < m;) {
        if (a[la + i] === b[lb + j]) pairs.push([la + i++, lb + j++]);
        else if (len[(i + 1) * w + j] >= len[i * w + j + 1]) i++; else j++;
      }
      return;
    }
    const once = new Map();
    for (let i = la; i < ha; i++) { const e = once.get(a[i]); if (e) e[0]++; else once.set(a[i], [1, i, 0, 0]); }
    for (let j = lb; j < hb; j++) { const e = once.get(b[j]); if (e) { e[2]++; e[3] = j; } }
    // the longest run of them that is in order in both
    const found = [...once.values()].filter((e) => e[0] === 1 && e[2] === 1).sort((p, q) => p[1] - q[1]), ends = [], before = new Int32Array(found.length);
    found.forEach((e, k) => {
      let l = 0, h = ends.length;
      while (l < h) { const mid = (l + h) >> 1; if (found[ends[mid]][3] < e[3]) l = mid + 1; else h = mid; }
      before[k] = l ? ends[l - 1] : -1;
      ends[l] = k;
    });
    const run = [];
    for (let k = ends.length ? ends[ends.length - 1] : -1; k >= 0; k = before[k]) run.push(found[k]);
    if (!run.length) return; // nothing alike in so large a gap: all of it changed
    let pa = la, pb = lb;
    for (const [, i, , j] of run.reverse()) { middle(pa, i, pb, j); pairs.push([i, j]); pa = i + 1; pb = j + 1; }
    middle(pa, ha, pb, hb);
  };
  middle(lo, ea, lo, eb);
  for (let i = tail.length; i--;) pairs.push(tail[i]);
  return pairs;
}

// What changed between two tables, by cell. Its columns are those of both, a
// column known by its name; its rows [before, after], -1 where there is none
export function compared(old, now) {
  const names = (s) => Array.from({ length: s.columns }, (_, c) => s.cell(0, c) || `\0${c}`), a = names(old), b = names(now);
  // a name is shown and paired by its beginning; the same is the whole of it
  const columns = merged(same(a, b).filter(([x, y]) => old.equals(0, x, now, 0, y)), a.length, b.length);
  const both = columns.filter(([x, y]) => x >= 0 && y >= 0);
  const differs = ([i, j], c) => { const [x, y] = columns[c]; return i >= 0 && j >= 0 && x >= 0 && y >= 0 && !old.equals(i, x, now, j, y); };
  const [ha, hb] = numbered(old, now, both);
  // the first row names the columns, in both
  const pairs = [[0, 0], ...same(ha.subarray(1), hb.subarray(1)).map(([i, j]) => [i + 1, j + 1])];
  const rows = [];
  // between two that stayed: a row that keeps its first cell, or half of them, is the same row changed
  const between = (la, ta, lb, tb) => {
    const alike = (i, j) => {
      if (both.length && old.cell(i, both[0][0]) && old.equals(i, both[0][0], now, j, both[0][1])) return true;
      let n = 0;
      const some = both.slice(0, 64);
      for (const [x, y] of some) if (old.equals(i, x, now, j, y)) n++;
      return n * 2 >= some.length && n > 0;
    };
    let j = lb;
    for (let i = la; i < ta; i++) {
      let k = j;
      while (k < tb && k < j + 50 && !alike(i, k)) k++;
      if (k >= tb || k >= j + 50) { rows.push([i, -1]); continue; }
      while (j < k) rows.push([-1, j++]);
      rows.push([i, j++]);
    }
    while (j < tb) rows.push([-1, j++]);
  };
  let pa = 0, pb = 0;
  for (const [i, j] of pairs) { between(pa, i, pb, j); rows.push([i, j]); pa = i + 1; pb = j + 1; }
  between(pa, old.rows, pb, now.rows);
  const said = ([i, j]) => (i < 0 ? "new" : j < 0 ? "gone" : ha[i] === hb[j] || both.every(([x, y]) => old.equals(i, x, now, j, y)) ? "" : "changed");
  return { columns, rows, said, differs };
}

// A number for each row of both tables, one number only for rows that are the
// same in every byte of the columns both have. In a table made so that many
// different rows look alike, some that are the same get two numbers past so many
// tries: at worst a row that stayed is called removed and added, never the
// other way about
const TRIES = 2_000_000;
function numbered(old, now, both) {
  const first = new Map(), next = new Int32Array(old.rows + now.rows).fill(-1), out = next.slice();
  const of = (k) => (k < old.rows ? [old, k, 0] : [now, k - old.rows, 1]);
  let tries = 0;
  for (let k = 0; k < out.length; k++) {
    const [s, r, side] = of(k);
    let h = 7, g = 1;
    for (const c of both) { const v = s.hash(r, c[side]); h = Math.imul(h, 31) + v | 0; g = Math.imul(g ^ v, 0x5bd1e995) ^ (g >>> 15); }
    const key = (h >>> 0) * 0x200000 + ((g >>> 0) & 0x1fffff), head = first.get(key) ?? -1;
    let l = head, is = false;
    for (; l >= 0 && tries < TRIES; l = next[l], tries++) {
      const [t, q, other] = of(l);
      if (both.every((c) => s.equals(r, c[side], t, q, c[other]))) { is = true; break; }
    }
    if (is) { out[k] = out[l]; continue; }
    out[k] = k;
    next[k] = head;
    first.set(key, k);
  }
  return [out.subarray(0, old.rows), out.subarray(old.rows)];
}
function merged(pairs, n, m) {
  const out = [];
  let i = 0, j = 0;
  for (const [x, y] of [...pairs, [n, m]]) {
    while (i < x) out.push([i++, -1]);
    while (j < y) out.push([-1, j++]);
    if (x < n) { out.push([x, y]); i++; j++; }
  }
  return out;
}
