// Photos (docs/design/photos.md): the timeline, the viewer with details,
// editing, albums, Hidden and Trash. Instant by construction (Browsing):
// the index comes from this device, pictures from the `photo:` scheme (this
// device's disk or memory), tiles drawn only when decoded, a prefetch window
// ahead of the scroll that grows with its speed, and the screen picture of
// what opens already decoded. Nothing on screen waits on the network.
"use strict";

import "../../kit/pin.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast, when, status, take } from "../../app.js";
import { play as playVideo, ahead as videoAhead, hold as holdVideo, takeHeld as takeVideo, letGo as letVideosGo } from "./video.js";
import { photoMap } from "./map.js";
import { confirmPopup } from "../../kit/popup.js";
import { addedText } from "./added.js";
import { asking as asks } from "./asking.js";

// where the `photo:` scheme answers on this system (photo://localhost/ on
// Linux and Mac, http://photo.localhost/ on Windows and Android), under this
// unlocking's token: after a lock no old address shows anything
const scheme = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
let base = null;
let session = null;
export function ready() {
  session ??= invoke("photos", { action: { do: "session" } }).then((s) => { base = `${scheme}${s.token}/`; }, (e) => { session = null; throw e; });
  return session;
}
export function forgetSession() { letVideosGo(); session = null; base = null; warmedAt = -Infinity; ready_.clear(); months.clear(); views.clear(); viewBytes = 0; wanted = []; }
const hi = devicePixelRatio > 1.5;
// where the map's tiles are, under this opening's token (map.js)
export const tileBase = () => base;
export const tileUrl = (id) => `${base}${hi ? "g2" : "g"}/${id}`;
export const screenUrl = (id) => `${base}s/${id}`;
// a video's file, by ranges: its opening seconds from this device, the rest
// as it plays (photos.rs, video_bytes)
const videoUrl = (id) => `${base}m/${id}`;
// The videos on screen when the grid stops, readied to play before a tap
// (video.js, hold): each a paused player in the page, out of sight, that
// the viewer takes over.
const HELD_ON_SCREEN = 2;
let shelf = null;
// `ids` are the library's; `url` names a shared album's instead
function readyVideos(ids, url = videoUrl) {
  if (!base) return;
  if (!shelf?.isConnected) { shelf = el("div", { className: "ph-shelf", ariaHidden: "true" }); document.body.append(shelf); }
  if (!window.MediaSource) return;
  for (const id of ids.slice(0, HELD_ON_SCREEN).reverse()) {
    holdVideo(url(id), () => {
      const source = new MediaSource();
      const video = el("video", { className: "ph-video", playsInline: true, preload: "auto", src: URL.createObjectURL(source), dataset: { id } });
      shelf.append(video);
      return { video, source };
    });
  }
}

// What opening a photo shows: the screen picture fitted to the viewer's
// stage in device pixels (photos.css, .ph-stage), made by the device as a
// bitmap, so the window only copies pixels and draws them one for one.
const INFO = 340, BAR = 60, PAD_X = 16, PAD_T = 8, PAD_B = 20;
function stageBox() {
  const header = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--header")) || 0;
  const w = innerWidth - (innerWidth > 720 ? INFO : 0) - 2 * PAD_X;
  const h = innerHeight - header - BAR - PAD_T - PAD_B;
  return [Math.max(1, Math.round(w * devicePixelRatio)), Math.max(1, Math.round(h * devicePixelRatio))];
}
const viewUrl = (id) => { const [w, h] = stageBox(); return `${base}v/${w}x${h}/${id}`; };
// the device fits these to the viewer next, on its own threads, before
// anything asked earlier (photos_fit.rs)
function fitAhead(ids) {
  if (!ids.length) return;
  const [w, h] = stageBox();
  invoke("photos", { action: { do: "ahead", ids: ids.slice(0, 200), fit: `${w}x${h}` } }).catch(() => {});
}
// decoded pictures kept ready, the newest in, the oldest out
const ready_ = new Map();
const MOST_READY = 1200;
function decoded(url) {
  let p = ready_.get(url);
  if (p) { ready_.delete(url); ready_.set(url, p); return p; }
  const img = el("img", { decoding: "async", src: url });
  p = img.decode().then(() => img, () => null);
  ready_.set(url, p);
  while (ready_.size > MOST_READY) ready_.delete(ready_.keys().next().value);
  return p;
}

// The grid's pictures (photos.md, Browsing): each read, decoded and fitted
// to its tile's size in device pixels by a worker (tiles.js), off the
// page's thread, and drawn into a canvas of its own that keeps its pixels.
// An <img> the window had decoded was decoded again on the page's thread
// as it came on screen (WebKit lets go of small pictures' pixels and
// decodes them as it paints): 2.6 ms of every frame of a scroll, all of a
// frame on a laptop busy with builds (2026-12-19). At most DECODING_MOST
// at once, the most wanted first: what a tile waits on before what is read
// ahead, and a newer read-ahead drops what of the last still waits. Kept
// within a budget in bytes, the least recently wanted out first; one made
// for a tile at least three quarters the size asked serves (Home's guess at
// the grid, a window a little wider), else it is made again.
const tiles = new Map(); // url -> { p, key, url, px, urgent, waiting }
let tileBytes = 0;
const MOST_TILE_BYTES = 160 * 2 ** 20;
const DECODING_MOST = 6;
let waiting = [], decodingTiles = 0, jobs = 0;
const asked = new Map(); // job -> entry
let worker = null;
// where no worker can read the pictures (an engine without one, or that
// refuses its reads), the window decodes them as before
let noWorker = typeof Worker === "undefined" || typeof createImageBitmap === "undefined";
function tileWorker() {
  // the walk's way back to decoding on the page's thread, which
  // PhotosScrollLoad must tell apart (walk.rs)
  if (window.__walkTilesByWindow) return null;
  if (worker || noWorker) return worker;
  try {
    worker = new Worker(new URL("./tiles.js", import.meta.url));
    worker.onmessage = ({ data }) => {
      const r = asked.get(data.job);
      asked.delete(data.job);
      if (!r) return;
      if (data.cannot) { noWorker = true; worker?.terminate(); worker = null; for (const x of asked.values()) byWindow(x); asked.clear(); byWindow(r); return; }
      done(r, data.bitmap ? canvasOf(data.bitmap, r.px) : null);
    };
  } catch { noWorker = true; }
  return worker;
}
function canvasOf(bitmap, px) {
  const c = el("canvas", { width: px, height: px });
  // Android's web view was seen to paint nothing of a canvas the GPU keeps:
  // one that is read back stays in memory
  const flat = /Android/.test(navigator.userAgent) ? null : c.getContext("bitmaprenderer");
  if (flat) flat.transferFromImageBitmap(bitmap);
  else { c.getContext("2d", { willReadFrequently: true }).drawImage(bitmap, 0, 0); bitmap.close(); }
  return c;
}
// what the grid did, for the walk's PhotosScrollLoad: tiles the page's own
// thread decoded, the most decodes at once, draws, and videos read ahead
export const tileStats = { byPage: 0, inFlightMost: 0, draws: 0, videosAhead: 0 };
function byWindow(r) {
  tileStats.byPage++;
  const img = el("img", { decoding: "async", src: r.url });
  img.decode().then(() => img, () => null).then((got) => done(r, got));
}
function done(r, got) {
  decodingTiles--;
  if (!got && tiles.get(r.key) === r) { tiles.delete(r.key); tileBytes -= r.px * r.px * 4; }
  r.resolve(got);
  pumpTiles();
}
function tileEntry(url, px, urgent) {
  const key = url;
  let r = tiles.get(key);
  if (r && r.px * 4 < px * 3) {
    tiles.delete(key);
    tileBytes -= r.px * r.px * 4;
    // what waited on the small one gets the new one
    if (r.waiting) { waiting.splice(waiting.indexOf(r), 1); const small = r; queueMicrotask(() => small.resolve(tileEntry(url, px, small.urgent).p)); }
    r = null;
  }
  if (r) {
    tiles.delete(key);
    tiles.set(key, r);
    // wanted by a tile now: to the front
    if (urgent && r.waiting && !r.urgent) { r.urgent = true; waiting.splice(waiting.indexOf(r), 1); waiting.unshift(r); }
    return r;
  }
  r = { key, url, px, urgent, waiting: true };
  r.p = new Promise((y) => { r.resolve = y; });
  tiles.set(key, r);
  tileBytes += px * px * 4;
  if (urgent) waiting.unshift(r); else waiting.push(r);
  for (const [k, old] of tiles) {
    if (tileBytes <= MOST_TILE_BYTES || k === key) break;
    tiles.delete(k);
    tileBytes -= old.px * old.px * 4;
  }
  return r;
}
function pumpTiles() {
  while (decodingTiles < DECODING_MOST && waiting.length) {
    const r = waiting.shift();
    r.waiting = false;
    decodingTiles++;
    tileStats.inFlightMost = Math.max(tileStats.inFlightMost, decodingTiles);
    if (!tileWorker()) { byWindow(r); continue; }
    const job = ++jobs;
    asked.set(job, r);
    // the app's one message to a worker of its own (audit.rs, OWN_WORKER_CALLS)
    worker.postMessage({ job, url: r.url, px: r.px });
  }
}
// a tile's picture, `px` device pixels square: a canvas, an <img> where no
// worker could make one, or null when there is none to draw
function tilePicture(url, px) {
  const r = tileEntry(url, px, true);
  pumpTiles();
  return r.p;
}
// the tiles to read ahead, nearest first, in place of the last such list
function readAhead(urls, px) {
  const now = new Set(urls);
  waiting = waiting.filter((r) => r.urgent || now.has(r.key) || (tiles.get(r.key) === r && tiles.delete(r.key) && (tileBytes -= r.px * r.px * 4) && false));
  for (const u of urls) tileEntry(u, px, false);
  pumpTiles();
}
const tilePx = (cssPx) => Math.max(1, Math.round(cssPx * devicePixelRatio));

