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

// the place behind the last line that line `i` hides when it is shut
export function under(blocks, i, d = depths(blocks)) {
  const n = size(blocks[i]);
  if (!n) return behind(d, i);
  let j = i + 1;
  while (j < d.length && (d[j] > d[i] || (d[j] === d[i] && !(size(blocks[j]) && size(blocks[j]) <= n)))) j++;
  return j;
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
  if (by < 0 ? !d[i] : !i || d[i] > d[i - 1] || Math.max(...d.slice(i, end)) >= DEEPEST) return null;
  return d.slice(i, end).map((n, k) => [i + k, n + by]);
}

// line `i`, with what goes along, before the line at `gap` and `depth`
// deep: the new list, where it stands in it (`at`) and the depths of what
// moved; null where nothing changes or it cannot go
export function moved(blocks, i, gap, depth, shut) {
  const d = depths(blocks), end = along(blocks, i, shut, d), by = depth - d[i];
  if ((gap > i && gap < end) || ((gap === i || gap === end) && !by) || Math.max(...d.slice(i, end)) + by > DEEPEST) return null;
  const rest = [...blocks.slice(0, i), ...blocks.slice(end)], at = gap > i ? gap - (end - i) : gap;
  return { list: [...rest.slice(0, at), ...blocks.slice(i, end), ...rest.slice(at)], at, depths: d.slice(i, end).map((n) => n + by) };
}

// where line `i` goes one place up (-1) or down (1): the gap and the depth there;
// what is shut is passed as a whole
export function beside(blocks, i, to, shut = new Set()) {
  const d = depths(blocks);
  if (to < 0) {
    const gone = folded(blocks, shut, d);
    let j = i - 1;
    while (j >= 0 && (d[j] > d[i] || gone.has(j))) j--;
    return j < 0 ? null : { gap: j, depth: d[j] };
  }
  const k = along(blocks, i, shut, d);
  return k === d.length ? null : { gap: along(blocks, k, shut, d), depth: d[k] };
}

// what stands before each line of a numbered list; 0 for other lines
export function numbers(blocks, d = depths(blocks)) {
  const at = [];
  return blocks.map((b, i) => {
    at.length = d[i] + 1;
    at[d[i]] = b.type === "number" ? (at[d[i]] ?? 0) + 1 : 0;
    return at[d[i]];
  });
}
