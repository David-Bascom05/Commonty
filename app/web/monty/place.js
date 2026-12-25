"use strict";

// Where in the lower right corner he may be: up over a control that is there
// to stay, in past a scroll bar. Rectangles in and numbers out, so node tests
// run it; monty.js reads the page.

export const SIZE = 52;
export const STRIP = 24;
export const EDGE = 20;
const CLEAR = 8;

// how far above the end of the page's scroll bar its track ends: clear of him,
// with him `up` from his corner and the page ending `end` down the window
export function barEnd(height, end, up) {
  return Math.max(0, Math.round(end - (height - EDGE - SIZE - up - CLEAR)));
}

// `at(top)`: the tops of the controls found under him with his top there.
// Returns how far up he goes from his corner: 0 when nothing is in the way,
// or when there is no free place in the lower half
export function lift(height, at) {
  const base = height - EDGE - SIZE;
  let top = base;
  while (top > height / 2) {
    const under = at(top);
    if (!under.length) return base - top;
    // always on, however the page answers
    top = Math.min(top - 1, Math.floor(Math.min(...under)) - CLEAR - SIZE);
  }
  return 0;
}

// a control he would hide: not a row or a page-wide field, of which he
// covers a corner and the rest can still be pressed
export function hides(control, his) {
  const w = Math.min(control.right, his.right) - Math.max(control.left, his.left);
  const h = Math.min(control.bottom, his.bottom) - Math.max(control.top, his.top);
  if (w <= 0 || h <= 0) return false;
  return (w * h) / ((control.right - control.left) * (control.bottom - control.top)) > 0.1;
}

// the room a scroll bar needs at the window's edge: its own width, or for one
// drawn over the page (`thin`: a pointer can take it) what it widens to
export function gutter(bar, thin) {
  return bar > 0 ? Math.ceil(bar) : thin ? 14 : 0;
}