// Screen pictures decoded ahead, within a budget in bytes of decoded
// pixels: what is on screen and near it in the grid, the neighbours of the
// open photo. The least recently wanted go first.
const views = new Map(); // url -> { p, bytes }
let viewBytes = 0;
const MOST_VIEW_BYTES = Math.min(256, (navigator.deviceMemory ?? 8) * 32) * 2 ** 20;
function picture(id) {
  const url = viewUrl(id);
  let v = views.get(url);
  if (v) { views.delete(url); views.set(url, v); return v.p; }
  const [w, h] = stageBox();
  const img = el("img", { decoding: "async", src: url, alt: "" });
  v = { bytes: w * h * 4 };
  v.p = img.decode().then(() => { v.done = true; return img; }, () => { if (views.get(url) === v) { views.delete(url); viewBytes -= v.bytes; } return null; });
  views.set(url, v);
  viewBytes += v.bytes;
  for (const [k, old] of views) {
    if (viewBytes <= MOST_VIEW_BYTES || k === url) break;
    views.delete(k);
    viewBytes -= old.bytes;
  }
  return v.p;
}
// the photos to have ready, most wanted first: as many as the budget holds,
// a few decoding at once; a new list replaces what still waits
let wanted = [], decoding = 0;
function ahead(ids) {
  const [w, h] = stageBox();
  if (window.__photos) window.__photos.aheadSize = `${w}x${h}`;
  const fit = ids.slice(0, Math.max(1, Math.floor(MOST_VIEW_BYTES / (w * h * 4))));
  // those already decoded become the most recent, the most wanted last
  for (const id of [...fit].reverse()) { const u = viewUrl(id); const v = views.get(u); if (v) { views.delete(u); views.set(u, v); } }
  wanted = fit.filter((id) => !views.has(viewUrl(id)));
  pump();
}
function pump() {
  while (decoding < 2 && wanted.length) {
    decoding++;
    picture(wanted.shift()).finally(() => { decoding--; pump(); });
  }
}
// a picture shown at its own size in device pixels
function oneForOne(img) {
  img.style.width = `${img.naturalWidth / devicePixelRatio}px`;
  img.style.height = `${img.naturalHeight / devicePixelRatio}px`;
  return img;
}

// view/month -> { count, p }: a month read again when the summary counts
// it differently (photos added or taken away meanwhile, an import under
// way), so its rows never show empty places
const months = new Map();
function month(view, m, count) {
  const key = `${view}/${m}`;
  const had = months.get(key);
  if (had && (count === undefined || had.count === count)) return had.p;
  const p = invoke("photos", { action: { do: "month", view, month: m, dpr: devicePixelRatio } });
  // a month that could not be read is asked again next time
  const kept = { count, p: p.catch((e) => { if (months.get(key) === kept) months.delete(key); throw e; }) };
  months.set(key, kept);
  return kept.p;
}
export function forgetMonths() { months.clear(); opens.clear(); }
// the last answer to "open", by view: the grid is drawn from it at once
// while the device answers again
const opens = new Map();
// what an "open" waits before the page says the device is busy
const SLOW_OPEN = 1500;

// Home readies the timeline's first screen of tiles, decoded, so Photos
// opens drawn from pictures already here (at most once a minute)
let warmedAt = -Infinity;
export function warm() {
  if (performance.now() - warmedAt < 60_000) return;
  warmedAt = performance.now();
  invoke("photos", { action: { do: "open", view: "timeline", dpr: devicePixelRatio } }).then((o) => {
    if (!base) { base = `${scheme}${o.token}/`; session = Promise.resolve(); }
    const cols = Math.max(3, Math.floor(innerWidth / (innerWidth < 600 ? 110 : 180)));
    const rows = Math.ceil(innerHeight / (innerWidth < 600 ? 110 : 180)) + 1;
    const px = tilePx(Math.floor((innerWidth - 4 * (cols - 1)) / cols));
    const first = (o.first?.entries ?? []).slice(0, cols * rows);
    for (const e of first) if (e.tile !== false) tilePicture(tileUrl(e.id), px);
    // and what the first opening would otherwise load on the page's own
    // thread, from disk: the words for dates (a month's heading) and the
    // window's media engine, by readying the first video on screen as the
    // grid would (readyVideos). After a moment, so Home draws first
    monthName(202001);
    const video = first.find((e) => e.media === 1);
    const at = base;
    if (video) setTimeout(() => { if (base === at) readyVideos([video.id]); }, 500);
  }, () => { warmedAt = -Infinity; });
}

// Words on a photo drawn by this device's renderer (photos-render, layer),
// the one its export uses, so the editor shows exactly what saving makes on
// every window engine: the words alone, laid over the editor's canvas. A
// layer not made yet is asked for and `then` called once it is
const layers = new Map(); // what and where -> { canvas, left, top } | null | "asked"
const MOST_LAYERS = 32;
function wordsLayer(text, x, y, px, color, then) {
  const key = JSON.stringify([text, x, y, px, color]);
  const had = layers.get(key);
  if (had !== undefined) return had === "asked" ? null : had;
  layers.set(key, "asked");
  while (layers.size > MOST_LAYERS) layers.delete(layers.keys().next().value);
  window.__wordsAsked = (window.__wordsAsked ?? 0) + 1;
  const asked = performance.now();
  invoke("photos", { action: { do: "textLayer", text, x, y, px } }).then((l) => {
    window.__wordsMs = performance.now() - asked;
    window.__wordsRenderMs = (l.renderUs ?? 0) / 1000;
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
    const cover = Uint8Array.from(atob(l.cover), (c) => c.charCodeAt(0));
    let made = null;
    if (l.width && l.height) {
      const d = new ImageData(l.width, l.height);
      for (let i = 0; i < cover.length; i++) { d.data[4 * i] = r; d.data[4 * i + 1] = g; d.data[4 * i + 2] = b; d.data[4 * i + 3] = cover[i]; }
      const canvas = el("canvas", { width: l.width, height: l.height });
      canvas.getContext("2d").putImageData(d, 0, 0);
      made = { canvas, left: l.left, top: l.top };
    }
    layers.set(key, made);
    then();
  }).catch((e) => { layers.delete(key); fail(e); }).finally(() => { window.__wordsDrawn = (window.__wordsDrawn ?? 0) + 1; });
  return null;
}

const monthName = (m) => new Date(Math.floor(m / 100), (m % 100) - 1, 1).toLocaleDateString(undefined, { month: "long", year: "numeric" });

const VIEWS = [
  { key: "timeline", label: "Photos", icon: "photos" },
  { key: "favourites", label: "Favourites", icon: "check" },
  { key: "albums", label: "Albums", icon: "folder" },
  { key: "map", label: "Map", icon: "globe" },
  { key: "hidden", label: "Hidden", icon: "lock" },
  { key: "trash", label: "Trash", icon: "trash" },
  { key: "import", label: "Import", icon: "down", monty: "photos.import-tab" },
  { key: "settings", label: "Backup and Trash", icon: "upload" },
];

// Hidden (photos.md, Browsing): opened only after the device's own check,
// asked for here on the page, and locked again once the person leaves
// Hidden and its photos
let hiddenOpen = false;
let inHidden = false;
function leftHidden() {
  inHidden = false;
  setTimeout(() => {
    if (inHidden || !hiddenOpen) return;
    hiddenOpen = false;
    invoke("photos", { action: { do: "closeHidden" } }).then(() => { window.__hiddenClosed = true; }, () => {});
  }, 0);
}
// Behind the PIN: a grid of made-up, blurred shapes, the timeline's
// rhythm and nothing of what Hidden holds
const VEIL = [["#16304F", "#8FB3D9", "#E0A21B"], ["#1D5C42", "#B9D3C2", "#F4E3B5"], ["#0F1F33", "#4E6E91", "#D98E5F"],
  ["#123D2B", "#7FA88F", "#E9D7A6"], ["#1D4470", "#C7D8EA", "#F2C46B"], ["#3B433E", "#A9B4AC", "#E8C9A8"]];
function veil(count) {
  let seed = 7;
  const next = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
  const grid = el("div", { className: "ph-veil", ariaHidden: "true" });
  for (let i = 0; i < count; i++) {
    const [deep, mid, light] = VEIL[Math.floor(next() * VEIL.length)];
    const t = el("span");
    t.style.setProperty("--deep", deep);
    t.style.setProperty("--mid", mid);
    t.style.setProperty("--light", light);
    t.style.setProperty("--x", `${Math.round(20 + next() * 60)}%`);
    t.style.setProperty("--y", `${Math.round(25 + next() * 45)}%`);
    t.style.setProperty("--h", `${Math.round(45 + next() * 30)}%`);
    grid.append(t);
  }
  return grid;
}

function hiddenAsk(nav) {
  const show = el("button", { type: "button", className: "ph-btn primary", text: "Unlock", onclick: async () => {
    show.disabled = true;
    try {
      await invoke("photos", { action: { do: "openHidden" }, pin: status.needsPin ? take("hidden-pin") : null });
      hiddenOpen = true;
      go("photos", { view: "hidden" });
    } catch (e) { fail(e); show.disabled = false; }
  } });
  const ask = el("section", { className: "ph-ask", role: "dialog", ariaModal: "true", ariaLabelledby: "hidden-title" },
    el("span", { className: "ph-ask-lock" }, icon("lock", 22)),
    el("h2", { id: "hidden-title", text: "Hidden photos" }),
    status.needsPin ? el("c-pin", { id: "hidden-pin", label: "Device PIN" }) : null, show);
  ask.addEventListener("keydown", (e) => { if (e.key === "Enter") show.click(); });
  // a device whose check needs no PIN typed here (a phone asks itself) opens
  // at once; the button is for asking again
  show.disabled = !status.needsPin;
  invoke("photos", { action: { do: "openHidden" }, pin: null }).then(() => { hiddenOpen = true; if (ask.isConnected) go("photos", { view: "hidden" }); }, () => { show.disabled = false; });
  setTimeout(() => ask.querySelector("c-pin")?.focus(), 0);
  return el("div", { className: "ph-page ph-hidden-ask" }, nav, el("main", { className: "ph-main ph-locked" }, veil(60), ask));
}

