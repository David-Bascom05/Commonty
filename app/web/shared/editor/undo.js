// Which edits one undo takes back together: what one key or click did at once,
// and words typed on without a pause
"use strict";
import { change } from "./take.js";

const PAUSE = 1000;
const LONGEST = 10_000;

export function steps(clock = () => performance.now(), soon = queueMicrotask) {
  // (never a number from before a lock or a new window)
  let n = Date.now(), at = null, together = false;
  // whether `now`, made of `was`, is typed on where the last letter went
  const on = (page, edit, was, now) => {
    if (!at || at.page !== page || at.do !== edit.do || at.block !== edit.block || at.text !== was) return false;
    const c = change(was, now);
    if (c.from > at.to || c.to < at.from) return false;
    // what is typed to find a kind in the "/" menu goes with the choice
    return /^\/\S*$/.test(was) || (clock() - at.last < PAUSE && clock() - at.began < LONGEST);
  };
  return {
    // the number of the step this edit is of; `was`: the text before it, when it is typed
    of(page, edit, was) {
      const now = edit.text ?? edit.title;
      const typed = was !== undefined && now !== undefined;
      const more = typed && on(page, edit, was, now);
      if (!together && !more) n++;
      // how the letter just typed is marked: the next one still goes on from it
      if (together && edit.do === "mark" && at) return n;
      if (!together) { together = true; soon(() => { together = false; }); }
      if (typed) {
        const c = change(was, now);
        at = { page, do: edit.do, block: edit.block, text: now, from: c.from, to: c.to + c.by, last: clock(), began: more ? at.began : clock() };
      } else at = null;
      return n;
    },
    // what comes now is a step of its own
    cut() { together = false; at = null; },
  };
}
