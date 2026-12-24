import test from "node:test";
import assert from "node:assert/strict";
import { moved } from "./take.js";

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
