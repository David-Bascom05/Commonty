// The groups of a view: its rows by what a column holds, and what a row gets when it
// is put into one. A row with several values stands in the group of each
"use strict";

import { lastOf } from "./when.js";
import { isStatus, isWriter, kindOf, STAGES, stageOf } from "./grid.js";

export const DAY = 86_400_000;
export const BY = [["day", "Day"], ["week", "Week"], ["month", "Month"], ["year", "Year"]];
const NOT = ["files", "unknown", "id", "button"];
export const canGroup = (col) => col.id !== "name" && !NOT.includes(kindOf(col));

// the first day of the week, month or year a day is in; first: 1 where weeks begin on Monday
export function startOf(ms, by, first = 1) {
  const d = new Date(ms), y = d.getUTCFullYear(), m = d.getUTCMonth();
  if (by === "year") return Date.UTC(y, 0, 1);
  if (by === "month") return Date.UTC(y, m, 1);
  const day = Date.UTC(y, m, d.getUTCDate());
  return by === "week" ? day - ((d.getUTCDay() - first + 7) % 7) * DAY : day;
}
const said = (ms, by) => {
  const how = { day: { day: "numeric", month: "short", year: "numeric" }, month: { month: "long", year: "numeric" }, year: { year: "numeric" } };
  return by === "week" ? `Week of ${said(ms, "day")}` : new Date(ms).toLocaleDateString(undefined, { ...how[by], timeZone: "UTC" });
};

// [{ key, name, value, rows }]: `key` is the group's name for good (what a view keeps), "" where
// a row has nothing; `value` what a cell of it holds. view: its `by`, `lanes` (their order), `shut`
// (the ones left out) and `noempty`; options: the rows a column points at
export function groupsOf(rows, col, view, options = {}) {
  const kind = kindOf(col), by = BY.some(([k]) => k === view.by) ? view.by : "month", all = new Map();
  const add = (key, name, value) => { if (!all.has(key)) all.set(key, { key, name, value, rows: [] }); return all.get(key); };
  if (kind === "checkbox") { add("1", `✓ ${col.name}`, true); add("", `Not ${col.name}`, null); }
  // a status by its three: a row put into one gets the first option of it
  const stages = isStatus(col) && view.by === "stage";
  if (stages) for (const [k, name] of STAGES) { const o = (col.options ?? []).find((x) => stageOf(col, x) === k); if (o !== undefined) Object.assign(add(k, name, o), { stage: true }); }
  else if (["select", "choices"].includes(kind)) for (const o of col.options ?? []) add(o, o, o);
  if (kind === "relation") for (const o of options[col.id] ?? []) add(o.id, o.name || "Untitled", o.id);
  const none = () => add("", `No ${col.name}`, null);
  for (const r of rows) {
    const v = r.cells[col.id];
    const on = [];
    if (kind === "checkbox") on.push(all.get(v === true ? "1" : ""));
    else if (kind === "people" || isWriter(col)) for (const p of Array.isArray(v) ? v : []) on.push(add(p.id ?? String(p), p.name ?? String(p), p));
    else if (kind === "relation") for (const id of v ?? []) { if (all.has(id)) on.push(all.get(id)); }
    else if (stages) { if (v) { const k = stageOf(col, v); on.push(Object.assign(add(k, STAGES.find(([x]) => x === k)[1], all.get(k)?.value ?? v), { stage: true })); } }
    else if (v?.date != null) { const at = startOf(v.date, by, view.week ?? 1); on.push(add(String(at), said(at, by), { date: at })); }
    else for (const x of [v].flat()) if (x != null && x !== "" && typeof x !== "object") on.push(add(String(x), typeof x === "boolean" ? (x ? "Yes" : "No") : String(x), x));
    for (const g of on.length ? new Set(on) : [none()]) g.rows.push(r);
  }
  // what a person can drop a row into is there, and rows without a value come last
  if (["select", "choices"].includes(kind)) none();
  const place = new Map((view.lanes ?? []).map((k, i) => [k, i]));
  const found = [...all.values()], fixed = ["select", "choices", "checkbox", "relation"].includes(kind);
  const natural = fixed ? found : found.sort((a, b) => {
    const [x, y] = [a.value?.date ?? a.value, b.value?.date ?? b.value];
    return typeof x === "number" && typeof y === "number" ? x - y : a.name.localeCompare(b.name);
  });
  const list = [...natural.filter((g) => g.key !== "" || kind === "checkbox"), ...natural.filter((g) => g.key === "" && kind !== "checkbox")];
  const order = list.map((g, i) => [g, place.get(g.key) ?? place.size + i]).sort((a, b) => a[1] - b[1]).map(([g]) => g);
  const shut = new Set(view.shut ?? []);
  return { shown: order.filter((g) => !shut.has(g.key) && !(view.noempty && !g.rows.length)), shut: order.filter((g) => shut.has(g.key)), all: order };
}

