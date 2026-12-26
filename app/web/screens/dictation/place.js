"use strict";

// The words said, in `field` (an input or a textarea): put where the cursor is the first time, and there again as they
// change. What the person writes meanwhile stays. False: they were sent or taken out
export function placer(field) {
  let mine = "";
  return (words) => {
    const v = field.value;
    let from = mine ? v.indexOf(mine) : field.selectionStart ?? v.length;
    if (from < 0) return false;
    const to = mine ? from + mine.length : field.selectionEnd ?? from;
    const space = !mine && from > 0 && !/\s$/.test(v.slice(0, from)) ? " " : "";
    const last = field.selectionEnd === to;
    field.setRangeText(space + words, from, to, last ? "end" : "preserve");
    mine = words || mine;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    return true;
  };
}
