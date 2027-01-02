import test from "node:test";
import assert from "node:assert/strict";
import { paragraphs } from "./paragraphs.js";

test("lines broken at a width are one again, and every other break stays", () => {
  const broken = "We arrive on Friday evening around eight, if the train is not\r\nlate again. Shall we eat together?";
  assert.deepEqual(paragraphs(broken), ["We arrive on Friday evening around eight, if the train is not late again. Shall we eat together?"]);
  assert.deepEqual(paragraphs("Hello Ann,\n\nSee you soon.\nBob"), ["Hello Ann,", "", "See you soon.", "Bob"]);
});

test("a list and a quote are not run into the line before them", () => {
  const long = "Please bring all of these with you on Friday evening, when we meet:";
  assert.deepEqual(paragraphs(`${long}\n- bread\n1. salt\n> You wrote`), [long, "- bread", "1. salt", "> You wrote"]);
});
