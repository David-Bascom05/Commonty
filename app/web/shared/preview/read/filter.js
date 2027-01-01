// Rows filtered by what their cells read as, as Excel's list of a column does
// it: what values there are, and which rows are hidden once some are wanted.
"use strict";

import { Bad } from "./bytes.js";
import { NUMBER, STALE } from "./sheet.js";

const UNKNOWN = "This sheet has a filter of a kind that can't be changed here. Show all rows first.";

// one cell: `text` as it reads, and of a day its year, month, day, hour, minute and second
function read(grid, r, c, from1904) {
  const { kind, value, text, day } = grid.said_at(r, c);
  if (kind === STALE) throw new Bad("Some results in this column are not worked out here, so it can't be filtered.");
  if (kind !== NUMBER || !day) return { text };
  // (Excel counts a 29 February in 1900)
  const d = new Date(Math.round((value - (from1904 ? 24_107 : value < 60 ? 25_568 : 25_569)) * 86_400) * 1000);
  return { text, day: [d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds()] };
}
const has = (rule, { text, day }) => {
  if (!rule) return true;
  if (!rule.texts) throw new Bad(UNKNOWN);
  if (text === "") return rule.blank;
  return rule.texts.has(text.toLowerCase()) || Boolean(day && rule.days.some((d) => d.every((n, i) => !(n >= 0) || n === day[i])));
};
// the filter on this area as it is, by column
const rules = (grid, area) => new Map(grid.filters.find((f) => f.area.join() === area.join())?.columns);

/// Of the column's rows that the others let through each value once, in order: { text, n, on, days }
export function values(grid, area, column, from1904) {
  const all = rules(grid, area), own = all.get(column), out = new Map(), [top, , bottom] = area;
  all.delete(column);
  for (let r = top + 1; r <= bottom; r++) {
    if (![...all].every(([c, rule]) => has(rule, read(grid, r, c, from1904)))) continue;
    const cell = read(grid, r, column, from1904), key = cell.text.toLowerCase();
    let one = out.get(key);
    if (!one) out.set(key, one = { text: cell.text, n: 0, on: false, plain: false, days: new Map(), by: grid.said_at(r, column) });
    one.n++;
    one.on ||= own?.texts || !own ? has(own, cell) : false;
    if (cell.day) one.days.set(cell.day.slice(0, 3).join(), cell.day.slice(0, 3)); else one.plain = true;
  }
  // numbers by size, then words; what is empty last
  const rank = (v) => (v.text === "" ? 2 : v.by.kind === NUMBER ? 0 : 1);
  return [...out.values()].sort((a, b) => rank(a) - rank(b) || (rank(a) === 0 ? a.by.value - b.by.value : a.text.localeCompare(b.text))).map(({ text, n, on, plain, days }) => ({ text, n, on, plain, days: [...days.values()] }));
}

/// What to ask the app for: `wanted` of the values above, null for all; without a column, every column shows all
export function filtered(grid, area, column, wanted, from1904) {
  const all = column === null ? new Map() : rules(grid, area), [top, , bottom] = area, hidden = [];
  let keep = null;
  if (column !== null) all.delete(column);
  if (wanted) {
    keep = { texts: wanted.filter((v) => v.plain && v.text !== "").map((v) => v.text), blank: wanted.some((v) => v.text === ""), days: wanted.flatMap((v) => v.days) };
    all.set(column, { texts: new Set(keep.texts.map((t) => t.toLowerCase())), blank: keep.blank, days: keep.days });
  }
  for (let r = top + 1; all.size && r <= bottom; r++) {
    if ([...all].every(([c, rule]) => has(rule, read(grid, r, c, from1904)))) continue;
    if (hidden.at(-1)?.[1] === r - 1) hidden.at(-1)[1] = r; else hidden.push([r, r]);
  }
  return { area, column, keep, hidden };
}
