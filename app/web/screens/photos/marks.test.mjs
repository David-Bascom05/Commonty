import test from "node:test";
import assert from "node:assert/strict";
import { bounds, hit, moved, handles, resized } from "./marks.js";

const size = { w: 800, h: 400 }, wide = (m) => m.text.length * m.size * 0.5, near = 0.01;
const rect = { kind: "rect", rect: { x: 0.2, y: 0.2, w: 0.4, h: 0.4 }, width: 0.01 };
const arrow = { kind: "arrow", from: { x: 0.1, y: 0.9 }, to: { x: 0.9, y: 0.9 }, width: 0.01 };
const pen = { kind: "pen", points: [{ x: 0.5, y: 0.1 }, { x: 0.7, y: 0.1 }], width: 0.02 };
const text = { kind: "text", at: { x: 0.1, y: 0.5 }, text: "lake", size: 0.05 };
const oval = { kind: "ellipse", rect: { x: 0.4, y: 0.4, w: 0.2, h: 0.4 }, width: 0.01 };
const close = (a, b) => { for (const k in b) if (typeof b[k] === "number") assert.ok(Math.abs(a[k] - b[k]) < 1e-9, `${k}: ${a[k]}, not ${b[k]}`); };

test("a press finds the mark drawn there, the one on top first, and not what a shape only surrounds", () => {
  const all = [rect, arrow, pen, text, oval];
  assert.equal(hit(all, { x: 0.2, y: 0.4 }, size, near, wide), 0);
  assert.equal(hit(all, { x: 0.3, y: 0.3 }, size, near, wide), -1);
  assert.equal(hit(all, { x: 0.5, y: 0.905 }, size, near, wide), 1);
  assert.equal(hit(all, { x: 0.6, y: 0.11 }, size, near, wide), 2);
  assert.equal(hit(all, { x: 0.13, y: 0.48 }, size, near, wide), 3);
  assert.equal(hit(all, { x: 0.5, y: 0.8 }, size, near, wide), 4);
  assert.equal(hit([rect, rect], { x: 0.2, y: 0.4 }, size, near, wide), 1);
});

test("moved, a mark keeps its shape and stops at the photo's edge", () => {
  close(moved(rect, 0.1, -0.1, size, wide).rect, { x: 0.3, y: 0.1, w: 0.4, h: 0.4 });
  close(moved(rect, 5, 5, size, wide).rect, { x: 0.6, y: 0.6, w: 0.4, h: 0.4 });
  const p = moved(pen, -5, -5, size, wide).points;
  close(p[0], { x: 0, y: 0 });
  close(p[1], { x: 0.2, y: 0 });
  assert.deepEqual(rect.rect, { x: 0.2, y: 0.2, w: 0.4, h: 0.4 }, "the step before is left as it was");
});

test("resized by a handle, the opposite side stays", () => {
  close(resized(rect, "se", { x: 0.8, y: 0.4 }, size, wide).rect, { x: 0.2, y: 0.2, w: 0.6, h: 0.2 });
  close(resized(rect, "w", { x: 0.1, y: 0.9 }, size, wide).rect, { x: 0.1, y: 0.2, w: 0.5, h: 0.4 });
  // drawn past its other side it turns over, and is never nothing
  close(resized(rect, "nw", { x: 0.7, y: 0.7 }, size, wide).rect, { x: 0.6, y: 0.6, w: 0.1, h: 0.1 });
  assert.ok(resized(rect, "e", { x: 0.2, y: 0 }, size, wide).rect.w > 0);
  // even: both sides by as much
  close(resized(rect, "se", { x: 0.8, y: 0.61 }, size, wide, true).rect, { x: 0.2, y: 0.2, w: 0.6, h: 0.6 });
  assert.deepEqual(resized(arrow, "to", { x: 2, y: 0.5 }, size, wide).to, { x: 1, y: 0.5 });
  const b = bounds(text, size, wide);
  close(resized(text, "se", { x: b.x + 2 * b.w, y: 0 }, size, wide), { size: 0.1 });
  assert.deepEqual(Object.keys(handles(text, size, wide)), ["se"]);
});
