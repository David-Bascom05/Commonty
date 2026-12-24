// Where the cursor or a selection stands once text from another device has come
// into the block it is in
"use strict";

const high = (c) => c >= 0xd800 && c < 0xdc00;

// the one stretch in which `now` differs from `was`
export function change(was, now) {
  let from = 0;
  while (from < was.length && from < now.length && was[from] === now[from]) from++;
  if (from > 0 && high(was.charCodeAt(from - 1))) from--;
  let same = 0;
  while (same < was.length - from && same < now.length - from && was.at(-1 - same) === now.at(-1 - same)) same++;
  if (same > 0 && was.length > same && high(was.charCodeAt(was.length - same - 1))) same--;
  return { from, to: was.length - same, by: now.length - was.length };
}

// kept by the text around it. What comes in right at the cursor lands behind
// it; at the edge of a selection it stays outside
export function moved({ start, end }, was, now) {
  const { from, to, by } = change(was, now);
  const at = (p, edge) => (p < from || (p === from && !(edge && from === to)) ? p : p >= to ? p + by : to + by);
  return { start: at(start, start !== end), end: at(end, false) };
}
