// What a picture says of itself before it is decoded: its kind and its size. A
// small file can unpack to a picture larger than the memory there is, so its
// size is read here first, from the file's own first bytes.
"use strict";

import { Bad } from "./bytes.js";

export const MOST_PIXELS = 64 << 20; // of all the pictures of one file, or change
const DAMAGED = "This picture is damaged.";
const word = (b, at, s) => { for (let i = 0; i < s.length; i++) if (b[at + i] !== s.charCodeAt(i)) return false; return true; };

function jpeg(b, d) {
  for (let i = 2; i + 9 < b.length;) {
    if (b[i] !== 0xff) { i++; continue; }
    const m = b[i + 1];
    if (m === 0xff) { i++; continue; }
    if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return [d.getUint16(i + 7), d.getUint16(i + 5)];
    i += m === 1 || (m >= 0xd0 && m <= 0xd8) ? 2 : 2 + Math.max(2, d.getUint16(i + 2));
  }
  return null;
}
function webp(b, d) {
  if (word(b, 12, "VP8X")) return [1 + b[24] + (b[25] << 8) + (b[26] << 16), 1 + b[27] + (b[28] << 8) + (b[29] << 16)];
  if (word(b, 12, "VP8L")) { const v = d.getUint32(21, true); return [(v & 0x3fff) + 1, ((v >>> 14) & 0x3fff) + 1]; }
  if (word(b, 12, "VP8 ")) return [d.getUint16(26, true) & 0x3fff, d.getUint16(28, true) & 0x3fff];
  return null;
}
// the largest any of its pictures says it is: which one is shown is the browser's choice
function avif(b, d) {
  let most = null;
  for (let i = 4; i + 16 <= Math.min(b.length, 1 << 20); i++) {
    if (b[i] !== 105 || !word(b, i, "ispe")) continue;
    const w = d.getUint32(i + 8), h = d.getUint32(i + 12);
    if (!most || w * h > most[0] * most[1]) most = [w, h];
  }
  return most;
}
function ico(b, d) {
  let most = null;
  for (let i = 0, n = d.getUint16(4, true); i < n && 22 + i * 16 <= b.length; i++) {
    const e = 6 + i * 16, at = d.getUint32(e + 12, true);
    let [w, h] = [b[e] || 256, b[e + 1] || 256];
    // one of its pictures may be a whole PNG, or say another size itself
    if (at + 24 <= b.length) {
      if (b[at] === 0x89 && word(b, at + 1, "PNG")) [w, h] = [d.getUint32(at + 16), d.getUint32(at + 20)];
      else [w, h] = [Math.max(w, Math.abs(d.getInt32(at + 4, true))), Math.max(h, Math.abs(d.getInt32(at + 8, true)) / 2)];
    }
    if (!most || w * h > most[0] * most[1]) most = [w, h];
  }
  return most;
}

const KINDS = [
  ["image/png", (b) => b[0] === 0x89 && word(b, 1, "PNG"), (b, d) => [d.getUint32(16), d.getUint32(20)]],
  ["image/jpeg", (b) => b[0] === 0xff && b[1] === 0xd8, jpeg],
  ["image/gif", (b) => word(b, 0, "GIF8"), (b, d) => [d.getUint16(6, true), d.getUint16(8, true)]],
  ["image/webp", (b) => word(b, 0, "RIFF") && word(b, 8, "WEBP"), webp],
  ["image/bmp", (b) => word(b, 0, "BM"), (b, d) => (d.getUint32(14, true) === 12 ? [d.getUint16(18, true), d.getUint16(20, true)] : [Math.abs(d.getInt32(18, true)), Math.abs(d.getInt32(22, true))])],
  ["image/avif", (b) => word(b, 4, "ftyp"), avif],
  ["image/x-icon", (b) => b[0] === 0 && b[1] === 0 && b[2] === 1 && b[3] === 0, ico],
];

// { type, w, h }, by what the file is and not by its name
export function pictureOf(b) {
  const d = new DataView(b.buffer, b.byteOffset, b.byteLength), kind = b.length >= 12 && KINDS.find(([, is]) => is(b));
  if (!kind) throw new Bad("This isn't a kind of picture that can be shown here.");
  let size = null;
  try { size = kind[2](b, d); } catch (e) { if (!(e instanceof RangeError)) throw e; }
  if (!size || !(size[0] > 0) || !(size[1] > 0)) throw new Bad(DAMAGED);
  return { type: kind[0], w: size[0], h: size[1] };
}
