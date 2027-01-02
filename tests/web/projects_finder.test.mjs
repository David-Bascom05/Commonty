// Projects' finder: how well a name fits what was typed
// (app/web/screens/projects/fits.js)
import test from "node:test";
import assert from "node:assert/strict";
const { fits, wordsOf } = await import("../../app/web/screens/projects/fits.js");

const fit = (label, text) => fits(label, wordsOf(text));

test("words are found in any order, in any case, with or without accents", () => {
  assert.equal(fit("Go to Roadmap", "go to r"), 3);
  assert.equal(fit("Go to Roadmap", "road go"), 2);
  assert.equal(fit("Go to Roadmap", "map"), 1);
  assert.equal(fit("Go to Roadmap", "map x"), 0);
  assert.equal(fit("Café (opening)", "OPEN cafe"), 2);
  assert.equal(fit("Go to Eng deleted issues", "eng  deleted "), 2);
});
