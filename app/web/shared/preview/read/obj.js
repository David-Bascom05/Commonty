// OBJ: corners by number and faces of three or more, taken as millimetres as
// it has no units. Its objects (or groups, where it names no object) are the
// parts, and its materials' colours come from the .mtl files beside it.
"use strict";

import { Bad, Budget, Grow, MOST_BYTES, MOST_PARTS, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS, num } from "./bytes.js";
import { besides } from "./urdf.js";
import { HERE } from "./threemf.js";

const DAMAGED = "This OBJ file is damaged.";
const MOST_FILES = 8;
const MOST_COLOURS = 60_000;
const LONGEST = 1000; // bytes of a name
const gap = (c) => c === 32 || c === 9 || c === 13 || c === 11 || c === 12;

// The words of a file, line by line, without a string of what is passed. A "\"
// at a line's end takes the next one with it
class Lines {
  constructor(b) { this.b = b; this.at = 0; this.end = b.length; this.text = new TextDecoder(); }
  // to the next word in this line; false at its end
  word() {
    const { b, end } = this;
    for (;;) {
      while (this.at < end && gap(b[this.at])) this.at++;
      if (b[this.at] !== 92) break;
      let to = this.at + 1;
      while (to < end && b[to] === 13) to++;
      if (b[to] !== 10) break;
      this.at = to + 1;
    }
    return this.at < end && b[this.at] !== 10 && b[this.at] !== 35;
  }
  // past the word, which is `w`? Only then
  is(w) {
    const { b, at } = this;
    for (let i = 0; i < w.length; i++) if (b[at + i] !== w.charCodeAt(i)) return false;
    const c = b[at + w.length];
    if (at + w.length < this.end && !gap(c) && c !== 10) return false;
    this.at = at + w.length;
    return true;
  }
  number() {
    if (!this.word()) throw new Bad(DAMAGED);
    const v = num(this.b, this.at, this.end);
    if (num.end === this.at) throw new Bad(DAMAGED);
    this.at = num.end;
    return v;
  }
  // what is left of the line: a name may hold spaces
  rest() {
    if (!this.word()) return "";
    const from = this.at;
    while (this.at < this.end && this.b[this.at] !== 10) this.at++;
    return this.text.decode(this.b.subarray(from, Math.min(this.at, from + LONGEST))).replace(/[\u0000-\u001f\u007f\ufffd]+/g, " ").trim();
  }
  next() { while (this.at < this.end && this.b[this.at] !== 10) this.at++; this.at++; }
}

// a materials file's colours, by name
function colours(b, all) {
  const l = new Lines(b);
  for (let now = null; l.at < l.end; l.next()) {
    if (!l.word()) continue;
    if (l.is("newmtl")) {
      now = l.rest();
      if (all.size >= MOST_COLOURS) throw new Bad(TOO_MANY_PARTS);
      if (!all.has(now)) all.set(now, null);
    } else if (now !== null && l.is("Kd")) {
      // "spectral" and "xyz" are no colour this knows
      const c = [];
      while (c.length < 3 && l.word()) { const v = num(l.b, l.at, l.end); if (num.end === l.at) break; c.push(v); l.at = num.end; }
      if (c.length === 3) all.set(now, c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255)));
    }
  }
}

// A face of more than three corners in triangles that stay within it: as a fan
// where it is convex, else ears cut off one by one, seen along its own normal
function cut(at, face, work, out) {
  const n = face.length, p = (i, k) => at[face[i] * 3 + k];
  let x = 0, y = 0, z = 0;
  for (let i = 0; i < n; i++) {
    const j = (i + 1) % n;
    x += (p(i, 1) - p(j, 1)) * (p(i, 2) + p(j, 2)); y += (p(i, 2) - p(j, 2)) * (p(i, 0) + p(j, 0)); z += (p(i, 0) - p(j, 0)) * (p(i, 1) + p(j, 1));
  }
  const ax = Math.abs(x), ay = Math.abs(y), az = Math.abs(z);
  // the two axes it is widest in, so that it turns to the left
  let [u, v, s] = az >= ax && az >= ay ? [0, 1, z] : ax >= ay ? [1, 2, x] : [2, 0, y];
  if (s < 0) [u, v] = [v, u];
  // seen along it, once for all: each corner is looked at a great many times
  const X = new Float64Array(n), Y = new Float64Array(n);
  for (let i = 0; i < n; i++) { X[i] = p(i, u); Y[i] = p(i, v); }
  const side = (a, b, c) => (X[b] - X[a]) * (Y[c] - Y[a]) - (Y[b] - Y[a]) * (X[c] - X[a]);
  const left = Array.from({ length: n }, (_, i) => i);
  let i = 0, idle = 0;
  if (left.every((_, k) => side(left[(k + n - 1) % n], k, (k + 1) % n) >= 0)) idle = n;
  while (left.length > 3 && idle < left.length) {
    work.take();
    const m = left.length, a = left[(i + m - 1) % m], b = left[i % m], c = left[(i + 1) % m], turn = side(a, b, c);
    let ear = turn >= 0;
    if (turn > 0) {
      work.take(m);
      for (const q of left) {
        if (q === a || q === b || q === c || face[q] === face[a] || face[q] === face[b] || face[q] === face[c]) continue;
        if (side(a, b, q) >= 0 && side(b, c, q) >= 0 && side(c, a, q) >= 0) { ear = false; break; }
      }
    }
    if (ear) { if (turn > 0) out(face[a], face[b], face[c]); left.splice(i % m, 1); idle = 0; i = i % m; if (i >= left.length) i = 0; } else { i = (i + 1) % m; idle++; }
  }
  // a face that crosses itself has no ears left: what remains as a fan
  for (let k = 1; k + 1 < left.length; k++) out(face[left[0]], face[left[k]], face[left[k + 1]]);
}

