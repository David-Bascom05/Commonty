import test from "node:test";
import assert from "node:assert/strict";
import { toSource } from "./frame.js";
import { whole, tidy, shape, turnedCrop, mirrored, kept, resizedCrop, movedCrop, scaledCrop, shaped, grabbed, pixels } from "./crop.js";

const src = { w: 4000, h: 3000 }, size = src;
const c = { x: 0.2, y: 0.3, w: 0.5, h: 0.4 };
const plain = { turns: 0, flip: false, straighten: 0, crop: null };
const near = (a, b) => { for (const k in b) assert.ok(Math.abs(a[k] - b[k]) < 1e-9, `${k}: ${a[k]}, not ${b[k]}`); };
const on = (r) => assert.ok(r.w > 0 && r.h > 0 && r.x >= -1e-9 && r.y >= -1e-9 && r.x + r.w <= 1 + 1e-9 && r.y + r.h <= 1 + 1e-9, JSON.stringify(r));

test("turned and mirrored with the photo, a crop keeps what it shows", () => {
  const shown = (r) => [[0, 0], [1, 1]].map(([x, y]) => toSource({ x, y }, src, r));
  const a = shown({ ...plain, crop: c });
  const right = shown({ ...plain, turns: 1, crop: turnedCrop(c, 1) }), left = shown({ ...plain, turns: 3, crop: turnedCrop(c, -1) });
  // the same two corners of the photo, met in another order
  for (const b of [right, left]) for (const k of ["x", "y"]) near(b.map((p) => p[k]).sort(), a.map((p) => p[k]).sort());
  near(turnedCrop(turnedCrop(c, 1), -1), c);
  near([1, 2, 3, 4].reduce((q) => turnedCrop(q, 1), c), c);
  const m = shown({ ...plain, flip: true, crop: mirrored(c) });
  near(m.map((p) => p.x).sort(), a.map((p) => p.x).sort());
  assert.equal(turnedCrop(null, 1), null);
  // straightened: its middle stays on what it was on
  const from = { ...plain, crop: c }, to = { ...plain, straighten: 7 }, k = kept(src, from, to);
  near(toSource({ x: 0.5, y: 0.5 }, src, { ...to, crop: k }), toSource({ x: 0.5, y: 0.5 }, src, from));
  near(k, { w: c.w, h: c.h });
  assert.equal(kept(src, plain, to), null);
});

test("a side or a corner goes where it is taken, and never off the photo or past the other side", () => {
  near(resizedCrop(c, "e", { x: 0.9, y: 0 }, size), { x: 0.2, y: 0.3, w: 0.7, h: 0.4 });
  near(resizedCrop(c, "nw", { x: 0.1, y: 0.1 }, size), { x: 0.1, y: 0.1, w: 0.6, h: 0.6 });
  near(resizedCrop(c, "se", { x: 3, y: 3 }, size), { x: 0.2, y: 0.3, w: 0.8, h: 0.7 });
  near(resizedCrop(c, "e", { x: -1, y: 0 }, size), { x: 0.2, w: 16 / 4000 });
  // held to a shape: every handle, from every place, on the photo and that shape
  for (const ratio of [1, 4 / 3, 16 / 9, 9 / 16]) for (const name of ["n", "ne", "e", "se", "s", "sw", "w", "nw"]) for (const x of [-1, 0.1, 0.45, 0.9, 2]) for (const y of [-1, 0.2, 0.5, 0.95, 2]) {
    const start = shaped(c, ratio, size), r = resizedCrop(start, name, { x, y }, size, ratio);
    on(r);
    assert.ok(Math.abs(shape(r, size) / ratio - 1) < 1e-6, `${name} ${ratio}: ${shape(r, size)}`);
    // the opposite corner or side stays
    if (name.includes("w")) near({ r: r.x + r.w }, { r: start.x + start.w });
    if (name.includes("n")) near({ b: r.y + r.h }, { b: start.y + start.h });
    if (name.includes("e")) near(r, { x: start.x });
    if (name.includes("s")) near(r, { y: start.y });
  }
});

test("the photo moves and grows under the frame, and always fills it", () => {
  near(movedCrop(c, 0.1, -0.1), { x: 0.1, y: 0.4, w: 0.5, h: 0.4 });
  near(movedCrop(c, 9, 9), { x: 0, y: 0 });
  near(movedCrop(c, -9, -9), { x: 0.5, y: 0.6 });
  const z = scaledCrop(c, 2, { x: 0.25, y: 0.75 }, size);
  near(z, { w: 0.25, h: 0.2 });
  near({ x: z.x + 0.25 * z.w, y: z.y + 0.75 * z.h }, { x: c.x + 0.25 * c.w, y: c.y + 0.75 * c.h });
  for (const k of [0.001, 0.5, 1, 40, 1e6]) { const r = scaledCrop(c, k, { x: 1, y: 0 }, size); on(r); assert.ok(Math.abs(shape(r, size) / shape(c, size) - 1) < 1e-6); }
  near(scaledCrop(whole, 0.5, { x: 0.5, y: 0.5 }, size), whole);
  // a photo smaller than the least crop
  on(scaledCrop(whole, 9, { x: 0, y: 0 }, { w: 8, h: 4 }));
  on(resizedCrop(whole, "se", { x: 0, y: 0 }, { w: 8, h: 4 }, 1));
});

test("a shape is as large as the crop was, and changing it to and fro loses nothing", () => {
  const all = shaped(whole, 1, size);
  near(all, { x: 0.125, y: 0, w: 0.75, h: 1 });
  near(shaped(whole, 4 / 3, size), whole);
  for (const r of [1, 3 / 2, 16 / 9, 9 / 16]) on(shaped({ x: 0.8, y: 0.8, w: 0.2, h: 0.2 }, r, size));
  assert.equal(tidy({ x: 0, y: 0, w: 1, h: 1 }), null);
  assert.equal(tidy(c), c);
});

test("a press takes the corner or side it is near, else the photo; the size is the export's", () => {
  const b = { x: 100, y: 100, w: 400, h: 300 };
  assert.deepEqual([[100, 100], [500, 400], [300, 95], [505, 250], [300, 250], [20, 20]].map(([x, y]) => grabbed(x, y, b, 18)), ["nw", "se", "n", "e", "", ""]);
  assert.equal(grabbed(115, 115, { x: 100, y: 100, w: 30, h: 30 }, 28), "", "a small frame can still be moved");
  assert.deepEqual(pixels(src, { ...plain, crop: c }), { w: 2000, h: 1200 });
  assert.deepEqual(pixels(src, { ...plain, turns: 1 }), { w: 3000, h: 4000 });
  assert.deepEqual(pixels({ w: 3, h: 3 }, { ...plain, crop: { x: 0.99, y: 0, w: 0.01, h: 1 } }), { w: 1, h: 3 });
});
