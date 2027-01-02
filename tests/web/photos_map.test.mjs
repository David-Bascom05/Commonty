// Photos' map kept between visits (app/web/screens/photos/map.js), on a
// stand-in for the page and for MapLibre
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { mock } from "node:test";

const node = (props = {}, ...children) => ({ ...props, children, style: {}, dataset: {}, isConnected: true, clientWidth: 900, clientHeight: 600,
  append(...c) { for (const x of c) x.isConnected = true; }, remove() { this.isConnected = false; }, replaceChildren() {}, addEventListener() {} });
let removed = 0, idle = null, contexts = 0, drawn = [];
const made = [];
class Map {
  constructor(options) { this.canvas = node(); made.push(options); }
  on() {} once(what, then) { if (what === "idle") idle = then; if (what === "remove") this.gone = then; } off() {} stop() {} redraw() {} resize() {}
  addSource() {} addLayer(l) { drawn.push(l.id); }
  getCanvas() { return this.canvas; }
  getSource() { return { setData() {} }; }
  remove() { removed++; this.gone?.(); }
}
// what a first look waits for, let go by the test
let arrive;
const library = new Promise((done) => { arrive = () => done({ setWorkerUrl() {}, addProtocol() {}, prewarm() {}, Map }); });
globalThis.page = {
  el: (_, props, ...children) => node(props, ...children),
  library: () => library,
  invoke: async (_, { action }) => (action.do === "places" ? [["a", 52, 5, 1]] : {}),
  go() {}, noted: (l) => l, fail: (e) => { throw e; }, ready: async () => {}, side: () => node(), tileBase: () => "", land: (s) => s, layers: () => ({ over: [], words: [{ id: "names" }] }),
};
globalThis.window = globalThis;
// what the page hears of the person
const heard = new Set();
const person = () => { for (const f of [...heard]) f(); };
globalThis.document = { addEventListener: (_, f) => heard.add(f), removeEventListener: (_, f) => heard.delete(f), createElement: () => ({ getContext() { contexts++; return null; } }), head: { appendChild: (x) => x }, body: node(), querySelector: () => node() };
globalThis.getComputedStyle = () => ({ paddingLeft: "0", paddingRight: "0" });
globalThis.ResizeObserver = class { observe() {} disconnect() {} };
globalThis.requestAnimationFrame = () => 0;
globalThis.cancelAnimationFrame = () => {};
globalThis.fetch = async () => ({ ok: true, json: async () => ({}) });
const code = readFileSync(new URL("../../app/web/screens/photos/map.js", import.meta.url), "utf8")
  .replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;")
  .replace(/import\("[^"]*maplibre-gl\.mjs"\)/, "globalThis.page.library()")
  .replaceAll("import.meta.url", '"file:///app/web/screens/photos/map.js"');
assert.ok(!/^import /m.test(code));
const settled = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
const HOUR = 60 * 60_000;

test("the map in the page is never let go, however it was opened; out of it, after a while", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  const { photoMap, mapSoon } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
  // the pointer on its way, and the click, before anything has come
  mapSoon();
  photoMap.render();
  arrive();
  await settled();
  mock.timers.tick(HOUR);
  assert.equal(removed, 0, "the open map went blank");
  // left: kept a while, then let go
  photoMap.leave();
  mock.timers.tick(60_000);
  assert.equal(removed, 0);
  mock.timers.tick(HOUR);
  assert.equal(removed, 1);
  // drawn ahead and never opened: let go too; ahead and then opened: not
  mapSoon(); await settled();
  mock.timers.tick(HOUR);
  assert.equal(removed, 2);
  mapSoon(); await settled();
  photoMap.render(); await settled();
  mock.timers.tick(HOUR);
  assert.equal(removed, 2);
  mock.timers.reset();
});

test("what a first look draws is built once, a part at a time, while the person does nothing", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  arrive();
  const { readyMap, forgetMap } = await import(`data:text/javascript,${encodeURIComponent(code)}#warm`);
  const quiet = async () => { mock.timers.tick(200); await settled(); };
  made.length = removed = contexts = drawn.length = 0;
  readyMap(); await settled();
  // scrolling: nothing is started
  for (let i = 0; i < 20; i++) { mock.timers.tick(150); person(); await settled(); }
  assert.equal(contexts, 0);
  await quiet();
  assert.equal(contexts, 1);
  assert.equal(made.length, 0, "two parts in one go hold the page up");
  await quiet();
  assert.ok(made.length === 1 && made[0].interactive === false && made[0].container.style.width === "256px");
  // the photos, their numbers and the names, each once the one before is drawn
  for (const part of [["photo-clusters", "photo-one"], ["photo-counts"], ["names"]]) {
    await quiet();
    assert.deepEqual(drawn, [], "before the last part was drawn");
    idle(); await settled();
    mock.timers.tick(150); person(); await settled();
    assert.deepEqual(drawn, [], "while the person was at it");
    await quiet();
    assert.deepEqual(drawn.splice(0), part);
  }
  assert.equal(removed, 0);
  idle(); await settled();
  assert.ok(removed === 1 && !made[0].container.isConnected, "the small one is taken away once drawn");
  assert.equal(heard.size, 0);
  // once: after a lock too the card is still started
  forgetMap(); readyMap(); await quiet(); await quiet();
  assert.equal(contexts, 1);
  mock.timers.reset();
});

test("nothing is built beside the map itself, nor after a lock", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  arrive();
  const quiet = async () => { mock.timers.tick(200); await settled(); };
  // the pointer came before the small map was there: the map itself is made, alone
  const other = await import(`data:text/javascript,${encodeURIComponent(code)}#between`);
  made.length = drawn.length = 0;
  other.readyMap(); await settled(); await quiet();
  other.mapSoon(); await settled();
  await quiet();
  assert.ok(made.length === 1 && made[0].interactive === undefined, `${made.length} made`);
  // it came while the small one was at work: that one goes at once
  for (const [name, comes] of [["pointer", (m) => m.mapSoon()], ["lock", (m) => m.forgetMap()]]) {
    const m = await import(`data:text/javascript,${encodeURIComponent(code)}#${name}`);
    made.length = drawn.length = 0;
    m.readyMap(); await settled(); await quiet(); await quiet();
    assert.ok(made.length === 1 && made[0].container.isConnected);
    comes(m); await settled();
    assert.ok(!made[0].container.isConnected, name);
    // (with the pointer, `idle` is the map itself's by now)
    if (name === "lock") idle();
    await quiet(); await quiet();
    assert.deepEqual(drawn, [], name);
  }
  mock.timers.reset();
});
