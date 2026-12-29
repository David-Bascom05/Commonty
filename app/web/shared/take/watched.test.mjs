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
const button = (text, onclick, { primary, ariaLabel }) => ({ text, onclick, primary, ariaLabel });
const all = (e) => [e, ...(e.children ?? []).flatMap(all)];
const settled = () => new Promise((ok) => setImmediate(ok));

test("the folders, each stopped by its place, and what the last look found", async () => {
  const asked = [];
  const none = { folders: [], last: 0, lastSent: 0, running: false, done: 0, total: 0, failed: [] };
  let now = { ...none, folders: [{ at: 0, name: "DCIM" }, { at: 1, name: "Camera" }], last: 5, lastSent: 1200, failed: ["x"] };
  const w = watched({ look: "mu", button, when: (t) => `at ${t}`, fail: assert.fail, stopping: (n) => `Stop watching ${n}`,
    ask: async (what, more) => { asked.push([what, more]); return what === "now" ? { ok: true } : now; } });
  const find = (text) => w.parts.flatMap(all).filter((e) => e.text === text);
  await w.start();
  assert.deepEqual(find("Stop").map((b) => b.ariaLabel), ["Stop watching DCIM", "Stop watching Camera"]);
  assert.equal(find(`Last looked at 5, ${(1200).toLocaleString()} new, 1 not sent`).length, 1);
  assert.ok(w.parts.flatMap(all).every((e) => !e.className || e.className.split(" ")[0].startsWith("mu-")), "another app's looks");
  now = none;
  find("Stop")[1].onclick();
  await settled();
  assert.deepEqual(asked.at(-1), ["remove", { at: 1 }]);
  assert.equal(find("No folders yet").length, 1);
  // a pass begun answers nothing of the folders: they are asked for
  find("Back up now")[0].onclick();
  await settled();
  assert.deepEqual(asked.slice(-2).map((a) => a[0]), ["now", "view"]);
});

test("an app that asks for it names those that did not come in", async () => {
  const b = { folders: [], last: 5, lastSent: 0, running: false, failed: ["tax.pdf: Permission denied"] };
  for (const which of [false, true]) {
    const w = watched({ look: "fs", button, when: String, fail: assert.fail, stopping: String, which, ask: async () => b });
    await w.start();
    assert.equal(w.parts.flatMap(all).filter((e) => e.text === b.failed[0]).length, which ? 1 : 0);
  }
});

test("a pass under way is looked at again, and no more once the page is left", async () => {
  const real = [globalThis.setTimeout, globalThis.clearTimeout];
  let waits = null, asked = 0;
  globalThis.setTimeout = (f) => { waits = f; return 1; };
  globalThis.clearTimeout = () => { waits = null; };
  try {
    const w = watched({ look: "ph", button, when: String, fail: assert.fail, stopping: String,
      ask: async () => { asked++; return { folders: [], running: true, done: 3, total: 9, failed: [] }; } });
    await w.start();
    assert.equal(w.parts[1].text, "Backing up: 3 of 9");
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

// a look asked before Stop and answered after it still has the folder
test("a stopped folder does not come back with an older answer", async () => {
  const waits = [], line = { folders: [{ at: 0, name: "Scans" }], last: 5, lastSent: 0, running: false, failed: [] }, none = { ...line, folders: [] };
  let real = line;
  const w = watched({ look: "fs", button, when: String, fail: assert.fail, stopping: (n) => `Stop ${n}`, ask: (what) => new Promise((d) => waits.push([what, d])) });
  const drawn = () => w.parts.flatMap(all).some((e) => e.text === "Scans"), settle = () => new Promise((d) => setImmediate(d));
  w.start(); waits.shift()[1](line); await settle();
  assert.ok(drawn());
  w.start(); // a look under way
  w.parts.flatMap(all).find((e) => e.ariaLabel === "Stop Scans").onclick();
  const [look, stop] = waits.splice(0);
  assert.deepEqual([look[0], stop[0]], ["view", "remove"]);
  real = none; stop[1](none); await settle();
  look[1](line); await settle();
  while (waits.length) { const [what, d] = waits.shift(); assert.equal(what, "view"); d(real); await settle(); }
  assert.ok(!drawn(), "it is drawn again");
});
