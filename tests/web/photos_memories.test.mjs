// The memories' page (screens/photos/memories.js) on a stand-in for the page's
// elements and the device: the slideshow goes on until it is touched, and a
// photo hidden meanwhile leaves it at once.
//   node --test tests/web/photos_memories.test.mjs
import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

class Node_ {
  constructor(tag, props, children) {
    Object.assign(this, { tag, kids: [], on: {}, dataset: {}, isConnected: true }, props);
    const names = new Set((props.className ?? "").split(" "));
    this.classList = { add: (c) => names.add(c), toggle: (c, on) => (on ? names.add(c) : names.delete(c)), contains: (c) => names.has(c) };
    this.append(...children);
  }
  get children() { return this.kids; }
  get firstElementChild() { return this.kids[0]; }
  append(...c) { for (const x of c) { x.parent = this; this.kids.push(x); } }
  prepend(x) { this.kids.unshift(x); }
  replaceChildren(...c) { this.kids = []; this.append(...c); }
  remove() { this.parent.kids = this.parent.kids.filter((k) => k !== this); }
  addEventListener(name, f) { this.on[name] = f; }
  cloneNode() { return new Node_("img", {}, []); }
  focus() {}
}
globalThis.stand = {
  el: (tag, props = {}, ...children) => new Node_(tag, props, children), went: [], did: [], row: [], failed: [],
  go: (...a) => stand.went.push(a), fail: (e) => stand.failed.push(e), toast: (words) => { stand.toasts.push(words); }, toasts: [], answer: null,
  invoke: async (_, { action }) => { stand.did.push(action); const own = stand.answer?.(action); if (own) return own; return action.do === "memories" ? structuredClone(stand.row) : { key: "k" }; },
  menus: [],
};
globalThis.requestAnimationFrame = (f) => f();
const from = {
  "dom.js": "export const { el } = stand;", "menu.js": "export const menuButton = (_, items) => stand.menus.push(items);",
  "app.js": "export const { invoke, go, fail, toast } = stand;", "parts.js": "export const iconButton = (label, name, onclick) => stand.el('button', { ariaLabel: label, onclick }, stand.el('i'));",
  "photos.js": "export const noted = (x) => x, ownThumbs = {}, picture = async () => stand.el('img'), ready = async () => {}, thumb = async () => stand.el('img'), tileUrl = (i) => i;",
  "pick.js": "export const addTo = async () => {};",
};
register(`data:text/javascript,${encodeURIComponent(`
  const from = ${JSON.stringify(from)};
  export async function resolve(spec, context, next) {
    const s = from[spec.split("/").pop()];
    if ((context.parentURL ?? "").endsWith("/memories.js") && s) return { url: "data:text/javascript," + encodeURIComponent(s), shortCircuit: true };
    return next(spec, context);
  }`)}`);
const { photoMemory, memoriesRow, today } = await import("../../app/web/screens/photos/memories.js");

const memory = (kind, ids) => ({ key: kind, kind, title: "Rome", under: "", days: "9 to 16 August 2025", from: "2025-08-09", to: "2025-08-16", place: { lat: 1, lon: 2, km: 3, name: "Rome" }, photos: ids.map((id) => ({ id })) });
const settle = async () => { for (let i = 0; i < 20; i++) await new Promise((next) => setImmediate(next)); };
const shown = (page) => page.kids[0].kids.at(-1)?.dataset.id;
const pass = async (ms) => { mock.timers.tick(ms); await settle(); };
async function opened(kind, ids) {
  Object.assign(stand, { row: [memory(kind, ids)], went: [], did: [], menus: [] });
  const page = photoMemory.render({ key: kind });
  // the menu's part is read as the page opens
  while (!stand.menus.length) await settle();
  await settle();
  return page;
}
mock.timers.enable({ apis: ["setTimeout"] });

