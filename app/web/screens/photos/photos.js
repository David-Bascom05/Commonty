// Photos (docs/design/photos.md): the timeline, the viewer with details,
// editing, albums, Hidden and Trash. Instant by construction (Browsing):
// the index comes from this device, pictures from the `photo:` scheme (this
// device's disk or memory), tiles drawn only when decoded, a prefetch window
// ahead of the scroll that grows with its speed, and the screen picture of
// what opens already decoded. Nothing on screen waits on the network.
"use strict";

import { handheld } from "../../kit/handheld.js";
import "../../kit/pin.js";
import "../../kit/button.js";
import { el, icon } from "../../kit/dom.js";
import { confirmPopup, popup } from "../../kit/popup.js";
import { invoke, go, fail, toast, when, status, take, refresh } from "../../app.js";

// a shared change that is made and seen, of which this device kept no copy
export const saidUnkept = (v) => { if (v?.unkept) toast(`Done. This device could not keep its copy: ${v.unkept}`, "long"); };
import { ahead as videoAhead, hold as holdVideo, letGo as letVideosGo } from "../../shared/video/video.js";
import * as here from "../../here.js";
import { photoMap, readyMap, mapSoon, forgetMap } from "./map.js";
import { withDoubted, photoDates } from "./doubted.js";
import { addedText } from "./added.js";
import { currentSpace, inOrg } from "../../space.js";
import { photoPeople, photoSame, personHead, personIn } from "./people.js";
import { photoAlbums, photoAlbum, picker, later } from "./albums.js";
import { addShared } from "./pick.js";
import { selecting } from "./select.js";
import { without } from "./leaves.js";
import "./archive.js";
import { lines, dayName, today } from "./days.js";
import { rail } from "./rail.js";
import { andSimilar, countOn } from "./series.js";
import { columns, photoAt, rowOf, zooms } from "./sizes.js";
import { saver } from "./many.js";
import "./corrections.js";
import { underMouse } from "./moment.js";
import { photo } from "./viewer.js";
import { foundBy } from "./phototext.js";
import { sharedPhoto } from "./sharedphoto.js";
import { giving, words } from "./giving.js";
import { squares as grid } from "./squares.js";
import { watched } from "../../shared/take/watched.js";
import { bell, visit } from "./news.js";
import { talk, counts as talkCounts } from "./talk.js";
import { onPhone, phoneBackup } from "./phone.js";
import { memoriesRow, photoMemory } from "./memories.js";
import { firstRun, going } from "./out.js";
import { trashDays } from "./trash.js";
import { photoEdit } from "./editor.js";
import { photoCompare, forgetChoices } from "./compare.js";
import { photoCollage } from "./collage/collage.js";
import { photoCollages } from "./collage/collages.js";
import { photoClean, forgetClean } from "./clean.js";
import { elsewhere } from "../../one-search.js";
import { photoTogether, togetherButton } from "./collage/together.js";
import { photoTrim } from "./trim.js";
import { searched, suggestions, typedIn, viewOf } from "./search.js";
import { day, heading as monthName, told as inWords, under, SURE } from "./said.js";
import { walks } from "./keys.js";
import { trouble } from "./trouble.js";
import "./manylooks.js";
import "./manylike.js";
import { read as readAll, colours as coloursOf, complete, SIDE } from "./glances.js";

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
export function forgetSession() { forgetChoices(); forgetClean(); letVideosGo(); forgetMap(); session = null; base = null; warmedAt = -Infinity; ready_.clear(); months.clear(); views.clear(); sharedViews.clear(); libraries.clear(); viewBytes = 0; wanted = []; }
const hi = devicePixelRatio > 1.5;
// where the map's tiles are, under this opening's token (map.js)
export const tileBase = () => base;
// Which edits a photo shows with (`edit` in what the device says of it): with
// others it is another picture, so another address
const edits = new Map();
export function noted(entries) { for (const e of entries) if (e.edit) edits.set(e.id, e.edit); else edits.delete(e.id); return entries; }
export const editOf = (id) => edits.get(id);
const named = (id) => (edits.has(id) ? `${id}.${edits.get(id)}` : id);
export const tileUrl = (id) => `${base}${hi ? "g2" : "g"}/${named(id)}`;
// a screen of tiles as one small picture (commonty-photos-render, sheet):
// each SHEET_CELL pixels square, SHEET_ACROSS to a row
const sheetUrl = (ids) => `${base}gs/${ids.join("-")}`;
// every photo of a view in 16 colours (glances.js): kept with its months, so
// forgotten with them
const glancesOf = (view) => months.get(`${view}/glances`);
function glanceOf(rgba) {
  const c = el("canvas", { className: "glance", width: SIDE, height: SIDE });
  c.getContext("2d", { willReadFrequently: true }).putImageData(new ImageData(rgba, SIDE, SIDE), 0, 0);
  return c;
}
const SHEET_CELL = 96, SHEET_ACROSS = 8, SHEET_MOST = 160;
export const screenUrl = (id) => `${base}s/${id}`;
// a piece of a photo's original at its own size, for a zoomed view (look.js)
// with its edits, those named; as it was taken for the editor
export const deepUrl = (id, level, c, r, edit) => `${base}d/${level}/${c}-${r}/${id}${edit ? `.${edit}` : ""}`;
// the editor's photo through its tools, the one drawn last (looked.js)
export const lookUrl = (id, n) => `${base}l/${n}/${id}`;
// a video's file, by ranges: its opening seconds from this device, the rest
// as it plays (photos.rs, video_bytes)
export const videoUrl = (id) => `${base}m/${id}`;
// The videos on screen when the grid stops, readied to play before a tap
// (video.js, hold): each a paused player in the page, out of sight, that
// the viewer takes over.
const HELD_ON_SCREEN = 2;
let shelf = null;
// `ids` are the library's; `url` names a shared album's instead
export function readyVideos(ids, url = videoUrl) {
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
// stage in device pixels (viewer.css, .ph-stage), made by the device as a
// bitmap, so the window only copies pixels and draws them one for one.
function stageBox() {
  return [innerWidth, innerHeight].map((n) => Math.max(1, Math.round(n * devicePixelRatio)));
}
export const viewUrl = (id) => { const [w, h] = stageBox(); return `${base}v/${w}x${h}/${named(id)}`; };
// the device fits these to the viewer next, on its own threads, before
// anything asked earlier (photos_fit.rs)
export function fitAhead(ids) {
  if (!ids.length) return;
  const [w, h] = stageBox();
  invoke("photos", { action: { do: "ahead", ids: ids.slice(0, 200), fit: `${w}x${h}` } }).catch(() => {});
}
// decoded pictures kept ready, the newest in, the oldest out
const ready_ = new Map();
const MOST_READY = 1200;
export function decoded(url) {
  let p = ready_.get(url);
  if (p) { ready_.delete(url); ready_.set(url, p); return p; }
  const img = el("img", { decoding: "async", src: url });
  p = img.decode().then(() => img, () => null);
  ready_.set(url, p);
  while (ready_.size > MOST_READY) ready_.delete(ready_.keys().next().value);
  return p;
}

// Small pictures, a few at once: WebKit decodes each on a thread of its own, and
// the hundreds of an album at once end the page where it may open 1024 files.
// One no longer wanted when its turn comes is let go. The person's own and a
// shared album's each have their places: a shared one may wait for the network
const THUMBS_AT_ONCE = 6;
const places = () => ({ waiting: [], now: 0 });
export const ownThumbs = places(), sharedThumbs = places();
export function thumb(from, url, wanted = () => true) {
  if (ready_.has(url)) return decoded(url);
  return new Promise((came) => { from.waiting.push({ url, wanted, came }); nextThumb(from); });
}
function nextThumb(from) {
  while (from.now < THUMBS_AT_ONCE && from.waiting.length) {
    const { url, wanted, came } = from.waiting.shift();
    if (!wanted()) { came(null); continue; }
    tileStats.thumbsMost = Math.max(tileStats.thumbsMost, ++from.now);
    decoded(url).then((img) => { from.now--; came(img); nextThumb(from); });
  }
}
// a square of a shared album, or of what may be added to it: its picture is
// read once it is near the screen
const squares = new WeakMap(); // square -> { from, url, put, near, asked }
let nearby = null;
export function squarePicture(from, b, url, put) {
  if (ready_.has(url)) { decoded(url).then((img) => { if (img) put(img); }); return; }
  nearby ??= new IntersectionObserver((seen) => {
    for (const { target, isIntersecting } of seen) {
      const s = squares.get(target);
      s.near = isIntersecting;
      if (!s.near || s.asked) continue;
      s.asked = true;
      thumb(s.from, s.url, () => s.near && target.isConnected).then((img) => {
        if (!img) { s.asked = false; return; }
        nearby.unobserve(target);
        s.put(img);
      });
    }
  }, { rootMargin: "600px" });
  squares.set(b, { from, url, put, near: false, asked: false });
  nearby.observe(b);
}

// The grid's pictures (photos.md, Browsing): each read, decoded and fitted
// to its tile's size in device pixels by the page (createImageBitmap, then
// one draw into a canvas of its own that keeps its pixels). An <img> the
// window had decoded was decoded again on the page's thread as it came on
// screen (WebKit lets go of small pictures' pixels and decodes them as it
// paints): 2.6 ms of every frame of a scroll, all of a frame on a laptop
// busy with builds (2026-12-19). Decoded here, not in a worker: WebKitGTK's
// worker does not hold createImageBitmap in a composited window. At most DECODING_MOST
// at once, the most wanted first: what a tile waits on before what is read
// ahead, and a newer read-ahead drops what of the last still waits. Kept
// within a budget in bytes, the least recently wanted out first; one made
// for a tile at least three quarters the size asked serves (Home's guess at
// the grid, a window a little wider), else it is made again.
const tiles = new Map(); // url -> { p, key, url, px, urgent, waiting }
let tileBytes = 0;
const MOST_TILE_BYTES = 160 * 2 ** 20;
const DECODING_MOST = 6;
let waiting = [], decodingTiles = 0;
// the picture of a tile as the page decodes it: its bytes read and made a
// bitmap, cut square from the middle and fitted to the tile's size in one
// draw, the bitmap let go
function cropOf(bitmap, px) {
  const c = el("canvas", { width: px, height: px }), side = Math.min(bitmap.width, bitmap.height);
  // in memory, not on the GPU: WebKitGTK draws nothing of a GPU canvas that
  // was taken out of the page and put back (every tile, after the viewer)
  const g = c.getContext("2d", { willReadFrequently: true });
  g.imageSmoothingQuality = "high";
  g.drawImage(bitmap, Math.floor((bitmap.width - side) / 2), Math.floor((bitmap.height - side) / 2), side, side, 0, 0, px, px);
  bitmap.close();
  return c;
}
async function byBitmap(r) {
  let answer;
  try {
    answer = await fetch(r.url);
  } catch {
    // a read the page may not make: the window's own <img> reads it
    return byImage(r);
  }
  let c = null;
  try {
    if (!answer.ok) throw new Error(String(answer.status));
    c = cropOf(await createImageBitmap(await answer.blob()), r.px);
  } catch {
    // no picture for this one (none made, or one this engine cannot read)
  }
  done(r, c);
}
// what the grid did, for the walk's PhotosScrollLoad: tiles decoded, the most decodes at once, draws, and videos read ahead
export const tileStats = { decodes: 0, inFlightMost: 0, thumbsMost: 0, draws: 0, videosAhead: 0 };
function byImage(r) {
  const img = el("img", { decoding: "async", src: r.url });
  img.decode().then(() => img, () => null).then((got) => done(r, got));
}
// where the engine has no bitmaps the window decodes them as before (the
// walk's way back to that, which PhotosScrollLoad must tell apart: walk.rs)
function decodeTile(r) {
  tileStats.decodes++;
  if (window.__walkTilesByImage || typeof createImageBitmap === "undefined") byImage(r); else byBitmap(r);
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
    decodeTile(r);
  }
}
// a tile's picture, `px` device pixels square: a canvas, an <img> where no
// bitmap could be made, or null when there is none to draw
function tilePicture(url, px) {
  const r = tileEntry(url, px, true);
  pumpTiles();
  return r.p;
}
// tiles no longer wanted (their row was scrolled past): those not begun yet
// never are, so what is on screen now does not wait behind them
function dropTiles(urls) {
  for (const u of urls) {
    const r = tiles.get(u);
    if (!r?.waiting) continue;
    waiting.splice(waiting.indexOf(r), 1);
    tiles.delete(u);
    tileBytes -= r.px * r.px * 4;
    r.resolve(null);
  }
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
export const views = new Map(); // url -> { p, bytes }
let viewBytes = 0;
const MOST_VIEW_BYTES = Math.min(256, (navigator.deviceMemory ?? 8) * 32) * 2 ** 20;
export function picture(id) {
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
export function ahead(ids) {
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

// view/month -> { count, p }: a month read again when the summary counts
// it differently (photos added or taken away meanwhile, an import under
// way), so its rows never show empty places
const months = new Map();
const inMonth = (m, entries) => { for (const e of entries) e.month = m; return entries; };
export function month(view, m, count) {
  const key = `${view}/${m}`;
  const had = months.get(key);
  if (had && (count === undefined || had.count === count)) return had.p;
  const p = invoke("photos", { action: { do: "month", view, month: m, dpr: devicePixelRatio } }).then((l) => noted(inMonth(m, l)));
  // a month that could not be read is asked again next time
  const kept = { count, p: p.catch((e) => { if (months.get(key) === kept) months.delete(key); throw e; }) };
  months.set(key, kept);
  return kept.p;
}
// a view the device puts together as it is opened: a search, a person's photos
const made = (view) => typedIn(view) !== null || personIn(view) !== null;
// a view's months, newest first: as it was last opened, else asked for
export const monthsOf = async (view) => opens.get(view)?.summary ?? invoke("photos", { action: { do: made(view) ? "open" : "summary", view, today: today() } }).then((o) => o.summary ?? o);
// the screen now shown reads its photos again, as for another device's change
export const again = () => { forgetMonths(); window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["photos"] } })); };
export function forgetMonths() { months.clear(); opens.clear(); }
// the last answer to "open", by view: the grid is drawn from it at once
// while the device answers again
const opens = new Map();
// what an "open" waits before the page says the device is busy
const SLOW_OPEN = 1500;

