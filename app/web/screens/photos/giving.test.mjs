// What goes into the family library by itself, on stand-ins for the kit and
// the device.
//   node --test app/web/screens/photos/giving.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

const stands = {
  "kit/dom.js": `export const el = (...a) => globalThis.el(...a);`, "kit/button.js": ``, "kit/choice.js": ``, "kit/field.js": ``, "kit/toggle.js": ``,
  "kit/popup.js": `export const popup = (o) => { globalThis.page.box = o; return { close: () => { globalThis.page.closed = true; } }; };`,
  "web/app.js": `const p = () => globalThis.page; export const invoke = (c, a) => p().invoke(a.action); export const fail = (e) => p().failed.push(e); export const toast = (t) => p().said.push(t); export const when = () => "the day";`,
};
register(`data:text/javascript,${encodeURIComponent(`
  const stands = ${JSON.stringify(stands)};
  export async function resolve(spec, context, next) {
    if (context.parentURL?.endsWith("/photos/giving.js")) {
      const whole = new URL(spec, context.parentURL).pathname;
      const key = Object.keys(stands).find((k) => whole.endsWith("/" + k));
      if (key) return { url: "data:text/javascript," + encodeURIComponent(stands[key]), shortCircuit: true };
    }
    return next(spec, context);
  }`)}`);
globalThis.el = (tag, props = {}, ...children) => {
  const e = { tag, heard: {}, ...props, children: children.flat().filter(Boolean), addEventListener: (n, f) => { e.heard[n] = f; }, all: () => e.children.flatMap((c) => [c, ...c.all()]) };
  e.textContent = props.text ?? "";
  return e;
};
const { giving, words, many } = await import("./giving.js");
const settled = async () => { for (let i = 0; i < 10; i++) await new Promise((ok) => setImmediate(ok)); };
async function open(now, would = () => ({ count: 2, blurred: 1 })) {
  const page = (globalThis.page = { asked: [], failed: [], said: [], told: [] });
  page.invoke = async (a) => { page.asked.push(a); return { albums: [{ id: "k", name: "Kids", count: 4 }], sharedGiving: now, sharedGivingSet: { ...now, ...a } }[a.do] ?? would(a); };
  await giving("f", (g) => page.told.push(g));
  await settled();
  page.part = (test) => [page.box.body, page.box.foot].flatMap((r) => r.all()).find(test);
  page.button = (label) => page.part((e) => e.tag === "c-button" && e.label === label);
  return page;
}
const none = { on: false, since: null, albums: [] };

test("nothing is chosen for a person, and how many go in is said before they can say yes", async () => {
  let answer;
  const page = await open(none, () => new Promise((ok) => { answer = ok; }));
  assert.ok(!page.asked.some((a) => a.do === "sharedGivingSet"));
  assert.equal(page.button("Turn on").disabled, true);
  answer({ count: 2, blurred: 1 });
  await settled();
  assert.equal(page.button("Turn on").disabled, false);
  assert.ok(page.part((e) => e.textContent === "2 photos go in now. 1 with a blur stays out. Hidden photos never go in."));
  await page.button("Turn on").onclick();
  const set = page.asked.at(-1);
  assert.deepEqual([set.do, set.on, set.since === Math.floor(new Date().setHours(0, 0, 0, 0) / 1000), page.closed], ["sharedGivingSet", true, true, true]);
});

test("an older answer never stands for what is picked now", async () => {
  const answers = [];
  const page = await open(none, () => new Promise((ok) => answers.push(ok)));
  page.part((e) => e.tag === "c-choice").onchange({ detail: "albums" });
  answers[0]({ count: 9, blurred: 0 });
  await settled();
  assert.equal(page.button("Turn on").disabled, true, "no album is picked");
  page.part((e) => e.tag === "c-toggle").onchange({ detail: true });
  answers[1]({ count: 4, blurred: 0 });
  await settled();
  await page.button("Turn on").onclick();
  assert.deepEqual(page.asked.at(-1), { do: "sharedGivingSet", album: "f", on: true, albums: ["k"] });
});

test("turned off with one press", async () => {
  const page = await open({ on: true, since: 5, albums: [] });
  await page.button("Turn off").onclick();
  assert.deepEqual([page.asked.at(-1), page.told.length], [{ do: "sharedGivingSet", album: "f", on: false }, 1]);
});

test("what is chosen is said in few words", () => {
  assert.deepEqual([none, { on: true, since: 5, albums: [] }, { on: true, since: null, albums: ["a"] }].map(words),
    ["New photos don't go in by themselves", "Yours go in by themselves from the day", "Yours go in by themselves from 1 album"]);
  assert.equal(many({ count: 0, blurred: 0 }), "No photo goes in now. Hidden photos never go in.");
});
