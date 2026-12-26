// What a picture is and how large, by walking the whole of its structure
// before anything decodes it: a small file can unpack to a picture larger than
// the memory there is. Strict: what doesn't fit its format, or could be read
// in two ways, is refused; and what is handed on to be decoded is only the
// part that was walked (of a moving picture, its first).
"use strict";

import { avif } from "./avif.js";
import { Bad } from "./bytes.js";

export const MOST_PIXELS = 64 << 20; // of all the pictures of one file, or change
const MOST_SIDE = 32_767;
const word = (b, at, s) => { for (let i = 0; i < s.length; i++) if (b[at + i] !== s.charCodeAt(i)) return false; return true; };
const unfit = () => { throw new Bad("This picture is damaged, or can't be shown safely."); };
const must = (ok) => { if (!ok) unfit(); };

const KEPT = ["IHDR", "PLTE", "tRNS", "gAMA", "cHRM", "sRGB", "sBIT", "IDAT", "IEND"];
function png(b, d) {
  must(word(b, 1, "PNG\r\n\x1a\n") && d.getUint32(8) === 13 && word(b, 12, "IHDR"));
  const out = [b.subarray(0, 8)];
  let data = false;
  for (let i = 8, n = 0; ; n++) {
    const long = d.getUint32(i), next = i + 12 + long;
    must(next <= b.length && !(n && word(b, i + 4, "IHDR")));
    if (KEPT.some((k) => word(b, i + 4, k))) out.push(b.subarray(i, next));
    if (word(b, i + 4, "IDAT")) data = true;
    if (word(b, i + 4, "IEND")) break;
    i = next;
  }
  must(data);
  return { w: d.getUint32(16), h: d.getUint32(20), out };
}

function jpeg(b, d) {
  let size = null, scans = 0, i = 2;
  for (;;) {
    must(b[i] === 0xff);
    while (b[i + 1] === 0xff) i++;
    const m = b[i + 1];
    if (m === 0xd9) break;
    // no marker without a length between the parts, none that says the height later
    must(m >= 0xc0 && m !== 0xc8 && !(m >= 0xd0 && m <= 0xd8) && m !== 0xdc && m < 0xff);
    const long = d.getUint16(i + 2);
    must(long >= 2 && i + 2 + long <= b.length);
    if (m <= 0xcf && m !== 0xc4 && m !== 0xcc) {
      must(!size && long >= 8);
      size = [d.getUint16(i + 7), d.getUint16(i + 5)];
    }
    i += 2 + long;
    if (m !== 0xda) continue;
    // each scan goes over the whole picture again
    must(size && ++scans <= 40);
    while (i < b.length && !(b[i] === 0xff && b[i + 1] !== 0 && !(b[i + 1] >= 0xd0 && b[i + 1] <= 0xd7))) i++;
    must(i + 1 < b.length);
  }
  must(scans);
  return { w: size[0], h: size[1], out: [b.subarray(0, i + 2)] };
}

function gif(b, d) {
  const w = d.getUint16(6, true), h = d.getUint16(8, true), table = (f) => (f & 0x80 ? 3 << ((f & 7) + 1) : 0);
  let i = 13 + table(b[10]);
  const blocks = () => { while (d.getUint8(i)) { i += 1 + b[i]; } i++; };
  for (;;) {
    const kind = d.getUint8(i);
    if (kind === 0x21) { i += 2; blocks(); continue; }
    must(kind === 0x2c && d.getUint16(i + 1, true) + d.getUint16(i + 5, true) <= w && d.getUint16(i + 3, true) + d.getUint16(i + 7, true) <= h);
    i += 10 + table(d.getUint8(i + 9)) + 1;
    blocks();
    must(i <= b.length);
    return { w, h, out: [b.subarray(0, i), Uint8Array.of(0x3b)] };
  }
}

