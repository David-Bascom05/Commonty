// The album page and the viewer opened from it, run on stand-ins for the
// page, the kit and the device: what is asked of the device, and when.
//   node --test tests/web/albums.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

// every module the two screens and the picking import is a stand-in that reads `globalThis.page`
const stands = {
  "kit/dom.js": `export const el = (...a) => globalThis.page.el(...a); export const icon = () => null;`,
  "kit/button.js": ``, "kit/tabs.js": ``, "kit/field.js": ``, "kit/iconbutton.js": ``, "photos/parts.js": ``,
  "kit/menu.js": `export const menuButton = (host, items) => { host.items = items; return host; };`,
  "kit/popup.js": `export const popup = (o) => (globalThis.page.popped = o, { close() {} }); export const confirmPopup = (o) => (globalThis.page.question = o);`,
  "web/app.js": `const p = () => globalThis.page;
    export const invoke = (c, a) => p().invoke(c, a.action); export const go = (to, params) => p().went.push([to, params]);
    export const fail = (e) => p().failed.push(e); export const toast = (t) => p().said.push(t); export const when = () => ""; export const size = () => ""; export const status = (globalThis.signedIn = {});`,
  "photos/photos.js": `export const ready = async () => {}; export const side = () => null; export const tileUrl = (i) => i; export const videoUrl = tileUrl;
    export const viewUrl = tileUrl; export const deepUrl = tileUrl; export const views = new Map(); export const sharedTile = tileUrl;
    export const decoded = async () => null; export const picture = decoded; export const ahead = () => {}; export const fitAhead = () => {};
    export const forgetMonths = () => {}; export const nowIn = () => {}; export const hiddenView = () => false; export const leftHidden = () => {}; export const photos = { lastScroll: 0 };
    export const month = async (view, m) => globalThis.page.months[m] ?? [];
    export const ownThumbs = {}; export const sharedThumbs = {}; export const thumb = decoded; export const squarePicture = () => {};
    export const saidUnkept = () => {}; export const noted = (l) => l; export const editOf = () => undefined;`,
  "web/space.js": `export const currentSpace = () => globalThis.page.space ?? null; export const spaceList = () => globalThis.page.spaces ?? [];`,
  "photos/search.js": `export const searched = {};`,
  "web/here.js": `export const stateOf = () => ({ state: "", pct: 0 }); export const watch = () => () => {}; export const read = async () => {};`,
  "photos/phone.js": `export const onPhone = () => false;`,
  "photos/show.js": `export const slideshow = () => {};`,
  "video/video.js": `export const play = () => {}; export const takeHeld = () => null;`,
  "photo/viewer.js": `export const viewer = (o) => (globalThis.page.viewer = o, { root: globalThis.page.el("div"), stage: globalThis.page.el("div"),
    info: globalThis.page.el("aside"), ends() {}, fit() {}, show() {}, empty() {}, leave() {} });`,
  "photo/parts.js": `export const iconButton = (label, name, onclick) => globalThis.page.el("button", { ariaLabel: label, onclick });`,
};
register(`data:text/javascript,${encodeURIComponent(`
  const stands = ${JSON.stringify(stands)};
  export async function resolve(spec, context, next) {
    if (context.parentURL && /\\/screens\\/photos\\/(albums|pick|viewer)\\.js$/.test(context.parentURL)) {
      const whole = new URL(spec, context.parentURL).pathname;
      const key = Object.keys(stands).find((k) => whole.endsWith("/" + k));
      if (key) return { url: "data:text/javascript," + encodeURIComponent(stands[key]), shortCircuit: true };
    }
    return next(spec, context);
  }`)}`);

