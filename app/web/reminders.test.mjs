import assert from "node:assert/strict";
import test from "node:test";
import { cameDue, reminders } from "./reminders.js";

const at = (h, m = 0) => new Date(2026, 11, 28, h, m).getTime();
const one = (date, text = "Call Ann") => ({ page: "p", title: "Home", block: "b", text, date });
function app(first = at(8)) {
  const kept = new Map(), said = [], me = { now: first, all: [], shut: false, asked: 0, said };
  const store = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v) };
  me.start = () => { me.r = reminders({ ask: async () => { me.asked++; return me.shut ? { reminders: [], shut: true } : { reminders: me.all }; }, say: (r) => said.push(r.text), clock: () => me.now, store }); };
  me.start();
  return me;
}

test("one is said when its time comes, once", async () => {
  const a = app();
  a.all = [one("2026-12-28T10:00/60")];
  await a.r.look();
  a.now = at(8, 59); await a.r.look();
  assert.deepEqual(a.said, []);
  a.now = at(9); await a.r.look(); await a.r.look();
  a.start(); await a.r.look();
  assert.deepEqual(a.said, ["Call Ann"]);
});

test("one that came due behind the lock is said afterwards, one long gone is not", async () => {
  const a = app();
  await a.r.look();
  a.shut = true; a.start();
  a.all = [one("2026-12-28T10:00/0")];
  a.now = at(11); await a.r.look();
  assert.deepEqual(a.said, []);
  a.shut = false; await a.r.look();
  assert.deepEqual(a.said, ["Call Ann"]);
  assert.deepEqual(cameDue([one("2026-12-01/0")], at(8) - 40 * 86400_000, at(8)), []);
});

test("the first time on a device nothing old is said", async () => {
  const a = app();
  a.all = [one("2026-12-27/0")];
  await a.r.look();
  assert.deepEqual(a.said, []);
});

test("one whose date was changed meanwhile is not said, and one written since is", async () => {
  const a = app();
  a.all = [one("2026-12-28T09:00/0")];
  await a.r.look();
  a.all = [one("2026-12-29T09:00/0")];
  a.now = at(9); await a.r.look();
  assert.deepEqual(a.said, []);
  a.all = [one("2026-12-28T09:30/0", "Milk")]; a.r.changed();
  a.now = at(9, 30); await a.r.look();
  assert.deepEqual(a.said, ["Milk"]);
});

test("it asks again only after a change", async () => {
  const a = app();
  for (let i = 0; i < 5; i++) { a.now += 15_000; await a.r.look(); }
  assert.equal(a.asked, 1);
});
