// The map (docs/design/photos.md, Map): the fleet's own planet file, drawn by
// the vendored MapLibre with a Protomaps style in the app's palette. Tiles
// come from `photo:` (the device reads them from the boxes, checks them and
// keeps them sealed); Latin, Greek and Cyrillic glyphs ship with the app, the
// rest come the same way from the fleet's glyph pack. Photos with places are
// clusters: a tap zooms in, or opens the photos once they no longer split.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { ready, side, tileBase } from "./photos.js";

const VENDOR = new URL("../../vendor/", import.meta.url).href;
// the glyph ranges vendor/protomaps/fonts holds (Latin, Greek, Cyrillic, punctuation)
const SHIPPED = new Set(["0-255", "256-511", "512-767", "768-1023", "1024-1279", "1280-1535", "7680-7935", "7936-8191", "8192-8447", "8448-8703", "8704-8959"].map((r) => `${r}.pbf`));
// a fresh one each time: MapLibre hands the data to its worker, which leaves a shared one detached
const empty = () => new ArrayBuffer(0);

let lib = null;
function maplibre() {
  lib ??= import("../../vendor/maplibre/maplibre-gl.mjs").then((m) => {
    m.setWorkerUrl(`${VENDOR}maplibre/maplibre-gl-worker.mjs`);
    // cmap://tiles/z/x/y from the device; cmap://glyphs/... from the app, empty when a range is not shipped
    m.addProtocol("cmap", async (params, abort) => {
      const path = params.url.slice("cmap://".length);
      // a part no box could give is drawn empty, as one never made; only a leave stops the map
      const get = async (url) => {
        try { const r = await fetch(url, { signal: abort.signal }); return r.ok ? await r.arrayBuffer() : null; }
        catch (e) { if (abort.signal.aborted) throw e; return null; }
      };
      if (path.startsWith("tiles/")) return { data: (await get(`${tileBase()}t/${path.slice(6)}`)) ?? empty() };
      // the world built into the app, while the fleet has no planet
      if (path.startsWith("world/")) return { data: (await get(`${tileBase()}w/${path.slice(6)}`)) ?? empty() };
      // glyphs: Latin, Greek and Cyrillic ship with the app; every other script from the fleet's glyph pack
      const font = path.slice(7);
      // only a range the app ships is asked of its files (a missing one
      // answers with the page itself, which MapLibre cannot read)
      const shipped = SHIPPED.has(font.slice(font.lastIndexOf("/") + 1));
      return { data: (shipped ? await get(`${VENDOR}protomaps/fonts/${font}`) : null) ?? (await get(`${tileBase()}f/${font}`)) ?? empty() };
    });
    return m;
  }, (e) => { lib = null; throw e; });
  return lib;
}

const style = (lang) => fetch(`${VENDOR}protomaps/style-${lang}.json`).then((r) => r.json());
// The fleet's planet when it has one; else the world built into the app,
// zooms 0 to 4, which MapLibre draws on past 4 (map.rs, WORLD_ZOOM)
const WORLD_ZOOM = 4;
let planet = false;
function drawnFrom(s, fromPlanet) {
  const out = structuredClone(s);
  if (!fromPlanet) out.sources.protomaps = { ...out.sources.protomaps, tiles: ["cmap://world/{z}/{x}/{y}"], maxzoom: WORLD_ZOOM };
  return out;
}
const lang = () => (navigator.language.toLowerCase().startsWith("zh") ? "zh-Hans" : "en");

const GREEN = "#1D5C42";
let map = null;
// MapLibre's stylesheet only while the map is open: its many rules would
// otherwise weigh on every other page's styling
let sheet = null;
function styles() {
  sheet ??= document.head.appendChild(el("link", { rel: "stylesheet", href: `${VENDOR}maplibre/maplibre-gl.css` }));
}

function clusters(map, places) {
  map.addSource("photos", {
    type: "geojson",
    cluster: true,
    clusterRadius: 48,
    clusterMaxZoom: 16,
    data: {
      type: "FeatureCollection",
      features: places.map(([id, lat, lon, taken]) => ({ type: "Feature", properties: { id, taken }, geometry: { type: "Point", coordinates: [lon, lat] } })),
    },
  });
  map.addLayer({ id: "photo-clusters", type: "circle", source: "photos", filter: ["has", "point_count"],
    paint: { "circle-color": GREEN, "circle-radius": ["step", ["get", "point_count"], 16, 10, 18, 100, 22, 1000, 26], "circle-stroke-width": 2, "circle-stroke-color": "#FFFFFF" } });
  map.addLayer({ id: "photo-counts", type: "symbol", source: "photos", filter: ["has", "point_count"],
    layout: { "text-field": ["get", "point_count_abbreviated"], "text-font": ["Noto Sans Medium"], "text-size": 13, "text-overlap": "always" },
    paint: { "text-color": "#FFFFFF" } });
  map.addLayer({ id: "photo-one", type: "circle", source: "photos", filter: ["!", ["has", "point_count"]],
    paint: { "circle-color": GREEN, "circle-radius": 8, "circle-stroke-width": 2, "circle-stroke-color": "#FFFFFF" } });
  const source = map.getSource("photos");
  const open = (ids) => go("photo", { id: ids[0], view: "timeline", tapped: performance.now() });
  map.on("click", "photo-clusters", async (e) => {
    const f = e.features[0];
    const id = f.properties.cluster_id;
    const zoom = await source.getClusterExpansionZoom(id);
    if (zoom <= map.getMaxZoom() && zoom > map.getZoom()) { map.easeTo({ center: f.geometry.coordinates, zoom }); return; }
    const leaves = await source.getClusterLeaves(id, Infinity, 0);
    open(leaves.sort((a, b) => b.properties.taken - a.properties.taken).map((l) => l.properties.id));
  });
  map.on("click", "photo-one", (e) => open([e.features[0].properties.id]));
  for (const layer of ["photo-clusters", "photo-one"]) {
    map.on("mouseenter", layer, () => { map.getCanvas().style.cursor = "pointer"; });
    map.on("mouseleave", layer, () => { map.getCanvas().style.cursor = ""; });
  }
}

