// AVIF, still pictures: a box file round AV1. Its size stands in the box file
// and again in the AV1 stream, and what decodes it believes the stream. So both
// are read here and must agree, and what is handed on is a file of our own,
// written from what was read and holding nothing else.
"use strict";

import { Bad } from "./bytes.js";

const unfit = () => { throw new Bad("This picture is damaged, or can't be shown safely."); };
const must = (ok) => { if (!ok) unfit(); };
const MOST_BOXES = 1000;
const name = (b, at) => String.fromCharCode(b[at], b[at + 1], b[at + 2], b[at + 3]);

// the boxes from `at` to `end`: [type, from, to], each whole within them
function boxes(b, d, at, end, left) {
  const out = [];
  while (at < end) {
    must(at + 8 <= end && --left.n >= 0);
    const long = d.getUint32(at), to = long === 0 ? end : at + long;
    must(long !== 1 && to >= at + 8 && to <= end);
    out.push([name(b, at + 4), at + 8, to]);
    at = to;
  }
  return out;
}

class Bits {
  constructor(b, at, to) { this.b = b; this.at = at * 8; this.end = to * 8; }
  take(n) { let v = 0; must(this.at + n <= this.end); for (; n > 0; n--, this.at++) v = v * 2 + ((this.b[this.at >> 3] >> (7 - (this.at & 7))) & 1); return v; }
}

// The size AV1 data of one still picture will be decoded to. A size of its own
// for its frame, layers, frames beside it or shown again: refused
function streamed(b, at, end) {
  let size = null, frames = 0, plain = null;
  while (at < end) {
    const head = b[at];
    // no forbidden bit, no layers; each says how long it is
    must((head & 0x84) === 0 && (head & 2));
    const kind = (head >> 3) & 15;
    let long = 0, i = 0;
    for (at++; ; i++) { must(at < end && i < 4); const v = b[at++]; long += (v & 127) * 2 ** (7 * i); if (!(v & 128)) break; }
    const to = at + long;
    must(to <= end);
    const r = new Bits(b, at, to);
    if (kind === 1) {
      must(!size);
      r.take(3);
      must(r.take(1) === 1); // a still picture
      const small = r.take(1);
      if (small) r.take(5);
      else {
        must(r.take(1) === 0); // no times
        r.take(1);
        must(r.take(5) === 0); // one way to show it
        r.take(12);
        if (r.take(5) > 7) r.take(1);
      }
      const w = r.take(4) + 1, h = r.take(4) + 1;
      size = [r.take(w) + 1, r.take(h) + 1];
      plain = { small, tools: 0, whole: 0, order: 0 };
      if (!small) {
        must(r.take(1) === 0); // no numbers for its frames
        r.take(3);
        r.take(4);
        const order = r.take(1);
        if (order) r.take(2);
        plain.tools = r.take(1) ? 2 : r.take(1);
        plain.whole = plain.tools ? (r.take(1) ? 2 : r.take(1)) : 2;
        plain.order = order ? r.take(3) + 1 : 0;
      }
    } else if (kind === 3 || kind === 6) {
      must(plain && ++frames === 1);
      if (!plain.small) {
        must(r.take(1) === 0 && r.take(2) === 0 && r.take(1) === 1); // a frame of its own, whole, and shown
        r.take(1);
        const tools = plain.tools === 2 ? r.take(1) : plain.tools;
        if (tools && plain.whole === 2) r.take(1);
        must(r.take(1) === 0); // as large as the stream says
      }
    } else must(kind === 2 || kind === 4 || kind === 5 || kind === 15);
    at = to;
  }
  must(size && frames === 1);
  return size;
}

const text = (s) => Uint8Array.from(s, (c) => c.charCodeAt(0));
const u16 = (v) => Uint8Array.of(v >> 8, v & 255), u32 = (v) => Uint8Array.of(v >>> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255);
function joined(parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}
const box = (type, ...parts) => { const inside = joined(parts); return joined([u32(inside.length + 8), text(type), inside]); };
const PLAIN = new Uint8Array(4); // a version and flags of nothing
const ALPHA = "urn:mpeg:mpegB:cicp:systems:auxiliary:alpha";

