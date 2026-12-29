import { test } from "node:test";
import assert from "node:assert/strict";

globalThis.document = { createElement: () => ({}) };
globalThis.HTMLElement = class {};
const { askedAt, namedIn, parts } = await import("./names.js");

test("the name being typed", () => {
  assert.deepEqual(askedAt("Hi @ra", 6), { from: 3, query: "ra" });
  assert.deepEqual(askedAt("@", 1), { from: 0, query: "" });
  assert.equal(askedAt("ann@example", 11), null, "an address");
  assert.equal(askedAt("@ravi says", 10), null, "behind the name");
  assert.equal(askedAt("none", 4), null);
});

test("who stands in the words, the longer name first", () => {
  const of = { ann: "a", anna: "b" };
  assert.deepEqual(parts("Ask @anna, @ann or @annabel.", of), [{ text: "Ask ", name: null }, { text: "@anna", name: "anna" }, { text: ", ", name: null }, { text: "@ann", name: "ann" }, { text: " or @annabel.", name: null }]);
  assert.deepEqual(parts("words", null), [{ text: "words", name: null }]);
  assert.deepEqual(parts("", of), []);
  const people = [{ key: "a", name: "ann" }, { key: "b", name: "anna" }];
  assert.deepEqual(namedIn("@ann?", people), { ann: "a" });
  assert.equal(namedIn("ann", people), undefined);
});
