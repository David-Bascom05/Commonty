// Collada (.dae), as robots have their shapes in: triangles, where the scene
// puts them, and the plain colour of each. No skins, pictures or movement.
"use strict";

import { Bad, Budget, Grow, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS, num, space } from "./bytes.js";
import { HERE, then } from "./threemf.js";
import { Tags } from "./xml.js";

const DAMAGED = "This Collada file is damaged.";
const DEEPEST = 32;
const TAGS = ["COLLADA", "unit", "effect", "material", "instance_effect", "diffuse", "color", "geometry", "mesh", "source", "float_array", "accessor", "vertices", "input",
  "triangles", "polylist", "polygons", "p", "vcount", "visual_scene", "node", "matrix", "translate", "rotate", "scale", "instance_geometry", "instance_node", "instance_material", "instance_visual_scene"];

// the numbers between this tag and the next
function numbers(t, Type, most) {
  const out = new Grow(Type, most, TOO_MANY), b = t.b;
  let at = t.at;
  for (;;) {
    while (at < b.length && space(b[at])) at++;
    if (at >= b.length || b[at] === 60) return out.done();
    out.push(num(b, at, b.length));
    if (num.end === at) throw new Bad(DAMAGED);
    at = num.end;
  }
}
const ref = (s) => (s ?? "").replace(/^#/, "");

// a node's own steps as 3MF writes a place: rows, applied last step first
function step(name, v) {
  if (!v.every(Number.isFinite)) throw new Bad(DAMAGED);
  if (name === "matrix" && v.length === 16) return [v[0], v[4], v[8], v[1], v[5], v[9], v[2], v[6], v[10], v[3], v[7], v[11]];
  if (name === "translate" && v.length === 3) return [1, 0, 0, 0, 1, 0, 0, 0, 1, ...v];
  if (name === "scale" && v.length === 3) return [v[0], 0, 0, 0, v[1], 0, 0, 0, v[2], 0, 0, 0];
  if (name === "rotate" && v.length === 4) return turned(v, (v[3] * Math.PI) / 180);
  throw new Bad(DAMAGED);
}
// about an axis through nothing
export function turned([x, y, z], by) {
  const l = Math.hypot(x, y, z) || 1, c = Math.cos(by), s = Math.sin(by), k = 1 - c;
  x /= l; y /= l; z /= l;
  return [c + x * x * k, y * x * k + z * s, z * x * k - y * s, x * y * k - z * s, c + y * y * k, z * y * k + x * s, x * z * k + y * s, y * z * k - x * s, c + z * z * k, 0, 0, 0];
}

// { parts: [{ name, colour, soup }] } in metres. `left` counts for every
// file of a robot together: { triangles, parts }
export function collada(b, left = { triangles: new Budget(MOST_TRIANGLES, TOO_MANY), parts: new Budget(10_000, TOO_MANY_PARTS) }) {
  const t = new Tags(b, TAGS);
  const colours = new Map(), effects = new Map(), shapes = new Map(), nodes = new Map(), scenes = new Map(), stack = [];
  let any = false, unit = 1, effect = null, material = null, diffuse = false, shape = null, source = null, from = null, piece = null, scene = null, shown = null, use = null;
  while (t.next()) {
    const id = t.close ? null : t.text("id");
    if (t.close) {
      if (t.name === "effect") effect = null;
      else if (t.name === "material") material = null;
      else if (t.name === "diffuse") diffuse = false;
      else if (t.name === "geometry") shape = null;
      else if (t.name === "vertices") from = null;
      else if (t.name === "source") source = null;
      else if (t.name === "node") stack.pop();
      else if (t.name === "visual_scene") scene = null;
      else if (t.name === "instance_geometry") use = null;
      else if (t.name === "triangles" || t.name === "polylist" || t.name === "polygons") { if (shape && piece) shape.pieces.push(piece); piece = null; }
      continue;
    }
    switch (t.name) {
      case "COLLADA": any = true; break;
      case "unit": { const v = t.num("meter"); if (v > 0 && v < 1e6) unit = v; break; }
      case "effect": effect = id; break;
      case "material": left.parts.take(); material = id; break;
      case "instance_effect": if (material) effects.set(material, ref(t.text("url"))); break;
      case "diffuse": diffuse = true; break;
      case "color": if (diffuse && effect) { const v = numbers(t, Float64Array, 16); if (v.length >= 3) colours.set(effect, [...v.subarray(0, 3)].map((x) => Math.round(Math.min(1, Math.max(0, x)) * 255) || 0)); } break;
      case "geometry": left.parts.take(); shape = { sources: new Map(), corners: null, pieces: [] }; shapes.set(id, shape); break;
      case "source": if (shape) shape.sources.set(id, source = { at: null, step: 3 }); break;
      case "float_array": if (source) source.at = numbers(t, Float32Array, MOST_TRIANGLES * 9); break;
      case "accessor": if (source) { const n = t.num("stride"); source.step = n >= 1 && n <= 64 ? n : 1; } break;
      case "vertices": from = id; break;
      case "input": {
        const what = t.text("semantic");
        if (from !== null && shape && what === "POSITION") shape.corners = { id: from, of: ref(t.text("source")) };
        else if (piece) { const o = t.num("offset"); if (!(o >= 0 && o < 64)) throw new Bad(DAMAGED); piece.wide = Math.max(piece.wide, o + 1); if (what === "VERTEX") Object.assign(piece, { off: o, of: ref(t.text("source")) }); }
        break;
      }
      case "triangles": case "polylist": case "polygons": piece = { material: t.text("material"), three: t.name === "triangles", each: t.name === "polygons", wide: 1, off: 0, of: "", counts: null, p: [] }; break;
      case "vcount": if (piece) piece.counts = numbers(t, Uint32Array, MOST_TRIANGLES); break;
      case "p": if (piece) { left.parts.take(); piece.p.push(numbers(t, Uint32Array, MOST_TRIANGLES * 12)); } break;
      case "visual_scene": scenes.set(id, scene = { made: [], kids: [], uses: [], m: HERE }); break;
      case "node": {
        left.parts.take();
        if (stack.length >= DEEPEST) throw new Bad("This model is nested too deeply to be shown here.");
        const n = { name: (t.text("name") ?? id ?? "").slice(0, 200), m: HERE, kids: [], uses: [] };
        if (id) nodes.set(id, n);
        (stack.at(-1) ?? scene)?.kids.push(n);
        if (!t.empty) stack.push(n);
        break;
      }
      case "matrix": case "translate": case "rotate": case "scale": { const n = stack.at(-1); if (n) n.m = then(step(t.name, [...numbers(t, Float64Array, 16)]), n.m); break; }
      case "instance_geometry": left.parts.take(); use = { shape: ref(t.text("url")), materials: new Map() }; stack.at(-1)?.uses.push(use); if (t.empty) use = null; break;
      case "instance_material": if (use && use.materials.size < 1000) use.materials.set(t.text("symbol"), ref(t.text("target"))); break;
      case "instance_node": left.parts.take(); stack.at(-1)?.uses.push({ node: ref(t.text("url")) }); break;
      case "instance_visual_scene": shown = ref(t.text("url")); break;
      default:
    }
  }
  if (!any) throw new Bad("This is not a Collada file.");
  const parts = [];
  let steps = 0;
  // its coordinates as they are written, whatever it calls up: so robots are drawn elsewhere
  const base = [unit, 0, 0, 0, unit, 0, 0, 0, unit, 0, 0, 0];
  const draw = (u, m, name) => {
    const s = shapes.get(u.shape);
    if (!s) return;
    const flip = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6]) < 0;
    for (const g of s.pieces) {
      const from = s.sources.get(s.corners?.id === g.of ? s.corners.of : g.of);
      if (!from?.at) throw new Bad(DAMAGED);
      const n = Math.floor(from.at.length / from.step);
      left.parts.take();
      const soup = new Grow(Float32Array, MOST_TRIANGLES * 9, TOO_MANY);
      const corner = (p, k) => {
        const c = p[k * g.wide + g.off];
        if (!(c < n)) throw new Bad(DAMAGED);
        const o = c * from.step, x = from.at[o], y = from.at[o + 1], z = from.at[o + 2];
        soup.push3(x * m[0] + y * m[3] + z * m[6] + m[9], x * m[1] + y * m[4] + z * m[7] + m[10], x * m[2] + y * m[5] + z * m[8] + m[11]);
      };
      for (const p of g.p) {
        const have = Math.floor(p.length / g.wide), counts = g.three ? null : g.each ? [have] : g.counts ?? [];
        const three = (a, b, c) => { left.triangles.take(); corner(p, a); corner(p, flip ? c : b); corner(p, flip ? b : c); };
        if (!counts) { for (let k = 0; k + 2 < have; k += 3) three(k, k + 1, k + 2); continue; }
        let at = 0;
        for (const c of counts) { if (at + c > have) throw new Bad(DAMAGED); for (let k = 1; k + 1 < c; k++) three(at, at + k, at + k + 1); at += c; }
      }
      if (soup.n) parts.push({ name, colour: colours.get(effects.get(u.materials.get(g.material) ?? g.material)) ?? null, soup: soup.done() });
    }
  };
  const place = (n, m, name, deep) => {
    if (deep > DEEPEST || ++steps > 20_000) throw new Bad("This model is nested too deeply to be shown here.");
    const here = then(n.m, m), called = n.name || name;
    for (const u of n.uses) if (u.shape !== undefined) draw(u, here, called); else if (nodes.has(u.node)) place(nodes.get(u.node), here, called, deep + 1);
    for (const k of n.kids) place(k, here, called, deep + 1);
  };
  const top = scenes.get(shown) ?? scenes.values().next().value;
  if (top) place(top, base, "", 0);
  if (!parts.length) throw new Bad("This file holds nothing that can be drawn.");
  return { parts };
}
