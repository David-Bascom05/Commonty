import { test } from "node:test";
import assert from "node:assert/strict";
import { dressed, mailIn, part, phoneIn, spoken, whole, words } from "./numbers.js";

test("a number in the column's way", () => {
  const all = (n) => ["", "comma", "percent", "usd", "eur", "jpy", "cowries"].map((format) => words({ format }, n, "en-US"));
  assert.deepEqual(all(1234.5), ["1234.5", "1,234.5", "123,450%", "$1,234.50", "€1,234.50", "¥1,235", "1234.5"]);
  assert.deepEqual(all(-20), ["-20", "-20", "-2,000%", "-$20", "-€20", "-¥20", "-20"]);
  for (const n of [null, undefined, "", "12", NaN]) assert.equal(words({ format: "usd" }, n), "");
});

test("a system with no language writes money as English does", () => {
  assert.deepEqual(["C", "POSIX", "en-US-u-va-posix", "en-US-POSIX", "C.UTF-8"].map(spoken), Array(5).fill("en-US"));
  assert.deepEqual(["", "en-US", "de-DE", "ca", "cs-CZ", "fr"].map(spoken), Array(6).fill(undefined));
  assert.equal(words({ format: "usd" }, 350, spoken("C")), "$350");
});

test("a part of the whole", () => {
  assert.deepEqual([whole({}), whole({ format: "percent" }), whole({ whole: 8 }), whole({ whole: 0 })], [100, 1, 8, 100]);
  assert.deepEqual([25, -3, 900].map((n) => part({ show: "bar" }, n)), [25, 0, 100]);
  assert.equal(part({ show: "ring", whole: 8 }, 2), 25);
  assert.deepEqual([part({}, 5), part({ show: "bar" }, null)], [null, null]);
  assert.deepEqual([dressed({ type: "number" }), dressed({ type: "number", show: "bar" }), dressed({ type: "text", format: "usd" })], [false, true, false]);
});

test("the address of a mail and a telephone number", () => {
  for (const t of ["ann@example.org", " a.b+c@x.example "]) assert.equal(mailIn(t), t.trim());
  for (const t of ["ann", "ann@", "a b@c.d", "a@b,c@d", "<a@b.c>", "", null]) assert.equal(mailIn(t), null);
  for (const t of ["+45 12 34 56 78", "(555) 010-9999", "112"]) assert.equal(phoneIn(t), t);
  for (const t of ["12", "call me", "*21*5#", "", null]) assert.equal(phoneIn(t), null);
});
