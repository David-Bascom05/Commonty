// Movies (docs/design/movies.md): the old Movies & TV page's look in the
// app. The library's first screen is drawn from this device in one call
// (its index, details and posters), refreshed behind; a title opens in the
// ribbon over it, as Games opens a game; the player covers the window. A
// video plays the Photos way (video.js: ranges from the `photo:` scheme,
// mp4box.js, a MediaSource), and what Play would start is held ready.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { failure, says } from "../../kit/failure.js";
import "../../kit/button.js";
import { popup } from "../../kit/popup.js";
import { invoke, go, fail, toast, size } from "../../app.js";
import { play as playVideo, hold, takeHeld, letGo, release } from "../photos/video.js";
import { edgeAt, endsBy, hasLeading, joined, NEAR, ready, timesOf, tracksOf } from "../photos/pieces.js";
import { currentSpace } from "../../space.js";

const scheme = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
// the library of the space the header shows: the person's own, or their
// family's (movies.md, Shared libraries)
const spaceId = () => currentSpace()?.id ?? null;
const ask = (action) => invoke("movies", { action: { space: spaceId(), ...action } });

// the last answer, drawn at once on the next visit; the session's token
let lib = null;
let libSpace;
let base = null;
// a lock ends the player: nothing plays, or converts, behind it
export function forgetSession() { stopPlaying(false); letGo(); lib = null; base = null; libSpace = undefined; }
// what the person may do in this library (shared: as the record says)
const may = () => lib?.space?.write !== false;
const art = (name) => (name && base ? `${base}ma/${name}` : null);
const videoUrl = (id) => `${base}mv/${id}`;
// what timing the walk reads
window.__movies = { first: -1, shell: -1, play: -1, seek: -1, trace: [] };
// the player's last steps, for a test that finds it stuck to say where
const trace = (...what) => { const t = (window.__movies.trace ||= []); t.push(`${Math.round(performance.now())} ${what.join(" ")}`); if (t.length > 60) t.shift(); };
const ranges = (b) => { const r = []; for (let i = 0; i < (b?.length ?? 0); i++) r.push(`${b.start(i).toFixed(1)}-${b.end(i).toFixed(1)}`); return r.join(",") || "-"; };
// the library before it answers: its head and Import, nothing more
const nothing = (here) => ({ titles: {}, continuing: [], recent: [], shows: [], films: [], listed: [], next: {}, film: {}, credit: false,
  space: here ? { shared: true, ready: true, write: false } : { shared: false, ready: true, write: true } });
// a library answer missing a part draws as if that part were empty
const whole = (l) => ({ ...nothing(null), ...l, space: l?.space ?? nothing(spaceId()).space });
// how long the library may take before the page says it is waiting
const SLOW_MS = 3000;

const minutes = (s) => {
  const m = Math.round(s / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} m` : `${m} m`;
};
const clock = (t) => {
  const s = Math.max(0, Math.floor(t || 0));
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${x}` : `${m}:${x}`;
};

// A title without a picture of its own: a card of its own colour and its
// name, the same each visit (the old page's drawn card)
function hue(text) {
  let h = 0;
  for (const c of text) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return [212, 350, 160, 32, 262, 196, 312, 96][h % 8];
}
function picture(t, kind, cls = "") {
  const name = kind === "wide" ? (t.backdrop ?? t.still ?? t.poster) : (t.poster ?? t.still);
  const box = el("span", { className: `mv-pic ${cls}` });
  box.style.setProperty("--h", hue(t.name));
  const url = art(name);
  if (url) box.append(el("img", { src: url, alt: "", decoding: "sync" }));
  else box.append(el("b", { text: t.name }));
  return box;
}
function bar(fraction) {
  const i = el("i");
  i.style.width = `${Math.round(Math.min(1, Math.max(0, fraction)) * 100)}%`;
  return el("span", { className: "mv-progress" }, i);
}
const sub = (t) => t.kind === "show" ? [t.year, `${t.count} episode${t.count === 1 ? "" : "s"}`].filter(Boolean).join(" · ") : String(t.year ?? size(t.size));
const epLabel = (v) => `S${v.season ?? 1} E${v.episode ?? "?"}`;

function card(t, shape, video) {
  const b = el("button", { type: "button", className: "mv-card", dataset: { id: t.id }, onclick: () => openTitle(t.id, video) });
  const pic = picture(t, shape);
  const p = video?.place;
  if (p?.started && p.of) pic.append(bar(p.at / p.of));
  const label = video && t.kind === "show" ? `${t.name} · ${epLabel(video)}` : t.name;
  const line = shape === "wide" && p?.of ? `${minutes(p.of - p.at)} left` : sub(t);
  b.append(pic, el("span", { className: "t", text: label }), el("span", { className: "s", text: line }));
  return b;
}

function shelf(name, items, shape) {
  if (!items.length) return null;
  return el("section", { className: "mv-shelf" },
    el("div", { className: "mv-shelf-head" }, el("h2", { text: name }), el("span", { className: "count", text: String(items.length) })),
    el("div", { className: `mv-row ${shape}` }, ...items));
}

// What Play starts from the library: the title being continued, else the
// newest, with the video it plays and where
function heroOf(l) {
  const c = l.continuing[0];
  if (c?.video) return { t: l.titles[c.title], v: c.video, resuming: true };
  const t = l.titles[l.recent[0]];
  if (!t) return null;
  return { t, v: t.kind === "show" ? l.next[t.id] : l.film[t.id], resuming: false };
}

// The opening bytes of what Play would start, kept on this device; and a
// paused player made for the one the hero and the ribbon start from its
// beginning, so a press only starts it (photos.md, warm players)
function warm(videos) {
  const list = videos.filter(Boolean).map((v) => ({ id: v.id, from: v.place?.started && v.place.of ? Math.floor(v.size * v.place.at / v.place.of) : 0 }));
  if (list.length) ask({ do: "warm", videos: list }).catch(() => {});
  const fresh = videos.find((v) => v && !v.place?.started);
  if (fresh && base && window.MediaSource) holdPlayer(fresh.id);
}
let shelfEl = null;
function holdPlayer(id) {
  if (!shelfEl?.isConnected) { shelfEl = el("div", { className: "mv-held", ariaHidden: "true" }); document.body.append(shelfEl); }
  hold(videoUrl(id), () => {
    const source = new MediaSource();
    const video = el("video", { className: "mv-video", playsInline: true, preload: "auto", muted: true, src: URL.createObjectURL(source) });
    shelfEl.append(video);
    return { video, source };
  });
}

const button = (label, variant, onclick, more = {}) => el("c-button", { label, variant, size: "small", onclick, ...more });

let tab = "all";
// a title a place asked to open (`title` route parameter), opened once the library is
let wantTitle = null;

function draw(page, l) {
  const t0 = page.__t0;
  l = whole(l);
  page.__l = l;
  const films = l.films.map((id) => l.titles[id]).filter(Boolean);
  const shows = l.shows.map((id) => l.titles[id]).filter(Boolean);
  const tabs = el("div", { className: "mv-tabs", role: "group", ariaLabel: "Show", dataset: { monty: "movies.tabs" } },
    ...[["all", "All"], ["films", "Films"], ["shows", "Shows"]].map(([k, label]) =>
      el("button", { type: "button", text: label, ariaPressed: String(tab === k), onclick: () => { tab = k; draw(page, l); } })));
  const head = el("div", { className: "mv-head" }, el("h1", { text: "Movies & TV" }), el("span", { className: "grow" }), tabs,
    button("Downloads", "secondary", () => downloadsDialog(l), { dataset: { monty: "movies.downloads" } }),
    l.space?.write === false ? null : button("Import", "primary", openImport, { dataset: { monty: "movies.import" } }));
  const parts = [head];
  // what the page is waiting on, or what went wrong, in a word: never a blank page
  if (page.__note) parts.push(el("p", { className: "mv-status", role: "status" }, typeof page.__note === "string" ? el("span", { text: page.__note }) : says(el("span"), page.__note),
    page.__retry ? button("Try again", "quiet", page.__retry) : null));
  // a family library nobody has started: its keys are made once, by someone who may add to it
  if (l.space?.shared && !l.space.ready) {
    const setUp = button("Start the library", "primary", () => {
      setUp.disabled = true;
      ask({ do: "setUp" }).then((n) => { lib = n; draw(page, n); }, (e) => { setUp.disabled = false; fail(e); });
    });
    parts.push(el("section", { className: "mv-start" },
      el("h2", { text: "A library for everyone here" }),
      l.space.canSetUp ? setUp : el("p", { text: "Someone who can add films starts it." })));
  }
  const h = heroOf(l);
  if (h && tab !== "shows") {
    const p = h.v?.place;
    const resuming = h.resuming && p?.started;
    const meta = [h.t.year, h.v && h.t.kind === "show" ? epLabel(h.v) : null, h.v?.name, resuming && p.of ? `${minutes(p.of - p.at)} left` : null].filter(Boolean);
    parts.push(el("section", { className: "mv-hero" },
      el("div", { className: "mv-hero-art" }, picture(h.t, "wide", "fill"), picture(h.t, "poster", "stand")),
      el("div", { className: "mv-hero-copy" },
        el("span", { className: "eyebrow", text: resuming ? "Continue watching" : "Recently added" }),
        el("h2", { text: h.t.name }),
        el("div", { className: "meta" }, ...meta.map((m) => el("span", { text: String(m) }))),
        resuming && p.of ? bar(p.at / p.of) : null,
        el("p", { text: resuming ? `Stopped ${minutes(p.at)} in${p.device ? `, on ${p.device}` : ""}.` : h.t.overview }),
        el("div", { className: "mv-actions" },
          h.v ? el("button", { type: "button", className: "mv-btn primary big", text: resuming ? "Resume" : "Play", onclick: () => play(h.t, h.v, true) }) : null,
          resuming ? el("button", { type: "button", className: "mv-btn ghost big", text: "Start over", onclick: () => play(h.t, h.v, false) }) : null))));
  }
  if (tab === "all") {
    parts.push(shelf("Continue watching", l.continuing.filter((c) => c.video).map((c) => card(l.titles[c.title], "wide", c.video)), "wide"));
    parts.push(shelf("Recently added", l.recent.map((id) => l.titles[id]).filter(Boolean).map((t) => card(t, "poster")), "posters"));
    parts.push(shelf("My list", l.listed.map((id) => l.titles[id]).filter(Boolean).map((t) => card(t, "poster")), "posters"));
  }
  if (tab !== "films") parts.push(shelf("Shows", shows.map((t) => card(t, "poster")), "posters"));
  if (tab !== "shows") parts.push(shelf("Films", films.map((t) => card(t, "poster")), "posters"));
  if (!films.length && !shows.length && l.space?.ready !== false && !l.pending) {
    import("../../kit/empty.js");
    parts.push(el("c-empty", { icon: "film", title: "Nothing here yet", line: l.space?.write === false ? "" : "Import films and shows." }));
  }
  if (l.credit) parts.push(el("p", { className: "mv-tmdb" }, el("span", { className: "mv-tmdb-mark", text: "TMDB" }), "This product uses the TMDB API but is not endorsed or certified by TMDB."));
  page.querySelector(".mv-main").replaceChildren(...parts.filter(Boolean));
  drawAdding(page);
  const timing = l.pending ? "shell" : "first";
  if (t0 !== undefined && window.__movies[timing] < 0) requestAnimationFrame(() => { window.__movies[timing] = performance.now() - t0; });
  if (h?.v) warm([h.v, ...l.continuing.slice(0, 3).map((c) => c.video)]);
}