// the view that holds every photo with a place
function bounds(places) {
  let [w, s, e, n] = [180, 90, -180, -90];
  for (const [, lat, lon] of places) { w = Math.min(w, lon); e = Math.max(e, lon); s = Math.min(s, lat); n = Math.max(n, lat); }
  return [[w, s], [e, n]];
}

export const photoMap = {
  frame: "app",
  service: "Photos",
  render() {
    styles();
    const box = el("div", { className: "ph-map", role: "region", ariaLabel: "Map of photos with places" });
    const count = el("span", { className: "ph-count" });
    Promise.all([maplibre(), style(lang()), ready().then(() => invoke("photos", { action: { do: "places" } }))]).then(([m, s, places]) => {
      if (!box.isConnected) return;
      count.textContent = places.length === 1 ? "1 photo with a place" : places.length ? `${places.length.toLocaleString()} photos with places` : "";
      map = new m.Map({
        container: box,
        style: drawnFrom(s, planet),
        maxZoom: 18,
        // CJK from the glyph pack too, the same on every system
        localIdeographFontFamily: false,
        // MapLibre's own attribution writes markup from the style; the page draws its one line itself
        attributionControl: false,
        ...(places.length ? { bounds: bounds(places), fitBoundsOptions: { padding: 60, maxZoom: 12 } } : { center: [0, 20], zoom: 1.5 }),
      });
      const shown = map;
      shown.on("zoomend", () => { box.dataset.zoom = shown.getZoom().toFixed(2); });
      zoomIn.onclick = () => shown.zoomIn();
      zoomOut.onclick = () => shown.zoomOut();
      // the clusters on every style the map draws (the planet's, or the world's)
      shown.on("style.load", () => {
        clusters(shown, places);
        // what is drawn once the map settles: the clusters and single photos on screen, and the land
        shown.once("idle", () => {
          box.dataset.drawn = shown.queryRenderedFeatures({ layers: ["photo-clusters", "photo-one"] }).length;
          box.dataset.land = shown.queryRenderedFeatures({ layers: ["earth"] }).length;
          box.dataset.from = planet ? "planet" : "world";
        });
      });
      // the planet, once the device says the fleet has one (or no longer)
      seen = (has) => { if (has !== planet && map === shown) { planet = has; shown.setStyle(drawnFrom(s, has), { diff: false }); } };
      if (known !== undefined) seen(known);
    }).catch(fail);
    const head = el("div", { className: "ph-head" }, el("h1", { text: "Map" }), count, el("span", { className: "grow" }));
    // only what needs someone: a map the weekly check could not repair, and on the admin's computer a new version to sign
    const status = el("span", { className: "ph-map-sign" });
    head.append(status);
    const when = (v) => { v = String(v); return new Date(+v.slice(0, 4), +v.slice(4, 6) - 1, +v.slice(6, 8)).toLocaleDateString(undefined, { dateStyle: "medium" }); };
    let seen = null, known;
    const look = () => ready().then(() => invoke("photos", { action: { do: "mapStatus" } })).then((st) => {
      if (!page.isConnected) return;
      known = Boolean(st.planet);
      if (seen) seen(known); else planet = known;
      const parts = [];
      if (st.check?.bad) parts.push(el("span", { className: "ph-map-warn", text: `${st.check.bad.toLocaleString()} parts of the map are missing on every box` }));
      const v = st.verifying;
      if (v && v.ended === null) {
        parts.push(el("span", { text: `Checking the map of ${when(v.version)}: ${Math.floor((v.done * 100) / Math.max(v.of, 1))}%` }));
        setTimeout(look, 2000);
      } else if (v?.ended) {
        parts.push(el("span", { className: "ph-map-warn", text: `The map of ${when(v.version)} was not signed: ${v.ended}` }));
      } else if (v) {
        parts.push(el("span", { text: `The map of ${when(v.version)} is checked and signed` }));
      }
      // on the admin's computer: a new planet staged, checked here in full before it is signed
      if (st.sign && !(v && v.ended === null)) {
        const btn = el("button", { type: "button", className: "ph-btn primary", text: "Check and sign", onclick: async () => {
          btn.disabled = true;
          try { await invoke("photos", { action: { do: "mapSign", name: st.sign.name, digest: st.sign.digest } }); look(); } catch (e) { btn.disabled = false; fail(e); }
        } });
        parts.push(el("span", { text: `New map of ${when(st.sign.version)}, ${(st.sign.size / 1e9).toFixed(0)} GB` }), btn);
      }
      status.replaceChildren(...parts);
    }, () => {});
    look();
    // the data's licence (ODbL), on the map, opened by the app at its one fixed address
    const osm = el("button", { type: "button", className: "ph-map-credit", text: "© OpenStreetMap",
      onclick: () => invoke("photos", { action: { do: "mapCopyright" } }).catch(fail) });
    const zoomIn = el("button", { type: "button", ariaLabel: "Zoom in", text: "+" });
    const zoomOut = el("button", { type: "button", ariaLabel: "Zoom out", text: "−" });
    const page = el("div", { className: "ph-page" }, side("map"), el("main", { className: "ph-main ph-main-map" }, head,
      el("div", { className: "ph-map-wrap" }, box, el("div", { className: "ph-map-zoom" }, zoomIn, zoomOut), osm)));
    return page;
  },
  leave() { map?.remove(); map = null; sheet?.remove(); sheet = null; },
};
