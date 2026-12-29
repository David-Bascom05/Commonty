// A sheet as it is shown, whichever file it came from: its cells in order, how
// wide and high they are, which are one, and the block of them the page asks for.
"use strict";

import { Bad, Grow } from "./bytes.js";

export const MOST_CELLS = 5_000_000; // of a file
export const MOST_ROWS = 1_048_576, MOST_COLUMNS = 16_384;
const MOST_MERGED = 100_000;
const HIGHEST = 16_000_000; // px: a browser's page is not taller than twice this
const LONGEST = 2000; // characters of a cell that are shown
const TOO_MANY = "This spreadsheet has more cells than can be shown here.";
const ROOM = 40; // columns a text may run over into
export const NUMBER = 0, TEXT = 1, OWN = 2, YES = 3, WRONG = 4, EMPTY = 5, SAID = 6, STALE = 7; // what a cell holds: OWN a text of this sheet, TEXT one of the file's; since it was opened, SAID a text typed (`said`), as an error at 0 or above is, STALE a result out of date
const MORE_ROWS = 50, MORE_COLUMNS = 5; // after the last, where one may type

export class Grid {
  // `budget`: what is left for the whole file. `looks`: each style, `text(kind, value, style)` a cell in words
  constructor({ budget, wide, high, looks, text }) {
    Object.assign(this, { budget, wide, high, looks, text });
    this.column = new Grow(Uint16Array, MOST_CELLS, TOO_MANY);
    this.kind = new Grow(Uint8Array, MOST_CELLS, TOO_MANY);
    this.style = new Grow(Uint32Array, MOST_CELLS, TOO_MANY);
    this.kept = new Set(); // cells that show what was last saved, though it is out of date
    this.value = new Grow(Float64Array, MOST_CELLS, TOO_MANY);
    this.rows = new Grow(Uint32Array, MOST_ROWS, TOO_MANY); // the rows there are
    this.first = new Grow(Uint32Array, MOST_ROWS + 1, TOO_MANY); // and the first cell of each
    this.widths = []; // [from, to, px]
    this.heights = []; // the same, of rows
    this.merged = [];
    this.links = new Map();
    this.filters = []; // what is filtered (filter.js)
    this.frozen = [0, 0];
    this.lines = true;
    this.last = [-1, -1];
    this.reach = [-1, -1]; // the cell where the last chart ends
    this.said = [];
    this.edit = false;
  }
  row(r) {
    if (r >= MOST_ROWS || (this.rows.n && r <= this.rows.a[this.rows.n - 1])) throw new Bad("This file is damaged.");
    this.rows.push(r);
    this.first.push(this.column.n);
    this.at = -1;
  }
  cell(c, kind, value, style) {
    if (!(c > this.at) || c >= MOST_COLUMNS) throw new Bad("This file is damaged.");
    this.at = c;
    if (kind === EMPTY && !this.looks[style]?.seen) return;
    this.budget.take();
    this.column.push(c); this.kind.push(kind); this.value.push(value); this.style.push(style);
    this.last = [this.rows.a[this.rows.n - 1], Math.max(this.last[1], c)];
  }
  merge(top, left, bottom, right) {
    if (!(top >= 0 && left >= 0 && bottom >= top && right >= left) || (top === bottom && left === right)) return;
    if (this.merged.length >= MOST_MERGED) throw new Bad(TOO_MANY);
    this.merged.push([top, left, Math.min(bottom, MOST_ROWS - 1), Math.min(right, MOST_COLUMNS - 1)]);
  }
  done() {
    this.first.push(this.column.n);
    // where one ends that began in a row with cells: the sheet is as large
    for (const [t, l, b, r] of this.merged) if (t <= this.last[0] && l <= this.last[1]) this.last = [Math.max(this.last[0], b), Math.max(this.last[1], r)];
    this.merged.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    return this.measured();
  }
  measured() {
    const [more, wider] = this.edit ? [MORE_ROWS, MORE_COLUMNS] : [0, 0];
    const rows = Math.min(MOST_ROWS, Math.max(this.last[0] + 1 + more, this.reach[0] + 2, 50)), columns = Math.min(MOST_COLUMNS, Math.max(this.last[1] + 1 + wider, this.reach[1] + 2, 26));
    const lefts = new Uint32Array(columns + 1).fill(this.wide), tops = [0];
    for (const [from, to, px] of this.widths) lefts.fill(px, Math.min(from, columns), Math.min(to + 1, columns));
    let x = 0;
    for (let c = 0; c <= columns; c++) { const w = lefts[c]; lefts[c] = x; x += w; }
    const high = new Uint16Array(rows).fill(this.high);
    for (const [from, to, px] of this.heights) high.fill(px, Math.min(from, rows), Math.min(to + 1, rows));
    [this.tall, this.lefts] = [high, lefts];
    let y = 0;
    for (let r = 0; r < rows && y < HIGHEST; r++) { y += high[r]; tops.push(y); }
    this.shown = tops.length - 1;
    this.columns = columns;
    return { rows: this.last[0] + 1, columns: this.last[1] + 1, shown: this.shown, lefts, tops: Uint32Array.from(tops), frozen: [Math.min(this.frozen[0], this.shown), Math.min(this.frozen[1], columns)], lines: this.lines, merged: this.merged };
  }
  // px of a row and of a column, 0 where it is hidden
  height(r) { return this.tall[r] ?? this.high; }
  width(c) { return c + 1 < this.lefts.length ? this.lefts[c + 1] - this.lefts[c] : this.wide; }
  #at(r, c) {
    const k = this.find(r);
    if (k >= this.rows.n || this.rows.a[k] !== r) return -1;
    let lo = this.first.a[k], hi = this.first.a[k + 1];
    const end = hi;
    while (lo < hi) { const mid = (lo + hi) >> 1; if (this.column.a[mid] < c) lo = mid + 1; else hi = mid; }
    return lo < end && this.column.a[lo] === c ? lo : -1;
  }
  // Cells changed since it was read, each [row, column, what it holds, style, 1
  // where it is out of date, 2 where it shows what was last saved]. Answers whether the sheet needs more room
  put(list) {
    const fresh = [];
    for (const [r, c, holds, style, stale] of list) {
      let kind = EMPTY, value = 0;
      const key = r * MOST_COLUMNS + c;
      if (stale === 2) this.kept.add(key); else this.kept.delete(key);
      if (stale === 1) kind = STALE;
      else if (typeof holds === "number") { kind = NUMBER; value = holds; } else if (typeof holds === "boolean") { kind = YES; value = Number(holds); }
      else if (holds !== null) { kind = typeof holds === "string" ? SAID : WRONG; value = this.said.push(typeof holds === "string" ? holds : holds.error) - 1; }
      const i = this.#at(r, c);
      if (i >= 0) { this.kind.a[i] = kind; this.value.a[i] = value; this.style.a[i] = style; } else if (kind !== EMPTY || this.looks[style]?.seen) fresh.push([r, c, kind, value, style]);
      if (kind !== EMPTY) this.last = [Math.max(this.last[0], r), Math.max(this.last[1], c)];
    }
    if (fresh.length) this.#among(fresh.sort((a, b) => a[0] - b[0] || a[1] - b[1]));
    return (this.last[0] + 2 > this.shown && this.shown < MOST_ROWS) || (this.last[1] + 2 > this.columns && this.columns < MOST_COLUMNS);
  }
  // new cells in their places among those there are
  #among(fresh) {
    this.budget.take(fresh.length);
    const old = { rows: this.rows, first: this.first, column: this.column, kind: this.kind, style: this.style, value: this.value };
    for (const k of Object.keys(old)) this[k] = new Grow(old[k].type, old[k].most, old[k].why);
    let k = 0, f = 0;
    const all = ["column", "kind", "value", "style"];
    while (k < old.rows.n || f < fresh.length) {
      const r = Math.min(k < old.rows.n ? old.rows.a[k] : Infinity, f < fresh.length ? fresh[f][0] : Infinity);
      this.rows.push(r);
      this.first.push(this.column.n);
      let i = 0, end = 0;
      if (k < old.rows.n && old.rows.a[k] === r) { i = old.first.a[k]; end = old.first.a[++k]; }
      while (i < end || fresh[f]?.[0] === r) {
        if (fresh[f]?.[0] === r && (i >= end || fresh[f][1] < old.column.a[i])) { const [, ...one] = fresh[f++]; ["column", "kind", "value", "style"].forEach((n, x) => this[n].push(one[x])); } else { for (const n of all) this[n].push(old[n].a[i]); i++; }
      }
    }
    this.first.push(this.column.n);
  }
  // what stands in rows `top` to `bottom`, columns `left` to `right`, to be put on the clipboard: as programs with cells take it
  words(top, left, bottom, right) {
    const out = [];
    for (let r = top; r <= bottom; r++) {
      const line = [];
      for (let c = left; c <= right; c++) {
        const i = this.#at(r, c), kind = i < 0 ? EMPTY : this.kind.a[i], said = kind === EMPTY ? null : this.text(kind, this.value.a[i], this.style.a[i]);
        const text = said ? (said.general ? String(this.value.a[i]) : said.text.replaceAll("\0", " ").trim()) : "";
        line.push(/[\t\n"]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text);
      }
      out.push(line.join("\t"));
    }
    return out.join("\n");
  }
  // The cells that show these words, row by row: [[row, column], ...], `most` of them
  showing({ what, whole, case: large }, most) {
    const out = [], small = (s) => (large ? s : s.toLowerCase()), wanted = small(what);
    for (let k = 0; k < this.rows.n; k++) for (let i = this.first.a[k]; i < this.first.a[k + 1]; i++) {
      const kind = this.kind.a[i], said = kind === EMPTY ? null : this.text(kind, this.value.a[i], this.style.a[i]);
      if (!said) continue;
      const text = small(said.general ? String(this.value.a[i]) : said.text.replaceAll("\0", " ").trim());
      if ((whole ? text === wanted : text.includes(wanted)) && out.push([this.rows.a[k], this.column.a[i]]) >= most) return out;
    }
    return out;
  }
  // Of each column from `left` to `right` the longest it says in each look, that one may see how wide it must be:
  // [column, [[text, style], ...]]. Cells made one do not count, nor those whose words go on to the next line
  longest(left, right) {
    const out = new Map(), key = (r, c) => r * MOST_COLUMNS + c, one = new Set(this.merged.map(([t, l]) => key(t, l)));
    for (let k = 0; k < this.rows.n; k++) {
      const r = this.rows.a[k];
      for (let i = this.first.a[k]; i < this.first.a[k + 1]; i++) {
        const c = this.column.a[i], style = this.style.a[i], kind = this.kind.a[i];
        if (c < left || c > right || kind === EMPTY || (this.looks[style]?.wrap && kind !== NUMBER) || one.has(key(r, c))) continue;
        const text = this.text(kind, this.value.a[i], style).text.replaceAll("\0", "").replace(/\s*\n\s*/g, " ").slice(0, LONGEST);
        if (!out.has(c)) out.set(c, new Map());
        const by = out.get(c), had = by.get(style) ?? [];
        by.set(style, had);
        if (had.length < 20 || text.length > had.at(-1).length) { if (!had.includes(text)) { had.push(text); had.sort((a, b) => b.length - a.length); had.length = Math.min(had.length, 20); } }
      }
    }
    return [...out].map(([c, by]) => [c, [...by].flatMap(([style, texts]) => texts.map((t) => [t, style]))]);
  }
  // one cell as it reads, what it holds, and whether that is a day
  said_at(r, c) {
    const i = this.#at(r, c), kind = i < 0 ? EMPTY : this.kind.a[i], said = kind === EMPTY ? null : this.text(kind, this.value.a[i], this.style.a[i]);
    return { kind, style: i < 0 ? 0 : this.style.a[i], value: i < 0 ? 0 : this.value.a[i], text: said ? said.text.replaceAll("\0", " ").trim() : "", day: Boolean(said?.day) };
  }
  // the place of row `r` among those there are, or of the first after it
  find(r) {
    const { a, n } = this.rows;
    let lo = 0, hi = n;
    while (lo < hi) { const mid = (lo + hi) >> 1; if (a[mid] < r) lo = mid + 1; else hi = mid; }
    return lo;
  }
  #cell(i, r, c, more) {
    const kind = this.kind.a[i], style = this.style.a[i], said = kind === EMPTY ? { text: "" } : this.text(kind, this.value.a[i], style);
    const text = said.text.length > LONGEST ? `${said.text.slice(0, LONGEST)}…` : said.text;
    return { r, c, text, look: style, ...(said.colour ? { colour: said.colour } : {}), ...(kind === NUMBER ? { number: said.general ? this.value.a[i] : true } : kind === YES || kind === WRONG || kind === STALE ? { middle: true, ...(kind === STALE ? { stale: true } : {}) } : {}), ...(this.kept.size && this.kept.has(r * MOST_COLUMNS + c) ? { kept: true } : {}), ...more };
  }
  // cells made one have the lines of those at their ends: the looks of the last in its first row, and of the first in its last
  #rim([t, l, b, r]) {
    const of = (y, x) => { const i = this.#at(y, x); return i < 0 ? 0 : this.style.a[i]; };
    return [of(t, r), of(b, l)];
  }
  // The cells of rows `from` to `to`, columns `left` to `right`, with the text
  // before them that runs into them and the merged ones that reach into them
  block(from, to, left, right) {
    const out = [], near = this.merged.filter(([t, l, b, r]) => t < to && b >= from && l < right && r >= left), done = new Set();
    if (near.length > (to - from) * (right - left)) throw new Bad("This file is damaged."); // some lie over others
    const { column, kind, looks } = this;
    const within = (r, c) => near.find((m) => r >= m[0] && r <= m[2] && c >= m[1] && c <= m[3]);
    for (let k = this.find(from); k < this.rows.n && this.rows.a[k] < to; k++) {
      const r = this.rows.a[k], end = this.first.a[k + 1];
      let lo = this.first.a[k], hi = end;
      while (lo < hi) { const mid = (lo + hi) >> 1; if (column.a[mid] < left) lo = mid + 1; else hi = mid; }
      // the last one before that holds something
      let i = lo - 1;
      while (i >= this.first.a[k] && kind.a[i] === EMPTY && left - column.a[i] < ROOM) i--;
      if (i < this.first.a[k] || left - column.a[i] >= ROOM) i = lo;
      for (; i < end && column.a[i] < right; i++) {
        const c = column.a[i];
        if (c < left && kind.a[i] === EMPTY) continue;
        const m = near.length ? within(r, c) : null;
        if (m && (m[0] !== r || m[1] !== c)) continue;
        if (m) { done.add(m); out.push(this.#cell(i, r, c, { over: [m[2] - m[0] + 1, m[3] - m[1] + 1], rim: this.#rim(m), link: this.links.get(r * MOST_COLUMNS + c) })); continue; }
        // how many columns after it are free
        let j = i + 1, room = 0;
        if (kind.a[i] === TEXT || kind.a[i] === OWN || kind.a[i] === SAID) {
          while (j < end && kind.a[j] === EMPTY && column.a[j] - c < ROOM) j++;
          room = Math.min(ROOM, (j < end ? column.a[j] : this.columns) - c - 1);
          // centred over the empty ones after it that say so
          if (looks[this.style.a[i]]?.across === "over") { let n = i + 1; while (n < j && column.a[n] === c + n - i && looks[this.style.a[n]]?.across === "over") n++; room = n - i - 1; }
        }
        if (c < left && c + room < left) continue;
        out.push(this.#cell(i, r, c, { room, link: this.links.get(r * MOST_COLUMNS + c) }));
      }
    }
    // merged ones whose first cell is above or beside
    for (const m of near) {
      if (done.has(m)) continue;
      const k = this.find(m[0]), over = [m[2] - m[0] + 1, m[3] - m[1] + 1];
      let i = -1;
      if (k < this.rows.n && this.rows.a[k] === m[0]) for (let j = this.first.a[k]; j < this.first.a[k + 1] && column.a[j] <= m[1]; j++) if (column.a[j] === m[1]) i = j;
      out.push(i < 0 ? { r: m[0], c: m[1], text: "", look: 0, over, rim: this.#rim(m) } : this.#cell(i, m[0], m[1], { over, rim: this.#rim(m), link: this.links.get(m[0] * MOST_COLUMNS + m[1]) }));
    }
    return out;
  }
}
