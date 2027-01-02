// The editor's Adjust tab (app/web/screens/photos/adjust.js) on a stand-in for
// the page: what its sliders and Auto set, and what is a step
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

class Node {
  constructor(tag, props = {}, children = []) { Object.assign(this, { tag, children: children.filter(Boolean), has: new Set() }, props); this.classList = { toggle: (c, on) => (on ? this.has.add(c) : this.has.delete(c)) }; }
  all() { return [this, ...this.children.flatMap((c) => c.all())]; }
}
const el = (tag, props, ...children) => new Node(tag, props, children);
const read = (p) => readFileSync(new URL(`../../app/web/screens/photos/${p}`, import.meta.url), "utf8");
const loaded = (p) => import(`data:text/javascript,${encodeURIComponent(read(p).replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;"))}`);
const waiting = [];
globalThis.page = { el, invoke: (_, { action }) => new Promise((done) => waiting.push([action, done])), iconButton: (label, icon, onclick) => el("button", { label, onclick }) };
for (const o of ["curves", "mixer", "masks", "graph"]) page[o] = () => ({ tools: () => el("div", { own: o }), let() { page.let = o; } });
page.newest = (await loaded("looked.js")).newest;
const { adjust } = await loaded("adjust.js");
const turns = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };

function editor() {
  const e = { tools: {}, steps: 0, drawn: [] };
  const ed = { id: "a", tool: (n) => e.tools[n] ?? null, done: () => e.steps++, again: () => show(), wrong: assert.fail,
    use: (n, s) => ed.useAll({ [n]: s && { v: 1, ...s } }), useAll(more) { e.tools = { ...e.tools, ...more }; for (const n of Object.keys(more)) if (!more[n]) delete e.tools[n]; } };
  const tab = adjust(ed), show = () => { e.drawn = tab.tools()[0].all(); };
  show();
  e.press = (label) => e.drawn.find((n) => n.label === label).onclick();
  e.group = (g) => e.drawn.find((n) => n.tag === "c-tabs").onchange({ detail: g });
  e.slider = () => e.drawn.find((n) => n.tag === "c-slider");
  e.set = () => e.drawn.filter((n) => n.has.has("set")).map((n) => n.label);
  return e;
}

test("a slider sets its tool, one at 0 is none, and letting go is a step", () => {
  const e = editor();
  assert.deepEqual([e.slider().label, e.slider().min, e.slider().max], ["Exposure", -5, 5]);
  e.press("Shadows");
  e.slider().oninput({ detail: 40 });
  assert.deepEqual([e.tools, e.steps, e.set()], [{ shadows: { v: 1, amount: 40 } }, 0, ["Shadows"]]);
  e.slider().onchange({ detail: 40 });
  e.slider().oninput({ detail: 0 });
  assert.deepEqual([e.tools, e.steps, e.set()], [{}, 1, []]);
  e.group("Detail");
  assert.deepEqual([e.slider().label, e.slider().min], ["Sharpen", 0]);
  e.group("Advanced");
  assert.ok(e.drawn.some((n) => n.own === "curves") && !e.slider());
  e.group("Light");
  assert.ok(page.let === "curves" && e.slider().label === "Shadows", "put down, and back where one was");
});

test("Auto sets the sliders and leaves the others, and is one step once it is answered", async () => {
  const e = editor();
  e.group("Detail");
  e.slider().oninput({ detail: 30 });
  e.group("Light");
  e.press("Auto");
  assert.deepEqual(waiting.at(-1)[0], { do: "auto", id: "a", recipe: {}, much: 100 });
  waiting.at(-1)[1]({ exposure: 0.5, contrast: 0, shadows: 20 });
  await turns();
  assert.deepEqual([e.tools, e.steps], [{ sharpen: { v: 1, amount: 30 }, exposure: { v: 1, amount: 0.5 }, shadows: { v: 1, amount: 20 } }, 1]);
  // half of it: the last one asked is the one that stands
  const n = waiting.length;
  for (const m of [80, 60]) e.slider().oninput({ detail: m });
  e.slider().onchange({ detail: 50 });
  waiting.at(-1)[1]({ exposure: 0.4, shadows: 16 });
  await turns();
  assert.deepEqual([waiting.length - n, waiting.at(-1)[0].much, e.steps], [2, 50, 1]);
  waiting.at(-1)[1]({ exposure: 0.25, shadows: 0 });
  await turns();
  assert.deepEqual([e.tools, e.steps], [{ sharpen: { v: 1, amount: 30 }, exposure: { v: 1, amount: 0.25 } }, 2]);
});