// Home readies the timeline's first screen of tiles, decoded, so Photos
// opens drawn from pictures already here (at most once a minute)
let warmedAt = -Infinity;
let mapIn = 0;
export function warm() {
  if (performance.now() - warmedAt < 60_000) return;
  warmedAt = performance.now();
  invoke("photos", { action: { do: "open", view: "timeline", dpr: devicePixelRatio } }).then((o) => {
    if (!base) { base = `${scheme}${o.token}/`; session = Promise.resolve(); }
    const cols = columns(innerWidth, innerWidth < 600), rows = Math.ceil((innerHeight * cols) / innerWidth) + 1;
    const px = tilePx(Math.floor((innerWidth - 4 * (cols - 1)) / cols));
    const first = noted(o.first?.entries ?? []).slice(0, cols * rows);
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


const VIEWS = [
  { key: "timeline", label: "Photos", icon: "photos" },
  { key: "albums", label: "Albums", icon: "all" },
  { key: "favourites", label: "Favourites", icon: "heart" },
  { key: "people", label: "People", icon: "person" },
  { key: "collages", label: "Collages", icon: "grid" },
  { key: "archive", label: "Archive", icon: "archive" },
  { key: "clean", label: "Clean up", icon: "spark" },
  { key: "map", label: "Map", icon: "globe" },
  { key: "hidden", label: "Hidden", icon: "lock", apart: true },
  { key: "trash", label: "Trash", icon: "trash" },
  { key: "import", label: "Import", icon: "download", monty: "photos.import-tab" },
  { key: "settings", label: "Backup", icon: "upload" },
];

// Hidden (photos.md, Browsing): opened only after the device's own check,
// asked for here on the page, and locked again once the person leaves
// Hidden and its photos
let hiddenOpen = false;
let inHidden = false, inTrash = false;
// Hidden, and Hidden's own Trash
export const hiddenView = (view) => view === "hidden" || view === "hiddenTrash";
export function nowIn(hidden, trash = false) { inHidden = hidden; inTrash = trash; }
// a photo in Hidden or Trash is no business of Monty's (lent.js)
export const notMontys = () => inHidden || inTrash;
export function leftHidden() {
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
      await invoke("photos", { action: { do: "openHidden" }, pin: take("hidden-pin") });
      hiddenOpen = true;
      go("photos", { view: "hidden" });
    } catch (e) { fail(e); show.disabled = false; }
  } });
  const ask = el("section", { className: "ph-ask", role: "dialog", ariaModal: "true", ariaLabelledby: "hidden-title" },
    el("span", { className: "ph-ask-lock" }, icon("lock", 22)),
    el("h2", { id: "hidden-title", text: "Hidden photos" }),
    el("c-pin", { id: "hidden-pin", label: "Device PIN" }), show);
  ask.addEventListener("keydown", (e) => { if (e.key === "Enter") show.click(); });
  // a device whose check needs no PIN typed here opens at once
  invoke("photos", { action: { do: "openHidden" }, pin: null }).then(() => { hiddenOpen = true; if (ask.isConnected) go("photos", { view: "hidden" }); }, () => {});
  setTimeout(() => ask.querySelector("c-pin")?.focus(), 0);
  return el("div", { className: "ph-page ph-hidden-ask" }, nav, el("main", { className: "ph-main ph-locked" }, veil(60), ask));
}

