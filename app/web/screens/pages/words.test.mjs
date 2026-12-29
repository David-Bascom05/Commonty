import assert from "node:assert/strict";
import { test } from "node:test";
import { near } from "./words.js";

test("words are found where they stand nearest to where they were", () => {
  assert.deepEqual(near("a door, a door", "door", 2), [2, 6]);
  assert.deepEqual(near("so a door, a door", "door", 13), [13, 17]);
  assert.deepEqual(near("aaaa", "aa", 2), [2, 4]);
  assert.equal(near("a gate", "door", 2), null);
  assert.equal(near("a gate", "", 2), null);
});
