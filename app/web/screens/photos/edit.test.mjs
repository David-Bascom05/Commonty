import test from "node:test";
import assert from "node:assert/strict";
import { plain } from "./steps.js";
import { left, fromSource, pixelAt, placeIn } from "./frame.js";
import { hex, pixelsOf, seenPixels, turnedBy } from "./pixels.js";

// a made-up photo whose every pixel has a colour of its own, answered in the
// device's squares
const src = { w: 150, h: 100 };
const colour = (x, y) => ({ r: x, g: y, b: (x * 7 + y * 13) % 256 });
let asked = 0;
const device = async (c, r) => {
  asked++;
  const [w, h] = [Math.min(64, src.w - 64 * c), Math.min(64, src.h - 64 * r)];
  let s = "";
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const p = colour(64 * c + x, 64 * r + y); s += String.fromCharCode(p.r, p.g, p.b); }
  return { width: src.w, height: src.h, w, h, rgb: btoa(s) };
};

test("the eyedropper takes exactly the clicked pixel: zoomed, moved, turned, flipped, straightened and cropped", async () => {
  const pixels = pixelsOf(device);
  assert.deepEqual(await pixels.size(), src);
  for (const turns of [0, 1, 2, 3]) for (const flip of [false, true]) for (const straighten of [0, 7.5, -31]) for (const crop of [null, { x: 0.25, y: 0.1, w: 0.5, h: 0.6 }]) {
    const r = { ...plain(), turns, flip, straighten, crop, brightness: 0.5 };
    const l = left(src, r);
    // fitted small, one for one, and close in and moved on a dense screen
    for (const [k, x0, y0] of [[0.31, 12, 40], [1, 0, 0], [6.4 / 1.5, -211.3, -87.7]]) {
      const box = { x: x0, y: y0, w: l.w * k, h: l.h * k };
      for (const [px, py] of [[75, 50], [64, 63], [63, 64], [90, 41]]) {
        const f = fromSource({ x: (px + 0.5) / src.w, y: (py + 0.5) / src.h }, src, r);
        const at = pixelAt(placeIn(box, box.x + f.x * box.w, box.y + f.y * box.h), src, r);
        if (f.x < 0 || f.y < 0 || f.x >= 1 || f.y >= 1) { assert.equal(at, null); continue; }
        assert.deepEqual(at, { x: px, y: py });
        assert.deepEqual(await pixels.get(at.x, at.y), colour(px, py));
      }
    }
  }
  assert.ok(asked <= 6, `each square is asked for once: ${asked}`);
  assert.equal(hex({ r: 5, g: 171, b: 0 }), "#05AB00");
});

test("the device is asked for the colours as the photo is adjusted now", async () => {
  const said = [];
  const recipe = { ...plain(), brightness: 0.4, warmth: -0.1, turns: 1, filter: { name: "Mono", strength: 0.5 }, tools: { exposure: { v: 1, amount: 1 } } };
  await seenPixels({ id: "a", recipe }, async (_, { action }) => { said.push(action); return device(action.x, action.y); }).get(70, 5);
  assert.deepEqual(said, [{ do: "pixels", id: "a", x: 1, y: 0, look: { brightness: 0.4, contrast: 0, warmth: -0.1, saturation: 0, filter: { name: "Mono", strength: 0.5 }, tools: { exposure: { v: 1, amount: 1 } } } }]);
});

test("the glass is turned as the photo is", () => {
  // one to the right on the page, in the original
  const right = (r) => { const at = (x) => pixelAt({ x, y: 0.5 }, { w: 9, h: 9 }, { ...plain(), ...r }); const [a, b] = [at(0.5), at(0.5 + 1 / 9)]; return [b.x - a.x, b.y - a.y]; };
  for (const turns of [0, 1, 2, 3]) for (const flip of [false, true]) assert.deepEqual(turnedBy(1, 0, { turns, flip }).map((n) => n || 0), right({ turns, flip }), `${turns} ${flip}`);
});

test("a square that did not come is asked for again", async () => {
  let n = 0;
  const p = pixelsOf(async (c, r) => { if (!n++) throw new Error("no box"); return device(c, r); });
  await assert.rejects(p.get(1, 1));
  assert.deepEqual(await p.get(1, 1), colour(1, 1));
});
