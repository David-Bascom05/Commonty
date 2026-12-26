// KiCad's files are lists in brackets: (name value "text" (list ..) ..). Read
// strictly, one item of the file at a time, so that no more of it than an
// item is held as lists.
"use strict";

import { Bad, Budget } from "./bytes.js";

const DEEP = 64;
const ATOM = /[^\s()"]+/y, TEXT = /"((?:[^"\\]|\\[^])*)"/y;
const ESCAPED = { n: "\n", t: "\t", r: "\r", "\\": "\\", "\"": "\"" };
export const BROKEN = "This KiCad file is damaged.";

// `head`: what the file calls itself, any of these; `each(item)` gets every
// item of it in turn. An item is [name, value or item, ..]
export function sexp(bytes, head, each) {
  let text;
  try { text = new TextDecoder("utf-8", { fatal: true }).decode(bytes); } catch { throw new Bad(BROKEN); }
  const left = new Budget(40_000_000, "This KiCad file has more in it than can be shown here.");
  const open = [];
  let at = 0, done = false;
  const end = text.length;
  while (at < end) {
    const c = text.charCodeAt(at);
    if (c <= 32) { at++; continue; }
    if (done) throw new Bad(BROKEN);
    if (c === 40) {
      left.take();
      if (open.length >= DEEP) throw new Bad(BROKEN);
      open.push([]);
      at++;
    } else if (c === 41) {
      const item = open.pop();
      if (!item || typeof item[0] !== "string") throw new Bad(BROKEN);
      at++;
      if (open.length > 1) open.at(-1).push(item);
      else if (open.length === 1) { if (!head.includes(open[0][0])) throw new Bad(BROKEN); each(item); }
      else done = true;
    } else {
      left.take();
      const from = c === 34 ? TEXT : ATOM;
      from.lastIndex = at;
      const m = from.exec(text);
      if (!m || !open.length) throw new Bad(BROKEN);
      at = from.lastIndex;
      const to = open.at(-1);
      // KiCad 9 leaves out this one bracket, in every pad with teardrops
      if (m[0] === "filter_ratio" && to[0] === "teardrops" && typeof to.at(-1) !== "string") { open.push([m[0]]); continue; }
      // the file's own name comes first; an item's too, and bare
      if (!to.length && (c === 34 || (open.length === 1 && !head.includes(m[0])))) throw new Bad("This is not the KiCad file its name says.");
      to.push(c === 34 ? (m[1].includes("\\") ? m[1].replace(/\\([^])/g, (_, e) => ESCAPED[e] ?? e) : m[1]) : m[0]);
    }
  }
  if (!done) throw new Bad(open.length ? "This KiCad file ends before it is whole." : BROKEN);
}

// what is asked of an item
export const list = (item, name) => { for (let i = 1; i < item.length; i++) if (item[i][0] === name && typeof item[i] !== "string") return item[i]; return null; };
export const lists = (item, name) => item.filter((v, i) => i && typeof v !== "string" && v[0] === name);
export const word = (item, i = 1, or = "") => (typeof item?.[i] === "string" ? item[i] : or);
// (hide yes), (hide) or the bare word hide
export const flag = (item, name) => { const l = list(item, name); return l ? word(l, 1, "yes") === "yes" : item.includes(name, 1); };
// a measure in mm or degrees: one that is none, or far outside of any sheet, is damage
export function num(item, i = 1, or = undefined) {
  const v = item?.[i];
  if (typeof v !== "string" && or !== undefined) return or;
  const n = typeof v === "string" && v ? Number(v) : NaN;
  if (!(Math.abs(n) <= 1e5)) { if (or !== undefined && Number.isNaN(n)) return or; throw new Bad(BROKEN); }
  return n;
}
export const xy = (item, i = 1) => [num(item, i), num(item, i + 1)];
export const points = (item) => { const l = list(item, "pts"); return l ? l.slice(1).filter((p) => typeof p !== "string") : []; };
