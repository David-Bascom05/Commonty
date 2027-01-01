// Sums for where collages start (start.js), without the window.
"use strict";

const GOOD = 30; // as many of a large album as still are a picture each

// The photos of a large album to begin with: its favourites, and the rest
// from all through it. What is not among them can be added on the page.
export function some(entries, most = GOOD) {
  const stills = entries.filter((e) => e.media !== 1);
  if (stills.length <= most) return stills.map((e) => e.id);
  const through = (list, n) => (list.length <= n ? list : Array.from({ length: n }, (_, i) => list[Math.floor((i + 0.5) * list.length / n)]));
  const loved = through(stills.filter((e) => e.flags & 1), most);
  const rest = through(stills.filter((e) => !(e.flags & 1)), most - loved.length);
  const taken = new Set([...loved, ...rest]);
  return stills.filter((e) => taken.has(e)).map((e) => e.id);
}

// Of `has`, [{ id, title }], each as often as it was found.
export function said(has) {
  const all = new Map(has.map((c) => [c.id, c.title]));
  return all.size > 1 ? `Still in ${all.size} collages` : all.size ? `Still in the collage ${[...all.values()][0]}` : "";
}

// the templates for a page of `n` photos, those made for so many first. One
// made for far fewer is left out, unless the page has it (`on`)
export function offered(templates, n, on) {
  const fits = (t) => (n >= t.least && n <= t.most ? 0 : 1);
  return templates.filter((t) => n <= 4 * t.most || t.id === on).sort((a, b) => fits(a) - fits(b));
}
