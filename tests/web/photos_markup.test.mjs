// Marking up a photo (app/web/screens/photos/markup.js and words.js) on a
// stand-in for the page: what the hands draw, and when words are on the photo
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { beforeEach } from "node:test";
import * as marks from "../../app/web/screens/photos/marks.js";
import * as colours from "../../app/web/kit/colours.js";

const drawn = [];
const canvas = () => ({ measureText: (t) => ({ width: 50 * t.length }), putImageData() {}, fillRect() {}, drawImage: (...a) => drawn.push(a), save() {}, restore() {}, translate() {}, beginPath() {}, rect() {}, clip() {},
  moveTo() {}, lineTo() {}, stroke() {}, fill() {}, arc() {}, ellipse() {}, strokeRect() {}, setLineDash() {} });
class Node {
  constructor(tag, props = {}, children = []) { this.tag = tag; this.on = {}; this.children = children.filter((c) => c instanceof Node); this.style = {}; this.dataset = {}; Object.assign(this, props); }
  get firstChild() { return this.children[0] ?? {}; }
  addEventListener(type, f) { (this.on[type] ??= []).push(f); }
  fire(type, e = {}) { for (const f of this.on[type] ?? []) f({ type, target: this, button: 0, pointerId: 1, pointerType: "mouse", isPrimary: true, preventDefault() {}, ...e }); }
  append(...c) { this.children.push(...c); }
  remove() { this.gone = true; }
  focus() {} closest() { return null; } setPointerCapture() {}
  getContext() { return (this.g ??= canvas()); }
}
const el = (tag, props, ...children) => new Node(tag, props, children);
globalThis.window = globalThis;
globalThis.devicePixelRatio = 1;
globalThis.document = { createElement: (t) => el(t), addEventListener() {}, removeEventListener() {} };
globalThis.ImageData = class { constructor(w, h) { this.data = new Uint8ClampedArray(4 * w * h); } };

// the device: a layer as large as the words, answered when the test lets it
let waits = [], asked = [], picked = 0, stopped = 0;
globalThis.page = {
  pen: (c) => c.getContext("2d"), ...marks, ...colours, el, fail(e) { throw e; }, iconButton: (label, icon, onclick) => el("button", { label, onclick }), colourMenu() {},
  invoke: async (_, { action: a }) => {
    if (a.do !== "textLayer") return { recent: [], saved: [] };
    asked.push(a);
    await new Promise((done) => waits.push(done));
    const [width, height] = [Math.round(0.5 * a.px * a.text.length), Math.round(a.px)];
    // its size alone matters here: no cover is made of it
    return { width, height, left: Math.round(a.x), top: Math.round(a.y - 0.8 * a.px), cover: "" };
  },
  dropper: () => ({ move() {}, pick() { picked++; }, stop() { stopped++; }, hide() {} }),
};
const load = async (name) => {
  const code = readFileSync(new URL(`../../app/web/screens/photos/${name}`, import.meta.url), "utf8")
    .replace(/^import \{(.*)\} from .*$/gm, (_, names) => `const {${names.replaceAll(" as ", ": ")}} = globalThis.page;`);
  assert.ok(!/^import /m.test(code));
  return import(`data:text/javascript,${encodeURIComponent(code)}`);
};
Object.assign(page, await load("words.js"));
const { markup } = await load("markup.js");
const settled = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
const answered = async () => { for (const go of waits.splice(0)) go(); await settled(); };

const box = { x: 0, y: 0, w: 1000, h: 500 };
let ed, m, said;
beforeEach(() => {
  m?.leave();
  waits = []; asked = []; picked = stopped = 0; said = 0; drawn.length = 0;
  const g = canvas();
  ed = { stage: el("div"), recipe: { markup: [] }, src: { w: 1000, h: 500 }, box: { ...box }, marking: () => true, done() {}, typing() { said++; }, waits() {}, wrong() {},
    at: (e) => ({ x: e.clientX / ed.box.w, y: e.clientY / ed.box.h }), paint: () => m.draw(g, ed.box) };
  m = markup(ed);
});
const use = (label) => m.tools.children[0].children.find((b) => b.label === label).onclick();
const text = (t, size = 0.1) => ({ kind: "text", at: { x: 0.1, y: 0.5 }, text: t, color: "#FF0000", size });

test("Shift draws a square, inside the picture on every side", () => {
  use("Rectangle");
  for (const [from, to] of [[[100, 100], [900, 200]], [[900, 400], [100, 390]], [[500, 250], [510, 10]], [[990, 250], [400, 260]], [[100, 100], [160, 130]]]) {
    ed.recipe.markup = [];
    ed.stage.fire("pointerdown", { clientX: from[0], clientY: from[1] });
    ed.stage.fire("pointermove", { clientX: to[0], clientY: to[1], shiftKey: true });
    ed.stage.fire("pointerup", {});
    const r = ed.recipe.markup[0].rect;
    assert.ok(r.x >= 0 && r.y >= 0 && r.x + r.w <= 1 + 1e-9 && r.y + r.h <= 1 + 1e-9, JSON.stringify([from, to, r]));
    assert.ok(Math.abs(r.w * 1000 - r.h * 500) < 1e-6 && r.w > 0, `no square: ${JSON.stringify(r)}`);
  }
});

