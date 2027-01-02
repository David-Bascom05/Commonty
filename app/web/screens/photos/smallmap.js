// Where one photo was taken, on a small map in its details: the map's own
// land, drawn once the details are looked at and moved from photo to photo.
// A press opens the map itself there.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { WORLD_ZOOM, land, layers } from "./mapstyle.js";
import { load, status, styles, lookAt } from "./map.js";

const ZOOM = 11; // the town, where the fleet has the planet; else its part of the world
let it = null; // { box, map, land, at, zoom }

export function smallMap(place, called) {
  const at = [place.lon, place.lat];
  if (!it) {
    const mine = (it = { box: null, map: null, land: null, at, zoom: ZOOM });
    mine.land = el("div", { className: "ph-little-land", ariaHidden: "true" });
    mine.box = el("div", { className: "ph-little" });
    styles(true);
    Promise.all([load(), status()]).then(([[m, s], st]) => {
      if (it !== mine) return;
      if (!st.planet) mine.zoom = WORLD_ZOOM;
      // (no graphics card: the place stands there in words)
      mine.map = new m.Map({ container: mine.land, style: land(s), center: mine.at, zoom: mine.zoom, interactive: false, attributionControl: false, localIdeographFontFamily: false, fadeDuration: 0,
        // its picture is kept: this window forgets a canvas whose page moves
        canvasContextAttributes: { preserveDrawingBuffer: true }, trackResize: false });
      mine.sizes = new ResizeObserver(() => { mine.map.resize(); mine.map.redraw(); });
      mine.sizes.observe(mine.land);
      mine.map.once("idle", () => {
        if (it !== mine) return;
        const { over, words } = layers(s);
        if (st.planet) { mine.map.addSource("protomaps", s.sources.protomaps); for (const l of over) mine.map.addLayer(l); } else for (const l of words) mine.map.addLayer(l);
        mine.map.once("idle", () => { mine.box.dataset.drawn = "true"; });
      });
    }).catch((e) => { console.info("photos: the small map", e); if (it === mine) { mine.box.remove(); letSmallGo(); } });
  }
  it.at = at;
  it.map?.jumpTo({ center: at, zoom: it.zoom });
  it.box.replaceChildren(it.land, el("i", { className: "ph-little-dot" }),
    el("button", { type: "button", className: "ph-little-open", ariaLabel: called ? `${called} on the map` : "On the map", title: "Open the map", onclick: () => { lookAt({ center: at, zoom: it.zoom }); go("photoMap"); } }), // over all of the map
    // the data's licence (ODbL)
    el("button", { type: "button", className: "ph-map-credit", text: "© OpenStreetMap", onclick: () => invoke("photos", { action: { do: "mapCopyright" } }).catch(fail) })); // as on the map
  // a canvas put back into the page shows nothing until it is drawn anew
  requestAnimationFrame(() => it?.map?.redraw());
  return it.box;
}
// the viewer is left
export function letSmallGo() {
  if (!it) return;
  it.sizes?.disconnect();
  it.map?.remove();
  it = null;
  styles(false);
}
