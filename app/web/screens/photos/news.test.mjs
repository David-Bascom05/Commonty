// What is new in a shared album, on stand-ins for the kit and the device.
//   node --test app/web/screens/photos/news.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

const stands = {
  "kit/dom.js": `export const el = (tag, props) => ({ ...props, heard: {}, addEventListener(n, f) { this.heard[n] = f; } });`, "kit/iconbutton.js": ``,
  "web/app.js": `export const invoke = (c, a) => globalThis.device(a.action); export const fail = (e) => globalThis.failed.push(e);`,
};
register(`data:text/javascript,${encodeURIComponent(`
  const stands = ${JSON.stringify(stands)};
  export async function resolve(spec, context, next) {
    if (context.parentURL?.endsWith("/photos/news.js")) {
      const whole = new URL(spec, context.parentURL).pathname;
      const key = Object.keys(stands).find((k) => whole.endsWith("/" + k));
      if (key) return { url: "data:text/javascript," + encodeURIComponent(stands[key]), shortCircuit: true };
    }
    return next(spec, context);
  }`)}`);
globalThis.failed = [];
globalThis.document = { hidden: false, heard: {}, addEventListener(n, f) { this.heard[n] = f; }, removeEventListener(n) { delete this.heard[n]; } };
const { visit, bell, card } = await import("./news.js");
const settled = async () => { for (let i = 0; i < 10; i++) await new Promise((ok) => setImmediate(ok)); };

// an album on a device: what is new in it until it was looked at
function album(photos, comments = []) {
  const a = { photos, comments, looked: [], first: false };
  globalThis.device = async (q) => {
    if (q.do === "sharedLooked") { a.looked.push(...q.marks); a.photos = a.photos.filter((p) => !q.marks.includes(`m${p}`)); a.comments = []; return null; }
    return { first: a.first, photos: a.photos, comments: a.comments, marks: [...a.photos.map((p) => `m${p}`), ...a.comments.map((c) => `c${c}`)] };
  };
  return a;
}

test("what was new stays marked for the visit, and the device hears it was seen", async () => {
  const a = album(["1", "2"], ["1"]);
  let drawn = 0;
  const v = visit("x", () => drawn++);
  await v.read();
  assert.deepEqual([[...v.now.photos], [...v.now.comments], a.looked, drawn], [["1", "2"], ["1"], ["m1", "m2", "c1"], 1]);
  // one more comes while it is open
  a.photos = ["3"];
  await v.read();
  assert.deepEqual([...v.now.photos], ["1", "2", "3"]);
  // nothing more is asked for nothing
  await v.read();
  assert.equal(drawn, 2);
  v.leave();
  assert.equal(document.heard.visibilitychange, undefined);
});

test("behind another window nothing is taken for seen", async () => {
  const a = album(["1"]);
  document.hidden = true;
  const v = visit("x", () => {});
  await v.read();
  assert.deepEqual(a.looked, []);
  document.hidden = false;
  await document.heard.visibilitychange();
  assert.deepEqual(a.looked, ["m1"]);
  v.leave();
});

test("left before the answer came: nothing is taken for seen", async () => {
  const a = album(["1"]);
  const v = visit("x", () => assert.fail("drawn after it was left"));
  const asked = v.read();
  v.leave();
  await asked;
  assert.deepEqual(a.looked, []);
});

test("a card says how much is new", () => {
  assert.equal(card(undefined), null);
  assert.equal(card({ first: false, photos: 0, comments: 0 }), null);
  assert.deepEqual(card({ first: true, photos: 9, comments: 0 }), { text: "New", label: "New album" });
  assert.deepEqual(card({ first: false, photos: 1, comments: 2 }), { text: "3 new", label: "1 new photo, 2 new comments" });
});

test("the bell goes back when the device refuses", async () => {
  globalThis.device = async (q) => { if (q.do === "sharedNewsSet") throw new Error("no"); return { on: true }; };
  const b = bell("x");
  await settled();
  assert.deepEqual([b.pressed, b.disabled], [true, false]);
  b.heard.click();
  assert.equal(b.pressed, false);
  await settled();
  assert.deepEqual([b.pressed, failed.length], [true, 1]);
});