test("words being typed are a change; discarded, they are gone", () => {
  use("Text");
  ed.stage.fire("pointerdown", { clientX: 100, clientY: 100 });
  const input = ed.stage.children.at(-1);
  assert.equal(m.typed(), false, "nothing typed yet");
  input.value = "Ava";
  input.oninput();
  assert.equal(m.typed(), true);
  assert.ok(said > 0, "the editor is told");
  m.drop();
  assert.deepEqual([m.typed(), ed.recipe.markup, input.gone], [false, [], true]);
});

test("words stay on the photo while they are moved, zoomed and very large", async () => {
  ed.recipe.markup = [text("Ava")];
  ed.paint();
  await answered();
  const at = () => { drawn.length = 0; ed.paint(); assert.equal(drawn.length, 1, "the words are gone"); const [c, x, y, w = c.width, h = c.height] = drawn[0]; return [x, y, w, h].map(Math.round); };
  assert.deepEqual(at(), [100, 170, 150, 100]);
  // moved, and the device has not answered
  ed.recipe.markup = [{ ...text("Ava"), at: { x: 0.3, y: 0.6 } }];
  assert.deepEqual(at(), [300, 220, 150, 100]);
  const n = asked.length;
  for (let i = 0; i < 20; i++) { ed.recipe.markup = [{ ...text("Ava"), at: { x: 0.3 + i / 100, y: 0.6 } }]; ed.paint(); }
  assert.equal(asked.length, n, "asked for once more only when the last is here");
  // zoomed
  ed.recipe.markup = [text("Ava")];
  ed.box = { ...box, w: 4000, h: 2000 };
  assert.deepEqual(at(), [400, 680, 600, 400]);
  for (let i = 0; i < 3; i++) await answered();
  // and past the largest letters the device is asked for
  ed.box = { ...box, w: 40000, h: 20000 };
  assert.deepEqual(at(), [4000, 6800, 6000, 4000]);
  for (let i = 0; i < 3; i++) await answered();
  assert.ok(asked.at(-1).px <= 2000);
  assert.deepEqual(at(), [4000, 6800, 6000, 4000]);
});

test("the layers held are few in bytes, and none once the editor is left", async () => {
  ed.box = { ...box, w: 20000, h: 10000 };
  ed.recipe.markup = Array.from({ length: 12 }, (_, i) => text(`Lake house ${i}`));
  for (let i = 0; i < 4; i++) { ed.paint(); await answered(); }
  const n = asked.length;
  ed.paint();
  assert.equal(asked.length, n, "drawn again without asking");
  assert.ok(page.wordsBytes() > 0 && page.wordsBytes() <= 64 << 20, `${page.wordsBytes()} bytes`);
  // one still on its way as it is left is not kept either
  ed.recipe.markup = [text("late")];
  ed.paint();
  m.leave();
  assert.equal(page.wordsBytes(), 0);
  await answered();
  assert.equal(page.wordsBytes(), 0, "a late one was kept");
});

test("a pinch or a touch taken away picks no colour; a tap does", () => {
  const finger = { pointerType: "touch", clientX: 100, clientY: 100 };
  const start = () => { m.key({ key: "i", target: {} }); ed.stage.fire("pointerdown", finger); };
  start();
  ed.stage.fire("pointercancel", finger);
  assert.equal(picked, 0, "a cancelled touch picked");
  ed.stage.fire("pointerdown", finger);
  ed.stage.fire("pointerdown", { ...finger, pointerId: 2, isPrimary: false });
  ed.stage.fire("two");
  ed.stage.fire("pointerup", { ...finger, pointerId: 2, isPrimary: false });
  ed.stage.fire("pointerup", finger);
  assert.equal(picked, 0, "a pinch picked");
  ed.stage.fire("pointerdown", finger);
  ed.stage.fire("pointerup", finger);
  assert.equal(picked, 1);
});

test("the eyedropper takes one pixel's colour and copies its HEX, once", async () => {
  const told = [], copied = [];
  let can = true, reads = async () => ({ r: 29, g: 92, b: 66 });
  Object.assign(page, { fail: (e) => told.push(`! ${e}`), copyText: async (t) => { copied.push(await t); return can; }, pixelAt: (p) => (p.x < 1 ? p : null), turnedBy() {},
    hex: (c) => `#${[c.r, c.g, c.b].map((n) => n.toString(16).padStart(2, "0")).join("")}`.toUpperCase(), seenPixels: () => ({ size: async () => ({ w: 10, h: 10 }), now: () => null, get: () => reads() }) });
  const { dropper } = await load("dropper.js");
  const took = [];
  const start = async () => { const d = dropper({ ...ed, waits: (t) => { if (/copied/.test(t)) told.push(t); }, stage: Object.assign(el("div"), { classList: { add() {}, remove() {} } }) }, (c) => took.push(c)); await settled(); return d; };
  let d = await start();
  await d.pick({ clientX: 5000, clientY: 0 });
  assert.deepEqual([took, copied], [[], []], "nothing outside the photo");
  await d.pick({ clientX: 100, clientY: 100 });
  await d.pick({ clientX: 100, clientY: 100 });
  assert.deepEqual([took, copied, told], [[{ r: 29, g: 92, b: 66 }], ["#1D5C42"], ["#1D5C42 copied"]]);
  // no clipboard: the colour is taken all the same, and it is said
  can = false;
  d = await start();
  await d.pick({ clientX: 100, clientY: 100 });
  assert.deepEqual([took.length, told[1]], [2, "! Could not copy the colour"]);
  // a pixel that cannot be read copies nothing
  reads = async () => { throw new Error("no"); };
  d = await start();
  await d.pick({ clientX: 100, clientY: 100 });
  assert.deepEqual([took[2], copied.length, told.length], [null, 2, 2]);
});