export const movies = {
  settings: "moviesSettings",
  frame: "app",
  service: "Movies",
  render(p) {
    // a place can open the Films or Shows tab (`tab`); anything else keeps the person's own
    if (["all", "films", "shows"].includes(p?.tab)) tab = p.tab;
    if (typeof p?.title === "string" && p.title) wantTitle = p.title;
    const page = el("div", { className: "mv-page" }, el("main", { className: "mv-main" }));
    page.__t0 = performance.now();
    const here = spaceId();
    // the last answer, else the head and Import: drawn before anything is asked
    show(page, lib && libSpace === here ? lib : { ...nothing(here), pending: true });
    load(page, here);
    return page;
  },
  leave() { closeRibbon(); closeImport(); },
  // another device changed the library or the person's places (the change
  // feed): read again and drawn in place, the player left playing
  changed(services) {
    if (!services.includes("movies")) return;
    const page = document.querySelector(".mv-page");
    if (!page?.__l) return;
    ask({ do: "refresh" }).then((n) => {
      if (JSON.stringify(n) === JSON.stringify(lib)) return;
      lib = n;
      if (page.isConnected) show(page, n);
      if (ribbon && opened && !playing) openTitle(opened.id, opened.at, true);
    }, () => {});
  },
};

// A drawing that fails leaves the head and Import, and says so
function show(page, l) {
  try { draw(page, l); } catch (e) {
    console.error(e);
    page.__note = "Part of the library could not be shown.";
    draw(page, nothing(spaceId()));
  }
}
function say(page, note, retry = null) {
  page.__note = note;
  page.__retry = retry;
  show(page, page.__l);
}

// storage's copy behind the one drawn. An entry that does not come is left
// out, said, and asked for again by itself, less often each time
function refreshed(page, again, tries) {
  const space = libSpace;
  ask({ do: "refresh" }).then((n) => {
    if (JSON.stringify(n) !== JSON.stringify(lib)) { lib = n; if (page.isConnected) show(page, n); }
    if (n.unread) {
      say(page, `${n.unread === 1 ? "One entry" : `${n.unread} entries`} could not be read yet. The rest of the library is up to date.`, again);
      if (tries < 5) setTimeout(() => { if (page.isConnected && libSpace === space) refreshed(page, again, tries + 1); }, 5000 * 2 ** tries);
    } else if (tries) {
      say(page, "");
    }
    if (!tries) ask({ do: "lookup" }).catch(() => {});
  }, (e) => {
    // the app locked meanwhile: the lock screen is on its way (app.js)
    if (String(e) === "locked") return;
    console.error(e);
    say(page, "Showing what is on this device. The library could not be refreshed just now.", again);
  });
}

// this device's copy, then storage's behind it, then TMDB; nothing asked
// holds the page up, and a call that fails or takes long says so quietly
function load(page, here) {
  let opened = false;
  const slow = setTimeout(() => { if (!opened) say(page, "Still opening the library…"); }, SLOW_MS);
  const again = () => { say(page, ""); load(page, here); };
  ask({ do: "open" }).then((l) => {
    opened = true;
    clearTimeout(slow);
    base = `${scheme}${l.token}/`;
    lib = l;
    libSpace = here;
    page.__note = "";
    page.__retry = null;
    show(page, l);
    if (wantTitle) { const id = wantTitle; wantTitle = null; openTitle(id); }
    // an upload under way since the page was last open
    ask({ do: "importState" }).then((s) => { if (s.running) followAdding(); }, () => {});
    refreshed(page, again, 0);
  }, (e) => {
    opened = true;
    clearTimeout(slow);
    say(page, failure(`The library did not open: ${e}`), again);
  });
}

// ---- a title, in the ribbon over the library

let ribbon = null;
// A title in a card centred over the library (David 2026-12-14, "Title
// A"): its backdrop across the top, fading into the card, the title,
// what to do and the overview at the bottom; a show's seasons and episodes
// below, scrolling in the card
// the title open, opened again when the player closes over it
let opened = null;
// `quiet`: drawn again in place (the player closing over it), the focus left be
async function openTitle(id, at, quiet = false) {
  let r;
  try { r = await ask({ do: "title", id }); } catch (e) { fail(e); return; }
  // closed meanwhile, or another title opened
  if (quiet && opened?.id !== id) return;
  closeRibbon();
  closeImport();
  opened = { id, at };
  const t = r.title;
  const show = t.kind === "show";
  const next = r.videos.find((v) => v.id === (at?.id ?? r.next)) ?? r.videos[0];
  const p = next?.place;
  const going = p?.started;
  // the backdrop, else a still, else the poster blurred and enlarged
  const wide = art(t.backdrop ?? t.still ?? next?.still);
  const top = el("div", { className: "mv-t-art" });
  top.style.setProperty("--h", hue(t.name));
  if (wide) top.append(el("img", { src: wide, alt: "", decoding: "sync" }));
  else if (art(t.poster)) top.append(el("img", { src: art(t.poster), alt: "", decoding: "sync", className: "blur" }));
  const length = !show && (next?.ms || p?.of) ? minutes(next?.ms ? next.ms / 1000 : p.of) : null;
  const meta = [t.year, show ? `${t.count} episode${t.count === 1 ? "" : "s"}` : length, next?.quality, t.rating ? `${"★".repeat(t.rating)} yours` : null].filter(Boolean);
  const outline = (text, onclick) => el("button", { type: "button", className: "mv-btn outline", text, onclick });
  const primary = next ? el("button", { type: "button", className: "mv-btn white", onclick: () => play(t, next, true) },
    icon("play", 16), show ? `${going ? "Resume" : "Play"} ${epLabel(next)}` : going ? `Resume at ${clock(p.at)}` : "Play") : null;
  const download = downloadButton(show, show ? (r.videos || []).filter((e) => (e.season ?? 1) === (next?.season ?? r.seasons?.[0] ?? 1)) : next ? [next] : [], next?.season ?? r.seasons?.[0] ?? 1);
  download?.classList.replace("quiet", "outline");
  const actions = el("div", { className: "mv-t-actions" }, primary,
    going ? outline("Start over", () => play(t, next, false)) : null,
    download,
    outline(t.listed ? "On my list" : "Add to my list", () => ask({ do: "list", id: t.id, on: !t.listed }).then(() => openTitle(id, at), fail)),
    may() ? el("button", { type: "button", className: "mv-btn link", text: show ? "Remove show" : "Remove from library", onclick: () => remove(t) }) : null);
  const copy = el("div", { className: "mv-t-copy" },
    el("h2", { id: "mv-t-title", text: t.name }),
    meta.length ? el("p", { className: "mv-t-meta", text: meta.join(" · ") }) : null,
    actions,
    going && p.of ? el("div", { className: "mv-t-left" }, bar(p.at / p.of),
      el("span", { text: `${minutes(p.of - p.at)} left${p.device ? ` · stopped on ${p.device}` : ""}${show ? ` · ${epLabel(next)}` : ""}` })) : null,
    t.overview ? el("p", { className: "mv-t-text", text: t.overview }) : null);
  const card = el("section", { className: `mv-title${show ? " is-show" : ""}`, role: "dialog", ariaModal: "true", ariaLabelledby: "mv-t-title" });
  const close = el("button", { type: "button", className: "mv-t-close", ariaLabel: "Close", onclick: closeRibbon }, icon("x"));
  // the picture sits behind; the words start over its lower part
  card.append(top, el("div", { className: "mv-t-room", ariaHidden: "true" }), close, copy);
  if (show) {
    const list = el("ul", { className: "mv-eps" });
    const seasons = el("div", { className: "mv-seasons", role: "group", ariaLabel: "Season" });
    const season = (n) => {
      for (const b of seasons.children) b.ariaPressed = String(b.dataset.n === String(n));
      list.replaceChildren(...r.videos.filter((v) => (v.season ?? 1) === n).map((v) => {
        const q = v.place;
        const still = el("span", { className: "mv-still" });
        still.style.setProperty("--h", hue(`${t.name}${v.episode}`));
        if (art(v.still)) still.append(el("img", { src: art(v.still), alt: "", decoding: "sync" }));
        if (q?.started && q.of) still.append(bar(q.at / q.of));
        const left = q?.started && q.of ? `${minutes(q.of - q.at)} left` : v.runtime ? `${v.runtime} m` : size(v.size);
        const b = el("button", { type: "button", className: "mv-ep", onclick: () => play(t, v, true) },
          el("span", { className: "n", text: String(v.episode ?? "·") }), still,
          el("span", { className: "w" }, el("span", { className: "t", text: v.name || v.file }), el("span", { className: "d", text: [q?.done ? "Watched" : "", v.overview].filter(Boolean).join(" · ") })),
          el("span", { className: "len", text: left }));
        if (v.id === next?.id) b.ariaCurrent = "true";
        return el("li", {}, b);
      }));
    };
    for (const n of r.seasons) seasons.append(el("button", { type: "button", text: `Season ${n}`, dataset: { n: String(n) }, onclick: () => season(n) }));
    seasons.hidden = r.seasons.length < 2;
    card.append(el("div", { className: "mv-t-eps" }, seasons, list));
    requestAnimationFrame(() => season(next?.season ?? r.seasons[0] ?? 1));
  }
  ribbon = el("div", { className: "mv-layer mv-ribbon-wrap" }, el("div", { className: "mv-veil", onclick: closeRibbon }), card);
  document.querySelector(".mv-page")?.append(ribbon);
  document.addEventListener("keydown", onTitleKey, true);
  // the library behind stays drawn, blurred under the veil, and out of
  // reach of Tab, screen readers and the pointer
  under(true);
  if (!quiet) (primary ?? close).focus({ preventScroll: true });
  if (next) warm([next]);
}
function onTitleKey(e) {
  // the player over the card has Esc for itself
  if (e.key === "Escape" && ribbon && !document.querySelector(".mv-player")) { e.stopPropagation(); closeRibbon(); }
}
// Download a film or a season to this device (movies.md, Downloads); a
// second press takes it off again
function downloadButton(show, videos, season) {
  if (!videos.length) return null;
  const held = () => lib?.downloads?.videos || {};
  const state = () => videos.every((v) => held()[v.id] === true) ? "done" : videos.some((v) => v.id in held()) ? "going" : "none";
  const label = (st) => st === "done" ? "Downloaded" : st === "going" ? "Downloading…" : show ? `Download season ${season}` : "Download";
  const b = el("button", { type: "button", className: "mv-btn quiet", text: label(state()) });
  b.ariaPressed = String(state() === "done");
  b.onclick = async () => {
    const st = state();
    if (lib && !lib.downloads) lib.downloads = { videos: {} };
    for (const v of videos) {
      if (st === "done") { await ask({ do: "downloadRemove", video: v.id }).catch(() => {}); delete lib.downloads.videos[v.id]; }
      else if (!(v.id in held())) { lib.downloads.videos[v.id] = false; ask({ do: "download", video: v.id }).catch(fail); }
    }
    b.textContent = label(state());
    b.ariaPressed = String(state() === "done");
    if (state() === "going") follow();
  };
  // what is still coming, asked now and then while the button is here
  const follow = async () => {
    while (b.isConnected && state() === "going") {
      await new Promise((ok) => setTimeout(ok, 2000));
      const r = await ask({ do: "downloads" }).catch(() => null);
      if (!r || !lib?.downloads) break;
      for (const d of r.videos) lib.downloads.videos[d.video] = d.done;
      b.textContent = label(state());
      b.ariaPressed = String(state() === "done");
    }
  };
  if (state() === "going") follow();
  return b;
}