function webp(b, d) {
  const end = 8 + d.getUint32(4, true);
  must(end <= b.length);
  let canvas = null, bits = null, more = 0;
  const u24 = (at) => b[at] | (b[at + 1] << 8) | (b[at + 2] << 16);
  const inner = (from, to, frame) => {
    let one = null;
    for (let i = from; i < to;) {
      must(i + 8 <= to);
      const long = d.getUint32(i + 4, true), at = i + 8;
      must(at + long <= to);
      if (word(b, i, "VP8L")) { must(!one && b[at] === 0x2f); const v = d.getUint32(at + 1, true); one = [(v & 0x3fff) + 1, ((v >>> 14) & 0x3fff) + 1]; }
      else if (word(b, i, "VP8 ")) { must(!one && b[at + 3] === 0x9d && b[at + 4] === 1 && b[at + 5] === 0x2a); one = [d.getUint16(at + 6, true) & 0x3fff, d.getUint16(at + 8, true) & 0x3fff]; }
      else if (word(b, i, "VP8X")) { must(!frame && !canvas && i === 12 && long === 10); canvas = [1 + u24(at + 4), 1 + u24(at + 7)]; }
      else if (word(b, i, "ANMF")) {
        must(!frame && canvas && long >= 16);
        const size = [1 + u24(at + 6), 1 + u24(at + 9)], got = inner(at + 16, at + long, true);
        must(got && got[0] === size[0] && got[1] === size[1] && 2 * u24(at) + size[0] <= canvas[0] && 2 * u24(at + 3) + size[1] <= canvas[1]);
        more++;
      }
      i = at + long + (long & 1);
    }
    return one;
  };
  bits = inner(12, end, false);
  must(more ? !bits : bits && (!canvas || (canvas[0] === bits[0] && canvas[1] === bits[1])));
  const [w, h] = canvas ?? bits;
  return { w, h, out: [b.subarray(0, end)] };
}

// the one whose points are in the file as they are: as large as it says, or refused
function dib(b, d, at, from, flat) {
  const long = d.getUint32(at, true);
  must(long >= 40 && long <= 124);
  const w = d.getInt32(at + 4, true), h = Math.abs(d.getInt32(at + 8, true)) / (flat ? 1 : 2), bits = d.getUint16(at + 14, true), packed = d.getUint32(at + 16, true);
  must(w > 0 && Number.isInteger(h) && [1, 4, 8, 16, 24, 32].includes(bits) && (packed === 0 || (flat && packed === 3)));
  must((from ?? at + long) + Math.ceil((w * bits) / 32) * 4 * h <= b.length);
  return [w, h];
}
function bmp(b, d) {
  const [w, h] = dib(b, d, 14, d.getUint32(10, true), true);
  return { w, h, out: [b] };
}
// the largest of an icon's pictures, alone
function ico(b, d) {
  const n = d.getUint16(4, true);
  must(n > 0 && n <= 64 && 6 + n * 16 <= b.length);
  let e = 6;
  const wide = (at) => (b[at] || 256) * 1000 + b[at + 6];
  for (let i = 1; i < n; i++) if (wide(6 + i * 16) > wide(e)) e = 6 + i * 16;
  const long = d.getUint32(e + 8, true), at = d.getUint32(e + 12, true);
  must(at >= 6 + n * 16 && at + long <= b.length);
  const one = b.subarray(at, at + long), v = new DataView(one.buffer, one.byteOffset, one.byteLength);
  if (word(one, 1, "PNG")) return { ...png(one, v), type: "image/png" };
  const [w, h] = dib(one, v, 0, null, false);
  must(w === (b[e] || 256) && h === (b[e + 1] || 256));
  const head = Uint8Array.from([0, 0, 1, 0, 1, 0, ...b.subarray(e, e + 12), 22, 0, 0, 0]);
  return { w, h, out: [head, one] };
}

const KINDS = [
  ["image/png", (b) => b[0] === 0x89 && word(b, 1, "PNG"), png],
  ["image/jpeg", (b) => b[0] === 0xff && b[1] === 0xd8, jpeg],
  ["image/gif", (b) => word(b, 0, "GIF87a") || word(b, 0, "GIF89a"), gif],
  ["image/webp", (b) => word(b, 0, "RIFF") && word(b, 8, "WEBP"), webp],
  ["image/bmp", (b) => word(b, 0, "BM"), bmp],
  ["image/avif", (b) => word(b, 4, "ftypavif"), avif],
  ["image/x-icon", (b) => b[0] === 0 && b[1] === 0 && b[2] === 1 && b[3] === 0, ico],
];

// { type, w, h, bytes }, by what the file is and not by its name: `bytes` is
// all of it there is to decode
export function pictureOf(b) {
  const d = new DataView(b.buffer, b.byteOffset, b.byteLength), kind = b.length >= 12 && KINDS.find(([, is]) => is(b));
  if (!kind) throw new Bad("This isn't a kind of picture that can be shown here.");
  let got;
  try { got = kind[2](b, d); } catch (e) { if (e instanceof RangeError) unfit(); throw e; }
  const { w, h, out, type = kind[0] } = got;
  must(w > 0 && h > 0);
  if (w > MOST_SIDE || h > MOST_SIDE) throw new Bad("This picture is too large to be shown here.");
  const bytes = new Uint8Array(out.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of out) { bytes.set(p, at); at += p.length; }
  return { type, w, h, bytes };
}
