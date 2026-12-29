import test from "node:test";
import assert from "node:assert/strict";
import { uses, why } from "./slow.js";

const GB = 2 ** 30;
const at = (cpu, memory, home = 5, cpuMillis = 2000) => ({ cpu, cpuMillis, memory: { used: memory === null ? null : memory * GB, total: 4 * GB }, home: home === null ? null : { used: home * GB, total: 12 * GB } });

test("what it uses is said in figures, and what is not known is left out", () => {
  assert.equal(uses(at(0.42, 3.14)), "Processor 42% of 2 cores · Memory 3.1 of 4 GB · Disk 5 of 12 GB");
  assert.equal(uses(at(0, 1, null, 1000)), "Processor 0% of 1 core · Memory 1 of 4 GB");
  assert.equal(uses(at(null, null, null)), "");
  assert.deepEqual(why(at(null, null, null)), []);
});

test("why it is slow: only what the figures show", () => {
  const says = (v) => why(v).map((w) => w.split(/[:,.]/)[0]);
  assert.deepEqual(says(at(0.2, 2)), ["It has room to spare"]);
  assert.deepEqual(says(at(0.2, 3.7)), ["Its memory is almost full"]);
  assert.deepEqual(says(at(0.95, 3.7, 11.9)), ["Its memory is almost full", "Its processor is busy all the time", "Its disk is almost full"]);
  assert.deepEqual(says(at(0.5, 2)), ["It keeps about one core busy"]);
  assert.deepEqual(says(at(0.5, 2, 5, 1000)), ["It has room to spare"]);
  // the memory not known: nothing is said to be fine
  assert.deepEqual(why(at(0.2, null)), []);
});
