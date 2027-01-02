// What a reader found, made ready to draw: corners shared, normals smooth
// within a crease, edges where faces meet at an angle. What is
// drawn is made of this (light.js, draw.js), whatever the file was:
//   { min, max, triangles, parts: [{ name, colour, pos, nor, paint, edges }],
//     placed: [{ part, name, m }] }
// `pos` nine numbers a triangle and `edges` six a line, about the part's own
// middle; `nor` four signed bytes a corner; `paint` four bytes a corner, or
// null; `colour` [r, g, b], or null for the viewer's own; `m` a 4x4 by columns,
// about `middle`
"use strict";

import { Bad, Budget, MOST_PARTS, MOST_PLACED, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS } from "./bytes.js";

const CREASE = Math.cos((30 * Math.PI) / 180);
const FAR = 1e12;

// the corners of `soup` (nine numbers a triangle) or of { at, tri } within the
// part's own middle, each place once: { middle, at: Float32Array, tri, from }
// (`from`: each triangle's number before those with no area were left out)
export function weld(part) {
  const { at, tri } = part.soup ? { at: part.soup, tri: null } : part;
  const corners = tri ? tri.length : at.length / 3;
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  const fit = (c) => { const x = at[c * 3], y = at[c * 3 + 1], z = at[c * 3 + 2]; return Math.abs(x) < FAR && Math.abs(y) < FAR && Math.abs(z) < FAR; };
  const whole = (t) => fit(tri ? tri[t] : t) && fit(tri ? tri[t + 1] : t + 1) && fit(tri ? tri[t + 2] : t + 2);
  for (let t = 0; t < corners; t += 3) {
    if (!whole(t)) continue;
    for (let k = 0; k < 3; k++) {
      const c = (tri ? tri[t + k] : t + k) * 3;
      for (let d = 0; d < 3; d++) { const v = at[c + d]; if (v < lo[d]) lo[d] = v; if (v > hi[d]) hi[d] = v; }
    }
  }
  if (!(hi[0] >= lo[0])) return null;
  const middle = [0, 1, 2].map((d) => (lo[d] + hi[d]) / 2);
  let size = 16;
  while (size < corners * 1.5) size *= 2;
  const table = new Int32Array(size).fill(-1);
  const xyz = new Float32Array(3), bits = new Uint32Array(xyz.buffer);
  let out = new Float32Array(Math.min(corners, 1024 + (corners >> 1)) * 3), seen = new Uint32Array(out.buffer), n = 0;
  const vertex = (c) => {
    // + 0: no negative zero, whose bits differ
    for (let d = 0; d < 3; d++) xyz[d] = at[c * 3 + d] - middle[d] + 0;
    let h = Math.imul(bits[0], 0x9e3779b1) ^ Math.imul(bits[1], 0x85ebca6b) ^ Math.imul(bits[2], 0xc2b2ae35);
    h = (h ^ (h >>> 15)) & (size - 1);
    for (;;) {
      const v = table[h];
      if (v < 0) break;
      if (seen[v * 3] === bits[0] && seen[v * 3 + 1] === bits[1] && seen[v * 3 + 2] === bits[2]) return v;
      h = (h + 1) & (size - 1);
    }
    if (n * 3 === out.length) { const next = new Float32Array(Math.min(corners, n * 2) * 3); next.set(out); out = next; seen = new Uint32Array(out.buffer); }
    table[h] = n;
    out.set(xyz, n * 3);
    return n++;
  };
  const made = new Uint32Array(corners), from = new Uint32Array(corners / 3);
  let m = 0;
  for (let t = 0; t < corners; t += 3) {
    if (!whole(t)) continue;
    const a = vertex(tri ? tri[t] : t), b = vertex(tri ? tri[t + 1] : t + 1), c = vertex(tri ? tri[t + 2] : t + 2);
    if (a === b || b === c || a === c) continue;
    from[m / 3] = t / 3;
    made[m++] = a; made[m++] = b; made[m++] = c;
  }
  return m ? { middle, at: out.slice(0, n * 3), tri: made.subarray(0, m), from: from.subarray(0, m / 3) } : null;
}

function normals(at, tri) {
  const n = new Float32Array(tri.length);
  for (let t = 0; t < tri.length; t += 3) {
    const a = tri[t] * 3, b = tri[t + 1] * 3, c = tri[t + 2] * 3;
    const ux = at[b] - at[a], uy = at[b + 1] - at[a + 1], uz = at[b + 2] - at[a + 2];
    const vx = at[c] - at[a], vy = at[c + 1] - at[a + 1], vz = at[c + 2] - at[a + 2];
    n[t] = uy * vz - uz * vy; n[t + 1] = uz * vx - ux * vz; n[t + 2] = ux * vy - uy * vx;
  }
  return n;
}

