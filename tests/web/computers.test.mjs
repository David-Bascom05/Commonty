// A computer whose box is not known yet (app/web/screens/computers/computers.js),
// cut from the page and run on stand-ins: starting or moving for a while,
// then only waited for, and its numbers as soon as they come.
//   node --test tests/web/computers.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/computers/computers.js", import.meta.url), "utf8");
const cut = (from, to) => { const a = text.indexOf(from); return text.slice(a, text.indexOf(to, a) + to.length); };
const code = cut("const PLACING_MOST", ": null);\n") + cut("async function look(", "\n}\n");

test("a computer not placed yet starts or moves for five minutes, its numbers back at once", async () => {
  let at = 1_000_000;
  let answer = { placing: "starting" };
  const nows = new Map([["a", { running: true, events: [1] }]]);
  const { look, placing } = new Function("nows", "ask", "Date", "remember", `${code}; return { look, placing };`)(nows, async () => answer, { now: () => at }, () => {});
  const c = { id: "a", state: "running" };
  const seen = async () => { await look(c); return placing(c, nows.get("a")); };
  assert.equal(await seen(), "Starting");
  assert.deepEqual(nows.get("a").events, [1], "what it did before stays");
  answer = { placing: "moving" };
  at += 4 * 60_000;
  assert.equal(await seen(), "Moving");
  at += 60_000;
  assert.equal(await seen(), null, "past that its box has not answered");
  answer = { running: true, cpu: 0.2 };
  assert.equal(await seen(), null);
  assert.equal(nows.get("a").cpu, 0.2);
  answer = { placing: "moving" };
  assert.equal(await seen(), "Moving", "a later move counts afresh");
  assert.equal(placing({ ...c, state: "stopped" }, nows.get("a")), null);
});
