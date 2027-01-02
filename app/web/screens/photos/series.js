// The timeline's closed series (docs/design/photos-similar.md): one tile with
// a small count for shots of one moment. Opened, they are all in a strip
// under the photo; another is put on top, one is taken out, and photos the
// person selects show as one.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";
import { addAct } from "./acts.js";
import { addViewAct, onShown } from "./one.js";
import { forgetMonths, ownThumbs, squarePicture, tileUrl } from "./photos.js";
import { adopt } from "../../kit/style.js";

adopt("photos-series", `
  .ph-of { position: absolute; right: 6px; top: 6px; min-width: 20px; box-sizing: border-box; text-align: center; padding: 1px 6px; border-radius: 6px; background: rgba(15, 31, 51, .7); color: #fff; font-size: 12px; font-weight: 600; pointer-events: none; }
  .ph-shots { position: absolute; inset: auto 0 0; z-index: 2; display: flex; justify-content: safe center; gap: 6px; padding: 10px calc(12px + var(--corner-w)) calc(10px + env(safe-area-inset-bottom, 0px)) 12px; overflow-x: auto; scrollbar-width: none; background: linear-gradient(transparent, var(--ph-shade)); }
  .ph-shots button { position: relative; flex: none; width: 56px; height: 56px; padding: 0; border: 2px solid transparent; border-radius: 8px; background: none; overflow: hidden; cursor: pointer; }
  .ph-shots button[aria-current] { border-color: #fff; }
  .ph-shots img, .ph-shots canvas { width: 100%; height: 100%; object-fit: cover; display: block; border-radius: 5px; }
  .ph-shots .icon { position: absolute; right: 3px; top: 3px; color: #fff; filter: drop-shadow(0 0 2px #000); }
  .ph-left:has(> .ph-shots) > .ph-zoom { bottom: 88px; }
  /* over the buttons at the foot, which are 60px high (shared/photo/viewer.css) */
  @media (max-width: 720px) { .ph-shots { bottom: calc(60px + env(safe-area-inset-bottom, 0px)); padding: 10px 12px; background: none; } .ph-left:has(> .ph-shots) > .ph-zoom { bottom: 148px; } }
`);

const ask = (action) => invoke("photos", { action });

// what is told of a tile that stands for more than itself, after the photo's own words
export const andSimilar = (e) => (e.of ? `, ${e.of.length} similar` : "");
// For photos.js: a tile of the grid that stands for more than itself
export function countOn(tile, e) {
  if (!e.of) return;
  // (no icon: masked ones slow a fast scroll)
  tile.append(el("span", { className: "ph-of", ariaHidden: "true", text: String(e.of.length) }));
}

// Where a photo stands, said by the person; the device tells the grid
async function stand(to, ids, said, then = () => {}) {
  const { was } = await ask({ do: "stand", to, ids });
  forgetMonths();
  then();
  toast(said, "", () => ask({ do: "stand", to: "as", was }).then(forgetMonths).catch(fail));
}

// an entry of the group that is open has the group; one of the grid says whom
// it shows for, and is on top
const inOne = (e) => Boolean(e.group || e.of);
const onTop = (e) => !e.group || e.group.top === e.id;
// the one on top shows for all, as the grid has it (leaves.js, every)
const top = (group, id) => {
  group.top = id;
  for (const e of group.entries) if (e.id === id) e.of = group.entries.map((x) => x.id); else delete e.of;
};

addAct({ title: "Show as one", icon: "copy", least: 2, views: ["timeline"],
  does: ({ ids }) => stand("together", ids, "Shown as one") });
addViewAct({ title: "Put on top", icon: "up", bar: true, views: ["timeline"], fits: ({ entry }) => inOne(entry) && !onTop(entry),
  does: ({ one }) => stand("top", [one.id], "Put on top", () => { top(one.entry.group, one.id); strip(one); }) });
addViewAct({ title: "Show by itself", icon: "photos", views: ["timeline"], fits: ({ entry }) => inOne(entry),
  does: ({ one }) => stand("out", [one.id], "Shows by itself", () => { const { media, w, h, month } = one.entry; go("photo", { view: one.view, id: one.id, month, media, w, h }); }) });
addViewAct({ title: "Compare", icon: "compare", bar: true, views: ["timeline"], fits: ({ entry }) => inOne(entry),
  does: ({ one, at }) => { const g = one.entry.group; go("photoCompare", { groups: [{ ids: g ? g.entries.map((e) => e.id) : one.entry.of, best: g?.top ?? one.id }], back: ["photos", { view: one.view, at }] }); } });

// The strip under the photo shown, for one of a group
let box = null, turn = 0;
onShown((one) => {
  const mine = ++turn;
  if (!one || one.view !== "timeline" || !inOne(one.entry)) { box?.remove(); box = null; return; }
  if (one.entry.group) { strip(one); return; }
  ask({ do: "series", id: one.id }).then((g) => {
    if (mine !== turn || !g) return;
    // the entry shown is the grid's own: that one stays in its place
    g.entries = g.entries.map((e) => Object.assign(e.id === one.id ? one.entry : e, { group: g, month: one.entry.month }));
    top(g, g.top);
    strip(one);
  }).catch(fail);
});
function strip(one) {
  const { group } = one.entry, left = document.querySelector(".ph-viewer .ph-left");
  if (!left) return;
  const was = box?.scrollLeft ?? 0;
  box?.remove();
  box = el("div", { className: "ph-shots", role: "group", ariaLabel: "Similar photos" }, ...group.entries.map((e, n) => {
    const b = el("button", { type: "button", // a whole picture is the button: the kit has no tile
      ariaLabel: `${n + 1} of ${group.entries.length}${e.id === group.top ? ", on top" : ""}`, onclick: () => { if (e.id !== one.id) one.swap(e); } });
    if (e.id === one.id) b.ariaCurrent = "true";
    squarePicture(ownThumbs, b, tileUrl(e.id), (img) => b.prepend(img.cloneNode()));
    if (e.id === group.top) b.append(icon("star", 14));
    return b;
  }));
  left.append(box);
  box.scrollLeft = was;
  box.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}
