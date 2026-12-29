// How deep a page's lines stand. The lines are one list, each with a `depth`,
// so a version that knows none shows them all, one under the other
"use strict";

export const DEEPEST = 8;

// each line's depth as it is shown: at most one more than the line before it
export function depths(blocks) {
  let last = -1;
  return blocks.map((b) => (last = Math.min(b.depth ?? 0, last + 1, DEEPEST)));
}

// the place behind the last line that stands inside line `i`
export function behind(d, i) {
  let j = i + 1;
  while (j < d.length && d[j] > d[i]) j++;
  return j;
}

// a toggle folds what stands inside it; a heading what stands below it, up to the
// next one as big or bigger
const size = (b) => Number(/^h(\d)$/.exec(b.type)?.[1] ?? 0);
export const folds = (b) => b.type === "toggle" || size(b) > 0;

// Columns side by side: neighbours that say which one they stand in (`column`, from 1),
// each with what stands inside it. A smaller number begins others. A line between two
// that says none (an app that knows no columns put it there) is in the one before it.
// Gives each group's place and its columns: [{ from, to, cols: [{ n, from, to }] }]
export const MOST = 4;
const says = (b) => (Number.isInteger(b.column) && b.column >= 1 && b.column <= MOST ? b.column : 0);
export function columns(blocks, d = depths(blocks)) {
  if (d.columns) return d.columns;
  const all = [];
  if (blocks.some(says)) {
    let cols = null;
    for (let i = 0, end; i < blocks.length; i = end) {
      end = behind(d, i);
      const n = says(blocks[i]), last = cols?.at(-1);
      if (!n) continue;
      if (!last || n < last.n) all.push(cols = [{ n, from: i, to: end }]);
      else if (n === last.n) last.to = end;
      else { last.to = i; cols.push({ n, from: i, to: end }); }
    }
  }
  return d.columns = all.filter((c) => c.length > 1).map((c) => ({ from: c[0].from, to: c.at(-1).to, cols: c }));
}
// How wide a group's columns are, each as a part of 100: what its first line that says so
// says (`colwidth`), and an even part where none does. Null where all are even
const wide = (b) => (Number.isInteger(b.colwidth) && b.colwidth >= 5 && b.colwidth <= 95 ? b.colwidth : 0);
export function widths(blocks, g, d = depths(blocks)) {
  const said = g.cols.map((c) => { for (let i = c.from; i < c.to; i++) if (!d[i] && wide(blocks[i])) return wide(blocks[i]); return 0; });
  return said.some(Boolean) ? whole100(said.map((w) => w || 100 / said.length)) : null;
}
// whole numbers that are 100 together, none too narrow to write in
export function whole100(list) {
  const all = list.reduce((a, b) => a + b, 0), out = list.map((w) => Math.max(LEAST, Math.round((w * 100) / all)));
  out[out.indexOf(Math.max(...out))] += 100 - out.reduce((a, b) => a + b, 0);
  return out;
}
export const LEAST = 10;
// the edge behind column `k` drawn by `by` of those hundred
export function drawn(list, k, by) {
  const out = [...list], to = Math.max(LEAST - out[k], Math.min(out[k + 1] - LEAST, by));
  out[k] += to;
  out[k + 1] -= to;
  return out;
}
// the column line `i` is in, with its group (`of`), or null
export function columnAt(blocks, i, d = depths(blocks)) {
  const of = columns(blocks, d).find((g) => i >= g.from && i < g.to);
  return of ? { ...of.cols.find((c) => i < c.to), of } : null;
}
// whether a column begins or ends between line `i` and the one before it
export function border(blocks, i, d = depths(blocks)) {
  return i > 0 && i < blocks.length && columns(blocks, d).some((g) => g.to === i || g.cols.some((c) => c.from === i));
}

// the place behind the last line that line `i` hides when it is shut: a heading in a
// column hides nothing outside it, and one above columns hides them whole
export function under(blocks, i, d = depths(blocks)) {
  const n = size(blocks[i]);
  if (!n) return behind(d, i);
  const all = columns(blocks, d), end = columnAt(blocks, i, d)?.to ?? d.length;
  let j = i + 1;
  while (j < end) {
    const g = all.find((g) => g.from === j);
    if (!g && !(d[j] > d[i] || (d[j] === d[i] && !(size(blocks[j]) && size(blocks[j]) <= n)))) break;
    j = g?.to ?? j + 1;
  }
  return Math.min(j, end);
}
// what goes along with line `i`: what stands inside it, and below a heading what it hides
export const along = (blocks, i, shut, d = depths(blocks)) => (shut?.has(blocks[i].id) && folds(blocks[i]) ? under(blocks, i, d) : behind(d, i));

