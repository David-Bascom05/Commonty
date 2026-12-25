// Reads a file away from the page: whatever the file does, the page goes on,
// and ends this when it takes too long (open.js).
"use strict";

import { Bad, MOST_BYTES } from "./read/bytes.js";
import { stl } from "./read/stl.js";
import { threemf } from "./read/threemf.js";
import { gathered, memory, middleOf, ready } from "./read/mesh.js";
import { apart, edgesOf } from "./read/apart.js";

const READ = { stl, "3mf": threemf };
// more triangles than this are shown as they are first, and finished after
const AT_ONCE = 150_000;

const bytesOf = (from) => {
  if (typeof from !== "string") return new Uint8Array(from);
  // base64, as the app's own answers are
  const text = atob(from), out = new Uint8Array(text.length);
  for (let i = 0; i < out.length; i++) out[i] = text.charCodeAt(i);
  return out;
};

async function read(kind, from) {
  const b = bytesOf(from);
  if (b.length > MOST_BYTES) throw new Bad("This file is too large to be shown here.");
  const found = await READ[kind](b);
  return { ...found, ...gathered(found) };
}

// triangles alone, to have something to turn at once
function rough(g) {
  const at = middleOf(g);
  const parts = g.welded.map((w, i) => {
    if (!w) return null;
    const pos = new Float32Array(w.tri.length * 3);
    for (let k = 0, o = 0; k < w.tri.length; k++) { const v = w.tri[k] * 3; pos[o++] = w.at[v]; pos[o++] = w.at[v + 1]; pos[o++] = w.at[v + 2]; }
    return { name: "", colour: g.parts[i].colour ?? null, paint: null, pos, nor: null, edges: new Float32Array(0) };
  });
  return { min: g.min, max: g.max, middle: at, triangles: 0, parts,
    placed: g.all.map(({ part, m, move }) => ({ part, name: "", m: new Float32Array([m[0], m[1], m[2], 0, m[3], m[4], m[5], 0, m[6], m[7], m[8], 0, move[0] - at[0], move[1] - at[1], move[2] - at[2], 1]) })) };
}

const send = (what) => postMessage(what, [what.model, what.old, what.now, what.over].filter(Boolean).flatMap(memory));

self.onmessage = async ({ data }) => {
  try {
    if (data.old === undefined) {
      const g = await read(data.kind, data.now);
      if (g.welded.reduce((n, w) => n + (w ? w.tri.length / 3 : 0), 0) > AT_ONCE) send({ is: "first", model: rough(g) });
      send({ is: "done", model: ready(g) });
      return;
    }
    const [old, now] = [await read(data.kind, data.old), await read(data.kind, data.now)];
    const middle = middleOf({ min: old.min.map((v, k) => Math.min(v, now.min[k])), max: old.max.map((v, k) => Math.max(v, now.max[k])) });
    const pair = { is: "pair", old: ready(old, middle), now: ready(now, middle) };
    const edges = edgesOf(pair.now);
    send(pair);
    let over = null;
    try { over = apart(old, now, middle, edges); } catch (e) { if (!(e instanceof Bad || e instanceof RangeError)) throw e; }
    send({ is: "over", over });
  } catch (e) {
    if (!(e instanceof Bad)) console.error("preview:", e);
    postMessage({ is: "bad", why: e instanceof Bad ? e.message : e instanceof RangeError ? "This file is too large to be shown here." : "This file can't be read." });
  }
};
