// The page's side of Monty's sealed box (app/web/monty/box/box.js): whatever
// its worker says, or no longer says, it is ended and nothing is left.
//   node --test tests/web/monty_box_page.test.mjs
import { test, mock } from "node:test";
import assert from "node:assert/strict";
import "../kit/page.mjs";

class Picture { constructor(width = 312, height = 352) { Object.assign(this, { width, height }); } }
const workers = [];
class Worker extends EventTarget {
  constructor() { super(); this.told = []; workers.push(this); }
  postMessage(m) { this.told.push(m); }
  terminate() { this.ended = true; }
  says(data) { const e = new Event("message"); e.data = data; this.dispatchEvent(e); }
}
const make = document.createElement.bind(document);
const shown = [];
document.createElement = (tag) => Object.assign(make(tag), tag === "canvas" ? { style: {}, getContext: () => ({ transferFromImageBitmap: (p) => shown.push(p) }) } : {});
const frames = [];
Object.assign(globalThis, { Worker, ImageBitmap: Picture, devicePixelRatio: 2, requestAnimationFrame: (f) => frames.push(f), cancelAnimationFrame: () => { frames.length = 0; }, matchMedia: () => ({ matches: still }) });
let still = false;
globalThis.window = new EventTarget();
const { play } = await import("../../app/web/monty/box/box.js");

const about = { kind: "scene", name: "A", reason: "b" }, two = () => [new Picture(), new Picture()];
function begun(more = {}) {
  shown.length = frames.length = 0;
  const poses = [], it = play({ code: "x", season: "winter", hour: 3, poses: (p) => poses.push(p), ...more }), w = workers.at(-1);
  document.body.append(it.behind, it.front);
  const got = { it, w, poses, why: null };
  it.over.then((why) => { got.why = why; });
  return got;
}
const soon = () => new Promise((r) => { setImmediate(r); });
const left = () => document.body.querySelectorAll(".m-own").length;
async function gone(g, why) {
  await soon();
  assert.equal(g.w.ended, true);
  assert.match(g.why, why);
  assert.equal(left(), 0);
  assert.equal(g.poses.at(-1), null, "he is as he was");
  const n = shown.length;
  g.w.says({ is: "frame", pose: {}, pictures: two() });
  assert.equal(shown.length, n, "nothing more is shown of it");
}

test("a scene plays, frame by frame, to its end", async () => {
  const g = begun();
  assert.deepEqual(Object.keys(g.w.told[0]), ["code", "seed", "season", "hour", "scale", "first"]);
  g.w.says({ is: "ready", about });
  assert.deepEqual(g.w.told[1], { at: 0 });
  g.w.says({ is: "frame", pose: { look: "happy", tilt: 1e9, x: "9", y: NaN, other: 1 }, pictures: two() });
  assert.equal(shown.length, 2);
  assert.deepEqual([g.poses[0].look, g.poses[0].tilt, g.poses[0].x, g.poses[0].y, g.poses[0].other], ["happy", 30, 0, 0, undefined]);
  assert.equal(g.w.told.length, 2, "one picture is asked for at a time");
  frames.shift()(performance.now() + 100);
  assert.ok(g.w.told[2].at > 0.05);
  g.w.says({ is: "over" });
  await gone(g, /^$/);
});

test("what it should not say ends it", async () => {
  const wrong = [null, undefined, "frame", 5, {}, { is: "other" }, { is: "frame" }, { is: "frame", pictures: [new Picture()] }, { is: "frame", pictures: [new Picture(), { width: 312, height: 352 }] }, { is: "frame", pictures: [new Picture(9999, 9999), new Picture(9999, 9999)] }, { is: "ready", about }];
  for (const d of wrong) { const g = begun(); g.w.says({ is: "ready", about }); g.w.says(d); await gone(g, /something else/); }
  const early = begun();
  early.w.says({ is: "frame", pose: {}, pictures: two() });
  await gone(early, /something else/);
  const long = begun();
  long.w.says({ is: "bad", why: "a".repeat(9999) });
  await gone(long, /^a{200}$/);
  const odd = begun();
  odd.w.says({ is: "ready", about: { kind: {}, name: {}, reason: "r".repeat(999) } });
  assert.deepEqual(await odd.it.about, { kind: "scene", name: "", reason: "r".repeat(200) });
  odd.it.end();
});

test("silent, or fallen over: it is given up", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  const g = begun();
  mock.timers.tick(4000);
  await gone(g, /too long/);
  const f = begun();
  f.w.says({ is: "ready", about });
  mock.timers.tick(499);
  assert.equal(f.w.ended, undefined);
  mock.timers.tick(1);
  await gone(f, /too long/);
  mock.timers.reset();
  const e = begun();
  e.w.dispatchEvent(new Event("error", { cancelable: true }));
  await gone(e, /by itself/);
});

test("a press, a key and a lock end it at once", async () => {
  for (const kind of ["pointerdown", "keydown", "commonty-ending", "commonty-locked"]) {
    const g = begun();
    g.w.says({ is: "ready", about });
    window.dispatchEvent(new Event(kind));
    assert.equal(g.w.ended, true, kind);
    await gone(g, /^$/);
  }
});

test("what he wears stays through a press, with no worker, and goes at a lock", async () => {
  const g = begun();
  g.w.says({ is: "ready", about: { ...about, kind: "worn" } });
  g.w.says({ is: "frame", pose: {}, pictures: two() });
  await soon();
  assert.deepEqual([g.w.ended, g.why, left(), shown.length], [true, "", 2, 2]);
  window.dispatchEvent(new Event("pointerdown"));
  assert.equal(left(), 2);
  window.dispatchEvent(new Event("commonty-ending"));
  assert.equal(left(), 0);
});

test("with reduced motion no scene plays", async () => {
  still = true;
  const g = begun();
  g.w.says({ is: "ready", about });
  assert.equal(g.w.told.length, 1);
  await gone(g, /^$/);
  still = false;
});
