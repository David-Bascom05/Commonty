// Photos leaving the grid before the device has written them (archive.js):
// node --test app/web/screens/photos/archive.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { without, stays, archiveWords, ARCHIVED } from "./archive.js";

const entry = (id, month, flags = 0) => ({ id, month, flags });
const read = (l) => ({ count: l.length, p: Promise.resolve(l) });

test("photos leave their months and days, a month left empty goes, and all come back", async () => {
  const may = ["a", "b", "c", "d"].map((i) => entry(i, 5)), april = [entry("e", 4)], march = [entry("f", 3)];
  const months = new Map([["timeline/5", read(may)], ["timeline/4", read(april)], ["timeline/3", read(march)]]), was = new Map(months);
  const summary = [{ month: 5, count: 4, days: [[20, 1], [12, 2], [3, 1]] }, { month: 4, count: 1, days: [[9, 1]] }, { month: 3, count: 1 }];
  const next = await without(months, "timeline", summary, [may[0], may[2], april[0]]);
  assert.deepEqual(next.summary, [{ month: 5, count: 2, days: [[12, 1], [3, 1]] }, { month: 3, count: 1 }]);
  assert.deepEqual((await months.get("timeline/5").p).map((e) => e.id), ["b", "d"]);
  assert.equal(months.get("timeline/3"), was.get("timeline/3"));
  next.back();
  assert.deepEqual([...months], [...was]);
});

test("archived leaves the timeline and the archive and nothing else", () => {
  const all = ["timeline", "favourites", "search:cat", "archive"];
  assert.deepEqual(all.map((v) => stays("archive", v, true)), [false, true, true, false]);
  assert.deepEqual(all.map((v) => stays("trash", v)), [false, false, false, false]);
  assert.deepEqual([stays("favourite", "favourites", false), stays("favourite", "favourites", true), stays("favourite", "timeline", false)], [false, true, true]);
});

test("the words follow what is selected", () => {
  assert.equal(archiveWords([entry("a", 1, ARCHIVED), entry("b", 1)]), "Archive");
  assert.equal(archiveWords([entry("a", 1, ARCHIVED | 1)]), "Put back in the timeline");
});
