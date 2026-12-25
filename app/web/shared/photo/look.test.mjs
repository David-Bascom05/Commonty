import test from "node:test";
import assert from "node:assert/strict";
import { fitted, whole, within, zoomed, swiped, pieces, deep, PIECE, MOST, look } from "./look.js";

const box = { w: 1200, h: 800 }, original = { w: 8192, h: 6144 };
const pic = fitted(box, original);
const start = within({ s: 1, x: 0, y: 0 }, box, pic);

test("fitted: all of it, in the middle", () => {
  assert.equal(pic.h, 800);
  assert.equal(start.y, 0);
  assert.ok(Math.abs(start.x - (1200 - pic.w) / 2) < 1e-9);
});

test("zooming keeps the point under the pointer", () => {
  const at = [700, 300];
  const on = (v) => [(at[0] - v.x) / (pic.w * v.s), (at[1] - v.y) / (pic.h * v.s)];
  let v = start;
  for (const s of [2, 5, 11, 4]) {
    const to = zoomed(v, s, ...at, box, pic, 100);
    on(to).forEach((x, i) => assert.ok(Math.abs(x - on(v)[i]) < 1e-9));
    v = to;
  }
});

test("100 % is one pixel for one, 400 % and more can be reached, never past the edges", () => {
  for (const dpr of [1, 2, 1.25]) {
    const one = whole(pic, original, dpr);
    assert.ok(Math.abs(pic.w * one * dpr - original.w) < 1e-6);
    assert.ok(MOST >= 4);
    assert.equal(zoomed(start, 1e9, 0, 0, box, pic, MOST * one).s, MOST * one);
  }
  const far = within({ s: 4, x: 5000, y: -99999 }, box, pic);
  assert.equal(far.x, 0);
  assert.equal(far.y, box.h - pic.h * 4);
  assert.equal(zoomed(start, 0.2, 0, 0, box, pic, 8).s, 1);
});

test("a swipe is a quick finger mostly sideways", () => {
  assert.equal(swiped(-90, 10, 200), 1);
  assert.equal(swiped(90, -10, 200), -1);
  assert.equal(swiped(-30, 0, 200), 0);
  assert.equal(swiped(-90, 80, 200), 0);
  assert.equal(swiped(-90, 0, 2000), 0);
});

test("a 50-megapixel photo: the pieces in sight cover the window, at its sharpness, and stay few", () => {
  for (const dpr of [1, 2]) for (const percent of [0.2, 0.5, 1, 4, 8]) {
    const s = Math.max(1, whole(pic, original, dpr) * percent);
    const v = zoomed(start, s, 333, 555, box, pic, 1e9);
    const list = pieces(v, box, pic, original, dpr);
    assert.ok(list.length > 0 && list.length <= 60, `${list.length} pieces`);
    const k = original.w / (pic.w * s); // its pixels to a CSS pixel
    const side = PIECE * 2 ** list[0].level;
    // a piece's pixel is never larger than the screen's, unless it is the original's own
    assert.ok(list[0].level === 0 || 2 ** list[0].level <= (k / dpr) * 1.01);
    for (const [x, y] of [[0, 0], [1199, 0], [0, 799], [1199, 799], [600, 400]]) {
      const [ox, oy] = [(x - v.x) * k, (y - v.y) * k];
      if (ox < 0 || oy < 0 || ox >= original.w || oy >= original.h) continue;
      assert.ok(list.some((p) => ox >= p.x && ox < p.x + side && oy >= p.y && oy < p.y + side), `nothing at ${x},${y}`);
    }
  }
});

test("100 % is the original's own, also when its size is learnt after the double click", () => {
  globalThis.devicePixelRatio = 1;
  const stage = Object.assign(new EventTarget(), { clientWidth: 1000, clientHeight: 750, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) });
  const eye = look(stage, { drawn() {} });
  eye.resize();
  eye.show({ w: 1000, h: 750 }, { w: 4000, h: 3000 });
  eye.toggle([250, 375]);
  eye.known({ w: 8000, h: 6000 });
  assert.equal(eye.percent(), 100);
  // what was double-clicked is still under the pointer
  assert.ok(Math.abs((250 - eye.view.x) / (1000 * eye.view.s) - 0.25) < 1e-9);
  // moved since: the zoom stays where the person put it
  eye.fit();
  eye.by(2);
  eye.known({ w: 4000, h: 3000 });
  assert.equal(eye.view.s, 2);
});

test("dragged faster than pieces decode, few are ever held", () => {
  const held = new Set();
  const before = globalThis.document;
  // pieces that never finish decoding, as on a machine that cannot keep up
  globalThis.document = { createElement: () => { const img = { decode: () => new Promise(() => {}), remove: () => held.delete(img) }; held.add(img); return img; } };
  globalThis.devicePixelRatio = 1;
  try {
    const d = deep({ append() {}, replaceChildren() {} }, (level, c, r) => `${level}/${c}-${r}`);
    // at 100 %, from one corner of the picture to the other
    const s = whole(pic, original, 1), at = (t) => within({ s, x: -t * (pic.w * s - box.w), y: -t * (pic.h * s - box.h) }, box, pic);
    for (let i = 0; i <= 100; i++) {
      d.show(at(i / 100), box, pic, original);
      const sight = pieces(at(i / 100), box, pic, original, 1).length;
      assert.ok(held.size <= 2 * sight, `${held.size} held for ${sight} in sight`);
    }
  } finally {
    globalThis.document = before;
  }
});