export function side(at) {
  const nav = el("c-sidenav", { className: "ph-nav", dataset: { monty: "photos.nav" } });
  // a family's or an organisation's space has its library and its albums;
  // the rest is the person's own
  nav.active = at;
  // on a phone his corner is the photos', and he is in the list (corner.css)
  const all = [...(inOrg() ? VIEWS.filter((v) => ["timeline", "albums"].includes(v.key)) : VIEWS), ...(handheld() ? [{ key: "monty", label: "Ask Monty", icon: "comments", apart: true }] : [])];
  if (inOrg()) nav.tabs = all; else withDoubted(nav, all);
  nav.addEventListener("change", async (e) => {
    const v = e.detail;
    if (v === "monty") { nav.active = at; return document.querySelector("#monty .m-btn")?.click(); }
    if (v === "albums") return go("photoAlbums");
    if (v === "collages") return go("photoCollages");
    if (v === "clean") return go("photoClean", {});
    if (v === "people") return go("photoPeople");
    if (v === "map") return go("photoMap");
    if (v === "dates") return go("photoDates");
    if (v === "settings") return go("photoSettings");
    if (v === "import") return go("photoImport");
    go("photos", { view: v });
  });
  // in a narrow window the menu is a row wider than the window
  requestAnimationFrame(() => { const b = nav.querySelector('[aria-selected="true"]'); if (b) nav.scrollLeft = b.offsetLeft - nav.offsetLeft - (nav.clientWidth - b.offsetWidth) / 2; });
  // a page with a grid gets the map ready once its photos are (photos.render)
  if (["albums", "import", "settings"].includes(at)) { clearTimeout(mapIn); mapIn = setTimeout(readyMap, 1000); }
  if (at !== "map") for (const on of ["pointerover", "focusin"]) nav.addEventListener(on, (e) => { if (e.target.closest("button")?.textContent.trim() === "Map") mapSoon(); });
  return nav;
}