// What this device holds for offline, and whether a watched download goes
// (and the next episodes come) by itself
async function downloadsDialog(l) {
  const [r] = await Promise.all([ask({ do: "downloads" }).catch(fail), import("../../kit/check.js")]);
  if (!r) return;
  const name = (vid) => {
    for (const t of Object.values(l.titles)) { const v = l.next?.[t.id]?.id === vid ? l.next[t.id] : l.film?.[t.id]?.id === vid ? l.film[t.id] : null; if (v) return t.kind === "show" ? `${t.name} · ${epLabel(v)}` : t.name; }
    return "A video";
  };
  const gb = (b) => `${(b / 1e9).toFixed(1)} GB`;
  const auto = el("c-check", { label: "Remove a download once watched, and download the next episodes:", checked: Boolean(lib?.downloads?.autoRemove) });
  const ahead = el("input", { type: "number", min: "1", max: "20", value: String(lib?.downloads?.ahead || 2), ariaLabel: "How many next episodes", className: "mv-num" });
  const keep = () => {
    if (lib?.downloads) Object.assign(lib.downloads, { autoRemove: auto.checked, ahead: Number(ahead.value) });
    ask({ do: "prefs", autoRemove: auto.checked, ahead: Number(ahead.value) }).catch(fail);
  };
  auto.onchange = keep;
  ahead.onchange = keep;
  const rows = r.videos.map((d) => el("li", {}, el("span", { text: name(d.video) }), el("span", { className: "grow" }),
    el("span", { className: "mv-spec", text: d.done ? gb(d.size) : "Downloading…" }),
    button("Remove", "quiet", (e) => { const li = e.target.closest("li"); ask({ do: "downloadRemove", video: d.video }).then(() => { li.remove(); if (lib?.downloads) delete lib.downloads.videos[d.video]; }, fail); })));
  const p = popup({ title: "Downloads", body: [
    el("p", { className: "mv-spec", text: `${gb(r.bytes)} on this device` }),
    rows.length ? el("ul", { className: "mv-dl-list" }, ...rows) : el("p", { text: "Nothing downloaded." }),
    el("div", { className: "mv-check" }, auto, ahead)], foot: button("Done", "primary", () => p.close()), onclose: () => under(false) });
  under(true);
}

function closeRibbon() { if (!ribbon) return; ribbon.remove(); ribbon = null; opened = null; document.removeEventListener("keydown", onTitleKey, true); under(false); }
function under(on) {
  const m = document.querySelector(".mv-page .mv-main");
  if (!m) return;
  m.inert = on;
  m.classList.toggle("under", on);
}

async function remove(t) {
  try {
    // (Undo is for this library, whichever is shown by then)
    const space = spaceId();
    await ask({ space, do: "trash", id: t.id });
    closeRibbon();
    toast(`${t.name} moved to Trash`, "", () => ask({ space, do: "restore", id: t.id }).then(() => go("movies")).catch(fail));
    go("movies");
  } catch (e) { fail(e); }
}

// ---- the player

// How long the pointer may rest before the controls and the cursor go
const IDLE_MS = 3000;

let playing = null;
// `resume`: true starts where the person stopped, false from the start
// films this window's decoder stopped at (by video, while the app runs):
// played encoded anew, never as they are
const undecodable = new Set();
// when films were begun again in place, lately
let restarts = [];

