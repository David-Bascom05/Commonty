// The viewer's way through a view's photos (screens/photos/along.js): from
// month to month, to the ends of it, and out of it and back.
//   node --test tests/web/photos_along.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { along } from "../../app/web/screens/photos/along.js";

const MONTHS = { 202512: ["a", "b", "c", "d", "e"], 202511: ["f"], 202510: [], 202508: ["g", "h"], 202401: ["i", "j", "k", "l", "m", "n"] };
function view(at, { asked = [], months = MONTHS, ...more } = {}) {
  const month = Number(Object.keys(months).find((m) => months[m].includes(at)));
  const order = Object.keys(months).map(Number).sort((a, b) => b - a).map((m) => ({ month: m }));
  return along({ id: at }, { month, months: async () => order, read: async (m) => { asked.push(m); return months[m].map((id) => ({ id })); }, ...more });
}
const open = async (at, more) => { const l = view(at, more); await l.begin(); await l.more(); return l; };
// pressed until there is no more that way, as a held arrow key
async function walk(l, way) { const ids = [l.now.id]; while (l.step(way)) { ids.push(l.now.id); await l.more(); } return ids.join(""); }

test("next and previous go through the whole library, and stop only at its ends", async () => {
  const l = await open("e");
  assert.equal(await walk(l, 1), "efghijklmn");
  assert.equal(await walk(l, -1), "nmlkjihgfedcba");
});

test("a month is read while a few are left on its side, and none before that", async () => {
  const asked = [], l = await open("i", { asked });
  assert.deepEqual(asked, [202401, 202508, 202510, 202511], "until three are before it");
  l.step(1);
  await l.more();
  assert.equal(asked.length, 4);
  while (l.step(-1)) await l.more();
  assert.equal(asked.length, 5);
});

test("the photo opened stays the one shown while those beside it are read", async () => {
  const l = view("g");
  assert.equal(l.now.id, "g");
  assert.equal(l.step(1) || l.step(-1), false);
  await l.begin();
  assert.equal(l.now.id, "g");
  await l.more();
  assert.deepEqual([l.beside(-1).id, l.beside(1).id], ["f", "h"]);
});

test("one that is in no month of the view stays, alone", async () => {
  const l = along({ id: "z" }, { month: 202512, months: async () => [{ month: 202512 }], read: async () => [{ id: "a" }] });
  await l.begin();
  assert.equal(l.now.id, "z");
  assert.equal(l.step(1) || l.step(-1), false);
  assert.equal(l.place(), null);
});

test("an album's photos are its own, from end to end", async () => {
  const l = along({ id: "b" }, { whole: async () => [{ id: "a" }, { id: "b" }, { id: "c" }], read: () => assert.fail("no month is read") });
  await l.begin();
  await l.more();
  assert.equal(await walk(l, 1), "bc");
  assert.equal(await walk(l, -1), "cba");
});

test("one taken out gives way to the next, the last to the one before, and comes back where it was", async () => {
  const l = await open("e"), e = l.now, put = l.take(e);
  assert.equal(l.now.id, "f");
  assert.equal(l.beside(-1).id, "d");
  l.step(1);
  put();
  assert.equal(l.now.id, "e");
  assert.equal(l.beside(1).id, "f");
  await walk(l, 1);
  const back = l.take(l.now);
  assert.equal(l.now.id, "m");
  back();
  assert.deepEqual([l.beside(-1).id, l.now.id, l.beside(1)], ["m", "n", undefined]);
  const one = await open("a", { months: { 202512: ["a"] } }), only = one.take(one.now);
  assert.equal(one.now, undefined);
  only();
  assert.equal(one.now.id, "a");
});

test("read again for another device's change, it stays where it is", async () => {
  const months = { ...MONTHS, 202512: [...MONTHS[202512]] }, l = await open("c", { months });
  months[202512] = ["new", "a", "c", "e"];
  await l.begin();
  assert.deepEqual([l.beside(-1).id, l.now.id, l.beside(1).id], ["a", "c", "e"]);
  months[202512] = ["a", "e"]; // taken away there, and looked at here
  await l.begin();
  assert.equal(l.now.id, "c");
  assert.equal(l.beside(1).id, "e");
});

test("a month that could not be read is asked for again by the next step", async () => {
  let fails = true;
  const l = along({ id: "b" }, { month: 2, months: async () => [{ month: 2 }, { month: 1 }], read: async (m) => { if (m === 1 && fails) throw new Error("away"); return m === 2 ? [{ id: "a" }, { id: "b" }] : [{ id: "c" }]; } });
  await l.begin();
  await assert.rejects(l.more(), /away/);
  fails = false;
  await l.more();
  assert.equal(l.beside(1).id, "c");
});

test("where it stands in its month is said for the grid", async () => {
  const l = await open("h");
  assert.deepEqual(l.place(), { month: 202508, index: 1 });
  l.step(1);
  assert.deepEqual(l.place(), { month: 202401, index: 0 });
});
