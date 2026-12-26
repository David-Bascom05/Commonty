// Reminders of the dates in Pages (docs/design/pages.md, Dates), said at the foot of the
// window whatever app is open in it. Pages is asked what there is to remind of; the time is
// kept here, as the clock is the reader's. What this device has said is one moment, `KEPT`:
// all that was due up to it. So one that came due behind the lock is said once, afterwards
"use strict";

import { due } from "./shared/editor/dates.js";

const KEPT = "commonty-reminded";
const EVERY = 15_000;
// one that came due longer ago is not said any more
const LATEST = 7 * 24 * 60 * 60_000;

// the reminders that came due after `from`, up to `now`, the first of them first
export const cameDue = (all, from, now) => all.map((r) => ({ ...r, at: due(r.date) }))
  .filter((r) => r.at !== null && r.at > Math.max(from, now - LATEST) && r.at <= now).sort((a, b) => a.at - b.at);

// `ask()`: { reminders, shut }, `shut` while no document is open; `say(r)` shows one;
// look() is to be called every now and then, changed() once something was written
export function reminders({ ask, say, clock = () => Date.now(), store = localStorage }) {
  let all = null, busy = false;
  const until = () => { try { return Number(store.getItem(KEPT)) || null; } catch { return null; } };
  const keep = (t) => { try { store.setItem(KEPT, String(t)); } catch { /* said again after a start */ } };
  let told = until();
  async function look() {
    if (busy) return;
    busy = true;
    try {
      const now = clock();
      // the first time on this device: from now on (and a clock put back is none ahead)
      if (told === null || told > now) keep(told = now);
      // as they are now, before one is said: its date may be another, or gone
      if (!all || cameDue(all, told, now).length) {
        const got = await ask();
        if (got.shut) return;
        all = got.reminders;
      }
      const come = cameDue(all, told, now);
      keep(told = now);
      come.forEach(say);
    } finally { busy = false; }
  }
  return { look, changed() { all = null; }, every: EVERY };
}
