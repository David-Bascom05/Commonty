// The lines of Photos' settings, run on a stand-in for the page's elements
// and the device: which lines there are, and what a switch asks.
//   node --test tests/web/photos_switches.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

const dom = `export const el = (tag, props = {}, ...children) => ({ tag, ...props, children,
  replaceChildren(...c) { this.children = c; }, querySelector: () => ({ focus() { globalThis.focused = true; } }) });`;
register(`data:text/javascript,${encodeURIComponent(`
  export async function resolve(spec, context, next) {
    if (/switches\\.js$/.test(context.parentURL ?? "") && spec.startsWith("../../kit/")) return { url: "data:text/javascript," + encodeURIComponent(spec.endsWith("dom.js") ? ${JSON.stringify(dom)} : ""), shortCircuit: true };
    return next(spec, context);
  }`)}`);
const { switches } = await import("../../app/web/screens/photos/switches.js");

const lines = () => [{ key: "memories", name: "Memories", of: null, on: true }, { key: "trips", name: "Trips", of: "memories", on: false }, { key: "dates", name: "Check dates", of: null, on: true }];
// a device that holds them, or takes none
function page({ refuses = false, has = lines() } = {}) {
  const asked = [], failed = [], said = [];
  const s = switches({ fail: (e) => failed.push(e), some: (yes) => said.push(yes), ask: async (a) => {
    asked.push(a);
    if (a.do === "switch") { if (refuses) throw new Error("locked"); has.find((l) => l.key === a.key).on = a.on; }
    return structuredClone(has);
  } });
  const shown = () => s.body.children.map((l) => [l.children[0].text, l.children[1].checked]);
  const press = (name, on) => s.body.children.find((l) => l.children[0].text === name).children[1].onchange({ detail: on });
  return { ...s, asked, failed, said, shown, press };
}

test("each line is its name and a switch, and a part goes with what it is of", async () => {
  const p = page();
  await p.start();
  assert.deepEqual(p.shown(), [["Memories", true], ["Trips", false], ["Check dates", true]]);
  await p.press("Memories", false);
  assert.deepEqual(p.asked.at(-1), { do: "switch", key: "memories", on: false });
  assert.deepEqual(p.shown(), [["Memories", false], ["Check dates", true]]);
  await p.press("Memories", true);
  assert.deepEqual(p.shown()[1], ["Trips", false], "as it was");
});

test("one the device did not take goes back, and is said", async () => {
  const p = page({ refuses: true });
  await p.start();
  await p.press("Check dates", false);
  assert.equal(p.failed.length, 1);
  assert.deepEqual(p.shown().at(-1), ["Check dates", true]);
});

test("with no line there is no card", async () => {
  const p = page({ has: [] });
  await p.start();
  assert.deepEqual(p.said, [false]);
});
