// Run: node --test app/web/screens/dictation/over.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { over, selected } from "./over.js";

// what over.js uses of a text field
const field = (value, from, to) => ({
  value, selectionStart: from, selectionEnd: to,
  setRangeText(t, a, b) { this.value = this.value.slice(0, a) + t + this.value.slice(b); this.selectionStart = a; this.selectionEnd = a + t.length; },
  dispatchEvent() {},
});

test("the selected words are written over, and come back", () => {
  const f = field("Dear Ann, it are late. Bye", 10, 22), was = selected(f);
  assert.equal(was.text, "it are late.");
  const back = over(f, was, "It is late.");
  assert.equal(f.value, "Dear Ann, It is late. Bye");
  assert.equal(back(), true);
  assert.equal(f.value, "Dear Ann, it are late. Bye");
  assert.deepEqual(selected(f), was);
});

test("nothing is written when something else is selected by now, or the text was changed", () => {
  const f = field("one two one", 0, 3), was = selected(f);
  Object.assign(f, { selectionStart: 8, selectionEnd: 11 }); // the same word elsewhere
  assert.equal(over(f, was, "X"), null);
  Object.assign(f, { selectionStart: 0, selectionEnd: 0 });
  assert.equal(over(f, was, "X"), null);
  Object.assign(f, { value: "six two one", selectionStart: 0, selectionEnd: 3 });
  assert.equal(over(f, was, "X"), null);
  assert.equal(f.value, "six two one");
});

test("the old words do not come back over what was typed since", () => {
  const f = field("one two", 0, 3), back = over(f, selected(f), "three");
  f.value = "thrice two";
  assert.equal(back(), false);
  assert.equal(f.value, "thrice two");
});
