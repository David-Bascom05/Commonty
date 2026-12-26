// Every photo of a view in 16 colours (photos-render, glance), all in the
// page: what a tile shows in the frame it comes on screen, until its picture
// is there (photos.md, Browsing).
"use strict";

export const SIDE = 4;
const EACH = 1 + SIDE * SIDE * 3;

// what the device gives (photos_glance.rs, view): the months with their
// counts, then for each photo whether it has one, and its colours
export function read(buffer) {
  const v = new DataView(buffer), months = new Map(), n = v.getUint32(0, true);
  let at = 4 + 8 * n;
  for (let i = 0; i < n; i++) {
    const count = v.getUint32(8 + 8 * i, true);
    months.set(v.getUint32(4 + 8 * i, true), { count, at });
    at += count * EACH;
  }
  const all = new Uint8Array(buffer);
  if (at !== all.length) throw new Error("glances cut short");
  let whole = true;
  for (let i = 4 + 8 * n; whole && i < at; i += EACH) whole = all[i] === 1;
  return { months, all, whole };
}

// whether they are all there, of the library as `summary` has it now
export const complete = (glances, summary) => Boolean(glances?.whole) && summary.length === glances.months.size && summary.every((m) => glances.months.get(m.month)?.count === m.count);

// the colours of a month's photo `i`, red, green, blue and opaque; null where
// there are none, or where the month is not the one they were made of
export function colours(glances, month, count, i) {
  const m = glances?.months.get(month);
  if (!m || m.count !== count || i >= count) return null;
  const at = m.at + i * EACH;
  if (!glances.all[at]) return null;
  const out = new Uint8ClampedArray(SIDE * SIDE * 4).fill(255);
  for (let p = 0; p < SIDE * SIDE; p++) for (let c = 0; c < 3; c++) out[4 * p + c] = glances.all[at + 1 + 3 * p + c];
  return out;
}
