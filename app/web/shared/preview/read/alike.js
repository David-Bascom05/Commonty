// What else than its shape changed between two models: the names of their
// parts, and the colours. And whether a model's surface is closed, without
// which nothing can be said of what lies between the places compared.
"use strict";

const EDGES = 1 << 26; // corners that can be paired in one exact number

// every edge between two faces, whichever way round they are written
export function closed(g) {
  for (const part of new Set(g.all.map((p) => p.part))) {
    const { at, tri } = g.welded[part], n = at.length / 3, open = new Set();
    if (n > EDGES) return false;
    for (let t = 0; t < tri.length; t += 3) {
      for (let k = 0; k < 3; k++) {
        const a = tri[t + k], b = tri[t + ((k + 1) % 3)], key = Math.min(a, b) * EDGES + Math.max(a, b);
        if (!open.delete(key)) open.add(key);
      }
    }
    if (open.size) return false;
  }
  return true;
}

const nameOf = (g, k) => { const p = g.all[k], path = g.placed?.[p.of]?.path; return path?.length ? path.join("\n") : p.name || (g.parts[p.part].name ?? ""); };
const shadeOf = (p, t) => { const c = p.paint?.get(t) ?? p.colour; return c ? c.join() : ""; };

// how much of a part has each colour
function shades(g, part) {
  const { at, tri, from } = g.welded[part], p = g.parts[part], out = new Map();
  let all = 0;
  for (let t = 0; t < tri.length; t += 3) {
    const [a, b, c] = [tri[t] * 3, tri[t + 1] * 3, tri[t + 2] * 3], u = [0, 1, 2].map((k) => at[b + k] - at[a + k]), v = [0, 1, 2].map((k) => at[c + k] - at[a + k]);
    const area = Math.hypot(u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]), is = shadeOf(p, from[t / 3]);
    out.set(is, (out.get(is) ?? 0) + area);
    all += area;
  }
  return { out, all };
}
const equal = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

// whether two uses of a part differ in colour: triangle by triangle where they
// are cut alike, else by how much of each there is
function recoloured(old, i, now, j) {
  const a = old.welded[i], b = now.welded[j], p = old.parts[i], q = now.parts[j];
  if (!p.paint && !q.paint) return shadeOf(p) !== shadeOf(q);
  if (equal(a.tri, b.tri) && equal(a.at, b.at)) return a.from.some((t, k) => shadeOf(p, t) !== shadeOf(q, b.from[k]));
  const x = shades(old, i), y = shades(now, j);
  return [...new Set([...x.out.keys(), ...y.out.keys()])].some((c) => Math.abs((x.out.get(c) ?? 0) / (x.all || 1) - (y.out.get(c) ?? 0) / (y.all || 1)) > 0.001);
}

// { names, count, colours }: whether names changed, or how many parts there
// are (one more is no other name), and the numbers of `now`'s parts
// whose colours did. Parts are paired by name, and what is left by its order
export function besides(old, now) {
  const left = new Map(), pairs = [], renamed = [], colours = new Set(), seen = new Set();
  old.all.forEach((_, k) => { const n = nameOf(old, k), list = left.get(n); if (list) list.push(k); else left.set(n, [k]); });
  for (const list of left.values()) list.reverse();
  now.all.forEach((_, k) => { const had = left.get(nameOf(now, k))?.pop(); if (had === undefined) renamed.push(k); else pairs.push([had, k]); });
  const gone = [...left.values()].flat().sort((a, b) => a - b), names = renamed.length > 0 && gone.length > 0, count = renamed.length !== gone.length;
  if (gone.length === renamed.length) renamed.forEach((k, i) => pairs.push([gone[i], k]));
  for (const [k, l] of pairs) {
    const i = old.all[k].part, j = now.all[l].part, both = `${i} ${j}`;
    if (seen.has(both)) continue;
    seen.add(both);
    if (recoloured(old, i, now, j)) colours.add(j);
  }
  return { names, count, colours };
}
