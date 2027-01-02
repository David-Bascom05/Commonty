import test from "node:test";
import assert from "node:assert/strict";
import { strength, ageWords, tileTone } from "./strength.js";

test("a password is weak, fair or strong by its length and kinds", () => {
  assert.equal(strength(""), null);
  assert.deepEqual(strength("cat123"), { word: "Weak", tone: "red", percent: 25 });
  assert.equal(strength("books1234ABC!").word, "Fair");
  assert.equal(strength("k9#Lm2$vQ8!xRt4Z").word, "Strong");
  // length counts characters, not bytes
  assert.equal(strength("ééééé").word, "Weak");
  // the same length with more kinds is never weaker
  assert.ok(strength("abcdefghij1A!").percent >= strength("abcdefghijklm").percent);
});

test("an age is said in months, then years", () => {
  assert.equal(ageWords(0), "today");
  assert.equal(ageWords(1), "1 month ago");
  assert.equal(ageWords(11), "11 months ago");
  assert.equal(ageWords(12), "1 year ago");
  assert.equal(ageWords(31), "2 years 7 months ago");
  assert.equal(ageWords(-1), "");
  assert.equal(ageWords(NaN), "");
});

test("a name's tile tone is one of seven and does not change", () => {
  for (const n of ["GitHub", "Bank", "", "é"]) assert.ok(tileTone(n) >= 0 && tileTone(n) < 7);
  assert.equal(tileTone("GitHub"), tileTone("GitHub"));
});
