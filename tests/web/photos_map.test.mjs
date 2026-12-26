// Photos' map kept between visits (app/web/screens/photos/map.js), on a
// stand-in for the page and for MapLibre
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test, { mock } from "node:test";

const node = (props = {}, ...children) => ({ ...props, children, style: {}, dataset: {}, isConnected: true, clientWidth: 900, clientHeight: 600,
  append(...c) { for (const x of c) x.isConnected = true; }, remove() { this.isConnected = false; }, replaceChildren() {}, addEventListener() {} });
let removed = 0;
class Map {
  constructor() { this.canvas = node(); }
  on() {} once() {} off() {} stop() {} redraw() {} resize() {}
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
globalThis.document = { head: { appendChild: (x) => x }, body: node(), querySelector: () => node() };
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
