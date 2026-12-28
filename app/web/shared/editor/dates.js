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

// a time as a person types it ("3:30 pm", "15.30", "9", "330p"): "15:30"; null: none there is
export function timeIn(text) {
  const m = /^(\d{1,2})[:.h ]?(\d\d)?\s*([ap])?\.?(?:m\.?)?$/i.exec(text.trim());
  if (!m) return null;
  const half = m[3]?.toLowerCase(), hour = Number(m[1]);
  if (half ? hour < 1 || hour > 12 : hour > 23) return null;
  if (Number(m[2] ?? 0) > 59) return null;
  return `${two(half ? (hour % 12) + (half === "p" ? 12 : 0) : hour)}:${m[2] ?? "00"}`;
}
export const sayTime = (time) => new Date(`2026-01-01T${time}:00`).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

// the days a word behind "@" may mean: { value, label (as it is written), hint }; an empty
// value asks for the day and a reminder. A weekday is the next one
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
export function daysFor(query, now = new Date()) {
  const q = query.trim().toLowerCase().replace(/^next /, "");
  if (q.length < 2) return [];
  const named = [["Today", 0], ["Tomorrow", 1], ["Yesterday", -1], ...DAYS.map((d, i) => [d, (i - now.getDay() + 7) % 7 || 7])];
  const out = named.filter(([w]) => w.toLowerCase().startsWith(q)).map(([w, by]) => ({ value: inDays(by, now), label: say(inDays(by, now)), hint: w }));
  return "reminder".startsWith(q) ? [...out, { value: "", label: "Date with a reminder", hint: "" }] : out;
}

// as it is written in the text
export function say(value) {
  const d = read(value);
  if (!d) return "";
  const day = at(d).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" });
  return d.time ? `${day}, ${sayTime(d.time)}` : day;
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
