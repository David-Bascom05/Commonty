// When the grid asks the device again while the library is still being read,
// and whether an empty view may yet fill. The answer is of one view: Trash can
// be empty for good while the library is read, so only `none`, the library
// itself having nothing yet, is asked on at once (the device holds that answer
// back for a second). Otherwise soon while things come, then ever more seldom.
"use strict";

const SOON = 2000, SELDOM = 60000;

export function asking() {
  let wait = 0, had = "";
  return {
    /// ms until the next ask after the answer `o`; 0, none
    next(o) {
      if (!o.reading) { wait = 0; had = ""; return 0; }
      if (o.none) return 100;
      const now = JSON.stringify([o.left, o.summary]);
      wait = now === had ? Math.min(2 * wait, SELDOM) : SOON;
      had = now;
      return wait;
    },
    /// whether an empty view says it is loading, not that it is empty
    loading: (o) => !!o.reading && !o.summary.length && (!!o.none || (!o.rests && wait <= 2 * SOON)),
  };
}
