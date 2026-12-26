// What two models have in common and what only one has: a piece of surface is
// the same where the other has surface in the same place, however either is cut
// into triangles. A triangle that is only partly the same is cut until its
// pieces are one or the other.
"use strict";

import { Bad, TOO_MANY } from "./bytes.js";

const MOST_PIECES = 600_000;
// what is compared, and how often its triangles are noted in the grid: past
// these there is no overlay, and before and after are shown all the same
const MOST_COMPARED = 1_500_000;
const MOST_NOTED = 40_000_000;

// a model's surface in one piece: nine numbers a triangle, about `middle`
export function flat(g, middle) {
  let n = 0;
  for (const p of g.all) n += g.welded[p.part].tri.length * 3;
  const out = new Float32Array(n);
  let o = 0;
  for (const { part, m, move } of g.all) {
    const { at, tri } = g.welded[part];
    for (let i = 0; i < tri.length; i++) {
      const c = tri[i] * 3;
      for (let k = 0; k < 3; k++) out[o++] = at[c] * m[k] + at[c + 1] * m[3 + k] + at[c + 2] * m[6 + k] + move[k] - middle[k];
    }
  }
  return out;
}

// how far p is from the triangle at `i` of `s`, squared
export function away(s, i, x, y, z) {
  const ax = s[i], ay = s[i + 1], az = s[i + 2];
  const ux = s[i + 3] - ax, uy = s[i + 4] - ay, uz = s[i + 5] - az, vx = s[i + 6] - ax, vy = s[i + 7] - ay, vz = s[i + 8] - az;
  const px = x - ax, py = y - ay, pz = z - az;
  const uu = ux * ux + uy * uy + uz * uz, vv = vx * vx + vy * vy + vz * vz, uv = ux * vx + uy * vy + uz * vz;
  const pu = px * ux + py * uy + pz * uz, pv = px * vx + py * vy + pz * vz, det = uu * vv - uv * uv;
  const off = (a, b) => (px - ux * a - vx * b) ** 2 + (py - uy * a - vy * b) ** 2 + (pz - uz * a - vz * b) ** 2;
  if (det > 1e-12 * uu * vv) {
    const a = (vv * pu - uv * pv) / det, b = (uu * pv - uv * pu) / det;
    if (a >= 0 && b >= 0 && a + b <= 1) return off(a, b);
  }
  const at01 = (n, d) => (d > 0 ? Math.min(1, Math.max(0, n / d)) : 0);
  const c = at01(uu - uv + pv - pu, uu - 2 * uv + vv);
  return Math.min(off(at01(pu, uu), 0), off(0, at01(pv, vv)), off(1 - c, c));
}

