import assert from "node:assert/strict";
import test from "node:test";
import { timeIn, choices, daysFor, due, inDays, read, reminds, say, write } from "./dates.js";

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

test("a time as people type it", () => {
  for (const [t, is] of [["3:30 pm", "15:30"], ["3:30PM", "15:30"], ["3 p.m.", "15:00"], ["330p", "15:30"], ["15.30", "15:30"], ["1530", "15:30"], ["9", "09:00"], ["12 am", "00:00"], ["12:05 pm", "12:05"], ["0:15", "00:15"], [" 7:05 ", "07:05"]]) assert.equal(timeIn(t), is, t);
  for (const t of ["", "24:00", "13 pm", "0 am", "3:60", "noon", "3:3", "12345"]) assert.equal(timeIn(t), null, t);
});

test("the days a word behind \"@\" may mean", () => {
  const sat = new Date("2026-12-26T12:00:00"), of = (q) => daysFor(q, sat).map((d) => [d.hint, d.value]);
  assert.deepEqual(of("tod"), [["Today", "2026-12-26"]]);
  assert.deepEqual(of("tomorrow"), [["Tomorrow", "2026-12-27"]]);
  assert.deepEqual(of("next fri"), [["Friday", "2027-01-01"]]);
  assert.deepEqual(of("sat"), [["Saturday", "2027-01-02"]]);
  assert.deepEqual(of("remind"), [["", ""]]);
  for (const q of ["", "t", "Anna"]) assert.deepEqual(of(q), [], q);
});