export function side(at) {
  const nav = el("c-sidenav", { className: "ph-nav", dataset: { monty: "photos.nav" } });
  nav.tabs = VIEWS;
  nav.active = at;
  nav.addEventListener("change", async (e) => {
    const v = e.detail;
    if (v === "albums") return go("photoAlbums");
    if (v === "map") return go("photoMap");
    if (v === "settings") return go("photoSettings");
    if (v === "import") return go("photoImport");
    go("photos", { view: v });
  });
  return nav;
}

// The timeline: rows of square tiles, months as headers. Only rows near the
// screen are in the page; tiles appear when their picture is decoded.
export const photos = {
  frame: "app",
  service: "Photos",
  render(p) {
    const view = p.view ?? "timeline";
    photos.leave = leftHidden;
    if (view === "hidden" && !hiddenOpen) return hiddenAsk(side("hidden"));
    inHidden = view === "hidden";
    const scroller = el("div", { className: "ph-scroll", tabIndex: 0 });
    const sizer = el("div", { className: "ph-sizer" });
    scroller.append(sizer);
    const title = { timeline: "Photos", favourites: "Favourites", hidden: "Hidden", trash: "Trash" }[view];
    const add = el("button", { type: "button", className: "ph-btn primary", text: "Add photos", onclick: async () => {
      try { const r = await invoke("photos", { action: { do: "add" } }); if (!r.length) return; forgetMonths(); toast(...addedText(r)); go("photos", { view }); } catch (e) { fail(e); }
    } });
    const empty = view === "trash" ? el("button", { type: "button", className: "ph-btn", text: "Empty Trash", dataset: { monty: "photos.empty-trash" }, onclick: () => confirmPopup({
      title: "Empty Trash?", text: "Every photo in Trash is deleted for good. This can't be undone.", yes: "Delete for good",
      onyes: async () => {
        try { await invoke("photos", { action: { do: "emptyTrash" } }); forgetMonths(); go("photos", { view }); } catch (e) { fail(e); }
      } }) }) : null;
    const count = el("span", { className: "ph-count" });
    const head = el("div", { className: "ph-head" }, el("h1", { text: title }), count, el("span", { className: "grow" }), empty, view === "timeline" ? add : null);
    // quiet word on the page when the device is slow or could not answer:
    // the grid stays as it was
    const note = el("span", { className: "ph-note", role: "status" });
    head.insertBefore(note, head.querySelector(".grow"));
    const page = el("div", { className: "ph-page ph-timeline" }, side(view), el("main", { className: "ph-main" }, head, scroller));

    let layout = []; // { top, height, kind: "head"|"row", month, start, label }
    let tile = 0, cols = 1;
    const GAP = 4, HEAD = 44;
    let summary = [];
    const rows = new Map(); // index -> element
    const began = performance.now();
    // readying: screen pictures still to decode; aheadAt, scrolledAt and
    // resizedAt say whether the grid has asked for them since it last moved
    // or changed size (the walk's PhotoOpen taps once the grid has made
    // ready what it shows)
    window.__photos = { first: -1, drawMax: 0, blank: 0, opened: -1, asked: 0, ahead: -1, gap: 0,
      aheadAt: -1, scrolledAt: -1, resizedAt: -1, readying: () => decoding + wanted.length };
    // the longest the page went without a frame before the first paint: the
    // window busy elsewhere, as against pictures slow to come
    let frame = began;
    const watch = (t) => { window.__photos.gap = Math.max(window.__photos.gap, t - frame); frame = t; if (window.__photos.first < 0) requestAnimationFrame(watch); };
    requestAnimationFrame(watch);
    let lastTop = 0, lastT = performance.now(), speed = 0;
    // the scroller as the last frame read it, once: reading it again after
    // the page changed would lay the page out again in the middle of a frame
    const at = { top: 0, h: 0, w: 0 };
    // one draw a frame however many scroll events came in it
    let drawing = false;
    const drawSoon = () => { if (!drawing) { drawing = true; requestAnimationFrame(() => { drawing = false; draw(); }); } };

    function build() {
      builtFor = sizer.clientWidth;
      const w = sizer.clientWidth;
      cols = Math.max(3, Math.floor(w / (phoneish() ? 110 : 180)));
      tile = Math.floor((w - GAP * (cols - 1)) / cols);
      layout = [];
      let y = 0;
      for (const m of summary) {
        layout.push({ top: y, height: HEAD, kind: "head", month: m.month, label: monthName(m.month) });
        y += HEAD;
        for (let i = 0; i < m.count; i += cols) {
          layout.push({ top: y, height: tile + GAP, kind: "row", month: m.month, count: m.count, start: i });
          y += tile + GAP;
        }
      }
      sizer.style.height = `${y}px`;
      // where each month starts, for the walk
      window.__photos.months = layout.filter((r) => r.kind === "head").map((r) => r.top);
      for (const r of rows.values()) r.remove();
      rows.clear();
      aheadRows = "";
      draw();
    }
    const phoneish = () => scroller.clientWidth < 600;

    function find(y) {
      let lo = 0, hi = layout.length - 1;
      while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (layout[mid].top <= y) lo = mid; else hi = mid - 1; }
      return lo;
    }

    async function fill(rowEl, r) {
      let entries;
      try { entries = await month(view, r.month, r.count); } catch { return; }
      const part = entries.slice(r.start, r.start + cols);
      for (const e of part) {
        const b = el("button", { type: "button", className: "ph-tile", ariaLabel: `Photo, ${when(e.taken, false)}`,
          dataset: { id: e.id },
          onpointerdown: () => picture(e.id),
          onclick: () => go("photo", { view, id: e.id, month: r.month, media: e.media, tapped: performance.now() }) });
        b.style.width = b.style.height = `${tile}px`;
        rowEl.append(b);
        // nothing the grid can draw (a video, HEIC, a file too large to
        // read whole): a tile that says what it is, never an empty place
        const none = () => {
          if (b.classList.contains("none")) return;
          b.classList.add("none");
          b.append(icon(e.media === 1 ? "play" : "photos", 22));
          if (e.media === 1) b.append(el("span", { className: "ph-dur", text: duration(e.duration) }));
        };
        if (e.tile === false) none();
        if (window.__photos.first < 0) window.__photos.asked++;
        tilePicture(tileUrl(e.id), tilePx(tile)).then((pic) => {
          if (!pic) { none(); return; }
          if (b.classList.contains("none")) { b.classList.remove("none"); b.replaceChildren(); }
          // the drawn picture itself, never a copy that would decode again
          b.prepend(pic.isConnected && pic.tagName === "IMG" ? pic.cloneNode() : pic);
          // drawn: now the rest of what is near, and the screen's pictures and videos ahead
          if (window.__photos.first < 0) { window.__photos.first = performance.now() - began; drawSoon(); setTimeout(onScreen, 0); }
          // a video's opening read ahead only while the grid moves slowly
          // enough to look at (a megabyte each, for tiles a fling passes)
          if (e.media === 1) { b.append(el("span", { className: "ph-dur", text: duration(e.duration) })); if (speed <= 0.3) { tileStats.videosAhead++; videoAhead(videoUrl(e.id)); } }
          if (e.flags & 1) b.append(el("span", { className: "ph-fav", ariaHidden: "true" }));
        });
      }
    }

    function draw() {
      if (!layout.length) return;
      tileStats.draws++;
      const t0 = performance.now();
      try { drawn(); } finally { window.__photos.drawMax = Math.max(window.__photos.drawMax, performance.now() - t0); }
      // a tile on screen without its picture: counted, the walk fails on
      // it. Found from the layout's numbers, never by asking the page where
      // each tile is (that lays the page out again, every frame)
      for (const [i, rowEl] of rows) {
        const r = layout[i];
        if (r.kind !== "row" || r.top + tile <= at.top || r.top >= at.top + at.h) continue;
        for (const t of rowEl.children) if (!t.firstElementChild) window.__photos.blank++;
      }
    }
    // the read-ahead rows as last asked for: asked again only when they change
    let aheadRows = "";
    function drawn() {
      at.top = scroller.scrollTop; at.h = scroller.clientHeight; at.w = scroller.clientWidth;
      const top = at.top, h = at.h;
      const now = performance.now();
      speed = Math.abs(top - lastTop) / Math.max(1, now - lastT); // px per ms
      lastTop = top; lastT = now;
      // what is drawn: the screen and a screen either side, the screen alone
      // until it has drawn; what is decoded ahead: more the faster it
      // moves, in its direction
      const side = window.__photos.first < 0 ? 0 : h;
      const from = find(Math.max(0, top - side)), to = find(top + h + side);
      for (const [i, r] of rows) if (i < from || i > to) { r.remove(); rows.delete(i); }
      for (let i = from; i <= to; i++) {
        if (rows.has(i)) continue;
        const r = layout[i];
        const rowEl = el("div", { className: r.kind === "head" ? "ph-month" : "ph-row" });
        rowEl.style.top = `${r.top}px`;
        rowEl.style.height = `${r.height}px`;
        if (r.kind === "head") rowEl.textContent = r.label;
        else fill(rowEl, r);
        sizer.append(rowEl);
        rows.set(i, rowEl);
      }
      // the screen's own tiles go first: read ahead once it has drawn
      if (window.__photos.first < 0) return;
      const ahead = h * (2 + Math.min(6, speed * 4));
      const lo = find(Math.max(0, top - ahead / 2)), hiRow = find(top + h + ahead);
      const key = `${lo}-${hiRow}`;
      if (key === aheadRows) return;
      aheadRows = key;
      // nearest the screen first, in the way it moves
      const down = top >= (at.was ?? top);
      at.was = top;
      const order = [];
      for (let i = down ? to : from; down ? i <= hiRow : i >= lo; i += down ? 1 : -1) order.push(i);
      for (let i = down ? from - 1 : to + 1; down ? i >= lo : i <= hiRow; i += down ? -1 : 1) order.push(i);
      const want = order.map((i) => layout[i]).filter((r) => r.kind === "row");
      Promise.all(want.map((r) => month(view, r.month, r.count).catch(() => []))).then((all) => {
        if (aheadRows !== key) return;
        readAhead(want.flatMap((r, k) => all[k].slice(r.start, r.start + cols).filter((e) => e.tile !== false).map((e) => tileUrl(e.id))), tilePx(tile));
      });
    }

    // What is on screen, nearest the middle first, then a row either side.
    // While the grid moves the device fits them to the viewer; when it stops,
    // or moves slowly enough to look at, the window decodes them too
    let settle = 0, told = 0;
    function near(then) {
      const top = at.top, h = at.h, mid = top + h / 2;
      const from = find(Math.max(0, top - tile)), to = find(top + h + tile);
      const rowsNear = layout.slice(from, to + 1).filter((r) => r.kind === "row");
      Promise.all(rowsNear.map((r) => month(view, r.month, r.count))).then((all) => {
        const list = [];
        rowsNear.forEach((r, k) => all[k].slice(r.start, r.start + cols).forEach((e, c) => {
          const y = r.top + tile / 2, x = c * (tile + GAP) + tile / 2;
          const seen = y + tile / 2 > top && y - tile / 2 < top + h;
          list.push({ id: e.id, video: seen && e.media === 1, d: (seen ? 0 : 1e9) + Math.hypot(y - mid, x - at.w / 2) });
        }));
        list.sort((a, b) => a.d - b.d);
        then(list.map((x) => x.id), list.filter((x) => x.video).map((x) => x.id));
      });
    }
    const onScreen = () => {
      if (window.__photos.ahead < 0) window.__photos.ahead = performance.now() - began;
      near((ids, videos) => { fitAhead(ids); ahead(ids); readyVideos(videos); window.__photos.aheadAt = performance.now(); });
    };
    scroller.addEventListener("scroll", () => {
      window.__photos.scrolledAt = performance.now();
      drawSoon();
      // the viewer's pictures fitted ahead only while the grid moves slowly
      // enough to look at: in a fling they would be gone before they came
      if (speed <= 0.3 && performance.now() - told > 100) { told = performance.now(); near(fitAhead); }
      clearTimeout(settle);
      if (speed > 0.3) wanted = [];
      settle = setTimeout(onScreen, speed > 0.3 ? 80 : 16);
    }, { passive: true });
    // laid out again only when the width (and so the columns) changes; a
    // height that changes (the head's note, the window) only draws what is
    // now on screen, instead of every row and picture taken out and put back
    let builtFor = -1;
    // and what is on screen made ready again: another size of window is
    // another viewer, and maybe other photos on screen (the first open after
    // a resize found its picture neither fitted nor decoded, 2026-12-20)
    const ro = new ResizeObserver(() => {
      if (sizer.clientWidth === builtFor) drawSoon(); else build();
      window.__photos.resizedAt = performance.now();
      clearTimeout(settle);
      settle = setTimeout(onScreen, 80);
    });
    // what the grid shows: the summary as last read, drawn now, and again
    // whenever the device answers with another
    let shown = "";
    const ask = asks();
    const show = (o) => {
      if (!base) { base = `${scheme}${o.token}/`; session = Promise.resolve(); }
      const loading = ask.loading(o);
      const key = loading ? "loading" : JSON.stringify(o.summary);
      if (key === shown) return;
      shown = key;
      if (o.first) {
        const c = o.summary.find((m) => m.month === o.first.month)?.count;
        months.set(`${view}/${o.first.month}`, { count: c, p: Promise.resolve(o.first.entries) });
      }
      if (window.__photos.opened < 0) window.__photos.opened = performance.now() - began;
      summary = o.summary;
      const total = summary.reduce((n, m) => n + m.count, 0);
      count.textContent = loading ? "" : total === 1 ? "1 photo" : `${total.toLocaleString()} photos`;
      if (!total) { sizer.replaceChildren(); layout = []; rows.clear(); sizer.append(el("div", { className: "empty", text: loading ? "Loading…" : view === "trash" ? "Trash is empty" : "No photos yet" })); return; }
      sizer.querySelector(".empty")?.remove();
      const first = !layout.length;
      ro.observe(scroller);
      build();
      if (first && p.at) scroller.scrollTop = p.at;
    };
    const kept = opens.get(view);
    if (kept) show(kept);
    // one call: this opening's token, the months, and the newest month's
    // photos, so the first screen waits on a single round trip. Slow or
    // failing, the page keeps what it shows and says so quietly; it asks
    // again while it is open
    let asking = 0, again = 0, redo = 0, left = false;
    const later = (o) => {
      clearTimeout(again);
      const wait = ask.next(o);
      if (wait) again = setTimeout(open, wait);
    };
    const open = () => {
      if (left) return;
      const n = ++asking;
      const slow = setTimeout(() => { if (n === asking) note.textContent = "Waiting for this device"; }, SLOW_OPEN);
      invoke("photos", { action: { do: "open", view, dpr: devicePixelRatio } }).then((o) => {
        clearTimeout(slow);
        if (n !== asking) return;
        if (!/^Importing/.test(note.textContent)) note.textContent = "";
        opens.set(view, o);
        // the library is still being read: what has come is shown
        later(o);
        show(o);
      }, (e) => {
        clearTimeout(slow);
        if (n !== asking) return;
        if (shown === "loading") { shown = ""; sizer.replaceChildren(); }
        note.textContent = shown ? "Not up to date" : /^no box in reach/.test(String(e)) ? "Your boxes can't be reached just now" : "Photos could not be read just now";
        console.info("photos: open", e);
        clearTimeout(again);
        again = setTimeout(open, 3000);
      });
    };
    open();
    // another device's photos: read again and drawn in place, where the grid
    // was scrolled to
    photos.changed = (services) => {
      if (!services.includes("photos") || left) return;
      forgetMonths();
      const top = scroller.scrollTop;
      redo = setTimeout(() => {
        invoke("photos", { action: { do: "open", view, dpr: devicePixelRatio } }).then((o) => {
          if (left) return;
          opens.set(view, o);
          shown = "";
          later(o);
          show(o);
          scroller.scrollTop = top;
          drawSoon();
        }, (e) => console.info("photos: read again", e));
      }, 0);
    };
    // an import under way: its progress in the head, and the grid read
    // again as photos arrive
    let watching = 0;
    const progress = () => invoke("photos", { action: { do: "importState" } }).then((st) => {
      if (left) return;
      const running = st.running || st.stage === "Reading files";
      if (running) note.textContent = st.total ? `Importing ${st.done.toLocaleString()} of ${st.total.toLocaleString()}` : st.done ? `Importing, ${st.done.toLocaleString()} so far` : "Importing";
      else if (/^Importing/.test(note.textContent)) note.textContent = "";
      if (running) open();
      watching = setTimeout(progress, running ? 2000 : 10000);
    }, () => { if (!left) watching = setTimeout(progress, 10000); });
    if (view === "timeline") watching = setTimeout(progress, 0);
    photos.leave = () => { left = true; ro.disconnect(); clearTimeout(settle); clearTimeout(again); clearTimeout(redo); clearTimeout(watching); photos.lastScroll = scroller.scrollTop; leftHidden(); };
    return page;
  },
};

