// The map (docs/design/photos.md, Map): the fleet's own planet file, drawn by
// the vendored MapLibre with a Protomaps style in the app's palette. Tiles
// come from `photo:` (the device reads them from the boxes, checks them and
// keeps them sealed); Latin, Greek and Cyrillic glyphs ship with the app, the
// rest come the same way from the fleet's glyph pack. Photos with places are
// clusters: a tap zooms in, or opens the photos once they no longer split.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { noted, ready, side, tileBase } from "./photos.js";
import { land, layers } from "./mapstyle.js";
import { searched } from "./search.js";
import { pins, groupStrip } from "./mappins.js";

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
      if (path.startsWith("world/")) {
        if (made) phase("tile asked");
        const data = (await get(`${tileBase()}w/${path.slice(6)}`)) ?? empty();
        if (made) phase("tile here");
        return { data };
      }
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

const style = (lang) => fetch(`${VENDOR}protomaps/style-${lang}.json`).then((r) => { if (!r.ok) throw new Error("the map's style did not come"); return r.json(); });
const lang = () => (navigator.language.toLowerCase().startsWith("zh") ? "zh-Hans" : "en");

const GREEN = "#1D5C42";
// MapLibre's stylesheet weighs on every page's styling while it applies:
// only the map's own page lets it
let sheet = null;
export function styles(on) {
  sheet ??= document.head.appendChild(el("link", { rel: "stylesheet", href: `${VENDOR}maplibre/maplibre-gl.css`, media: "not all" }));
  sheet.media = on ? "all" : "not all";
}

// What a first look needs, all of it kept once asked for
let parts = null;
// when each part of a first look was there, for the walk's note
const phases = (window.__mapPhases = {});
const phase = (k) => { phases[k] ??= Math.round(performance.now()); };
// the newest first
const places = () => ready().then(() => invoke("photos", { action: { do: "places" } })).then((l) => {
  // with which edits each shows, noted now that it is fresh and not later:
  // one edited since would show as it was before
  noted(l.map(([id, , , , , edit]) => ({ id, edit })));
  return l.sort((a, b) => b[3] - a[3]);
});
export const status = () => ready().then(() => invoke("photos", { action: { do: "mapStatus" } }));
export function load() {
  phase("asked");
  parts ??= Promise.all([maplibre().then((m) => { phase("library"); m.prewarm(); return m; }), style(lang()).then((s) => { phase("style"); return s; })]).catch((e) => { parts = null; throw e; });
  return parts;
}
// Photos has nothing to do: the library and the style before the click, and
// the device's look for the fleet's planet
export function readyMap() {
  if (parts || made) return;
  styles(false);
  load().then(warm).catch(() => {}); // opening the map asks again, and says why it cannot
  status().then((st) => { planet = Boolean(st.planet); }, () => {}); // asked again when the map opens
}

// The first look of all at the graphics card holds the page up for longer than
// any after it: the driver starts, and what draws the land, the photos, their
// numbers and the names is built, each at its first use. Done now, on a small
// map nobody sees, a part at a time and only while the person does nothing;
// the map itself then only has to draw.
let warmed = false, warming = null;
async function warm([m, s]) {
  if (warmed || made) return;
  warmed = true;
  await quiet();
  document.createElement("canvas").getContext("webgl2")?.getExtension("WEBGL_lose_context")?.loseContext();
  await quiet();
  if (made) return;
  const box = el("div", { className: "ph-map-away", ariaHidden: "true" });
  box.style.width = box.style.height = "256px";
  document.body.append(box);
  // where the world has borders, seas and names
  const map = new m.Map({ container: box, style: land(s), center: [10, 45], zoom: 2, trackResize: false, attributionControl: false, interactive: false, fadeDuration: 0 });
  const over = new Promise((done) => map.once("remove", () => { warming = null; box.remove(); done(true); }));
  // whether the map is gone: the person was there first
  const drawn = () => Promise.race([over, new Promise((done) => map.once("idle", () => done(false)))]);
  warming = map;
  if (await drawn()) return;
  const near = [["", 48, 10], ["", 48.1, 10.1], ["", 40, 0]]; // a group and one alone
  const parts = { photos: () => { grouped(map, near); circles(map); }, numbers: () => counts(map), names: () => { for (const l of layers(s).words) map.addLayer(l, "photo-clusters"); } };
  for (const [name, add] of Object.entries(parts)) {
    await quiet();
    if (!warming) return;
    add();
    if (await drawn()) return;
    phase(`warm ${name}`);
  }
  map.remove();
  phase("warm");
}
// once the person has done nothing for a moment
const quiet = () => new Promise((done) => {
  const on = ["scroll", "wheel", "pointerdown", "keydown"], how = { capture: true, passive: true };
  let t = 0;
  const end = () => { for (const k of on) document.removeEventListener(k, again, how); done(); };
  const again = () => { clearTimeout(t); t = setTimeout(end, 200); };
  for (const k of on) document.addEventListener(k, again, how);
  again();
});

