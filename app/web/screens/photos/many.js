// One thing done to photos (docs/design/photos-everyday.md), one or
// thousands: to Trash and back, a favourite, hidden. Said in a few words, with
// one Undo for just the photos it changed.
"use strict";

import "../../kit/button.js";
import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { invoke, toast, fail } from "../../app.js";

const ask = (action) => invoke("photos", { action });
// asked for so many at a time, so that it can be said how far it is
const AT_ONCE = 200;

const SAID = {
  trash: () => "moved to Trash", restore: () => "restored",
  favourite: (on) => (on ? "added to Favourites" : "taken out of Favourites"),
  hide: (on) => (on ? "hidden" : "no longer hidden"),
  archive: (on) => (on ? "archived" : "back in the timeline"),
};
// "Moved to Trash", "12 photos moved to Trash"
export function words(what, on, n) {
  const said = SAID[what](on);
  return n === 1 ? said[0].toUpperCase() + said.slice(1) : `${n.toLocaleString()} photos ${said}`;
}

// `what` (and `on`, or not) done to every one of them, `told(so many)` as it
// goes on, and said. What stopped it is said too, after what was done before
// it. `undoing()` as Undo is pressed; `undone(ids)` once they were taken back,
// `still()` when none was. Answers the ids really changed
export async function many(what, ids, { on = true, told = () => {}, undoing = () => {}, undone = () => {}, still = () => {} } = {}) {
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
  if (changed.length) offer(words(what, on, changed.length), word, { undoing, undone, still });
  if (error) fail(error);
  return changed;
}

// Undo beside the words; where it stopped half way it is there for the rest
export function offer(said, word, to) {
  toast(said, "", async () => {
    let back;
    to.undoing();
    try { back = await ask({ do: "undo", of: word }); } catch (e) { fail(e); to.still(); return; }
    if (back.error) { fail(back.error); offer(said, word, to); }
    if (back.changed.length) to.undone(back.changed); else to.still();
  });
}

// A download of several goes on behind the window: how far it is, a way to
// stop it, and at its end the files that were not saved. Followed again on
// coming back to a page that shows one
let going = false;
export function saver() {
  const box = el("div", { className: "ph-undo ph-saving", role: "status" });
  box.hidden = true;
  let shown = false;
  const end = () => { going = false; shown = false; };
  const look = async () => {
    let s;
    try { s = await ask({ do: "downloadState" }); } catch { end(); box.replaceChildren(); return; }
    if (!box.isConnected) { shown = false; return; }
    if (s.running) {
      box.hidden = false;
      box.replaceChildren(el("span", { text: `Saving ${s.done} of ${s.total}` }), el("c-button", { label: "Stop", size: "small", variant: "secondary", onclick: () => ask({ do: "downloadStop" }).catch(fail) }));
      setTimeout(look, 500);
      return;
    }
    end();
    if (s.failed?.length) {
      box.hidden = false;
      box.replaceChildren(el("span", { className: "names", text: `Not saved: ${s.failed.join(", ")}` }), iconButton("Close", "x", () => { box.hidden = true; }, { className: "ph-plain" }));
    } else {
      box.hidden = true;
      box.replaceChildren();
      toast(s.stopped ? `Stopped, ${s.saved} saved` : "Saved");
    }
  };
  const follow = () => { if (going && !shown) { shown = true; look(); } };
  // true once the person picked where they go
  const save = async (ids) => {
    try {
      const r = await ask({ do: "download", ids });
      if (r?.saved) { going = true; follow(); }
      return Boolean(r?.saved);
    } catch (e) { fail(e); return false; }
  };
  return { box, follow, save };
}