function duration(ms) {
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

// One photo: its screen picture, already decoded when it was opened from
// the grid; the details beside it; neighbours decoded ahead.
// A stored video played in `stage` (the viewer's, or a shared album's):
// the player readied from the grid when there is one, else made now; one
// this window cannot play says so and offers the original (`download`, the
// download request's ids). `opened` is when it was asked for: the walk
// times its start from it. Returns its stop.
function playIn(stage, url, id, opened, download) {
  const got = takeVideo(url);
  const source = got ? got.source : window.MediaSource ? new MediaSource() : null;
  const address = got ? got.video.src : source ? URL.createObjectURL(source) : "";
  const v = got?.video ?? el("video", { className: "ph-video", autoplay: true, playsInline: true, src: address, dataset: { id } });
  v.controls = true;
  v.ariaLabel = "Video";
  v.addEventListener("playing", () => { if (window.__videoStarted < 0) window.__videoStarted = performance.now() - opened; }, { once: true });
  stage.replaceChildren(v);
  const cannot = (why) => {
    if (stage.firstChild !== v) return;
    const save = el("button", { type: "button", className: "ph-btn", text: "Download", onclick: () => invoke("photos", { action: { do: "download", ...download } }).then((r) => r?.saved && toast("Saved"), fail) });
    stage.replaceChildren(el("div", { className: "ph-cannot", role: "status", dataset: { why } }, el("p", { text: "This video can't play here yet." }), save));
    URL.revokeObjectURL(address);
  };
  if (!source) { cannot("this window has no MediaSource"); return null; }
  // turned in the viewer when the window does not turn it: fitted to the
  // stage the other way round
  const turned = (deg) => {
    const quarter = deg === 90 || deg === 270;
    const pad = 32;
    // fitted again whenever the stage changes size (a window made smaller)
    const fit = () => {
      if (!stage.isConnected) { seen.disconnect(); return; }
      const box = stage.getBoundingClientRect();
      const [w, h] = [v.videoWidth, v.videoHeight];
      const s = Math.max(0, quarter ? Math.min((box.width - pad) / h, (box.height - pad) / w) : Math.min((box.width - pad) / w, (box.height - pad) / h));
      v.style.width = `${w * s}px`;
      v.style.height = `${h * s}px`;
    };
    const seen = new ResizeObserver(fit);
    v.style.maxWidth = v.style.maxHeight = "none";
    fit();
    seen.observe(stage);
    v.style.transform = `rotate(${deg}deg)`;
    v.dataset.turned = String(deg);
    // the window's own controls would turn with the picture: these stay upright
    v.controls = false;
    const clock = (t) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;
    const toggle = el("button", { type: "button", className: "ph-act", ariaLabel: "Pause", onclick: () => (v.paused ? v.play() : v.pause()) }, icon("pause", 20));
    const shows = (what) => { toggle.ariaLabel = what === "play" ? "Play" : "Pause"; toggle.replaceChildren(icon(what, 20)); };
    const bar = el("input", { type: "range", className: "ph-seek", min: 0, max: 1000, value: 0, ariaLabel: "Position",
      oninput: () => { if (v.duration) v.currentTime = (bar.value / 1000) * v.duration; } });
    const time = el("span", { className: "ph-time", text: "0:00" });
    v.addEventListener("timeupdate", () => { if (v.duration) bar.value = String(Math.round((v.currentTime / v.duration) * 1000)); time.textContent = `${clock(v.currentTime)} / ${clock(v.duration || 0)}`; });
    v.addEventListener("play", () => shows("pause"));
    v.addEventListener("pause", () => shows("play"));
    stage.after(el("div", { className: "ph-controls" }, toggle, bar, time));
  };
  return got ? got.start(cannot, turned) : playVideo(v, source, url, cannot, turned);
}

export const photo = {
  frame: "app",
  service: "Photos",
  render(p) {
    // from the tap that opened it, to the frame that shows its picture
    const opened = p.tapped ?? performance.now();
    window.__photoShown = -1;
    window.__videoStarted = -1;
    // where the time went, ms from the tap, for the walk's PhotoOpen note
    const had = views.get(viewUrl(p.id));
    const phases = (window.__photoPhases = { render: Math.round(performance.now() - opened),
      had: had ? (had.done ? "decoded" : "decoding") : "none", views: views.size, size: viewUrl("").split("/").slice(-2)[0], aheadSize: window.__photos?.aheadSize });
    const phase = (k) => { if (!(k in phases)) phases[k] = Math.round(performance.now() - opened); };
    const shownNow = () => { if (window.__photoShown < 0) { phase("in"); requestAnimationFrame(() => { phase("paint"); setTimeout(() => { if (window.__photoShown < 0) window.__photoShown = performance.now() - opened; }); }); } };
    const view = p.view ?? "timeline";
    const stage = el("div", { className: "ph-stage" });
    const info = el("aside", { className: "ph-info", ariaLabel: "Details" });
    const bar = el("div", { className: "ph-bar" });
    const wrap = el("div", { className: "ph-viewer" }, el("div", { className: "ph-left" }, bar, stage), info);
    let list = [], at = 0;
    // a video plays at once, at full quality, from where it was tapped
    // the stop of the video playing now, if one is
    let stopVideo = null;
    inHidden = view === "hidden";
    photo.leave = () => { stopVideo?.(); leftHidden(); };
    const play = (e) => {
      stopVideo?.();
      wrap.querySelector(".ph-controls")?.remove();
      stopVideo = playIn(stage, videoUrl(e.id), e.id, opened, { id: e.id });
    };
    const show = (i) => {
      at = i;
      const e = list[i];
      if (!e) return;
      if (e.media === 1) { if (stage.querySelector("video")?.dataset.id !== e.id) play(e); details(e); return; }
      const had = views.has(viewUrl(e.id));
      picture(e.id).then((img) => {
        phase(had ? "ready" : "decoded");
        if (list[at] !== e) return;
        if (img && stage.firstChild === img) return;
        stage.replaceChildren(img ? oneForOne(img) : el("div", { className: "empty", text: "This photo has no picture on this device yet" }));
        if (img) shownNow();
      });
      const next = [i + 1, i - 1, i + 2, i - 2].filter((n) => list[n]).map((n) => list[n].id);
      fitAhead(next);
      ahead(next);
      details(e);
    };
    const act = (label, ic, f) => el("button", { type: "button", className: "ph-act", ariaLabel: label, title: label, onclick: f }, icon(ic, 20));
    const change = async (what, extra = {}) => {
      try { await invoke("photos", { action: { do: what, id: list[at].id, ...extra } }); forgetMonths(); } catch (e) { fail(e); }
    };
    bar.append(
      act("Back", "back", () => go("photos", { view, at: photos.lastScroll })),
      el("span", { className: "grow" }),
      act("Favourite", "check", () => change("favourite", { on: !(list[at].flags & 1) }).then(() => { list[at].flags ^= 1; toast(list[at].flags & 1 ? "Favourite" : "Not a favourite"); })),
      act("Edit", "code", () => go("photoEdit", { id: list[at].id, view, month: p.month })),
      act(view === "hidden" ? "Unhide" : "Hide", "lock", () => change("hide", { on: view !== "hidden" }).then(() => go("photos", { view }))),
      view === "trash" ? act("Restore", "recovery", () => change("restore").then(() => go("photos", { view })))
        : act("Move to Trash", "trash", () => {
          const { id } = list[at];
          confirmPopup({ title: "Move to Trash?", text: "You can restore it from Trash.", yes: "Move to Trash",
            onyes: () => change("trash", { id }).then(() => go("photos", { view })) });
        }),
    );
    async function details(e) {
      let d;
      try { d = await invoke("photos", { action: { do: "details", id: e.id } }); } catch (err) { fail(err); return; }
      const row = (k, v) => v ? el("div", { className: "ph-fact" }, el("span", { text: k }), el("span", { text: v })) : null;
      const caption = el("textarea", { rows: 2, value: d.caption ?? "", ariaLabel: "Caption", onchange: () => change("caption", { text: caption.value || null }) });
      info.replaceChildren(el("h2", { text: "Details" }), el("label", { className: "ph-caption" }, el("span", { text: "Caption" }), caption),
        row("Taken", when(d.taken)), row("Camera", d.camera), row("File", `${d.name}, ${d.width} x ${d.height}`),
        row("Place", d.place ? `${d.place.lat.toFixed(4)}, ${d.place.lon.toFixed(4)}` : null), row("From", d.from));
    }
    stage.addEventListener("keydown", (k) => { if (k.key === "ArrowRight") show(Math.min(list.length - 1, at + 1)); if (k.key === "ArrowLeft") show(Math.max(0, at - 1)); });
    wrap.addEventListener("keydown", (k) => { if (k.key === "ArrowRight") show(Math.min(list.length - 1, at + 1)); if (k.key === "ArrowLeft") show(Math.max(0, at - 1)); });
    // the picture first, from what was decoded on the way here
    if (p.media === 1) ready().then(() => { if (!stage.firstChild) play({ id: p.id }); });
    else ready().then(() => picture(p.id)).then((img) => { if (img && !stage.firstChild) { stage.append(oneForOne(img)); shownNow(); } });
    // the month around it, for swiping; one not in that month (moved, or just
    // added) stays what is shown, alone, never replaced by another
    ready().then(() => month(view, p.month)).then((entries) => {
      const i = entries.findIndex((e) => e.id === p.id);
      list = i >= 0 ? entries : [{ id: p.id, media: p.media ?? 0 }];
      show(Math.max(0, i));
    });
    // built: this function done; task: the opening's whole task done (the
    // grid taken out, the viewer put in and laid out)
    phase("built");
    queueMicrotask(() => phase("task"));
    return wrap;
  },
};

// Editing: rotate, crop and straighten, the four adjustments and markup,
// kept as a recipe; the original is never touched.
export const photoEdit = {
  frame: "app",
  service: "Photos",
  render(p) {
    inHidden = p.view === "hidden";
    photoEdit.leave = leftHidden;
    const recipe = { turns: 0, flip: false, straighten: 0, brightness: 0, contrast: 0, warmth: 0, saturation: 0, markup: [] };
    const holder = el("div", { className: "ph-edit-img" });
    ready().then(() => decoded(screenUrl(p.id))).then((i) => { if (i) { i.alt = ""; holder.replaceChildren(i); drawMarks(); } });
    // markup is drawn on a canvas over the picture, from the recipe
    const svg = el("canvas", { className: "ph-mark" });
    const canvas = el("div", { className: "ph-edit-stage" }, holder, svg);
    const look = () => {
      holder.style.filter = `brightness(${1 + recipe.brightness}) contrast(${1 + recipe.contrast}) saturate(${1 + recipe.saturation}) sepia(${Math.max(0, recipe.warmth) * 0.3})`;
      canvas.style.transform = `rotate(${recipe.turns * 90 + recipe.straighten}deg) scaleX(${recipe.flip ? -1 : 1})`;
    };
    const slider = (label, key, min = -100, max = 100) => el("label", { className: "ph-slider" }, el("span", { text: label }),
      el("input", { type: "range", min, max, value: 0, oninput: (e) => { recipe[key] = key === "straighten" ? Number(e.target.value) : e.target.value / 100; look(); } }));
    let tool = "pen", colour = "#E0A21B", drawing = null;
    const words = el("input", { type: "text", className: "ph-input", placeholder: "Text to place", ariaLabel: "Text to place" });
    const tools = el("div", { className: "ph-tools" }, ...["pen", "highlighter", "arrow", "rect", "ellipse", "text"].map((t) =>
      el("button", { type: "button", className: "ph-btn", text: t === "rect" ? "Rectangle" : t[0].toUpperCase() + t.slice(1), onclick: () => { tool = t; } })));
    const colours = el("div", { className: "ph-colours" }, ...["#E0A21B", "#B3401F", "#FFFFFF", "#1A1F1C", "#1D5C42", "#1D4470"].map((c) =>
      el("button", { type: "button", ariaLabel: `Colour ${c}`, style: `background:${c}`, onclick: () => { colour = c; } })));
    const at = (e) => { const r = svg.getBoundingClientRect(); return { x: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), y: Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) }; };
    const drawMarks = () => {
      const r = svg.getBoundingClientRect();
      svg.width = Math.max(1, Math.round(r.width * devicePixelRatio));
      svg.height = Math.max(1, Math.round(r.height * devicePixelRatio));
      const g = svg.getContext("2d");
      const W = svg.width, H = svg.height;
      for (const m of recipe.markup) {
        g.strokeStyle = g.fillStyle = m.color;
        g.lineWidth = (m.width ?? 0.01) * W;
        g.lineCap = g.lineJoin = "round";
        g.globalAlpha = m.highlighter ? 0.45 : 1;
        g.beginPath();
        if (m.kind === "pen") { m.points.forEach((p, i) => (i ? g.lineTo(p.x * W, p.y * H) : g.moveTo(p.x * W, p.y * H))); g.stroke(); }
        else if (m.kind === "arrow") {
          const [x1, y1, x2, y2] = [m.from.x * W, m.from.y * H, m.to.x * W, m.to.y * H];
          const a = Math.atan2(y2 - y1, x2 - x1), h = g.lineWidth * 4;
          g.moveTo(x1, y1); g.lineTo(x2, y2);
          g.moveTo(x2 - h * Math.cos(a - 0.5), y2 - h * Math.sin(a - 0.5)); g.lineTo(x2, y2); g.lineTo(x2 - h * Math.cos(a + 0.5), y2 - h * Math.sin(a + 0.5));
          g.stroke();
        } else if (m.kind === "rect") { g.strokeRect(m.rect.x * W, m.rect.y * H, m.rect.w * W, m.rect.h * H); }
        else if (m.kind === "ellipse") { g.ellipse((m.rect.x + m.rect.w / 2) * W, (m.rect.y + m.rect.h / 2) * H, m.rect.w * W / 2, m.rect.h * H / 2, 0, 0, 2 * Math.PI); g.stroke(); }
        else {
          // drawn by this device as its export draws them, laid on when ready
          const l = wordsLayer(m.text, m.at.x * W, m.at.y * H, m.size * W, m.color, drawMarks);
          if (l) g.drawImage(l.canvas, l.left, l.top);
        }
      }
      g.globalAlpha = 1;
    };
    svg.addEventListener("pointerdown", (e) => {
      const a = at(e);
      if (tool === "text") { const text = words.value.trim(); if (text) { recipe.markup.push({ kind: "text", at: a, text, color: colour, size: 0.05 }); drawMarks(); } else words.focus(); return; }
      drawing = tool === "pen" || tool === "highlighter" ? { kind: "pen", points: [a], color: colour, width: tool === "highlighter" ? 0.03 : 0.008, highlighter: tool === "highlighter" }
        : tool === "arrow" ? { kind: "arrow", from: a, to: a, color: colour, width: 0.008 } : { kind: tool, rect: { x: a.x, y: a.y, w: 0.001, h: 0.001 }, color: colour, width: 0.008, start: a };
      recipe.markup.push(drawing);
      svg.setPointerCapture(e.pointerId);
    });
    svg.addEventListener("pointermove", (e) => {
      if (!drawing) return;
      const a = at(e);
      if (drawing.kind === "pen") drawing.points.push(a);
      else if (drawing.kind === "arrow") drawing.to = a;
      else { const s = drawing.start; drawing.rect = { x: Math.min(s.x, a.x), y: Math.min(s.y, a.y), w: Math.max(0.001, Math.abs(a.x - s.x)), h: Math.max(0.001, Math.abs(a.y - s.y)) }; }
      drawMarks();
    });
    svg.addEventListener("pointerup", () => { if (drawing) delete drawing.start; drawing = null; });
    const save = async () => {
      const r = { ...recipe, markup: recipe.markup.map(({ start, ...m }) => m) };
      try { await invoke("photos", { action: { do: "edit", id: p.id, recipe: r } }); forgetMonths(); toast("Saved"); go("photo", { id: p.id, view: p.view, month: p.month }); } catch (e) { fail(e); }
    };
    const revert = async () => {
      try { await invoke("photos", { action: { do: "edit", id: p.id, recipe: null } }); toast("Back to the original"); go("photo", { id: p.id, view: p.view, month: p.month }); } catch (e) { fail(e); }
    };
    const panel = el("aside", { className: "ph-edit-panel" },
      el("h2", { text: "Crop and rotate" }),
      el("div", { className: "ph-tools" }, el("button", { type: "button", className: "ph-btn", text: "Rotate", onclick: () => { recipe.turns = (recipe.turns + 1) % 4; look(); } }),
        el("button", { type: "button", className: "ph-btn", text: "Flip", onclick: () => { recipe.flip = !recipe.flip; look(); } })),
      slider("Straighten", "straighten", -45, 45),
      el("h2", { text: "Adjust" }), slider("Brightness", "brightness"), slider("Contrast", "contrast"), slider("Warmth", "warmth"), slider("Saturation", "saturation"),
      el("h2", { text: "Markup" }), tools, words, colours,
      el("button", { type: "button", className: "ph-btn", text: "Undo", onclick: () => { recipe.markup.pop(); drawMarks(); } }),
      el("span", { className: "grow" }),
      el("button", { type: "button", className: "ph-btn", text: "Revert to original", onclick: revert }),
      el("button", { type: "button", className: "ph-btn primary", text: "Save", onclick: save }));
    return el("div", { className: "ph-edit" }, el("div", { className: "ph-edit-left" }, canvas), panel);
  },
};

