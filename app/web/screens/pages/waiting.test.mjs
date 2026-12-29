import { test } from "node:test";
import assert from "node:assert/strict";
import { waiting, waitSaid } from "./waiting.js";

const WAITS = { title: "Dough", pages: 1, away: false };
// answers in turn, and what was asked, done and failed; `turn`: the next look
function world(...answers) {
  const seen = { asked: [], done: [], failed: [] }, next = [];
  const w = waiting({ ask: async (a) => { seen.asked.push(a.do); const x = answers.shift(); if (x instanceof Error) throw x; return x; }, done: (...a) => seen.done.push(a), fail: (e, who) => seen.failed.push([e.message, who]), later: (f) => next.push(f) });
  return { w, seen, turn: () => next.shift()(), left: () => next.length };
}

test("what it waits for", () => {
  assert.equal(waitSaid(WAITS), "Sharing when “Dough” has loaded");
  assert.equal(waitSaid({ title: "", pages: 3, away: true }), "Your boxes do not answer. Sharing when “Untitled” and 2 more have loaded");
});

test("it is shared once all of it is here, and only then", async () => {
  const { w, seen, turn, left } = world({ waits: { ...WAITS, away: true } }, { waits: null }, { people: [1, 2] });
  w.begin("p", "ravi", { do: "share" }, "ravi can edit this page", WAITS);
  await turn();
  assert.match(w.of("p")[0].said, /do not answer/);
  assert.deepEqual([seen.asked, seen.done], [["share_ready"], []]);
  await turn();
  assert.deepEqual([seen.asked, seen.done, w.of("p"), left()], [["share_ready", "share_ready", "share"], [["p", { people: [1, 2] }, "ravi can edit this page"]], [], 0]);
});

test("called off, refused and locked", async () => {
  const off = world({ waits: null });
  off.w.begin("p", "ravi", { do: "share" }, "", WAITS);
  off.w.stop("p", "ravi");
  await off.turn();
  assert.deepEqual(off.seen.asked, []);
  const no = world({ waits: null }, new Error("Nobody here is called ravi"));
  no.w.begin("p", "ravi", { do: "share" }, "", WAITS);
  await no.turn();
  assert.deepEqual([no.seen.failed, no.w.of("p")], [[["Nobody here is called ravi", "ravi"]], []]);
  const shut = world({ waits: null });
  shut.w.begin("p", "ravi", { do: "share", pin: "1" }, "", WAITS);
  shut.w.forget();
  await shut.turn();
  assert.deepEqual([shut.seen.asked, shut.w.of("p")], [[], []]);
});
