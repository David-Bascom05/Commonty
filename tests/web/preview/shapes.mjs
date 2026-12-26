// Shapes made up here and written as the files the viewers read: no file of
// anybody's is in these tests (preview.test.mjs, tests/window/previews.mjs).
import { deflateRawSync } from "node:zlib";

const minus = (a, b) => a.map((v, k) => v - b[k]);
const cross = (u, w) => [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
export const normal = ([a, b, c]) => cross(minus(b, a), minus(c, a));

// triangles, each three corners
export function block(lo, hi) {
  const v = (i) => [i & 1 ? hi[0] : lo[0], i & 2 ? hi[1] : lo[1], i & 4 ? hi[2] : lo[2]];
  return [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]
    .flatMap(([p, q, r, s]) => [[v(p), v(q), v(r)], [v(p), v(r), v(s)]]);
}

// w by h by t, with a round hole through it
export function plate(w, h, t, [cx, cy], r, n = 64) {
  const around = Array.from({ length: n }, (_, i) => (2 * Math.PI * i) / n);
  for (const [x, y] of [[0, 0], [w, 0], [w, h], [0, h]]) around.push((Math.atan2(y - cy, x - cx) + 2 * Math.PI) % (2 * Math.PI));
  around.sort((a, b) => a - b);
  const side = (d, lo, hi) => (d > 1e-12 ? hi / d : d < -1e-12 ? lo / d : Infinity);
  const pts = around.map((a) => {
    const c = Math.cos(a), s = Math.sin(a), far = Math.min(side(c, -cx, w - cx), side(s, -cy, h - cy));
    return [[cx + r * c, cy + r * s], [cx + far * c, cy + far * s]];
  });
  const out = [];
  pts.forEach(([A, D], i) => {
    const [B, C] = pts[(i + 1) % pts.length], up = (p) => [...p, t], down = (p) => [...p, 0];
    out.push([up(A), up(D), up(C)], [up(A), up(C), up(B)], [down(A), down(C), down(D)], [down(A), down(B), down(C)]);
    out.push([down(D), down(C), up(C)], [down(D), up(C), up(D)], [down(A), up(B), down(B)], [down(A), up(A), up(B)]);
  });
  return out.filter((f) => Math.hypot(...normal(f)) > 1e-9);
}

export function ball([cx, cy, cz], r, n) {
  const at = (i, j) => {
    const a = (Math.PI * i) / n, b = (Math.PI * (j % (2 * n))) / n, s = i === 0 || i === n ? 0 : Math.sin(a);
    return [cx + r * s * Math.cos(b), cy + r * s * Math.sin(b), cz + r * Math.cos(a)];
  };
  const out = [];
  for (let i = 0; i < n; i++) {
    for (let j = 0; j < 2 * n; j++) {
      if (i < n - 1) out.push([at(i, j), at(i + 1, j), at(i + 1, j + 1)]);
      if (i > 0) out.push([at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
    }
  }
  return out;
}

export function binary(faces, head = "made up") {
  const b = Buffer.alloc(84 + 50 * faces.length);
  b.write(head);
  b.writeUInt32LE(faces.length, 80);
  faces.forEach((f, i) => [...normal(f), ...f.flat()].forEach((v, k) => b.writeFloatLE(v, 84 + 50 * i + 4 * k)));
  return b;
}

export const text = (solids) => Buffer.from(solids.map(([name, faces]) => `solid ${name}\n${faces.map((f) =>
  ` facet normal ${normal(f).join(" ")}\n  outer loop\n${f.map((p) => `   vertex ${p.map((v) => v.toExponential(6)).join(" ")}\n`).join("")}  endloop\n endfacet\n`).join("")}endsolid ${name}\n`).join(""));

// files packed: [name, text or bytes]; `state` changes what is stated of each
export function packed(files, state = (f) => f) {
  const local = [], dir = [];
  let at = 0;
  for (const [name, what] of files) {
    const raw = Buffer.from(what), z = deflateRawSync(raw), n = Buffer.from(name);
    const f = state({ name, how: 8, flags: 0, packed: z.length, size: raw.length });
    const h = Buffer.alloc(30), c = Buffer.alloc(46);
    h.writeUInt32LE(0x04034b50, 0); h.writeUInt16LE(f.how, 8); h.writeUInt32LE(f.packed, 18); h.writeUInt32LE(f.size, 22); h.writeUInt16LE(n.length, 26);
    c.writeUInt32LE(0x02014b50, 0); c.writeUInt16LE(f.flags, 8); c.writeUInt16LE(f.how, 10); c.writeUInt32LE(f.packed, 20); c.writeUInt32LE(f.size, 24); c.writeUInt16LE(n.length, 28); c.writeUInt32LE(at, 42);
    local.push(h, n, z);
    dir.push(c, n);
    at += 30 + n.length + z.length;
  }
  const d = Buffer.concat(dir), e = Buffer.alloc(22);
  e.writeUInt32LE(0x06054b50, 0); e.writeUInt16LE(files.length, 8); e.writeUInt16LE(files.length, 10); e.writeUInt32LE(d.length, 12); e.writeUInt32LE(at, 16);
  return Buffer.concat([...local, d, e]);
}

export function mesh(faces) {
  const at = new Map(), tri = [];
  for (const f of faces) tri.push(f.map((p) => { const k = p.join(); if (!at.has(k)) at.set(k, [at.size, p]); return at.get(k)[0]; }));
  return `<mesh><vertices>${[...at.values()].map(([, p]) => `<vertex x="${p[0]}" y="${p[1]}" z="${p[2]}"/>`).join("")}</vertices><triangles>${
    tri.map((t) => `<triangle v1="${t[0]}" v2="${t[1]}" v3="${t[2]}"/>`).join("")}</triangles></mesh>`;
}

export const RELS = `<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="r0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>`;
export const model = (inside, unit = "millimeter") => `<?xml version="1.0"?><model unit="${unit}" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">${inside}</model>`;
export const threemf = (inside, unit) => packed([["_rels/.rels", RELS], ["3D/3dmodel.model", model(inside, unit)]]);

// a blue plate, and a red knob twice, the second at half its size
export const parts = () => threemf(`<resources><basematerials id="1"><base name="red" displaycolor="#C0392B"/><base name="blue" displaycolor="#2E6DA4FF"/></basematerials>
<object id="2" name="Base &amp; plate" pid="1" pindex="1">${mesh(plate(60, 40, 6, [20, 20], 9))}</object><object id="3" name="Knob" pid="1" pindex="0">${mesh(ball([0, 0, 0], 8, 24))}</object>
<object id="4"><components><component objectid="2"/><component objectid="3" transform="1 0 0 0 1 0 0 0 1 46 20 12"/><component objectid="3" transform="0.5 0 0 0 0.5 0 0 0 0.5 20 20 4"/></components></object></resources><build><item objectid="4"/></build>`);
