// A selection on the photo (docs/design/photos.md, Selecting): the mask as the
// device sends it, its cover read and drawn where the photo stands. Every tab
// that selects draws it by these.
"use strict";

import { fromSource, toSource } from "./frame.js";

// the cover, 0 to 255, row by row: each row sent as what changed from the one
// above, deflated (photos-select, mask.rs)
export async function unpacked({ w, h, cover }) {
  const packed = Uint8Array.from(atob(cover), (c) => c.charCodeAt(0));
  const rows = new Uint8Array(await new Response(new Blob([packed]).stream().pipeThrough(new DecompressionStream("deflate"))).arrayBuffer());
  if (rows.length !== w * h) throw new Error("a mask of another size");
  for (let i = w; i < rows.length; i++) rows[i] += rows[i - w];
  return rows;
}

// its tint, and its edge drawn whole: amber, seen on a photo of any colour by
// the dark line beside it
export function tinted({ w, h }, cover, edged = true) {
  const px = new Uint8ClampedArray(w * h * 4), on = (x, y) => x >= 0 && y >= 0 && x < w && y < h && cover[y * w + x] >= 128;
  const wide = Math.max(1, Math.round(Math.max(w, h) / 800));
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = y * w + x, v = cover[i];
      if (!v) continue;
      const near = (r) => !(on(x - r, y) && on(x + r, y) && on(x, y - r) && on(x, y + r));
      const edge = edged && v >= 128 && near(wide), dark = edged && v >= 128 && !edge && near(wide * 2);
      px.set(edge ? [255, 190, 60, 255] : dark ? [10, 25, 45, 170] : [255, 190, 60, v * 0.35], i * 4);
    }
  }
  return px;
}

// what the original's own picture, one wide and one high, is put through to
// stand in `b`, as the edit `r` leaves it: a canvas's six numbers
export function onto(b, src, r) {
  const at = (x, y) => { const p = fromSource({ x, y }, src, r); return [b.x + p.x * b.w, b.y + p.y * b.h]; };
  const [o, x, y] = [at(0, 0), at(1, 0), at(0, 1)];
  return [x[0] - o[0], x[1] - o[1], y[0] - o[0], y[1] - o[1], o[0], o[1]];
}

// a place in the edited picture, to its place in the original, kept in it
export function inPhoto(p, src, r) {
  const unit = (v) => Math.min(1, Math.max(0, v)), s = toSource(p, src, r);
  return { x: unit(s.x), y: unit(s.y) };
}

// `a` and `b`'s box, whichever way it was drawn
export const boxOf = (a, b) => ({ x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) });