// The map there is: { map, box, places }. It outlives its page while Photos
// is used, out of the page, with the view as it was left
const KEPT = 5 * 60_000;
// `moved`: by the person, who wants to look there and not at all of it
let made = null, last = null, moved = false, planet = false, going = 0, sitting = 0, open = false;
export function letMapGo() {
  clearTimeout(going);
  sitting++;
  if (made) { made.map.remove(); made.away?.remove(); made = null; }
}
// never while it is the page the person is on
const letGoLater = () => { clearTimeout(going); if (!open) going = setTimeout(letMapGo, KEPT); };
// The pointer is on its way to the map: it starts out of sight, at the size
// it will have, so the click finds it drawn or nearly so
export function mapSoon() {
  if (made) return;
  phase("hover");
  const now = sitting;
  Promise.all([load(), places()]).then(([p, list]) => {
    const main = document.querySelector(".ph-main");
    if (made || now !== sitting || !main) return;
    const it = make(p, list), at = getComputedStyle(main);
    it.away = el("div", { className: "ph-map-away", ariaHidden: "true" }, it.box);
    it.away.style.width = `${main.clientWidth - parseFloat(at.paddingLeft) - parseFloat(at.paddingRight)}px`;
    document.body.append(it.away);
    made = it;
    phase("places");
    it.start();
    phase("made");
    letGoLater();
  }).catch(() => {}); // opening the map asks again, and says why it cannot
}
// the next look at the map is there: { center, zoom }
export function lookAt(at) { last = at; moved = true; made?.map?.jumpTo(at); }
// after a lock nothing of where the person looked is left either
export function forgetMap() { letMapGo(); warming?.remove(); last = null; moved = false; planet = false; sheet?.remove(); sheet = null; }

const points = (places) => ({
  type: "FeatureCollection",
  features: places.map(([id, lat, lon, taken, month], n) => ({ type: "Feature", properties: { id, taken, month, newest: n }, geometry: { type: "Point", coordinates: [lon, lat] } })),
});
// their data goes to the worker while the land is on its way: grouping
// thousands of places takes it a while
const grouped = (map, places) => { map.addSource("photos", { type: "geojson", cluster: true, clusterRadius: 48, clusterMaxZoom: 16, clusterProperties: { newest: ["min", ["get", "newest"]] }, data: points(places) }); };
function circles(map) {
  map.addLayer({ id: "photo-clusters", type: "circle", source: "photos", filter: ["has", "point_count"],
    paint: { "circle-color": GREEN, "circle-radius": ["step", ["get", "point_count"], 16, 10, 18, 100, 22], "circle-stroke-width": 2, "circle-stroke-color": "#FFFFFF" } });
  map.addLayer({ id: "photo-one", type: "circle", source: "photos", filter: ["!", ["has", "point_count"]],
    paint: { "circle-color": GREEN, "circle-radius": 8, "circle-stroke-width": 2, "circle-stroke-color": "#FFFFFF" } });
}
// one photo, and beside it those of its group, if it was opened from one
const openOne = (p, among) => go("photo", { id: p.id, month: p.month, view: "timeline", tapped: performance.now(), onMap: { among } });
// (`it`: the map as make() gives it)
function clusters(it) {
  const { map, box } = it;
  circles(map);
  const as = ([id, , , taken, month]) => ({ id, taken, month });
  const press = async (group, newest) => {
    const [, lat, lon] = it.places[newest];
    it.keep = group === null ? null : [lon, lat];
    if (group === null) { it.group(null); openOne(as(it.places[newest]), null); return; }
    const all = (await map.getSource("photos").getClusterLeaves(group, Infinity, 0)).map((f) => as(it.places[f.properties.newest]));
    it.group(all.sort((a, b) => b.taken - a.taken));
  };
  // a press on a circle whose picture is not there yet
  map.on("click", (e) => {
    const f = map.queryRenderedFeatures(e.point, { layers: ["photo-clusters", "photo-one"] })[0];
    if (f) press(f.properties.cluster ? f.properties.cluster_id : null, f.properties.newest).catch(fail);
  });
  const over = pins(map, box, { photo: (n) => it.places[n] && as(it.places[n]), open: (pin) => press(pin.group, pin.newest).catch(fail) });
  map.once("remove", () => over.leave());
}

