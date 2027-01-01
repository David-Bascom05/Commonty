// A shared album's photo in the viewer, on stand-ins for the viewer, the kit
// and the device.
//   node --test app/web/screens/photos/sharedphoto.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

const stands = {
  "kit/dom.js": `export const el = (...a) => globalThis.page.el(...a);`,
  "web/app.js": `const p = () => globalThis.page; export const invoke = (c, a) => p().invoke(a.action); export const fail = (e) => p().failed.push(e);
    export const go = (...a) => p().went.push(a); export const toast = (t) => p().said.push(t); export const when = () => "now"; export const size = (n) => n + " B";`,
  "photo/viewer.js": `export const viewer = (o) => globalThis.page.viewer(o);`,
  "photo/parts.js": `export const iconButton = (label, name, onclick) => globalThis.page.el("button", { label, onclick });`,
  "photos/viewer.js": `export const playIn = (stage, url) => { globalThis.page.played.push(url); return () => globalThis.page.played.push("stopped"); };`,
  "photos/talk.js": `export const talk = (o) => { const t = { ...o, root: globalThis.page.el("talk"), read() {}, press: () => globalThis.page.pressed.push(o.on) }; globalThis.page.talks.push(t); return t; };`,
  "photos/photos.js": `const p = () => globalThis.page; export const ready = async () => {}; export const decoded = async (url) => p().el("img", { url }); export const readyVideos = () => {};
    export const sharedUrl = (a, k, id) => a + "/" + k + "/" + id; export const sharedViews = { get: () => p().view, set: (_, v) => { p().view = v; } };`,
};
register(`data:text/javascript,${encodeURIComponent(`
  const stands = ${JSON.stringify(stands)};
  export async function resolve(spec, context, next) {
    if (context.parentURL?.endsWith("/photos/sharedphoto.js")) {
      const whole = new URL(spec, context.parentURL).pathname;
      const key = Object.keys(stands).find((k) => whole.endsWith("/" + k));
      if (key) return { url: "data:text/javascript," + encodeURIComponent(stands[key]), shortCircuit: true };
    }
    return next(spec, context);
  }`)}`);

function el(tag, props = {}, ...children) {
  const e = { tag, children: [], ...props, isConnected: true, classList: { toggle() {} }, querySelector: () => null, contains: () => true,
    replaceChildren: (...c) => { e.children = c.filter(Boolean); }, all: () => e.children.flatMap((c) => [c, ...c.all()]) };
  e.textContent = props.text ?? "";
  e.replaceChildren(...children);
  return e;
}
globalThis.document = { addEventListener() {}, removeEventListener() {} };
globalThis.IntersectionObserver = class { constructor(f) { globalThis.page.look = () => f([{ isIntersecting: true }]); } observe() {} disconnect() {} };
const { sharedPhoto } = await import("./sharedphoto.js");
const settled = async () => { for (let i = 0; i < 10; i++) await new Promise((ok) => setImmediate(ok)); };
const entry = (id, by, more) => ({ id, by, taken: 1, width: 40, height: 30, media: 0, ...more });
async function open(id, answers = {}) {
  const page = (globalThis.page = { el, asked: [], failed: [], said: [], went: [], played: [], pressed: [], talks: [], shown: [], left: 0 });
  page.view = { entries: [entry("1", "Ann"), entry("2", "You"), entry("3", "Ben", { media: 1 }), entry("4", "Ann")] };
  page.invoke = async (a) => { page.asked.push(a); return answers[a.do] ?? (a.do === "sharedOpen" ? page.view : { ok: true }); };
  page.viewer = (o) => { page.eye = o; const part = () => el("div"); return { root: part(), stage: part(), info: (page.info = part()), ends: (b, a) => { page.ends = [Boolean(b), Boolean(a)]; }, fit() {}, empty() { page.shown.push("none"); }, show: (i, _, size) => { assert.deepEqual(size, { w: 40, h: 30 }); page.shown.push(i); }, leave() {} }; };
  page.visit = { read() {}, leave: () => { page.left++; } };
  sharedPhoto.render({ album: "a", id, from: ["photoShared", { album: "a" }], visit: page.visit });
  await settled();
  page.does = (label) => page.eye.actions.find((x) => x.label === label);
  page.words = () => page.info.all().map((e) => e.textContent).filter(Boolean);
  return page;
}

test("the arrows go through the whole album, photos and videos, each with its own talk", async () => {
  const page = await open("1");
  assert.deepEqual(page.ends, [false, true]);
  for (let i = 0; i < 5; i++) { page.eye.step(1); await settled(); }
  assert.deepEqual([page.shown, page.played, page.ends], [["1", "2", "none", "4"], ["a/m/3", "stopped"], [true, false]]);
  assert.deepEqual(page.talks.map((t) => t.on), ["1", "2", "3", "4"]);
  page.does("Like").onclick();
  assert.deepEqual(page.pressed, ["4"]);
});

test("who added it is shown, and what its camera says once the details are looked at", async () => {
  const page = await open("1", { sharedDetails: { camera: "Z 6", bytes: 9, shot: { aperture: 2 } } });
  assert.ok(page.eye.actions[1].textContent.startsWith("Ann"));
  assert.ok(page.words().includes("Ann"));
  assert.ok(!page.asked.some((a) => a.do === "sharedDetails"), "the original is not read before");
  page.look();
  await settled();
  for (const w of ["Z 6", "f/2", "40 x 30, 9 B"]) assert.ok(page.words().includes(w), `${w} in ${page.words()}`);
});

test("another's photo can be saved to one's own, and one in Trash is said to be there", async () => {
  const page = await open("1", { sharedSave: { id: "x", trashed: true } });
  assert.equal(page.does("Save to my Photos").hidden, false);
  await page.does("Save to my Photos").onclick();
  assert.deepEqual([page.asked.at(-1), page.said], [{ do: "sharedSave", album: "a", id: "1" }, ["It is in your Trash"]]);
  page.eye.step(1);
  assert.equal(page.does("Save to my Photos").hidden, true, "one's own");
});

test("back in the album the visit goes on, and it ends when the person goes elsewhere", async () => {
  const page = await open("2");
  page.does("Back").onclick();
  sharedPhoto.leave();
  assert.deepEqual([page.went, page.left], [[["photoShared", { album: "a", at: "2", visit: page.visit }]], 0]);
  const other = await open("2");
  sharedPhoto.leave();
  assert.equal(other.left, 1);
});

test("another device's change moves the ways on, and one taken out meanwhile stays on the screen", async () => {
  const page = await open("2");
  page.view = { entries: [entry("0", "Ben"), ...page.view.entries.slice(0, 2)] };
  sharedPhoto.changed(["photos"]);
  await settled();
  assert.deepEqual([page.ends, page.shown], [[true, false], ["2"]]);
  page.view = { entries: [entry("0", "Ben")] };
  sharedPhoto.changed(["photos"]);
  await settled();
  assert.deepEqual([page.shown, page.went], [["2"], []]);
});
