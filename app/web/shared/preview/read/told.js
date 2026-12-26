// What of a drawing is not in another: item by item, in whatever order the two
// have them. An item's number (plan.js) only finds those that may be the same;
// the same is said of two that are, in every point, width, colour and letter.
"use strict";

import { FINE, LETTER } from "./plan.js";

// a drawing made so that many different items have one number: past this many
// tries for the whole of it, one that stayed may be called removed and added,
// never the other way about
const TRIES = 2_000_000;

// where each item's shapes are: for item i the runs start[i] to start[i + 1],
// each the shapes `from` to `to` of a layer
function runs(plan) {
  const n = plan.items.length, start = new Uint32Array(n + 1);
  const each = (f) => plan.layers.forEach((l, layer) => {
    const { a: item } = l.item, all = l.from.n;
    for (let i = 0, j; i < all; i = j) { for (j = i + 1; j < all && item[j] === item[i];) j++; f(item[i], layer, i, j); }
  });
  each((item) => { start[item + 1]++; });
  for (let i = 0; i < n; i++) start[i + 1] += start[i];
  const layer = new Uint32Array(start[n]), from = new Uint32Array(start[n]), to = new Uint32Array(start[n]), at = start.slice();
  each((item, l, i, j) => { const k = at[item]++; layer[k] = l; from[k] = i; to[k] = j; });
  return { plan, start, layer, from, to };
}

function alike(p, a, q, b, n) {
  const ends = (l, i) => (i + 1 < l.from.n ? l.from.a[i + 1] : l.pts.n);
  for (let k = 0; k < n; k++, a++, b++) {
    if (p.kind.a[a] !== q.kind.a[b] || p.plan.tints[p.tint.a[a]] !== q.plan.tints[q.tint.a[b]]) return false;
    const w = p.width.a[a], v = q.width.a[b];
    if (p.kind.a[a] === LETTER ? p.letters[w] !== q.letters[v] : w !== v) return false;
    let i = p.from.a[a], j = q.from.a[b];
    const end = ends(p, a);
    if (end - i !== ends(q, b) - j) return false;
    for (; i < end; i++, j++) if (p.pts.a[i] !== q.pts.a[j] && Math.round(p.pts.a[i] * FINE) !== Math.round(q.pts.a[j] * FINE)) return false;
  }
  return true;
}

// for each item of both, 1 where the other has none like it
export function told(old, now) {
  old.end(); now.end();
  const a = runs(old), b = runs(now), there = old.layers.map((l) => now.layers.findIndex((m) => m.name === l.name));
  const same = (i, j) => {
    const n = a.start[i + 1] - a.start[i], first = b.start[j], last = b.start[j + 1];
    if (last - first !== n) return false;
    for (let k = a.start[i]; k < a.start[i + 1]; k++) {
      let l = first;
      while (l < last && b.layer[l] !== there[a.layer[k]]) l++;
      if (l === last || b.to[l] - b.from[l] !== a.to[k] - a.from[k]) return false;
      if (!alike(old.layers[a.layer[k]], a.from[k], now.layers[b.layer[l]], b.from[l], a.to[k] - a.from[k])) return false;
    }
    return true;
  };
  const left = new Map(), gone = new Uint8Array(old.items.length).fill(1), added = new Uint8Array(now.items.length).fill(1);
  old.items.forEach((h, i) => { const list = left.get(h); if (list) list.push(i); else left.set(h, [i]); });
  let tries = 0;
  now.items.forEach((h, j) => {
    const list = left.get(h) ?? [];
    for (let k = list.length - 1; k >= 0 && tries < TRIES; k--, tries++) {
      if (!same(list[k], j)) continue;
      gone[list[k]] = added[j] = 0;
      list[k] = list[list.length - 1];
      list.pop();
      break;
    }
  });
  return [gone, added];
}