// `before`: the picture that stood when the film began again another way,
// shown until its first new one
function play(t, v, resume, convert = false, burn = null, before = null, paused = false) {
  stopPlaying(false);
  const whole = lib?.converts && undecodable.has(v.id);
  if (whole) convert = true;
  // MP4 box parsing plays only MP4: anything else goes the converter's way
  if (!convert && lib?.converts && v.container && !["mp4", "m4v", "mov"].includes(v.container)) convert = true;
  const from = resume && v.place?.started ? v.place.at : 0;
  const t0 = performance.now();
  const url = videoUrl(v.id);
  let held = from === 0 && !convert ? takeHeld(url) : null;
  const source = held?.source ?? new MediaSource();
  const video = held?.video ?? el("video", { className: "mv-video", playsInline: true, src: URL.createObjectURL(source) });
  video.classList.add("mv-video");
  const sound = lib?.sound ?? { volume: 100, muted: false };
  video.volume = Math.min(1, Math.max(0, (sound.volume ?? 100) / 100));
  video.muted = Boolean(sound.muted);
  // what the person asked for: the element is held to it, whatever else
  // starts or stops it (a player readied ahead, a stream begun again)
  let want = paused ? "pause" : "play";
  const note = el("p", { className: "mv-note", role: "status" });
  let noteTimer = 0;
  const say = (text, ms = 0) => { clearTimeout(noteTimer); note.textContent = text; if (ms) noteTimer = setTimeout(() => { if (note.textContent === text) note.textContent = ""; }, ms); };
  const time = el("span", { className: "mv-time", text: "0:00" });
  const seek = el("input", { type: "range", className: "mv-seek", min: "0", max: "1", step: "1", value: "0", ariaLabel: "Where in the film" });
  const buffered = el("i", { className: "buffered" });
  const played = el("i", { className: "played" });
  // the time under the pointer, over the bar
  const hover = el("div", { className: "mv-hover", ariaHidden: "true" });
  const track = el("div", { className: "mv-bar" }, el("span", { className: "rail" }, buffered, played), seek, hover);
  // a button a mouse presses keeps the focus where it was, so Space and
  // the keys below stay the player's, never a button's pressed again
  const btn = (props, ...kids) => el("button", { type: "button", onpointerdown: (e) => e.preventDefault(), ...props }, ...kids);

  // a TV on the home network (movies.md, Casting): the film plays there and
  // this window is its remote, until casting stops and it goes on here
  let cast = null;
  const order = (what, at) => ask({ do: "castControl", what, at }).catch(fail);
  const start = () => { if (want === "play" && !cast && playing?.video === video) video.play().catch(refused); };
  // a play the window refuses (not a pause that came first) leaves it paused
  const refused = (e) => { if (e?.name !== "AbortError" && video.paused) { want = "pause"; paint(); } };
  const setWant = (w) => {
    want = w;
    if (cast) { cast.paused = w === "pause"; order(w === "pause" ? "pause" : "play"); paint(); return; }
    if (w === "play") video.play().catch(refused); else video.pause();
    paint();
  };
  const toggle = () => setWant(want === "play" ? "pause" : "play");
  const playBtn = btn({ className: "mv-ic", ariaLabel: "Pause", onclick: toggle }, icon("pause"));
  const bigPlay = btn({ className: "mv-big", ariaLabel: "Play", onclick: () => setWant("play") }, icon("play"));
  // one seek at a time: one asked for while another is under way waits for
  // it, and only the last of those is made (a drag of the bar asks for
  // dozens; seeks on the heels of seeks could hang the window's player,
  // GStreamer 1.24, 2026-12-17)
  let nextSeek = null, leaving = null, wanted = 0;
  // where the clock and the bar are: at the jump's place the moment it is
  // asked for, the picture follows
  const clockAt = () => nextSeek ?? leaving ?? video.currentTime;
  const seekTo = async (t) => {
    if (video.seeking || leaving !== null) { nextSeek = t; paint(); return; }
    leaving = wanted = t;
    paint();
    try {
      await holdPicture();
      // (moved on meanwhile: made ready for where it goes now)
      for (;;) {
        await playing?.stop?.fresh?.(wanted);
        if (nextSeek === null) break;
        wanted = nextSeek;
        nextSeek = null;
      }
    } finally { leaving = null; }
    if (playing?.video !== video) return;
    listen();
    video.currentTime = wanted;
    clearTimeout(landing);
    landing = setTimeout(landAgain, 2500);
  };
  // A jump that has not landed though its place is held: now and then the
  // window's player got no picture of it for good (WebKitGTK 2.52, AV1). Made
  // again, to where the bar is now, and if that does not land either, the
  // player is begun again there (asked again it never did, four times of four)
  let landing = 0;
  const landAgain = (tried = false) => {
    if (playing?.video !== video || !video.seeking) return;
    const b = video.buffered;
    let held = false;
    for (let i = 0; i < b.length; i++) held ||= b.start(i) <= wanted + NEAR && b.end(i) > wanted + 0.5;
    if (held && tried && beginAgain("a jump did not land")) return;
    if (held) {
      wanted = nextSeek ?? wanted;
      nextSeek = null;
      trace("again", wanted.toFixed(1));
      listen();
      video.currentTime = wanted;
    }
    landing = setTimeout(landAgain, 2500, held);
  };
  // where the film is, also once its player has failed (which then says 0)
  let lastAt = 0;
  video.addEventListener("timeupdate", () => { if (!video.error && !video.seeking && video.currentTime) lastAt = video.currentTime; });
  const placeNow = () => nextSeek ?? (leaving !== null || video.seeking || !lastAt ? wanted || from : lastAt);
  // The film begun again where it is, playing or paused as it was, with the
  // picture that stands kept until its first new one. `anew`: encoded anew
  const restart = (anew) => {
    const at = placeNow(), picture = heldPicture.hidden && performance.now() - letGoAt > 3000 ? null : heldPicture;
    // (what this player had still to do with that picture is not done)
    holding++;
    if (picture && !heldPicture.full && gives(spare)) { over(heldPicture, spare); heldPicture.full = true; }
    heldPicture.hidden = false;
    const still = want === "pause";
    stopPlaying(false);
    play(t, { ...v, place: { started: at > 0, at } }, at > 0, anew, burn, picture, still);
  };
  // the same way, a few times at most: a film that stops each time is said to
  const beginAgain = (why) => {
    restarts = restarts.filter((x) => performance.now() - x < 30_000);
    if (restarts.length >= 3) return false;
    restarts.push(performance.now());
    trace("again from here", placeNow().toFixed(1), why);
    restart(convert);
    return true;
  };
  // The picture before a jump stands until the first one after it is drawn:
  // the window lets its own go at once, and showed black (green, where a
  // graphics chip decodes) until then
  const heldPicture = before ?? el("canvas", { className: "mv-before", hidden: true, ariaHidden: "true" });
  if (before) video.addEventListener("playing", () => { if (nextSeek === null && leaving === null) letPictureGo(); }, { once: true });
  let holding = 0, letGoAt = -Infinity, landedAt = Infinity;
  // drawn, not only asked for: two frames of the page on (after one, 13 to 39
  // of 200 jumps still showed black for a moment; a hidden window draws
  // none, and one that stopped drawing holds no jump back for long)
  const drawn = () => new Promise((ok) => { if (document.hidden) { ok(); return; } const late = setTimeout(ok, 1500); requestAnimationFrame(() => requestAnimationFrame(() => { clearTimeout(late); ok(); })); });
  // Whether the window gives the picture it shows: for a moment after a jump
  // it copies as nothing, and nothing would be held (black)
  const probe = el("canvas", { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true });
  const gives = (of = video) => {
    probe.clearRect(0, 0, 1, 1);
    probe.drawImage(of, 0, 0, 1, 1);
    return probe.getImageData(0, 0, 1, 1).data[3] > 0;
  };
  // `sure`: over the one there only if the window gives one now
  const spare = el("canvas");
  const copyPicture = (sure = false) => {
    const scale = Math.min(1, (overlay.clientWidth * devicePixelRatio) / video.videoWidth, (overlay.clientHeight * devicePixelRatio) / video.videoHeight);
    const [w, h] = [video.videoWidth, video.videoHeight].map((n) => Math.max(1, Math.round(n * scale)));
    if (sure) {
      spare.width = w; spare.height = h;
      spare.getContext("2d").drawImage(video, 0, 0, w, h);
      if (!gives(spare)) return;
    }
    const g = heldPicture.getContext("2d");
    // (made anew only for another size: it takes as long as the copy)
    if (heldPicture.width !== w || heldPicture.height !== h) { heldPicture.width = w; heldPicture.height = h; } else g.clearRect(0, 0, w, h);
    g.drawImage(sure ? spare : video, 0, 0, w, h);
    heldPicture.full = true;
  };
  const holdPicture = async () => {
    const mine = ++holding;
    // (one begun again after its decoder stopped can stand there with nothing in it)
    // (and one that stands is made the newest: a slow window had not told of
    // the last jump's, and the one from before it stood through the next too)
    if (!heldPicture.hidden && heldPicture.full) { if (video.readyState >= 2 && video.videoWidth) copyPicture(true); return; }
    if (video.readyState < 2 || !video.videoWidth) return;
    // (looked at each time: also a film that had played on for a while gave
    // none now and then on a busy computer, and an empty copy is black. A
    // jump waits for it: a later picture, but never none)
    const since = performance.now();
    for (; ; await new Promise((ok) => setTimeout(ok, 15))) {
      if (mine !== holding) return;
      if (performance.now() - since > 3000) { trace("held none"); return; }
      copyPicture();
      if (gives(heldPicture)) break;
      heldPicture.full = false;
    }
    trace("held", video.currentTime.toFixed(2), `after ${Math.round(performance.now() - since)}`);
    heldPicture.hidden = false;
    await drawn();
  };
  // the first picture told of near the place of the jump being made: paused,
  // the window can tell of it before it says that the jump has landed
  let atPlace = null;
  const listen = () => {
    const place = wanted, mine = atPlace = { came: false };
    mine.out = new Promise((ok) => { mine.ok = ok; });
    const told = (_, frame) => {
      mine.ok();
      if (atPlace !== mine || mine.came) return;
      mine.came = Math.abs(frame.mediaTime - place) <= 0.1;
      if (!mine.came) video.requestVideoFrameCallback(told);
    };
    video.requestVideoFrameCallback?.(told);
  };
  const pictureOut = () => Promise.race([atPlace?.out, new Promise((ok) => setTimeout(ok, 250))]);
  // let go, nothing stays in it: shown again for the next jump, the window
  // first drew what it held for the one before
  // (kept aside: a decoder that stops just after needs it, `cannot`)
  const over = (to, from) => { to.width = from.width; to.height = from.height; to.getContext("2d").drawImage(from, 0, 0); };
  const empty = () => { over(spare, heldPicture); heldPicture.getContext("2d").clearRect(0, 0, heldPicture.width, heldPicture.height); heldPicture.full = false; };
  const letPictureGo = () => {
    const mine = ++holding;
    const go = () => drawn().then(() => { if (mine !== holding) return; heldPicture.hidden = true; empty(); letGoAt = performance.now(); trace("let go"); });
    if (!video.requestVideoFrameCallback) { go(); return; }
    // One of this place: of two jumps on each other's heels the window can
    // still tell of the first one's picture after the second has landed. And
    // the one after it too, as the window tells of a picture before it is on
    // the screen. Paused, none follows, and now and then the window showed
    // black until it played on: the new picture is copied over the old one, and
    // stands until then. None told of in ten seconds of playing: what the
    // window shows is shown
    let one = false;
    const standIn = () => { if (video.paused && !heldPicture.hidden) copyPicture(true); };
    const told = (_, frame) => {
      if (mine !== holding) return;
      if (!one) trace("told", frame.mediaTime.toFixed(2));
      const near = Math.abs(frame.mediaTime - video.currentTime);
      if (one && !video.paused) { go(); return; }
      // (paused, a second one told of is no sign that the window shows it: it
      // was black for a third of a second and more, AV1)
      if (video.paused ? near <= 0.1 : near <= 1) { one = true; standIn(); }
      video.requestVideoFrameCallback(told);
      // (a busy window can tell of no second one while it plays on)
      if (one) setTimeout(() => { if (mine === holding && !video.paused && gives()) go(); }, 700);
    };
    if (atPlace?.came) { one = true; standIn(); }
    video.requestVideoFrameCallback(told);
    // paused and none told of: the jump has landed, so its picture is there
    setTimeout(() => { if (mine === holding && !one) standIn(); }, 500);
    setTimeout(() => { if (mine === holding && !video.paused) go(); }, 10_000);
  };
  video.addEventListener("seeked", () => {
    landedAt = performance.now();
    trace("seeked", video.currentTime.toFixed(1), `r${video.readyState}`, nextSeek ?? "");
    if (nextSeek === null) { letPictureGo(); return; }
    // the next one only once this one's picture is out: a jump begun in the
    // moment the last had landed hung the window's player for good (AV1, the
    // bar dragged, WebKitGTK 2.52)
    leaving = nextSeek;
    nextSeek = null;
    pictureOut().then(() => {
      const t = nextSeek ?? leaving;
      leaving = nextSeek = null;
      if (playing?.video === video) seekTo(t);
    });
  });
  // a skip is shown: a mark by the side it goes to, for a moment
  let markEl = null, markTimer = 0;
  const mark = (d) => {
    if (!d) return;
    markEl?.remove();
    markEl = el("div", { className: `mv-mark ${d > 0 ? "fwd" : "back"}`, ariaHidden: "true" }, icon(d > 0 ? "skip-fwd" : "skip-back"));
    overlay.append(markEl);
    clearTimeout(markTimer);
    markTimer = setTimeout(() => { markEl?.remove(); markEl = null; }, 700);
  };
  const skip = (d) => {
    mark(d);
    if (cast) { cast.at = Math.max(0, cast.at + d); order("seek", cast.at); return; }
    seekTo(Math.max(0, Math.min((video.duration || 0) - 1, clockAt() + d)));
  };
  const castOff = async () => {
    const c = cast;
    cast = null;
    clearInterval(c.timer);
    castBtn.ariaPressed = "false";
    say("");
    await ask({ do: "castStop" }).catch(() => {});
    if (playing?.video === video) { await seekTo(c.at); start(); }
  };
  // pairing an AirPlay TV, each step the person's: the PIN on that TV's own
  // screen, typed once, then the key's fingerprint approved before it is kept
  const abort = (tv, text) => { ask({ do: "castAbort", receiver: tv.id }).catch(() => {}); say(text, 6000); };
  const askPin = (tv, device) => {
    const pin = el("input", { type: "text", className: "mv-pin", inputMode: "numeric", maxLength: 4, autocomplete: "off", ariaLabel: `The PIN on ${tv.name}`, placeholder: "PIN" });
    const pair = () => { if (/^\d{4}$/.test(pin.value)) castOn(tv, { pin: pin.value }); };
    pin.addEventListener("keydown", (e) => { if (e.key === "Enter") pair(); });
    note.replaceChildren(el("span", { className: "mv-cast" },
      el("span", { text: `Type the PIN shown on ${tv.name} (${device}). It must be on that TV's own screen.` }), pin,
      el("button", { type: "button", className: "mv-btn ghost", text: "Pair", onclick: pair }),
      el("button", { type: "button", className: "mv-btn ghost", text: "No PIN appeared", onclick: () => abort(tv, `Not paired: ${tv.name} showed no PIN.`) })));
    pin.focus();
  };
  const askApprove = (tv, fingerprint) => note.replaceChildren(el("span", { className: "mv-cast" },
    el("span", { text: `${tv.name}'s key: ${fingerprint}. Keep it and play there?` }),
    el("button", { type: "button", className: "mv-btn ghost", text: "Keep", onclick: () => castOn(tv, { approve: true }) }),
    el("button", { type: "button", className: "mv-btn ghost", text: "Don't keep", onclick: () => abort(tv, `Not paired with ${tv.name}.`) })));
  // a TV whose key is not the one paired here is told nothing; forgetting it is the person's choice
  const keyChanged = (tv) => note.replaceChildren(el("span", { className: "mv-cast" },
    el("span", { text: `${tv.name} is not the TV paired here: its key changed. Nothing was sent.` }),
    el("button", { type: "button", className: "mv-btn ghost", text: "Forget it", onclick: async () => {
      try { await ask({ do: "castForget", receiver: tv.id }); } catch (e) { fail(e); return; }
      say(`Forgotten. Choose ${tv.name} again to pair it.`, 6000);
    } })));
  const castOn = async (tv, pairing) => {
    // the TV plays it now: nothing is converted ahead for here
    playing?.stop?.unprepare?.();
    say(`Starting on ${tv.name}…`);
    let r;
    try { r = await ask({ do: "castStart", receiver: tv.id, video: v.id, from: video.currentTime || 0, ...(pairing || {}) }); } catch (e) { say(""); fail(e); return; }
    if (r?.pin) { askPin(tv, r.device); return; }
    if (r?.fingerprint) { askApprove(tv, r.fingerprint); return; }
    if (r?.changed) { keyChanged(tv); return; }
    video.pause();
    castBtn.ariaPressed = "true";
    say(`Playing on ${tv.name}`);
    cast = { at: video.currentTime || 0, paused: false, timer: setInterval(async () => {
      // the player closed: the TV plays on, this window no longer follows it
      if (!video.isConnected) { clearInterval(cast?.timer); return; }
      const st = await ask({ do: "castState" }).catch(() => null);
      if (!cast || !st) return;
      if (!st.on) { castOff(); return; }
      cast.at = st.at;
      time.textContent = time.title = clock(st.at);
      if (st.error) say(st.error);
    }, 2000) };
  };
  // the TV button is there only while a TV answers on this network
  let tvs = [];
  const castBtn = btn({ className: "mv-ic", ariaLabel: "Play on a TV", ariaPressed: "false", hidden: true, onclick: () => {
    if (cast) { castOff(); return; }
    if (tvs.length === 1) { castOn(tvs[0]); return; }
    note.replaceChildren(el("span", { className: "mv-cast" }, ...tvs.map((tv) => el("button", { type: "button", className: "mv-btn ghost", text: tv.name, onclick: () => castOn(tv) }))));
  } }, icon("cast"));
  const lookForTvs = () => ask({ do: "castFind" }).then((r) => {
    if (playing?.video !== video) return;
    tvs = r?.receivers ?? [];
    castBtn.hidden = !tvs.length && !cast;
  }, () => {});

  // subtitles: off, each text track kept with the video, each picture track
  // burned in by a converter; the choice is the person's, on every device.
  // Drawn by the page over the picture, never by the window's own tracks
  const choices = [{ label: "Off" }, ...(v.subs || []).map((lang, n) => ({ label: langName(lang) || `Subtitles ${n + 1}`, lang, n })),
    ...(lib?.converts ? (v.burn || []).map((b) => ({ label: `${langName(b.lang) || "Subtitles"} (picture)`, lang: b.lang, burn: b.n })) : [])];
  let lastLook = 0;
  let chosen = burn !== null ? Math.max(0, choices.findIndex((c) => c.burn === burn)) : 0;
  const subsLine = el("div", { className: "mv-subs", ariaLive: "off" });
  let cues = [];
  const showCues = () => {
    const at = video.currentTime;
    const on = cues.filter((c) => c.from <= at && at < c.to).map((c) => c.text);
    const text = on.join("\n");
    if (subsLine.dataset.text === text) return;
    subsLine.dataset.text = text;
    subsLine.replaceChildren(...on.flatMap((t) => t.split("\n")).map((l) => el("span", { text: l })));
  };
  const subsBtn = btn({ className: "mv-ic", ariaLabel: "Subtitles", ariaHasPopup: "menu", ariaExpanded: "false" }, icon("cc"));
  const showSubs = async (i, remember) => {
    const c = choices[i];
    if (!c) return;
    const again = (b) => { const at = video.currentTime || from; stopPlaying(false); play(t, { ...v, place: { started: at > 0, at } }, at > 0, b !== null, b); };
    if (c.burn !== undefined && c.burn !== burn) { if (remember) keepSubs(c.lang); again(c.burn); return; }
    if (c.burn === undefined && burn !== null) { if (remember) keepSubs(c.lang ?? ""); again(null); return; }
    chosen = i;
    subsBtn.ariaPressed = String(i > 0);
    cues = [];
    showCues();
    if (remember) keepSubs(c.lang ?? "");
    if (c.n === undefined) return;
    let r;
    try { r = await ask({ do: "subtitle", video: v.id, n: c.n }); } catch { if (chosen === i && video.isConnected) say("These subtitles could not be loaded just now. Choose them again in a moment.", 6000); return; }
    if (chosen !== i || !video.isConnected) return;
    cues = parseVtt(r.vtt);
    if (!cues.length) say("This subtitle track has no lines to show.", 6000);
    showCues();
  };
  // a word of what was just done (the sound, the speed), for a moment
  let hudEl = null, hudTimer = 0;
  const hud = (text) => {
    hudEl?.remove();
    hudEl = el("div", { className: "mv-hud", role: "status", text });
    overlay.append(hudEl);
    clearTimeout(hudTimer);
    hudTimer = setTimeout(() => { hudEl?.remove(); hudEl = null; }, 1200);
  };
  const speeds = [0.5, 0.75, 1, 1.25, 1.5, 2];
  const setSpeed = (r) => { video.playbackRate = r; hud(`${r}×`); };
  const speedBtn = btn({ className: "mv-ic", ariaLabel: "Speed", ariaHasPopup: "menu", ariaExpanded: "false" }, icon("speed"));
  const sizes = [["small", "S"], ["medium", "M"], ["large", "L"]];
  // the look of the words: on a box, with an edge round them, or bare
  const looks = [["box", "Box"], ["edge", "Edge"], ["none", "None"]];
  const keepLook = (k) => { try { localStorage.setItem("movies.subsbg", k); } catch { /* not kept */ } };
  const lookNow = () => { try { return localStorage.getItem("movies.subsbg") || "box"; } catch { return "box"; } };
  let menu = null;
  const closeMenu = () => { menu?.remove(); menu = null; subsBtn.ariaExpanded = "false"; speedBtn.ariaExpanded = "false"; awake(); };
  subsBtn.addEventListener("click", () => {
    if (menu) { closeMenu(); return; }
    const item = (c, i) => btn({ className: "item", role: "menuitemradio", ariaChecked: String(i === chosen), text: c.label, onclick: () => { closeMenu(); showSubs(i, true); } });
    const sizeRow = el("div", { className: "sizes", role: "group", ariaLabel: "Subtitle size" }, el("span", { text: "Size" }),
      ...sizes.map(([k, label]) => btn({ text: label, ariaLabel: k, ariaPressed: String(overlay.dataset.subs === k), onclick: (e) => {
        overlay.dataset.subs = k;
        for (const b of e.currentTarget.parentElement.querySelectorAll("button")) b.ariaPressed = String(b === e.currentTarget);
        if (lib) lib.subtitles = { ...(lib.subtitles || {}), size: k };
        ask({ do: "prefs", language: lib?.subtitles?.language || "", size: k }).catch(() => {});
      } })));
    // what the file holds and this cannot read, said and never left out
    const unread = (v.unread || []).map((u) => el("div", { className: "item unread", role: "menuitem", ariaDisabled: "true", text: `${langName(u.lang) || "Subtitles"}: cannot be read here (${u.why})` }));
    const lookRow = el("div", { className: "sizes bg", role: "group", ariaLabel: "Subtitle background" }, el("span", { text: "Background" }),
      ...looks.map(([k, label]) => btn({ text: label, ariaLabel: label, ariaPressed: String(overlay.dataset.subsbg === k), onclick: (e) => {
        overlay.dataset.subsbg = k;
        keepLook(k);
        for (const b of e.currentTarget.parentElement.querySelectorAll("button")) b.ariaPressed = String(b === e.currentTarget);
      } })));
    menu = el("div", { className: "mv-menu", role: "menu", ariaLabel: "Subtitles" }, ...(choices.length > 1 ? choices.map(item) : []), ...unread,
      ...(choices.length > 1 ? [sizeRow, lookRow] : unread.length ? [] : [el("div", { className: "none", role: "menuitem", ariaDisabled: "true", text: `No captions in this ${t.kind === "show" ? "episode" : "film"}` })]));
    controls.append(menu);
    subsBtn.ariaExpanded = "true";
    awake();
  });

  speedBtn.addEventListener("click", () => {
    if (menu) { const mine = menu.dataset.for === "speed"; closeMenu(); if (mine) return; }
    const item = (r) => btn({ className: "item", role: "menuitemradio", ariaChecked: String(video.playbackRate === r), text: `${r}×`, onclick: () => { closeMenu(); setSpeed(r); } });
    menu = el("div", { className: "mv-menu", role: "menu", ariaLabel: "Speed" }, ...speeds.map(item));
    menu.dataset.for = "speed";
    controls.append(menu);
    speedBtn.ariaExpanded = "true";
    awake();
  });

  // the sound: muted or not, and how loud, kept for next time
  const muteBtn = btn({ className: "mv-ic", ariaLabel: "Mute", onclick: () => {
    if (video.muted || video.volume === 0) { video.muted = false; if (video.volume === 0) video.volume = 0.5; } else video.muted = true;
    keepSound();
  } }, icon("sound"));
  const volume = el("input", { type: "range", className: "mv-volume", min: "0", max: "1", step: "0.05", value: String(video.volume), ariaLabel: "Volume" });
  volume.addEventListener("input", () => { video.volume = Number(volume.value); video.muted = video.volume === 0; });
  volume.addEventListener("change", keepSound);
  function keepSound() {
    const s = { volume: Math.round(video.volume * 100), muted: video.muted };
    if (lib) lib.sound = s;
    ask({ do: "prefs", ...s }).catch(() => {});
  }
  const paintSound = () => {
    const off = video.muted || video.volume === 0;
    muteBtn.replaceChildren(icon(off ? "mute" : "sound"));
    muteBtn.ariaLabel = off ? "Sound on" : "Mute";
    if (!volume.matches(":active")) volume.value = String(off ? 0 : video.volume);
  };
  video.addEventListener("volumechange", paintSound);

  const full = () => (document.fullscreenElement ? document.exitFullscreen() : overlay.requestFullscreen?.())?.catch?.(() => {});
  const fullBtn = btn({ className: "mv-ic", ariaLabel: "Whole screen", onclick: full }, icon("full"));
  // the film in a small window over the others, where the window's player can
  const small = document.pictureInPictureEnabled && video.requestPictureInPicture ? {
    on: () => document.pictureInPictureElement === video, go: () => (small.on() ? document.exitPictureInPicture() : video.requestPictureInPicture()) }
    : video.webkitSupportsPresentationMode?.("picture-in-picture") ? {
      on: () => video.webkitPresentationMode === "picture-in-picture", go: () => video.webkitSetPresentationMode(small.on() ? "inline" : "picture-in-picture") } : null;
  const toSmall = () => { try { small?.go()?.catch?.(() => {}); } catch { /* the window would not */ } };
  const smallBtn = btn({ className: "mv-ic", ariaLabel: "Picture in picture", hidden: !small, onclick: toSmall }, icon("pip"));
  const onFull = () => fullBtn.replaceChildren(icon(document.fullscreenElement === overlay ? "exit-full" : "full"));
  document.addEventListener("fullscreenchange", onFull);
  const controls = el("div", { className: "mv-controls" }, track,
    el("div", { className: "mv-c-row" }, playBtn,
      btn({ className: "mv-ic", ariaLabel: "Back 10 seconds", onclick: () => skip(-10) }, icon("skip-back")),
      btn({ className: "mv-ic", ariaLabel: "On 10 seconds", onclick: () => skip(10) }, icon("skip-fwd")),
      el("span", { className: "mv-sound" }, muteBtn, volume),
      time, el("span", { className: "grow" }),
      subsBtn, speedBtn, castBtn, smallBtn,
      fullBtn));
  // what plays, over the bar: its name, what is known of it and what it is about, while
  // it is paused
  const isShow = t.kind === "show";
  const facts = [t.year, isShow ? epLabel(v) : null, v.ms ? minutes(v.ms / 1000) : v.runtime ? `${v.runtime} m` : null, v.quality].filter(Boolean);
  const about = (isShow ? v.overview : t.overview) || "";
  const title = el("div", { className: "mv-now" },
    el("h2", { text: t.name }),
    isShow && v.name ? el("p", { className: "ep", text: v.name }) : null,
    facts.length ? el("p", { className: "facts" }, ...facts.map((f) => el("span", { text: String(f) }))) : null,
    about ? el("p", { className: "about", text: about }) : null);
  controls.prepend(title);
  const overlay = el("div", { className: "mv-player", role: "dialog", ariaLabel: t.kind === "show" ? `${t.name} · ${epLabel(v)}` : t.name, tabIndex: -1 },
    video, heldPicture, subsLine,
    el("div", { className: "mv-p-top" },
      btn({ className: "mv-ic close", ariaLabel: "Close", onclick: () => stopPlaying() }, icon("x"))),
    el("div", { className: "mv-center" }, bigPlay), note, controls);
  overlay.dataset.subs = lib?.subtitles?.size || "medium";
  overlay.dataset.subsbg = lookNow();
  // the picture waiting is shown by a spinner, but not at once: a jump that lands in a moment shows none
  const spin = el("div", { className: "mv-spin", ariaHidden: "true" });
  overlay.append(spin);
  let spinTimer = 0;
  const waitingNow = () => !cast && !video.ended && (video.seeking || (want === "play" && !video.paused && video.readyState < 3));
  const paintSpin = () => {
    if (waitingNow()) { if (!spinTimer && !spin.classList.contains("on")) spinTimer = setTimeout(() => { spinTimer = 0; if (waitingNow()) spin.classList.add("on"); }, 500); }
    else { clearTimeout(spinTimer); spinTimer = 0; spin.classList.remove("on"); }
  };
  for (const e of ["seeking", "seeked", "waiting", "canplay", "playing", "pause"]) video.addEventListener(e, paintSpin);
  // the wheel over the picture is the sound
  const louder = (d) => { video.muted = false; video.volume = Math.max(0, Math.min(1, Math.round((video.volume + d) * 100) / 100)); keepSound(); hud(`${Math.round(video.volume * 100)}%`); };
  overlay.addEventListener("wheel", (e) => {
    if (menu?.contains(e.target) || e.target === volume) return;
    e.preventDefault();
    louder(e.deltaY < 0 ? 0.05 : -0.05);
  }, { passive: false });
  document.body.append(overlay);
  overlay.focus();

  // the controls and the cursor go after a while with the pointer still,
  // while playing; any movement or key brings them back
  let idleTimer = 0;
  function awake() {
    overlay.classList.remove("idle");
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => { idleTimer = 0; if (want === "play" && !video.paused && !menu && !cast) overlay.classList.add("idle"); else awake(); }, IDLE_MS);
  }
  overlay.addEventListener("pointermove", awake);
  overlay.addEventListener("pointerdown", awake);
  // a click on the picture plays or pauses it; a double click is the whole screen
  const onPicture = (e) => e.target === video || e.target === overlay || e.target.classList?.contains("mv-center") || e.target === subsLine || subsLine.contains(e.target);
  // a finger: a tap shows or hides the controls, two on a side jump ten seconds to it
  let touch = false, tapped = -Infinity;
  overlay.addEventListener("pointerdown", (e) => { touch = e.pointerType === "touch"; }, true);
  const tap = (e) => {
    const now = performance.now(), again = now - tapped < 300, x = e.clientX / overlay.clientWidth;
    tapped = again ? -Infinity : now;
    if (again && (x < 0.4 || x > 0.6)) { skip(x < 0.4 ? -10 : 10); return; }
    if (wasIdle) awake(); else if (want === "play") { clearTimeout(idleTimer); idleTimer = 0; overlay.classList.add("idle"); }
  };
  // (a touch wakes the controls before its click comes)
  let wasIdle = false;
  overlay.addEventListener("pointerdown", () => { wasIdle = overlay.classList.contains("idle"); }, true);
  overlay.addEventListener("click", (e) => { if (onPicture(e)) { if (menu) closeMenu(); else if (touch) tap(e); else toggle(); } });
  overlay.addEventListener("dblclick", (e) => { if (onPicture(e) && !touch) full(); });

  // the person's language, when this video has it
  const language = lib?.subtitles?.language;
  if (burn === null && language) { const i = choices.findIndex((c) => lang3(c.lang) === lang3(language) && c.n !== undefined); if (i > 0) showSubs(i, false); }
  subsBtn.ariaPressed = String(chosen > 0);
  const of = () => (Number.isFinite(video.duration) ? Math.round(video.duration) : null);
  let lastLocal = 0, lastStored = performance.now(), stilled = Boolean(t.poster || t.still);
  const save = (store) => {
    const at = Math.round(video.currentTime || 0);
    if (at < 5) return null;
    return ask({ do: "place", video: v.id, at, of: of(), store }).then((r) => {
      // the library and the title behind the player show where it is now
      if (store && playing?.video === video) behind();
      // watched, with auto-remove: the next episodes come down
      for (const next of r?.download || []) { if (lib?.downloads) lib.downloads.videos[next] = false; ask({ do: "download", video: next }).catch(() => {}); }
    }).catch(() => {});
  };
  // how much is here ahead of what plays, as the bar's lighter part
  const ahead = () => {
    const b = video.buffered, at = video.currentTime;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= at + 0.5 && at < b.end(i)) return b.end(i);
    return at;
  };
  function paint() {
    const len = video.duration || v.ms / 1000 || 0;
    seek.max = String(Math.max(1, Math.round(len)));
    if (!seek.matches(":active")) seek.value = String(Math.round(clockAt()));
    const pct = (x) => `${len ? Math.min(100, (x / len) * 100) : 0}%`;
    played.style.width = pct(clockAt());
    buffered.style.width = pct(ahead());
    // all of it on hover where a phone's width cuts it short
    if (!cast) time.textContent = time.title = len ? `${clock(clockAt())} / ${clock(len)}` : clock(clockAt());
    const paused = cast ? cast.paused : want === "pause";
    // (drawn anew only when it changes: this runs with every tick of the clock)
    if (playBtn.ariaLabel !== (paused ? "Play" : "Pause")) playBtn.replaceChildren(icon(paused ? "play" : "pause"));
    playBtn.ariaLabel = paused ? "Play" : "Pause";
    overlay.classList.toggle("paused", paused);
    if (paused) { overlay.classList.remove("idle"); clearTimeout(idleTimer); idleTimer = 0; } else if (!overlay.classList.contains("idle") && !idleTimer) awake();
    if (cues.length) showCues();
    paintSpin();
  }
  // the bar and the subtitles follow the picture, also while it waits
  const ticker = setInterval(() => { if (video.isConnected) paint(); }, 250);
  video.addEventListener("timeupdate", () => {
    if (!video.seeking && leaving === null && video.currentTime) wanted = video.currentTime;
    paint();
    const now = performance.now();
    if (now - lastLocal > 10_000) { lastLocal = now; save(now - lastStored > 120_000); if (now - lastStored > 120_000) lastStored = now; }
    // a title with no picture: a frame a minute in (movies.md, Metadata)
    if (!stilled && video.currentTime > 60) { stilled = true; stillOf(t, video); }
  });
  // the element held to what the person asked for
  video.addEventListener("play", () => { if (want === "pause" || cast) video.pause(); paint(); });
  video.addEventListener("pause", () => {
    if (want === "play" && video.ended) want = "pause";
    paint();
    save(true);
  });
  video.addEventListener("ended", () => { want = "pause"; paint(); save(true); });
  for (const e of ["playing", "waiting", "progress", "seeked", "durationchange"]) video.addEventListener(e, paint);
  video.addEventListener("playing", () => { if (window.__movies.play < 0 || playing?.t0 === t0) window.__movies.play = performance.now() - t0; }, { once: true });
  video.addEventListener("seeking", () => { if (playing) playing.seekAt = performance.now(); paint(); });
  video.addEventListener("seeked", () => { if (playing?.seekAt) window.__movies.seek = performance.now() - playing.seekAt; });
  // a picture that stops for more data while playing, for the walk's note
  const stats = { waiting: 0, stalledMs: 0, since: 0 };
  video.addEventListener("waiting", () => { if (video.currentTime > 0.5 && !video.seeking) { stats.waiting++; stats.since = performance.now(); } });
  video.addEventListener("playing", () => { if (stats.since) { stats.stalledMs += performance.now() - stats.since; stats.since = 0; } });
  window.__mvStats = stats;
  // the pointer resting on the bar: the stream for where it is begun ahead (a
  // click there then lands at once), and let go if the pointer leaves
  let hoverTimer = 0, leaveTimer = 0;
  seek.addEventListener("pointermove", (e) => {
    clearTimeout(leaveTimer);
    clearTimeout(hoverTimer);
    const r = seek.getBoundingClientRect(), len = video.duration || v.ms / 1000 || 0;
    if (!len || !r.width) return;
    const t = Math.max(0, Math.min(len - 1, ((e.clientX - r.left) / r.width) * len));
    hover.textContent = clock(t);
    hover.style.left = `clamp(30px, ${((e.clientX - r.left) / r.width) * 100}%, calc(100% - 30px))`;
    hover.classList.add("on");
    hoverTimer = setTimeout(() => { if (!cast) playing?.stop?.prepare?.(t); }, 400);
  });
  seek.addEventListener("pointerleave", () => { hover.classList.remove("on"); clearTimeout(hoverTimer); leaveTimer = setTimeout(() => playing?.stop?.unprepare?.(), 1500); });
  seek.addEventListener("input", () => { if (cast) { cast.at = Number(seek.value); order("seek", cast.at); } else seekTo(Number(seek.value)); });
  // the bar let go by a mouse or a finger: the arrows are the player's ten
  // seconds again, not the bar's own one (reached by Tab, it keeps them)
  seek.addEventListener("pointerup", () => overlay.focus());
  overlay.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    awake();
    // typing a TV's PIN
    if (e.target.matches?.("input[type=text]")) return;
    const len = video.duration || 0;
    if (e.key === " " || e.key === "k") { e.preventDefault(); toggle(); }
    else if (e.key === "ArrowLeft" || e.key === "ArrowRight") { if (e.target === seek || e.target === volume) return; e.preventDefault(); skip(e.key === "ArrowLeft" ? -10 : 10); }
    else if (e.key === "j" || e.key === "l") skip(e.key === "j" ? -10 : 10);
    else if (e.key === "ArrowUp" || e.key === "ArrowDown") { if (e.target === seek || e.target === volume) return; e.preventDefault(); louder(e.key === "ArrowUp" ? 0.05 : -0.05); }
    else if (/^[0-9]$/.test(e.key) && len && !cast) { mark(0); seekTo(len * (Number(e.key) / 10)); }
    else if (e.key === "Home" && !cast) seekTo(0);
    else if (e.key === "End" && len && !cast) seekTo(Math.max(0, len - 1));
    else if ((e.key === "," || e.key === ".") && video.paused && !cast) seekTo(Math.max(0, video.currentTime + (e.key === "." ? 1 : -1) / 24));
    else if (e.key === ">" || e.key === "<") { const i = speeds.indexOf(video.playbackRate); const at = i < 0 ? speeds.indexOf(1) : i; setSpeed(speeds[Math.max(0, Math.min(speeds.length - 1, at + (e.key === ">" ? 1 : -1)))]); }
    else if (e.key === "c" && choices.length > 1) { if (chosen > 0) { lastLook = chosen; showSubs(0, true); } else showSubs(lastLook || choices.findIndex((c) => c.n !== undefined), true); }
    else if (e.key === "i") toSmall();
    else if (e.key === "f") full();
    else if (e.key === "m") muteBtn.click();
    else if (e.key === "Escape" && menu) closeMenu();
    else if (e.key === "Escape" && !document.fullscreenElement) stopPlaying();
  });
  const hidden = () => { if (document.hidden) save(true); };
  document.addEventListener("visibilitychange", hidden);
  window.__movies.play = -1;
  // what the window cannot play is converted on this computer, when it can
  // (the place is the last one asked for: a player that failed says 0)
  const cannot = (why, stopped = false) => {
    trace("cannot", why, stopped);
    // its decoder stopped, or it never played: from the same place, encoded anew
    // (a piece the window failed to push to its decoder, now and then just as
    // a jump lands, is no fault of the film's: begun again as it is)
    if (stopped && (whole || /push buffer/i.test(stopped)) && beginAgain(stopped)) return;
    if ((!convert || (stopped && !whole)) && lib?.converts) {
      if (stopped) undecodable.add(v.id);
      restart(true);
      return;
    }
    // nothing on this device can contain the converter: said as it is
    say(String(why).startsWith("Can't convert safely") ? String(why) : `This device cannot play this file yet (${why}).`);
  };
  const stop = convert ? convertedStream(video, source, v, from, cannot, burn, whole) : held ? held.start(cannot) : playVideo(video, source, url, cannot);
  if (from && !convert) { const jump = () => { video.currentTime = from; }; if (video.readyState >= 1) jump(); else video.addEventListener("loadedmetadata", jump, { once: true }); }
  playing = { overlay, video, stop, save, t0, v, t, done: () => { clearInterval(ticker); clearTimeout(idleTimer); clearTimeout(noteTimer); document.removeEventListener("visibilitychange", hidden); } };
  held = null;
  start();
  paint();
  paintSound();
  awake();
  lookForTvs();
}

