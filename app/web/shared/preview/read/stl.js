// STL, binary and text (as ForgeCAD's kernel/forge-mesh reads it): triangles
// with no units, taken as millimetres as slicers do. A text file's solids are
// parts of their own.
"use strict";

import { Bad, Grow, MOST_PARTS, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS, num, space } from "./bytes.js";

const word = (b, at, w) => { for (let i = 0; i < w.length; i++) if ((b[at + i] | 32) !== w.charCodeAt(i)) return false; return true; };
const plainName = (s) => s.replace(/[\u0000-\u001f\u007f\ufffd]+/g, " ").trim().slice(0, 200);

// { parts: [{ name, soup }] }, soup: nine numbers a triangle
export function stl(b) {
  const view = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const count = b.length >= 84 ? view.getUint32(80, true) : 0;
  // a binary file may open with "solid" too: its length tells
  if (b.length >= 84 && 84 + 50 * count === b.length) return binary(view, count);
  let at = 0;
  while (at < b.length && (space(b[at]) || b[at] === 0xef || b[at] === 0xbb || b[at] === 0xbf)) at++;
  if (word(b, at, "solid")) return text(b, at);
  if (b.length < 84) throw new Bad("This is not an STL file.");
  if (84 + 50 * count > b.length) throw new Bad("This STL file ends before its last triangle.");
  return binary(view, count);
}

function binary(view, count) {
  if (!count) throw new Bad("This STL file holds no triangles.");
  if (count > MOST_TRIANGLES) throw new Bad(TOO_MANY);
  const soup = new Float32Array(count * 9);
  for (let t = 0, o = 0, at = 96; t < count; t++, at += 50) {
    for (let k = 0; k < 36; k += 4) soup[o++] = view.getFloat32(at + k, true);
  }
  return { parts: [{ name: "", soup }] };
}

function text(b, start) {
  const parts = [], end = b.length, utf8 = new TextDecoder();
  let at = start, soup = null, open = false, name = "", total = 0;
  const xyz = [0, 0, 0];
  const close = () => {
    open = false;
    if (!soup) return;
    if (soup.n % 9) throw new Bad("This STL file has a facet without three corners.");
    total += soup.n / 9;
    if (parts.length >= MOST_PARTS) throw new Bad(TOO_MANY_PARTS);
    parts.push({ name, soup: soup.done() });
    soup = null;
  };
  while (at < end) {
    while (at < end && space(b[at])) at++;
    if (at >= end) break;
    if (open && word(b, at, "vertex")) {
      at += 6;
      for (let k = 0; k < 3; k++) {
        while (at < end && space(b[at])) at++;
        xyz[k] = num(b, at, end);
        // "nan" and "inf" are words here: the triangle is left out later
        if (num.end === at) while (at < end && !space(b[at])) at++; else at = num.end;
      }
      soup ??= new Grow(Float32Array, (MOST_TRIANGLES - total) * 9, TOO_MANY);
      soup.push3(xyz[0], xyz[1], xyz[2]);
      continue;
    }
    if (word(b, at, "endsolid")) { close(); while (at < end && b[at] !== 10) at++; continue; }
    if (word(b, at, "solid")) {
      close();
      const from = at + 5;
      while (at < end && b[at] !== 10 && b[at] !== 13) at++;
      name = plainName(utf8.decode(b.subarray(from, Math.min(at, from + 400))));
      open = true;
      continue;
    }
    while (at < end && !space(b[at])) at++;
  }
  close();
  if (!parts.length) throw new Bad("This STL file holds no triangles.");
  return { parts };
}