// asks whether a place is on a surface, to within `near`
export function surface(s, near) {
  const count = s.length / 9, lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < s.length; i++) { const k = i % 3; if (s[i] < lo[k]) lo[k] = s[i]; if (s[i] > hi[k]) hi[k] = s[i]; }
  const span = Math.max(...hi.map((h, k) => h - lo[k]), near) + 4 * near;
  const cells = Math.min(96, Math.max(4, Math.round(Math.sqrt(count) / 2)));
  const step = span / cells, n = [0, 1, 2].map((k) => Math.max(1, Math.ceil((hi[k] - lo[k] + 4 * near) / step)));
  const cell = (v, k) => Math.min(n[k] - 1, Math.max(0, Math.floor((v - lo[k] + 2 * near) / step)));
  // each triangle in the cells it passes: counted, then placed
  const first = new Uint32Array(n[0] * n[1] * n[2] + 1);
  const each = (put) => {
    const half = (step * Math.sqrt(3)) / 2 + near;
    for (let t = 0; t < count; t++) {
      const i = t * 9, a = [0, 0, 0], b = [0, 0, 0];
      for (let k = 0; k < 3; k++) {
        a[k] = cell(Math.min(s[i + k], s[i + 3 + k], s[i + 6 + k]) - near, k);
        b[k] = cell(Math.max(s[i + k], s[i + 3 + k], s[i + 6 + k]) + near, k);
      }
      const ux = s[i + 3] - s[i], uy = s[i + 4] - s[i + 1], uz = s[i + 5] - s[i + 2], vx = s[i + 6] - s[i], vy = s[i + 7] - s[i + 1], vz = s[i + 8] - s[i + 2];
      let nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
      const l = Math.hypot(nx, ny, nz) || 1;
      nx /= l; ny /= l; nz /= l;
      for (let z = a[2]; z <= b[2]; z++) for (let y = a[1]; y <= b[1]; y++) for (let x = a[0]; x <= b[0]; x++) {
        const cx = lo[0] - 2 * near + (x + 0.5) * step - s[i], cy = lo[1] - 2 * near + (y + 0.5) * step - s[i + 1], cz = lo[2] - 2 * near + (z + 0.5) * step - s[i + 2];
        if (Math.abs(cx * nx + cy * ny + cz * nz) <= half) put((z * n[1] + y) * n[0] + x, t);
      }
    }
  };
  let noted = 0;
  each((c) => { if (++noted > MOST_NOTED) throw new Bad(TOO_MANY); first[c + 1]++; });
  for (let i = 1; i < first.length; i++) first[i] += first[i - 1];
  const fill = first.slice(), held = new Uint32Array(first[first.length - 1]);
  each((c, t) => { held[fill[c]++] = t * 9; });
  const most = near * near;
  return (x, y, z) => {
    if (x < lo[0] - near || y < lo[1] - near || z < lo[2] - near || x > hi[0] + near || y > hi[1] + near || z > hi[2] + near) return false;
    const c = (cell(z, 2) * n[1] + cell(y, 1)) * n[0] + cell(x, 0);
    for (let i = first[c]; i < first[c + 1]; i++) if (away(s, held[i], x, y, z) <= most) return true;
    return false;
  };
}

// `s` in two: [what `on` has too, what it has not, whether `on` had every
// place of it that was looked at]
function parted(s, on, fine) {
  let same = new Float32Array(s.length + 9), other = new Float32Array(Math.min(s.length, 9216) + 9), a = 0, b = 0;
  const put = (yes, t) => {
    if (yes) { if (a + 9 > same.length) { const x = new Float32Array(same.length * 2); x.set(same); same = x; } same.set(t, a); a += 9; }
    else { if (b + 9 > other.length) { const x = new Float32Array(other.length * 2); x.set(other); other = x; } other.set(t, b); b += 9; }
  };
  let pieces = s.length / 9, every = true;
  const at = (t, u, v) => {
    const w = 1 - u - v;
    return on(t[0] * w + t[3] * u + t[6] * v, t[1] * w + t[4] * u + t[7] * v, t[2] * w + t[5] * u + t[8] * v);
  };
  const stack = [];
  for (let i = 0; i < s.length; i += 9) {
    stack.push(s.slice(i, i + 9));
    while (stack.length) {
      const t = stack.pop();
      const yes = at(t, 1 / 3, 1 / 3);
      const agree = at(t, 0.04, 0.04) === yes && at(t, 0.92, 0.04) === yes && at(t, 0.04, 0.92) === yes
        && at(t, 0.48, 0.04) === yes && at(t, 0.04, 0.48) === yes && at(t, 0.48, 0.48) === yes;
      const side = [[0, 3], [3, 6], [6, 0]].map(([p, q]) => Math.hypot(t[p] - t[q], t[p + 1] - t[q + 1], t[p + 2] - t[q + 2]));
      const k = side.indexOf(Math.max(...side));
      if (!yes || !agree || (pieces >= MOST_PIECES && side[k] > 24 * fine)) every = false;
      // a large triangle that agrees at seven places may still hold a hole
      if (side[k] <= (agree ? 24 : 1) * fine || pieces >= MOST_PIECES) { put(yes, t); continue; }
      pieces++;
      const p = k * 3, q = ((k + 1) % 3) * 3, r = ((k + 2) % 3) * 3;
      const mid = [0, 1, 2].map((d) => (t[p + d] + t[q + d]) / 2);
      const P = t.subarray(p, p + 3), Q = t.subarray(q, q + 3), R = t.subarray(r, r + 3);
      stack.push(Float32Array.of(...P, ...mid, ...R), Float32Array.of(...mid, ...Q, ...R));
    }
  }
  return [same.slice(0, a), other.slice(0, b), every];
}

