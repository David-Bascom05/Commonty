// A kept card's or address's value as a field takes it (app/extension/details.js)
import { test } from "node:test";
import assert from "node:assert/strict";
import "../../app/extension/details.js";

const { detail } = globalThis.commonty;
const card = { month: "08", year: "2030" };
const box = (hint = "", max = 0, type = "text") => ({ tag: "input", type, hint, max, options: [] });
const list = (...all) => ({ tag: "select", type: "select-one", hint: "", max: 0, options: all.map((o) => Array.isArray(o) ? { value: o[0], text: o[1] } : { value: o, text: o }) });

test("a date in the field's own order", () => {
  for (const [f, want] of [[box("MM/YY"), "08/30"], [box("MM / YYYY"), "08/2030"], [box("MM/JJJJ"), "08/2030"], [box("", 4), "0830"], [box("MM/YYYY", 5), "08/30"], [box("", 0, "month"), "2030-08"], [box(), "08/30"]]) assert.equal(detail("expiry", card, f), want, JSON.stringify(f));
  assert.deepEqual([detail("expiryYear", card, box("YY")), detail("expiryYear", card, box("", 2)), detail("expiryYear", card, box("YYYY")), detail("expiryMonth", card, box())], ["30", "30", "2030", "08"]);
  assert.equal(detail("expiry", { month: "08" }, box()), null, "half a date is none");
});

test("a list's entry that says the same", () => {
  for (const l of [list("7", "8", "9"), list("07", "08"), list(["b", "July"], ["8", "August"]), list("07 - July", ["8", "08 - August"])]) assert.ok(["8", "08"].includes(detail("expiryMonth", card, l)), JSON.stringify(l.options));
  assert.equal(detail("expiryMonth", card, list(["x", "Juli"], ["y", "August"]), "de"), "y");
  assert.equal(detail("expiryYear", card, list("29", "30")), "30");
  assert.equal(detail("expiryYear", card, list("2028", "2029")), null, "none that says it: left alone");
});

test("a country by its name or its letters", () => {
  const all = list(["FR", "France"], ["ES", "Spain"]), words = list(["1", "Frankreich"], ["2", "Spanien"]);
  for (const country of ["Spain", "ES", "es", "SPAIN"]) assert.equal(detail("country", { country }, all), "ES", country);
  assert.equal(detail("country", { country: "Spain" }, words, "de"), "2");
  assert.deepEqual([detail("country", { country: "ES" }, box()), detail("country", { country: "Spain" }, box("", 2)), detail("country", { country: "Spain" }, box())], ["Spain", "ES", "Spain"]);
  assert.equal(detail("country", { country: "Atlantis" }, all), null);
});

test("nothing kept, nothing filled", () => {
  assert.equal(detail("company", {}, box()), null);
  assert.equal(detail("region", {}, list("A", "B")), null);
});
