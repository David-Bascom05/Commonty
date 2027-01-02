// Text in the photo that is shown (docs/design/photos.md, Text in photos):
// the lines this device read, laid over it, and what fits them. Said to the
// viewer as any part of Photos says its own (one.js)
"use strict";

import { go, invoke } from "../../app.js";
import { openFit } from "../../fits.js";
import { adopt } from "../../kit/style.js";
import { near } from "../../shared/reading/lines.js";
import { addViewAct, drawAgain, onShown } from "./one.js";

adopt("ph-line", `
.ph-tile[data-says]::before { content: attr(data-says); position: absolute; inset: auto 0 0; padding: 5px 8px; background: rgba(15, 31, 51, .78); color: #fff; font: 500 12px/1.3 var(--sans); text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; z-index: 1; }
.ph-tile[data-says]:has(.ph-fav)::before { padding-left: 30px; }
.ph-tile > .ph-fav, .ph-tile > .ph-dur { z-index: 2; }
`);

let asked = null; // the photo shown, as its text was asked for
let lines = [];
let over = null;
let text = null; // its lines, over its picture
let seen = null;

const acts = {
  search: (t) => go("photos", { view: `search/${t}` }),
  open: openFit,
};

const clear = () => { text?.leave(); text = null; };
// the picture's box: another once it is drawn anew
function lay() {
  const box = document.querySelector(".ph-viewer .ph-stage .ph-pic");
  if (text && text.root.parentElement === box) return;
  clear();
  if (box && lines.length) text = over(box, lines, acts);
}

const taking = () => {
  const stage = document.querySelector(".ph-viewer .ph-stage");
  if (!stage || !lines.length) return;
  seen = new MutationObserver(lay);
  seen.observe(stage, { childList: true });
  lay();
};

onShown(async (one) => {
  clear();
  seen?.disconnect();
  const of = one && !one.readOnly && one.entry.media !== 1 ? `${one.id} ${one.entry.edit ?? ""} ${one.view}` : null;
  // drawn again, as for the button that is there only with a text
  if (of && of === asked) { taking(); return; }
  asked = of;
  lines = [];
  if (!of) return;
  let r;
  do {
    // (`soon`: what reads is being fetched)
    if (r) await new Promise((go) => { setTimeout(go, 2000); });
    if (asked !== of) return;
    // without its text the photo is as good
    try { r = await invoke("photos", { action: { do: "words", id: one.id, read: true, find: one.view.startsWith("search/") ? one.view.slice(7) : undefined } }); } catch (e) { console.info("photos: its text", e); return; }
  } while (r.soon);
  if (asked !== of || !r.lines?.length) return;
  lines = r.lines;
  if (!over) { // (the start has no need of it, nor of Translate)
    const [{ over: lay }, { translating }] = await Promise.all([import("../../shared/reading/over.js"), import("../../kit/translate.js")]);
    acts.words = translating(invoke);
    acts.words.ready(); // (the text does not wait for it)
    over = lay;
  }
  if (asked === of) drawAgain(one.id);
});

// The line a search found a photo by, on its tile: `row`'s tiles of the view `view`
export async function foundBy(view, row) {
  if (!view.startsWith("search/")) return;
  const find = view.slice(7), tiles = [...row.querySelectorAll(".ph-tile")].filter((t) => t.dataset.id);
  const { said } = await invoke("photos", { action: { do: "words", ids: tiles.map((t) => t.dataset.id), find } });
  for (const t of tiles) {
    const line = said[t.dataset.id];
    if (!line || t.dataset.says) continue;
    t.dataset.says = near(line, find);
    t.ariaLabel += `. It says: ${line}`;
  }
}

addViewAct({ title: "Select the text", icon: "text", views: ["timeline", "favourites", "search"], fits: () => lines.length > 0, does: () => { text?.all(); return false; } });