// the places out of sight: under a toggle or heading whose id is in `shut`
export function folded(blocks, shut, d = depths(blocks)) {
  const out = new Set();
  for (let i = 0; i < blocks.length; i++) {
    if (!folds(blocks[i]) || !shut.has(blocks[i].id)) continue;
    const end = under(blocks, i, d);
    for (let j = i + 1; j < end; j++) out.add(j);
    i = end - 1;
  }
  return out;
}

// the toggles and headings that can hide line `i`, the nearest first
export function over(blocks, i, d = depths(blocks)) {
  const out = [];
  for (let j = i - 1; j >= 0; j--) if (folds(blocks[j]) && under(blocks, j, d) > i) out.push(blocks[j]);
  return out;
}

// line `i`, with what stands inside it, one step in (1) or out (-1): the new
// depths by place, or null where it cannot go
export function shifted(blocks, i, by) {
  const d = depths(blocks), end = behind(d, i);
  if (by < 0 ? !d[i] : !i || border(blocks, i, d) || d[i] > d[i - 1] || Math.max(...d.slice(i, end)) >= DEEPEST) return null;
  return d.slice(i, end).map((n, k) => [i + k, n + by]);
}

// line `i`, with what goes along, before the line at `gap` and `depth`
// deep: the new list, where it stands in it (`at`) and the depths of what
// moved; null where nothing changes or it cannot go. `turns`: it goes to another column
export function moved(blocks, i, gap, depth, shut, turns = false) {
  const d = depths(blocks), end = along(blocks, i, shut, d), by = depth - d[i];
  if ((gap > i && gap < end) || ((gap === i || gap === end) && !by && !turns) || Math.max(...d.slice(i, end)) + by > DEEPEST) return null;
  const rest = [...blocks.slice(0, i), ...blocks.slice(end)], at = gap > i ? gap - (end - i) : gap;
  return { list: [...rest.slice(0, at), ...blocks.slice(i, end), ...rest.slice(at)], at, depths: d.slice(i, end).map((n) => n + by) };
}

// where line `i` goes one place up (-1) or down (1): the gap, the depth and the column
// there (its number, or null); what is shut is passed as a whole. Into a column, out of
// it and to the next one is a place of its own
export function beside(blocks, i, to, shut = new Set()) {
  const d = depths(blocks), at = columnAt(blocks, i, d), column = at?.n ?? null;
  const end = along(blocks, i, shut, d);
  if (!d[i] && (to < 0 ? border(blocks, i, d) || (at && !i) : border(blocks, end, d) || (at && end === d.length))) {
    const next = columnAt(blocks, to < 0 ? i - 1 : end, d);
    return { gap: i, depth: 0, column: next && (!at || next.of === at.of) ? next.n : null };
  }
  if (to < 0) {
    const gone = folded(blocks, shut, d);
    let j = i - 1;
    while (j >= 0 && (d[j] > d[i] || gone.has(j))) j--;
    return j < 0 ? null : { gap: j, depth: d[j], column };
  }
  return end === d.length ? null : { gap: along(blocks, end, shut, d), depth: d[end], column };
}

// what stands before each line of a numbered list; 0 for other lines
export function numbers(blocks, d = depths(blocks)) {
  const at = [];
  return blocks.map((b, i) => {
    if (border(blocks, i, d)) at.length = 0;
    at.length = d[i] + 1;
    at[d[i]] = b.type === "number" ? (at[d[i]] ?? 0) + 1 : 0;
    return at[d[i]];
  });
}

// the callout a line stands in, the nearest: { tone, steps } to its edge, `last` where the box
// ends; and `opens` on a callout with lines inside. (`gone`: lines out of sight)
export function boxes(blocks, gone = new Set(), d = depths(blocks)) {
  const out = new Map();
  blocks.forEach((b, i) => {
    if (b.type !== "callout" || gone.has(i)) return;
    let last = -1;
    for (let j = i + 1, end = behind(d, i); j < end; j++) if (!gone.has(j)) { out.set(j, { ...out.get(j), tone: b.tone || "grey", steps: d[j] - d[i], last: false }); last = j; }
    if (last < 0) return;
    out.set(i, { ...out.get(i), opens: true });
    out.get(last).last = true;
  });
  return out;
}
// (one inside another has its own colour)
export function boxed(row, b, x) {
  row.classList.toggle("opens", Boolean(x?.opens));
  const on = Boolean(x?.steps) && b.type !== "callout";
  row.classList.toggle("boxed", on);
  row.classList.toggle("closes", on && x.last);
  if (b.type === "callout") return;
  for (const c of [...row.classList]) if (c.startsWith("bg-")) row.classList.remove(c);
  if (on) { row.classList.add(`bg-${x.tone}`); row.style.setProperty("--steps", x.steps); }
}
