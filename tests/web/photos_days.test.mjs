// the days of a month in the grid's rows (app/web/screens/photos/days.js)
import { test } from "node:test";
import assert from "node:assert/strict";
import { lines, dayName, today } from "../../app/web/screens/photos/days.js";

const said = (days, cols) => lines(days, cols).map((l) => `${l.days.map((d) => `${d.day}@${d.at}+${d.start}`).join(" ")} | ${l.rows.map((r) => `${r.start}:${r.n}`).join(" ")}`);

test("small days share a row, a large one has its own", () => {
  assert.deepEqual(said([[24, 2], [20, 3], [9, 7], [8, 1]], 5), ["24@0+0 20@2+2 | 0:5", "9@0+5 | 5:5 10:2", "8@0+12 | 12:1"]);
  assert.deepEqual(said([[3, 3], [2, 3]], 5), ["3@0+0 | 0:3", "2@0+3 | 3:3"]);
  assert.deepEqual(said([[3, 5], [2, 1]], 5), ["3@0+0 | 0:5", "2@0+5 | 5:1"]);
  assert.deepEqual(said([], 5), []);
});

test("every photo of a month stands once, in its order", () => {
  for (let k = 0; k < 300; k++) {
    const days = Array.from({ length: 1 + (k % 31) }, (_, i) => [31 - i, 1 + ((k * 7 + i * 13) % 17)]), cols = 3 + (k % 7);
    const seen = lines(days, cols).flatMap((l) => l.rows.flatMap((r) => Array.from({ length: r.n }, (_, i) => r.start + i)));
    assert.deepEqual(seen, Array.from({ length: days.reduce((n, d) => n + d[1], 0) }, (_, i) => i));
    for (const l of lines(days, cols)) { for (const r of l.rows) assert.ok(r.n > 0 && r.n <= cols); for (const d of l.days) assert.ok(d.at + Math.min(d.n, cols) <= cols); }
  }
});

test("a day is named by the calendar, not by this computer's clock", () => {
  assert.match(dayName(202601, 1), /1/);
  assert.equal(today({ getTime: () => 86400000 * 20000 + 3600000, getTimezoneOffset: () => 120 }), 19999);
  assert.equal(today({ getTime: () => 86400000 * 20000 + 3600000, getTimezoneOffset: () => -600 }), 20000);
});