// Our own WebVTT (subtitles.rs `vtt`): its cues' times and text
function parseVtt(text) {
  const secs = (s) => { const p = s.trim().split(":").map(Number); return p.reduce((a, x) => a * 60 + x, 0); };
  const out = [];
  for (const block of String(text).replace(/\r/g, "").split(/\n\n+/)) {
    const lines = block.split("\n");
    const i = lines.findIndex((l) => l.includes("-->"));
    if (i < 0) continue;
    const [a, b] = lines[i].split("-->");
    const from = secs(a), to = secs(b.trim().split(/\s/)[0]);
    const words = lines.slice(i + 1).join("\n").replace(/<[^>]*>/g, "").trim();
    if (words && Number.isFinite(from) && to > from) out.push({ from, to, text: words });
  }
  return out;
}

// a language as video files name it ("eng"), whether a file said "en" or "eng"
const THREE = { en: "eng", fr: "fre", fra: "fre", de: "ger", deu: "ger", es: "spa", it: "ita", pt: "por", nl: "dut", nld: "dut", sv: "swe",
  no: "nor", nb: "nor", da: "dan", fi: "fin", pl: "pol", ru: "rus", zh: "chi", zho: "chi", ja: "jpn", ko: "kor", ar: "ara", hi: "hin",
  tr: "tur", el: "gre", ell: "gre", he: "heb" };
