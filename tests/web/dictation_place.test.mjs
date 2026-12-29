// Words spoken into a message: where they go as they change, and what the person writes meanwhile
//   node --test tests/web/dictation_place.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { placer } from "../../app/web/screens/dictation/place.js";

globalThis.Event ??= class { constructor(type) { this.type = type; } };

// a field, as far as `placer` uses one; `write` and `cut` are the person's
function field(value, from = value.length, to = from) {
  const hears = new Set();
  return {
    value, selectionStart: from, selectionEnd: to, told: 0, hears,
    addEventListener(kind, f) { assert.equal(kind, "input"); hears.add(f); },
    removeEventListener(kind, f) { hears.delete(f); },
    dispatchEvent() { this.told++; for (const f of hears) f(); },
    setRangeText(text, a, b, how) {
      const move = (at) => (at <= a ? at : at >= b ? at + text.length - (b - a) : a);
      this.value = this.value.slice(0, a) + text + this.value.slice(b);
      if (how === "end") this.selectionStart = this.selectionEnd = a + text.length;
      else { this.selectionStart = move(this.selectionStart); this.selectionEnd = move(this.selectionEnd); }
    },
    // at a place, letter by letter as keys come
    write(text, at = this.selectionEnd) {
      for (const c of text) {
        this.value = this.value.slice(0, at) + c + this.value.slice(at);
        this.selectionStart = this.selectionEnd = ++at;
        for (const f of hears) f();
      }
    },
    cut(a, b) {
      this.value = this.value.slice(0, a) + this.value.slice(b);
      this.selectionStart = this.selectionEnd = a;
      for (const f of hears) f();
    },
  };
}

test("the words come where the cursor is, and change there", () => {
  const f = field("Tell Sam: today", 9);
  const { put } = placer(f);
  put("good");
  assert.equal(f.value, "Tell Sam: good today");
  put("Good morning.");
  assert.equal(f.value, "Tell Sam: Good morning. today");
  assert.equal(f.selectionEnd, "Tell Sam: Good morning.".length);
  assert.equal(f.told, 2, "the composer hears of each, as of typing");
});

test("what is typed stays, though the words said are in it too", () => {
  const f = field("I think that");
  const { put } = placer(f);
  put("I");
  assert.equal(f.value, "I think that I");
  put("I want a shelf.");
  assert.equal(f.value, "I think that I want a shelf.");
});

test("what is chosen is spoken over, and an empty field gets no space", () => {
  const f = field("old words", 0, 9);
  placer(f).put("New.");
  assert.equal(f.value, "New.");
});

test("what the person writes meanwhile stays, after the words and before them, with their cursor", () => {
  const f = field("");
  const { put } = placer(f);
  put("good");
  f.write(" good bread");
  put("Good morning");
  assert.equal(f.value, "Good morning good bread");
  assert.equal(f.selectionEnd, f.value.length);
  f.write("Good: ", 0);
  assert.equal(f.selectionEnd, 6);
  put("Good morning, Sam.");
  assert.equal(f.value, "Good: Good morning, Sam. good bread");
  assert.equal(f.selectionEnd, 6, "the cursor stays before them");
  f.cut(0, 6);
  put("Good evening.");
  assert.equal(f.value, "Good evening. good bread");
});

test("the same letters typed right beside the words are not taken for them", () => {
  const f = field("");
  const { put } = placer(f);
  put("aa");
  f.write("a", 0);
  f.write("a");
  put("b");
  assert.equal(f.value, "aab");
  f.write("b", 3);
  put("c");
  assert.equal(f.value, "aacb");
});

test("words that were sent, taken out or changed are left as they are", () => {
  for (const edit of [(f) => { f.value = ""; f.selectionStart = f.selectionEnd = 0; }, (f) => f.cut(4, 8), (f) => f.write("x", 6)]) {
    const f = field("Say");
    const { put } = placer(f);
    assert.equal(put("good"), true);
    edit(f);
    const left = f.value;
    assert.equal(put("Good morning."), false);
    f.write("good");
    assert.equal(put("Good morning."), false, "nor when the same words are written again");
    assert.equal(f.value.replace("good", ""), left.replace("good", ""));
  }
});

test("nothing is followed when the speaking is over", () => {
  const f = field("");
  const p = placer(f);
  p.put("good");
  p.end();
  assert.equal(f.hears.size, 0);
});