// A shared album's picture: its tile ("t") or its screen picture ("s"),
// read by the device through the album (photos_albums.rs)
const sharedUrl = (album, kind, id) => `${base}a/${album}/${kind}/${id}`;
// an entry's tile (named by its hash, so a changed tile is a new picture),
// else its screen picture
const sharedTile = (album, id, tile) => (tile ? sharedUrl(album, "t", `${id}-${tile}`) : sharedUrl(album, "s", id));
// what was last seen of the shared albums, kept for this opening
let sharedList = null;
const sharedViews = new Map();

export const photoAlbums = {
  frame: "app",
  service: "Photos",
  render() {
    const t0 = performance.now();
    window.__albums = { first: -1 };
    const grid = el("div", { className: "ph-albums" });
    const shared = el("div", { className: "ph-albums" });
    const nameField = el("input", { type: "text", className: "ph-input", placeholder: "New album's name", ariaLabel: "New album's name" });
    const make = el("button", { type: "button", className: "ph-btn", text: "New album", onclick: async () => {
      const name = nameField.value.trim();
      if (!name) { nameField.focus(); return; }
      const id = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
      try { await invoke("photos", { action: { do: "albumNew", album: id, name } }); go("photoAlbums"); } catch (e) { fail(e); }
    } });
    // sharing one: a name and the organisation whose members see it
    const shareName = el("input", { type: "text", className: "ph-input", placeholder: "Shared album's name", ariaLabel: "Shared album's name" });
    const shareOrg = el("select", { className: "ph-select", ariaLabel: "Shared with" });
    const shareGo = el("button", { type: "button", className: "ph-btn primary", text: "Share", onclick: async () => {
      const name = shareName.value.trim();
      if (!name) { shareName.focus(); return; }
      shareGo.disabled = true;
      try {
        const v = await invoke("photos", { action: { do: "sharedNew", org: shareOrg.value, name } });
        sharedViews.set(v.album, v);
        sharedList = null;
        go("photoShared", { album: v.album });
      } catch (e) { fail(e); shareGo.disabled = false; }
    } });
    const shareRow = el("div", { className: "ph-share-new", hidden: true }, shareName, shareOrg, shareGo);
    const share = el("button", { type: "button", className: "ph-btn primary", text: "Share an album", onclick: () => {
      shareRow.hidden = !shareRow.hidden;
      if (!shareRow.hidden) shareName.focus();
    } });
    invoke("org", { action: { do: "list" } }).then((orgs) => {
      const usable = orgs.filter((o) => !o.error && o.sections?.includes("photos"));
      shareOrg.replaceChildren(...usable.map((o) => el("option", { value: o.id, text: o.title })));
      share.hidden = !usable.length;
    }, () => { share.hidden = true; });
    const card = (a) => {
      const cover = el("span", { className: "ph-cover" });
      if (a.cover) decoded(sharedTile(a.album, a.cover, a.coverTile)).then((img) => {
        if (img) cover.append(img.isConnected ? img.cloneNode() : img);
        if (window.__albums.first < 0) window.__albums.first = performance.now() - t0;
      });
      return el("button", { type: "button", className: "ph-album", dataset: { album: a.album }, onclick: () => go("photoShared", { album: a.album }) },
        cover, el("span", { className: "name", text: a.name }), el("span", { className: "meta", text: `${a.count} photos · ${a.orgName}` }));
    };
    let drawn = null;
    const drawShared = (list) => {
      const key = JSON.stringify(list);
      if (key === drawn) return;
      drawn = key;
      shared.replaceChildren(...(list.length ? list.map(card) : [el("div", { className: "empty", text: "No shared albums yet" })]));
    };
    ready().then(async () => {
      drawShared(sharedList ?? (sharedList = await invoke("photos", { action: { do: "sharedList" } })));
      invoke("photos", { action: { do: "sharedRefresh" } }).then((l) => { sharedList = l; if (shared.isConnected) drawShared(l); }, () => {});
    }).catch(fail);
    ready().then(() => invoke("photos", { action: { do: "albums" } })).then((list) => {
      if (!list.length) { grid.append(el("div", { className: "empty", text: "No albums yet" })); return; }
      for (const a of list) {
        const cover = el("span", { className: "ph-cover" });
        if (a.cover) decoded(tileUrl(a.cover)).then((img) => { if (img) cover.append(img.isConnected ? img.cloneNode() : img); });
        grid.append(el("button", { type: "button", className: "ph-album" }, cover, el("span", { className: "name", text: a.name }), el("span", { className: "meta", text: `${a.count} photos` })));
      }
    }, fail);
    return el("div", { className: "ph-page" }, side("albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Albums" }), el("span", { className: "grow" }), share),
      shareRow,
      el("section", { className: "ph-section" }, el("h2", { text: "Shared" }), shared),
      el("section", { className: "ph-section" }, el("div", { className: "ph-head" }, el("h2", { text: "Only yours" }), el("span", { className: "grow" }), nameField, make), grid)));
  },
};

