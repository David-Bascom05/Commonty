// The days of a month laid into the grid's rows (docs/design/photos.md, Where
// one is in time). Days with few photos share a row, each under its own
// heading; one with more than are left in the row begins a line of its own.
"use strict";

// `days`: [[day, how many], ...] as the month's photos stand. Each line: its
// days (`at`: the column one begins in) and its rows, by their places in the month
export function lines(days, cols) {
  const out = [];
  let start = 0, left = 0;
  for (const [day, n] of days) {
    if (n <= left) {
      const line = out.at(-1);
      line.days.push({ day, n, start, at: cols - left });
      line.rows[0].n += n;
      left -= n;
    } else {
      const rows = [];
      for (let i = 0; i < n; i += cols) rows.push({ start: start + i, n: Math.min(cols, n - i) });
      out.push({ days: [{ day, n, start, at: 0 }], rows });
      left = rows.length === 1 ? cols - n : 0;
    }
    start += n;
  }
  return out;
}

const named = new Intl.DateTimeFormat(undefined, { weekday: "short", month: "short", day: "numeric", timeZone: "UTC" });
export const dayName = (month, day) => named.format(Date.UTC(Math.floor(month / 100), (month % 100) - 1, day));
// today where the person is, as the device counts days: since 1970
export const today = (now = new Date()) => Math.floor((now.getTime() - now.getTimezoneOffset() * 60000) / 86400000);
