// Printing a PDF in parts (app/web/shared/pdf/parts.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { addressOf, along, around, byHeadings, byPages, number, parts, scale } from "../../app/web/shared/pdf/parts.js";

const of = (n, w = 595, h = 842) => Array.from({ length: n }, () => ({ w, h }));
const pixels = (sizes, [a, b]) => sizes.slice(a, b).reduce((sum, s) => sum + s.w * s.h, 0) * scale(sizes.slice(a, b)) ** 2;

test("every page is in one part, in order, and none is left out", () => {
  for (const [sizes, a, b] of [[of(1), 0, 1], [of(500), 0, 500], [of(501), 3, 498], [of(90, 842, 1191), 0, 90], [of(7, 14400, 14400), 1, 6], [of(301, 300, 400), 0, 301]]) {
    const all = parts(sizes, a, b);
    assert.equal(all[0][0], a);
    assert.equal(all.at(-1)[1], b);
    all.forEach(([from, to], i) => {
      assert.ok(to > from);
      if (i) assert.equal(from, all[i - 1][1]);
      // a sheet's two sides are not in two parts
      if (i < all.length - 1) assert.equal((to - from) % 2, 0);
      assert.ok(pixels(sizes, [from, to]) <= 440e6 * 1.001, `${from} to ${to}`);
    });
  }
});

test("a long PDF goes in few parts, sharp enough; a short one goes whole and sharper", () => {
  assert.deepEqual(parts(of(500), 0, 500), [[0, 200], [200, 400], [400, 500]]);
  assert.deepEqual(parts(of(200), 0, 200), [[0, 200]]);
  assert.equal(Math.round(scale(of(200)) * 72), 150);
  assert.equal(Math.round(scale(of(20)) * 72), 200);
  // twice as large, half as many
  assert.equal(parts(of(200, 842, 1191), 0, 200).length, 2);
});

test("nothing to print is no part", () => assert.deepEqual(parts(of(3), 2, 2), []));

test("a PDF is split so that every page is in one part, named after its line of the contents list", () => {
  assert.deepEqual(byPages(2, 5), [{ from: 0, to: 2 }, { from: 2, to: 4 }, { from: 4, to: 5 }]);
  const h = (title, page, depth = 0) => ({ title, page, depth });
  assert.deepEqual(byHeadings([h("Rent", 2), h("How much", 3, 1), h("Web"), h("End", 6), h("Notes", 6)], 8), [
    { from: 0, to: 2 }, { from: 2, called: "Rent", to: 6 }, { from: 6, called: "End", to: 8 }]);
  // one that begins on the first page names the first part, and lines out of order are put in order
  assert.deepEqual(byHeadings([h("B", 4), h("A", 0)], 5), [{ from: 0, called: "A", to: 4 }, { from: 4, called: "B", to: 5 }]);
  assert.deepEqual(byHeadings([], 3), [{ from: 0, to: 3 }]);
});

test("a link's address is one of the web or of mail, however it is written", () => {
  for (const [said, is] of [[" example.org ", "https://example.org/"], ["http://example.org/a?b=c#d", "http://example.org/a?b=c#d"], ["example.org:8080/a", "https://example.org:8080/a"],
    ["HTTPS://Example.org", "https://example.org/"], ["sam@example.org", "mailto:sam@example.org"], ["mailto:sam@example.org", "mailto:sam@example.org"], ["exämple.org/ä", "https://xn--exmple-cua.org/%C3%A4"]]) assert.equal(addressOf(said), is, said);
  for (const bad of ["", "  ", "lease", "two words.org", "javascript:alert(1)", "file:///etc/passwd", "ftp://example.org", "data:text/html,x", "https://", "säm@example.org", "mailto:sam@example.org?attach=x", `example.org/${"a".repeat(3000)}`]) assert.equal(addressOf(bad), null, bad);
});

test("a line's length and what it goes around are measured, and a line that crosses itself has no area", () => {
  const box = [[0, 0], [30, 0], [30, 40], [0, 40]];
  assert.equal(along([]), 0);
  assert.equal(along(box), 100);
  assert.equal(along(box, true), 140);
  assert.equal(along([[0, 0], [30, 40]]), 50);
  assert.equal(around(box), 1200);
  assert.equal(around([...box].reverse()), 1200);
  assert.equal(around([[0, 0], [40, 0], [40, 40], [20, 10], [0, 40]]), 1000);   // a corner that goes in
  assert.equal(around([[0, 0], [30, 40], [30, 0], [0, 40]]), null);
  assert.equal(around([[5, 5], [5, 5], [5, 5]]), 0);
});

test("a number is read as it is written, and one that could be two is not guessed", () => {
  for (const [said, is] of [["100", 100], [" 12.5 ", 12.5], ["12,5", 12.5], ["0.125", 0.125], ["1.250", 1.25]]) assert.equal(number(said), is);
  for (const bad of ["", "0", "0.0", "-3", "1,000", "1.000,5", "1e3", "3 m", "Infinity", "9".repeat(12)]) assert.equal(number(bad), null, bad);
});
