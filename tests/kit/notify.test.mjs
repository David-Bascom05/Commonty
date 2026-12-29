// The switches of an app's notifications (app/web/shared/notify), and the
// page's own rules for them in app.js: node --test tests/kit/notify.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "./page.mjs";

const { noteSwitches } = await import("../../app/web/shared/notify/switches.js");
const KINDS = [["assigned", "Assigned to you"], ["due", "Due today"]];
const made = (settings, set) => {
  const box = noteSwitches({ app: "projects", kinds: KINDS, settings, set });
  document.body.append(box);
  // as they stand: what each says, whether it is on, whether it rests
  const toggles = () => box.querySelectorAll("c-row").map((r) => r.end);
  const now = () => toggles().map((t) => [t.label, t.checked, t.disabled]);
  const turn = (i, to) => toggles()[i].dispatchEvent(new CustomEvent("change", { detail: to }));
  return { now, turn };
};

test("each is on until turned off, and says which it is to the settings", async () => {
  const stored = [];
  const s = made({ notes: { "projects:due": false } }, async (...a) => stored.push(a));
  assert.deepEqual(s.now(), [["Notifications on this device", true, false], ["Assigned to you", true, false], ["Due today", false, false]]);
  s.turn(1, false);
  assert.deepEqual(stored, [["notes", { "projects:assigned": false }]]);
});

test("the app's own off, its kinds rest and keep what they were", () => {
  const s = made({ notes: { "projects:due": false } }, async () => { /* stored */ });
  s.turn(0, false);
  assert.deepEqual(s.now().map((x) => x.slice(1)), [[false, false], [true, true], [false, true]]);
  s.turn(0, true);
  assert.deepEqual(s.now().map((x) => x.slice(1)), [[true, false], [true, false], [false, false]]);
});

test("one that could not be stored goes back", async () => {
  const s = made({}, async () => { throw new Error("disk full"); });
  s.turn(0, false);
  await new Promise((r) => setTimeout(r));
  assert.equal(s.now()[0][1], true);
});

// app.js
const text = readFileSync(new URL("../../app/web/app.js", import.meta.url), "utf8");
const part = text.slice(text.indexOf('let on = "";\nfunction nowOn'), text.indexOf('window.addEventListener("commonty-note"'));
const page = (status, answer) => {
  const asked = [], went = [];
  const invoke = async (_, { action }) => { asked.push(action.app ?? action.do); return action.do === "pressed" ? answer() : null; };
  const p = new Function("status", "invoke", "go", "screens", `${part}; return { nowOn, openNote };`)(status, invoke, (...a) => went.push(a), { projects: {} });
  return { ...p, asked, went };
};

test("the device is told once which app is looked at, and never while locked", () => {
  const status = { unlocked: false };
  const p = page(status);
  p.nowOn("projects");
  assert.deepEqual(p.asked, []);
  status.unlocked = true;
  p.nowOn("projects"); p.nowOn("projects"); p.nowOn("");
  assert.deepEqual(p.asked, ["projects", ""]);
});

test("a press opens its place, an app that is not there opens nothing", async () => {
  let n = { app: "projects", place: { place: { kind: "issue", id: "i1" } } };
  const p = page({ unlocked: true }, () => n);
  await p.openNote();
  assert.deepEqual(p.went, [["projects", { place: { kind: "issue", id: "i1" } }]]);
  n = { app: "gone", place: null }; await p.openNote();
  n = null; await p.openNote();
  assert.equal(p.went.length, 1);
});

// mails' notices, one after the other (app.js, openedByNote)
const mails = text.slice(text.indexOf("let noting = false"), text.lastIndexOf("refresh().then(agentChanged)"));
const phone = (status, notes, mail) => {
  const window = new EventTarget(), done = [];
  const invoke = async (_, { done: d }) => {
    if (!status.unlocked) throw new Error("locked");
    if (d) { done.push(d.id); notes.splice(notes.findIndex((n) => n.id === d.id), 1); }
    return notes[0] ?? null;
  };
  const go = (_, p) => mail(p, window);
  return { window, done, ...new Function("status", "invoke", "go", "window", `${mails}; return { openedByNote };`)(status, invoke, go, window) };
};
const wait = () => new Promise((r) => setTimeout(r, 5));

test("two notices pressed before the page asks are both done, and one pressed meanwhile", async () => {
  const notes = [{ id: "a", act: "archive" }, { id: "b", act: "archive" }], did = [];
  const p = phone({ unlocked: true }, notes, async (m) => {
    did.push(m.open);
    await wait();
    if (m.open === "b") { notes.push({ id: "c", act: "open" }); p.openedByNote(); }
    m.did();
  });
  p.openedByNote();
  await p.openedByNote();
  for (let i = 0; i < 20 && notes.length; i++) await wait();
  assert.deepEqual([did, p.done, notes], [["a", "b", "c"], ["a", "b", "c"], []]);
});

test("a notice handed over just before a lock comes again after it", async () => {
  const status = { unlocked: true }, notes = [{ id: "a", act: "reply" }], did = [];
  let locks = true;
  const p = phone(status, notes, async (m, w) => {
    did.push(m.open);
    if (!locks) { m.did(); return; }
    locks = false;
    status.unlocked = false;
    w.dispatchEvent(new Event("commonty-locked"));
  });
  await p.openedByNote();
  assert.deepEqual([did, notes.length, p.done], [["a"], 1, []]);
  await p.openedByNote();
  assert.equal(did.length, 1, "asked while locked");
  status.unlocked = true;
  await p.openedByNote();
  assert.deepEqual([did, notes, p.done], [["a", "a"], [], ["a"]]);
});
