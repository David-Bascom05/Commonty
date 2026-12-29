import test from "node:test";
import assert from "node:assert/strict";
import { clock, daysOf, hhmm, minutes, planned, withRestart } from "./plan.js";

test("a time is read as people write it", () => {
  assert.deepEqual(["5", "05:00", "5.30", "2359", "0:05"].map(minutes), [300, 300, 330, 1439, 5]);
  assert.deepEqual(["", "24:00", "5:60", "5:3", "noon", "-1"].map(minutes), Array(6).fill(null));
  assert.equal(hhmm(330), "05:30");
});

test("the box is told of summer time, to the minute it changes", () => {
  // an hour east, two from 2026-03-29 01:00 UTC until 2026-10-25 01:00
  const [spring, autumn] = [1774746000, 1792890000];
  const all = clock(1774224000, (t) => (t >= spring && t < autumn ? 7200 : 3600));
  assert.deepEqual(all.map((x) => x[1]), [3600, 7200, 3600]);
  assert.deepEqual(all.slice(1).map((x) => x[0]), [spring, autumn]);
  assert.ok(all[0][0] < 1774224000);
  assert.equal(clock(0, () => 0).length, 1);
});

test("restarts at one time are one, and every day holds all days", () => {
  let all = withRestart([], 2, 300);
  all = withRestart(all, 0, 300);
  assert.deepEqual(all, [{ days: [0, 2], at: 300 }]);
  assert.equal(daysOf(all[0].days), "Monday, Wednesday");
  all = withRestart(all, 5, 60);
  assert.deepEqual(all.map((r) => r.at), [60, 300]);
  all = withRestart(all, null, 300);
  assert.deepEqual(all[1], { days: [], at: 300 });
  assert.deepEqual(withRestart(all, 3, 300)[1], { days: [], at: 300 });
  assert.equal(daysOf([]), "Every day");
});

test("players read what is planned, and nothing where nothing is", () => {
  assert.equal(planned({}), null);
  assert.equal(planned({ planned: { next: null, off: null } }), null);
  assert.match(planned({ planned: { next: { kind: "restart", at: 1774224000 } } }), /^Restarts /);
  assert.match(planned({ planned: { next: { kind: "down", at: 1774224000, until: 1774231200, why: "New map" } } }), /^Down from .* until .*: New map$/);
  assert.match(planned({ planned: { next: { kind: "restart", at: 1 }, off: { until: 1774231200, why: "" } } }), /^Down until [^:]*\d\d:\d\d/);
  assert.match(planned({ planned: { next: { kind: "box", at: 1774224000 } } }), /Commonty restarts its box/);
});
