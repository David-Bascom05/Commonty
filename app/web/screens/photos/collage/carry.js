// What somebody else did to a collage since, put to an older step of it, so
// that Undo takes back what was done here and nothing of theirs. Things are
// told apart by their `id`, as the device does (core/photos/collage).
"use strict";

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const plain = (x) => x && typeof x === "object" && !Array.isArray(x);
const named = (x) => Array.isArray(x) && x.every((v) => plain(v) && typeof v.id === "string");

// `x` with what changed from `from` to `to`; undefined where it is taken away
export function carried(from, to, x) {
  if (same(from, to)) return x;
  if (plain(from) && plain(to) && plain(x)) {
    const out = {};
    for (const k of new Set([...Object.keys(x), ...Object.keys(to)])) {
      const v = carried(from[k], to[k], x[k]);
      if (v !== undefined) out[k] = v;
    }
    return out;
  }
  // a list nobody has anything in is a list of things too
  if (named(from) && named(to) && named(x)) {
    const of = (all, id) => all.find((v) => v.id === id);
    const out = [];
    for (const v of x) {
      const a = of(from, v.id), b = of(to, v.id);
      if (a && !b) continue; // they took it away
      out.push(a && b ? carried(a, b, v) : v);
    }
    // what they put there, behind what it stands behind
    to.forEach((v, i) => {
      if (of(from, v.id) || of(x, v.id)) return;
      const before = to.slice(0, i).reverse().find((b) => of(out, b.id));
      out.splice(before ? out.indexOf(of(out, before.id)) + 1 : 0, 0, v);
    });
    return out;
  }
  return to;
}
