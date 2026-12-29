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
  assert.deepEqual(find("Stop").map((b) => b.says), ["Stop watching DCIM", "Stop watching Camera"]);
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

test("an app that asks for it names those that did not come in, each with why", async () => {
  const b = { folders: [], last: 5, lastSent: 0, running: false, failed: ["tax.pdf: Permission denied"] };
  for (const which of [false, true]) {
    const w = watched({ title: "Folders", when: String, fail: assert.fail, stopping: String, which, ask: async () => b });
    await w.start();
    assert.deepEqual(all(w.section).filter((e) => e.title === "tax.pdf").map((e) => e.meta), which ? ["Permission denied"] : []);
  }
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

// a look asked before Stop and answered after it still has the folder
test("a stopped folder does not come back with an older answer", async () => {
  const waits = [], line = { folders: [{ at: 0, name: "Scans" }], last: 5, lastSent: 0, running: false, failed: [] }, none = { ...line, folders: [] };
  let real = line;
  const w = watched({ title: "Folders", when: String, fail: assert.fail, stopping: (n) => `Stop ${n}`, ask: (what) => new Promise((d) => waits.push([what, d])) });
  const drawn = () => all(w.section).some((e) => e.title === "Scans"), settle = () => new Promise((d) => setImmediate(d));
  w.start(); waits.shift()[1](line); await settle();
  assert.ok(drawn());
  w.start(); // a look under way
  all(w.section).find((e) => e.says === "Stop Scans").onclick();
  const [look, stop] = waits.splice(0);
  assert.deepEqual([look[0], stop[0]], ["view", "remove"]);
  real = none; stop[1](none); await settle();
  look[1](line); await settle();
  while (waits.length) { const [what, d] = waits.shift(); assert.equal(what, "view"); d(real); await settle(); }
  assert.ok(!drawn(), "it is drawn again");
});

// a look that ends draws the settings afresh, maybe just as Stop is pressed:
// the page drawn then hears of it, whichever answer comes first
test("a folder stopped on the page before does not stay on the one drawn after", async () => {
  const line = { folders: [{ at: 0, name: "Scans" }], last: 5, lastSent: 0, running: false, failed: [] }, none = { ...line, folders: [] };
  const settle = () => new Promise((d) => setImmediate(d));
  for (const order of ["drawn, then stopped", "stopped, then drawn"]) {
    for (const first of ["view", "remove"]) {
      const waits = [];
      let real = line;
      const page = () => watched({ title: "Folders", when: String, fail: assert.fail, stopping: (n) => `Stop ${n}`, ask: (what) => new Promise((d) => waits.push([what, d])) });
      const answer = async (which, b) => { const i = waits.findIndex(([what]) => what === which); waits.splice(i, 1)[0][1](b); await settle(); };
      const before = page(), after = page();
      before.start(); await answer("view", line);
      const stop = () => all(before.section).find((e) => e.says === "Stop Scans").onclick(), draw = () => { before.leave(); after.start(); };
      for (const f of order.startsWith("drawn") ? [draw, stop] : [stop, draw]) f();
      // the look was read before the folder was gone
      for (const which of first === "view" ? ["view", "remove"] : ["remove", "view"]) { if (which === "remove") real = none; await answer(which, which === "remove" ? none : line); }
      for (let i = 0; waits.length && i < 20; i++) await answer(waits[0][0], real);
      assert.ok(!waits.length, "it asks on and on");
      assert.ok(!all(after.section).some((e) => e.title === "Scans"), `it is still there: ${order}, ${first} answered first`);
      after.leave();
    }
  }
});