// The timeline: rows of square tiles, months as headers. Only rows near the
// screen are in the page; tiles appear when their picture is decoded.
export const photos = {
  frame: "app",
  service: "Photos",
  settings: "photosSettings",
  ...searched,
  asTyped: inOrg, // the timeline hears its own
  render(p) {
    // a notice's place is the album it is about (photos_news.rs)
    if (inOrg() || p.album) {
      const page = photoShared.render({ ...(p.album ? { album: p.album } : { space: currentSpace(), shared: p.shared }), at: p.at, visit: p.visit, from: ["photos", p.album ? { album: p.album } : {}] });
      photos.leave = () => { photoShared.leave(); photos.changed = null; };
      photos.changed = photoShared.changed;
      return page;
    }
    let view = p.view ?? "timeline";
    photos.leave = leftHidden;
    if (hiddenView(view) && !hiddenOpen) return hiddenAsk(side("hidden"));
    inHidden = hiddenView(view);
    const scroller = el("div", { className: "ph-scroll", tabIndex: 0, ariaLabel: "Photos", role: "region" });
    const sizer = el("div", { className: "ph-sizer" });
    scroller.append(sizer);
    // the timeline is called by the month at the top of the grid
    const titleOf = () => { const typed = typedIn(view); return typed === null ? { timeline: "", archive: "Archive", favourites: "Favourites", hidden: "Hidden", hiddenTrash: "Hidden photos in Trash", trash: "Trash" }[view] ?? "" : `“${typed}”`; };
    const other = hiddenView(view) ? el("c-button", { variant: "secondary", size: "small", label: view === "hidden" ? "Trash" : "Back to Hidden",
      onclick: () => go("photos", { view: view === "hidden" ? "hiddenTrash" : "hidden" }) }) : null;
    const addSome = async () => {
      try { const r = await invoke("photos", { action: { do: "add" } }); if (!r.length) return; forgetMonths(); toast(...addedText(r)); go("photos", { view }); } catch (e) { fail(e); }
    };
    const add = el("span", { className: "ph-add" }, el("button", { type: "button", className: "ph-btn primary", text: "Add photos", onclick: addSome }), el("c-iconbutton", { label: "Add photos", icon: "plus", onclick: addSome }));
    let counted = ""; // how many the view holds, in words
    const empty = view === "trash" ? el("button", { type: "button", className: "ph-btn", text: "Empty Trash", dataset: { monty: "photos.empty-trash" }, onclick: () => {
      const ask = confirmPopup({ title: "Empty Trash?", yes: "Empty Trash",
        text: `Everything in Trash will be deleted for good${counted ? `: ${counted}` : ""}. This cannot be undone.`,
        onyes: async () => {
          try { await invoke("photos", { action: { do: "emptyTrash" } }); } catch (e) { fail(e); throw e; }
          forgetMonths();
          go("photos", { view });
        } });
      // a second Enter on the button that asked is not an answer
      ask.el.querySelector(".quiet").focus();
    } }) : null;
    const count = el("span", { className: "ph-count" });
    const heading = el("h1", { text: titleOf() }), meant = el("div", { className: "ph-suggest" });
    const who = personIn(view) === null ? [] : personHead(personIn(view), heading);
    const head = el("div", { className: "ph-head" }, who[0], heading, count, el("span", { className: "grow" }), empty, other, view === "timeline" || typedIn(view) !== null ? add : null, who[1]);
    add.hidden = view !== "timeline";
    // quiet word on the page when the device is slow or could not answer:
    // the grid stays as it was
    const note = el("span", { className: "ph-note", role: "status" });
    head.insertBefore(note, head.querySelector(".grow"));
    const backup = going();
    if (view === "timeline") { head.querySelector(".grow").after(backup.el); backup.start(); }
    if (empty) { empty.before(trashDays()); head.classList.add("ph-two"); }
    const years = rail({ scroller, name: monthName });
    const walk = walks({ scroller, layout: () => layout, row: (i) => rows.get(i), draw: () => draw() });
    const page = el("div", { className: "ph-page ph-timeline" }, side(typedIn(view) !== null ? "timeline" : who.length ? "people" : hiddenView(view) ? "hidden" : view), el("main", { className: "ph-main" }, head, meant, el("div", { className: "ph-box" }, scroller, years.bar)));

    let layout = []; // { top, height, kind: "head"|"days"|"row", month, label, days, start, n }
    const saving = saver();
    // photos on their way out of this view are gone from the grid at once.
    // What another device or this one says meanwhile waits for `done`
    let moving = 0;
    const leave = async (entries) => {
      moving++;
      const was = { summary, top: scroller.scrollTop, of: view }, next = await without(months, view, summary, entries);
      const draws = (s) => { if (!left && view === was.of) { shown = ""; show({ ...opens.get(view), summary: s, first: null }); scroller.scrollTop = was.top; } };
      draws(next.summary);
      return { done() { moving--; }, back() { moving++; next.back(); draws(was.summary); } };
    };
    const sel = selecting({ scroller, head, view: () => view, months: () => summary, save: saving.save, leave });
    underMouse(scroller);
    head.querySelector(".grow").after(sel.button);
    page.append(saving.box);
    queueMicrotask(saving.follow); // one begun before this page was opened
    let tile = 0, cols = 1;
    const GAP = 4, HEAD = 44, DAYS = 30;
    let summary = [];
    let starts = []; // { month, top }
    let towns = null; // "202612/24" -> the town most of the day's photos are from
    const rows = new Map(); // index -> element
    let left = false; // another screen is shown
    let goTo = p.at ?? 0;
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
    let lastTop = 0, lastT = performance.now(), speed = 0, far = false, quick = false, anew = false;
    // the scroller as the last frame read it, once: reading it again after
    // the page changed would lay the page out again in the middle of a frame
    const at = { top: 0, h: 0, w: 0 };
    // one draw a frame however many scroll events came in it
    let drawing = false;
    const drawSoon = () => { if (!drawing) { drawing = true; requestAnimationFrame(() => { drawing = false; draw(); }); } };
    // the grid moved: drawn at once, so that what comes on screen has its
    // tiles in this very frame; more in the same frame waits for the next
    let drewNow = false;
    const drawNow = () => {
      if (drewNow || drawing) { drawSoon(); return; }
      drewNow = true;
      requestAnimationFrame(() => { drewNow = false; });
      draw();
    };
    // the view's glances: read once the first screen has drawn, and again in
    // a drag while some are still being made
    let glancesAt = -Infinity, reading = false;
    const readGlances = (wait = 5000) => {
      if (hiddenView(view) || made(view) || !base || reading || performance.now() - glancesAt < wait || complete(glancesOf(view), summary)) return;
      glancesAt = performance.now();
      reading = true;
      fetch(`${base}gl/${view}`).then(async (a) => { if (a.ok) { const g = readAll(await a.arrayBuffer()); if (!left) months.set(`${view}/glances`, g); } })
        .catch((e) => console.info("photos: glances", e)).then(() => { reading = false; });
    };

    function build() {
      builtFor = sizer.clientWidth;
      const w = sizer.clientWidth;
      cols = columns(w, phoneish());
      tile = Math.floor((w - GAP * (cols - 1)) / cols);
      layout = [];
      let y = memories?.high() ?? 0;
      if (y) sizer.prepend(memories.el); else memories?.el.remove();
      starts = [];
      for (const m of summary) {
        starts.push({ month: m.month, top: starts.length ? y : 0 }); // memories stand above the first
        // the first is in the head already
        if (starts.length > 1 || view !== "timeline") {
          layout.push({ top: y, height: HEAD, kind: "head", month: m.month, label: monthName(m.month) });
          y += HEAD;
        }
        for (const line of lines(m.days ?? [[0, m.count]], cols)) {
          // a year, a season or a month of which no day is known has its own heading alone
          if (m.days?.some(([d]) => d)) { layout.push({ top: y, height: DAYS, kind: "days", month: m.month, count: m.count, days: line.days }); y += DAYS; }
          for (const r of line.rows) {
            layout.push({ top: y, height: tile + GAP, kind: "row", month: m.month, count: m.count, start: r.start, n: r.n });
            y += tile + GAP;
          }
        }
      }
      named = "";
      sizer.style.height = `${y}px`;
      // back where it was left, or where the photo last looked at is when that
      // is off the screen
      if (p.see && scroller.clientHeight) {
        walk.at(p.see.month, p.see.index);
        const r = layout.find((x) => x.kind === "row" && x.month === p.see.month && p.see.index >= x.start && p.see.index < x.start + x.n);
        if (r && (r.top < goTo || r.top + tile > goTo + scroller.clientHeight)) goTo = Math.max(0, r.top - (scroller.clientHeight - tile) / 2);
        p.see = null;
      }
      // once the grid is on the page: before that a place given to it is forgotten
      if (goTo && scroller.clientHeight) { scroller.scrollTop = goTo; goTo = 0; }
      // where each month starts, for the walk
      window.__photos.months = starts.map((m) => m.top);
      years.set(starts);
      for (const r of rows.values()) r.remove();
      rows.clear();
      aheadRows = "";
      anew = true;
      draw();
    }
    // above the newest month (memories.js); what the person looks at stays
    // where it is when the row comes or goes
    const memories = view === "timeline" ? memoriesRow((by) => {
      if (left || !layout.length) return;
      goTo = scroller.scrollTop ? Math.max(0, scroller.scrollTop + by) : 0;
      build();
    }) : null;
    const phoneish = () => scroller.clientWidth < 600;
    // the other size of tile: the photo under the hand stays under it, or with
    // the keys the one in the middle
    zooms(scroller, { phone: phoneish, change: (x, y) => {
      if (!layout.length) return;
      const box = scroller.getBoundingClientRect(), down = (y ?? box.top + box.height / 2) - box.top, top = scroller.scrollTop + down;
      const held = photoAt(layout, find(top), (x ?? box.left) - box.left, top, tile, GAP), focus = walk.held();
      build();
      const r = held && rowOf(layout, held);
      if (r) scroller.scrollTop = Math.max(0, r.top + held.part * tile - down);
      if (focus) walk.hold(focus);
      clearTimeout(settle);
      settle = setTimeout(onScreen, 80);
    } });

    // how many photos the layout has on the screen now, drawn or not (the walk)
    window.__photos.due = () => layout.reduce((n, r) => n + (r.kind === "row" && r.top + tile > scroller.scrollTop && r.top < scroller.scrollTop + scroller.clientHeight ? r.n : 0), 0);

    function find(y) {
      let lo = 0, hi = layout.length - 1;
      while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (layout[mid].top <= y) lo = mid; else hi = mid - 1; }
      return lo;
    }

    // The days over a row, each where its first photo is
    function dates(r) {
      return r.days.map((d, i) => {
        const label = d.day ? dayName(r.month, d.day) : monthName(r.month); // its day is not known
        const e = el("div", { className: "ph-date", role: "heading", ariaLevel: "3" }, el("span", { text: label }));
        const town = towns?.get(`${r.month}/${d.day}`);
        if (town) e.firstChild.append(el("small", { text: town }));
        e.style.left = `${d.at * (tile + GAP)}px`;
        e.style.width = `${(i === r.days.length - 1 ? cols - d.at : d.n) * (tile + GAP) - GAP}px`;
        sel.date(e, r.month, r.count, d, label);
        return e;
      });
    }
    const townOf = (m, e) => (towns && !(e.sure > SURE.month) ? towns.get(`${m}/${new Date((e.taken + (e.offset ?? 0) * 60) * 1000).getUTCDate()}`) : undefined);
    // the days' towns, once the first screen has drawn: it waits for none
    const readTowns = () => {
      const of = view;
      invoke("photos", { action: { do: "dayTowns", view } }).then((all) => {
        if (left || of !== view) return;
        towns = new Map(all.map(([m, d, town]) => [`${m}/${d}`, town]));
        for (const [i, rowEl] of rows) if (layout[i].kind === "days") rowEl.replaceChildren(...dates(layout[i])); else for (const t of rowEl.children) if (t.entry) t.ariaLabel = inWords(t.entry, townOf(layout[i].month, t.entry)) + andSimilar(t.entry);
      }, (e) => console.info("photos: towns", e));
    };
    // the month at the top of the grid, in the head; the other views keep
    // their name and say it in place of how many there are
    let named = "", namedOf = 0;
    function monthSaid() {
      const m = layout[find(at.top + 1)]?.month;
      const of = view === "timeline" || at.top > HEAD ? m : -1;
      if (named && of === namedOf) return; // (a name made anew is a tenth of a frame)
      namedOf = of;
      const say = of === -1 ? counted : monthName(m);
      named = say;
      (view === "timeline" ? heading : count).textContent = say;
    }

    // a tile, before it is known whose
    function place() {
      const b = el("button", { type: "button", className: "ph-tile", tabIndex: -1 });
      b.style.width = b.style.height = `${tile}px`;
      return b;
    }
    const rowsOf = (r) => [...rows].filter(([i]) => layout[i].month === r.month && layout[i].kind === "row").map(([, x]) => x);
    const said = (r) => rowsOf(r).some((x) => x.querySelector(".ph-trouble"));
    // a month that could not be read says so, once, in the first of its rows
    // that is drawn
    function unread(rowEl, r, e) {
      rowEl.replaceChildren();
      if (said(r)) return;
      // (a photo alone in its row, whose picture did not come either)
      for (const x of rowsOf(r)) if (x.lost) x.replaceChildren();
      rowEl.append(trouble(el("div", { className: "ph-trouble", role: "status" }), "These photos could not be read", e, () => {
        for (const [i, x] of [...rows]) if (layout[i].kind === "row" && layout[i].month === r.month) { x.remove(); rows.delete(i); }
        draw();
      }));
    }
    // `rough`: a small picture first, from the screen's sheet (`sheets`), and
    // the tiles' own once that is there
    async function fill(rowEl, r, rough) {
      // in this frame, before its month is read: the tiles in their colours
      const early = [];
      if (quick) {
        const seen = Array.from({ length: r.n }, (_, c) => coloursOf(glancesOf(view), r.month, r.count, r.start + c));
        if (seen.some(Boolean)) for (const g of seen) {
          const b = place();
          if (g) b.append(glanceOf(g));
          early.push(b);
        }
        rowEl.append(...early);
      }
      let entries, wrong;
      try { entries = await month(view, r.month, r.count); } catch (e) { wrong = e; }
      // a row taken out meanwhile (scrolled past, the grid built again or
      // left) fills nothing: a picture is one canvas, and it would take it
      // from the tile on screen
      const gone = () => left || rowEl.parentNode !== sizer;
      if (gone()) return;
      if (wrong) { unread(rowEl, r, wrong); return; }
      const part = entries.slice(r.start, r.start + r.n);
      rowEl.tiles = part.map((e) => tileUrl(e.id));
      const own = [];
      let lost = 0;
      rowEl.sharpen = () => { rowEl.sharpen = null; for (const f of own) f(); };
      for (const b of early.splice(part.length)) b.remove();
      for (const [i, e] of part.entries()) {
        const b = early[i] ?? place();
        b.ariaLabel = inWords(e, townOf(r.month, e)) + andSimilar(e);
        b.dataset.id = e.id;
        b.onpointerdown = () => picture(e.id);
        b.onclick = (ev) => { if (!sel.click(b, ev)) go("photo", { view, id: e.id, month: r.month, media: e.media, w: e.w, h: e.h, tapped: performance.now() }); };
        sel.tile(b, r.month, e);
        countOn(b, e);
        if (!early[i]) rowEl.append(b);
        // nothing the grid can draw (a video, HEIC, a file too large to
        // read whole): a tile that says what it is, never an empty place
        const none = () => {
          if (b.classList.contains("none")) return;
          b.classList.add("none");
          b.append(icon(e.media === 1 ? "play" : "photos", 22));
          if (e.media === 1) b.append(el("span", { className: "ph-dur", text: duration(e.duration) }));
        };
        if (Number.isInteger(e.left)) b.append(el("span", { className: "ph-left-days", text: e.left === 1 ? "1 day" : `${e.left} days` }));
        if (e.tile === false) none();
        if (window.__photos.first < 0) window.__photos.asked++;
        own.push(() => tilePicture(tileUrl(e.id), tilePx(tile)).then((pic) => {
          if (gone()) return;
          for (const c of b.querySelectorAll(".rough, .glance")) c.remove();
          if (!pic) {
            none();
            // not one of them came though the device has them: it is said once, not a wall of empty tiles
            if (e.tile === false || ++lost < part.length) return;
            rowEl.lost = true;
            if (lost > 1 || said(r)) unread(rowEl, r, new Error(`${lost} small pictures did not come`));
            return;
          }
          if (b.classList.contains("none")) { b.classList.remove("none"); b.replaceChildren(); }
          // the drawn picture itself, never a copy that would decode again
          b.prepend(pic.isConnected && pic.tagName === "IMG" ? pic.cloneNode() : pic);
          // drawn: now the rest of what is near, and the screen's pictures and videos ahead
          if (window.__photos.first < 0) { window.__photos.first = performance.now() - began; drawSoon(); setTimeout(onScreen, 0); setTimeout(() => readGlances(0), 200); setTimeout(readTowns, 200); }
          // a video's opening read ahead only while the grid moves slowly
          // enough to look at (a megabyte each, for tiles a fling passes)
          if (e.media === 1) { b.append(el("span", { className: "ph-dur", text: duration(e.duration) })); if (speed <= 0.3) { tileStats.videosAhead++; videoAhead(videoUrl(e.id)); } }
          if (e.flags & 1) b.append(el("span", { className: "ph-fav", ariaHidden: "true" }));
          if (e.film) b.append(el("span", { className: "ph-film", ariaHidden: "true" }));
        }));
        if (e.film) b.dataset.film = JSON.stringify(e.film); else delete b.dataset.film;
      }
      foundBy(view, rowEl).catch((e) => console.info("photos: what the text says", e));
      // or the drag ended while its month was read
      if (!rough || !far) rowEl.sharpen();
    }

    // The screen while the scroll bar is dragged: its photos small, as one
    // picture. A tile each is a read and a decode each, some 50 ms a screen,
    // and the bar passes a screen a frame. Two at a time; of the screens that
    // wait, the newest alone. The tiles' own come when no screen waits
    let sheetsOut = 0, sheetNext = null;
    function sheets(list) {
      sheetNext = list;
      if (sheetsOut >= 2) return;
      sheetNext = null;
      sheetsOut++;
      // one that did not come: the tiles' own pictures come all the same
      sheet(list).catch((e) => console.info("photos: sheet", e)).then(() => {
        sheetsOut--;
        if (left) return;
        if (sheetNext) sheets(sheetNext); else if (!sheetsOut) sharpen();
      });
    }
    async function sheet(list) {
      await Promise.all(list.map((x) => x.filled));
      const want = list.filter((x) => x.parentNode === sizer)
        .flatMap((x) => [...x.children]).filter((b) => b.dataset.id && bare(b)).slice(0, SHEET_MOST);
      if (!want.length) return;
      const answer = await fetch(sheetUrl(want.map((b) => b.dataset.id)));
      if (!answer.ok) return;
      const all = await createImageBitmap(await answer.blob());
      want.forEach((b, i) => {
        if (!bare(b) || !b.isConnected) return;
        const c = el("canvas", { className: "rough", width: SHEET_CELL, height: SHEET_CELL });
        c.getContext("2d", { willReadFrequently: true })
          .drawImage(all, (i % SHEET_ACROSS) * SHEET_CELL, Math.floor(i / SHEET_ACROSS) * SHEET_CELL, SHEET_CELL, SHEET_CELL, 0, 0, SHEET_CELL, SHEET_CELL);
        b.replaceChildren(c);
      });
      all.close();
    }
    // no picture yet, its colours at most
    const bare = (b) => !b.firstElementChild || b.firstElementChild.className === "glance";
    const sharpen = () => { for (const r of rows.values()) r.sharpen?.(); };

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
        for (const t of rowEl.children) if (t.dataset.id && !t.firstElementChild) window.__photos.blank++;
      }
    }
    // the read-ahead rows as last asked for: asked again only when they change
    let aheadRows = "";
    function drawn() {
      at.top = scroller.scrollTop; at.h = scroller.clientHeight; at.w = scroller.clientWidth;
      const top = at.top, h = at.h;
      const now = performance.now();
      const moved = top - lastTop;
      monthSaid();
      years.at(top, h, moved !== 0);
      speed = Math.abs(moved) / Math.max(1, now - lastT); // px per ms
      lastTop = top; lastT = now;
      // what is drawn: the screen and a screen either side, the screen alone
      // until it has drawn; what is decoded ahead: more the faster it
      // moves, in its direction
      // more than a screen since the last frame (the scroll bar dragged
      // through a large library: one of its pixels is a screen or two): the
      // screen alone, its pictures and no others, until it settles
      far = Math.abs(moved) > h;
      // so quick that a picture may come late: its colours stand there first
      quick = anew || Math.abs(moved) > h / 4;
      anew = false;
      if (quick) readGlances();
      const side = window.__photos.first < 0 || far ? 0 : h;
      const from = find(Math.max(0, top - side)), to = find(top + h + side);
      for (const [i, r] of rows) if (i < from || i > to) { r.remove(); rows.delete(i); if (r.tiles) dropTiles(r.tiles); }
      const rough = far && typeof createImageBitmap !== "undefined";
      if (!rough) sharpen();
      let before = null; // the row over it: in the page they stand in order
      for (let i = from; i <= to; i++) {
        if (rows.has(i)) { before = rows.get(i); continue; }
        const r = layout[i];
        const rowEl = el("div", { className: { head: "ph-month", days: "ph-dates", row: "ph-row" }[r.kind] });
        rowEl.style.top = `${r.top}px`;
        rowEl.style.height = `${r.height}px`;
        if (r.kind === "head") { rowEl.textContent = r.label; rowEl.role = "heading"; rowEl.ariaLevel = "2"; }
        else if (r.kind === "days") rowEl.append(...dates(r));
        else rowEl.filled = fill(rowEl, r, rough);
        if (before) before.after(rowEl); else sizer.prepend(rowEl);
        before = rowEl;
        rows.set(i, rowEl);
      }
      if (rough) sheets([...rows.values()].filter((x) => x.filled));
      // the screen's own tiles go first: read ahead once it has drawn
      if (window.__photos.first < 0) return;
      if (far) {
        // what is next in the way it goes: its records, so its pictures are asked for at once
        const next = layout[find(Math.max(0, top + 2 * moved))];
        month(view, next.month, summary.find((m) => m.month === next.month)?.count).catch(() => {}); // asked again when it is on screen
        aheadRows = "";
        return;
      }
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
        readAhead(want.flatMap((r, k) => all[k].slice(r.start, r.start + r.n).filter((e) => e.tile !== false).map((e) => tileUrl(e.id))), tilePx(tile));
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
        rowsNear.forEach((r, k) => all[k].slice(r.start, r.start + r.n).forEach((e, c) => {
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
      near((ids, videos) => { fitAhead(ids); ahead(ids); readyVideos(videos); window.__photos.aheadAt = performance.now();
        // then the map's own parts, once the photos are ready
        clearTimeout(mapIn); mapIn = setTimeout(readyMap, 1000); });
    };
    // stopped: the screens either side too, when only this one was drawn
    const settled = () => { if (far) drawSoon(); onScreen(); };
    scroller.addEventListener("scroll", () => {
      window.__photos.scrolledAt = performance.now();
      drawNow();
      // the viewer's pictures fitted ahead only while the grid moves slowly
      // enough to look at: in a fling they would be gone before they came
      if (speed <= 0.3 && performance.now() - told > 100) { told = performance.now(); near(fitAhead); }
      clearTimeout(settle);
      if (speed > 0.3) wanted = [];
      settle = setTimeout(settled, speed > 0.3 ? 80 : 16);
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
    const show = (o) => {
      if (!base) { base = `${scheme}${o.token}/`; session = Promise.resolve(); }
      meant.replaceChildren(...suggestions(o.suggest, choose));
      const key = JSON.stringify(o.summary);
      if (key === shown) return;
      shown = key;
      if (o.first) {
        const c = o.summary.find((m) => m.month === o.first.month)?.count;
        months.set(`${view}/${o.first.month}`, { count: c, p: Promise.resolve(noted(inMonth(o.first.month, o.first.entries))) });
      }
      if (window.__photos.opened < 0) window.__photos.opened = performance.now() - began;
      summary = o.summary;
      const total = summary.reduce((n, m) => n + m.count + (m.under ?? 0), 0);
      counted = total === 1 ? "1 photo" : `${total.toLocaleString()} photos`;
      window.__photos.count = total;
      if (!total) { years.none(); heading.textContent = titleOf() || "Photos"; count.textContent = ""; }
      sel.button.hidden = !total;
      add.hidden = view !== "timeline" || !total;
      if (empty) empty.hidden = !total;
      if (!total) { sizer.replaceChildren(); layout = []; rows.clear(); heading.hidden = view === "timeline"; sizer.append(view === "timeline" ? firstRun(addSome) : el("div", { className: "empty", text: view === "trash" || view === "hiddenTrash" ? "Trash is empty" : view === "archive" ? "Nothing archived" : typedIn(view) !== null ? "Nothing found" : view === "favourites" ? "No favourites yet" : "No photos yet" }, elsewhere(typedIn(view), "photos"))); return; }
      heading.hidden = false;
      sizer.querySelector(".empty, .ph-first")?.remove();
      const first = !layout.length;
      ro.observe(scroller);
      build();
      if (!first) { readGlances(0); readTowns(); }
    };
    const kept = opens.get(view);
    if (kept) show(kept);
    // one call: this opening's token, the months, and the newest month's
    // photos, so the first screen waits on a single round trip. Slow or
    // failing, the page keeps what it shows and says so quietly; it asks
    // again while it is open
    let asking = 0, again = 0;
    let wants = view; // what is typed since is looked for on this same page
    const open = () => {
      if (left) return;
      const of = wants;
      const n = ++asking;
      const slow = setTimeout(() => { if (n === asking) note.textContent = "Waiting for this device"; }, SLOW_OPEN);
      invoke("photos", { action: { do: "open", view: of, today: today(), dpr: devicePixelRatio } }).then((o) => {
        clearTimeout(slow);
        if (n !== asking || left) return;
        if (of !== view) turn(of);
        if (!/^Importing/.test(note.textContent)) note.textContent = "";
        opens.set(view, o);
        show(o);
        // a new device is still reading the library: what has come is shown
        clearTimeout(again);
        if (o.reading) again = setTimeout(open, 2000);
      }, (e) => {
        clearTimeout(slow);
        if (n !== asking) return;
        trouble(note, shown ? "Not up to date" : "Photos could not be read", e, () => { clearTimeout(again); open(); });
        console.info("photos: open", e);
        clearTimeout(again);
        again = setTimeout(open, 3000);
      });
    };
    const turn = (to) => {
      if (typedIn(view) !== null) { opens.delete(view); for (const k of months.keys()) if (k.startsWith(`${view}/`)) months.delete(k); }
      sel.stop();
      view = p.view = to;
      towns = null;
      count.textContent = "";
      p.query = typedIn(to) ?? "";
      heading.textContent = titleOf();
      add.hidden = view !== "timeline";
      shown = "";
      scroller.scrollTop = 0;
    };
    const typing = new AbortController();
    const header = document.querySelector("c-header"), field = () => header.querySelector("input[type=search]");
    // back from a photo that was found: the words are in the field again
    if (typedIn(view) !== null && field() !== document.activeElement) field().value = typedIn(view);
    let soon = 0;
    const look = (typed) => {
      const to = viewOf(typed);
      clearTimeout(soon);
      if (to === wants) return;
      soon = setTimeout(() => {
        if (left) return;
        // Trash, Favourites and Hidden are pages of their own
        if (view !== "timeline" && typedIn(view) === null) { go("photos", { view: to, query: typed }); return; }
        wants = to;
        open();
      }, 80);
    };
    function choose(search) { field().value = search; field().focus(); look(search); }
    header.addEventListener("input", (e) => { if (e.target.matches("input[type=search]")) look(e.target.value); }, { signal: typing.signal });
    open();
    memories?.read();
    // another device's photos: read again and drawn in place, where the grid
    // was scrolled to
    photos.changed = (services) => {
      if (!services.includes("photos") || left || moving) return;
      forgetMonths();
      memories?.read();
      const top = scroller.scrollTop;
      again = setTimeout(() => {
        invoke("photos", { action: { do: "open", view, today: today(), dpr: devicePixelRatio } }).then((o) => {
          if (left) return;
          opens.set(view, o);
          shown = "";
          show(o);
          scroller.scrollTop = top;
          drawSoon();
        }, (e) => { console.info("photos: read again", e); open(); }); // which says so, and asks until it is answered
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
      // photos picked before a lock, added since
      invoke("photos", { action: { do: "addedLater" } }).then((r) => { if (r.length) { toast(...addedText(r)); if (!left) open(); } }, () => {}); // locked: told after the unlock
      watching = setTimeout(progress, running ? 2000 : 10000);
    }, () => { if (!left) watching = setTimeout(progress, 10000); });
    if (view === "timeline") watching = setTimeout(progress, 0);
    photos.leave = () => { left = true; sel.leave(); walk.leave(); backup.leave(); typing.abort(); clearTimeout(soon); ro.disconnect(); clearTimeout(mapIn); clearTimeout(settle); clearTimeout(again); clearTimeout(watching); photos.lastScroll = scroller.scrollTop; leftHidden(); };
    return page;
  },
};

function duration(ms) {
  const s = Math.round(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

// A shared album's picture: its tile ("t") or its screen picture ("s"),
// read by the device through the album (photos_albums.rs)
export const sharedUrl = (album, kind, id) => `${base}a/${album}/${kind}/${id}`;
// one the search found in a space's library, as the device names it (photos_family_find.rs)
export const spaceUrl = (picture) => `${base}a/${picture}`;
// an entry's tile (named by its hash, so a changed tile is a new picture),
// else its screen picture
export const sharedTile = (album, id, tile) => (tile ? sharedUrl(album, "t", `${id}-${tile}`) : sharedUrl(album, "s", id));
// entries that are newest first, by month
function byMonth(entries) {
  const out = [];
  // (a label is made once for each month: making one takes far longer than a date)
  let last = null;
  for (const e of entries) {
    const d = new Date((e.taken + (e.offset ?? 0) * 60) * 1000), month = `${d.getUTCFullYear()} ${d.getUTCMonth()} ${e.sure ?? 0}`;
    if (month !== last) {
      last = month;
      const label = under(e);
      if (out.at(-1)?.label !== label) out.push({ label, entries: [] });
    }
    out.at(-1).entries.push(e);
  }
  return out;
}
// what was last seen of the shared albums, kept for this opening
export const sharedViews = new Map();
// each space's family library, by the space's id
const libraries = new Map();

// One shared album: its photos, who sees it, adding and taking out photos.
// Shown at once from what this device kept, read again behind.
export const photoShared = {
  frame: "app",
  service: "Photos",
  ...searched,
  render(p) {
    // a space's family library: an album everyone in the space has, by month
    const space = p.space ?? null;
    let album = space ? libraries.get(space.id) : p.album;
    const t0 = performance.now();
    window.__shared = { first: -1, people: -1 };
    const title = el("h1", { text: space ? "Photos" : sharedViews.get(album)?.name ?? "" });
    const meta = el("span", { className: "ph-count" });
    const fresh = el("span", { className: "ph-fresh" });
    const body = el("div", { className: "ph-shared-body" });
    const tools = el("div", { className: "ph-tools-row" });
    let v = sharedViews.get(album) ?? null;
    let mode = "grid";
    let picked = new Set();
    // the family library: only the person's own photos shown, and what goes in by itself
    let own = false, gives = null;
    // the squares on the page
    let page = null;
    const given = el("p", { className: "ph-status", hidden: true });
    const shown = () => (v?.entries ?? []).filter((e) => !own || e.by === "You");
    // the photo the person comes back from, and whether they go to one
    let back = p.at, inPhoto = false;
    const openPhoto = (id) => { inPhoto = true; go("sharedPhoto", { album, id, from: p.from ?? ["photoShared", { album }], visit: seen, tapped: performance.now() }); };
    // likes and comments: how many each photo has, and the album's own
    let said = {}, talking = null, popped = null;
    // its news: on or off on this device
    let ring = null;
    // what is new since the person last looked, for as long as they are here
    let seen = p.visit ?? null;
    let read = false;
    const markNew = (b) => {
      const { first, photos, comments } = seen?.now ?? { photos: new Set(), comments: new Set() };
      const isNew = !first && photos.has(b.dataset.id);
      if (isNew && !b.querySelector(".ph-new-dot")) { b.append(el("span", { className: "ph-new-dot" })); b.ariaLabel = `New photo, ${b.ariaLabel.replace("Photo, ", "")}`; }
      b.querySelector(".ph-said")?.classList.toggle("new", !first && comments.has(b.dataset.id));
    };
    const showNew = () => {
      for (const b of body.querySelectorAll(".ph-sq[data-id]")) markNew(b);
      const { first, photos, comments } = seen.now;
      fresh.textContent = !first && photos.size ? `${photos.size} new` : "";
      wrote.textContent = !first && comments.has("") ? "New comments" : "Comments";
    };
    const saidOn = (e) => {
      const [likes = 0, lines = 0] = said[e.id] ?? [];
      return likes + lines ? el("span", { className: "ph-said", ariaLabel: `${likes} likes, ${lines} comments` },
        likes ? el("span", {}, icon("heart", 14), String(likes)) : null, lines ? el("span", {}, icon("comment", 14), String(lines)) : null) : null;
    };
    const tookGiving = (g) => { given.textContent = words(g); given.hidden = false; };
    const count = async () => {
      if (!album) return;
      try { said = await talkCounts(album); } catch (e) { fail(e); return; }
      for (const b of body.querySelectorAll(".ph-sq[data-id]")) dress(b);
    };
    const dress = (b) => { b.querySelector(".ph-said")?.remove(); const n = saidOn(b.dataset); if (n) b.append(n); markNew(b); };
    const act = (label, onclick, primary = false) => el("button", { type: "button", className: primary ? "ph-btn primary" : "ph-btn", text: label, onclick });
    const wrote = act("Comments", () => {
      talking = talk({ album, on: "" });
      popped = popup({ title: "Comments", body: talking.root, onclose: () => { talking = popped = null; } });
    });
    const tile = (e, onclick) => {
      const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${e.sure ? day(e) : when(e.taken, false)}`, dataset: { id: e.id }, onclick });
      later(sharedThumbs, b, sharedTile(album, e.id, e.tile), () => { if (window.__shared.first < 0) window.__shared.first = performance.now() - t0; });
      if (e.media === 1) b.append(el("span", { className: "ph-dur", text: duration(e.duration) }));
      return b;
    };
    const send = async (what, extra) => {
      try {
        const said = await invoke("photos", { action: { do: what, album, ...extra } });
        saidUnkept(said);
        took(said);
      } catch (e) { fail(e); }
    };
    // the album as the device has it after a change
    const took = (said) => {
      v = said;
      sharedViews.set(album, v);
      mode = "grid";
      picked = new Set();
      draw();
    };

    const removeText = () => (picked.size ? `Remove ${picked.size}${space ? "" : " from album"}` : space ? "Remove" : "Remove from album");
    function drawGrid() {
      const entries = shown();
      const selecting = mode === "select";
      tools.replaceChildren(...[
        v?.canAdd && !selecting ? act("Add photos", () => { mode = "add"; draw(); }, true) : null,
        v?.canAdd && entries.length && !selecting ? act("Select", () => { mode = "select"; draw(); }) : null,
        selecting ? act(removeText(), () => picked.size && send("sharedRemove", { ids: [...picked] }), true) : null,
        selecting ? act("Cancel", () => { mode = "grid"; picked = new Set(); draw(); }) : null,
        selecting || !v ? null : wrote,
        selecting || !v ? null : ring,
        space && v?.entries.length && !selecting ? act(own ? "Everyone's" : "Yours", () => { own = !own; draw(); }) : null,
        space && v?.canAdd && !selecting ? act("Add automatically", () => giving(album, tookGiving)) : null,
        !selecting && entries.length ? togetherButton(act, album, p) : null,
        // a space's people are managed in Settings
        space ? null : act("People", () => { mode = "people"; draw(); })].filter(Boolean));
      if (!entries.length) { body.replaceChildren(el("div", { className: "empty", text: !v ? "" : own ? "None of your photos are here" : space ? "No photos here yet" : "No photos in this album yet" })); return; }
      // the first photos' screen pictures readied now, any other's on hover
      // or press; the first videos' opening read and held ready to play
      for (const e of entries.slice(0, 4)) decoded(sharedUrl(album, "s", e.id));
      readyVideos(entries.slice(0, 12).filter((e) => e.media === 1).map((e) => e.id), (id) => sharedUrl(album, "m", id));
      page?.stop();
      page = grid(space ? byMonth(entries) : [{ entries }], (e) => {
        const b = tile(e, () => {
          if (!selecting) { openPhoto(e.id); return; }
          if (picked.has(e.id)) picked.delete(e.id); else picked.add(e.id);
          b.classList.toggle("picked", picked.has(e.id));
          drawGrid.tools?.();
        });
        b.classList.toggle("picked", picked.has(e.id));
        const soon = () => (e.media === 1 ? videoAhead(sharedUrl(album, "m", e.id)) : decoded(sharedUrl(album, "s", e.id)));
        b.addEventListener("pointerenter", soon, { once: true });
        b.addEventListener("pointerdown", soon, { once: true });
        dress(b);
        return b;
      });
      body.replaceChildren(page.root);
      page.draw();
      if (back) { const id = back, now = page; back = null; requestAnimationFrame(() => now.to(id)); }
      drawGrid.tools = () => { tools.firstChild.textContent = removeText(); };
      count();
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
          try { changed(await invoke("photos", { action: { do: "sharedUninvite", album, person: x.key, pin } })); } catch (e) { fail(e); }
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
            try { changed(await invoke("photos", { action: { do: "sharedInvite", album, person: who.value, rung: rung.value, pin: status.needsPin ? take("album-pin") : null } })); } catch (e) { fail(e); }
          }, true)));
      };
      // who sees it now; the list as it was when this device could not read it
      const changed = (now) => { saidUnkept(now); if (now.members) { m = now; paint(); } };
      const paint = () => list.replaceChildren(...[el("h2", { text: `${m.members.length} ${m.members.length === 1 ? "person sees" : "people see"} this album` }), ...m.members.map(row), invite()].filter(Boolean));
      paint();
    }

    // the person's own photos, newest first, to pick from
    function drawAdd() {
      tools.replaceChildren();
      picker(body, new Set((v?.entries ?? []).map((e) => e.id)), {
        cancel: () => { mode = "grid"; draw(); },
        // not all of them, for the blur in one: still picking
        add: async (ids) => took(await addShared(album, ids)) }).catch(fail);
    }

    function draw() {
      if (!popped) talking = null;
      if (v) {
        ring ??= bell(album);
        seen ??= visit(album, showNew);
        if (seen.draw !== showNew || !read) { read = true; seen.draw = showNew; seen.read(); }
        if (!space) title.textContent = v.name;
        if (space && !gives) { gives = true; invoke("photos", { action: { do: "sharedGiving", album } }).then(tookGiving, fail); }
        const n = `${v.entries.length.toLocaleString()} ${v.entries.length === 1 ? "photo" : "photos"}`, yours = v.entries.filter((e) => e.by === "You").length;
        meta.textContent = space ? `${n} · ${yours.toLocaleString()} yours` : `${n} · ${v.orgName}`;
      }
      ({ grid: drawGrid, select: drawGrid, people: drawPeople, add: drawAdd })[mode]();
    }
    // another device's change: read again where the person is
    photoShared.changed = (services) => {
      if (!services.includes("photos") || !album) return;
      talking?.read();
      count();
      seen?.read();
      invoke("photos", { action: { do: "sharedOpen", album } }).then((kept) => {
        if (!kept || JSON.stringify(kept) === JSON.stringify(v)) return;
        v = kept;
        sharedViews.set(album, v);
        if (mode === "grid") draw();
      }, fail);
    };
    photoShared.leave = () => { photoShared.changed = null; if (!inPhoto) seen?.leave(); page?.stop(); };
    ready().then(async () => {
      if (space && !album) {
        const kept = await invoke("photos", { action: { do: "sharedFamily", org: space.id } });
        album = kept.album;
        libraries.set(space.id, album);
        v = sharedViews.get(album) ?? kept.view;
      } else if (!v) v = await invoke("photos", { action: { do: "sharedOpen", album } });
      if (v) sharedViews.set(album, v);
      draw();
      // one the search found
      if (p.shared && v?.entries.some((e) => e.id === p.shared)) return openPhoto(p.shared);
      // read again from the boxes; drawn again only when something changed
      invoke("photos", { action: space ? { do: "sharedFamilySync", org: space.id } : { do: "sharedSync", album } }).then((fresh) => {
        const changed = JSON.stringify(fresh) !== JSON.stringify(v);
        sharedViews.set(album, fresh);
        if (changed && body.isConnected && (mode === "grid" || !v)) { v = fresh; draw(); } else v = fresh;
      }, (e) => { if (!v) fail(e); });
    }).catch(fail);
    return el("div", { className: "ph-page" }, side(space ? "timeline" : "albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" },
        space ? null : el("button", { type: "button", className: "ph-act", ariaLabel: "Albums", onclick: () => go("photoAlbums") }, icon("back", 20)),
        title, meta, fresh, el("span", { className: "grow" }), tools),
      space ? given : null, body));
  },
};

export const photoSettings = {
  frame: "app",
  service: "Photos",
  render() {
    const card = (title, ...body) => el("section", { className: "ph-card" }, el("h2", { text: title }), ...body);
    // this computer's watched folders (photos_backup.rs)
    const ask = { view: "backupView", add: "backupAdd", remove: "backupRemove", now: "backupNow" };
    const folders = onPhone() ? phoneBackup({ fail, ask: (what, more) => invoke("photos", { action: { do: what, ...more } }) }) : watched({ look: "ph", when, fail,
      button: (text, onclick, { primary, ariaLabel }) => el("button", { type: "button", className: primary ? "ph-btn primary" : "ph-btn", text, onclick, ariaLabel }),
      stopping: (name) => `Stop backing up ${name}`,
      ask: (what, more) => invoke("photos", { action: { do: ask[what], ...more } }) });
    ready().then(folders.start);
    photoSettings.leave = folders.leave;
    const backup = card(onPhone() ? "Backup from this phone" : "Backup from this computer", ...folders.parts);
    backup.classList.add("wide");
    backup.dataset.monty = "photos.backup-panel";
    const onDevice = card("On this device", ...[["timeline", "All photos"], ["favourites", "Favourites"]].map(([id, title]) => el("div", { className: "ph-line" }, el("span", { text: title }), here.button([{ app: "photos", id, title }]))));
    onDevice.classList.add("wide");
    return el("div", { className: "ph-page ph-full ph-grows" }, side("settings"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Backup" })),
      el("div", { className: "ph-cards backup" }, backup,
        onDevice,
        ...(onPhone() ? [] : [card("Export", el("p", { text: "Your photos as ordinary files, in zips." }), el("div", { className: "ph-tools" }, el("c-button", { label: "Export", variant: "secondary", onclick: () => go("photoExport") })))]))));
  },
};

// Export (export.js); `ids`: of the photos selected
export const photoExport = {
  frame: "app",
  service: "Photos",
  render(p) {
    const cards = el("div", { className: "ph-cards import" });
    let left = false;
    photoExport.leave = () => { left = true; };
    Promise.all([import("./export.js"), ready()]).then(([{ exporting }]) => {
      if (left) return;
      const e = exporting({ fail, ids: p?.ids, ask: (action, pin) => invoke("photos", { action, pin: pin ?? null }) });
      photoExport.leave = e.leave;
      cards.append(...e.parts);
      e.start();
    }).catch(fail);
    return el("div", { className: "ph-page ph-full ph-grows" }, side("settings"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Export" })), cards));
  },
};

// Import: an Ente library, Google Photos (its Takeout export) and a library
// Commonty exported. What to import
// is picked in the system's dialog, Takeout's parts as they were downloaded;
// the Ente key is optional and only used
// for this import (photos_import.rs)
export const photoImport = {
  frame: "app",
  service: "Photos",
  render() {
    const ask = (action, pin) => invoke("photos", { action, pin: pin ?? null });
    const picked = (label) => el("span", { className: "ph-picked", text: label });
    const folders = picked(""), records = picked(""), dump = picked(""), takeout = picked(""), own = picked("");
    const key = el("input", { type: "password", className: "ph-input", id: "ente-key", autocomplete: "off", placeholder: "Optional", ariaLabel: "Ente master key" });
    const bar = el("progress", { className: "ph-progress", max: 1, value: 0 });
    const status = el("p", { className: "ph-status" });
    const failures = el("ul", { className: "ph-failures" });
    const TRASH = "Photos in Google's trash", PARTNER = "Photos a partner shared";
    const trash = el("c-toggle", { label: TRASH, checked: false });
    const partner = el("c-toggle", { label: PARTNER, checked: true });
    const stop = el("button", { type: "button", className: "ph-btn", text: "Stop", onclick: () => ask({ do: "importStop" }).then(show, fail) });
    const runBox = el("section", { className: "ph-card ph-run wide", hidden: true }, el("h2", { text: "Importing" }), bar, status, failures, el("div", { className: "ph-tools" }, stop));
    const last = el("section", { className: "ph-card ph-outcome wide", hidden: true });
    // what came in, what did not and why; its lines only where there is something to say
    const count = (n, one, many) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
    const drawLast = (o) => {
      last.hidden = !o;
      if (!o) return;
      const line = (label, text, names) => [el("div", { className: "ph-line" }, el("span", { text: label }), el("span", { className: "ph-picked", text })), names?.length && el("ul", { className: "ph-failures" }, ...names.map((n) => el("li", { text: n })))];
      const told = ([name, why]) => `${name}: ${why}`;
      last.replaceChildren(el("h2", { text: "Last import" }), ...[
        o.files && line("In the export", count(o.files, "file", "files")),
        line("Imported", count(o.came, "file", "files")),
        o.already && line("Already here", count(o.already, "file", "files")),
        o.copies && line("The same photo again, in an album", count(o.copies, "file", "files")),
        o.albums && line("Albums", o.albums.toLocaleString()),
        o.trash && line("Left in Google's trash", count(o.trash, "file", "files")),
        o.partner && line("Left out, a partner's", count(o.partner, "file", "files")),
        o.missing.length && line("Missing", count(o.missing.length, "part", "parts"), o.missing),
        o.broken.length && line("Not read to the end", count(o.broken.length, "part", "parts"), o.broken.map(told)),
        o.noFile && line("In none of the parts", count(o.noFile, "photo", "photos"), o.noFileNames),
        o.bare && line(o.missing.length || o.broken.length ? "Google's details not found yet" : "Without Google's details", count(o.bare, "file", "files")),
        o.lockedShown && line("Locked in Google, shown here", count(o.lockedShown, "photo", "photos")),
        o.failed && line("Not imported", count(o.failed, "file", "files"), o.failures.map(told)),
        o.left && line("Not reached when it was stopped", count(o.left, "file", "files")),
        o.elsewhere && line("Of other Google apps", count(o.elsewhere, "file", "files")),
      ].flat().filter(Boolean), ...(o.again && (o.missing.length || o.broken.length || o.noFile || o.bare || o.failed || o.left) ? [el("div", { className: "ph-tools" }, btn("Try again", () => begin({ do: "importAgain" })))] : []));
    };
    let polling = 0;
    const show = (st) => {
      folders.textContent = st.folders.length ? st.folders.join(", ") : "None";
      records.textContent = st.records ?? "None";
      dump.textContent = st.dump ?? "None";
      own.textContent = st.own?.length ? st.own.join(", ") : "None";
      takeout.textContent = st.takeout?.length ? st.takeout.join(", ") : "None";
      if (!st.running) drawLast(st.outcome);
      else last.hidden = true;
      stop.hidden = !st.running && !st.waiting;
      // a long path cut short says itself whole on hover
      for (const p of [folders, records, dump, takeout, own]) p.title = p.textContent;
      runBox.hidden = !st.running && !st.waiting && (!st.stage || (st.stage === "Done" && Boolean(st.outcome)));
      bar.max = Math.max(1, st.total);
      bar.value = st.done;
      status.textContent = st.running ? `${st.stage}: ${st.done.toLocaleString()}${st.total ? ` of ${st.total.toLocaleString()}` : ""}` : st.stage ? `${st.stage}${st.total ? `: ${st.done.toLocaleString()} of ${st.total.toLocaleString()}` : ""}${st.failed ? `, ${st.failed} not imported` : ""}${st.waiting ? `, ${st.waiting.toLocaleString()} to go on by itself` : ""}` : "";
      failures.replaceChildren(...st.failures.map((f) => el("li", { text: f })));
      clearTimeout(polling);
      if (st.running || st.stage === "Reading files") polling = setTimeout(refresh, 500);
    };
    const refresh = () => ask({ do: "importState" }).then(show, fail);
    const pick = (what) => ask({ do: "importPick", what }).then(show, fail);
    const start = (source) => {
      const k = source === "ente" ? key.value.trim() : "";
      key.value = "";
      begin({ do: "importStart", source, trash: trash.checked, partner: partner.checked }, k);
    };
    const begin = (action, k) => {
      ask(action, k || null).then(() => { show({ folders: [], failures: [], running: true, total: 0, done: 0, stage: "Reading files", failed: 0 }); refresh(); }, fail);
    };
    const row = (label, value, ...acts) => el("div", { className: "ph-line" }, el("span", { text: label }), value, ...acts);
    const btn = (text, onclick, primary) => el("button", { type: "button", className: `ph-btn${primary ? " primary" : ""}`, text, onclick });
    const card = (title, ...body) => el("section", { className: "ph-card" }, el("h2", { text: title }), ...body);
    ready().then(refresh, fail);
    photoImport.leave = () => clearTimeout(polling);
    return el("div", { className: "ph-page ph-full ph-grows" }, side("import"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Import" })),
      el("div", { className: "ph-cards import" }, card("Google Photos",
        row("Takeout export", takeout, btn("Choose files", () => pick("takeout")), btn("Choose folder", () => pick("takeoutFolder"))),
        row(TRASH, trash), row(PARTNER, partner),
        el("div", { className: "ph-tools" }, btn("Import from Google Photos", () => start("takeout"), true), btn("Clear", () => ask({ do: "importClear" }).then(show, fail)))),
      card("Ente",
        row("Originals", folders, btn("Choose folders", () => pick("folders"))),
        row("Records", records, btn("Choose file", () => pick("records"))),
        row("Database dump", dump, btn("Choose file", () => pick("dump"))),
        el("label", { className: "ph-line", htmlFor: "ente-key" }, el("span", { text: "Master key, for albums, captions and places" }), key),
        el("div", { className: "ph-tools" }, btn("Import from Ente", () => start("ente"), true), btn("Clear", () => ask({ do: "importClear" }).then(show, fail)))),
      card("Commonty",
        row("Exported library", own, btn("Choose zips", () => pick("own")), btn("Choose folder", () => pick("ownFolder"))),
        el("p", { text: "Photos others shared with you come in as your own copies." }),
        el("div", { className: "ph-tools" }, btn("Import from Commonty", () => start("own"), true))),
      runBox, last)));
  },
};

export const screens = { photos, photo, photoEdit, photoTrim, photoCompare, photoClean, photoCollage, photoCollages, photoTogether, photoAlbums, photoAlbum, photoShared, photoPeople, photoSame, sharedPhoto, photoSettings, photoImport, photoExport, photoMap, photoMemory, photoDates };
