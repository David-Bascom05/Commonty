// What was done to a photo in the editor, step by step: each step the whole
// recipe as it then was, so any of them can be gone back to.
"use strict";

// no edit at all, and Reset
export const plain = () => ({ turns: 0, flip: false, straighten: 0, crop: null, brightness: 0, contrast: 0, warmth: 0, saturation: 0, filter: null, trim: null, markup: [] });
// (a mark turned away and back is off by the last bits of its sums: the same)
const said = (r) => JSON.stringify({ ...plain(), ...r }, (_, v) => (typeof v === "number" ? Math.round(v * 1e6) / 1e6 : v));
export const same = (a, b) => said(a) === said(b);

export function steps(first) {
  const all = [JSON.stringify(first)];
  let at = 0;
  const now = () => JSON.parse(all[at]);
  return {
    get canUndo() { return at > 0; },
    get canRedo() { return at < all.length - 1; },
    push(recipe) {
      const to = JSON.stringify(recipe);
      if (to === all[at]) return;
      all.splice(++at, all.length, to);
    },
    undo: () => (at > 0 ? (at--, now()) : null),
    redo: () => (at < all.length - 1 ? (at++, now()) : null),
  };
}
