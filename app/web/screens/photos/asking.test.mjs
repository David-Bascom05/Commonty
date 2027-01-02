import test from "node:test";
import assert from "node:assert/strict";
import { asking } from "./asking.js";

// a page open for `ms`, the device answering at once (`none`: after the second
// it waits for the first photos): when it asked, and what it said each time
function page(ms, answer) {
  const ask = asking(), asked = [], said = [];
  for (let t = 0; t <= ms;) {
    const o = answer(t);
    asked.push(t);
    const wait = ask.next(o);
    said.push(ask.loading(o) ? "loading" : o.summary.length ? "photos" : "empty");
    if (!wait) break;
    t += wait + (o.none ? 1000 : 0);
  }
  return { asked, said };
}
const months = (n) => [{ month: 202501, count: n }];

test("an empty Trash while one photo can't be read: few asks, and it says it is empty", () => {
  const { asked, said } = page(10_000, () => ({ reading: true, left: 1, summary: [] }));
  assert.ok(asked.length <= 4, `${asked.length} asks in 10 s`);
  assert.equal(said[0], "loading");
  assert.equal(said.at(-1), "empty");
  const hour = page(3_600_000, () => ({ reading: true, left: 1, summary: [] }));
  assert.ok(hour.asked.length <= 70, `${hour.asked.length} asks in an hour`);
});

test("a reading that pauses: an empty view says so at once", () => {
  assert.deepEqual(page(0, () => ({ reading: true, rests: true, left: 1, summary: [] })).said, ["empty"]);
});

test("while photos come it is asked every 2 s, an empty view loading", () => {
  assert.deepEqual(page(8000, (t) => ({ reading: true, left: 900 - t / 100, summary: months(t / 100 + 1) })).asked, [0, 2000, 4000, 6000, 8000]);
  assert.deepEqual(page(8000, (t) => ({ reading: true, left: 900 - t / 100, summary: [] })).said, Array(5).fill("loading"));
});

test("something new after a long wait: every 2 s again", () => {
  const { asked } = page(40_000, (t) => ({ reading: true, left: t < 20_000 ? 5 : 4, summary: months(3) }));
  assert.deepEqual(asked, [0, 2000, 6000, 14_000, 30_000, 32_000, 36_000]);
});

test("nothing of the library yet: asked on at once; read whole: no more", () => {
  const { asked, said } = page(60_000, (t) => t < 3000 ? { reading: true, none: true, left: 9, summary: [] } : { reading: false, left: 0, summary: months(9) });
  assert.deepEqual(asked, [0, 1100, 2200, 3300]);
  assert.deepEqual(said, ["loading", "loading", "loading", "photos"]);
});