// just enough of an element
function el(tag, props = {}, ...children) {
  const e = { tag, children: [], dataset: {}, style: {}, heard: {}, ...(tag === "c-field" ? { value: "" } : {}), className: "", isConnected: true };
  const has = (name) => e.className.split(" ").includes(name);
  Object.assign(e, {
    classList: { toggle() {}, add() {}, remove() {}, contains: has },
    append: (...c) => e.children.push(...c.filter(Boolean)), prepend: (...c) => e.children.unshift(...c),
    replaceChildren: (...c) => { e.children = c.filter(Boolean); }, remove() {}, focus() {}, select() {}, after() {},
    addEventListener: (n, f) => (e.heard[n] ??= []).push(f),
    fire: (n, ev = {}) => (e.heard[n] ?? []).forEach((f) => f({ target: e, ...ev })),
    all: () => e.children.flatMap((c) => (c.all ? [c, ...c.all()] : [])),
    querySelectorAll: (s) => e.all().filter((c) => (s.startsWith(".") ? c.className.split(" ").includes(s.slice(1)) : c.tag === s)),
    querySelector: (s) => e.querySelectorAll(s)[0] ?? null,
    getBoundingClientRect: () => ({ top: 0 }),
    closest: (s) => (s.startsWith(".") && has(s.slice(1)) ? e : null),
  });
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined) continue;
    if (k === "dataset") Object.assign(e.dataset, v);
    else if (k === "text") e.textContent = v;
    else e[k] = v;
  }
  e.append(...children.flat().filter((c) => typeof c === "object"));
  return e;
}
globalThis.IntersectionObserver = class {
  constructor(f) { this.f = f; }
  observe(target) { setImmediate(() => this.f([{ isIntersecting: true, target }], this)); }
  unobserve() {} disconnect() {}
};
globalThis.devicePixelRatio = 1;
globalThis.innerHeight = 800;
globalThis.document = { getElementById: () => el("div") };
globalThis.window = globalThis;

const settled = async () => { for (let i = 0; i < 20; i++) await new Promise((ok) => setImmediate(ok)); };
const photo = (id) => ({ id, taken: 1_700_000_000, media: 0, month: "2023-11" });

// a device that answers from `album`; `held` actions are never answered
function start(album, held = []) {
  const page = (globalThis.page = { el, asked: [], went: [], said: [], failed: [], months: {} });
  page.invoke = (command, action) => {
    if (command === "org") return Promise.resolve([{ id: "o", title: "Family", sections: ["photos"] }]);
    page.asked.push(action);
    if (held.includes(action.do)) return new Promise(() => {});
    const answers = { album: structuredClone(album), open: { summary: [{ month: "2023-11", count: 1 }], first: { entries: [photo("9")] } },
      sharedNew: { album: "theirs" }, details: { name: "a", width: 1, height: 1 }, albumDelete: page.deletes ?? { ok: true } };
    return Promise.resolve(page.answers?.[action.do]?.() ?? answers[action.do] ?? { ok: true });
  };
  return page;
}
const { photoAlbum } = await import("../../app/web/screens/photos/albums.js");
const { photo: viewer } = await import("../../app/web/screens/photos/viewer.js");
const { chooseAlbum } = await import("../../app/web/screens/photos/pick.js");

const empty = { name: "New album", about: "", cover: null, manual: false, entries: [] };
async function open(album, params, held) {
  const page = start(album, held);
  page.root = photoAlbum.render(params);
  await settled();
  return page;
}
const labelled = (page, label) => {
  const found = [page.root, ...(page.popped ? [page.popped.body] : [])].flatMap((r) => r.all()).find((e) => e.label === label || e.title === label || e.ariaLabel === label);
  assert.ok(found, `a control called ${label}`);
  return found;
};
const removed = (page) => page.asked.filter((a) => a.do === "albumDelete" || a.do === "albumDiscard");

test("a new album left as it was made is discarded, the device checking", async () => {
  const page = await open(empty, { album: "new", fresh: true });
  photoAlbum.leave();
  assert.deepEqual(removed(page), [{ do: "albumDiscard", album: "new", name: "New album" }]);
});

test("an album is kept from the recovery contact, and only where there is one", async () => {
  const album = { ...empty, name: "Trip", entries: [photo("1")] };
  // the kit's menu is loaded when the page is drawn; its list is made as it opens
  const things = async (on) => {
    for (let i = 0; i < 100 && !labelled(on, "More").items; i++) await settled();
    return labelled(on, "More").items();
  };
  let page = await open(album, { album: "trip" });
  assert.ok(!(await things(page)).some((i) => i.label.includes("recovery")));
  assert.ok(!page.asked.some((a) => a.do === "albumKeepBack"));
  globalThis.signedIn.account = { contact: { state: "ready" } };
  try {
    page = start(album);
    page.answers = { albumKeepBack: () => ({ on: Boolean(page.asked.at(-1).on) }) };
    page.root = photoAlbum.render({ album: "trip" });
    await settled();
    const item = async (label) => (await things(page)).find((i) => i.label === label);
    (await item("Keep from recovery contact")).onpick();
    await settled();
    assert.deepEqual(page.asked.at(-1), { do: "albumKeepBack", album: "trip", on: true });
    assert.ok(page.root.all().some((e) => e.textContent?.includes("Kept from your recovery contact")));
    assert.ok(await item("Let recovery contact open it"));
  } finally { delete globalThis.signedIn.account; }
});

