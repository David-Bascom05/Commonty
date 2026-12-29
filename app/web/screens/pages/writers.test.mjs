import test from "node:test";
import assert from "node:assert/strict";
import { writers } from "./writers.js";

test("a device's person is asked for once, by page for a page's own numbers, and forgotten", async () => {
  const asked = [];
  const w = writers(async (a) => { asked.push(a); return { devices: { aa: { name: "ravi", me: false } }, peers: { 7: { name: "ann", me: true } } }; });
  assert.equal(w.device("aa"), undefined);
  assert.equal(await w.load("p", { devices: ["aa", "aa", "bb"], peers: [7] }), true);
  assert.deepEqual(asked[0], { do: "writers", page: "p", devices: ["aa", "bb"], peers: [7] });
  assert.equal(w.device("aa").name, "ravi");
  assert.equal(w.peer("p", 7).name, "ann");
  assert.equal(w.peer("other", 7), undefined);
  assert.equal(await w.load("p", { devices: ["aa"], peers: [7] }), false);
  assert.equal(asked.length, 1);
  w.forget();
  assert.equal(w.device("aa"), undefined);
});

test("with no answer, or one that comes after the lock, nobody has a name", async () => {
  const none = writers(async () => { throw new Error("offline"); });
  assert.equal(await none.load("p", { devices: ["aa"] }), false);
  let answer;
  const late = writers(() => new Promise((done) => { answer = done; }));
  const coming = late.load("p", { devices: ["aa"] });
  late.forget();
  answer({ devices: { aa: { name: "ravi" } }, peers: {} });
  assert.equal(await coming, false);
  assert.equal(late.device("aa"), undefined);
});