// how many are in each: letters, so after the circles, which wait for none
function counts(map) {
  map.addLayer({ id: "photo-counts", type: "symbol", source: "photos", filter: ["has", "point_count"],
    layout: { "text-field": ["get", "point_count_abbreviated"], "text-font": ["Noto Sans Medium"], "text-size": 13, "text-overlap": "always" },
    paint: { "text-color": "#FFFFFF" } });
}

// the view that holds every photo with a place
function bounds(places) {
  let [w, s, e, n] = [180, 90, -180, -90];
  for (const [, lat, lon] of places) { w = Math.min(w, lon); e = Math.max(e, lon); s = Math.min(s, lat); n = Math.max(n, lat); }
  return [[w, s], [e, n]];
}

// The map over its box, with the view it had, or the one that holds every photo
function make([m, s], list) {
  const box = el("div", { className: "ph-map", role: "region", ariaLabel: "Map of photos with places" });
  // `look`: where the map starts, all of its photos if nobody has moved it yet
  const look = () => last ?? (list.length ? { bounds: bounds(list), fitBoundsOptions: { padding: 60, maxZoom: 12 } } : { center: [0, 20], zoom: 1.5 });
  return { box, places: list, style: s, from: null, drawn: false, shown: false, refit: false, onDrawn: null, away: null,
    // the size of its box; resizing empties the canvas, so it is drawn again
    // at once and no frame is blank
    size() {
      const { map } = this, c = map.getCanvas();
      const other = Math.abs(c.clientWidth - box.clientWidth) > 0.5 || Math.abs(c.clientHeight - box.clientHeight) > 0.5;
      if (!other) { this.refit = false; return; }
      // another shape than it had, and nobody moved it: all of them
      const wide = c.clientWidth, high = c.clientHeight;
      if (!moved && wide && (Math.abs(box.clientWidth - wide) > wide / 8 || Math.abs(box.clientHeight - high) > high / 8)) this.refit = Boolean(this.places.length);
      map.resize();
      if (this.refit) map.fitBounds(bounds(this.places), { padding: 60, maxZoom: 12, animate: false });
      // moved by hand it stays, with the group whose photos are under it
      else if (this.keep && !map.getBounds().contains(this.keep)) map.jumpTo({ center: this.keep });
      this.refit = false;
      if (map.isStyleLoaded() || this.drawn) map.redraw();
      // and once more when the page has settled: the window may have emptied it again
      requestAnimationFrame(() => { if (made === this && this.drawn) map.redraw(); });
    },
    // `then` once what `add` puts on the photos is drawn, or the map has
    // nothing left to do (it has no photos)
    next(add, then) {
      const { map } = this;
      let over = false;
      const go = () => { if (over) return; over = true; map.off("sourcedata", put); map.off("idle", go); if (made === this) then(); };
      const put = (e) => { if (e.tile && e.sourceId === "photos" && map.isSourceLoaded("photos")) { map.off("sourcedata", put); map.once("render", () => setTimeout(go)); } };
      add();
      map.on("sourcedata", put);
      map.on("idle", go);
    },
    // into the page, from out of sight or from the last visit
    show(holder, first) {
      clearTimeout(going);
      holder.append(box);
      this.away?.remove();
      if (!this.map) this.start();
      // as it is, at once; to its size when the page has settled (`seen`)
      else this.refit = Boolean(this.away && list.length && !last);
      this.away = null;
      if (!this.drawn) { this.onDrawn = first; return; }
      // a canvas put back into the page shows nothing until it is drawn anew
      this.map.once("render", () => requestAnimationFrame(first));
      this.map.redraw();
    },
    start() {
    warming?.remove();
    const map = new m.Map({
      container: box,
      // the land alone, on screen first; the rest once it is drawn
      style: land(s),
      maxZoom: 18,
      // sized below, a frame after its box: at once would be a loop of the observer's
      trackResize: false,
      // CJK from the glyph pack too, the same on every system
      localIdeographFontFamily: false,
      // MapLibre's own attribution writes markup from the style; the page draws its one line itself
      attributionControl: false,
      // numbers and names are put on the map once per fade at most: at the
      // usual 300 ms, those that just miss one stand there late
      fadeDuration: 100,
      ...look(),
    });
    this.map = map;
    let soon = 0;
    const seen = new ResizeObserver(() => { cancelAnimationFrame(soon); soon = requestAnimationFrame(() => { if (box.isConnected && !this.away) this.size(); }); });
    seen.observe(box);
    map.once("remove", () => { cancelAnimationFrame(soon); seen.disconnect(); });
    map.on("zoomend", () => { box.dataset.zoom = map.getZoom().toFixed(2); });
    // the photos after the land is on screen, and the rest of the map after
    // them: what draws each takes a while to build, and would hold up the
    // frame before it
    map.once("style.load", () => { grouped(map, this.places); phase("grouping"); });
    let whole = false;
    const rest = () => {
      if (whole || made !== this) return;
      whole = true;
      phase("photos");
      this.next(() => clusters(this), () => {
        phase("shown");
        counts(map);
        this.shown = true;
        toPlanet(this, planet);
      });
    };
    map.once("idle", rest); // also when no part of the land came
    const some = (e) => {
      if (!e.tile || e.sourceId === "photos") return;
      map.off("sourcedata", some);
      phase("tile");
      map.once("render", () => { phase("drawn"); this.drawn = true; this.onDrawn?.(); setTimeout(rest); });
    };
    map.on("sourcedata", some);
    map.on("movestart", (e) => { if (e.originalEvent) moved = true; });
    map.on("moveend", () => { if (!this.away && box.isConnected) last = { center: map.getCenter(), zoom: map.getZoom() }; });
    map.once("style.load", () => phase("styled"));
    // the graphics card took its memory back: made anew at the next look
    map.getCanvas().addEventListener("webglcontextlost", () => { if (made === this && !box.isConnected) letMapGo(); });
  } };
}
// what is drawn once the map settles: the clusters and single photos on screen, and the land
function settled(it) {
  it.map.once("idle", () => {
    it.box.dataset.drawn = it.map.queryRenderedFeatures({ layers: ["photo-clusters", "photo-one"] }).length;
    it.box.dataset.land = it.map.queryRenderedFeatures({ layers: ["world-earth", ...(it.from ? ["earth"] : [])] }).length;
    it.box.dataset.from = it.from ? "planet" : "world";
  });
}
// What goes over the land: the fleet's planet, or the rest of the world.
// The planet turned out to be there, or no longer: its layers put over the
// world's, or taken off, with everything drawn staying where it is
function toPlanet(it, has) {
  if (it.from === has || !it.shown) return;
  const was = it.from;
  it.from = has;
  const { map, style: s } = it;
  const { over, words } = layers(s);
  if (has) {
    map.addSource("protomaps", s.sources.protomaps);
    for (const l of over) map.addLayer(l, "photo-clusters");
    // the world's words stand until the planet's do
    map.once("idle", () => { if (it.from) for (const l of words) if (map.getLayer(l.id)) map.removeLayer(l.id); });
  } else {
    for (const l of words) if (!map.getLayer(l.id)) map.addLayer(l, "photo-clusters");
    if (was) {
      for (const l of over) map.removeLayer(l.id);
      map.removeSource("protomaps");
    }
  }
  settled(it);
}

