// watchSizes (app/web/kit/sizes.js): nothing is done while the browser tells
// sizes, it is done right after, also where no frame comes, and a watch begins
// with a frame
//   node --test tests/kit/sizes.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

let frames = [], tell = null, watched = [], telling = false;
globalThis.requestAnimationFrame = (f) => { frames.push(f); return frames.length; };
globalThis.cancelAnimationFrame = (n) => { frames[n - 1] = null; };
let timers = [];
globalThis.setTimeout = (f) => { timers.push(f); return timers.length; };
globalThis.clearTimeout = (n) => { timers[n - 1] = null; };
globalThis.ResizeObserver = class {
  constructor(f) { tell = (...es) => { telling = true; f(es.map((target) => ({ target }))); telling = false; }; }
  observe(e) { assert.ok(!telling, "a watch begun while sizes are told"); watched.push(e); }
  unobserve(e) { watched = watched.filter((x) => x !== e); }
  disconnect() { watched = []; }
};
const frame = () => { const all = frames; frames = []; for (const f of all) f?.(); };
const timer = () => { const all = timers; timers = []; for (const f of all) f?.(); };
const thing = (width, isConnected = true) => ({ width, isConnected, clientHeight: 1, get clientWidth() { return this.width; }, getBoundingClientRect() { return { width: this.width, height: 1 }; } });
const { watchSizes } = await import("../../app/web/kit/sizes.js");
const start = (how) => { frames = []; timers = []; watched = []; const acts = []; return { acts, w: watchSizes((all) => { assert.ok(!telling, "done while sizes are told"); acts.push(all.map((e) => e.target)); }, how) }; };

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
  assert.equal(acts.length, 1, "after it, never at once");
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

test("what is told is done right after, without waiting for a frame, and only once when one comes", () => {
  const { acts, w } = start(), a = thing(10), b = thing(20);
  w.observe(a); frame();
  a.width = 11;
  tell(a);
  assert.equal(acts.length, 1, "never while sizes are told");
  timer();
  assert.deepEqual(acts.slice(1), [[a]], "no frame has come");
  frame();
  assert.equal(acts.length, 2);
  // the frame first: nothing is left for the timer
  a.width = 12; tell(a); frame(); timer();
  assert.equal(acts.length, 3);
  // a watch that waits for its frame still gets it
  w.observe(b); a.width = 13; tell(a); timer(); frame();
  assert.deepEqual(acts.slice(3), [[a], [b]]);
  a.width = 14; tell(a); w.disconnect(); timer(); frame();
  assert.equal(acts.length, 5);
});

test("a press before a new size is told: done first, once, and only where it was asked for", () => {
  const heard = new Map();
  globalThis.window = { addEventListener: (k, f) => heard.set(k, f), removeEventListener: (k) => heard.delete(k) };
  const { acts, w } = start({ press: true }), a = thing(10);
  w.observe(a); frame(); tell(a);
  heard.get("pointerdown")();
  assert.equal(acts.length, 1, "the size is the one acted on");
  a.width = 11;
  heard.get("keydown")();
  assert.deepEqual(acts.slice(1), [[a]], "not told yet");
  tell(a); timer(); frame(); heard.get("wheel")();
  assert.equal(acts.length, 2, "told after it: nothing new");
  a.width = 12; tell(a); heard.get("dblclick")(); timer(); frame();
  assert.equal(acts.length, 3, "told, and not done yet");
  w.disconnect();
  assert.equal(heard.size, 0);
  const without = start();
  without.w.observe(a); frame();
  assert.equal(heard.size, 0);
});
