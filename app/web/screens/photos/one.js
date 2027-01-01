// What the other parts of Photos add to the screen for one photo
// (docs/design/photos-everyday.md): rows of its details, and things to do
// with it. Each part's own file says its own once, as it is read, and nothing
// in viewer.js changes:
//   addFact({ name: "People", at: 50, shows: (d) => d.people?.join(", ") });
//   addViewAct({ title: "Play the moment", icon: "play", fits: (o) => o.entry.media === 4, does: ({ id }) => play(id) });
//   drawAgain(id) once what is stored of it has changed
// An act that is for many photos and for one alike is said once, in acts.js:
//   addAct({ ..., one: true })
"use strict";

import { el } from "../../kit/dom.js";
import { fail } from "../../app.js";
import { addAct } from "./acts.js";

const facts = new Map(); // name -> the row

// `name`: the word before it. Said again, the later one is the row;
// `at`: its place, in three columns beside each other where there is room.
//   What the photo is: under 20 (Taken 10, Albums 15) and 50 to 79; where it
//   is from: 40 to 49 (Place 40, Map 41); how it was made: Camera 20, Lens 21,
//   Size 30, and from 80 on (File 90);
// `shows(d, one)`: its text, or an element, from the photo's details as the
//   device gives them (`{ do: "details" }`). Nothing for no row. `one` is
//   { id, entry, view, album, readOnly }: the photo shown, as the grid has
//   it, and the album it was opened from, if it was from one;
// `late`: asked for only once the details are on the screen, for what has to
//   be read from the original; `shows` may then give a promise;
// `wide`: it has the column to itself, without the word before it;
// `act`: a button after it, { title, about, does(one, d) }: the word on it,
//   and what it does in full for who points at it. None where the photo is
//   only looked at, as from Files.
export function addFact({ name, at = 80, shows, late = false, wide = false, act = null }) {
  if (!name || typeof shows !== "function") throw new Error("a fact has a name and what it shows");
  facts.set(name, { name, at, shows, late, wide, act });
}

// `title`, `icon`, `views`, `bar` and `does` as addAct has them, for the photo
// in the viewer alone. With `one: true` in acts.js and here alike also:
// `fits(one)`: whether this photo has it at all;
// `on(one)`: whether it is on, for one that is switched;
// `key`: the key that does it, and the same press again is another;
// `does({ ids, entries, view, at, one })`: `one` is the photo shown, with
//   `one.away(what, on, ids)`: done to it, or to all of `ids` when it stands
//   for more than itself, as many.js does, said with its Undo, and the next
//   photo is shown, for what takes it out of this view;
//   `one.swap(entry)`: another photo shown in its place, as the grid would
//   have it. Previous and Next go on from there as before.
export const addViewAct = (act) => addAct({ ...act, one: true, many: false });

const column = (at) => (at < 20 || (at >= 50 && at < 80) ? 0 : at >= 40 && at < 50 ? 1 : 2);
// The details' rows, `first` over them. `leave` ends the waiting for those
// that are late
export function rows(d, one, first = null) {
  const columns = [0, 1, 2].map(() => el("div", { className: "ph-facts-part" }));
  const box = el("div", { className: "ph-facts" }, ...columns);
  if (first) columns[0].append(first);
  const put = (f, said) => {
    if (!said) return;
    const row = el("div", { className: "ph-fact", dataset: { at: String(f.at) } }, f.wide ? null : el("span", { text: f.name }), typeof said === "string" ? el("span", { text: said }) : said,
      f.act && !one.readOnly ? el("c-button", { label: f.act.title, title: f.act.about ?? "", size: "small", variant: "quiet", onclick: () => Promise.resolve().then(() => f.act.does(one, d)).catch(fail) }) : null);
    const part = columns[column(f.at)], after = [...part.children].find((r) => Number(r.dataset.at) > f.at);
    if (after) after.before(row); else part.append(row);
  };
  // one that fails is not there, and the rest stand
  const ask = (f) => { try { return f.shows(d, one); } catch (e) { console.info("photos: a fact", f.name, e); return null; } };
  const all = [...facts.values()], late = all.filter((f) => f.late);
  for (const f of all) if (!f.late) put(f, ask(f));
  let gone = false;
  const seen = new IntersectionObserver((at) => {
    if (!at.some((x) => x.isIntersecting)) return;
    seen.disconnect();
    for (const f of late) Promise.resolve(ask(f)).then((said) => { if (!gone) put(f, said); }, () => {}); // the original is out of reach: the rest of the details stand
  });
  if (late.length) seen.observe(box);
  return { el: box, leave() { gone = true; seen.disconnect(); } };
}

// Whoever wants to know which photo is shown: `f(one)` at each, also when it
// was drawn again, and `f(null)` once the viewer is left. Gives back what
// ends it
const told = new Set();
let now = null, draw = null;
export function onShown(f) { told.add(f); if (now) f(now); return () => told.delete(f); }
// The photo `id` is read again and drawn, with its details and those beside
// it, if it is the one shown. Without an id, whichever is
export function drawAgain(id) { if (draw && (id === undefined || now?.id === id)) draw(); }

// for viewer.js alone: the photo it shows, and how it is drawn again
export function shows(one, again = draw) {
  now = one;
  draw = one ? again : null;
  for (const f of told) try { f(one); } catch (e) { fail(e); }
}
