import test from "node:test";
import assert from "node:assert/strict";
import { cut, dayOf, near, taken } from "./lines.js";

const ends = (n) => Array.from({ length: n }, (_, i) => (i + 1) / n);

test("a line is cut at its words and where something that fits begins and ends", () => {
  const text = "Call 030 1234, now";
  const parts = cut({ text, ends: ends(text.length), fits: [{ from: 5, to: 13 }] });
  assert.deepEqual(parts.map((p) => [p.text, p.fit]), [["Call ", -1], ["030 ", 0], ["1234", 0], [", ", -1], ["now", -1]]);
  assert.ok(Math.abs(parts.reduce((n, p) => n + p.wide, 0) - 1) < 1e-9);
});

test("letters outside the first plane are one each, and a line without words between is whole", () => {
  assert.deepEqual(cut({ text: "\u{20BB7}\u91CE\u5BB6", ends: [0.3, 0.6, 1] }).map((p) => [p.text, p.wide]), [["\u{20BB7}\u91CE\u5BB6", 1]]);
  assert.deepEqual(cut({ text: "", ends: [] }), []);
});

test("what is taken is a line for a line", () => assert.equal(taken(["one ", "", "two"]), "one\ntwo"));

test("a date is said whole, one without a year without one", () => {
  assert.match(dayOf("2026-03-14"), /2026/);
  assert.doesNotMatch(dayOf("--03-14"), /2000/);
  assert.match(dayOf("2026-03-14T18:30"), /30/);
  assert.equal(dayOf("soon"), "soon");
});

test("a long line is shown from a little before what was searched", () => {
  assert.equal(near("Total 42.50", "total"), "Total 42.50");
  assert.equal(near("The train to the harbour leaves at seven", "HARBOUR"), "… the harbour leaves at seven");
  assert.equal(near("The train to the harbour leaves at seven", "ship"), "The train to the harbour leaves at seven");
});
