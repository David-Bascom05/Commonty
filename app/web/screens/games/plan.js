// The words and times of a server's planned stops (schedule.js draws them)
"use strict";

export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const HOUR = 3600;
const YEARS = 5;

// from when on this device's clock is how many seconds east of UTC, for the
// next years: [[from, seconds], ...]. `east(t)` says it for one moment
export function clock(now, east = (t) => -60 * new Date(t * 1000).getTimezoneOffset()) {
  const start = Math.floor(now / HOUR) * HOUR - 2 * 24 * HOUR;
  const out = [[start, east(start)]];
  for (let t = start; t < start + YEARS * 366 * 24 * HOUR; t += 24 * HOUR) {
    let [from, until] = [t, t + 24 * HOUR];
    if (east(from) === east(until)) continue;
    // the minute it changes
    while (until - from > 60) {
      const half = from + Math.floor((until - from) / 120) * 60;
      if (east(half) === east(from)) from = half; else until = half;
    }
    out.push([until, east(until)]);
  }
  return out;
}

// "5", "5:30", "05.30" or "0530" as minutes after midnight, or null
export function minutes(text) {
  const m = /^(\d{1,2})(?:[:.]?(\d{2}))?$/u.exec(text.trim());
  const at = m && Number(m[1]) * 60 + Number(m[2] ?? 0);
  return m && Number(m[1]) < 24 && Number(m[2] ?? 0) < 60 ? at : null;
}
export const hhmm = (at) => `${String(Math.floor(at / 60)).padStart(2, "0")}:${String(at % 60).padStart(2, "0")}`;

export const daysOf = (days) => (days.length ? days.map((d) => DAYS[d]).join(", ") : "Every day");

// one more restart: the days of one at the same time go together, and every
// day holds them all
export function withRestart(all, day, at) {
  const same = all.find((r) => r.at === at);
  const days = day === null || same?.days.length === 0 ? [] : [...new Set([...(same?.days ?? []), day])].sort();
  const one = { days: days.length === 7 ? [] : days, at };
  return [...all.filter((r) => r !== same), one].sort((a, b) => a.at - b.at);
}

export const moment = (at) => new Date(at * 1000).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

// what everyone who plays there reads by its name
export function planned(s) {
  const p = s.planned;
  if (!p) return null;
  const why = (x) => (x.why ? `: ${x.why}` : "");
  if (p.off) return `Down until ${moment(p.off.until)}${why(p.off)}`;
  const n = p.next;
  if (!n) return null;
  if (n.kind === "down") return `Down from ${moment(n.at)} until ${moment(n.until)}${why(n)}`;
  return n.kind === "box" ? `Commonty restarts its box ${moment(n.at)}: back a few minutes later` : `Restarts ${moment(n.at)}`;
}
