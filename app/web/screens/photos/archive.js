// Archive (docs/design/photos-archive.md): what is done with selected photos,
// and photos leaving the grid with the press that moves them.
"use strict";

import { addAct } from "./acts.js";

// an entry's flag for one that is archived (commonty-photos-core, index.rs)
export const ARCHIVED = 16;
const kept = (entries) => entries.length > 0 && entries.every((e) => e.flags & ARCHIVED);
export const archiveWords = (entries) => (kept(entries) ? "Put back in the timeline" : "Archive");

addAct({ title: archiveWords, icon: "archive", bar: true, views: ["timeline", "favourites", "search", "archive"],
  does: ({ entries, move }) => move("archive", { on: !kept(entries) }) });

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
