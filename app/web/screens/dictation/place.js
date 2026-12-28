"use strict";

// How far a text is the same from its start, at most `most`
const same = (a, b, most) => { let n = 0; while (n < most && a[n] === b[n]) n++; return n; };

// The words said, in `field` (an input or a textarea): put where the cursor is the first time, and there again as they
// change. Their place moves with what the person writes before them, and all of that stays. `put` says false when the
// person sent them, took them out or changed them: they are the person's then. `end` when nothing more is said
export function placer(field) {
  // where the words are, and the whole text as it was then
  let at = null, was = "", theirs = false;
  // the person's edits since: each moves the words, or is in them
  const follow = () => {
    const now = field.value;
    if (!at || theirs || now === was) return;
    // the cursor stands behind what was typed, and before what is left of what was deleted
    const cursor = field.selectionEnd ?? now.length;
    let after = now.length - cursor;
    if (!was.endsWith(now.slice(cursor))) {
      after = 0;
      while (after < Math.min(was.length, now.length) && was.at(-1 - after) === now.at(-1 - after)) after++;
    }
    const from = same(was, now, Math.min(was.length, now.length) - after);
    const to = was.length - after;
    if (to <= at.from) at = { from: at.from + now.length - was.length, to: at.to + now.length - was.length };
    else if (from < at.to) theirs = true;
    was = now;
  };
  field.addEventListener("input", follow);
  const put = (words) => {
    follow();
    if (theirs) return false;
    const v = field.value;
    const from = at ? at.from : field.selectionStart ?? v.length;
    const to = at ? at.to : field.selectionEnd ?? from;
    const space = !at && from > 0 && !/\s$/.test(v.slice(0, from)) ? " " : "";
    field.setRangeText(space + words, from, to, field.selectionEnd === to ? "end" : "preserve");
    was = field.value;
    at = { from: from + space.length, to: to + was.length - v.length };
    field.dispatchEvent(new Event("input", { bubbles: true }));
    return true;
  };
  return { put, end: () => field.removeEventListener("input", follow) };
}
