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

// Reads of pages, one at a time over all pages: each begins once the one before
// it is drawn or dropped. So each names the drawing the window shows, and the
// app never lets go of that one for a read asked for earlier
export function turns() {
  let last = Promise.resolve(), waits = null, life = 0;
  const next = (f) => {
    const mine = life;
    const r = last.then(() => (mine === life ? f() : undefined));
    last = r.catch(() => {});
    return r;
  };
  return {
    next,
    // however often it is asked for meanwhile, it is done once after this
    again: (f) => waits ??= next(() => { waits = null; return f(); }),
    // at a lock: what was asked for before it is over
    forget() { life++; waits = null; last = Promise.resolve(); },
  };
}

// kept by the text around it. What comes in right at the cursor lands behind
// it; at the edge of a selection it stays outside
export function moved({ start, end }, was, now) {
  const { from, to, by } = change(was, now);
  const at = (p, edge) => (p < from || (p === from && !(edge && from === to)) ? p : p >= to ? p + by : to + by);
  return { start: at(start, start !== end), end: at(end, false) };
}

// the marked runs of a text on both sides of `at`
export function parted(spans, at) {
  if (!spans) return [undefined, undefined];
  const left = [], right = [];
  let from = 0;
  for (const s of spans) {
    const cut = Math.max(0, Math.min(s.text.length, at - from));
    if (cut) left.push({ ...s, text: s.text.slice(0, cut) });
    if (cut < s.text.length) right.push({ ...s, text: s.text.slice(cut) });
    from += s.text.length;
  }
  return [left, right];
}