// One shared album: its photos, who sees it, adding and taking out photos.
// Shown at once from what this device kept, read again behind.
export const photoShared = {
  frame: "app",
  service: "Photos",
  render(p) {
    const album = p.album;
    const t0 = performance.now();
    window.__shared = { first: -1, people: -1 };
    const title = el("h1", { text: sharedViews.get(album)?.name ?? "" });
    const meta = el("span", { className: "ph-count" });
    const body = el("div", { className: "ph-shared-body" });
    const tools = el("div", { className: "ph-tools-row" });
    let v = sharedViews.get(album) ?? null;
    let mode = "grid";
    let picked = new Set();
    let at = -1;
    // the stop of the video playing now, if one is
    let stopVideo = null;
    const act = (label, onclick, primary = false) => el("button", { type: "button", className: primary ? "ph-btn primary" : "ph-btn", text: label, onclick });
    const tile = (e, onclick) => {
      const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${when(e.taken, false)}`, dataset: { id: e.id }, onclick });
      decoded(sharedTile(album, e.id, e.tile)).then((img) => {
        if (!img) return;
        b.prepend(img.isConnected ? img.cloneNode() : img);
        if (window.__shared.first < 0) window.__shared.first = performance.now() - t0;
      });
      if (e.media === 1) b.append(el("span", { className: "ph-dur", text: duration(e.duration) }));
      return b;
    };
    const send = async (what, extra) => {
      try {
        v = await invoke("photos", { action: { do: what, album, ...extra } });
        sharedViews.set(album, v);
        sharedList = null;
        mode = "grid";
        picked = new Set();
        draw();
      } catch (e) { fail(e); }
    };

    function drawGrid() {
      const entries = v?.entries ?? [];
      const selecting = mode === "select";
      tools.replaceChildren(...[
        v?.canAdd && !selecting ? act("Add photos", () => { mode = "add"; draw(); }, true) : null,
        v?.canAdd && entries.length && !selecting ? act("Select", () => { mode = "select"; draw(); }) : null,
        selecting ? act(picked.size ? `Remove ${picked.size} from album` : "Remove from album", () => picked.size && send("sharedRemove", { ids: [...picked] }), true) : null,
        selecting ? act("Cancel", () => { mode = "grid"; picked = new Set(); draw(); }) : null,
        act("People", () => { mode = "people"; draw(); })].filter(Boolean));
      if (!entries.length) { body.replaceChildren(el("div", { className: "empty", text: v ? "No photos in this album yet" : "" })); return; }
      // the first photos' screen pictures readied now, any other's on hover
      // or press; the first videos' opening read and held ready to play
      for (const e of entries.slice(0, 4)) decoded(sharedUrl(album, "s", e.id));
      readyVideos(entries.slice(0, 12).filter((e) => e.media === 1).map((e) => e.id), (id) => sharedUrl(album, "m", id));
      body.replaceChildren(el("div", { className: "ph-sq-grid" }, ...entries.map((e, i) => {
        const b = tile(e, () => {
          if (!selecting) { at = i; mode = "photo"; draw(); return; }
          if (picked.has(e.id)) picked.delete(e.id); else picked.add(e.id);
          b.classList.toggle("picked", picked.has(e.id));
          drawGrid.tools?.();
        });
        b.classList.toggle("picked", picked.has(e.id));
        const soon = () => (e.media === 1 ? videoAhead(sharedUrl(album, "m", e.id)) : decoded(sharedUrl(album, "s", e.id)));
        b.addEventListener("pointerenter", soon, { once: true });
        b.addEventListener("pointerdown", soon, { once: true });
        return b;
      })));
      drawGrid.tools = () => { tools.firstChild.textContent = picked.size ? `Remove ${picked.size} from album` : "Remove from album"; };
    }

    // one photo, its screen picture, or a video playing as the viewer
    // plays one, with its neighbours ready
    function drawPhoto() {
      const asked = performance.now();
      stopVideo?.();
      stopVideo = null;
      const entries = v?.entries ?? [];
      const e = entries[at];
      if (!e) { mode = "grid"; draw(); return; }
      tools.replaceChildren(act("Back to album", () => { mode = "grid"; draw(); }),
        el("span", { className: "ph-count", text: `${when(e.taken, false)} · added by ${e.by}` }));
      const stage = el("div", { className: "ph-shared-stage" });
      if (e.media !== 1) decoded(sharedUrl(album, "s", e.id)).then((img) => { if (img && stage.isConnected && entries[at] === e) stage.replaceChildren(img.isConnected ? img.cloneNode() : img); });
      for (const n of [at + 1, at - 1]) {
        const x = entries[n];
        if (x?.media === 1) readyVideos([x.id], (id) => sharedUrl(album, "m", id));
        else if (x) decoded(sharedUrl(album, "s", x.id));
      }
      const step = (d) => { if (entries[at + d]) { at += d; drawPhoto(); } };
      body.replaceChildren(el("div", { className: "ph-shared-view" },
        el("button", { type: "button", className: "ph-act", ariaLabel: "Previous", onclick: () => step(-1) }, icon("back", 20)),
        el("div", { className: "ph-shared-mid" }, stage),
        el("button", { type: "button", className: "ph-act ph-next", ariaLabel: "Next", onclick: () => step(1) }, icon("back", 20))));
      if (e.media === 1) stopVideo = playIn(stage, sharedUrl(album, "m", e.id), e.id, asked, { album, id: e.id });
      photoShared.key = (k) => { if (k === "ArrowLeft") step(-1); else if (k === "ArrowRight") step(1); else if (k === "Escape") { mode = "grid"; draw(); } };
    }

    // who sees it: everyone the organisation gives Photos, and those asked in
    async function drawPeople() {
      const p0 = performance.now();
      tools.replaceChildren(act("Back to album", () => { mode = "grid"; draw(); }));
      const list = el("div", { className: "ph-people" });
      body.replaceChildren(list);
      let m;
      try { m = await invoke("photos", { action: { do: "sharedMembers", album } }); } catch (e) { fail(e); return; }
      if (window.__shared.people < 0) window.__shared.people = performance.now() - p0;
      const rungWord = (r) => (r === "write" ? "Can add photos" : "Can view");
      const row = (x) => el("div", { className: "ph-person", dataset: { key: x.key } },
        el("span", { className: "who", text: x.me ? `${x.username} (you)` : x.username }),
        el("span", { className: "what", text: rungWord(x.rung) }),
        el("span", { className: "how", text: x.invited ? "Added to this album" : `Everyone in ${v?.orgName ?? "the organisation"}` }),
        x.canRemove ? removeCell(x) : el("span"));
      // taking someone out asks for the PIN in its own row when the device needs it
      const removeCell = (x) => {
        const cell = el("span", { className: "act" });
        const remove = async (pin) => {
          try { m = await invoke("photos", { action: { do: "sharedUninvite", album, person: x.key, pin } }); paint(); } catch (e) { fail(e); }
        };
        cell.append(act("Remove", () => {
          if (!status.needsPin) { remove(null); return; }
          cell.replaceChildren(el("c-pin", { id: "album-pin-remove", label: "Device PIN" }), act("Confirm", () => remove(take("album-pin-remove")), true));
        }));
        return cell;
      };
      const invite = () => {
        if (!m.canManage || !m.others.length) return null;
        const who = el("select", { className: "ph-select", ariaLabel: "Person" }, ...m.others.map((o) => el("option", { value: o.key, text: o.username })));
        const rung = el("select", { className: "ph-select", ariaLabel: "What they may do" }, el("option", { value: "read", text: "Can view" }), el("option", { value: "write", text: "Can add photos" }));
        return el("div", { className: "ph-invite" }, el("h2", { text: "Add someone" }), el("div", { className: "ph-line" }, who, rung,
          ...(status.needsPin ? [el("c-pin", { id: "album-pin", label: "Device PIN" })] : []),
          act("Add", async () => {
            try { m = await invoke("photos", { action: { do: "sharedInvite", album, person: who.value, rung: rung.value, pin: status.needsPin ? take("album-pin") : null } }); paint(); } catch (e) { fail(e); }
          }, true)));
      };
      const paint = () => list.replaceChildren(...[el("h2", { text: `${m.members.length} ${m.members.length === 1 ? "person sees" : "people see"} this album` }), ...m.members.map(row), invite()].filter(Boolean));
      paint();
    }

    // the person's own photos, newest first, to pick from
    async function drawAdd() {
      const chosen = new Set();
      const go_ = act("Add 0 photos", () => chosen.size && send("sharedAdd", { ids: [...chosen] }), true);
      tools.replaceChildren(go_, act("Cancel", () => { mode = "grid"; draw(); }));
      const pickGrid = el("div", { className: "ph-sq-grid" });
      body.replaceChildren(pickGrid);
      const there = new Set((v?.entries ?? []).map((e) => e.id));
      const o = await invoke("photos", { action: { do: "open", view: "timeline", dpr: devicePixelRatio } });
      if (!base) await ready();
      const months = [o.first?.entries ?? []];
      for (const s of o.summary.slice(1, 6)) months.push(await month("timeline", s.month));
      for (const e of months.flat()) {
        if (there.has(e.id)) continue;
        const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${when(e.taken, false)}`, dataset: { id: e.id }, onclick: () => {
          if (chosen.has(e.id)) chosen.delete(e.id); else chosen.add(e.id);
          b.classList.toggle("picked", chosen.has(e.id));
          go_.textContent = `Add ${chosen.size} ${chosen.size === 1 ? "photo" : "photos"}`;
        } });
        decoded(tileUrl(e.id)).then((img) => { if (img) b.prepend(img.isConnected ? img.cloneNode() : img); });
        pickGrid.append(b);
      }
    }

    function draw() {
      photoShared.key = null;
      if (mode !== "photo") { stopVideo?.(); stopVideo = null; }
      if (v) {
        title.textContent = v.name;
        meta.textContent = `${v.entries.length} photos · ${v.orgName}`;
      }
      ({ grid: drawGrid, select: drawGrid, photo: drawPhoto, people: drawPeople, add: drawAdd })[mode]();
    }
    const onKey = (e) => photoShared.key?.(e.key);
    addEventListener("keydown", onKey);
    photoShared.leave = () => { stopVideo?.(); removeEventListener("keydown", onKey); };
    ready().then(async () => {
      if (!v) { v = await invoke("photos", { action: { do: "sharedOpen", album } }); if (v) sharedViews.set(album, v); }
      draw();
      // read again from the boxes; drawn again only when something changed
      invoke("photos", { action: { do: "sharedSync", album } }).then((fresh) => {
        const changed = JSON.stringify(fresh) !== JSON.stringify(v);
        sharedViews.set(album, fresh);
        if (changed && body.isConnected && (mode === "grid" || !v)) { v = fresh; draw(); } else v = fresh;
      }, (e) => { if (!v) fail(e); });
    }).catch(fail);
    return el("div", { className: "ph-page" }, side("albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" },
        el("button", { type: "button", className: "ph-act", ariaLabel: "Albums", onclick: () => go("photoAlbums") }, icon("back", 20)),
        title, meta, el("span", { className: "grow" }), tools),
      body));
  },
};

