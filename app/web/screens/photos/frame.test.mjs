import test from "node:test";
import assert from "node:assert/strict";
import * as frame from "./frame.js";
import { left, toSource, fromSource, pixelAt, carried } from "./frame.js";

const inside = frame.inside ?? ((m) => m);
const plain = { turns: 0, flip: false, straighten: 0, crop: null };
const src = { w: 400, h: 300 };
const near = (a, b, e = 1e-9) => assert.ok(Math.abs(a - b) < e, `${a} is not ${b}`);

test("turned, flipped and cropped: the pixel the export puts there", () => {
  // the export's own order, one pixel at a time on a grid of numbered pixels
  const rot = (g) => g[0].map((_, x) => g.map((row) => row[x]).reverse());
  const grid = Array.from({ length: 6 }, (_, y) => Array.from({ length: 8 }, (_, x) => [x, y]));
  for (const flip of [false, true]) for (const turns of [0, 1, 2, 3]) for (const crop of [null, { x: 0.5, y: 0, w: 0.5, h: 0.5 }]) {
    let g = grid.map((r) => (flip ? [...r].reverse() : r));
    for (let i = 0; i < turns; i++) g = rot(g);
    if (crop) g = g.slice(0, g.length / 2).map((r) => r.slice(r.length / 2));
    const r = { ...plain, flip, turns, crop };
    assert.deepEqual(left({ w: 8, h: 6 }, r), { w: g[0].length, h: g.length });
    g.forEach((row, y) => row.forEach(([sx, sy], x) => {
      for (const f of [0.02, 0.5, 0.98]) assert.deepEqual(pixelAt({ x: (x + f) / row.length, y: (y + f) / g.length }, { w: 8, h: 6 }, r), { x: sx, y: sy });
    }));
  }
});

test("there and back at any angle, and no corner outside the photo", () => {
  for (const straighten of [-45, -12.5, 0, 3, 45]) for (const turns of [0, 1, 2, 3]) for (const flip of [false, true]) {
    const r = { ...plain, straighten, turns, flip, crop: { x: 0.1, y: 0.2, w: 0.7, h: 0.6 } };
    const s = toSource({ x: 0.3, y: 0.8 }, src, r), b = fromSource(s, src, r);
    near(b.x, 0.3); near(b.y, 0.8);
    for (const c of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
      const q = toSource({ x: c[0], y: c[1] }, src, { ...r, crop: null });
      assert.ok(q.x > -1e-9 && q.x < 1 + 1e-9 && q.y > -1e-9 && q.y < 1 + 1e-9, JSON.stringify([r, q]));
    }
  }
});

test("outside the picture there is no pixel", () => {
  assert.equal(pixelAt({ x: -0.01, y: 0.5 }, src, plain), null);
  assert.equal(pixelAt({ x: 0.5, y: 1 }, src, plain), null);
});

test("marks stay on what they mark, and come back as they were", () => {
  const marks = [{ kind: "arrow", from: { x: 0.1, y: 0.2 }, to: { x: 0.5, y: 0.6 }, width: 0.01 }, { kind: "rect", rect: { x: 0.2, y: 0.1, w: 0.3, h: 0.4 }, width: 0.01 }];
  const quarter = { ...plain, turns: 1 };
  const there = carried(marks, src, plain, quarter);
  near(there[0].from.x, 0.8); near(there[0].from.y, 0.1);
  near(there[0].width * 300, 4);
  near(there[1].rect.w * 300, 0.4 * 300); near(there[1].rect.h * 400, 0.3 * 400);
  const back = carried(there, src, quarter, plain);
  near(back[1].rect.x, 0.2); near(back[0].to.y, 0.6); near(back[0].width, 0.01);
});

test("marks near an edge come back as they were from an angle they stood outside at", () => {
  const marks = [{ kind: "arrow", from: { x: 0.02, y: 0.02 }, to: { x: 0.98, y: 0.5 }, width: 0.3 }, { kind: "rect", rect: { x: 0.01, y: 0.01, w: 0.95, h: 0.9 }, width: 0.01 }, { kind: "text", text: "a", at: { x: 0.99, y: 0.99 }, size: 0.4 }];
  const tilted = { ...plain, straighten: 20 };
  const there = carried(marks, src, plain, tilted), back = carried(there, src, tilted, plain);
  near(back[0].from.x, 0.02); near(back[0].from.y, 0.02); near(back[0].to.x, 0.98); near(back[0].width, 0.3);
  for (const k of ["x", "y", "w", "h"]) near(back[1].rect[k], marks[1].rect[k]);
  near(back[2].at.x, 0.99); near(back[2].size, 0.4);
  // what is saved is inside the picture, as the device asks
  const unit = (v) => v >= 0 && v <= 1;
  const [arrow, rect, text] = inside(there);
  assert.ok([arrow.from.x, arrow.from.y, arrow.to.x, arrow.to.y, text.at.x, text.at.y, ...Object.values(rect.rect)].every(unit), JSON.stringify([arrow, rect, text]));
  assert.ok(rect.rect.x + rect.rect.w <= 1 + 1e-9 && arrow.width <= 0.5 && text.size <= 0.5);
  assert.deepEqual(inside(marks), marks);
});

test("a blur still hides all it hid, at any angle and at the picture's edge", () => {
  const marks = [{ kind: "blur", rect: { x: 0.3, y: 0.3, w: 0.3, h: 0.2 }, size: 0.02 }, { kind: "blur", rect: { x: 0, y: 0.8, w: 0.2, h: 0.2 }, size: 0.02 }];
  for (const to of [{ ...plain, straighten: 12 }, { ...plain, turns: 1 }, { ...plain, turns: 3, straighten: -30 }]) {
    const there = inside(carried(marks, src, plain, to));
    marks.forEach((m, i) => { for (const u of [0.01, 0.5, 0.99]) for (const v of [0.01, 0.5, 0.99]) {
      // the photo's own point under the blur, and where it is after
      const at = fromSource(toSource({ x: m.rect.x + u * m.rect.w, y: m.rect.y + v * m.rect.h }, src, plain), src, to), r = there[i].rect;
      if (at.x < 0 || at.y < 0 || at.x > 1 || at.y > 1) continue; // off the picture
      assert.ok(at.x >= r.x - 1e-9 && at.x <= r.x + r.w + 1e-9 && at.y >= r.y - 1e-9 && at.y <= r.y + r.h + 1e-9, JSON.stringify([to, i, at, r]));
    } });
    assert.ok(there.every((m) => m.size >= 0.005 && m.size <= 0.5));
  }
});