// whether a row can be put into a group of this column
export const canPut = (col) => ["select", "choices", "checkbox", "people", "relation", "text", "url", "email", "phone", "number"].includes(kindOf(col));
// what the cell is once a row goes from one group to another; from: null for a new row
export function putInto(col, cell, from, to) {
  if (!["choices", "people", "relation"].includes(kindOf(col))) return to.value;
  const idOf = (x) => x?.id ?? x, had = (Array.isArray(cell) ? cell : []).filter((x) => String(idOf(x)) !== from?.key && String(idOf(x)) !== to.key);
  const now = to.key === "" ? had : [...had, to.value];
  return now.length ? now : null;
}

// the days of a calendar: whole weeks. at: a day in it, "2026-12-26"; span: "month" or "week"
export function daysOf(at, span, first = 1) {
  const day = Date.parse(at), from = startOf(span === "week" ? day : startOf(day, "month"), "week", first);
  if (span === "week") return Array.from({ length: 7 }, (_, i) => from + i * DAY);
  const d = new Date(day), last = Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 0), n = Math.ceil((last - from + DAY) / DAY / 7) * 7;
  return Array.from({ length: n }, (_, i) => from + i * DAY);
}
export function stepped(at, span, n) {
  const d = new Date(Date.parse(at));
  return new Date(span === "week" ? d.getTime() + n * 7 * DAY : Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + n, 1)).toISOString().slice(0, 10);
}
// when a row is: its first and last day by the two columns; null without a day
export function spanOf(r, from, until) {
  const a = r.cells[from]?.date, b = (until ? r.cells[until]?.date : null) ?? lastOf(r.cells[from]);
  if (a == null && b == null) return null;
  return { a: Math.min(a ?? b, b ?? a), b: Math.max(a ?? b, b ?? a) };
}
// Rows over several days of one week, each on a line of its own through all of them:
// for every day the rows on its lines, null where a line is empty there
export function linesOf(rows, days) {
  const lines = [];
  for (const x of [...rows].sort((p, q) => p.a - q.a || (q.b - q.a) - (p.b - p.a))) {
    const line = lines.find((l) => l.every((y) => y.b < x.a || y.a > x.b));
    if (line) line.push(x); else lines.push([x]);
  }
  return days.map((d) => {
    const on = lines.map((l) => l.find((x) => x.a <= d && x.b >= d) ?? null);
    while (on.length && !on.at(-1)) on.pop();
    return on;
  });
}

// the timeline: how wide a day is, and where a line is drawn with its words
export const SCALES = [["week", "Weeks", 48], ["month", "Months", 24], ["quarter", "Quarters", 8], ["year", "Years", 3]];
export function marksOf(lo, days, scale) {
  const out = [], word = (t, o) => t.toLocaleDateString(undefined, { ...o, timeZone: "UTC" });
  for (let i = 0; i < days; i += 1) {
    const t = new Date(lo + i * DAY), first = t.getUTCDate() === 1, month = t.getUTCMonth();
    if (scale === "week" ? t.getUTCDay() === 1 : scale === "month" ? first || t.getUTCDate() === 15 : scale === "quarter" ? first : first && month % 3 === 0) {
      out.push({ i, text: scale === "week" || (scale === "month" && !first) ? word(t, { day: "numeric", month: "short" }) : word(t, scale === "year" ? { month: "short", year: "numeric" } : { month: "short", ...(month === 0 || scale === "month" ? { year: "numeric" } : {}) }) });
    }
  }
  if (!out.length || out[0].i * SCALES.find(([k]) => k === scale)[2] > 90) out.unshift({ i: 0, text: word(new Date(lo), { month: "short", year: "numeric" }) });
  return out;
}
