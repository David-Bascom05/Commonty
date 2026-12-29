// The watched folders' part on a stand-in for the kit's elements
import { test } from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";

register(`data:text/javascript,${encodeURIComponent(`
  export async function resolve(spec, context, next) {
    if (spec.endsWith("/kit/dom.js")) return { url: "data:text/javascript,export const el = (...a) => globalThis.el(...a);", shortCircuit: true };
    return next(spec, context);
  }`)}`);
globalThis.el = (tag, props = {}, ...children) => {
  const e = { tag, ...props, children, replaceChildren(...c) { e.children = c; }, set textContent(t) { e.text = t; } };
  return e;
};
const { watched } = await import("./watched.js");
const all = (e) => [e, ...(e.end ? all(e.end) : []), ...(e.children ?? []).flatMap(all)];
const settled = () => new Promise((ok) => setImmediate(ok));

test("the folders, each stopped by its place, and what the last look found", async () => {
  const asked = [];
  const none = { folders: [], last: 0, lastSent: 0, running: false, done: 0, total: 0, failed: [] };
  let now = { ...none, folders: [{ at: 0, name: "DCIM" }, { at: 1, name: "Camera" }], last: 5, lastSent: 1200, failed: ["x"] };
  const w = watched({ title: "Folders", when: (t) => `at ${t}`, fail: assert.fail, stopping: (n) => `Stop watching ${n}`,
    ask: async (what, more) => { asked.push([what, more]); return what === "now" ? { ok: true } : now; } });
  const find = (text) => all(w.section).filter((e) => [e.label, e.title, e.meta].includes(text));
  await w.start();
  assert.deepEqual(find("Stop").map((b) => b.title), ["Stop watching DCIM", "Stop watching Camera"]);
  assert.equal(find(`Last looked at 5, ${(1200).toLocaleString()} new, 1 not sent`).length, 1);
  assert.deepEqual(all(w.section).filter((e) => e.tag === "c-row").map((e) => e.title), ["DCIM", "Camera", "Back up now"], "rows of the kit's, the pass last");
  now = none;
  find("Stop")[1].onclick();
  await settled();
  assert.deepEqual(asked.at(-1), ["remove", { at: 1 }]);
  assert.equal(find("No folders yet").length, 1);
  // a pass begun answers nothing of the folders: they are asked for
  find("Back up")[0].onclick();
  await settled();
  assert.deepEqual(asked.slice(-2).map((a) => a[0]), ["now", "view"]);
});

test("a pass under way is looked at again, and no more once the page is left", async () => {
  const real = [globalThis.setTimeout, globalThis.clearTimeout];
  let waits = null, asked = 0;
  globalThis.setTimeout = (f) => { waits = f; return 1; };
  globalThis.clearTimeout = () => { waits = null; };
  try {
    const w = watched({ title: "Folders", when: String, fail: assert.fail, stopping: String,
      ask: async () => { asked++; return { folders: [], running: true, done: 3, total: 9, failed: [] }; } });
    await w.start();
    assert.equal(all(w.section).find((e) => e.title === "Back up now").meta, "Backing up: 3 of 9");
    waits();
    await settled();
    assert.equal(asked, 2);
    // left while an answer is on its way
    waits();
    w.leave();
    await settled();
    assert.equal(waits, null);
  } finally { [globalThis.setTimeout, globalThis.clearTimeout] = real; }
});
