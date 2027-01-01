// One thing done to photos (docs/design/photos.md, Everyday use), one or
// thousands: to Trash and back, a favourite, hidden. Said in a few words, with
// one Undo for just the photos it changed.
"use strict";

import { invoke, toast, fail } from "../../app.js";

const ask = (action) => invoke("photos", { action });
// asked for so many at a time, so that it can be said how far it is
const AT_ONCE = 200;

const SAID = {
  trash: () => "moved to Trash", restore: () => "restored",
  favourite: (on) => (on ? "added to Favourites" : "taken out of Favourites"),
  hide: (on) => (on ? "hidden" : "no longer hidden"),
};
// "Moved to Trash", "12 photos moved to Trash"
export function words(what, on, n) {
  const said = SAID[what](on);
  return n === 1 ? said[0].toUpperCase() + said.slice(1) : `${n.toLocaleString()} photos ${said}`;
}

// `what` (and `on`, or not) done to every one of them, `told(so many)` as it
// goes on, and said. What stopped it is said too, after what was done before
// it. `undone()` once it was taken back. Answers the ids really changed
export async function many(what, ids, { on = true, told = () => {}, undone = () => {} } = {}) {
  const changed = [];
  let word, error;
  for (let i = 0; i < ids.length && !error; i += AT_ONCE) {
    told(i);
    try {
      const did = await ask({ do: "many", what, on, ids: ids.slice(i, i + AT_ONCE), ...(word ? { with: word } : {}) });
      changed.push(...did.changed);
      word = did.undo ?? word;
      error = did.error;
    } catch (e) { error = e; }
  }
  if (changed.length) offer(words(what, on, changed.length), word, undone);
  if (error) fail(error);
  return changed;
}

// Undo beside the words; where it stopped half way it is there for the rest
function offer(said, word, undone) {
  toast(said, "", async () => {
    let back;
    try { back = await ask({ do: "undo", of: word }); } catch (e) { fail(e); return; }
    if (back.error) { fail(back.error); offer(said, word, undone); }
    if (back.changed.length) undone(back.changed);
  });
}
