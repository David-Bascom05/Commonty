// What commonty-shapes writes of a DWG drawing (core/shapes/program/src/dwg.rs)
// as a plan: a layer for each of its own. That program had a hostile file in
// its hands, so nothing here is taken on its word.
"use strict";

import { Bad, Budget } from "./bytes.js";
import { GROUND } from "./board.js";
import { lit } from "./dxf.js";
import { Plan } from "./plan.js";

const DAMAGED = "This drawing can't be read.", TOO_MUCH = "This drawing has more in it than can be shown here.";
const MOST_POINTS = 4_000_000, MOST_LAYERS = 20_000;

export function dwg(b) {
  const see = new DataView(b.buffer, b.byteOffset, b.byteLength), text = new TextDecoder();
  let at = 0;
  const take = (n) => { if (n > b.length - at) throw new Bad(DAMAGED); at += n; return at - n; };
  const count = () => see.getUint32(take(4), true);
  const colour = () => { const i = take(3); return lit([b[i], b[i + 1], b[i + 2]]); };
  if (count() !== 0x47574443 || count() !== 1) throw new Bad(DAMAGED);
  const mm = see.getFloat64(take(8), true);
  const layers = [], many = count();
  if (many > MOST_LAYERS) throw new Bad(TOO_MUCH);
  for (let i = 0; i < many; i++) {
    const n = count();
    if (n > 1000) throw new Bad(DAMAGED);
    const from = take(n);
    layers.push({ name: text.decode(b.subarray(from, from + n)), colour: colour(), off: b[take(1)] === 1 });
  }

  // twice through: where it all is, then the lines themselves, about there
  const items = count(), first = at, points = new Budget(MOST_POINTS, TOO_MUCH);
  function each(what) {
    at = first;
    for (let i = 0; i < items; i++) {
      const entity = count(), layer = layers[count()], tint = colour(), kind = b[take(1)], rings = [];
      if (!layer || kind > 3) throw new Bad(DAMAGED);
      for (let left = count(); left > 0; left--) {
        const n = count();
        rings.push([take(n * 16), n]);
      }
      what(entity, layer, tint, kind, rings);
    }
  }
  const lo = [Infinity, Infinity], hi = [-Infinity, -Infinity];
  each((_, layer, tint, kind, rings) => {
    for (const [from, n] of rings) {
      points.take(n);
      for (let i = 0; i < n * 2; i++) { const v = see.getFloat64(from + i * 8, true), d = i & 1; if (!Number.isFinite(v)) throw new Bad(DAMAGED); if (v < lo[d]) lo[d] = v; if (v > hi[d]) hi[d] = v; }
    }
  });
  const left = count();
  if (at !== b.length) throw new Bad(DAMAGED);

  // its measure; one of a whole country is in metres, and starts near nought
  const known = mm > 0 && mm <= 1e6;
  let k = known ? mm : 1, unit = known ? "mm" : "";
  if (Math.max(hi[0] - lo[0], hi[1] - lo[1]) * k > 5e6) { k /= 1000; unit = known ? "m" : ""; }
  const far = lo.map((v) => (Number.isFinite(v) ? Math.trunc((v * k) / 1e6) * 1e6 : 0));
  const plan = new Plan(), t = [k, 0, 0, -k, -far[0], far[1]];
  let last = null;
  each((entity, layer, tint, kind, rings) => {
    if (entity !== last) plan.end();
    last = entity;
    const on = plan.layer(layer.name, { colour: layer.colour }), own = { t, colour: tint === layer.colour ? undefined : tint };
    const all = rings.map(([from, n]) => Array.from({ length: n * 2 }, (_, i) => see.getFloat64(from + i * 8, true)));
    if (kind === 2) { const whole = all.filter((r) => r.length >= 6); if (whole.length) on.area(whole, own); return; }
    for (const r of all) {
      if (kind === 3) for (let i = 0; i + 3 < r.length; i += 4) on.line(r.slice(i, i + 4), 0, own); else if (r.length) on.line(kind === 1 ? [...r, r[0], r[1]] : r, 0, own);
    }
  });
  plan.end();
  plan.left = left;
  const off = new Map(layers.map((l) => [l.name, l.off]));
  const rows = plan.layers.filter((l) => l.from.n).map((l) => ({ name: l.name, label: l.name, colour: l.colour, off: off.get(l.name) ?? false })).sort((x, y) => x.label.localeCompare(y.label, "en", { numeric: true }));
  return { plan, layers: rows, ground: GROUND, cut: null, unit };
}
