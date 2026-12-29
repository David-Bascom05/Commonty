// watchSizes (app/web/kit/sizes.js): nothing is done while the browser tells
// sizes, and a watch begins with a frame
//   node --test tests/kit/sizes.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

let frames = [], tell = null, watched = [], telling = false;
globalThis.requestAnimationFrame = (f) => { frames.push(f); return frames.length; };
globalThis.cancelAnimationFrame = (n) => { frames[n - 1] = null; };
globalThis.ResizeObserver = class {
  constructor(f) { tell = (...es) => { telling = true; f(es.map((target) => ({ target }))); telling = false; }; }
  observe(e) { assert.ok(!telling, "a watch begun while sizes are told"); watched.push(e); }
  unobserve(e) { watched = watched.filter((x) => x !== e); }
  disconnect() { watched = []; }
};
const frame = () => { const all = frames; frames = []; for (const f of all) f?.(); };
const thing = (width, isConnected = true) => ({ width, isConnected, clientHeight: 1, get clientWidth() { return this.width; }, getBoundingClientRect() { return { width: this.width, height: 1 }; } });
const { watchSizes } = await import("../../app/web/kit/sizes.js");
const start = () => { frames = []; watched = []; const acts = []; return { acts, w: watchSizes((all) => { assert.ok(!telling, "done while sizes are told"); acts.push(all.map((e) => e.target)); }) }; };

test("a watch begins with a frame, which acts before the browser tells, and not twice for one size", () => {
  const { acts, w } = start(), a = thing(10);
  w.observe(a);
  assert.deepEqual([watched.length, acts.length], [0, 0]);
  frame();
  assert.deepEqual([watched, acts], [[a], [[a]]]);
  tell(a); frame();
  assert.equal(acts.length, 1, "the browser's first word of the same size");
  tell(a); frame();
  assert.equal(acts.length, 2);
});

test("an act that changes the size is told of it, and what is told together comes once", () => {
  const { acts, w } = start(), a = thing(10), b = thing(20);
  w.observe(a); w.observe(b); frame();
  a.width = 11;
  tell(a, b); tell(a);
  assert.equal(acts.length, 1, "in the next frame, never at once");
  frame();
  assert.deepEqual(acts[1], [a]);
});

test("one not on the page yet is told of once it is; one let go, never", () => {
  const { acts, w } = start(), a = thing(0, false), b = thing(5);
  w.observe(a); frame();
  assert.equal(acts.length, 0);
  a.isConnected = true; tell(a); frame();
  assert.deepEqual(acts, [[a]]);
  w.observe(b); w.unobserve(b); frame();
  tell(a); w.unobserve(a); frame();
  tell(a); w.disconnect(); frame();
  assert.equal(acts.length, 1);
  assert.deepEqual(watched, []);
});
