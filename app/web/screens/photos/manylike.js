// One photo's edit on many others (docs/design/photos.md, Adjust: the spec):
// offered under what can be done with selected photos (acts.js). Its light and
// colour go, its crop and what is drawn on it stay. Each is saved as a copy,
// and one Undo takes all those copies back.
"use strict";

import "../../kit/button.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { go, invoke, fail, toast } from "../../app.js";
import { addAct } from "./acts.js";
import { offer } from "./many.js";
import { forgetMonths } from "./photos.js";

const ask = (action) => invoke("photos", { action: { do: "like", ...action } });
const AT_ONCE = 4; // each is drawn: so many, and it is said how far it is
const MOST = 1000;
let taken = null; // the edit copied last
const stills = (entries) => entries.filter((e) => e.media !== 1);

// `recipe` on each, `told(so many)` as it goes on; what stopped it is said
// after what was done before it
export async function giveEdit(ids, recipe, told, again, stopped = () => false) {
  let word, error, n = 0;
  for (let i = 0; i < ids.length && !error && !stopped(); i += AT_ONCE) {
    told(i);
    try {
      const did = await ask({ many: ids.slice(i, i + AT_ONCE), recipe, ...(word ? { with: word } : {}) });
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
const paste = ({ entries, view, at }) => new Promise((answer) => {
  const ids = stills(entries).map((e) => e.id), recipe = taken;
  let over = false, n = 0;
  const again = () => { forgetMonths(); go("photos", { view, at }); };
  const save = el("c-button", { label: ids.length === 1 ? "Save a copy" : `Save ${ids.length.toLocaleString()} copies`, onclick: async () => {
    save.disabled = true;
    n = await giveEdit(ids, recipe, (i) => { if (i) save.label = `${i.toLocaleString()} of ${ids.length.toLocaleString()}`; }, again, () => over);
    p.close();
  } });
  const p = popup({ title: "Paste edit", className: "small", body: el("p", { className: "c-popup-text", text: "Light and colour. Crop, masks and markup stay as they are." }),
    foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), save], onclose: () => { over = true; answer(n > 0); } });
});

addAct({ title: "Copy edit", icon: "copy", most: 1, does: async ({ entries: [e] }) => {
  const { recipe } = e.media === 1 ? {} : await ask({ id: e.id });
  const some = recipe && (Object.keys(recipe.tools ?? {}).length || recipe.filter || ["brightness", "contrast", "warmth", "saturation"].some((k) => recipe[k]));
  if (!some) { toast("This photo has no light or colour edits"); return false; }
  taken = recipe;
  toast("Edit copied");
  return true;
} });
addAct({ title: "Paste edit", icon: "adjust", most: MOST, does: (what) => {
  if (!taken) { toast("Copy an edit first"); return false; }
  return stills(what.entries).length ? paste(what) : false;
} });