test("a photo taken out of an album kept back is said to stay so, and is let in from the photo itself", async () => {
  let page = await open({ ...empty, name: "Trip", entries: [photo("1"), photo("2")] }, { album: "trip" });
  page.answers = { albumRemove: () => ({ ok: true, keptBack: true }) };
  labelled(page, "Select").onclick();
  const grid = page.root.all().find((e) => e.className.startsWith("ph-sq-grid"));
  grid.fire("click", { target: grid.querySelector(".ph-pick") });
  labelled(page, "Remove").onclick();
  await settled();
  assert.deepEqual(page.said, ["Removed. Still kept from your recovery contact"]);

  const look = async (on) => {
    page = start(empty);
    page.months = { "2023-11": [photo("1")] };
    page.answers = { keepBack: () => ({ on: page.asked.at(-1).on ?? on }) };
    page.root = viewer.render({ id: "1", month: "2023-11", view: "timeline" });
    await settled();
    return page.viewer.actions.find((a) => a.ariaLabel === "Let recovery contact open it");
  };
  assert.equal((await look(true)).hidden, true, "nobody is their contact");
  assert.ok(!page.asked.some((a) => a.do === "keepBack"));
  globalThis.signedIn.account = { contact: { state: "ready" } };
  try {
    assert.equal((await look(false)).hidden, true);
    const letIn = await look(true);
    assert.equal(letIn.hidden, false);
    letIn.onclick();
    await settled();
    assert.deepEqual(page.asked.filter((a) => a.do === "keepBack").at(-1), { do: "keepBack", id: "1", on: false });
    assert.equal(letIn.hidden, true);
  } finally { delete globalThis.signedIn.account; }
});

test("left while the photos picked for it are still being added", async () => {
  const page = await open(empty, { album: "new", fresh: true }, ["albumAdd"]);
  labelled(page, "Add photos").onclick();
  await settled();
  const days = page.root.querySelector(".ph-days");
  days.fire("click", { target: days.querySelector(".ph-pick") });
  labelled(page, "Add").onclick();
  photoAlbum.leave();
  assert.deepEqual(page.asked.filter((a) => a.do === "albumAdd").map((a) => a.ids), [["9"]]);
  assert.deepEqual(removed(page), []);
});

test("a title typed just before leaving is saved", async () => {
  const page = await open(empty, { album: "new", fresh: true });
  page.root.querySelector("c-inline-field").value = "Maine";
  photoAlbum.leave();
  assert.deepEqual(page.asked.filter((a) => a.do === "albumEdit"), [{ do: "albumEdit", album: "new", name: "Maine" }]);
  assert.deepEqual(removed(page), []);
});

test("sharing tells the device what went, and says when the own album stays", async () => {
  const page = await open({ ...empty, name: "Maine", entries: [photo("1"), photo("2")] }, { album: "a" });
  page.deletes = { kept: 1 };
  labelled(page, "Share").onclick();
  labelled(page, "Family").onclick();
  await settled();
  assert.deepEqual(removed(page), [{ do: "albumDelete", album: "a", shared: ["1", "2"] }]);
  assert.equal(page.said.length, 1);
  assert.deepEqual(page.went.at(-1), ["photoShared", { album: "theirs" }]);
});

