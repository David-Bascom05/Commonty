import assert from "node:assert/strict";
import { test } from "node:test";
import { counted, countSaid, near, places } from "./words.js";

test("words are found where they stand nearest to where they were", () => {
  assert.deepEqual(near("a door, a door", "door", 2), [2, 6]);
  assert.deepEqual(near("so a door, a door", "door", 13), [13, 17]);
  assert.deepEqual(near("aaaa", "aa", 2), [2, 4]);
  assert.equal(near("a gate", "door", 2), null);
  assert.equal(near("a gate", "", 2), null);
});

test("words are found where they stand, large or small, and signs mean themselves", () => {
  assert.deepEqual(places("Tiles and tiles", "tiles"), [[0, 5], [10, 15]]);
  assert.deepEqual(places("a.c abc", "a.c"), [[0, 3]]);
  assert.deepEqual(places("(x) [y] \\z", "[y]"), [[4, 7]]);
  // (a letter that is two when it is small moves nothing)
  assert.deepEqual(places("İstanbul tile", "tile"), [[9, 13]]);
  assert.deepEqual(places("ÄRGER ärger", "ärger"), [[0, 5], [6, 11]]);
  assert.deepEqual(places("anything", ""), []);
});

test("a text's words and letters", () => {
  assert.deepEqual(counted("Two words, and more.\nA line"), { words: 6, letters: 22 });
  assert.deepEqual(counted(""), { words: 0, letters: 0 });
  assert.ok(counted("你好世界").words >= 1);
  assert.equal(countSaid({ words: 1, letters: 1 }), "1 word, 1 character");
});
