// Photos leaving a view with the press that moves them, and which do
// (docs/design/photos-archive.md). No page is needed for any of it.
"use strict";

// an entry's flag for one that is archived (commonty-photos-core, index.rs)
export const ARCHIVED = 16;
export const kept = (entries) => entries.length > 0 && entries.every((e) => e.flags & ARCHIVED);
export const archiveWords = (entries) => (kept(entries) ? "Put back in the timeline" : "Archive");

// the photos entries stand for: a closed series (series.js) is all of its own
export const every = (entries) => entries.flatMap((e) => e.of ?? [e.id]);
// What to compare of those selected: several closed series one after another,
// each by itself; else all of them together
export const groupsOf = (entries) => (entries.length && entries.every((e) => e.of) ? entries.map((e) => ({ ids: e.of, best: e.id })) : [{ ids: every(entries) }]);

// whether photos are in this view still once that is done to them
export const stays = (what, view, on) => (what === "favourite" ? view !== "favourites" || on : what === "archive" && view !== "timeline" && view !== "archive");

// A view's months as they are once these photos left it, in the page alone:
// drawn in the same frame, before the device has written a thing. `months` is
// what the page has read of each (`${view}/${month}`). Answers the view's
// months, and what puts them back as they were
export async function without(months, view, summary, entries) {
  const gone = new Set(entries.map((e) => e.id)), had = new Map(), now = new Map();
  for (const m of new Set(entries.map((e) => e.month))) had.set(m, months.get(`${view}/${m}`));
  for (const [m, was] of had) {
    if (!was) continue; // read again when it is on screen
    const all = await was.p, left = all.filter((e) => !gone.has(e.id));
    now.set(m, { all, left });
    months.set(`${view}/${m}`, { count: left.length, p: Promise.resolve(left) });
  }
  // the days of a month follow its photos' order, so many each
  const days = (m, { all, left }) => {
    let at = 0;
    return m.days.map(([day, n]) => [day, all.slice(at, at += n).filter((e) => !gone.has(e.id)).length]).filter(([, n]) => n);
  };
  return {
    summary: summary.map((m) => { const n = now.get(m.month); return n ? { ...m, count: n.left.length, ...(m.days ? { days: days(m, n) } : {}) } : m; }).filter((m) => m.count),
    back: () => { for (const [m, was] of had) if (was) months.set(`${view}/${m}`, was); },
  };
}
