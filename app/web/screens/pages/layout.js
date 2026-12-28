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

export const wideOf = (view, id) => { const w = view.wide?.[id]; return Number.isFinite(w) ? Math.round(Math.min(WIDE, Math.max(NARROW, w))) : null; };

// what a view says of its columns, as the parts it is stored in
export function partsOf(view) {
  const out = view.order ? { order: view.order } : {};
  for (const k of ["wide", "hide", "sum", "wrap"]) for (const [id, v] of Object.entries(view[k] ?? {})) out[`${k}/${id}`] = v;
  return out;
}

// ---- under a column ----

const ALL = [["rows", "Rows"], ["filled", "Filled"], ["empty", "Empty"]];
const NUMBERS = [["sum", "Sum"], ["average", "Average"], ["min", "Smallest"], ["max", "Largest"]];
const SUMS = { number: NUMBERS, formula: NUMBERS, rollup: NUMBERS, date: [["min", "Earliest"], ["max", "Latest"]], checkbox: [["on", "Ticked"], ["off", "Not ticked"]] };
export const sumsOf = (col) => [...(col.type === "checkbox" ? ALL.slice(0, 1) : ALL), ...(SUMS[kindOf(col)] ?? [])];

const nothing = (v) => v == null || v === "" || (Array.isArray(v) && !v.length);
// { label, value }: a number, a date ({ date }) or null where there is nothing to say;
// null for one that is not known here or not for this kind of column
export function summed(how, col, rows) {
  const label = sumsOf(col).find(([k]) => k === how)?.[1];
  if (!label) return null;
  const cells = rows.map((r) => r.cells[col.id]), day = cells.filter((v) => v?.date != null).map((v) => v.date), n = cells.filter((v) => typeof v === "number" && Number.isFinite(v));
  const least = (l) => l.reduce((a, b) => Math.min(a, b)), most = (l) => l.reduce((a, b) => Math.max(a, b));
  // (0.1 and 0.2 are 0.3)
  const total = () => Number(n.reduce((a, b) => a + b, 0).toPrecision(12));
  const isDay = col.type === "date" || (!n.length && day.length > 0), of = isDay ? day : n, as = (x) => (isDay ? { date: x } : x);
  const value = {
    rows: () => rows.length, filled: () => cells.filter((v) => !nothing(v)).length, empty: () => cells.filter(nothing).length,
    on: () => cells.filter((v) => v === true).length, off: () => cells.filter((v) => v !== true).length,
    sum: total, average: () => (n.length ? Number((total() / n.length).toPrecision(12)) : null),
    min: () => (of.length ? as(least(of)) : null), max: () => (of.length ? as(most(of)) : null),
  }[how]();
  return { label, value };
}