export const photoMap = {
  frame: "app",
  service: "Photos",
  ...searched,
  // `group`: the photos of the group that was open, come back to
  render({ group = null } = {}) {
    const t0 = performance.now();
    window.__map = { first: -1 };
    phase("click");
    open = true;
    clearTimeout(going);
    styles(true);
    const count = el("span", { className: "ph-count" });
    const holder = el("div", { className: "ph-map-hold" });
    const says = (list) => { count.textContent = list.length === 1 ? "1 photo with a place" : list.length ? `${list.length.toLocaleString()} photos with places` : ""; };
    const zoomIn = el("button", { type: "button", ariaLabel: "Zoom in", text: "+", onclick: () => { moved = true; made?.map.zoomIn(); } });
    const zoomOut = el("button", { type: "button", ariaLabel: "Zoom out", text: "−", onclick: () => { moved = true; made?.map.zoomOut(); } });
    // the photos of a group under the map, or none
    let strip = null;
    const group_ = (all) => {
      strip?.leave();
      strip = all && groupStrip(all, { open: (p) => openOne(p, all), close: () => group_(null) });
      below.replaceChildren(...(strip ? [strip.el] : []));
    };
    this.ends = () => strip?.leave();
    // drawn: the first frame with any of the map on it
    const first = () => { if (window.__map.first < 0) window.__map.first = performance.now() - t0; };
    if (made) {
      says(made.places);
      // once the page it goes into is there, to have its size
      const it = made;
      it.group = group_;
      queueMicrotask(() => { if (made === it && page.isConnected) it.show(holder, first); });
      // photos added or taken away since
      places().then((list) => {
        if (!made || !page.isConnected || JSON.stringify(list) === JSON.stringify(made.places)) return;
        made.places = list;
        says(list);
        made.map.getSource("photos")?.setData(points(list));
        settled(made);
      }, fail);
    } else Promise.all([load(), places()]).then(([p, list]) => {
      if (!page.isConnected) return;
      says(list);
      made ??= make(p, list);
      made.group = group_;
      made.show(holder, first);
    }).catch(fail);
    // only what needs someone: a map the weekly check could not repair
    const below = el("div", { className: "ph-group-hold" });
    const head = el("div", { className: "ph-head" }, el("h1", { text: "Map" }), count);
    status().then((st) => {
      planet = Boolean(st.planet);
      if (made) toPlanet(made, planet);
    }, () => {});
    // the data's licence (ODbL), on the map, opened by the app at its one fixed address
    const osm = el("button", { type: "button", className: "ph-map-credit", text: "© OpenStreetMap",
      onclick: () => invoke("photos", { action: { do: "mapCopyright" } }).catch(fail) });
    const page = el("div", { className: "ph-page" }, side("map"), el("main", { className: "ph-main ph-main-map" }, head,
      el("div", { className: "ph-map-wrap" }, holder, el("div", { className: "ph-map-zoom" }, zoomIn, zoomOut), osm), below));
    if (group) group_(group);
    return page;
  },
  // kept a while, out of the page, for the way back
  leave() {
    this.ends?.();
    open = false;
    made?.map.stop();
    made?.box.remove();
    styles(false);
    letGoLater();
  },
};