export function avif(b, d) {
  const left = { n: MOST_BOXES }, all = boxes(b, d, 0, b.length, left);
  const [, m0, m1] = all.find(([t]) => t === "meta") ?? unfit();
  must(all.filter(([t]) => t === "meta").length === 1 && d.getUint32(m0) === 0);
  const meta = new Map();
  for (const [t, from, to] of boxes(b, d, m0 + 4, m1, left)) { must(!meta.has(t) || t === "free"); meta.set(t, [from, to]); }
  const need = (t) => meta.get(t) ?? unfit();

  // which item is the picture, and what each is
  const [p0] = need("pitm"), main = b[p0] === 0 ? d.getUint16(p0 + 4) : unfit();
  const kinds = new Map(), [i0, i1] = need("iinf");
  must(b[i0] === 0);
  for (const [t, from] of boxes(b, d, i0 + 6, i1, left)) { must(t === "infe" && b[from] === 2); const id = d.getUint16(from + 4); must(!kinds.has(id)); kinds.set(id, name(b, from + 8)); }
  must(kinds.get(main) === "av01");

  // where its bytes are: in one piece of this file
  const [l0, l1] = need("iloc"), version = b[l0], sizes = d.getUint16(l0 + 4), places = new Map();
  must(version <= 1);
  const wide = [sizes >> 12, (sizes >> 8) & 15, (sizes >> 4) & 15, version ? sizes & 15 : 0];
  must(wide.every((n) => n === 0 || n === 4));
  let at = l0 + 8;
  const number = (n) => { if (!n) return 0; at += 4; return d.getUint32(at - 4); };
  for (let k = d.getUint16(l0 + 6); k > 0; k--) {
    must(--left.n >= 0);
    const id = d.getUint16(at), how = version ? d.getUint16(at + 2) & 15 : 0;
    at += version ? 4 : 2;
    const own = d.getUint16(at) === 0;
    at += 2;
    const base = number(wide[2]), n = d.getUint16(at);
    at += 2;
    const pieces = [];
    for (let j = 0; j < n; j++) { must(--left.n >= 0); number(wide[3]); const o = number(wide[0]); pieces.push([base + o, number(wide[1])]); }
    must(at <= l1 && !places.has(id));
    places.set(id, own && how === 0 && n === 1 ? pieces[0] : null);
  }
  const bytes = (id) => { const p = places.get(id); must(p && p[1] > 0 && p[0] + p[1] <= b.length); return [p[0], p[0] + p[1]]; };

  // what is said of each item
  const [r0, r1] = need("iprp"), parts = boxes(b, d, r0, r1, left);
  must(parts.length === 2 && parts[0][0] === "ipco" && parts[1][0] === "ipma");
  const said = boxes(b, d, parts[0][1], parts[0][2], left), of = new Map();
  at = parts[1][1];
  must(b[at] === 0);
  const large = b[at + 3] & 1;
  let items = d.getUint32(at + 4);
  for (at += 8; items > 0; items--) {
    must(--left.n >= 0);
    const id = d.getUint16(at), n = b[at + 2], list = [];
    at += 3;
    for (let j = 0; j < n; j++) { const v = large ? d.getUint16(at) & 0x7fff : b[at] & 127; at += large ? 2 : 1; if (v) list.push(said[v - 1] ?? unfit()); }
    must(at <= parts[1][2] && !of.has(id));
    of.set(id, list);
  }
  const one = (id, t) => { const found = (of.get(id) ?? []).filter(([k]) => k === t); must(found.length <= 1); return found[0] ?? null; };

  // its see-through part, a picture of its own that is as large
  let alpha = null;
  if (meta.has("iref")) {
    const [f0, f1] = meta.get("iref");
    must(b[f0] === 0);
    for (const [t, from, to] of boxes(b, d, f0 + 4, f1, left)) {
      if (t !== "auxl" || d.getUint16(from + 2) !== 1 || d.getUint16(from + 4) !== main) continue;
      const id = d.getUint16(from), aux = one(id, "auxC");
      if (!aux || !String.fromCharCode(...b.subarray(aux[1] + 4, Math.min(aux[2], aux[1] + 60))).startsWith(`${ALPHA}\0`)) continue;
      must(to === from + 6 && alpha === null && id !== main && kinds.get(id) === "av01");
      alpha = id;
    }
  }

  const props = [], uses = [], data = [];
  let size = null;
  for (const id of alpha === null ? [main] : [main, alpha]) {
    const [from, to] = bytes(id), ispe = one(id, "ispe") ?? unfit(), here = [d.getUint32(ispe[1] + 4), d.getUint32(ispe[1] + 8)], real = streamed(b, from, to);
    must(ispe[2] - ispe[1] === 12 && here[0] === real[0] && here[1] === real[1]);
    size ??= here;
    must(size[0] === here[0] && size[1] === here[1]);
    // cut, layered or shown in part: not here
    for (const t of ["clap", "lsel", "a1op", "a1lx", "pasp"]) must(!one(id, t) || (t === "pasp" && d.getUint32(one(id, t)[1]) === d.getUint32(one(id, t)[1] + 4)));
    const mine = [];
    const keep = (t, must_, ok) => { const p = one(id, t); if (!p) return; must(ok(p[1], p[2] - p[1])); props.push(box(t, b.subarray(p[1], p[2]))); mine.push(props.length | (must_ ? 128 : 0)); };
    keep("ispe", false, () => true);
    must(one(id, "av1C"));
    keep("av1C", true, (p, n) => n >= 4 && n < 200 && b[p] === 0x81);
    keep("pixi", false, (p, n) => n >= 5 && n <= 9);
    if (id === main && one(id, "colr") && name(b, one(id, "colr")[1]) === "nclx") keep("colr", false, (p, n) => n === 11);
    keep("irot", true, (p, n) => n === 1);
    keep("imir", true, (p, n) => n === 1);
    if (id !== main) { props.push(box("auxC", PLAIN, text(`${ALPHA}\0`))); mine.push(props.length | 128); }
    uses.push(joined([u16(uses.length + 1), Uint8Array.of(mine.length, ...mine)]));
    data.push(b.subarray(from, to));
  }

  const written = (start) => {
    let to = start;
    const where = data.map((p, i) => { to += p.length; return joined([u16(i + 1), u16(0), u16(1), u32(to - p.length), u32(p.length)]); });
    return box("meta", PLAIN, box("hdlr", PLAIN, u32(0), text("pict"), new Uint8Array(13)), box("pitm", PLAIN, u16(1)),
      box("iloc", PLAIN, u16(0x4400), u16(data.length), ...where),
      box("iinf", PLAIN, u16(data.length), ...data.map((_, i) => box("infe", Uint8Array.of(2, 0, 0, i ? 1 : 0), u16(i + 1), u16(0), text("av01\0")))),
      ...(alpha === null ? [] : [box("iref", PLAIN, box("auxl", u16(2), u16(1), u16(1)))]),
      box("iprp", box("ipco", ...props), box("ipma", PLAIN, u32(uses.length), ...uses)));
  };
  const head = box("ftyp", text("avif"), u32(0), text("avifmif1miaf")), start = head.length + written(0).length + 8;
  return { w: size[0], h: size[1], out: [head, written(start), box("mdat", ...data)] };
}
