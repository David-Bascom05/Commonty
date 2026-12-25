// Reads a file away from the page: whatever the file does, the page goes on,
// and ends this when it takes too long (open.js).
"use strict";

import { Bad } from "./read/bytes.js";
import { serve } from "./read/given.js";
import { stl } from "./read/stl.js";
import { threemf } from "./read/threemf.js";
import { gathered, middleOf, placedAt, ready } from "./read/mesh.js";
import { apart, edgesOf } from "./read/apart.js";
import { memory } from "./read/draw.js";
import { handedOver, light, lightly, shared } from "./read/light.js";

const READ = { stl, "3mf": threemf };
async function read(kind, b) {
  const found = await READ[kind](b);
  return { ...found, ...gathered(found) };
}

// the colours of a part's triangles, where they have their own
const paints = (g) => (part, t) => {
  const p = g.parts[part];
  if (!p.paint) return null;
  const own = p.paint.get(g.welded[part].from[t]);
  return own ? [...own, 255] : [...(p.colour ?? [0, 0, 0]), p.colour ? 255 : 0];
};
const lightOf = (g, must) => light(g.welded, g.all, paints(g), must);
const send = (what) => postMessage(what, [...new Set([what.model, what.old, what.now, what.over].filter(Boolean).flatMap((m) => [...memory(m.full), ...memory(m.light)]))]);

serve(Object.keys(READ), async ({ kind, old: was_, now: is_ }) => {
  if (!was_) {
    const g = await read(kind, is_);
    const l = lightOf(g), middle = middleOf(g);
    // a large model's light one alone, to have something to turn at once
    if (l) send({ is: "first", model: { min: g.min, max: g.max, middle, triangles: 0, long: 0, full: lightly(l, g.parts, g.all.map((p) => placedAt(p, middle))), light: null } });
    send({ is: "done", model: handedOver(ready(g), l, () => lightOf(g, true)) });
    return;
  }
  const [old, now] = [await read(kind, was_), await read(kind, is_)];
  const middle = middleOf({ min: old.min.map((v, k) => Math.min(v, now.min[k])), max: old.max.map((v, k) => Math.max(v, now.max[k])) });
  const was = ready(old, middle), is = ready(now, middle), edges = edgesOf(is);
  send({ is: "pair", old: handedOver(was, lightOf(old), () => lightOf(old, true)), now: handedOver(is, lightOf(now), () => lightOf(now, true)) });
  let over = null;
  try {
    const o = apart(old, now, middle, edges), whole = shared(o.parts);
    over = handedOver(o, light(whole, o.placed), () => light(whole, o.placed, undefined, true));
  } catch (e) { if (!(e instanceof Bad || e instanceof RangeError)) throw e; }
  send({ is: "over", over });
});
