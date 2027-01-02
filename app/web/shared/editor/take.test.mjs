import test from "node:test";
import assert from "node:assert/strict";
import { moved, turns, parted } from "./take.js";

// `|` marks the cursor, or both ends of a selection
function check(was, now) {
  const marks = [...was.matchAll(/\|/g)].map((m, i) => m.index - i);
  const plain = (t) => t.replaceAll("|", "");
  const { start, end } = moved({ start: marks[0], end: marks.at(-1) }, plain(was), plain(now));
  const t = plain(now);
  assert.equal(marks.length === 1 ? `${t.slice(0, start)}|${t.slice(start)}` : `${t.slice(0, start)}|${t.slice(start, end)}|${t.slice(end)}`, now);
  if (marks.length === 1) assert.equal(start, end);
}

for (const [what, was, now] of [
  ["nothing came", "one| two", "one| two"],
  ["text before the cursor", "one t|wo", "zero one t|wo"],
  ["text behind the cursor", "o|ne", "o|ne two"],
  ["text at the cursor", "one|", "one| two"],
  ["text gone before the cursor", "one two| three", "two| three"],
  ["text gone behind the cursor", "one| two", "one|"],
  ["the words around the cursor replaced", "one t|wo three", "one 2| three"],
  ["all gone", "one| two", "|"],
  ["a selection, text before it", "one |two| three", "zero one |two| three"],
  ["a selection, text in it", "one |two three|", "one |two and three|"],
  ["a selection, text right before it", "one |two|", "one and |two|"],
  ["a selection, text right behind it", "|one|", "|one| two"],
  ["a letter of two units before the cursor", "a😀b|c", "a😁b|c"],
  ["a letter of two units added at the cursor", "a😀|", "a😀|😁"],
]) test(what, () => check(was, now));

// reads that answer when told to: what the page shows is always the last one asked for
function reads() {
  const r = { asked: 0, open: [], under: 0, most: 0, drew: [] };
  const t = turns();
  r.t = t;
  r.read = async () => {
    const n = ++r.asked;
    r.most = Math.max(r.most, ++r.under);
    const life = r.life;
    await new Promise((ok) => r.open.push(ok));
    r.under--;
    if (life === r.life) r.drew.push(n);
  };
  r.news = () => t.again(r.read);
  r.answer = async () => { r.open.shift()?.(); for (let i = 0; i < 8; i++) await null; };
  return r;
}

for (const many of [2, 3]) test(`news ${many} times at once: one read at a time, and one after it for the rest`, async () => {
  const r = reads();
  const all = [r.news()];
  await null; await null;
  for (let i = 1; i < many; i++) all.push(r.news());
  assert.deepEqual([r.asked, r.most], [1, 1]);
  await r.answer();
  await r.answer();
  await Promise.all(all);
  assert.deepEqual([r.asked, r.most, r.drew], [2, 1, [1, 2]]);
});

test("another page is read once the read before it is drawn or dropped", async () => {
  const r = reads();
  r.news();
  await null; await null;
  const other = r.t.next(async () => { r.drew.push("other"); });
  await r.answer();
  await other;
  assert.deepEqual(r.drew, [1, "other"]);
});

test("a read that fails holds up none", async () => {
  const t = turns();
  await assert.rejects(t.next(async () => { throw new Error("locked"); }));
  assert.equal(await t.next(async () => "read"), "read");
});

test("a lock: an answer that never came holds up nothing, and what waited behind it is not read", async () => {
  const lost = reads();
  lost.news();
  await null; await null;
  lost.news();
  lost.t.forget();
  lost.life = 1;
  const after = lost.news();
  for (let i = 0; i < 4; i++) await null;
  assert.equal(lost.asked, 2);
  // the old answer after all, then the new one
  await lost.answer();
  await lost.answer();
  await after;
  assert.deepEqual([lost.asked, lost.drew], [2, [2]]);
});

test("a text's marks are parted with it", () => {
  const spans = [{ text: "ab", marks: [] }, { text: "cd", marks: ["bold"] }];
  assert.deepEqual(parted(spans, 3), [[{ text: "ab", marks: [] }, { text: "c", marks: ["bold"] }], [{ text: "d", marks: ["bold"] }]]);
  assert.deepEqual(parted(spans, 0), [[], spans]);
  assert.deepEqual(parted(undefined, 1), [undefined, undefined]);
});