test("it goes on by itself, stops at a touch and at its end", async () => {
  const page = await opened("trips", ["a", "b", "c"]);
  assert.equal(shown(page), "a");
  assert.ok(stand.did.some((a) => a.do === "memorySeen" && a.key === "trips"));
  await pass(5000);
  assert.equal(shown(page), "b");
  page.kids[0].on.pointerup();
  await pass(20000);
  assert.equal(shown(page), "b");
  page.on.keydown({ key: " ", target: { closest: () => null }, preventDefault() {} });
  await pass(5000);
  await pass(5000);
  assert.ok(shown(page) === "c" && !page.classList.contains("playing"));
  photoMemory.leave();
});

test("a photo hidden or deleted meanwhile leaves it at once, and the memory when none is left", async () => {
  const page = await opened("trips", ["a", "b", "c"]);
  stand.row = [memory("trips", ["b", "c"])];
  photoMemory.changed(["photos"]);
  await settle();
  assert.equal(shown(page), "b");
  await pass(5000);
  assert.equal(shown(page), "c");
  stand.row = [];
  photoMemory.changed(["photos"]);
  await settle();
  assert.deepEqual(stand.went, [["photos", {}]]);
  photoMemory.leave();
});

test("never again is one press, and then and now offers its place alone", async () => {
  await opened("trips", ["a"]);
  const names = () => stand.menus[0]().map((i) => i.label).filter(Boolean);
  assert.deepEqual(names(), ["Make an album", "Make a collage", "9 to 16 August 2025", "Rome"]);
  stand.menus[0]().find((i) => i.label === "Rome").onpick();
  await settle();
  assert.deepEqual(stand.did.at(-1), { do: "memoryAway", place: { lat: 1, lon: 2, km: 3, name: "Rome" } });
  assert.equal(stand.went.length, 1);
  photoMemory.leave();
  await opened("thenAndNow", ["a"]);
  assert.deepEqual(names(), ["Make an album", "Make a collage", "Rome"]);
  photoMemory.leave();
});

test("a collage begins with the memory's photos and its name, and goes back to it", async () => {
  await opened("trips", ["a", "b"]);
  stand.menus[0]().find((i) => i.label === "Make a collage").onpick();
  const [name, params] = stand.went.at(-1);
  assert.deepEqual([name, params.ids, params.title, params.back.name], ["photoCollage", ["a", "b"], "Rome", "photoMemory"]);
  assert.ok(params.back.params.key);
  photoMemory.leave();
});

test("a video is offered where one can be made, and told when it is there", async () => {
  const plain = stand.invoke;
  const answers = { memoryVideo: () => ({ started: true }), memoryVideoState: () => states.shift() };
  let states = [{ can: true }];
  stand.answer = (action) => answers[action.do]?.();
  await opened("trips", ["a", "b"]);
  const item = (label) => stand.menus[0]().find((i) => i.label === label);
  assert.ok(item("Make a video with music"));
  stand.toasts.length = 0;
  states = [{ running: true }, { running: false, made: "ff" }];
  item("Make a video").onpick();
  await settle();
  assert.deepEqual(stand.did.at(-1), { do: "memoryVideo", ids: ["a", "b"], title: "Rome", music: false });
  await pass(1000);
  await pass(1000);
  assert.deepEqual(stand.toasts, ["Making the video…", "The video is in Photos"]);
  photoMemory.leave();
  stand.answer = null;
  await opened("trips", ["a"]);
  assert.equal(item("Make a video"), undefined, "not where none can be made");
  photoMemory.leave();
  assert.equal(plain, stand.invoke);
});

test("the row is there only when there is one, and takes its room when it comes", async () => {
  stand.row = [];
  const grown = [];
  const row = memoriesRow((by) => grown.push(by));
  await row.read();
  assert.equal(row.high(), 0);
  grown.length = 0;
  stand.row = [memory("trips", ["a"])];
  await row.read();
  assert.ok(row.high() > 0 && grown[0] === row.high() && row.el.kids.length === 1);
  assert.equal(today(new Date(2026, 0, 5, 23, 59)), "2026-01-05", "the person's own day");
});
