import { test } from "node:test";
import assert from "node:assert/strict";
import { crowd, named, notCopied } from "./people.js";

const p = (key, username, me = false) => ({ key, username, me, grants: [] });
const all = { a: [p("1", "sam"), p("2", "david", true)], b: [p("2", "david", true), p("3", "ann")] };

test("each person once, by name, read once", async () => {
  let asked = 0;
  const c = crowd(async (id) => { asked++; return { people: all[id] }; });
  assert.equal(c.now(), null);
  await Promise.all([c.load(["a", "b"]), c.load(["a", "b"])]);
  assert.deepEqual(c.now().map((x) => x.name), ["ann", "david", "sam"]);
  assert.equal(asked, 2);
  assert.deepEqual(named(c.now(), "").map((x) => x.name), ["ann", "sam", "david"]);
  assert.deepEqual(named(c.now(), "SA").map((x) => x.key), ["1"]);
  for (const q of ["x", "sam ", "sam and"]) assert.deepEqual(named(c.now(), q), []);
});

test("a space that cannot be read is asked for again, the others are there", async () => {
  let down = true;
  const c = crowd(async (id) => { if (id === "b" && down) throw "away"; return { people: all[id] }; });
  await c.load(["a", "b"]);
  assert.deepEqual(c.now().map((x) => x.name), ["david", "sam"]);
  down = false;
  await c.load(["a", "b"]);
  assert.equal(c.now().length, 3);
});

test("what comes after a lock is not kept", async () => {
  let give;
  const c = crowd(() => new Promise((r) => { give = r; }));
  const l = c.load(["a"]);
  c.forget();
  give({ people: all.a });
  assert.deepEqual(await l, []);
  assert.equal(c.now(), null);
});

test("what could not be copied into a shared page is named", () => {
  assert.match(notCopied(["taxes.pdf"]), /^taxes\.pdf could not be copied.*do not see it\. Put it in/);
  assert.match(notCopied(["taxes.pdf", "a photo", "a photo"]), /^taxes\.pdf and 2 photos could not.*see them\. Put them/);
});
