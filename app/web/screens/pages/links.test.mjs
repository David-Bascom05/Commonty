import { test } from "node:test";
import assert from "node:assert/strict";
import { asked, commandAsked, emojiAsked, linkOf, pageIn, pagesFor } from "./links.js";

test("a page is asked for behind @ and [[, right before the cursor", () => {
  const ask = (t, at = t.length) => asked(t, at);
  assert.deepEqual(ask("@"), { from: 0, query: "" });
  assert.deepEqual(ask("see @ti"), { from: 4, query: "ti" });
  assert.deepEqual(ask("see @til now", 8), { from: 4, query: "til" });
  assert.deepEqual(ask("(@two words"), { from: 1, query: "two words" });
  assert.deepEqual(ask("see [["), { from: 4, query: "" });
  assert.deepEqual(ask("see [[Tiles to"), { from: 4, query: "Tiles to" });
  for (const t of ["", "ann@example.org", "milk @ 2", "[[done]]", "@a\nb", `@${"x".repeat(60)}`]) assert.equal(ask(t), null, t);
});

test("an emoji is asked for behind : and a word, right before the cursor", () => {
  const ask = (t, at = t.length) => emojiAsked(t, at);
  assert.deepEqual(ask(":smi"), { from: 0, to: 4, query: "smi" });
  assert.deepEqual(ask("so (:red_heart"), { from: 4, to: 14, query: "red heart" });
  for (const t of ["", ":", ":s", "10:30", "note: this", "a:bc", ": word", "https://x"]) assert.equal(ask(t), null, t);
});

test("a command is asked for behind / within a line, right before the cursor", () => {
  const ask = (t, at = t.length) => commandAsked(t, at);
  assert.deepEqual(ask("on /tod"), { from: 3, to: 7, query: "tod" });
  assert.deepEqual(ask("on / it", 4), { from: 3, to: 4, query: "" });
  assert.deepEqual(ask("/tablemilk", 6), { from: 0, to: 6, query: "table" });
  assert.deepEqual(ask("milk /turn into h"), { from: 5, to: 17, query: "turn into h" });
  for (const t of ["and/or", "https://a", "1 / 2", "1 /2 ", "a //b", "a /b/c", `a /${"x".repeat(40)}`]) assert.equal(ask(t), null, t);
});

test("titles that begin with the words come first", () => {
  const tree = ["Old tiles", "Tiles", ""].map((title, i) => ({ id: String(i), title }));
  assert.deepEqual(pagesFor(tree, "til").map((n) => n.id), ["1", "0"]);
  assert.deepEqual(pagesFor(tree, "untit").map((n) => n.id), ["2"]);
  assert.equal(pagesFor(tree, "").length, 3);
  assert.equal(pagesFor(tree, "", 2).length, 2);
});

test("a page's link is known when it is pasted, alone", () => {
  const id = "ab".repeat(16);
  assert.equal(pageIn(` ${linkOf(id)}\n`), id);
  for (const t of [`see ${linkOf(id)}`, "commonty://ann/garden", linkOf("ab")]) assert.equal(pageIn(t), null);
});
