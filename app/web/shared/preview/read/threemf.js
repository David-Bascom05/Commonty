// 3MF (its Core Specification, with the Materials extension's plain colours and
// the Production extension's objects in files of their own): objects as parts in
// millimetres, and where the build places them.
"use strict";

import { Bad, Budget, Grow, MOST_PARTS, MOST_PLACED, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS } from "./bytes.js";
import { Tags } from "./xml.js";
import { Zip } from "./zip.js";

const START = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
const UNITS = { micron: 1e-3, millimeter: 1, centimeter: 10, inch: 25.4, foot: 304.8, meter: 1000 };
const NOT_IT = "This 3MF file holds no 3D model.";
const DAMAGED = "This 3MF file is damaged.";
const DEEPEST = 32;
export const HERE = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];

// 3MF's row vectors: first `a`, then `b`
export function then(a, b) {
  const o = new Array(12);
  for (let r = 0; r < 4; r++) {
    for (let c = 0; c < 3; c++) o[r * 3 + c] = a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c] + (r === 3 ? b[9 + c] : 0);
  }
  return o;
}

function matrix(s, scale) {
  if (s === null) return HERE;
  const m = s.trim().split(/\s+/).map(Number);
  if (m.length !== 12 || !m.every(Number.isFinite)) throw new Bad(DAMAGED);
  for (let k = 9; k < 12; k++) m[k] *= scale;
  return m;
}
const colour = (s) => { const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})/i.exec(s ?? ""); return m ? [1, 2, 3].map((i) => parseInt(m[i], 16)) : null; };

// One model file's objects, by id, and its build's items. `left` is the whole
// package's: a file more gives no more of anything
function model(b, left) {
  const t = new Tags(b, ["triangle", "vertex", "object", "component", "item", "base", "color", "basematerials", "colorgroup", "model"]);
  const objects = new Map(), groups = new Map(), items = [];
  let scale = 1, now = null, group = null, any = false;
  while (t.next()) {
    if (t.close) {
      if (t.name === "object") now = null;
      else if (t.name === "basematerials" || t.name === "colorgroup") group = null;
      continue;
    }
    switch (t.name) {
      case "vertex": {
        if (!now) throw new Bad(DAMAGED);
        left.corners.take();
        now.at ??= new Grow(Float64Array, MOST_TRIANGLES * 9, TOO_MANY);
        const x = t.num("x"), y = t.num("y"), z = t.num("z");
        now.at.push3(x * scale, y * scale, z * scale);
        break;
      }
      case "triangle": {
        if (!now) throw new Bad(DAMAGED);
        const n = now.at ? now.at.n / 3 : 0, v1 = t.num("v1"), v2 = t.num("v2"), v3 = t.num("v3");
        if (!(v1 >= 0 && v1 < n && v2 >= 0 && v2 < n && v3 >= 0 && v3 < n)) throw new Bad(DAMAGED);
        left.triangles.take();
        now.tri ??= new Grow(Uint32Array, MOST_TRIANGLES * 3, TOO_MANY);
        now.tri.push3(v1, v2, v3);
        // a colour of its own: its group's and its first corner's
        const own = t.attr("p1") >= 0;
        const c = own ? (groups.get(t.text("pid") ?? now.pid)?.[t.num("p1")] ?? null) : null;
        if (c && !now.paint) now.paint = new Map();
        if (c) now.paint.set(now.tri.n / 3 - 1, c);
        break;
      }
      case "model": {
        any = true;
        scale = UNITS[t.text("unit") ?? "millimeter"];
        if (!scale) throw new Bad(DAMAGED);
        break;
      }
      case "basematerials": case "colorgroup": left.parts.take(); groups.set(t.text("id"), group = []); break;
      case "base": left.colours.take(); group?.push(colour(t.text("displaycolor"))); break;
      case "color": left.colours.take(); group?.push(colour(t.text("color"))); break;
      case "object": {
        left.parts.take();
        const pid = t.text("pid");
        now = { name: (t.text("name") ?? "").slice(0, 200), pid, colour: groups.get(pid)?.[t.num("pindex")] ?? null,
          at: null, tri: null, paint: null, made: [] };
        objects.set(t.text("id"), now);
        if (t.empty) now = null;
        break;
      }
      case "component": {
        if (!now) throw new Bad(DAMAGED);
        left.uses.take();
        now.made.push({ file: t.text("path"), id: t.text("objectid"), m: matrix(t.text("transform"), scale) });
        break;
      }
      case "item": left.uses.take(); items.push({ file: t.text("path"), id: t.text("objectid"), m: matrix(t.text("transform"), scale) }); break;
      default:
    }
  }
  if (!any) throw new Bad(NOT_IT);
  return { objects, items };
}

// { parts: [{ name, colour, at, tri, paint }], placed: [{ part, m, name }] }
export async function threemf(b) {
  const zip = new Zip(b);
  let first = null;
  if (zip.has("_rels/.rels")) {
    const t = new Tags(await zip.read("_rels/.rels"), ["Relationship"]);
    while (!first && t.next()) if (t.name && t.text("Type") === START) first = t.text("Target");
  }
  first ??= "3D/3dmodel.model";
  if (!zip.has(first)) throw new Bad(NOT_IT);
  const left = {
    triangles: new Budget(MOST_TRIANGLES, TOO_MANY), corners: new Budget(MOST_TRIANGLES * 3, TOO_MANY), drawn: new Budget(MOST_TRIANGLES, TOO_MANY),
    parts: new Budget(MOST_PARTS, TOO_MANY_PARTS), uses: new Budget(MOST_PLACED, TOO_MANY_PARTS), placed: new Budget(MOST_PLACED, TOO_MANY_PARTS), colours: new Budget(100_000, "This model has more colours than can be shown here."),
  };
  const key = (f) => f.replace(/^\/+/, "").toLowerCase();
  const files = new Map();
  const open = async (f) => {
    if (!files.has(key(f))) {
      if (files.size >= 2000 || !zip.has(f)) throw new Bad(DAMAGED);
      files.set(key(f), model(await zip.read(f), left));
    }
    return files.get(key(f));
  };
  const parts = [], placed = [], at = new Map();
  let steps = 0;
  const place = async (file, id, m, name, deep) => {
    if (deep > DEEPEST || ++steps > MOST_PLACED * 2) throw new Bad("This model is nested too deeply to be shown here.");
    const o = (await open(file)).objects.get(id);
    if (!o) throw new Bad(DAMAGED);
    const called = o.name || name;
    if (o.tri) {
      left.placed.take();
      left.drawn.take(o.tri.n / 3);
      if (!at.has(o)) { at.set(o, parts.length); parts.push({ name: called, colour: o.colour, at: o.at.done(), tri: o.tri.done(), paint: o.paint }); }
      placed.push({ part: at.get(o), m, name: called });
    }
    for (const c of o.made) await place(c.file ?? file, c.id, then(c.m, m), called, deep + 1);
  };
  const main = await open(first);
  for (const it of main.items) await place(it.file ?? first, it.id, it.m, "", 0);
  // a file that builds nothing: its objects as they are, those of no other
  if (!placed.length) {
    const within = new Set([...main.objects.values()].flatMap((o) => o.made.filter((c) => !c.file).map((c) => c.id)));
    for (const id of main.objects.keys()) if (!within.has(id)) await place(first, id, HERE, "", 0);
  }
  if (!placed.length) throw new Bad(NOT_IT);
  return { parts, placed };
}
