// Photos on a TV (docs/design/tv.md, Photos): the albums it was given, one
// opened, and its photos one at a time on the whole glass, by a remote's
// arrows, OK and Back.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { focus, focused } from "./remote.js";

// as many as go side by side, and how long a photo's day stays on it
const ALBUMS = 4, TILES = 6, SAID_MS = 3500;

const count = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;
const day = (p) => new Date((p.taken + p.offset * 60) * 1000).toLocaleDateString([], { timeZone: "UTC", day: "numeric", month: "long", year: "numeric" });
const inLines = (list, n, one) => Array.from({ length: Math.ceil(list.length / n) }, (_, i) =>
  el("div", { className: "tv-line" }, el("div", { className: "tv-row", dataset: { line: "" } }, ...list.slice(i * n, (i + 1) * n).map((x, k) => one(x, i * n + k)))));

// `image(kind, id)`: a picture of the TV's; `play(photo, name, closed)`: a video
let to = null;
// the album open, and the photo open in it
let album = null, shown = null;
export const albumOpen = () => album !== null;
export const photoOpen = () => shown !== null;
export function leavePhotos() {
  clearTimeout(shown?.idle);
  [album, shown] = [null, null];
}

export function albumsPage(albums, how) {
  to = how;
  leavePhotos();
  return el("div", { className: "tv-lines tv-albums" }, ...inLines(albums, ALBUMS, (a) =>
    el("button", { type: "button", className: "tv-card wide", /* an album's picture to press */ dataset: { key: `album/${a.id}` }, onclick: () => openAlbum(a) },
      el("span", { className: "tv-still" }, to.image("p", a.photos.findLast((p) => p.tile)?.tile)),
      el("span", { className: "tv-name", text: a.name }), el("span", { className: "tv-name tv-meta", text: count(a.photos.length, "item") }))));
}

function openAlbum(a) {
  const under = document.querySelector(".tv-library");
  const page = el("section", { className: "tv-album" }, el("h1", { text: a.name }),
    el("div", { className: "tv-lines" }, ...inLines(a.photos, TILES, (p, n) =>
      el("button", { type: "button", className: "tv-tile", /* a photo to press */ ariaLabel: `${p.ms === null ? "Photo" : "Video"}, ${day(p)}`, dataset: { at: n }, onclick: () => openPhoto(n) },
        to.image("p", p.tile), p.ms === null ? null : icon("play")))));
  album = { a, page, under };
  under.hidden = true;
  under.after(page);
  focused(page);
}

function openPhoto(n) {
  const page = el("section", { className: "tv-photo" });
  shown = { n, page, idle: null };
  album.page.hidden = true;
  album.page.after(page);
  draw();
}

// the photo now, its small picture under it until it is there; the two beside
// it are fetched ahead
function draw() {
  const { a } = album, { n, page } = shown, p = a.photos[n];
  const said = el("p", { className: "tv-day", text: `${day(p)} · ${n + 1} of ${a.photos.length}` });
  const whole = p.ms === null ? to.image("s", p.id) : null;
  page.replaceChildren(...[to.image("p", p.tile), whole,
    p.ms === null ? null : el("div", { className: "tv-plays", dataset: { line: "" } }, el("c-button", { label: "Play", icon: "play", onclick: () => watch(p) })), said].filter(Boolean));
  for (const by of [a.photos[n + 1], a.photos[n - 1]]) if (by?.ms === null) to.image("s", by.id).loading = "eager";
  focused(page);
  clearTimeout(shown.idle);
  shown.idle = setTimeout(() => { said.hidden = true; }, SAID_MS);
}

const watch = (p) => to.play(p, day(p), () => { if (shown) focused(shown.page); });

// a key while a photo is there; whether it was used
export function photoKey(e) {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return e.key.startsWith("Arrow");
  const n = shown.n + (e.key === "ArrowRight" ? 1 : -1);
  if (album.a.photos[n]) { shown.n = n; draw(); }
  return true;
}

// Back: the photo first, then the album; whether there was one
export function photosBack() {
  if (shown) {
    const { n, page } = shown;
    clearTimeout(shown.idle);
    shown = null;
    page.remove();
    album.page.hidden = false;
    focus(album.page.querySelector(`[data-at="${n}"]`));
    return true;
  }
  if (!album) return false;
  const { a, page, under } = album;
  album = null;
  page.remove();
  under.hidden = false;
  focus(under.querySelector(`[data-key="album/${a.id}"]`));
  return true;
}
