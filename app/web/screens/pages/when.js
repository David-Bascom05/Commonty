// A date in a cell: `date`, its day (midnight in UTC, in ms), which is all that most
// have; `at`, the same day with a time or a reminder, and `until`, its end, both
// written as the dates in a text are (shared/editor/dates.js)
"use strict";

import { read, say, sayTime, write } from "../../shared/editor/dates.js";

const DAY = 86_400_000;
const iso = (ms) => new Date(ms).toISOString().slice(0, 10);
const msOf = (at) => Date.parse(`${read(at).day}T00:00:00Z`);

// what a cell holds for a start and an end, "" where there is none
export function whenOf(at, until = "") {
  const d = read(at);
  if (!d) return null;
  return d.time || d.before !== null || until ? { date: msOf(at), at, ...(until ? { until } : {}) } : { date: msOf(at) };
}
// whether it has more than a day (a list has an `at` too, every array's own)
export const isWhen = (v) => typeof v?.at === "string";
export const atOf = (v) => v?.at ?? (v?.date == null ? "" : iso(v.date));
// the last of its days, in ms
export const lastOf = (v) => (v?.until ? msOf(v.until) : v?.date);
// as it is read: "28 December 2026, 3:00 PM to 5:00 PM"
export function whenSeen(v) {
  if (!v?.until) return say(atOf(v));
  const a = read(v.at), b = read(v.until);
  return `${say(v.at)} to ${b.time && a.day === b.day ? sayTime(b.time) : say(v.until)}`;
}

const later = (at, by) => { const d = read(at); return write({ ...d, day: iso(msOf(at) + by * DAY) }); };
// so many days later, with all it says
export const moved = (v, by) => (v.at ? { date: v.date + by * DAY, at: later(v.at, by), ...(v.until ? { until: later(v.until, by) } : {}) } : { date: v.date + by * DAY });
// one of its ends ("a" or "b") so many days later; its end is never before its start
export function resized(v, end, by) {
  let at = atOf(v), until = v.until ?? write({ ...read(at), before: null });
  if (end === "a") at = later(at, by); else until = later(until, by);
  const start = write({ ...read(at), before: null });
  if (until < start) until = start;
  return whenOf(at, until === start ? "" : until);
}
