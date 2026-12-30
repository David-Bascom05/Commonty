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

// A PDF split into several: [{ from, to, called }], `to` the page after the last: a part for each line at the top of the list
export function byHeadings(headings, count) {
  const cuts = [{ from: 0 }];
  for (const h of headings.filter((h) => h.depth === 0 && h.page !== undefined).sort((a, b) => a.page - b.page)) {
    const last = cuts.at(-1);
    if (h.page > last.from) cuts.push({ from: h.page, called: h.title });
    else last.called ??= h.title;
  }
  return cuts.map((c, i) => ({ ...c, to: cuts[i + 1]?.from ?? count }));
}

export function byPages(each, count) {
  return Array.from({ length: Math.ceil(count / each) }, (_, i) => ({ from: i * each, to: Math.min(count, (i + 1) * each) }));
}

// Where a link goes, as the person wrote it: an address of the web or of mail as a PDF holds it, or null.
// Without https:// or mailto: it is one still, and it is plain ASCII then
export function addressOf(text) {
  const said = text.trim();
  if (!said || /\s/.test(said)) return null;
  const mail = said.match(/^(?:mailto:)?([^@:/?]+@[^@:/?]+)$/i);
  if (mail) { const to = `mailto:${mail[1]}`; return /^[\x21-\x7e]+$/.test(to) ? to : null; }
  const named = said.match(/^([a-z][a-z0-9+.-]*):(?!\d+(?:[/?#]|$))/i)?.[1].toLowerCase();
  if (named && named !== "https" && named !== "http") return null;
  try {
    const to = new URL(named ? said : `https://${said}`);
    // one word is no address somebody can go to
    if (!to.hostname.includes(".") && to.hostname !== "localhost" && !to.hostname.startsWith("[")) return null;
    return to.href.length <= 2048 ? to.href : null;
  } catch { return null; }
}

const apart = ([ax, ay], [bx, by]) => Math.hypot(bx - ax, by - ay);
const turns = ([ax, ay], [bx, by], [cx, cy]) => Math.sign((bx - ax) * (cy - ay) - (by - ay) * (cx - ax));

/** How long the line through `points` is, back to its first where `round`, in points. */
export const along = (points, round = false) => points.reduce((sum, p, i) => sum + (i ? apart(points[i - 1], p) : round ? apart(points.at(-1), p) : 0), 0);

/** The area `points` go around, in points; null: the line crosses itself, and there is no one area. */
export function around(points) {
  const n = points.length, side = (i) => [points[i], points[(i + 1) % n]];
  for (let i = 0; i < n; i++) {
    for (let j = i + 2; j < n; j++) {
      if (i === 0 && j === n - 1) continue;
      const [a, b] = side(i), [c, d] = side(j);
      if (turns(a, b, c) * turns(a, b, d) < 0 && turns(c, d, a) * turns(c, d, b) < 0) return null;
    }
  }
  return Math.abs(points.reduce((sum, [x, y], i) => { const [u, v] = points[(i + 1) % n]; return sum + x * v - u * y; }, 0)) / 2;
}

/** A number as the person writes it, above 0; null: it is none, or could be read in two ways ("1,000"). */
export function number(text) {
  const is = text.trim();
  if (!/^\d+([.,]\d+)?$/.test(is) || /,\d{3}$/.test(is)) return null;
  const n = Number(is.replace(",", "."));
  return n > 0 && n < 1e9 ? n : null;
}
