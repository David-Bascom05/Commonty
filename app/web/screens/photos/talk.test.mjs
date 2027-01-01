// Likes and comments, on stand-ins for the kit and the device.
//   node --test app/web/screens/photos/talk.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

const stands = {
  "kit/dom.js": `export const el = (...a) => globalThis.page.el(...a);`, "kit/button.js": ``, "kit/field.js": ``, "kit/iconbutton.js": ``,
  "kit/menu.js": `export const menuButton = (host, items) => { host.items = items; return host; };`,
  "web/app.js": `const p = () => globalThis.page; export const invoke = (c, a) => p().invoke(a.action); export const fail = (e) => p().failed.push(e);
    export const toast = (t) => p().said.push(t); export const when = () => "now";`,
};
register(`data:text/javascript,${encodeURIComponent(`
  const stands = ${JSON.stringify(stands)};
  export async function resolve(spec, context, next) {
    if (context.parentURL?.endsWith("/photos/talk.js")) {
      const whole = new URL(spec, context.parentURL).pathname;
      const key = Object.keys(stands).find((k) => whole.endsWith("/" + k));
      if (key) return { url: "data:text/javascript," + encodeURIComponent(stands[key]), shortCircuit: true };
    }
    return next(spec, context);
  }`)}`);

function el(tag, props = {}, ...children) {
  const e = { tag, children: [], dataset: {}, heard: {}, value: "", ...props, focus() {},
    append: (...c) => e.children.push(...c.filter(Boolean)), replaceChildren: (...c) => { e.children = c.filter(Boolean); },
    addEventListener: (n, f) => { e.heard[n] = f; }, all: () => e.children.flatMap((c) => [c, ...c.all()]), querySelector: (t) => e.all().find((c) => c.tag === t) ?? null };
  e.textContent = props.text ?? "";
  e.append(...children);
  return e;
}
globalThis.document = { activeElement: null };
const { talk, people } = await import("./talk.js");
const settled = async () => { for (let i = 0; i < 10; i++) await new Promise((ok) => setImmediate(ok)); };
const line = (id, more) => ({ id, by: "b", name: "Ben", text: `words ${id}`, at: 1, mine: false, remove: false, ...more });
async function open(state, answer) {
  const page = (globalThis.page = { el, failed: [], said: [], asked: [], state });
  page.invoke = async (a) => { page.asked.push(a); return a.do === "sharedTalkDo" && answer ? answer(a) : page.state; };
  page.talk = talk({ album: "a", on: "p" });
  await settled();
  page.find = (label) => page.talk.root.all().filter((e) => e.label === label);
  return page;
}
const all = { likes: ["Ann"], liked: false, say: true, lines: [line("1"), line("2", { mine: true, remove: true, waiting: true })] };

test("who likes it is said in few words", () => {
  assert.deepEqual([[], ["Ann"], ["Ann", "You"], ["a", "b", "c", "d"], ["a", "b", "c", "d", "You"]].map((n) => people(n)),
    ["", "Ann", "You and Ann", "a, b, c and d", "You, a, b and 2 others"]);
});

test("one's own can be changed and deleted, another's only removed by who may", async () => {
  const page = await open({ ...all, lines: [line("1"), line("2", { mine: true, remove: true }), line("3", { remove: true })] });
  assert.deepEqual(page.find("More").map((b) => b.items.map((i) => i.label)), [["Change", "Delete"], ["Remove"]]);
  page.find("More")[1].items[0].onpick();
  await settled();
  assert.deepEqual(page.asked.at(-1), { do: "sharedTalkDo", album: "a", on: "p", act: "out", id: "3", by: "b" });
});

test("what does not wait is not said to, and one that only looks writes nothing", async () => {
  const page = await open(all);
  const heads = page.talk.root.all().filter((e) => e.className === "ph-talk-head").map((e) => e.children[1].textContent);
  assert.deepEqual(heads, ["now", "now, not sent yet"]);
  const reader = await open({ ...all, say: false });
  assert.ok(reader.find("Like")[0].disabled);
  assert.ok(reader.talk.root.all().find((e) => e.className === "ph-talk-write").hidden);
});

test("words the device did not take stay in the field", async () => {
  const page = await open(all, () => { throw new Error("full"); });
  const field = page.talk.root.querySelector("c-field");
  field.value = " hello ";
  page.find("Send")[0].onclick();
  await settled();
  assert.equal(field.value, " hello ");
  assert.equal(page.failed.length, 1);
  page.invoke = async (a) => { page.asked.push(a); return all; };
  page.find("Send")[0].onclick();
  await settled();
  assert.deepEqual([page.asked.at(-1).text, field.value], ["hello", ""]);
});

test("a comment that comes while another is being changed leaves the field alone", async () => {
  const page = await open(all);
  page.find("More")[0].items[0].onpick();
  const words = page.talk.root.all().filter((e) => e.tag === "c-field")[0];
  words.value = "half typed";
  page.state = { ...all, lines: [...all.lines, line("3")] };
  await page.talk.read();
  assert.ok(page.talk.root.all().includes(words));
  assert.equal(words.value, "half typed");
});
