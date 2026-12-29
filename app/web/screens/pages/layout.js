// How a view lays its table out: which columns, in which order and how wide,
// and what is worked out under them. All of it is a part of the view
"use strict";

import { kindOf } from "./grid.js";

export const NARROW = 60, WIDE = 1200;

// every column as the view orders them: the name first, those it says nothing of behind
export function ordered(columns, view) {
  const at = new Map((view.order ?? []).map((id, i) => [id, i]));
  const place = (c) => (c.id === "name" ? -1 : at.get(c.id) ?? at.size);
  return columns.map((c, i) => [c, i]).sort(([a, i], [b, j]) => place(a) - place(b) || i - j).map(([c]) => c);
}
export const hidden = (c, view) => c.id !== "name" && view.hide?.[c.id] === true;
// those it shows
export const laid = (columns, view) => ordered(columns, view).filter((c) => !hidden(c, view));

// the order once `id` stands where `to` does now; null where that is no other place
export function placed(columns, view, id, to) {
  const all = ordered(columns, view).map((c) => c.id), from = all.indexOf(id), at = all.indexOf(to);
  if (from < 1 || at < 1 || from === at) return null;
  all.splice(at, 0, ...all.splice(from, 1));
  return all.slice(1);
}
// the order with `id`, a new one, right or left of `to`
export function besideOf(columns, view, id, to, right = true) {
  const all = ordered(columns, view).map((c) => c.id).filter((c) => c !== id), at = all.indexOf(to);
  all.splice(Math.max(1, at + (right ? 1 : 0)), 0, id);
  return all.slice(1);
}
// how many columns stay in sight while the others scroll: the name always, and those up to
// the one the view says, as long as they leave room. `wides`: how wide each is, `room`: what there is
export function heldOf(shown, view, wides, room) {
  const to = shown.findIndex((c) => c.id === view.freeze);
  let n = 1, w = wides[0] ?? 0;
  while (n <= to && w + wides[n] <= room * 0.7) w += wides[n++];
  return n;
}

export const wideOf = (view, id) => { const w = view.wide?.[id]; return Number.isFinite(w) ? Math.round(Math.min(WIDE, Math.max(NARROW, w))) : null; };

// what a view says of its columns, as the parts it is stored in
export function partsOf(view) {
  const out = view.order ? { order: view.order } : {};
  for (const k of ["wide", "hide", "sum", "wrap"]) for (const [id, v] of Object.entries(view[k] ?? {})) out[`${k}/${id}`] = v;
  return out;
}

// ---- under a column ----

const ALL = [["rows", "Rows"], ["filled", "Filled"], ["empty", "Empty"], ["unique", "Different values"], ["filled%", "Filled, percent"], ["empty%", "Empty, percent"]];
const NUMBERS = [["sum", "Sum"], ["average", "Average"], ["median", "Median"], ["min", "Smallest"], ["max", "Largest"], ["range", "Range"]];
const SUMS = { number: NUMBERS, formula: NUMBERS, rollup: NUMBERS, date: [["min", "Earliest"], ["max", "Latest"], ["range", "Days between"]], checkbox: [["on", "Ticked"], ["off", "Not ticked"], ["on%", "Ticked, percent"], ["off%", "Not ticked, percent"]] };
const TIMES = { madeat: SUMS.date, changedat: SUMS.date };
Object.assign(SUMS, TIMES);
export const sumsOf = (col) => [...(col.type === "checkbox" ? ALL.slice(0, 1) : ALL), ...(SUMS[kindOf(col)] ?? [])];

const nothing = (v) => v == null || v === "" || (Array.isArray(v) && !v.length);
// { label, value, percent }: a number, a date ({ date }) or null where there is nothing to say;
// null for one that is not known here or not for this kind of column
export function summed(how, col, rows) {
  const label = sumsOf(col).find(([k]) => k === how)?.[1];
  if (!label) return null;
  const cells = rows.map((r) => r.cells[col.id]), day = cells.filter((v) => v?.date != null).map((v) => v.date), n = cells.filter((v) => typeof v === "number" && Number.isFinite(v));
  const least = (l) => l.reduce((a, b) => Math.min(a, b)), most = (l) => l.reduce((a, b) => Math.max(a, b));
  // (0.1 and 0.2 are 0.3)
  const total = () => Number(n.reduce((a, b) => a + b, 0).toPrecision(12));
  const isDay = col.type === "date" || kindOf(col) in TIMES || (!n.length && day.length > 0), of = isDay ? day : n, as = (x) => (isDay ? { date: x } : x);
  const mid = () => { const s = [...n].sort((a, b) => a - b), i = s.length >> 1; return s.length ? Number((s.length % 2 ? s[i] : (s[i - 1] + s[i]) / 2).toPrecision(12)) : null; };
  // a part of all rows, in whole percent; none of none
  const percent = how.endsWith("%"), part = (k) => (rows.length ? Math.round((100 * k) / rows.length) : null);
  const value = {
    rows: () => rows.length, filled: () => cells.filter((v) => !nothing(v)).length, empty: () => cells.filter(nothing).length,
    on: () => cells.filter((v) => v === true).length, off: () => cells.filter((v) => v !== true).length,
    sum: total, average: () => (n.length ? Number((total() / n.length).toPrecision(12)) : null),
    min: () => (of.length ? as(least(of)) : null), max: () => (of.length ? as(most(of)) : null),
    median: mid, range: () => (of.length ? Number(((most(of) - least(of)) / (isDay ? 86400000 : 1)).toPrecision(12)) : null),
    unique: () => new Set(cells.filter((v) => !nothing(v)).flatMap((v) => (Array.isArray(v) ? v : [v])).map((v) => JSON.stringify(v?.id ?? v))).size,
    "filled%": () => part(cells.filter((v) => !nothing(v)).length), "empty%": () => part(cells.filter(nothing).length),
    "on%": () => part(cells.filter((v) => v === true).length), "off%": () => part(cells.filter((v) => v !== true).length),
  }[how]();
  // `own`: in what the column counts, not a number of rows
  return { label: percent ? label.replace(", percent", "") : label, value, percent, own: ["sum", "average", "median", "min", "max", "range"].includes(how) };
}
