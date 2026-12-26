// A large model made light, to be drawn while it is turned: corners that lie
// in one cell of a grid become one, and what is left of the triangles is
// shaded anew. The full model is drawn as soon as the eye rests (view3d.js).
"use strict";

import { drawing } from "./draw.js";
import { shaded, weld } from "./mesh.js";

// what is turned as it is, and what a larger model is made into: triangles
// (a part counts each time it is placed), placed parts, lines
export const LIGHT = { triangles: 30_000, placed: 5_000, lines: 8_000 };

// corners shared by the cell they are in; { at, tri, from }, `from` the number
// each triangle had
function gridded({ at, tri }, cell) {
  const n = at.length / 3, lo = [Infinity, Infinity, Infinity];
  for (let i = 0; i < at.length; i++) if (at[i] < lo[i % 3]) lo[i % 3] = at[i];
  const cells = new Map(), of = new Uint32Array(n);
  const sum = [], many = [];
  for (let v = 0; v < n; v++) {
    const x = Math.floor((at[v * 3] - lo[0]) / cell), y = Math.floor((at[v * 3 + 1] - lo[1]) / cell), z = Math.floor((at[v * 3 + 2] - lo[2]) / cell);
    const key = (x * 131072 + y) * 131072 + z;
    let c = cells.get(key);
    if (c === undefined) { c = many.length; cells.set(key, c); many.push(0); sum.push(0, 0, 0); }
    of[v] = c;
    many[c]++;
    for (let d = 0; d < 3; d++) sum[c * 3 + d] += at[v * 3 + d];
  }
  const out = new Float32Array(sum.length);
  for (let i = 0; i < sum.length; i++) out[i] = sum[i] / many[(i / 3) | 0];
  const kept = [], from = [], seen = new Set(), k = many.length;
  for (let t = 0; t < tri.length; t += 3) {
    const a = of[tri[t]], b = of[tri[t + 1]], c = of[tri[t + 2]];
    if (a === b || b === c || a === c) continue;
    // the same three again, whichever comes first
    const low = Math.min(a, b, c), key = (low === a ? b * k + c : low === b ? c * k + a : a * k + b) + low * k * k;
    if (seen.has(key)) continue;
    seen.add(key);
    kept.push(a, b, c);
    from.push(t / 3);
  }
  return { at: out, tri: Uint32Array.from(kept), from: Uint32Array.from(from) };
}

// a part with so little left to it is the box it fills
function boxed({ at }) {
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < at.length; i++) { const k = i % 3; if (at[i] < lo[k]) lo[k] = at[i]; if (at[i] > hi[k]) hi[k] = at[i]; }
  return { at: Float32Array.from({ length: 24 }, (_, i) => ((((i / 3) | 0) >> (i % 3)) & 1 ? hi : lo)[i % 3]), from: null,
    tri: Uint32Array.of(0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0, 6, 2, 1, 3, 7, 1, 7, 5) };
}

function lightened(w, most) {
  if (w.tri.length / 3 <= most) return { at: w.at, tri: w.tri, from: null };
  if (most < 48) return boxed(w);
  let area = 0, far = 0;
  const { at, tri } = w;
  for (let t = 0; t < tri.length; t += 3) {
    const a = tri[t] * 3, b = tri[t + 1] * 3, c = tri[t + 2] * 3;
    const ux = at[b] - at[a], uy = at[b + 1] - at[a + 1], uz = at[b + 2] - at[a + 2], vx = at[c] - at[a], vy = at[c + 1] - at[a + 1], vz = at[c + 2] - at[a + 2];
    area += Math.hypot(uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx) / 2;
  }
  for (let i = 0; i < at.length; i++) far = Math.max(far, Math.abs(at[i]));
  // a cell's surface is about two triangles; never finer than the keys hold
  let cell = Math.max(Math.sqrt((2 * area) / most), far / 50_000, 1e-9), g = null;
  for (let i = 0; i < 6; i++) {
    g = gridded(w, cell);
    if (g.tri.length / 3 <= most * 1.25) break;
    cell *= Math.max(1.25, Math.sqrt(g.tri.length / 3 / most));
  }
  return g;
}

const size = (at) => { let r = 0; for (let i = 0; i < at.length; i++) r = Math.max(r, Math.abs(at[i])); return r; };

// How many triangles each part may keep: as much as it is seen of, by its size,
// and none more than it has. By their number alone, a few finely made screws
// would leave a box of the plate they hold
function shares(welded, each, large) {
  const has = welded.map((w) => (w ? w.tri.length / 3 : 0)), of = (k) => has.map((n, i) => Math.min(n, Math.floor(k * large[i] * large[i])));
  const sum = (list) => list.reduce((n, v, i) => n + v * each[i], 0);
  let lo = 0, hi = 1;
  while (hi < 1e30 && sum(of(hi)) < LIGHT.triangles && sum(of(hi)) < sum(has)) hi *= 4;
  for (let i = 0; i < 40; i++) { const k = (lo + hi) / 2; if (sum(of(k)) > LIGHT.triangles) hi = k; else lo = k; }
  return of(lo);
}

