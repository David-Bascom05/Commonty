import test from "node:test";
import assert from "node:assert/strict";
import { bounds, hit, moved, handles, resized, level, erased, isLine } from "./marks.js";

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

test("a line is held by its ends, and a blur anywhere on it", () => {
  assert.ok(isLine(pen) && !isLine({ ...pen, points: [...pen.points, { x: 0.8, y: 0.3 }] }));
  assert.deepEqual(Object.keys(handles(pen, size, wide)), ["from", "to"]);
  assert.deepEqual(resized(pen, "to", { x: 0.9, y: 0.4 }, size, wide).points, [{ x: 0.5, y: 0.1 }, { x: 0.9, y: 0.4 }]);
  const blur = { kind: "blur", rect: { x: 0.2, y: 0.2, w: 0.4, h: 0.4 }, size: 0.02 };
  assert.equal(hit([blur], { x: 0.4, y: 0.4 }, size, near, wide), 0);
  assert.equal(hit([blur], { x: 0.7, y: 0.4 }, size, near, wide), -1);
  close(resized(blur, "se", { x: 0.8, y: 0.4 }, size, wide).rect, { x: 0.2, y: 0.2, w: 0.6, h: 0.2 });
});

test("a line drawn evenly is level, upright or at 45 degrees on the picture, and stops at its edge", () => {
  const s = { x: 0.5, y: 0.5 };
  close(level(s, { x: 0.8, y: 0.52 }, size), { x: 0.8, y: 0.5 });
  close(level(s, { x: 0.51, y: 0.1 }, size), { x: 0.5, y: 0.1 });
  const p = level(s, { x: 0.6, y: 0.72 }, size);
  assert.ok(Math.abs((p.x - 0.5) * 800 - (p.y - 0.5) * 400) < 1e-9);
  const far = level(s, { x: 1, y: 1.6 }, size);
  assert.ok(far.x <= 1 && far.y <= 1 && Math.abs((far.x - 0.5) * 800 - (far.y - 0.5) * 400) < 1e-9);
});

test("the eraser cuts a stroke where it went, takes anything else whole, and leaves the rest as it was", () => {
  const long = { kind: "pen", points: [{ x: 0.1, y: 0.5 }, { x: 0.9, y: 0.5 }], width: 0.01, color: "#112233" };
  const cut = erased([long], { x: 0.5, y: 0.2 }, { x: 0.5, y: 0.8 }, 0.05, size, wide);
  assert.equal(cut.length, 2);
  close(cut[0].points.at(-1), { x: 0.47, y: 0.5 });
  close(cut[1].points[0], { x: 0.53, y: 0.5 });
  assert.ok(cut.every((m) => isLine(m) && m.color === "#112233" && m.width === 0.01));
  assert.deepEqual(erased([long], { x: 0, y: 0.5 }, { x: 1, y: 0.5 }, 0.05, size, wide), []);
  const all = [rect, arrow, text, long];
  assert.equal(erased(all, { x: 0.05, y: 0.05 }, { x: 0.06, y: 0.05 }, 0.01, size, wide), all, "nothing touched: the same list");
  // passed over quickly, in one move
  assert.deepEqual(erased([rect, arrow], { x: 0.5, y: 0.7 }, { x: 0.5, y: 1 }, 0.02, size, wide), [rect]);
  assert.deepEqual(erased([{ ...pen, points: [{ x: 0.5, y: 0.1 }] }, rect], { x: 0.5, y: 0.1 }, { x: 0.5, y: 0.1 }, 0.02, size, wide), [rect], "a dot");
});