// one part from its shared corners: the drawing's arrays
export function shaded({ at, tri }) {
  const count = tri.length / 3, face = normals(at, tri), long = new Float32Array(count);
  for (let t = 0; t < count; t++) long[t] = Math.hypot(face[t * 3], face[t * 3 + 1], face[t * 3 + 2]);
  // the triangles round each corner
  const first = new Uint32Array(at.length / 3 + 1);
  for (let i = 0; i < tri.length; i++) first[tri[i] + 1]++;
  for (let i = 1; i < first.length; i++) first[i] += first[i - 1];
  const fill = first.slice(), round = new Uint32Array(tri.length);
  for (let i = 0; i < tri.length; i++) round[fill[tri[i]]++] = (i / 3) | 0;

  const pos = new Float32Array(tri.length * 3), nor = new Int8Array(tri.length * 4);
  for (let i = 0; i < tri.length; i++) {
    const v = tri[i], t = (i / 3) | 0, l = long[t] || 1;
    const nx = face[t * 3] / l, ny = face[t * 3 + 1] / l, nz = face[t * 3 + 2] / l;
    let x = 0, y = 0, z = 0;
    // a corner thousands of triangles share is a fan's middle: as it is
    if (first[v + 1] - first[v] <= 256) {
      for (let k = first[v]; k < first[v + 1]; k++) {
        const o = round[k] * 3, ol = long[round[k]];
        // the face's own angle at the corner would be fairer; its area is near
        if (ol && face[o] * nx + face[o + 1] * ny + face[o + 2] * nz > CREASE * ol) { x += face[o]; y += face[o + 1]; z += face[o + 2]; }
      }
    }
    const s = Math.hypot(x, y, z);
    if (s > 0) { x /= s; y /= s; z /= s; } else { x = nx; y = ny; z = nz; }
    pos[i * 3] = at[v * 3]; pos[i * 3 + 1] = at[v * 3 + 1]; pos[i * 3 + 2] = at[v * 3 + 2];
    nor[i * 4] = Math.round(x * 127); nor[i * 4 + 1] = Math.round(y * 127); nor[i * 4 + 2] = Math.round(z * 127);
  }
  return { pos, nor, edges: lines(at, tri, face, long, first, round) };
}

// The sides where two faces meet at an angle, and those only one face has: but
// where many have only one, the file's faces do not share their corners, and
// that says nothing of the shape
function lines(at, tri, face, long, first, round) {
  let out = new Float32Array(3072), n = 0;
  const open = [];
  const draw = (a, b) => {
    if (n + 6 > out.length) { const next = new Float32Array(out.length * 2); next.set(out); out = next; }
    for (let d = 0; d < 3; d++) { out[n + d] = at[a * 3 + d]; out[n + 3 + d] = at[b * 3 + d]; }
    n += 6;
  };
  for (let t = 0; t < tri.length / 3; t++) {
    for (let k = 0; k < 3; k++) {
      const a = tri[t * 3 + k], b = tri[t * 3 + ((k + 1) % 3)];
      const v = first[a + 1] - first[a] <= first[b + 1] - first[b] ? a : b, w = v === a ? b : a;
      if (first[v + 1] - first[v] > 4096) continue;
      let others = 0, o = -1, lowest = true, turned = false;
      for (let i = first[v]; i < first[v + 1]; i++) {
        const u = round[i];
        if (u === t) continue;
        for (let j = 0; j < 3; j++) {
          const p = tri[u * 3 + j], q = tri[u * 3 + ((j + 1) % 3)];
          if (!((p === v && q === w) || (p === w && q === v))) continue;
          others++; o = u; turned = p === a;
          if (u < t) lowest = false;
        }
      }
      if (!lowest) continue;
      if (others === 1) {
        // slivers with no area have no angle of their own
        if (!long[t] || !long[o]) continue;
        const dot = (face[t * 3] * face[o * 3] + face[t * 3 + 1] * face[o * 3 + 1] + face[t * 3 + 2] * face[o * 3 + 2]) / (long[t] * long[o]);
        // written the other way round, their normals disagree and the faces need not
        if ((turned ? -dot : dot) > CREASE) continue;
      } else if (!others) { open.push(a, b); continue; }
      draw(a, b);
    }
  }
  if (open.length / 2 <= Math.max(600, tri.length / 3 / 20)) for (let i = 0; i < open.length; i += 2) draw(open[i], open[i + 1]);
  return out.slice(0, n);
}