const lang3 = (c) => { const l = (c || "").toLowerCase(); return THREE[l] ?? l; };
// "fre" or "fr": the language's own name, as the system names it
// Matroska names languages by their bibliographic codes ("ger"), which the
// system's names know by their terminology codes ("deu")
const TERM = { ger: "deu", fre: "fra", dut: "nld", chi: "zho", gre: "ell", cze: "ces", rum: "ron", per: "fas", arm: "hye", baq: "eus",
  bur: "mya", geo: "kat", ice: "isl", mac: "mkd", mao: "mri", may: "msa", slo: "slk", tib: "bod", wel: "cym", alb: "sqi" };
// and in English where the system has no names (a window without its
// locale data said "eng" and "ger")
const NAMES = { eng: "English", deu: "German", fra: "French", spa: "Spanish", ita: "Italian", nld: "Dutch", pol: "Polish", por: "Portuguese",
  rus: "Russian", vie: "Vietnamese", zho: "Chinese", jpn: "Japanese", kor: "Korean", ara: "Arabic", hin: "Hindi", tur: "Turkish", ell: "Greek",
  heb: "Hebrew", swe: "Swedish", nor: "Norwegian", dan: "Danish", fin: "Finnish", ces: "Czech", hun: "Hungarian", ron: "Romanian", ukr: "Ukrainian" };
