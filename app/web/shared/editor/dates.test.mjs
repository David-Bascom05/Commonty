import assert from "node:assert/strict";
import test from "node:test";
import { choices, due, inDays, read, reminds, say, write } from "./dates.js";

test("a date is read and written as it was", () => {
  for (const v of ["2026-12-28", "2026-12-28T15:00", "2026-12-28/0", "2026-12-28T15:00/60"]) assert.equal(write(read(v)), v);
  for (const v of ["", null, "Monday", "2026-12-28/", "2026-12-28T3:00"]) assert.equal(read(v), null, v);
  assert.equal(write({ day: "2026-12-28", time: "", before: null }), "2026-12-28");
});

test("it reminds before its time, or before the morning of its day", () => {
  assert.equal(due("2026-12-28T15:00/60"), new Date(2026, 11, 28, 14).getTime());
  assert.equal(due("2026-12-28/0"), new Date(2026, 11, 28, 9).getTime());
  assert.equal(due("2026-12-28/1440"), new Date(2026, 11, 27, 9).getTime());
  assert.equal(due("2026-12-28T15:00"), null);
});

test("days go over the end of a month and a year", () => {
  assert.equal(inDays(1, new Date(2026, 11, 31, 23, 59)), "2027-01-01");
  assert.equal(inDays(-1, new Date(2028, 2, 1)), "2028-02-29");
});

test("what is chosen is among the choices, also what another app wrote", () => {
  assert.equal(reminds("2026-12-28T15:00/60"), "1 hour before");
  assert.equal(reminds("2026-12-28/0"), "That morning");
  assert.equal(reminds("2026-12-28T15:00/25"), "25 minutes before");
  assert.equal(reminds("2026-12-28"), "");
  assert.equal(choices({ time: "", before: null })[0].label, "No reminder");
  assert.match(say("2026-12-28T15:00/60"), /2026.*[: .]00/);
});