const box = () => ({ min: [Infinity, Infinity, Infinity], max: [-Infinity, -Infinity, -Infinity] });
const HERE = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];

// a reader's parts with their corners shared, placed, and how large the whole
// is. The limits hold here for every reader, before anything is made of the
// parts: what is held, and what is drawn with every repeat of it
export function gathered({ parts, placed }) {
  if (parts.length > MOST_PARTS || placed?.length > MOST_PLACED) throw new Bad(TOO_MANY_PARTS);
  const count = (p) => (p.tri ? p.tri.length / 3 : p.soup.length / 9);
  const held = new Budget(MOST_TRIANGLES, TOO_MANY), drawn = new Budget(MOST_TRIANGLES, TOO_MANY);
  for (const p of parts) held.take(count(p));
  for (const p of placed ?? []) drawn.take(count(parts[p.part]));
  const welded = parts.map(weld);
  const all = [];
  const b = box();
  for (const [k, p] of (placed ?? parts.map((q, part) => ({ part, m: HERE, name: q.name }))).entries()) {
    const w = welded[p.part];
    if (!w) continue;
    const { m } = p, c = w.middle;
    const move = [0, 1, 2].map((k) => c[0] * m[k] + c[1] * m[3 + k] + c[2] * m[6 + k] + m[9 + k]);
    if (!m.every((v) => Math.abs(v) < FAR) || !move.every((v) => Math.abs(v) < FAR)) continue;
    // exact, corner by corner, while that is little; else by the part's box
    const exact = all.length < 200;
    w.box ??= boxOf(w.at);
    const pts = exact ? w.at : cornersOf(w.box);
    for (let i = 0; i < pts.length; i += 3) {
      for (let k = 0; k < 3; k++) {
        const v = pts[i] * m[k] + pts[i + 1] * m[3 + k] + pts[i + 2] * m[6 + k] + move[k];
        if (v < b.min[k]) b.min[k] = v;
        if (v > b.max[k]) b.max[k] = v;
      }
    }
    all.push({ part: p.part, name: p.name ?? "", m, move, of: k });
  }
  if (!all.length) throw new Bad("This file holds nothing that can be drawn.");
  return { welded, all, ...b };
}
const boxOf = (at) => { const b = box(); for (let i = 0; i < at.length; i++) { const k = i % 3; if (at[i] < b.min[k]) b.min[k] = at[i]; if (at[i] > b.max[k]) b.max[k] = at[i]; } return b; };
const cornersOf = (b) => Array.from({ length: 24 }, (_, i) => ((((i / 3) | 0) >> (i % 3)) & 1 ? b.max : b.min)[i % 3]);
export const middleOf = (b) => [0, 1, 2].map((k) => (b.min[k] + b.max[k]) / 2);

export const placedAt = ({ part, name, m, move }, about) => ({ part, name, m: new Float32Array([m[0], m[1], m[2], 0, m[3], m[4], m[5], 0, m[6], m[7], m[8], 0, move[0] - about[0], move[1] - about[1], move[2] - about[2], 1]) });

// the whole, about `middle` (a second model's, to be drawn beside it)
export function ready(found, middle) {
  const g = found.all ? found : gathered(found), about = middle ?? middleOf(g);
  let triangles = 0;
  const parts = g.welded.map((w, i) => {
    if (!w) return null;
    const p = (found.parts ?? g.parts)[i];
    let paint = null;
    if (p.paint) {
      const usual = p.colour ?? [0, 0, 0], own = p.colour ? 255 : 0;
      paint = new Uint8Array(w.tri.length * 4);
      for (let t = 0; t < w.from.length; t++) {
        const c = p.paint.get(w.from[t]);
        for (let k = 0; k < 3; k++) paint.set(c ? [...c, 255] : [...usual, own], (t * 3 + k) * 4);
      }
    }
    return { name: p.name, colour: p.colour ?? null, paint, ...shaded(w) };
  });
  const placed = g.all.map(({ part, name, m, move }) => {
    triangles += parts[part].pos.length / 9;
    return placedAt({ part, name, m, move }, about);
  });
  return { min: g.min, max: g.max, middle: about, triangles, parts, placed };
}
