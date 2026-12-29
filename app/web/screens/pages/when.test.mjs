import test from "node:test";
import assert from "node:assert/strict";
import { atOf, isWhen, lastOf, moved, resized, whenOf, whenSeen } from "./when.js";
import { spanOf } from "./groups.js";

const D = Date.UTC(2026, 11, 28), DAY = 86_400_000;

test("people in a cell are no date", () => {
  assert.equal(isWhen({ date: D, at: "2026-12-28 15:00" }), true);
  for (const v of [[{ name: "ann" }], [], { date: D }, "at", null]) assert.equal(isWhen(v), false);
});

test("a day alone is kept as a day alone", () => {
  assert.deepEqual(whenOf("2026-12-28"), { date: D });
  assert.deepEqual(whenOf("2026-12-28/0"), { date: D, at: "2026-12-28/0" });
  assert.deepEqual(whenOf("2026-12-28", "2026-12-30"), { date: D, at: "2026-12-28", until: "2026-12-30" });
  assert.equal(whenOf(""), null);
  assert.deepEqual([atOf({ date: D }), atOf(null), lastOf({ date: D }), lastOf(null)], ["2026-12-28", "", D, undefined]);
});

test("drawn to another day it keeps its time, its end and its reminder", () => {
  assert.deepEqual(moved({ date: D }, 1), { date: D + DAY });
  assert.deepEqual(moved({ date: D, at: "2026-12-28T15:00/60", until: "2026-12-30T17:00" }, 4), { date: D + 4 * DAY, at: "2027-01-01T15:00/60", until: "2027-01-03T17:00" });
});

test("an end drawn makes it longer or shorter, and never ends it before it begins", () => {
  assert.deepEqual(resized({ date: D }, "b", 2), { date: D, at: "2026-12-28", until: "2026-12-30" });
  assert.deepEqual(resized({ date: D, at: "2026-12-28", until: "2026-12-30" }, "b", -2), { date: D });
  assert.deepEqual(resized({ date: D, at: "2026-12-28/0", until: "2026-12-30" }, "a", 1), { date: D + DAY, at: "2026-12-29/0", until: "2026-12-30" });
  assert.deepEqual(resized({ date: D, at: "2026-12-28T15:00", until: "2026-12-29T14:00" }, "b", -1), { date: D, at: "2026-12-28T15:00" });
});

test("a row lies on all the days of its date, or up to the other column's", () => {
  const long = { date: D, at: "2026-12-28", until: "2026-12-30" };
  assert.deepEqual(spanOf({ cells: { f: long } }, "f", null), { a: D, b: D + 2 * DAY });
  assert.deepEqual(spanOf({ cells: { f: long, u: { date: D + 5 * DAY } } }, "f", "u"), { a: D, b: D + 5 * DAY });
  assert.deepEqual(spanOf({ cells: { f: long } }, "f", "u"), { a: D, b: D + 2 * DAY });
  assert.deepEqual(spanOf({ cells: { u: { date: D } } }, "f", "u"), { a: D, b: D });
  assert.equal(spanOf({ cells: {} }, "f", "u"), null);
});

test("it is said with its end", () => {
  assert.match(whenSeen({ date: D, at: "2026-12-28T15:00", until: "2026-12-28T17:00" }), /28.*2026.* to 5:00|28.*2026.* to 17:00/);
  assert.match(whenSeen({ date: D, at: "2026-12-28", until: "2026-12-30" }), /28.* to .*30/);
});
