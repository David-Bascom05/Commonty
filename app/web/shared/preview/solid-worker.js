// Reads a file away from the page: whatever the file does, the page goes on,
// and ends this when it takes too long (open.js).
"use strict";

import { Bad } from "./read/bytes.js";
import { serve } from "./read/given.js";
import { obj } from "./read/obj.js";
import { assembly, shapes } from "./read/shapes.js";
import { stl } from "./read/stl.js";
import { threemf } from "./read/threemf.js";
import { urdf } from "./read/urdf.js";
import { gathered, middleOf, placedAt, ready } from "./read/mesh.js";
import { besides, closed } from "./read/alike.js";
import { apart, edgesOf } from "./read/apart.js";
import { memory } from "./read/draw.js";
import { handedOver, light, lightly, shared } from "./read/light.js";

// a STEP file comes as commonty-shapes drew it (core/shapes)
const READ = { stl, "3mf": threemf, step: shapes, urdf, obj };
async function read(kind, b, name, need) {
  const found = await READ[kind](b, name, need);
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
// what was read, kept while its parts can be shown and hidden, and as it is drawn
let whole = null;
const send = (what) => postMessage(what, [...new Set([what.model, what.old, what.now, what.over].filter(Boolean).flatMap((m) => [...memory(m.full), ...memory(m.light)]))]);

serve(Object.keys(READ), async ({ kind, name, from, old: was_, now: is_ }, need) => {
  if (!was_) {
    const g = await read(kind, is_, name, need("now"));
    const l = lightOf(g), middle = middleOf(g);
    // a large model's light one alone, to have something to turn at once
    if (l) send({ is: "first", model: { min: g.min, max: g.max, middle, triangles: 0, long: 0, full: lightly(l, g.parts, g.all.map((p) => placedAt(p, middle))), light: null } });
    const made = ready(g), tree = g.placed?.[0]?.path && g.all.length > 1 ? assembly(g.all.map((p) => g.placed[p.of])) : null;
    if (tree) whole = { g, made };
    send({ is: "done", tree, left: g.left ?? 0, model: handedOver(made, l, () => lightOf(g, true)) });
    return;
  }
  // the shapes of a STEP file are not the file; a robot's meshes or a model's colours may differ where it doesn't
  const same = was_.length === is_.length && was_.every((v, i) => v === is_[i]) ? (kind === "step" ? "drawn" : kind === "urdf" || kind === "obj" ? null : "file") : null;
  const [old, now] = [await read(kind, was_, from, need("old")), await read(kind, is_, name, need("now"))];
  const middle = middleOf({ min: old.min.map((v, k) => Math.min(v, now.min[k])), max: old.max.map((v, k) => Math.max(v, now.max[k])) });
  const was = ready(old, middle), is = ready(now, middle), edges = edgesOf(is);
  send({ is: "pair", old: handedOver(was, lightOf(old), () => lightOf(old, true)), now: handedOver(is, lightOf(now), () => lightOf(now, true)) });
  let over = null, said = null;
  try {
    const o = apart(old, now, middle, edges), { names, count, colours } = besides(old, now);
    said = { same, names, count, colours: colours.size > 0, changed: o.changed, near: o.agrees && closed(old) && closed(now) ? o.near : null, some: !o.agrees };
    if (!o.changed && colours.size) {
      // the parts of another colour in it, the rest as what stayed; made
      // anew, as what was sent is gone from here
      const made = ready(now, middle), paint = paints(now), of = (part, t) => (colours.has(part) ? paint(part, t) : null);
      made.parts.forEach((p, i) => { if (p && !colours.has(i)) Object.assign(p, { is: "same", paint: null, colour: null }); });
      over = handedOver(made, light(now.welded, now.all, of), () => light(now.welded, now.all, of, true));
    } else {
      const whole = shared(o.parts);
      over = handedOver(o, light(whole, o.placed), () => light(whole, o.placed, undefined, true));
    }
  } catch (e) { if (!(e instanceof Bad || e instanceof RangeError)) throw e; }
  send({ is: "over", over, said: over && said });
}, ({ hidden, no }) => {
  // without those of the assembly that are hidden: the rest stands where it did
  const off = new Set(hidden), keep = (_, k) => !off.has(k), g = { ...whole.g, all: whole.g.all.filter(keep) }, made = { ...whole.made, placed: whole.made.placed.filter(keep) };
  // and nothing to draw is a picture too
  const none = { full: [], light: null, long: 0, triangles: 0 }, { min, max, middle } = whole.made;
  const l = made.placed.length ? lightOf(g) : null;
  send({ is: "some", no, model: made.placed.length ? handedOver(made, l, () => lightOf(g, true)) : { ...none, min, max, middle } });
});
