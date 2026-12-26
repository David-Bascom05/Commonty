// Photos' map kept between visits (app/web/screens/photos/map.js), on a
// stand-in for the page and for MapLibre
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { mock } from "node:test";

const node = (props = {}, ...children) => ({ ...props, children, style: {}, dataset: {}, isConnected: true, clientWidth: 900, clientHeight: 600,
  append(...c) { for (const x of c) x.isConnected = true; }, remove() { this.isConnected = false; }, replaceChildren() {}, addEventListener() {} });
let removed = 0, idle = null, contexts = 0;
const made = [];
class Map {
  constructor(options) { this.canvas = node(); made.push(options); }
  on() {} once(what, then) { if (what === "idle") idle = then; } off() {} stop() {} redraw() {} resize() {}
  getCanvas() { return this.canvas; }
  getSource() { return { setData() {} }; }
  remove() { removed++; }
}
// what a first look waits for, let go by the test
let arrive;
const library = new Promise((done) => { arrive = () => done({ setWorkerUrl() {}, addProtocol() {}, prewarm() {}, Map }); });
globalThis.page = {
  el: (_, props, ...children) => node(props, ...children),
  library: () => library,
  invoke: async (_, { action }) => (action.do === "places" ? [["a", 52, 5, 1]] : {}),
  go() {}, fail: (e) => { throw e; }, ready: async () => {}, side: () => node(), tileBase: () => "", land: (s) => s, layers: () => ({ over: [], words: [] }),
};
globalThis.window = globalThis;
globalThis.document = { createElement: () => ({ getContext() { contexts++; return null; } }), head: { appendChild: (x) => x }, body: node(), querySelector: () => node() };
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

test("the graphics card is started while Photos has nothing to do, once, and never beside a map", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  arrive();
  const { readyMap, forgetMap } = await import(`data:text/javascript,${encodeURIComponent(code)}#warm`);
  made.length = removed = contexts = 0;
  readyMap(); await settled();
  assert.equal(contexts, 1);
  assert.equal(made.length, 0, "both parts in one go hold the page up");
  mock.timers.tick(50); await settled();
  assert.ok(made.length === 1 && made[0].interactive === false && made[0].container.style.width === "64px");
  idle();
  assert.ok(removed === 1 && !made[0].container.isConnected, "the small one is taken away once drawn");
  // after a lock too the card is still started
  forgetMap(); readyMap(); mock.timers.tick(50); await settled();
  assert.equal(contexts, 1);
  // the pointer came between the two parts: the map itself is made, alone
  const other = await import(`data:text/javascript,${encodeURIComponent(code)}#between`);
  made.length = 0;
  other.readyMap(); await settled();
  other.mapSoon(); await settled();
  mock.timers.tick(50); await settled();
  assert.ok(made.length === 1 && made[0].interactive === undefined, `${made.length} made`);
  mock.timers.reset();
});