// `need(paths)` answers the bytes of the first of these there is, or null
export async function obj(b, name, need) {
  const l = new Lines(b), at = new Grow(Float64Array, MOST_BYTES, TOO_MANY), all = new Budget(MOST_TRIANGLES, TOO_MANY), work = new Budget(40_000_000, "This model's faces are too intricate to be shown here.");
  const parts = new Map(), materials = new Map([["", 0]]), files = [];
  let called = "", objects = false, now = null, material = 0, face = [];
  const triangle = (i, j, k) => {
    all.take();
    now.soup.room(9);
    for (const c of [i, j, k]) now.soup.push3(at.a[c * 3], at.a[c * 3 + 1], at.a[c * 3 + 2]);
    now.of.push(material);
  };
  const begin = () => {
    now = parts.get(called);
    if (now) return;
    if (parts.size >= MOST_PARTS) throw new Bad(TOO_MANY_PARTS);
    parts.set(called, now = { name: called, soup: new Grow(Float32Array, MOST_TRIANGLES * 9, TOO_MANY), of: new Grow(Uint16Array, MOST_TRIANGLES, TOO_MANY) });
  };
  for (; l.at < l.end; l.next()) {
    if (!l.word()) continue;
    if (l.is("v")) { at.push3(l.number(), l.number(), l.number()); continue; }
    if (l.is("f")) {
      const n = at.n / 3;
      face = [];
      while (l.word()) {
        const v = num(b, l.at, l.end), k = v < 0 ? n + v : v - 1;
        if (num.end === l.at || !Number.isInteger(k) || k < 0 || k >= n) throw new Bad(DAMAGED);
        face.push(k);
        l.at = num.end;
        // its picture's place and its normal: not used here
        while (l.at < l.end && !gap(b[l.at]) && b[l.at] !== 10) l.at++;
      }
      if (face.length < 3) throw new Bad(DAMAGED);
      if (!now) begin();
      if (face.length === 3) triangle(face[0], face[1], face[2]); else cut(at.a, face, work, triangle);
      continue;
    }
    if (l.is("o")) { objects = true; called = l.rest(); now = null; } else if (l.is("g")) { if (!objects) { called = l.rest(); now = null; } } else if (l.is("usemtl")) {
      const m = l.rest();
      if (!materials.has(m)) { if (materials.size > MOST_COLOURS) throw new Bad(TOO_MANY_PARTS); materials.set(m, materials.size); }
      material = materials.get(m);
    } else if (l.is("mtllib") && files.length < MOST_FILES) { const f = l.rest(); if (f && !files.includes(f)) files.push(f); }
  }
  const found = [...parts.values()].filter((p) => p.soup.n);
  if (!found.length) throw new Bad(at.n ? "This OBJ file holds no faces." : "This is not an OBJ model.");

  const known = new Map(), bytes = new Budget(MOST_BYTES, "This model's files are too large to be shown here.");
  for (const f of files) {
    // one name with spaces in it, or several names
    for (const one of new Set([f, ...(/\s/.test(f) ? f.split(/\s+/).slice(0, MOST_FILES) : [])])) {
      const paths = besides(one.replaceAll("\\", "/"), name), got = /\.mtl$/i.test(one) && paths.length ? await need(paths) : null;
      if (!got) continue;
      bytes.take(got.length);
      colours(got, known);
      if (one === f) break;
    }
  }
  const shades = [...materials.keys()].map((m) => known.get(m) ?? null);
  const drawn = found.map(({ name: own, soup, of }) => {
    const each = of.done(), first = each[0];
    if (each.every((m) => m === first)) return { name: own, colour: shades[first], soup: soup.done(), shade: shades[first] };
    return { name: own, colour: null, soup: soup.done(), shade: null, paint: { get: (t) => shades[each[t]] } };
  });
  return { parts: drawn, placed: drawn.map((p, part) => ({ part, m: HERE, name: p.name, path: p.name ? [p.name] : [], shade: p.shade })), left: 0 };
}