function langName(code) {
  if (!code || code === "und") return "";
  const c = TERM[code.toLowerCase()] ?? code.toLowerCase();
  const own = NAMES[c] ?? NAMES[lang3(c)];
  let named = "";
  try { named = new Intl.DisplayNames([navigator.language || "en", "en"], { type: "language" }).of(c) || ""; } catch { /* no names here */ }
  return named && named.toLowerCase() !== c ? named : own ?? code;
}

function keepSubs(language) {
  if (lib) lib.subtitles = { ...(lib.subtitles || {}), language };
  ask({ do: "prefs", language, size: lib?.subtitles?.size || "" }).catch(() => {});
}

// What of a file that is not MP4 the window plays as it is (the import's
// reading of its tracks): rewrapped whole, or its picture with the sound
// made AAC; else it is converted.
function copying(v) {
  if (!v.mime || ["mp4", "m4v", "mov"].includes(v.container)) return null;
  if (MediaSource.isTypeSupported(v.mime)) return "all";
  const picture = v.mime.match(/codecs="([^,"]+)/)?.[1];
  if (picture && MediaSource.isTypeSupported(`video/mp4; codecs="${picture}, mp4a.40.2"`)) return "video";
  return null;
}

// A converted stream (movies_convert.rs): pieces of fragmented MP4 in
// order, appended as they come; a seek outside what is here starts the
// conversion again there. The bar keeps the film's own time.
function convertedStream(video, source, v, from, cannot, burnIn = null, whole = false) {
  let session = null, stopped = false, sb = null, gen = 0;
  // an H.264 film with open groups of pictures, once a piece has shown it (pieces.js)
  let openGroups = false;
  // where the stream being asked for begins: a seek there is its own start,
  // not a reason to ask again; and where the stream playing began
  let starting = null, playingFrom = null, asked = 0;
  // the source buffer done with whatever it was doing, whoever asked
  const idle = async () => { while (sb?.updating) await new Promise((ok) => sb.addEventListener("updateend", ok, { once: true })); };
  // A conversion asked for ahead of a jump, while the pointer rests on the
  // bar: the answer and the first piece are here when the click comes, and
  // the jump pays no round trip to wherever the film is converted. One at a
  // time, let go if no jump takes it
  let prepared = null, asking = 0, lastPrepared = 0, preparing = null;
  // an error ends this stream and lets the one asked for ahead go with it
  const giveUp = (why, decoder = false) => { dropPrepared(); cannot(why, decoder); };
  // the window's decoder stopped: nothing more of this stream shows
  const failed = () => { if (!stopped) giveUp("the window could not play this video", video.error?.message || true); };
  video.addEventListener("error", failed);
  const dropPrepared = () => {
    clearTimeout(preparing);
    const p = prepared;
    prepared = null;
    if (!p) return;
    clearTimeout(p.timer);
    p.r.then((r) => ask({ do: "convertStop", session: r.session }).catch(() => {}), () => {}); // a session never begun or already ended has nothing to stop
  };
  // A box converts for others too: at most one is asked for ahead, none while
  // another conversion of this player has not answered (this stream's own, or
  // the one before), and a new one only after a pause since the last, so the
  // pointer moving along the bar starts no conversion after another
  const PREPARE_EVERY = 1500;
  // whether a jump to `t` can take it
  const suits = (p, t) => t >= p.at && t - p.at < 3;
  const prepare = (t) => {
    if (stopped || !sb || here(t)) return;
    if (prepared && suits(prepared, Math.round(t))) return;
    clearTimeout(preparing);
    const wait = Math.max(0, lastPrepared + PREPARE_EVERY - performance.now());
    // nor while a jump waits for its first picture: a box or this device keeps
    // few conversions, and one more would end the one the jump took
    if (asking || (prepared && !prepared.answered) || wait || !here(video.currentTime)) { preparing = setTimeout(() => prepare(t), wait || 300); return; }
    dropPrepared();
    lastPrepared = performance.now();
    // from a second before: the bar lands on whole seconds, the pointer rests
    // between them, and a stream from after the place would never show it
    const from = Math.max(0, Math.round(t) - 1);
    const p = prepared = { at: from, answered: false, timer: setTimeout(() => { if (prepared === p) dropPrepared(); }, 15000) };
    p.r = ask({ do: "convert", video: v.id, from, copy: whole ? null : copying(v), burn: burnIn });
    p.r.then(() => { p.answered = true; }, () => { p.answered = true; });
    // its first piece too, as soon as it answers
    p.piece = p.r.then((r) => fetch(`${base}mc/${r.session}/0`)).then((res) => (res.ok ? res.arrayBuffer() : null)).catch(() => null); // none ahead: the jump asks for it itself
    p.r.catch(() => { if (prepared === p) prepared = null; });
  };
  // the prepared one, when it is for where the jump lands
  const takePrepared = (at) => {
    const p = prepared;
    if (!p || !suits(p, at)) return null;
    prepared = null;
    clearTimeout(p.timer);
    return p;
  };
  // A stream from `at`. The one playing goes on until this one has
  // answered, and gives way only if the player still wants `at`: a seek
  // back into what the playing one sent, while this one was asked for,
  // keeps the playing one (its start cleared the place the player went back
  // to, and the seek waited there for good: the bar dragged on and back,
  // PlayerScrub, 2026-12-21)
  const begin = async (at) => {
    const mine = ++asked;
    starting = at;
    trace("begin", mine, at.toFixed(1));
    let r;
    const t0 = performance.now(), mark = (what, piece = 0) => { if (window.__movies.stages && piece < 3) window.__movies.stages[what] = Math.round(performance.now() - t0); };
    window.__movies.stages = {};
    // asked for ahead, while the pointer rested on the bar? Then it has answered, or soon will
    let ahead = takePrepared(at);
    asking++;
    try {
      // one that failed is no failure of the jump: asked again the ordinary way, and only then said
      if (ahead) { try { r = await ahead.r; trace("prepared", mine, at.toFixed(1), ahead.at.toFixed(1)); } catch { trace("prepared failed", mine, at.toFixed(1)); ahead = null; } }
      if (!ahead) r = await ask({ do: "convert", video: v.id, from: at, copy: whole ? null : copying(v), burn: burnIn });
    } catch (e) { if (!stopped && mine === asked) giveUp(String(e)); return; } finally { asking--; }
    if (stopped || mine !== asked) { ask({ do: "convertStop", session: r.session }).catch(() => {}); return; }
    const now = video.currentTime;
    // (a place the playing one has, though this one would come to it too,
    // as after ten seconds back and forward again, is played from there)
    const keep = sb && here(now);
    if (!(now >= at - 0.01 && now - at < 10) || (keep && now - at > 1)) {
      ask({ do: "convertStop", session: r.session }).catch(() => {});
      starting = playingFrom;
      trace("moved", mine, at.toFixed(1), now.toFixed(1), keep ? "kept" : "again");
      if (!keep) begin(now);
      return;
    }
    // this stream's now: the one before ends
    const g = ++gen;
    playingFrom = at;
    if (session) ask({ do: "convertStop", session }).catch(() => {});
    session = r.session;
    const sess = r.session;
    let k = 0;
    mark("answered");
    trace("answered", mine, r.on ?? "", r.offset ?? "");
    if (!sb) {
      if (!MediaSource.isTypeSupported(r.mime)) { giveUp("no H.264 here"); return; }
      sb = source.addSourceBuffer(r.mime);
      sb.mode = "segments";
    } else {
      // the stream before may be appending a piece of its own: let it end,
      // then the buffer is this stream's alone (setting its offset while it
      // updates threw, and this stream never began: a far seek never landed)
      await idle();
      if (stopped || g !== gen) return;
      trace("clear", mine, source.readyState, ranges(sb.buffered));
      if (source.readyState === "open") sb.abort();
      if (sb.buffered.length) { sb.remove(0, Infinity); await idle(); }
      if (stopped || g !== gen) return;
      // moved after the answer and before the clearing was done: the place
      // still counted as here, so nothing asked for it, and it is gone now
      const moved = video.currentTime;
      if (!(moved >= at - 0.01 && moved - at < 10)) { trace("moved", mine, at.toFixed(1), moved.toFixed(1), "cleared"); begin(moved); return; }
    }
    // a rewrapped file keeps its own times; a converted one starts at 0
    const offset = r.offset ?? at;
    let tracks = null, times = null, waiting = null;
    while (!stopped && g === gen) {
      // the first piece may be here already (asked for ahead)
      const early = k === 0 && ahead ? await ahead.piece : null;
      const res = early ? { ok: true, status: 200, arrayBuffer: async () => early } : await fetch(`${base}mc/${sess}/${k}`).catch(() => null); // no answer is said below, as a stopped conversion
      // a stream begun again elsewhere (a seek) or stopped: this one's end,
      // a refusal of its ended session, is not the film's end
      if (stopped || g !== gen) return;
      // not made yet (the file reads slowly): asked again, never taken for the end
      if (res?.status === 503) { trace("503", mine, k); continue; }
      // the end of the film; before any of it, the conversion stopped:
      // said, never a black screen waiting
      if (!res?.ok) {
        if (waiting) { const last = waiting; waiting = null; await idle(); if (stopped || g !== gen) return; try { sb.appendBuffer(last); } catch (e) { giveUp(String(e)); return; } await idle(); }
        if (k > 1) { if (source.readyState === "open") source.endOfStream(); return; }
        const why = res ? await res.text().catch(() => "") : "";
        if (stopped || g !== gen) return;
        // one asked for ahead that ended meanwhile: asked for again, the ordinary way
        if (ahead) { trace("prepared ended", mine, k, why); begin(at); return; }
        giveUp(`the conversion stopped: ${why || (res ? res.status : "no answer")}`);
        return;
      }
      let piece = await res.arrayBuffer();
      // each piece as the window's player needs it (pieces.js)
      if (k === 0) tracks = tracksOf(piece);
      else {
        if (/avc[13]/.test(r.mime)) openGroups ||= hasLeading(piece, tracks);
        times ??= timesOf(piece, tracks, offset);
        const edge = !waiting && !here(video.currentTime) && edgeAt(piece, tracks, video.currentTime - offset);
        piece = ready(piece, tracks, times, k === 1);
        if (!piece) { giveUp("a piece of it does not read as one"); return; }
        if (waiting) { piece = joined(waiting, piece); waiting = null; }
        // the picture waited for comes with the next piece: together, then
        if (edge) { waiting = piece; k++; continue; }
      }
      mark(`got ${k} (${Math.round(piece.byteLength / 1e3)} kB)`, k);
      if (stopped || g !== gen) return;
      // a piece of a stream that has since begun again elsewhere is never appended
      await idle();
      if (stopped || g !== gen) return;
      try { if (times && sb.timestampOffset !== times.offset) sb.timestampOffset = times.offset; sb.appendBuffer(piece); } catch (e) { trace("append threw", mine, k, e); giveUp(String(e)); return; }
      await idle();
      if (k < 3) trace("appended", mine, k, ranges(sb.buffered), `r${video.readyState}${video.seeking ? "s" : ""}@${video.currentTime.toFixed(1)}`);
      mark(`appended ${k}`, k);
      k++;
      // far enough ahead: wait for the player to catch up
      while (!stopped && g === gen && sb.buffered.length && sb.buffered.end(sb.buffered.length - 1) - video.currentTime > 30) await new Promise((ok) => setTimeout(ok, 500));
    }
  };
  const here = (t) => { for (let i = 0; i < (sb?.buffered.length ?? 0); i++) if (sb.buffered.start(i) <= t + NEAR && t < sb.buffered.end(i)) return true; return false; };
  const seeking = () => {
    const t = video.currentTime;
    // a stream sends from where it began on: a seek just before that start
    // is not its own, and begins one there
    const why = !sb ? "no buffer" : here(t) ? "here" : starting !== null && t >= starting - 0.01 && t - starting < 1 ? "starting" : "";
    trace("seeking", t.toFixed(1), why || "begin", ranges(sb?.buffered));
    if (why) return;
    begin(t);
  };
  video.addEventListener("seeking", seeking);
  // the bar in the film's own time: its length as read at import
  // the film's own times: the picture is at `from` (a resume), not at 0
  const open = () => { const len = v.ms ? v.ms / 1000 : v.place?.of; if (len) source.duration = len; begin(from); if (from) video.currentTime = from; };
  if (source.readyState === "open") open(); else source.addEventListener("sourceopen", open, { once: true });
  const stop = () => { stopped = true; video.removeEventListener("seeking", seeking); video.removeEventListener("error", failed); dropPrepared(); if (session) ask({ do: "convertStop", session }).catch(() => {}); }; // an ended session has nothing to stop
  // Before a jump to where what the window holds ends, and before each of a
  // film with open groups of pictures: what the window holds is let go, so the
  // jump begins a stream of its own (video.js, fresh)
  stop.fresh = async (t) => {
    if (!sb || stopped || !(openGroups || endsBy(sb.buffered, t))) return;
    const g = ++gen;
    starting = playingFrom = null;
    await idle();
    if (stopped || g !== gen || source.readyState === "closed") return;
    if (sb.buffered.length) { sb.remove(0, Infinity); await idle(); }
  };
  stop.prepare = prepare;
  stop.unprepare = dropPrepared;
  return stop;
}