const flatNormals = (pos) => {
  const nor = new Int8Array((pos.length / 3) * 4);
  for (let i = 0; i < pos.length; i += 9) {
    const ux = pos[i + 3] - pos[i], uy = pos[i + 4] - pos[i + 1], uz = pos[i + 5] - pos[i + 2], vx = pos[i + 6] - pos[i], vy = pos[i + 7] - pos[i + 1], vz = pos[i + 8] - pos[i + 2];
    const x = uy * vz - uz * vy, y = uz * vx - ux * vz, z = ux * vy - uy * vx, l = Math.hypot(x, y, z) || 1;
    for (let k = 0; k < 3; k++) nor.set([Math.round((x / l) * 127), Math.round((y / l) * 127), Math.round((z / l) * 127)], (i / 3 + k) * 4);
  }
  return nor;
};

// a finished model's edges in one piece, where its parts are placed
export function edgesOf({ parts, placed }) {
  const out = new Float32Array(placed.reduce((n, p) => n + parts[p.part].edges.length, 0));
  let o = 0;
  for (const { part, m } of placed) {
    const e = parts[part].edges;
    for (let i = 0; i < e.length; i += 3) for (let k = 0; k < 3; k++) out[o++] = e[i] * m[k] + e[i + 1] * m[4 + k] + e[i + 2] * m[8 + k] + m[12 + k];
  }
  return out;
}

// one model of three parts: what both have, what is new, what is gone; `edges`
// the newer's, which are the picture's lines
export function apart(old, now, middle, edges) {
  const count = (g) => g.all.reduce((n, p) => n + g.welded[p.part].tri.length / 3, 0);
  if (count(old) + count(now) > MOST_COMPARED) throw new Bad(TOO_MANY);
  const a = flat(old, middle), b = flat(now, middle);
  const span = Math.max(...[0, 1, 2].map((k) => Math.max(old.max[k], now.max[k]) - Math.min(old.min[k], now.min[k])));
  // finer than any print or cut, coarser than two exports' roundings
  const near = Number(Math.max(1e-4, span * 1e-4).toPrecision(2)), fine = span / 200;
  const inOld = surface(a, near), inNow = surface(b, near);
  const [, gone, all] = parted(a, inNow, fine);
  const [same, added, every] = parted(b, inOld, fine);
  // nothing to show is one thing, nothing there another: that needs every
  // place to agree, the corners too
  const corners = (s, on) => { for (let i = 0; i < s.length; i += 3) if (!on(s[i], s[i + 1], s[i + 2])) return false; return true; };
  const agrees = all && every && corners(a, inNow) && corners(b, inOld);
  const m = new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
  const none = new Float32Array(0);
  const parts = [["same", same], ["added", added], ["removed", gone]].map(([is, pos]) => ({ name: "", is, colour: null, paint: null, pos, nor: flatNormals(pos), edges: is === "same" ? edges : none }));
  return { middle, min: [0, 1, 2].map((k) => Math.min(old.min[k], now.min[k])), max: [0, 1, 2].map((k) => Math.max(old.max[k], now.max[k])),
    triangles: (same.length + added.length + gone.length) / 9, changed: added.length + gone.length > 0, near, agrees, parts, placed: parts.map((p, part) => ({ part, name: "", m })) };
}
