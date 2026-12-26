import { test } from "node:test";
import assert from "node:assert/strict";
import { changes, days, said, seen, words } from "./history.js";

const l = (id, text, more = {}) => ({ id, type: "text", text, ...more });
const say = (now, was) => changes(now, was).map(({ b, how }) => `${b.id}${how && ` ${how}`}`);

test("each line says how it differs from the time before, a gone one where it stood", () => {
  const was = [l("a", "one"), l("x", "old"), l("b", "two"), l("c", "three"), l("y", "last"), l("z", "")];
  assert.deepEqual(say([l("a", "one"), l("n", "new"), l("b", "two!"), l("c", "three", { type: "h1" })], was), ["a", "x gone", "n new", "b changed", "c changed", "y gone"]);
  assert.deepEqual(say([l("b", "two")], [l("x", "old"), l("b", "two")]), ["x gone", "b"]);
  assert.deepEqual(say([l("a", "one", { spans: [{ text: "one", marks: ["bold"] }] })], [l("a", "one")]), ["a changed"]);
  assert.deepEqual(say([l("a", "one"), l("n", "")], [l("a", "one")]), ["a", "n"]);
  assert.deepEqual(say([l("a", "one")], undefined), ["a"]);
});

test("times stand under their day", () => {
  assert.deepEqual(days([{ at: 30 }, { at: 25 }, { at: 9 }], (t) => Math.floor(t / 10)).map((d) => [d.day, d.list.map((x) => x.i)]), [[3, [0]], [2, [1]], [0, [2]]]);
});

test("the words that are new and gone in a line", () => {
  const w = (a, b) => words(a, b).map(({ text, how }) => (how ? `${how[0]}[${text}]` : text)).join("");
  assert.equal(w("buy ten tiles", "buy twelve tiles"), "buy g[ten]n[twelve] tiles");
  assert.equal(w("", "all new"), "n[all new]");
  assert.equal(w("same", "same"), "same");
  assert.equal(w("a b c d", "a c d e"), "a g[b ]c dn[ e]");
  // whole at any length, and what stays plus what is new is the text now
  const long = Array.from({ length: 900 }, (_, i) => `w${i % 7}`).join(" "), other = Array.from({ length: 900 }, (_, i) => `w${i % 5}`).join(" ");
  for (const [a, b] of [[long, other], ["x  y", "x y"], ["é 😀", "😀 é"]]) {
    assert.equal(words(a, b).filter((x) => x.how !== "gone").map((x) => x.text).join(""), b);
    assert.equal(words(a, b).filter((x) => x.how !== "new").map((x) => x.text).join(""), a);
  }
});

test("a changed line is shown with both, in its own looks", () => {
  const b = seen(l("a", "buy twelve tiles", { spans: [{ text: "buy ", marks: [] }, { text: "twelve", marks: ["bold"] }, { text: " tiles", marks: [] }] }), l("a", "buy ten tiles"));
  assert.equal(b.text, "buy tentwelve tiles");
  const [gone, fresh] = ["ten", "twelve"].map((t) => b.spans.find((r) => r.text === t));
  assert.ok(gone.marks.includes("strike") && gone.color === "red");
  assert.ok(fresh.marks.includes("bold") && fresh.highlight === "green");
  const same = l("a", "x");
  assert.equal(seen(same, l("a", "x", { type: "h1" })), same);
});

test("a time says what it changed", () => {
  const was = [l("a", "one"), l("x", "old")];
  assert.equal(said(changes([l("a", "one"), l("n", "Buy tiles"), l("m", "Call")], was)), "New: Buy tiles, and 2 more");
  assert.equal(said(changes([l("a", "one")], was)), "Taken out: old");
  assert.equal(said(changes([...was].reverse(), was)), "Lines moved");
  assert.equal(said(changes([l("t", "", { type: "divider" })], [])), "New: a divider");
  assert.equal(said([], true), "The page was made");
  assert.ok(said(changes([l("a", "y".repeat(500))], [])).length < 80);
});
