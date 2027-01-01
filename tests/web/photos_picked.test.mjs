// A selection drawn on the photo (app/web/screens/photos/picked.js): the
// device's mask read, and put where the photo stands however it is edited.
import test from "node:test";
import assert from "node:assert/strict";
import { deflateSync } from "node:zlib";
import { boxOf, inPhoto, onto, tinted, unpacked } from "../../app/web/screens/photos/picked.js";
import { fromSource } from "../../app/web/screens/photos/frame.js";

const plain = { flip: false, turns: 0, straighten: 0, crop: null };

test("a mask is read as the device packs it, and one of another size is refused", async () => {
  const [w, h] = [5, 4], cover = Uint8Array.from({ length: 20 }, (_, i) => (i * 37) % 256);
  const rows = cover.map((v, i) => (i < w ? v : v - cover[i - w]));
  const sent = { w, h, cover: deflateSync(rows).toString("base64") };
  assert.deepEqual(await unpacked(sent), cover);
  await assert.rejects(unpacked({ ...sent, h: 5 }), /another size/);
});

test("its edge is drawn whole, its inside tinted and nothing outside it", () => {
  const [w, h] = [20, 20], cover = new Uint8Array(400);
  for (let y = 5; y < 15; y++) for (let x = 5; x < 15; x++) cover[y * w + x] = 255;
  const px = tinted({ w, h }, cover), alpha = (x, y) => px[(y * w + x) * 4 + 3];
  assert.equal(alpha(5, 9), 255);
  assert.ok(alpha(10, 10) > 50 && alpha(10, 10) < 120);
  assert.equal(alpha(3, 3), 0);
});

test("it stands on what it selects, turned, flipped, straightened and cropped", () => {
  const src = { w: 400, h: 300 }, b = { x: 30, y: 20, w: 500, h: 400 };
  for (const r of [plain, { ...plain, turns: 1 }, { ...plain, flip: true, turns: 3, straighten: 7 }, { ...plain, straighten: -12, crop: { x: 0.2, y: 0.1, w: 0.5, h: 0.6 } }]) {
    const [a, c, d, e, x0, y0] = onto(b, src, r);
    for (const p of [{ x: 0.3, y: 0.7 }, { x: 0.9, y: 0.1 }]) {
      const q = fromSource(p, src, r);
      assert.ok(Math.hypot(a * p.x + d * p.y + x0 - (b.x + q.x * b.w), c * p.x + e * p.y + y0 - (b.y + q.y * b.h)) < 1e-6);
      const back = inPhoto(q, src, r);
      assert.ok(Math.hypot(back.x - p.x, back.y - p.y) < 1e-9);
    }
  }
});

test("a place outside the photo is its nearest, and a box is one whichever way it is drawn", () => {
  assert.deepEqual(inPhoto({ x: -0.5, y: 2 }, { w: 4, h: 3 }, plain), { x: 0, y: 1 });
  assert.deepEqual(boxOf({ x: 3, y: 1 }, { x: 1, y: 2 }), { x: 1, y: 1, w: 2, h: 1 });
});