export const photoSettings = {
  frame: "app",
  service: "Photos",
  render() {
    const days = el("select", { id: "trash-days", onchange: async () => {
      try { await invoke("photos", { action: { do: "trashDays", days: Number(days.value) } }); toast("Saved"); } catch (e) { fail(e); }
    } }, ...[7, 30, 90, 365].map((d) => el("option", { value: d, text: d === 365 ? "1 year" : `${d} days`, selected: d === 30 })));
    const card = (title, ...body) => el("section", { className: "ph-card" }, el("h2", { text: title }), ...body);
    // this computer's watched folders (photos_backup.rs)
    const folders = el("div", { className: "ph-folders" });
    const state = el("p", { className: "ph-status" });
    let polling = 0;
    const show = (b) => {
      folders.replaceChildren(...(b.folders.length ? b.folders.map((f) => el("div", { className: "ph-line" }, el("span", { text: f.name }),
        el("button", { type: "button", className: "ph-btn", text: "Stop", ariaLabel: `Stop backing up ${f.name}`, onclick: () => ask("backupRemove", { at: f.at }) })))
        : [el("p", { className: "ph-status", text: "No folders yet" })]));
      state.textContent = b.running ? `Backing up: ${b.done.toLocaleString()} of ${b.total.toLocaleString()}`
        : b.last ? `Last looked ${when(b.last)}, ${b.lastSent.toLocaleString()} new${b.failed.length ? `, ${b.failed.length} not sent` : ""}` : "";
      clearTimeout(polling);
      if (b.running) polling = setTimeout(() => ask("backupView"), 1000);
    };
    const ask = (what, extra = {}) => invoke("photos", { action: { do: what, ...extra } }).then((b) => (b.folders ? show(b) : ask("backupView")), fail);
    ready().then(() => ask("backupView"));
    photoSettings.leave = () => clearTimeout(polling);
    const backup = card("Backup from this computer", folders, state,
      el("div", { className: "ph-tools" },
        el("button", { type: "button", className: "ph-btn primary", text: "Add a folder", onclick: () => ask("backupAdd") }),
        el("button", { type: "button", className: "ph-btn", text: "Back up now", onclick: () => ask("backupNow") })));
    backup.classList.add("wide", "fill");
    backup.dataset.monty = "photos.backup-panel";
    return el("div", { className: "ph-page ph-full" }, side("settings"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Backup and Trash" })),
      el("div", { className: "ph-cards backup" }, backup,
        card("Trash", el("label", { className: "ph-line", htmlFor: "trash-days" }, el("span", { text: "Keep photos in Trash for" }), days),
          el("p", { text: "Photos in Trash count against your storage until they leave it." })),
        card("Hidden", el("p", { text: "Hidden photos stay out of the timeline and open with this device's PIN or fingerprint." })))));
  },
};

