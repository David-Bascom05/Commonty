import test from "node:test";
import assert from "node:assert/strict";
import { fitted, called, onPixel, whole, within, zoomed, again, pieces, PIECE, MOST, look, deep, HELD, notched, TURN } from "./look.js";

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

test("the size is Fit while all of it is shown, and else its percentage", () => {
  assert.deepEqual([called(1, 46), called(1, 100), called(2.17, 100), called(3, 138)], ["Fit", "100 %", "100 %", "138 %"]);
});

test("a photo is laid on the screen's own pixels", () => {
  for (const dpr of [1, 1.25, 2]) for (const n of [-1033.37, 0.49, 212.5]) {
    const at = onPixel(n, dpr) * dpr;
    assert.ok(Math.abs(at - Math.round(at)) < 1e-9 && Math.abs(onPixel(n, dpr) - n) <= 0.5 / dpr + 1e-9);
  }
});

test("the wheel and a pinch are heard where they are said to be, around the pointer", () => {
  globalThis.devicePixelRatio ??= 1;
  const place = () => ({ on: {}, addEventListener(k, f) { this.on[k] = f; }, clientWidth: 1200, clientHeight: 800, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) });
  const stage = place(), over = place();
  const eye = look(stage, { drawn() {}, over });
  eye.resize();
  eye.show(pic, original);
  assert.ok(!stage.on.wheel && stage.on.pointerdown);
  let kept = 0;
  over.on.wheel({ ctrlKey: true, deltaMode: 0, deltaX: 0, deltaY: -25, clientX: 600, clientY: 20, preventDefault: () => { kept++; } });
  assert.ok(Math.abs(eye.view.s - Math.exp(0.25)) < 1e-9);
  assert.equal(kept, 1, "the window does nothing with it itself");
});

test("the wheel zooms, one turn does one thing, and two fingers move the photo", () => {
  const stage = { on: {}, addEventListener(k, f) { this.on[k] = f; }, clientWidth: 1200, clientHeight: 800, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) };
  let scrolled = 0, there = true, now = 1000;
  const eye = look(stage, { drawn() {}, there: () => there, below: (down) => down || scrolled > 0 });
  eye.resize();
  eye.show(pic, original);
  // whether the page was left to do what it does with the wheel
  const wheel = (delta, after = 40, more = {}) => {
    let own = true;
    stage.on.wheel({ deltaMode: 0, deltaX: 0, deltaY: delta, wheelDeltaY: -Math.sign(delta) * 120, clientX: 600, clientY: 400, timeStamp: (now += after), preventDefault: () => { own = false; }, ...more });
    return own;
  };
  assert.equal(wheel(-53), false);
  assert.equal(wheel(-53), false);
  assert.ok(eye.view.s > 1.5);
  // out to Fit, and no further in the same turn
  for (let i = 0; i < 9; i++) assert.equal(wheel(53), false);
  assert.equal(eye.view.s, 1);
  // a turn of its own is the page's, all of it, back up too
  assert.equal(wheel(53, TURN + 1), true);
  scrolled = 300;
  assert.equal(wheel(53), true);
  assert.equal(wheel(-53, TURN + 1), true);
  scrolled = 0;
  assert.equal(wheel(-53), true);
  assert.equal(eye.view.s, 1);
  assert.equal(wheel(-53, TURN + 1), false);
  assert.ok(eye.view.s > 1);
  // two fingers: the photo moves and is as large as it was
  const { s, y } = eye.view;
  assert.equal(wheel(12, 40, { wheelDeltaY: -27 }), false);
  assert.equal(eye.view.s, s);
  assert.ok(eye.view.y < y);
  assert.ok(!notched({ deltaX: 3, wheelDeltaY: 120 }) && !notched({ deltaX: 0, wheelDeltaY: 0 }));
  // a video, or no picture: nothing to zoom
  there = false;
  assert.equal(wheel(-53, TURN + 1), true);
  assert.equal(eye.view.s, s);
});