// `after`: the player is closed (not begun again), and the library and the
// title behind it show where it stopped
function stopPlaying(after = true) {
  if (!playing) return;
  const p = playing;
  playing = null;
  const saved = p.save(true);
  p.done();
  p.stop?.();
  release(p.video);
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  p.overlay.remove();
  if (after) Promise.resolve(saved).finally(() => afterPlaying());
}
// The library and the title open in the ribbon drawn again from this
// device's copy, which holds where the person stopped (Continue watching,
// progress bars, "Resume at")
function behind() {
  return ask({ do: "open" }).then((l) => {
    lib = l;
    const page = document.querySelector(".mv-page");
    if (page?.__l && page.isConnected) show(page, l);
    if (ribbon && opened) openTitle(opened.id, opened.at, true);
  }, () => {});
}
const afterPlaying = behind;

function stillOf(t, video) {
  if (!video.videoWidth) return;
  const w = Math.min(780, video.videoWidth);
  const c = el("canvas", { width: w, height: Math.round(w * video.videoHeight / video.videoWidth) });
  c.getContext("2d").drawImage(video, 0, 0, c.width, c.height);
  c.toBlob((b) => b?.arrayBuffer().then((ab) => ask({ do: "still", id: t.id, jpeg: Array.from(new Uint8Array(ab)) })).catch(() => {}), "image/jpeg", 0.82);
}

// ---- Add to Movies (movies.md, Import): a popup over the library. What
// to add is dropped on the window or picked in the system's dialog, named
// here, then goes up behind it: closing it never stops an upload, whose
// progress stays on the title's cover in the library

let pop = null;
const kindWord = (plan) => {
  const n = plan.length, shows = plan.filter((t) => t.kind === "show").length;
  if (!n) return "Add";
  if (!shows) return `Add ${n} film${n === 1 ? "" : "s"}`;
  if (shows === n) return `Add ${n} show${n === 1 ? "" : "s"}`;
  return `Add ${n} titles`;
};
function closeImport() { pop?.close(); }
let onDrop = () => {};
function openImport() {
  closeRibbon();
  closeImport();
  const rows = new Map();
  let state = null;
  const list = el("ul", { className: "mv-import" });
  const addBtn = button("Add", "primary", null, { disabled: true });
  const count = () => kindWord((state?.plan ?? []).filter((t) => rows.get(t.at)?.keep.checked));
  const show = (s) => {
    state = s;
    rows.clear();
    list.replaceChildren(...s.plan.map((t) => {
      const name = el("input", { type: "text", value: t.name, ariaLabel: "Name" });
      const year = el("input", { type: "number", value: t.year ?? "", ariaLabel: "Year", className: "year", min: "1880", max: "2100" });
      const keep = el("input", { type: "checkbox", checked: true, ariaLabel: `Add ${t.name}`, onchange: () => { addBtn.label = count(); addBtn.disabled = s.running || addBtn.label === "Add"; } });
      rows.set(t.at, { name, year, keep });
      const bytes = t.files.reduce((n, f) => n + (f.size ?? 0), 0);
      const what = t.kind === "show"
        ? `Show · ${[...new Set(t.files.map((f) => f.season))].map((n) => `Season ${n}`).join(", ")} · ${t.files.length} episode${t.files.length === 1 ? "" : "s"}`
        : "Film";
      const file = t.files.length === 1 ? t.files[0].name : `${t.files.length} files`;
      const pic = el("span", { className: "mv-pic mini" });
      pic.style.setProperty("--h", hue(t.name));
      return el("li", {}, keep, pic,
        el("span", { className: "w" }, el("span", { className: "fields" }, name, year),
          el("span", { className: "file", text: [file, bytes ? size(bytes) : null, what].filter(Boolean).join(" · "), title: t.files.map((f) => f.name).join(", ") })));
    }));
    list.hidden = !s.plan.length;
    addBtn.label = count();
    addBtn.disabled = !s.plan.length || s.running;
  };
  const pick = (folder) => ask({ do: "importPick", show: folder }).then(show, fail);
  const drop = el("div", { className: "mv-drop" },
    icon("upload", 22),
    el("span", { className: "grow", text: "Drop films or a show folder" }),
    button("Choose files", "secondary", () => pick(false)),
    button("Choose a show folder", "secondary", () => pick(true)));
  // the system's drop: the device keeps the paths, the page is told it came (lib.rs)
  onDrop = (e) => {
    if (e.detail === "dropped") { drop.classList.remove("over"); ask({ do: "importDropped" }).then(show, fail); }
    else drop.classList.toggle("over", e.detail === true);
  };
  window.addEventListener("commonty-drop", onDrop);
  addBtn.onclick = () => {
    const titles = state.plan.map((t) => { const r = rows.get(t.at); return { at: t.at, name: r.name.value, year: Number(r.year.value) || null, skip: !r.keep.checked }; });
    addBtn.disabled = true;
    ask({ do: "importRun", titles }).then(() => { closeImport(); followAdding(); }, (e) => { addBtn.disabled = false; fail(e); });
  };
  const drops = onDrop;
  const mine = pop = popup({ title: "Add to Movies", className: "mv-pop", body: [drop, list],
    foot: [el("span", { className: "grow", text: "Uploads keep going if you close this" }), button("Cancel", "secondary", closeImport), addBtn],
    onclose: () => { window.removeEventListener("commonty-drop", drops); if (pop === mine) pop = null; under(false); } });
  under(true);
  list.hidden = true;
  ask({ do: "importState" }).then((s) => { if (pop === mine && !s.running && s.plan?.length) show(s); }, () => {});
}

// What is going up, on its title's cover in the library until it is in
let adding = [];
let following = false;
async function followAdding() {
  if (following) return;
  following = true;
  try {
    for (;;) {
      const s = await ask({ do: "importState" }).catch(() => null);
      if (!s) break;
      adding = s.running ? (s.adding ?? []).filter((a) => a.done < a.of || !a.of) : [];
      const page = document.querySelector(".mv-page");
      if (page) drawAdding(page);
      if (!s.running) {
        if (s.errors?.length) fail(s.errors.join("\n"));
        else if (s.done) toast("Added to Movies");
        if (page?.isConnected) load(page, spaceId());
        break;
      }
      await new Promise((ok) => setTimeout(ok, 500));
    }
  } finally { following = false; }
}
function addingCard(a) {
  const pic = picture({ name: a.name }, "poster");
  pic.append(bar(a.of ? a.done / a.of : 0));
  const b = el("div", { className: "mv-card adding", dataset: { name: a.name } }, pic,
    el("span", { className: "t", text: a.name }), el("span", { className: "s", text: `Adding · ${Math.floor((a.of ? a.done / a.of : 0) * 100)}%` }));
  return b;
}
// the covers being added, at the front of the library: bars moved in
// place, the shelf drawn again only when the titles change
function drawAdding(page) {
  const main = page.querySelector(".mv-main");
  if (!main) return;
  let shelfAt = main.querySelector(".mv-shelf.adding");
  const names = adding.map((a) => a.name).join("\n");
  if (!adding.length) { shelfAt?.remove(); return; }
  if (shelfAt?.dataset.names === names) {
    for (const a of adding) {
      const c = shelfAt.querySelector(`.mv-card.adding[data-name="${CSS.escape(a.name)}"]`);
      if (!c) continue;
      const f = a.of ? a.done / a.of : 0;
      c.querySelector(".mv-progress i").style.width = `${Math.round(f * 100)}%`;
      c.querySelector(".s").textContent = `Adding · ${Math.floor(f * 100)}%`;
    }
    return;
  }
  const fresh = shelf("Adding", adding.map(addingCard), "posters");
  fresh.classList.add("adding");
  fresh.dataset.names = names;
  if (shelfAt) shelfAt.replaceWith(fresh);
  else main.querySelector(".mv-head")?.after(fresh);
}

export const screens = { movies };
