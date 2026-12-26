// A finished model as the few pieces that are drawn: a call to the card costs
// about as much for ten triangles as for thousands, so small parts are put
// where they stand and drawn together, and only a large one is drawn by
// itself, once for each place. What the viewer (view3d.js) takes:
//   [{ m, is, colour, pos, nor, paint, edges }]
// `m` a 4x4 by columns, or null where the corners stand in place; `is` what a
// change made of it ("same", "added", "removed"), or null
"use strict";

const ALONE = 2_000; // triangles a part has to be drawn by itself
const BATCH = 20_000; // triangles, or lines, drawn together

export function drawing(parts, placed, { all = false } = {}) {
  const out = [], open = new Map();
  const close = (key) => { const list = open.get(key); if (list?.length) out.push(together(parts, list)); open.delete(key); };
  placed.forEach(({ part, m }) => {
    const p = parts[part];
    if (!p) return;
    const corners = p.pos.length / 3, lines = p.edges.length / 6;
    if (!corners && !lines) return;
    if (!all && corners / 3 > ALONE) { out.push({ m, is: p.is ?? null, colour: p.colour ?? null, pos: p.pos, nor: p.nor, paint: p.paint, edges: p.edges }); return; }
    const key = p.is ?? "";
    let list = open.get(key);
    if (list && (list.corners + corners > BATCH * 3 || list.lines + lines > BATCH)) { close(key); list = null; }
    if (!list) { list = []; list.corners = list.lines = 0; open.set(key, list); }
    list.push({ p, m });
    list.corners += corners;
    list.lines += lines;
  });
  for (const key of [...open.keys()]) close(key);
  return out;
}

function together(parts, list) {
  const pos = new Float32Array(list.corners * 3), nor = new Int8Array(list.corners * 4), edges = new Float32Array(list.lines * 6);
  const { is } = list[0].p, paint = !is && list.some(({ p }) => p.paint || p.colour) ? new Uint8Array(list.corners * 4) : null;
  let c = 0, l = 0;
  for (const { p, m } of list) {
    const n = p.pos.length / 3, e = p.edges.length / 3;
    const put = (from, to, a, b) => {
      const x = from[a], y = from[a + 1], z = from[a + 2];
      for (let d = 0; d < 3; d++) to[b + d] = x * m[d] + y * m[4 + d] + z * m[8 + d] + m[12 + d];
    };
    for (let v = 0; v < n; v++) {
      put(p.pos, pos, v * 3, (c + v) * 3);
      if (p.nor) {
        const x = p.nor[v * 4], y = p.nor[v * 4 + 1], z = p.nor[v * 4 + 2];
        const a = x * m[0] + y * m[4] + z * m[8], b = x * m[1] + y * m[5] + z * m[9], q = x * m[2] + y * m[6] + z * m[10], s = 127 / (Math.hypot(a, b, q) || 1);
        nor[(c + v) * 4] = Math.round(a * s); nor[(c + v) * 4 + 1] = Math.round(b * s); nor[(c + v) * 4 + 2] = Math.round(q * s);
      }
    }
    if (paint && p.paint) paint.set(p.paint, c * 4);
    else if (paint && p.colour) for (let v = 0; v < n; v++) paint.set([...p.colour, 255], (c + v) * 4);
    for (let v = 0; v < e; v++) put(p.edges, edges, v * 3, (l * 2 + v) * 3);
    c += n;
    l += e / 2;
  }
  return { m: null, is: is ?? null, colour: null, pos, nor, paint, edges };
}

// every array's memory, to be handed over and not copied
export const memory = (pieces) => [...new Set((pieces ?? []).flatMap((p) => [p.pos.buffer, p.nor?.buffer, p.paint?.buffer, p.edges.buffer]).filter(Boolean))];
