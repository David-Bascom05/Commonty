import { test } from "node:test";
import assert from "node:assert/strict";
import { steps } from "./undo.js";

function hand() {
  let now = 0, after = [];
  const s = steps(() => now, (f) => after.push(f));
  const text = {};
  return {
    s,
    wait(ms) { now += ms; },
    // one event of the window: all its edits, then the page rests
    does(...edits) {
      const out = edits.map((e) => s.of("p", e));
      for (const f of after.splice(0)) f();
      return out;
    },
    types(block, to, ms = 100) {
      now += ms;
      const n = s.of("p", { do: "set_text", block, text: to }, text[block] ?? "");
      text[block] = to;
      for (const f of after.splice(0)) f();
      return n;
    },
  };
}

test("words typed on are one step; a pause, another place or another line begins one", () => {
  const h = hand();
  const a = h.types("b", "h");
  assert.deepEqual([h.types("b", "he"), h.types("b", "hell"), h.types("b", "hel"), h.types("b", "hello")], [a, a, a, a]);
  const later = h.types("b", "hello t", 1500);
  assert.equal(later, a + 1);
  assert.equal(h.types("b", "Hello t"), later + 1);
  assert.equal(h.types("c", "x"), later + 2);
  assert.equal(h.types("b", "Hello th"), later + 3);
});

test("typing without a stop is parted all the same", () => {
  const h = hand();
  const all = new Set();
  let t = "";
  for (let i = 0; i < 300; i++) all.add(h.types("b", t += "a"));
  assert.ok(all.size >= 3 && all.size <= 4, `${all.size}`);
});

test("what one key did is one step, and the typing after it another", () => {
  const h = hand();
  const typed = h.types("b", "one");
  const [a, b] = h.does({ do: "split", block: "b" }, { do: "set_type", block: "c" });
  assert.deepEqual([a, b], [typed + 1, typed + 1]);
  assert.equal(h.types("c", "x"), a + 1);
  assert.deepEqual(h.does({ do: "mark", block: "c" }), [a + 2]);
});

test("what was typed to find a kind goes with the choice, however slowly", () => {
  const h = hand();
  const a = h.types("b", "/");
  assert.equal(h.types("b", "/h", 5000), a);
  assert.deepEqual([h.s.of("p", { do: "set_text", block: "b", text: "" }, "/h"), h.s.of("p", { do: "set_type", block: "b" })], [a, a]);
});

test("after a cut the same event goes on in a new step", () => {
  const h = hand();
  const a = h.s.of("p", { do: "set_text", block: "b", text: "- " }, "-");
  h.s.cut();
  assert.deepEqual([h.s.of("p", { do: "set_type", block: "b" }), h.s.of("p", { do: "set_text", block: "b", text: "" }, "- ")], [a + 1, a + 1]);
});

test("letters that say how they are marked are still typed as one step", () => {
  let rest = [];
  const s = steps(() => 0, (f) => rest.push(f));
  const event = (...of) => { const out = of.map((x) => s.of("p", ...x)); for (const f of rest.splice(0)) f(); return new Set(out); };
  const letter = (was, text) => [{ do: "set_text", block: "b", text }, was], mark = [{ do: "mark", block: "b" }];
  const one = event(letter("", "x"), mark);
  assert.equal(one.size, 1);
  assert.deepEqual(event(letter("x", "xy"), mark), one);
  // a mark by itself is a step of its own, and typing begins anew after it
  const two = event(mark);
  assert.notDeepEqual(two, one);
  assert.notDeepEqual(event(letter("xy", "xyz")), two);
});
