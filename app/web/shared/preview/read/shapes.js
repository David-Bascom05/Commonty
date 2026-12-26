// What commonty-shapes writes of a STEP file (core/shapes/src/wire.rs): parts
// as triangles, and where each stands in the assembly. That program had a
// hostile file in its hands, so nothing here is taken on its word.
"use strict";

import { Bad, Budget, MOST_PARTS, MOST_PLACED, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS } from "./bytes.js";

const DAMAGED = "This file can't be read.";
const DEEPEST = 32;
const LONGEST = 1000; // bytes of a name
const MOST_NAMES = 4 << 20; // bytes of all of them

// { parts: [{ name, colour, at, tri, paint }], placed: [{ part, m, name, path }], left }
export function shapes(b) {
  const see = new DataView(b.buffer, b.byteOffset, b.byteLength), text = new TextDecoder();
  let at = 0;
  const take = (n) => { if (n > b.length - at) throw new Bad(DAMAGED); at += n; return at - n; };
  const count = () => see.getUint32(take(4), true);
  const names = new Budget(MOST_NAMES, TOO_MANY_PARTS);
  const word = () => { const n = count(); if (n > LONGEST) throw new Bad(DAMAGED); names.take(n + 1); const from = take(n); return text.decode(b.subarray(from, from + n)); };
  // copied: a part's numbers need not start at a multiple of four
  const list = (Type, n) => { const from = take(n * 4); return new Type(b.slice(from, from + n * 4).buffer); };

  if (count() !== 0x50485343 || count() !== 1) throw new Bad(DAMAGED);
  const parts = [], placed = [], many = count();
  if (many > MOST_PARTS) throw new Bad(TOO_MANY_PARTS);
  const triangles = new Budget(MOST_TRIANGLES, TOO_MANY);
  for (let i = 0; i < many; i++) {
    const name = word(), c = take(4), corners = count();
    if (corners > MOST_TRIANGLES * 3) throw new Bad(TOO_MANY);
    const where = list(Float32Array, corners * 3), n = count();
    triangles.take(n);
    const tri = list(Uint32Array, n * 3);
    for (let k = 0; k < tri.length; k++) if (tri[k] >= corners) throw new Bad(DAMAGED);
    const shades = count();
    if (shades > 255) throw new Bad(DAMAGED);
    const from = take(shades * 3), all = Array.from({ length: shades }, (_, k) => [...b.subarray(from + k * 3, from + k * 3 + 3)]);
    const each = shades ? b.slice(take(n), at) : null;
    // what is seen most of, for the list of parts
    const seen = new Uint32Array(256);
    if (each) for (let k = 0; k < n; k++) seen[each[k]]++; else seen[0] = 1;
    const most = seen.indexOf(Math.max(...seen)), own = b[c] ? [b[c + 1], b[c + 2], b[c + 3]] : null;
    parts.push({ shade: most ? all[most - 1] ?? null : own, name, colour: own, at: where, tri, paint: each && { get: (t) => all[each[t] - 1] } });
  }
  const uses = count();
  if (uses > MOST_PLACED) throw new Bad(TOO_MANY_PARTS);
  for (let i = 0; i < uses; i++) {
    const part = count();
    if (part >= parts.length) throw new Bad(DAMAGED);
    const from = take(96), m = Array.from({ length: 12 }, (_, k) => see.getFloat64(from + k * 8, true));
    if (!m.every(Number.isFinite)) throw new Bad(DAMAGED);
    const deep = count();
    if (deep > DEEPEST) throw new Bad(DAMAGED);
    const path = Array.from({ length: deep }, word);
    placed.push({ part, m, path, shade: parts[part].shade, name: parts[part].name || path.at(-1) || "" });
  }
  const left = count();
  if (at !== b.length) throw new Bad(DAMAGED);
  if (!placed.length) throw new Bad(left ? "The shapes in this file can't be drawn." : "This file holds nothing that can be drawn.");
  return { parts, placed, left };
}

// The assembly as a tree: [{ name, shade, parts: [numbers of placed], kids }],
// `shade` the one colour of all in it, or null. Two
// uses of one name beside each other are two only where the file tells them
// apart by name; else they are one entry with a count
export function assembly(placed) {
  const top = { kids: new Map(), parts: [] };
  placed.forEach(({ path, name, shade }, k) => {
    let at = top;
    for (const n of path.length ? path : [name]) {
      if (!at.kids.has(n)) at.kids.set(n, { name: n, shade, kids: new Map(), parts: [] });
      at = at.kids.get(n);
      if (String(at.shade) !== String(shade)) at.shade = null;
      at.parts.push(k);
    }
  });
  const plain = (n) => ({ name: n.name, shade: n.shade, parts: n.parts, kids: [...n.kids.values()].map(plain) });
  return plain(top).kids;
}