// A small map to press a place on, in `box`: { show(place, fly), leave() }.
// `onpick`: where it was pressed
export async function pinMap(box, { at = null, onpick }) {
  const [m, s] = await load(), has = await status().then((st) => Boolean(st.planet), () => false);
  warming?.remove();
  styles(true);
  // the world built in has nothing to see closer by
  const near = has ? 11 : 5, look = (p) => ({ center: p ? [p.lon, p.lat] : [10, 25], zoom: p ? near : 1 });
  const map = new m.Map({ container: box, style: land(s), maxZoom: 18, attributionControl: false, localIdeographFontFamily: false, fadeDuration: 0, ...look(at) });
  const pin = (p) => ({ type: "FeatureCollection", features: p ? [{ type: "Feature", properties: {}, geometry: { type: "Point", coordinates: [p.lon, p.lat] } }] : [] });
  let now = at;
  map.once("style.load", () => {
    const { over, words } = layers(s);
    if (has) map.addSource("protomaps", s.sources.protomaps);
    for (const l of has ? over : words) map.addLayer(l);
    map.addSource("pin", { type: "geojson", data: pin(now) });
    map.addLayer({ id: "pin", type: "circle", source: "pin", paint: { "circle-color": GREEN, "circle-radius": 9, "circle-stroke-width": 3, "circle-stroke-color": "#FFFFFF" } });
    map.once("idle", () => { box.dataset.drawn = "1"; });
  });
  const show = (p, fly = true) => {
    now = p;
    map.getSource("pin")?.setData(pin(p));
    if (p && fly) map.jumpTo({ ...look(p), zoom: Math.max(map.getZoom(), near - 2) });
  };
  map.getCanvas().style.cursor = "crosshair";
  map.on("click", (e) => { const { lat, lng } = e.lngLat.wrap(); show({ lat, lon: lng }, false); onpick({ lat, lon: lng }); });
  return { show, zoom: (by) => (by > 0 ? map.zoomIn() : map.zoomOut()), leave: () => { map.remove(); if (!open) styles(false); } };
}
