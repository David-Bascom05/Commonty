// A page's words as places, [[left, top, right, bottom, run]]: what a click
// or the arrow keys mean by them (marks.js, redact.js).
"use strict";

// the word nearest a place; a line counts for more than how far along it
export function nearest(list, x, y) {
  let best = -1, least = Infinity;
  list.forEach(([l, t, r, b], i) => {
    const away = Math.max(l - x, 0, x - r) + 4 * Math.max(t - y, 0, y - b);
    if (away < least) { least = away; best = i; }
  });
  return { at: best, away: least };
}

// words `a` to `b`, those of one line in one box
export function boxed(list, a, b) {
  const out = [];
  let run = null;
  for (const [l, t, r, bottom, of] of list.slice(Math.min(a, b), Math.max(a, b) + 1)) {
    const last = out.at(-1);
    if (of === run) { last[0] = Math.min(last[0], l); last[1] = Math.min(last[1], t); last[2] = Math.max(last[2], r); last[3] = Math.max(last[3], bottom); } else out.push([l, t, r, bottom]);
    run = of;
  }
  return out;
}
