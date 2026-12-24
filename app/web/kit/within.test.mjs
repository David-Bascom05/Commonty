import test from "node:test";
import assert from "node:assert/strict";
import { within } from "./within.js";

test("an answer in time is the answer, an error is the error", async () => {
  assert.equal(await within(Promise.resolve(3), 1000), 3);
  await assert.rejects(within(Promise.reject(new Error("locked")), 1000), /locked/);
});

test("no answer in time is an error, and what comes after it goes nowhere", async () => {
  let late;
  const got = [];
  await assert.rejects(within(new Promise((ok) => { late = ok; }), 20, "too long").then((v) => got.push(v)), /too long/);
  late("late");
  await new Promise((ok) => setTimeout(ok, 5));
  assert.deepEqual(got, []);
});