// The light one of parts with shared corners `welded` ({ at, tri, from }) and
// where they are, `placed` [{ part }]: { parts: [{ pos, nor, paint, edges }],
// placed: the numbers of those placed parts that are drawn }. null: it is
// light already, and `must` is false. `paintOf(part, triangle)`: [r, g, b, a], or null
export function light(welded, placed, paintOf = () => null, must = false) {
  const each = new Uint32Array(welded.length);
  let all = 0;
  for (const { part } of placed) if (welded[part]) { each[part]++; all += welded[part].tri.length / 3; }
  if (!must && all <= LIGHT.triangles) return null;
  const large = welded.map((w) => (w ? size(w.at) : 0)), most = shares(welded, each, large);
  const parts = welded.map((w, i) => {
    if (!w || !each[i]) return null;
    const g = lightened(w, Math.max(12, most[i]));
    if (!g.tri.length) return null;
    const { pos, nor } = shaded(g);
    let paint = null;
    for (let t = 0; t < g.tri.length / 3; t++) {
      const c = paintOf(i, g.from ? g.from[t] : t);
      if (!c) break;
      paint ??= new Uint8Array((g.tri.length) * 4);
      for (let k = 0; k < 3; k++) paint.set(c, (t * 3 + k) * 4);
    }
    return { pos, nor, paint, edges: new Float32Array(0) };
  });
  // still too many: the largest of them
  const order = placed.map((_, k) => k).filter((k) => parts[placed[k].part]).sort((a, b) => large[placed[b].part] - large[placed[a].part] || a - b);
  const drawn = [];
  let sum = 0;
  for (const k of order) {
    sum += parts[placed[k].part].pos.length / 9;
    if (drawn.length && (sum > LIGHT.triangles * 2 || drawn.length >= LIGHT.placed)) break;
    drawn.push(k);
  }
  return { parts, placed: Uint32Array.from(drawn) };
}

// the longest of the full model's edges, for the light one
export function edged(l, parts, placed) {
  const uses = new Uint32Array(parts.length);
  for (const k of l.placed) uses[placed[k].part]++;
  let lines = 0;
  parts.forEach((p, i) => { if (p) lines += uses[i] * p.edges.length / 6; });
  const share = Math.min(1, LIGHT.lines / Math.max(1, lines));
  l.parts.forEach((p, i) => {
    if (!p || !parts[i]) return;
    const e = parts[i].edges, n = e.length / 6, most = Math.ceil(n * share);
    if (most >= n) { p.edges = e; return; }
    const long = new Float32Array(n);
    for (let k = 0; k < n; k++) long[k] = Math.hypot(e[k * 6 + 3] - e[k * 6], e[k * 6 + 4] - e[k * 6 + 1], e[k * 6 + 5] - e[k * 6 + 2]);
    const least = long.slice().sort()[n - most], out = new Float32Array(most * 6);
    for (let k = 0, o = 0; k < n && o < out.length; k++) if (long[k] >= least) { out.set(e.subarray(k * 6, k * 6 + 6), o); o += 6; }
    p.edges = out;
  });
  return l;
}

const linesOf = ({ parts, placed }) => placed.reduce((n, p) => n + (parts[p.part]?.edges.length ?? 0) / 6, 0);

// all the lines one after the other
const longOf = ({ parts, placed }) => {
  const long = parts.map((p) => { let sum = 0; for (let i = 0; p && i < p.edges.length; i += 6) sum += Math.hypot(p.edges[i + 3] - p.edges[i], p.edges[i + 4] - p.edges[i + 1], p.edges[i + 5] - p.edges[i + 2]); return sum; });
  return placed.reduce((n, { part, m }) => n + long[part] * Math.hypot(m[0], m[1], m[2]), 0);
};

// what of a light one is drawn, `middle` the whole's
export const lightly = (l, parts, placed) => drawing(l.parts.map((p, i) => p && { ...p, colour: parts[i].colour, is: parts[i].is }), [...l.placed].map((k) => placed[k]), { all: true });

// a finished model as the page gets it: { min, max, middle, triangles, full,
// light }, `light` null where the full one is light enough to turn. `l`: its
// light one, where that is made already
export function handedOver(model, l, again) {
  const { parts, placed } = model;
  if (!l && linesOf(model) > LIGHT.lines * 3) l = again();
  const light = l ? lightly(edged(l, parts, placed), parts, placed) : null;
  return { min: model.min, max: model.max, middle: model.middle, triangles: model.triangles, changed: model.changed, long: longOf(model), full: drawing(parts, placed), light };
}

// parts that are triangles alone, about the whole's own middle (apart.js),
// with their corners shared
export const shared = (parts) => parts.map((p) => {
  const w = p.pos.length ? weld({ soup: p.pos }) : null;
  if (w) for (let i = 0; i < w.at.length; i++) w.at[i] += w.middle[i % 3];
  return w;
});
