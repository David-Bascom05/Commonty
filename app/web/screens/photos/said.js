// When a photo was taken, in the person's language and no surer than it is
// known (docs/design/photos.md, Dates and places: the spec): "June 1974",
// "About 1974", "1990s". `sure` and the headings' numbers are
// core/photos/core/src/dates.rs's
"use strict";

export const SURE = { minute: 0, day: 1, month: 2, season: 3, year: 4, about: 5, decade: 6 };
const SEASONS = ["Spring", "Summer", "Autumn", "Winter"];
const made = new Map();
const written = (d, o) => {
  const key = JSON.stringify(o);
  if (!made.has(key)) made.set(key, new Intl.DateTimeFormat(undefined, { ...o, timeZone: "UTC" }));
  return made.get(key).format(d);
};
// as the clock showed it where it was taken
const local = (e) => new Date((e.taken + (e.offset ?? 0) * 60) * 1000);
const monthOf = (d) => written(d, { month: "long", year: "numeric" });

// over the photos of one time: 197406, 197400 the year, 197421 to 197424 its
// spring to winter, 197050 the seventies
// (a search's last part has no number: what only looks like the words)
export function heading(m) {
  if (!m) return "Looks like this";
  const year = Math.floor(m / 100), part = m % 100;
  if (part === 0) return String(year);
  if (part === 50) return `${year}s`;
  if (part > 20) return `${SEASONS[part - 21]} ${year}`;
  return monthOf(new Date(Date.UTC(year, part - 1, 1)));
}
// its day, or the time it is known by
export function day(e) {
  const d = local(e), year = d.getUTCFullYear();
  switch (e.sure ?? 0) {
    case SURE.month: return monthOf(d);
    case SURE.season: return `${SEASONS[Math.floor(((d.getUTCMonth() + 10) % 12) / 3)]} ${year}`;
    case SURE.year: return String(year);
    case SURE.about: return `About ${year}`;
    case SURE.decade: return `${year}s`;
    default: return written(d, { day: "numeric", month: "long", year: "numeric" });
  }
}
// what it stands under where there is no heading's number of it (a shared album)
export const under = (e) => (e.sure === SURE.about ? String(local(e).getUTCFullYear()) : (e.sure ?? 0) >= SURE.season ? day(e) : monthOf(local(e)));
export const zone = (min) => `${min < 0 ? "-" : "+"}${String(Math.floor(Math.abs(min) / 60)).padStart(2, "0")}:${String(Math.abs(min) % 60).padStart(2, "0")}`;
// the same in little room, over the photo itself: "Mon, Nov 24, 2025, 16:12"
export function brief(e) {
  if (!Number.isFinite(e?.taken)) return "";
  return e.sure ? day(e) : written(local(e), { weekday: "short", month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit" });
}
// all that is told of a photo in one line, for who does not see it: "Video,
// 42 seconds, Nov 24, 2025, 16:12, New York, favourite: The boat"
export function told(e, town) {
  const long = e.media === 1 && e.duration ? Math.max(1, Math.round(e.duration / 1000)) : 0, m = Math.floor(long / 60), s = long % 60;
  const all = [e.media === 1 ? "Video" : "Photo", m && `${m} ${m === 1 ? "minute" : "minutes"}`, s && `${s} ${s === 1 ? "second" : "seconds"}`,
    e.sure ? day(e) : written(local(e), { month: "short", day: "numeric", year: "numeric", hour: "numeric", minute: "2-digit" }), town, e.flags & 1 ? "favourite" : ""].filter(Boolean).join(", ");
  const says = e.caption?.trim().replace(/\s+/g, " ") ?? "";
  return says ? `${all}: ${says.length > 200 ? `${says.slice(0, 200)}…` : says}` : all;
}
// and the time, with its zone where the clocks here showed another
export function full(e) {
  if (!Number.isFinite(e.taken)) return "";
  if (e.sure) return day(e);
  const elsewhere = -new Date(e.taken * 1000).getTimezoneOffset() !== (e.offset ?? 0);
  return `${day(e)}, ${written(local(e), { hour: "numeric", minute: "2-digit" })}${elsewhere ? ` (${zone(e.offset ?? 0)})` : ""}`;
}
