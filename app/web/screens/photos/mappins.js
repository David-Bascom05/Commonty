// The photos on the map (map.js): each group and each one alone as a small
// picture, with how many there are, over the circles the map itself draws;
// and the photos of one group in a strip under the map.
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { thumb, ownThumbs, tileUrl, noted } from "./photos.js";
import { day } from "./said.js";
import { pinsOf } from "./pinsof.js";

const MOST = 200; // pictures on the map at once: those past it stay circles
const AT_ONCE = 60; // tiles put into the strip at a time

// `photo(n)`: the n-th photo there is, newest first; `open(pin)`: pressed
export function pins(map, over, { photo, open }) {
  const there = new Map(); // key -> { el, at }
  const draw = () => {
    if (!map.getSource("photos") || !map.isSourceLoaded("photos")) return place();
    const b = map.getBounds();
    const now = pinsOf(map.querySourceFeatures("photos").filter((f) => b.contains(f.geometry.coordinates)), MOST);
    for (const [key, t] of there) if (!now.has(key)) { t.el.remove(); there.delete(key); }
    for (const [key, pin] of now) if (!there.has(key)) {
      const p = photo(pin.newest);
      if (!p) continue;
      const b = el("button", { type: "button", className: "ph-pin", hidden: true, ariaLabel: pin.count === 1 ? "1 photo" : `${pin.count.toLocaleString()} photos`, onclick: () => open(pin) }, // a picture on the map, as a tile in the grid
        pin.count > 1 ? el("b", { ariaHidden: "true", text: pin.count > 999 ? `${Math.floor(pin.count / 1000)}k` : String(pin.count) }) : null);
      const t = { el: b, at: pin.at };
      there.set(key, t);
      over.append(b);
      noted([p]);
      // the circle under it stands till its picture is there. One of its own:
      // the map is out of the page while a photo is open, and a picture out of
      // the page is taken by whoever needs it
      thumb(ownThumbs, tileUrl(p.id), () => there.get(key) === t).then((img) => { if (img && there.get(key) === t) { b.prepend(img.cloneNode()); b.hidden = false; } });
    }
    place();
  };
  const place = () => { for (const t of there.values()) { const { x, y } = map.project(t.at); t.el.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`; } };
  map.on("render", draw);
  return { draw, leave() { map.off("render", draw); for (const t of there.values()) t.el.remove(); there.clear(); } };
}

// `photos`: those of the group, newest first; `open(photo)`, `close()`. `leave`: no
// more pictures are read for it
export function groupStrip(photos, { open, close }) {
  const row = el("div", { className: "ph-group-row", tabIndex: -1 });
  let n = 0, gone = false;
  const more = () => {
    for (const p of photos.slice(n, n += AT_ONCE)) {
      const b = el("button", { type: "button", className: "ph-group-tile", ariaLabel: `Photo, ${day(p)}`, onclick: () => open(p) }); // a tile, as in the grid
      row.append(b);
      noted([p]);
      thumb(ownThumbs, tileUrl(p.id), () => !gone).then((img) => { if (img) b.append(img.cloneNode()); });
    }
  };
  row.addEventListener("scroll", () => { if (n < photos.length && row.scrollLeft + 2 * row.clientWidth > row.scrollWidth) more(); }, { passive: true });
  const box = el("section", { className: "ph-group", ariaLabel: "Photos taken here" },
    el("div", { className: "ph-group-head" }, el("span", { text: `${photos.length.toLocaleString()} photos` }), iconButton("Close", "x", close)), row);
  more();
  return { el: box, leave() { gone = true; } };
}
