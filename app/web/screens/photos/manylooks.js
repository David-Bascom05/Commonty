// One look on many photos at once (docs/design/photos.md, Filters: the spec):
// offered under what can be done with selected photos (acts.js). Each is saved
// as a copy, as the editor saves, and one Undo takes all those copies back.
"use strict";

import "../../kit/button.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { go, invoke, fail } from "../../app.js";
import { addAct } from "./acts.js";
import { offer } from "./many.js";
import { forgetMonths } from "./photos.js";
import { SIDE, lookTiles, readSheet } from "./looks.js";

const ask = (action) => invoke("photos", { action: { do: "filters", ...action } });
const AT_ONCE = 4; // each is drawn: so many, and it is said how far it is
const MOST = 1000;

// The photos one after another, `told(so many)`; what stopped it is said after
// what was done before it. `again()` once something changed
export async function giveLook(ids, look, told, again, stopped = () => false) {
  let word, error, n = 0;
  for (let i = 0; i < ids.length && !error && !stopped(); i += AT_ONCE) {
    told(i);
    try {
      const did = await ask({ many: ids.slice(i, i + AT_ONCE), look, ...(word ? { with: word } : {}) });
      n += did.changed.length;
      word = did.undo ?? word;
      error = did.error;
    } catch (e) { error = e; }
  }
  if (n) { again(); offer(n === 1 ? "A copy saved" : `${n.toLocaleString()} copies saved`, word, { undoing: () => {}, undone: again, still: again }); }
  if (error) fail(error);
  return n;
}

// true once they are saved, false when the person thought better of it
const choose = ({ entries, view, at }) => new Promise((answer) => {
  const stills = entries.filter((e) => e.media !== 1), ids = stills.map((e) => e.id);
  const px = Math.max(16, Math.min(192, Math.round(SIDE * devicePixelRatio)));
  let name = null, over = false, n = 0;
  const row = el("div", { className: "ph-looks", role: "toolbar", ariaLabel: "Looks" });
  const strong = el("c-slider", { label: "Strength", min: 0, max: 200, value: 100, reset: 100, format: (v) => `${v} %` });
  const again = () => { forgetMonths(); go("photos", { view, at }); };
  const save = el("c-button", { label: ids.length === 1 ? "Save a copy" : `Save ${ids.length.toLocaleString()} copies`, disabled: true, onclick: async () => {
    save.disabled = strong.disabled = true;
    for (const b of row.childNodes) b.disabled = true;
    n = await giveLook(ids, { name, strength: strong.value }, (i) => { if (i) save.label = `${i.toLocaleString()} of ${ids.length.toLocaleString()}`; }, again, () => over);
    p.close();
  } });
  const p = popup({ title: "Look", body: el("div", { className: "ph-many-looks" }, row, strong), foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), save],
    onclose: () => { over = true; answer(n > 0); } });
  ask({ id: ids[0], recipe: {}, side: px }).then(async ({ sheet, ...said }) => {
    const bits = await readSheet(sheet);
    row.replaceChildren(...lookTiles(said, bits, px, px, (to, b) => {
      name = to;
      for (const o of row.childNodes) o.ariaPressed = String(o === b);
      save.disabled = false;
    }).slice(1));
  }).catch((e) => { p.close(); fail(e); });
});

addAct({ title: "Look", icon: "filters", most: MOST, does: (what) => (what.entries.some((e) => e.media !== 1) ? choose(what) : false) });
