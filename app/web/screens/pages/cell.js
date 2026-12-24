// One cell of a table: it shows what the person set at once, and what is saved
// again when that could not be, with the words so they can be typed again
"use strict";

const MOST = 200;

// `ask` saves a value, `show` puts one into the cell, `say` tells the person.
// Whether it was saved
export function cell(saved, ask, show, say) {
  let made = 0, at = 0;
  return async (value, text) => {
    const n = ++made;
    try {
      await ask(value);
      if (n > at) { at = n; saved = value; }
      return true;
    } catch (e) {
      say(`Not saved: ${text.length > MOST ? `${text.slice(0, MOST)}…` : text} (${e})`);
      // a newer one has its own answer
      if (n === made) show(saved);
      return false;
    }
  };
}
