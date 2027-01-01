// The crop's sums (docs/design/photos.md, Editing): a crop is a part of the
// photo as it is turned, { x, y, w, h } in fractions of it, null for all of
// it. `size` is that photo's, in its own pixels.
"use strict";

import { toSource, fromSource, turned } from "./frame.js";

export const whole = { x: 0, y: 0, w: 1, h: 1 };
const LEAST = 16; // a side is never less, in the photo's pixels
const mid = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
// all of the photo is no crop at all
export const tidy = (c) => (c && c.w * c.h < 0.9999 ? c : null);
// the crop of width `w` and height `h` about (cx, cy), kept on the photo
const about = (cx, cy, w, h) => ({ x: mid(cx - w / 2, 0, 1 - w), y: mid(cy - h / 2, 0, 1 - h), w, h });
export const shape = (c, size) => (c.w * size.w) / (c.h * size.h);

// turned a quarter with the photo, clockwise or (`way` -1) back, and mirrored
export const turnedCrop = (c, way) => c && (way > 0 ? { x: 1 - c.y - c.h, y: c.x, w: c.h, h: c.w } : { x: c.y, y: 1 - c.x - c.w, w: c.h, h: c.w });
export const mirrored = (c) => c && { ...c, x: 1 - c.x - c.w };
// straightened or corrected: the same size, its middle on what it was on
export function kept(src, from, to) {
  if (!from.crop) return null;
  const c = from.crop, p = fromSource(toSource({ x: 0.5, y: 0.5 }, src, from), src, { ...to, crop: null });
  return about(p.x, p.y, c.w, c.h);
}

// a side or corner ("n", "se") taken to `p`: the rest stays where it is. With
// `ratio` the shape is kept: a corner's opposite one stays, a side's middle
export function resizedCrop(c, name, p, size, ratio = 0) {
  const [lw, lh] = [Math.min(1, LEAST / size.w), Math.min(1, LEAST / size.h)];
  const has = (s) => name.includes(s);
  if (!ratio) {
    let [l, t, r, b] = [c.x, c.y, c.x + c.w, c.y + c.h];
    if (has("w")) l = mid(p.x, 0, r - lw);
    if (has("e")) r = mid(p.x, l + lw, 1);
    if (has("n")) t = mid(p.y, 0, b - lh);
    if (has("s")) b = mid(p.y, t + lh, 1);
    return { x: l, y: t, w: r - l, h: b - t };
  }
  const by = (ratio * size.h) / size.w; // fractions across to one down
  const across = has("w") ? c.x + c.w - p.x : has("e") ? p.x - c.x : 0, down = has("n") ? c.y + c.h - p.y : has("s") ? p.y - c.y : 0;
  const [cx, cy] = [c.x + c.w / 2, c.y + c.h / 2];
  const roomX = has("w") ? c.x + c.w : has("e") ? 1 - c.x : 2 * Math.min(cx, 1 - cx);
  const roomY = has("n") ? c.y + c.h : has("s") ? 1 - c.y : 2 * Math.min(cy, 1 - cy);
  const most = Math.min(roomX, roomY * by), w = Math.min(most, Math.max(across, down * by, lw, lh * by)), h = w / by;
  return { x: has("w") ? c.x + c.w - w : has("e") ? c.x : cx - w / 2, y: has("n") ? c.y + c.h - h : has("s") ? c.y : cy - h / 2, w, h };
}
// the photo moved under the frame, by fractions of the photo
export const movedCrop = (c, dx, dy) => ({ ...c, x: mid(c.x - dx, 0, 1 - c.w), y: mid(c.y - dy, 0, 1 - c.h) });
// the photo drawn `k` times larger under the frame, `at` (fractions of the
// frame) staying where it is
export function scaledCrop(c, k, at, size) {
  const least = Math.min(1 / c.w, 1 / c.h, Math.max(LEAST / size.w / c.w, LEAST / size.h / c.h));
  const by = mid(1 / k, least, Math.min(1 / c.w, 1 / c.h)), w = c.w * by, h = c.h * by;
  return { x: mid(c.x + at.x * (c.w - w), 0, 1 - w), y: mid(c.y + at.y * (c.h - h), 0, 1 - h), w, h };
}
// of that shape, as large as it was and about its middle, or as fits
export function shaped(c, ratio, size) {
  const by = (ratio * size.h) / size.w, area = c.w * c.h;
  const w = Math.min(Math.sqrt(area * by), 1, by), h = w / by;
  return about(c.x + c.w / 2, c.y + c.h / 2, w, h);
}
// what a press at (x, y) takes hold of, the frame standing in `b`: a corner, a
// side, or "" for the photo. Small frames leave their middle to the photo
export function grabbed(x, y, b, near = 22) {
  const [nx, ny] = [Math.min(near, b.w / 3), Math.min(near, b.h / 3)];
  if (x < b.x - near || y < b.y - near || x > b.x + b.w + near || y > b.y + b.h + near) return "";
  return (y < b.y + ny ? "n" : y > b.y + b.h - ny ? "s" : "") + (x < b.x + nx ? "w" : x > b.x + b.w - nx ? "e" : "");
}
// its size in pixels, as the export makes it (photos-render, edit.rs)
export function pixels(src, r) {
  const t = turned(src, r), c = r.crop ?? whole;
  const one = (at, part, n) => { const from = Math.min(n - 1, Math.max(0, Math.floor(at * n))); return mid(Math.round(part * n), 1, n - from); };
  return { w: one(c.x, c.w, t.w), h: one(c.y, c.h, t.h) };
}
