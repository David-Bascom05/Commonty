// Adjust's masks (app/web/screens/photos/masks.js) on a stand-in for the page:
// where a press on the photo puts them, and what they hold
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import * as frame from "../../app/web/screens/photos/frame.js";
import { plain } from "../../app/web/screens/photos/steps.js";

class Node {
  constructor(tag, props = {}, children = []) { Object.assign(this, { tag, children: children.filter(Boolean), on: {}, isConnected: true }, props); const has = new Set(); this.classList = { toggle: (c, on) => (on ? has.add(c) : has.delete(c)) }; }
  addEventListener(t, f) { this.on[t] = f; }
  replaceChildren(...c) { this.children = c; }
  setPointerCapture() {}
  getBoundingClientRect() { return { left: 0, top: 0 }; }
  all() { return [this, ...this.children.flatMap((c) => c.all())]; }
}
const el = (tag, props, ...children) => new Node(tag, props, children);
globalThis.page = { ...frame, el, iconButton: (label, icon, onclick) => el("button", { label, onclick }), menu: (_, items) => { page.items = items; }, dropper: (_, done) => { page.drop = done; return { stop: () => done(null) }; } };
const code = readFileSync(new URL("../../app/web/screens/photos/masks.js", import.meta.url), "utf8").replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;").replaceAll(`import("../../kit/menu.js")`, "Promise.resolve(globalThis.page)");
const { masks } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
const turns = async () => { for (let i = 0; i < 5; i++) await Promise.resolve(); };

// a photo 400 by 200, shown one for one
async function editor(more = {}) {
  const e = { recipe: { ...plain(), ...more }, steps: 0 };
  const ed = { stage: el("div"), src: { w: 400, h: 200 }, over: null, get recipe() { return e.recipe; }, box: { x: 0, y: 0, w: 400, h: 200 },
    at: (p) => frame.placeIn(ed.box, p.clientX, p.clientY), paint() {}, room() {}, done: () => e.steps++, tool: (n) => e.recipe.tools[n] ?? null, again: () => { e.box = m.tools(() => {}); },
    use(n, s) { const tools = { ...e.recipe.tools }; if (s) tools[n] = { v: 1, ...s }; else delete tools[n]; e.recipe = { ...e.recipe, tools }; } };
  const m = masks(ed, [["Light", [["Exposure", "b", "exposure", -5, 5, 0.05], ["Shadows", "s", "shadows"]]]]);
  ed.again();
  await turns();
  const find = (f) => e.box.all().find(f);
  return Object.assign(e, { ed, m, list: () => e.recipe.tools.masks?.list, press: async (label) => { find((n) => n.label === label).onclick(); await turns(); },
    add: async (label) => { find((n) => n.label === "Add a mask").onclick(); await turns(); page.items.find((i) => i.label === label).onpick(); await turns(); },
    tab: async (t) => { find((n) => n.tag === "c-tabs").onchange({ detail: t }); await turns(); }, slider: (label) => find((n) => n.tag === "c-slider" && n.label === label),
    drag(...at) { at.forEach(([clientX, clientY], i) => ed.stage.on[i ? "pointermove" : "pointerdown"]({ button: 0, pointerId: 1, clientX, clientY })); ed.stage.on.pointerup({}); } });
}

test("a line's ends go where they are dragged, and it is red only while its place is set", async () => {
  const e = await editor();
  await e.add("Line");
  assert.deepEqual([e.list()[0].shape, e.ed.over, e.steps], [{ kind: "line", from: [0.5, 0.2], to: [0.5, 0.6] }, { mask: 0 }, 1]);
  assert.ok(!e.m.idle({ clientX: 200, clientY: 120 }) && e.m.idle({ clientX: 20, clientY: 20 }), "a press elsewhere moves the photo");
  e.drag([200, 120], [100, 180]);
  assert.deepEqual([e.list()[0].shape.to, e.steps], [[0.25, 0.9], 2]);
  await e.tab("Light");
  assert.equal(e.ed.over, null);
  e.slider("Exposure").oninput({ detail: -1 });
  assert.deepEqual(e.list()[0].tools, { exposure: { v: 1, amount: -1 } });
  e.slider("Exposure").oninput({ detail: 0 });
  assert.deepEqual(e.list()[0].tools, {});
});

test("painting makes a mask of its first stroke, in the photo's own places", async () => {
  const e = await editor({ turns: 2 });
  await e.add("Brush");
  assert.equal(e.list(), undefined, "nothing painted, no mask");
  e.drag([40, 20], [42, 20], [200, 20]);
  assert.deepEqual(e.list()[0].shape, { kind: "brush", strokes: [{ size: 0.08, soft: 0.5, erase: false, at: [[0.9, 0.9], [0.5, 0.9]] }] }, "turned about, and steps too small are left out");
  await e.press("Erase");
  e.drag([200, 20]);
  assert.deepEqual([e.list()[0].shape.strokes.length, e.list()[0].shape.strokes[1].erase, e.steps], [2, true, 2]);
  // a second finger drops the stroke it began
  e.ed.stage.on.pointerdown({ button: 0, clientX: 9, clientY: 9 });
  e.ed.stage.on.two();
  assert.equal(e.list()[0].shape.strokes.length, 2);
});

test("a round is as wide and turned as it is pulled, turned inside out, and deleted", async () => {
  const e = await editor();
  await e.add("Round");
  // its right end: 0.2 of the longer side from the middle
  e.drag([280, 100], [200, 180]);
  assert.deepEqual([e.list()[0].shape.size, e.list()[0].shape.turn], [[0.2, 0.2], 90]);
  await e.press("Turn inside out");
  assert.equal(e.list()[0].invert, true);
  await e.press("Delete the mask");
  assert.deepEqual([e.list(), e.ed.over], [undefined, null]);
});

test("a colour is taken from the photo; given up, there is no mask", async () => {
  const e = await editor();
  await e.add("Range of colour");
  page.drop(null);
  await turns();
  assert.deepEqual([e.list(), e.steps], [undefined, 0]);
  await e.add("Range of colour");
  page.drop({ r: 10, g: 20, b: 200 });
  await turns();
  assert.deepEqual([e.list()[0].shape, e.steps], [{ kind: "colour", of: [10, 20, 200], wide: 0.4 }, 1]);
});
