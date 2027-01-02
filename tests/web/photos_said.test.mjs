// A photo's date said no surer than it is known (app/web/screens/photos/said.js)
import assert from "node:assert/strict";
import test from "node:test";
import { SURE, day, full, heading, under, zone } from "../../app/web/screens/photos/said.js";

const at = (text, sure = 0, offset = 0) => ({ taken: Date.parse(text) / 1000, sure, offset });

test("a time known by its year says no month", () => {
  assert.deepEqual([197406, 197400, 197421, 197424, 197050].map(heading), ["June 1974", "1974", "Spring 1974", "Winter 1974", "1970s"]);
  const first = (sure) => day(at("1974-01-01T00:00:00Z", sure));
  assert.deepEqual([SURE.month, SURE.year, SURE.about].map(first), ["January 1974", "1974", "About 1974"]);
  assert.equal(day(at("1990-01-01T00:00:00Z", SURE.decade)), "1990s");
  // the seasons as the headings have them
  assert.deepEqual(["03", "06", "09", "12"].map((m) => day(at(`1974-${m}-01T00:00:00Z`, SURE.season))), ["Spring 1974", "Summer 1974", "Autumn 1974", "Winter 1974"]);
  assert.equal(full(at("1974-01-01T00:00:00Z", SURE.about)), "About 1974");
});

test("in a shared album a photo stands under no surer a time than it is known", () => {
  const first = (sure) => under(at("1974-01-01T00:00:00Z", sure));
  assert.deepEqual([SURE.minute, SURE.day, SURE.month, SURE.year, SURE.about].map(first), ["January 1974", "January 1974", "January 1974", "1974", "1974"]);
  assert.deepEqual([under(at("1970-01-01T00:00:00Z", SURE.decade)), under(at("1974-06-01T00:00:00Z", SURE.season))], ["1970s", "Summer 1974"]);
});

test("the clock is the one where it was taken, and its zone is said", () => {
  // 18:02 in London is the next morning in Auckland
  const e = at("2025-12-25T18:02:00Z", 0, 13 * 60);
  assert.match(day(e), /26/);
  assert.match(full(e), /7:02.*\(\+13:00\)$/);
  assert.equal(zone(-210), "-03:30");
});
