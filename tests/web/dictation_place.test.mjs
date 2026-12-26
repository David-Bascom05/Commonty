// Words spoken into a message: where they go as they change, and what the person writes meanwhile
//   node --test tests/web/dictation_place.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { placer } from "../../app/web/screens/dictation/place.js";

// a field, as far as `placer` uses one
function field(value, from = value.length, to = from) {
  return {
    value, selectionStart: from, selectionEnd: to, told: 0,
    dispatchEvent() { this.told++; },
    setRangeText(text, a, b, how) {
      const move = (at) => (at <= a ? at : at >= b ? at + text.length - (b - a) : a);
      this.value = this.value.slice(0, a) + text + this.value.slice(b);
      if (how === "end") this.selectionStart = this.selectionEnd = a + text.length;
      else { this.selectionStart = move(this.selectionStart); this.selectionEnd = move(this.selectionEnd); }
    },
  };
}
globalThis.Event ??= class { };

test("the words come where the cursor is, and change there", () => {
  const f = field("Tell Sam: today", 9);
  const put = placer(f);
  put("good");
  assert.equal(f.value, "Tell Sam: good today");
  put("Good morning.");
  assert.equal(f.value, "Tell Sam: Good morning. today");
  assert.equal(f.selectionEnd, "Tell Sam: Good morning.".length);
  assert.equal(f.told, 2, "the composer hears of each, as of typing");
});

test("what is chosen is spoken over, and an empty field gets no space", () => {
  const f = field("old words", 0, 9);
  placer(f)("New.");
  assert.equal(f.value, "New.");
});

test("what the person writes meanwhile stays, with their cursor", () => {
  const f = field("");
  const put = placer(f);
  put("good");
  f.value = "good - and bread";
  f.selectionStart = f.selectionEnd = f.value.length;
  put("Good morning");
  assert.equal(f.value, "Good morning - and bread");
  assert.equal(f.selectionEnd, f.value.length);
});

test("words that were sent or taken out do not come back", () => {
  const f = field("");
  const put = placer(f);
  assert.equal(put("good"), true);
  f.value = "";
  assert.equal(put("Good morning."), false);
  assert.equal(f.value, "");
});
