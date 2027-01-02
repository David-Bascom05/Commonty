// One of the person's own photos, chosen over the editor's strip to stand
// behind the subject (docs/design/photos.md, Remove: the spec). Newest first, a
// month at a time. Hidden and Trash are not in this view.
"use strict";

import { el } from "../../kit/dom.js";
import { ownThumbs, squarePicture, tileUrl } from "./photos.js";

// `open`, `month`: what the device answers; `but`: the photo that is open itself
export async function others(but, chosen, open, month) {
  const grid = el("div", { className: "ph-others", role: "group", ariaLabel: "Photos" }), end = el("i");
  const o = await open();
  let next = 0, filling = false;
  const more = async () => {
    const m = o.summary[next++];
    if (!m) return false;
    const all = next === 1 && o.first ? o.first.entries : await month("timeline", m.month, m.count);
    for (const e of all) {
      if (e.media === 1 || e.id === but) continue;
      const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${new Date(e.taken).toLocaleDateString(undefined, { dateStyle: "medium" })}`, onclick: () => chosen(e.id) }); // a whole picture is the button: the kit has no tile
      squarePicture(ownThumbs, b, tileUrl(e.id), (img) => b.append(img));
      end.before(b);
    }
    return true;
  };
  grid.append(end);
  const near = new IntersectionObserver(async () => {
    if (filling) return;
    filling = true;
    try { while (grid.isConnected && end.getBoundingClientRect().top < grid.getBoundingClientRect().bottom + grid.clientHeight) if (!await more()) { near.disconnect(); if (!grid.querySelector("button")) grid.replaceChildren(el("span", { text: "No other photos" })); break; } } finally { filling = false; }
  }, { root: grid, rootMargin: "100%" });
  near.observe(end);
  return grid;
}