// Import: an Ente library and Google Photos (its Takeout export). What to import
// is picked in the system's dialog; the Ente key is optional and only used
// for this import (photos_import.rs)
export const photoImport = {
  frame: "app",
  service: "Photos",
  render() {
    const ask = (action, pin) => invoke("photos", { action, pin: pin ?? null });
    const picked = (label) => el("span", { className: "ph-picked", text: label });
    const folders = picked(""), records = picked(""), dump = picked(""), takeout = picked("");
    const key = el("input", { type: "password", className: "ph-input", id: "ente-key", autocomplete: "off", placeholder: "Optional", ariaLabel: "Ente master key" });
    const bar = el("progress", { className: "ph-progress", max: 1, value: 0 });
    const status = el("p", { className: "ph-status" });
    const failures = el("ul", { className: "ph-failures" });
    const runBox = el("section", { className: "ph-card ph-run wide fill", hidden: true }, el("h2", { text: "Importing" }), bar, status, failures);
    let polling = 0;
    const show = (st) => {
      folders.textContent = st.folders.length ? st.folders.join(", ") : "None";
      records.textContent = st.records ?? "None";
      dump.textContent = st.dump ?? "None";
      takeout.textContent = st.takeout ?? "None";
      // a long path cut short says itself whole on hover
      for (const p of [folders, records, dump, takeout]) p.title = p.textContent;
      runBox.hidden = !st.running && !st.total && !st.stage;
      bar.max = Math.max(1, st.total);
      bar.value = st.done;
      status.textContent = st.running ? `${st.stage}: ${st.done.toLocaleString()} of ${st.total.toLocaleString()}` : st.stage ? `${st.stage}${st.total ? `: ${st.done.toLocaleString()} of ${st.total.toLocaleString()}` : ""}${st.failed ? `, ${st.failed} not imported` : ""}${st.waiting ? `, ${st.waiting.toLocaleString()} to go on by itself` : ""}` : "";
      failures.replaceChildren(...st.failures.map((f) => el("li", { text: f })));
      clearTimeout(polling);
      if (st.running || st.stage === "Reading files") polling = setTimeout(refresh, 500);
    };
    const refresh = () => ask({ do: "importState" }).then(show, fail);
    const pick = (what) => ask({ do: "importPick", what }).then(show, fail);
    const start = (source) => {
      const k = source === "ente" ? key.value.trim() : "";
      key.value = "";
      ask({ do: "importStart", source }, k || null).then(() => { show({ folders: [], failures: [], running: true, total: 0, done: 0, stage: "Reading files", failed: 0 }); refresh(); }, fail);
    };
    const row = (label, value, ...acts) => el("div", { className: "ph-line" }, el("span", { text: label }), value, ...acts);
    const btn = (text, onclick, primary) => el("button", { type: "button", className: `ph-btn${primary ? " primary" : ""}`, text, onclick });
    const card = (title, ...body) => el("section", { className: "ph-card" }, el("h2", { text: title }), ...body);
    ready().then(refresh, fail);
    photoImport.leave = () => clearTimeout(polling);
    return el("div", { className: "ph-page ph-full" }, side("import"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Import" })),
      el("div", { className: "ph-cards import" }, card("Ente",
        row("Originals", folders, btn("Choose folders", () => pick("folders"))),
        row("Records", records, btn("Choose file", () => pick("records"))),
        row("Database dump", dump, btn("Choose file", () => pick("dump"))),
        el("label", { className: "ph-line", htmlFor: "ente-key" }, el("span", { text: "Master key, for albums, captions and places" }), key),
        el("div", { className: "ph-tools" }, btn("Import from Ente", () => start("ente"), true), btn("Clear", () => ask({ do: "importClear" }).then(show, fail)))),
      card("Google Photos",
        row("Takeout export", takeout, btn("Choose folder", () => pick("takeout"))),
        el("div", { className: "ph-tools" }, btn("Import from Google Photos", () => start("takeout"), true))),
      runBox)));
  },
};

export const screens = { photos, photo, photoEdit, photoAlbums, photoShared, photoSettings, photoImport, photoMap };
