// The parts a print goes to the printer in: the window holds every page of one
// as an open picture, so a part has only so many of them.
"use strict";

const PAGES = 200;           // in a part, an even number: both sides of a sheet stay together
const LEAST = 150 / 72;      // pixels to a point, however many pages
const SHARP = 200 / 72;      // and for few
const EASY = 100e6;          // pixels of a part that few pages may fill
const MOST = 440e6;          // and that none goes beyond, but with two pages

// of the pages from `a` up to `b`: [[from, up to]]
export function parts(sizes, a, b) {
  const all = [];
  let from = a, held = 0;
  for (let i = a; i < b; i += 2) {
    const two = sizes.slice(i, Math.min(b, i + 2)).reduce((sum, s) => sum + s.w * s.h, 0) * LEAST * LEAST;
    if (i > from && (i - from >= PAGES || held + two > MOST)) { all.push([from, i]); from = i; held = 0; }
    held += two;
  }
  if (b > from) all.push([from, b]);
  return all;
}

// pixels to a point for these pages. Two pages can be too large for even the least
export function scale(pages) {
  const area = pages.reduce((sum, s) => sum + s.w * s.h, 0);
  return Math.min(SHARP, Math.max(LEAST, Math.sqrt(EASY / area)), Math.sqrt(MOST / area));
}
