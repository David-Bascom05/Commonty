// Where a long list's things are, worked out and never measured: `counts`
// things in each group, `cols` a line, a line `row` high and `gap` apart, each
// group under a heading `head` high. Things are numbered through the groups
"use strict";

export function lay({ counts, cols = 1, row, gap = 0, head = 0 }) {
  const groups = [];
  let y = 0, start = 0;
  for (const n of counts) {
    groups.push({ y, start, n });
    const lines = Math.ceil(n / cols);
    y += head + lines * (row + gap);
    start += n;
  }
  // the last group whose `key` is at most `x`
  const last = (key, x) => {
    let lo = 0, hi = groups.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (groups[mid][key] <= x) lo = mid; else hi = mid - 1; }
    return lo;
  };
  return {
    height: Math.max(0, y - (groups.length ? gap : 0)), total: start, groups,
    // the thing's line and column
    at(i) {
      const g = groups[last("start", i)], k = i - g.start;
      return { y: g.y + head + Math.floor(k / cols) * (row + gap), col: k % cols };
    },
    // the things and the headings between two heights: [from, to) of each
    between(top, end) {
      if (!groups.length || end <= top) return { from: 0, to: 0, gFrom: 0, gTo: 0 };
      const a = last("y", Math.max(0, top)), b = last("y", Math.max(0, end));
      const ga = groups[a], gb = groups[b];
      const line = (g, y0) => Math.floor((y0 - g.y - head) / (row + gap));
      const from = ga.start + Math.min(ga.n, Math.max(0, line(ga, top)) * cols);
      const to = gb.start + Math.min(gb.n, Math.max(0, line(gb, end) + 1) * cols);
      return { from, to: Math.max(from, to), gFrom: a, gTo: b + 1 };
    },
  };
}