test("a blur in one of them: nothing is shared, and nothing of one's own goes, before the person says so", async () => {
  const page = await open({ ...empty, name: "Maine", entries: [photo("1"), photo("2")] }, { album: "a" });
  page.answers = { sharedAdd: () => (page.asked.at(-1).whole ? { ok: true } : { blurred: 1 }) };
  const added = () => page.asked.filter((a) => a.do === "sharedAdd").map((a) => a.whole ?? false);
  labelled(page, "Share").onclick();
  labelled(page, "Family").onclick();
  await settled();
  assert.match(page.question.text, /blur/);
  page.question.onclose();
  await settled();
  assert.deepEqual([added(), removed(page)], [[false], []]);
  labelled(page, "Family").onclick();
  await settled();
  page.question.onyes();
  await settled();
  assert.deepEqual(added(), [false, false, true]);
  assert.deepEqual(removed(page), [{ do: "albumDelete", album: "a", shared: ["1", "2"] }]);
  assert.equal(page.asked.filter((a) => a.do === "sharedNew").length, 1, "one shared album, however often it was tried");
});

test("a photo opened from an album stays in it: the arrows and Back", async () => {
  const entries = [photo("1"), photo("2")];
  const page = await open({ ...empty, name: "Maine", entries }, { album: "a" });
  page.root.querySelectorAll(".ph-sq")[1].onclick();
  const [to, params] = page.went.at(-1);
  assert.equal(to, "photo");
  // the timeline's month holds another photo too
  page.months["2023-11"] = [photo("0"), ...entries];
  viewer.render(params);
  await settled();
  const shown = () => page.asked.filter((a) => a.do === "details").at(-1).id;
  assert.equal(shown(), "2");
  page.viewer.step(1);
  assert.equal(shown(), "2", "nothing after the album's last");
  page.viewer.step(-1);
  await settled();
  assert.equal(shown(), "1");
  page.viewer.step(-1);
  assert.equal(shown(), "1", "nothing before its first");
  page.viewer.actions.find((b) => b.ariaLabel === "Back").onclick();
  assert.deepEqual(page.went.at(-1), ["photoAlbum", { album: "a", at: 0 }]);
});

test("a download says how far it is, stops, and names what was not saved", async () => {
  const real = globalThis.setTimeout;
  // the page's wait between two looks passes at once
  globalThis.setTimeout = (f) => setImmediate(f);
  try {
    const page = await open({ ...empty, name: "Maine", entries: [photo("1"), photo("2")] }, { album: "a" });
    const states = [{ running: true, done: 1, total: 2, saved: 1, failed: [] }, { running: true, done: 1, total: 2, saved: 1, failed: [] }];
    page.answers = { download: () => ({ saved: true, count: 2 }), downloadState: () => states.shift() ?? page.last ?? { running: true, done: 1, total: 2, saved: 1, failed: [] } };
    const words = () => page.root.all().map((e) => e.textContent ?? "").join(" ");
    const more = page.root.all().find((e) => e.tag === "c-iconbutton" && e.label === "More");
    // the menu is read with the first screen that has one
    while (!more.items) await new Promise((ok) => setImmediate(ok));
    more.items().find((i) => i.label === "Download").onpick();
    await settled();
    assert.match(words(), /Saving 1 of 2/);
    labelled(page, "Stop").onclick();
    await settled();
    assert.ok(page.asked.some((a) => a.do === "downloadStop"));
    page.last = { running: false, stopped: false, done: 2, total: 2, saved: 1, failed: ["IMG 2.jpg"] };
    await settled();
    assert.match(words(), /Not saved: IMG 2\.jpg/);
    assert.doesNotMatch(words(), /Saving/);
  } finally {
    globalThis.setTimeout = real;
  }
});

test("picking for an album offers the family's library first, and not one that may only be viewed", async () => {
  const page = await open({ ...empty, name: "Maine", entries: [photo("1")] }, { album: "a" });
  page.spaces = [{ id: null, title: "me", sections: ["photos"] }, { id: "f", title: "ourfamily", sections: ["photos"] },
    { id: "w", title: "acme", sections: ["photos"] }, { id: "g", title: "studio", sections: ["git"] }];
  page.answers = { albums: () => [{ id: "a", name: "Maine" }], sharedList: () => [{ album: "lib", name: "ourfamily", family: true }, { album: "s", name: "Lake" }],
    sharedFamily: () => (page.asked.at(-1).org === "f" ? { album: "lib", view: null } : { album: "x", view: { canAdd: false } }) };
  chooseAlbum(["1"], () => {});
  await settled();
  const names = page.popped.body.all().filter((e) => e.tag === "c-button").map((e) => e.label);
  assert.deepEqual(names, ["New album", "ourfamily library", "Maine", "Lake"]);
});
