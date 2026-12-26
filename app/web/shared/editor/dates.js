// The day some words mean, with a time and when to remind of it: "2026-12-28",
// "2026-12-28T15:00", and either with "/60", so many minutes before
// (app/pages/src/pages_dates.rs). Times are those of the place the reader is in
"use strict";

const two = (n) => String(n).padStart(2, "0");
// a day without a time is reminded of in the morning
const MORNING = "09:00";

export function read(value) {
  const m = /^(\d{4}-\d\d-\d\d)(?:T(\d\d:\d\d))?(?:\/(\d{1,5}))?$/.exec(value ?? "");
  return m && { day: m[1], time: m[2] ?? "", before: m[3] === undefined ? null : Number(m[3]) };
}
export const write = ({ day, time, before }) => `${day}${time ? `T${time}` : ""}${before === null || before === undefined ? "" : `/${before}`}`;
export const dayOf = (d) => `${String(d.getFullYear()).padStart(4, "0")}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
export function inDays(by, from = new Date()) { const d = new Date(from); d.setDate(d.getDate() + by); return dayOf(d); }

const at = ({ day, time }) => new Date(`${day}T${time || MORNING}:00`);
// when it reminds, in ms; null: it does not
export function due(value) {
  const d = read(value);
  return d && d.before !== null ? at(d).getTime() - d.before * 60_000 : null;
}

// as it is written in the text
export function say(value) {
  const d = read(value);
  if (!d) return "";
  const day = at(d).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
  return d.time ? `${day}, ${at(d).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}` : day;
}

// how long before: for a date with a time, and for a day alone, which counts from its morning
const TIMED = [[0, "At that time"], [10, "10 minutes before"], [60, "1 hour before"], [1440, "1 day before"], [10080, "1 week before"]];
const DAILY = [[0, "That morning"], [1440, "The morning before"], [10080, "1 week before"]];
export function choices({ time, before }) {
  const all = time ? TIMED : DAILY;
  const other = before !== null && !all.some(([n]) => n === before) ? [[before, `${before} minutes before`]] : [];
  return [["", "No reminder"], ...all, ...other].map(([value, label]) => ({ value: String(value), label }));
}
export const reminds = (value) => { const d = read(value); return d && d.before !== null ? choices(d).find((c) => c.value === String(d.before)).label : ""; };
