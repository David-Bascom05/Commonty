// What was done to a photo in the editor, step by step: each step the whole
// recipe as it then was, so any of them can be gone back to.
"use strict";

// no edit at all, and Reset
export const plain = () => ({ turns: 0, flip: false, straighten: 0, crop: null, brightness: 0, contrast: 0, warmth: 0, saturation: 0, filter: null, trim: null, markup: [], tools: {} });
// (a mark turned away and back is off by the last bits of its sums: the same)
// (what the device answers has its fields in an order of its own)
const ordered = (v) => (v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v);
const said = (r) => JSON.stringify({ ...plain(), ...r }, (_, v) => (typeof v === "number" ? Math.round(v * 1e6) / 1e6 : ordered(v)));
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

// A thing that is on or off, pressed again while the last press is still on
// its way: what was wanted last is what is sent last, for the thing it was
// pressed on. `send` tells the device, `said` the person
export function presses(send, said, fail) {
  const wanted = new Map();
  let turn = Promise.resolve();
  return (thing, was) => {
    const on = !(wanted.get(thing) ?? was);
    wanted.set(thing, on);
    turn = turn.then(async () => {
      try {
        await send(thing, on);
        if (wanted.get(thing) === on) said(on);
      } catch (e) { fail(e); }
      if (wanted.get(thing) === on) wanted.delete(thing);
    });
    return turn;
  };
}
