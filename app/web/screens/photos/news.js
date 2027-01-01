// What is new in a shared album (docs/design/photos-shared-albums.md, News and What is
// new): since the person last looked, and its switch on this device
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/iconbutton.js";
import { invoke, fail } from "../../app.js";

const ask = (what, album, more) => invoke("photos", { action: { do: what, album, ...more } });

/** the album's switch: pressed while its news is said */
export function bell(album) {
  const b = el("c-iconbutton", { icon: "bell", label: "News from this album", disabled: true });
  const took = (r) => { b.pressed = r.on; b.disabled = false; };
  b.addEventListener("click", () => {
    const on = !b.pressed;
    b.pressed = on;
    ask("sharedNewsSet", album, { on }).then(took, (e) => { b.pressed = !on; fail(e); });
  });
  ask("sharedNews", album).then(took, fail);
  return b;
}

/** a card's few words for what is new in its album, or null */
export function card(n) {
  if (!n || !(n.first || n.photos + n.comments)) return null;
  if (n.first) return { text: "New", label: "New album" };
  const of = (x, one) => (x ? `${x} new ${one}${x === 1 ? "" : "s"}` : "");
  return { text: `${n.photos + n.comments} new`, label: [of(n.photos, "photo"), of(n.comments, "comment")].filter(Boolean).join(", ") };
}

// One visit to an album. What was new when it was opened, or came while it was
// on the screen, stays marked until the person leaves; on their devices it is
// looked at from now. `draw` is called when there is more of it; the album's
// page and its photos' are one visit, each with a `draw` of its own
export function visit(album, draw) {
  const now = { first: false, photos: new Set(), comments: new Set() };
  let over = false, asking = null;
  async function look() {
    // behind another window nobody sees it
    if (over || document.hidden) return;
    const n = await ask("sharedFresh", album);
    if (over || document.hidden || !n.marks.length) return;
    now.first ||= n.first;
    for (const id of n.photos) now.photos.add(id);
    for (const on of n.comments) now.comments.add(on);
    one.draw();
    await ask("sharedLooked", album, { marks: n.marks });
  }
  const read = () => (asking ??= look().catch(fail).finally(() => { asking = null; }));
  document.addEventListener("visibilitychange", read);
  const one = { now, read, draw, leave: () => { over = true; document.removeEventListener("visibilitychange", read); } };
  return one;
}