test("two taps close together are a double tap", () => {
  assert.equal(again({ x: 10, y: 10, t: 0 }, { x: 20, y: 18, t: 200 }), true);
  assert.equal(again({ x: 10, y: 10, t: 0 }, { x: 20, y: 18, t: 500 }), false);
  assert.equal(again({ x: 10, y: 10, t: 0 }, { x: 90, y: 18, t: 200 }), false);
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

test("however fast a photo is moved, no more pieces are held than the limit", () => {
  globalThis.devicePixelRatio = 1;
  const made = new Set();
  // pictures that never get ready: a device slower than the hand
  globalThis.document = { createElement: () => { const img = { isConnected: false, style: {}, decode: () => new Promise(() => {}), remove() { made.delete(img); } }; made.add(img); return img; } };
  const d = deep({ append() {}, replaceChildren() {} }, (l, c, r) => `${l}/${c}-${r}`);
  const box = { w: 1280, h: 800 }, pic = { w: 1000, h: 750 }, original = { w: 8160, h: 6120 };
  for (let i = 0; i < 40; i++) {
    const view = { s: 8.16, x: -150 * i, y: -100 * i }, sight = pieces(view, box, pic, original, 1).length;
    d.show(view, box, pic, original);
    assert.ok(made.size <= Math.max(HELD, sight), `${made.size} held, ${sight} in sight`);
    assert.ok(made.size >= sight);
  }
  delete globalThis.document;
});

test("a double click still shows the original's own pixels when a new picture or a new window size comes before its size is learnt", () => {
  globalThis.devicePixelRatio = 1;
  for (const [w, h] of [[1280, 740], [1000, 900], [1600, 600]]) {
    const stage = Object.assign(new EventTarget(), { clientWidth: 1280, clientHeight: 740, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) });
    const eye = look(stage, { drawn() {} });
    eye.resize();
    eye.show(fitted({ w: 1280, h: 740 }, { w: 4000, h: 3000 }), { w: 4000, h: 3000 });
    const x = eye.view.x + eye.pic.w * 0.3;
    eye.toggle([x, 370]);
    Object.assign(stage, { clientWidth: w, clientHeight: h });
    eye.resize((box) => fitted(box, { w: 4000, h: 3000 }));
    assert.ok(Math.abs(eye.percent() - 100) < 1e-9, `${w}x${h}: ${eye.percent()} before its size is learnt`);
    eye.known({ w: 8000, h: 6000 });
    assert.ok(Math.abs(eye.percent() - 100) < 1e-9, `${w}x${h}: ${eye.percent()}`);
    // what was double-clicked stays where the fitted photo has it
    const at = (w - eye.pic.w) / 2 + eye.pic.w * 0.3;
    assert.ok(Math.abs((at - eye.view.x) / (eye.pic.w * eye.view.s) - 0.3) < 1e-9, `${w}x${h}: another place`);
  }
  // a photo with no more pixels than the screen shows is twice as big, and stays so
  const stage = Object.assign(new EventTarget(), { clientWidth: 1000, clientHeight: 750, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) });
  const eye = look(stage, { drawn() {} });
  eye.resize();
  eye.show({ w: 1000, h: 750 }, { w: 1000, h: 750 });
  eye.toggle();
  eye.resize(() => ({ w: 1000, h: 750 }));
  eye.known({ w: 1000, h: 750 });
  assert.equal(eye.view.s, 2);
});

test("a pinch or a turn of the wheel keeps what is under the pointer there, also on a photo narrower than the window", () => {
  globalThis.devicePixelRatio = 1;
  const stage = Object.assign(new EventTarget(), { clientWidth: 1280, clientHeight: 740, classList: { toggle() {} }, getBoundingClientRect: () => ({ left: 0, top: 0 }) });
  const eye = look(stage, { drawn() {} });
  eye.resize();
  eye.show({ w: 987, h: 740 }, { w: 4000, h: 3000 });
  const at = [146.5 + 987 * 0.4, 740 * 0.6];
  const turn = (times) => stage.dispatchEvent(Object.assign(new Event("wheel", { cancelable: true }), { ctrlKey: true, deltaMode: 0, deltaX: 0, deltaY: -100 * Math.log(times), clientX: at[0], clientY: at[1] }));
  for (let i = 0; i < 10; i++) turn(2 ** 0.1);
  assert.ok(Math.abs(eye.view.s - 2) < 1e-9);
  assert.ok(Math.abs((at[0] - eye.view.x) / (987 * eye.view.s) - 0.4) < 1e-9);
  assert.ok(Math.abs((at[1] - eye.view.y) / (740 * eye.view.s) - 0.6) < 1e-9);
  // further out than all of it, it stays fitted, and grows again at the first step in
  for (let i = 0; i < 15; i++) turn(2 ** -0.1);
  assert.equal(eye.view.s, 1);
  turn(2 ** 0.1);
  assert.ok(Math.abs(eye.view.s - 2 ** 0.1) < 1e-9);
});
