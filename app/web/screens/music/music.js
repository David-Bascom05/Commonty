// Music (docs/design/music.md, The screens): the dark layout David approved
// (2026-12-20, "Music: Spotify-like"): a sidebar of two panels (Home and
// Radio; Your library with its saved albums, playlists and artists), the
// main panel (Home with its tiles and shelves, an album, a playlist or an
// artist under a gradient header) and the bar at the foot. The library's
// first screen is drawn from this device in one call; the player is the
// app's (Rust), this page only asks it and shows what it says.
"use strict";

import { carry } from "../../monty/corner.js";
import { el, icon } from "../../kit/dom.js";
import { copyText, failure, says } from "../../kit/failure.js";
import { invoke, go, fail, toast } from "../../app.js";
import { currentSpace } from "../../space.js";
import { suggestions } from "./search.js";
import { playlists } from "./playlists.js";
import { hub } from "./hub.js";
import { confirmPopup } from "../../kit/popup.js";
import * as device from "../../here.js";

const scheme = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
// the library of the space the header shows: the person's own, or their family's
const spaceId = () => currentSpace()?.id ?? null;
const may = () => lib?.space?.write !== false;
const ask = (action) => {
  const r = invoke("music", { action: { space: spaceId(), ...action } });
  // how many answers had come when the first screen was drawn (the walk: only the library's own)
  r.then(() => { window.__music.answered++; }, () => {}); // timed only: the caller has the error
  return r;
};

// the last answer, drawn at once on the next visit; the session's token
let lib = null;
let libSpace = null;
let base = null;
export function forgetSession() {
  itemFiles = null; warmed.clear(); nextAsked = ""; haveCovers.clear(); waitingCovers.clear(); fetching.clear(); fetchingCovers = 0; barShape = ""; barBits = null; around.forget(); open = false; starting = 0;
  lib = null; base = null; status = null; panel = null; view = { kind: "home" }; query = ""; podcasts = []; servers = []; lookups = null;
  shelves = null; queued = {}; settled = null; search.names = []; search.items = []; search.sources = null; sugs.close();
  stopPolling();
}
// a cover of the library by its name; a catalogue's comes with its own path ("mr/…")
const art = (name) => (name && base ? `${base}${name.includes("/") ? name : `mu/${name}`}` : null);
// what timing the walk reads
window.__music = { first: -1, play: -1, answered: 0, before: -1 };

const nothing = () => ({ songs: [], albums: [], artists: [], playlists: [], free: [], folders: [], saved: [], loose: [], trash: 0, import: { running: false, failed: [] }, player: null, space: { shared: Boolean(spaceId()), ready: true, write: !spaceId(), empties: !spaceId() } });
const whole = (l) => ({ ...nothing(), ...l });

const clock = (ms) => {
  const s = Math.max(0, Math.floor((ms || 0) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
const minutes = (ms) => {
  const m = Math.round((ms || 0) / 60000);
  return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;
};
// a button that is a picture alone
const round = (label, name, onclick, className = "", disabled = false) => el("c-iconbutton", { label, icon: name, size: "small", className, disabled, onclick });
// The children of `box` made what `parts` say: { name, of, draw, again }. One drawn from the same
// `of` as before stays the element it is, with its picture, its place and the focus in it; `again`
// puts right what is inside it. Only what is new is made, and only what is gone is put away
function fill(box, parts) {
  const was = new Map([...box.children].map((c) => [c.__name, c]));
  const now = parts.filter(Boolean).map((p) => {
    const of = JSON.stringify(p.of ?? null);
    const kept = was.get(p.name);
    if (kept?.__of === of) { p.again?.(kept); return kept; }
    const n = p.draw();
    n.__name = p.name;
    n.__of = of;
    p.again?.(n);
    return n;
  });
  const stay = new Set(now);
  for (const c of [...box.children]) if (!stay.has(c)) c.remove();
  now.forEach((n, i) => { if (box.children[i] !== n) box.insertBefore(n, box.children[i] ?? null); });
  return box;
}
const plural = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;

// An item without a picture of its own: a gradient of its own colour,
// the same each visit
function hue(text) {
  let h = 0;
  for (const c of text) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return [212, 350, 160, 32, 262, 196, 312, 96][h % 8];
}
function initials(text) {
  return text.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => [...w][0]).join("").toUpperCase();
}
function cover(name, art_, shape = "") {
  const box = el("span", { className: `mu-art ${shape}`, ariaHidden: "true" });
  // of several: four of them as one picture
  if (Array.isArray(art_)) {
    if (art_.length > 3) { box.classList.add("four"); box.append(...art_.slice(0, 4).map((a) => cover(a.name, a.art))); return box; }
    art_ = art_[0]?.art;
  }
  box.style.setProperty("--h", hue(name || ""));
  const url = art(art_);
  const drawn = () => el("b", { text: initials(name || "") });
  // an item of the Internet Archive ("ia-…"), a podcast ("pc:…") and another server's album ("sv:…") have
  // their own picture, fetched behind the page and put in when it is here
  const far = url && /^(ia-|pc:|sv:)/.test(art_);
  if (far && !haveCovers.has(art_)) {
    box.append(drawn());
    wantCover(art_, box);
  // the app let it go since: asked for again the next time
  } else if (far) { box.append(el("img", { src: art(haveCovers.get(art_)), alt: "", decoding: "async", onerror: (e) => { haveCovers.delete(art_); e.target.replaceWith(drawn()); } }));
  // one that has no picture after all is drawn like the others without
  } else if (url) box.append(el("img", { src: url, alt: "", loading: "lazy", decoding: "async", onerror: (e) => e.target.replaceWith(drawn()) }));
  else box.append(drawn());
  return box;
}
const haveCovers = new Map(); // by what is asked for, the name it is shown under
const waitingCovers = new Map();
const noCover = new Map(); // when one was asked for in vain: not again for ten minutes
let fetchingCovers = 0;
function wantCover(name, box) {
  if (Date.now() - (noCover.get(name) ?? 0) < 600000) return;
  if (waitingCovers.has(name)) { waitingCovers.get(name).push(box); return; }
  waitingCovers.set(name, [box]);
  pumpCovers();
}
const images = new Map(); // a podcast's picture's address, when its feed was read just now
function farCover(name) {
  if (name.startsWith("pc:")) return ask({ do: "podcastCover", url: name.slice(3), image: images.get(name) });
  if (name.startsWith("sv:")) { const [id, of] = name.slice(3).split("\n"); return ask({ do: "serverCover", id, cover: of }); }
  return ask({ do: "archiveCover", id: name.slice(3) });
}
// four at a time, each once
function pumpCovers() {
  for (const name of waitingCovers.keys()) {
    if (fetchingCovers >= 4) return;
    if (fetching.has(name)) continue;
    fetching.add(name);
    fetchingCovers++;
    farCover(name).then((r) => {
      haveCovers.set(name, r.name);
      for (const box of waitingCovers.get(name) ?? []) if (box.isConnected) box.replaceChildren(el("img", { src: art(r.name), alt: "", decoding: "async" }));
    }, () => { noCover.set(name, Date.now()); }).then(() => { // without its picture it is drawn as the others without
      waitingCovers.delete(name);
      fetching.delete(name);
      fetchingCovers--;
      pumpCovers();
    });
  }
}
const fetching = new Set();

// ---- the page

let page = null;
let view = { kind: "home" };
let chip = "albums";
let poll = null;
let status = null;
let panel = null; // "queue" | "lyrics" | null
let query = "";
let podcasts = [];
let servers = [];
// whether covers and lyrics are looked up online: null until read
let lookups = null;
let ticks = 0;
// Home's rows from the catalogues, as this device has them: { rows, played, asking }; null until read
let shelves = null;
// the names in the queue that are not the library's, by their ids there
let queued = {};

const byId = (list) => new Map(list.map((x) => [x.id, x]));
// the library's songs, and those of the catalogues that are in playlists
let every = { of: null, free: null, by: null };
let far = []; // songs a list named that neither the library nor a playlist has
const songs = () => {
  if (every.of !== lib.songs || every.free !== lib.free || every.far !== far) every = { of: lib.songs, free: lib.free, far, by: byId([...far, ...lib.songs, ...(lib.free ?? [])]) };
  return every.by;
};
// a song of a record as a playlist draws it and names it
const freeOf = (r, x) => ({ id: `${r.source}/${r.id}/${x.id}`, title: x.title, artist: x.by || r.by, album: r.title, ms: x.seconds ? x.seconds * 1000 : null, art: r.art, song: x.id, record: r });
// the picture of a list of songs: the first there is among them
let arts = { of: null, free: null, by: null };
const artOf = (l, ids) => {
  if (arts.of !== l.songs || arts.free !== l.free) arts = { of: l.songs, free: l.free, by: new Map([...l.songs, ...l.free].filter((s) => s.art).map((s) => [s.id, s.art])) };
  return arts.by.get(ids.find((id) => arts.by.has(id))) ?? null;
};
// a playlist's: of four of its records at once, or the first's
const artsOf = (l, ids) => {
  const one = artOf(l, ids), all = one ? [...new Set(ids.map((id) => arts.by.get(id)).filter(Boolean))] : [];
  return all.length > 3 ? all.slice(0, 4).map((art) => ({ name: "", art })) : one;
};

// what is said for a moment stands over the bar, not on its buttons
const phone = matchMedia("(max-width: 720px)");
function liftToasts(on) { const t = document.querySelector(".c-toasts"); if (t) t.style.bottom = !on ? "" : phone.matches ? "176px" : "100px"; }
phone.addEventListener("change", () => { if (page?.isConnected) liftToasts(true); });
function stopPolling() { if (poll) { clearInterval(poll); poll = null; } }
function startPolling() {
  stopPolling();
  poll = setInterval(() => {
    if (!page?.isConnected) return stopPolling();
    const before = presses, then = told;
    ask({ do: "status" }).then(async (s) => {
      // casting: the bar shows the speaker's place, and the next song follows the one that ended
      if (castTo && s) {
        const k = await ask({ do: "castStatus" }).catch(() => null); // said on the bar, in the next line
        if (!k) { outputError = `Lost ${castTo}: it stopped answering, so the music is back on this device.`; castTo = ""; ask({ do: "castStop" }).catch(() => {}); } else { // it has stopped by itself
          const ended = castWas === "PLAYING" && (k.state === "STOPPED" || k.state === "NO_MEDIA_PRESENT") && k.length && k.ms >= k.length - 3000;
          castWas = k.state;
          s = { ...s, playing: k.state === "PLAYING" || k.state === "TRANSITIONING", ms: k.ms ?? s.ms, length: k.length ?? s.length };
          if (ended) { castWas = ""; ask({ do: "castStart", advance: "next" }).catch(fail); }
        }
      }
      // what the player said before it had the newest press is not so any more
      if (starting || jumpTo !== null || before !== presses || controlling || then !== told) return;
      const was = status;
      status = s;
      drawBar();
      followOn(was, s);
      warmNext(s);
      // where the person has got to in a podcast episode, kept every 15 seconds
      if (s?.podcast?.feed && s.playing && ++ticks % 15 === 0) ask({ do: "podcastPlace" }).catch(() => {}); // its place is kept again in a moment
    }, () => {}); // asked again within the second; under Recent errors
  }, 1000);
}

export const music = {
  settings: "musicSettings",
  frame: "app",
  service: "Music",
  search: true,
  placeholder: "What do you want to play?",
  render(params = {}) {
    const t0 = performance.now();
    readMenu().catch(fail);
    view = params.view ?? view;
    // another space: its library, from its first page
    if (libSpace !== spaceId()) { lib = null; view = params.view ?? { kind: "home" }; }
    libSpace = spaceId();
    page = el("div", { className: "mu-page c-dark" },
      el("div", { className: "mu-body" }, el("nav", { className: "mu-side", ariaLabel: "Music" }), el("main", { className: "mu-main", tabIndex: -1, onscroll: (e) => nearRows(e.currentTarget) })),
      el("section", { className: "mu-hub", ariaLabel: "What plays", hidden: true }),
      el("footer", { className: "mu-bar", onpointerdown: holdBar }),
      el("nav", { className: "mu-tabs", ariaLabel: "Music" }));
    // a right click or a long press on a song: its menu, as the button at the end of its row has it
    page.addEventListener("contextmenu", (e) => {
      const row = e.target.closest(".mu-table tbody tr"), card = e.target.closest(".mu-card, .mu-qrow");
      const more = row?.__song?.more ?? card?.__more;
      // elsewhere nothing: the browser's own menu has nothing to do with music, but for what is typed or marked
      if (!e.target.closest("input, textarea") && (more || String(getSelection()) === "")) e.preventDefault();
      if (!more) return;
      more(row?.querySelector(".mu-more") ?? card);
    });
    page.addEventListener("scroll", readyShown, { capture: true, passive: true });
    shownLast = "";
    page.__t0 = t0;
    draw(lib ? whole(lib) : { ...nothing(), pending: true });
    load();
    waited = 0;
    late = false;
    readShelves(false);
    startPolling();
    liftToasts(true);
    return page;
  },
  leave() { stopPolling(); clearTimeout(askAgain); clearTimeout(showing); sugs.close(); open = false; liftToasts(false); },
  onSearch(text) { if (text.trim()) searchFor(text.trim()); },
  // another device changed the library (the change feed)
  changed(services) {
    if (!services.includes("music") || !page?.isConnected) return;
    readShelves(true);
    refresh();
  },
};

// Home's rows from this device; the app asks the catalogues behind it, and
// tells (`changed`) as each row comes. `kept`: only read what came
// A catalogue that did not answer (`again`: in how many seconds it may be asked) is asked again while
// Music is open, less and less often, and at once when the network is back: nobody has to come back for it
let askAgain = 0, waited = 0, late = false;
function readLate() { if (!page?.isConnected) return; late = true; readShelves(false, true); }
window.addEventListener("online", () => { waited = 0; if (shelves?.again) readLate(); });
// `same`: the visit goes on, so rows that stand do not move
function readShelves(kept, same = kept) {
  // beside the library, which the first screen waits for alone
  invoke("music", { action: { do: "catalogueHome", kept } }).then((h) => {
    // asked again: what stands stays until a row is here, without empty places in between
    shelves = late && !h.rows.length ? { ...h, asking: false } : h;
    clearTimeout(askAgain);
    if (h.again) askAgain = setTimeout(() => { waited += 1; readLate(); }, 1000 * Math.max(h.again, waited && Math.min(60, 5 * 2 ** waited)));
    if (!same) page?.querySelector(".mu-home")?.__anew();
    if (page?.isConnected && lib && view.kind === "home") drawHome();
    if (page?.isConnected && lib) drawSide(whole(lib)); // what it offers while nothing is saved
  }, () => { shelves ??= { rows: [], played: [], asking: false }; if (page?.isConnected && lib && view.kind === "home") drawHome(); });
}

function load() {
  if (volume !== 100) tellVolume().catch(() => {}); // the slider says it again; under Recent errors
  const space = spaceId();
  ask({ do: "open" }).then((l) => {
    if (space !== spaceId()) return; // the library of the space left meanwhile
    base = `${scheme}${l.token}/`;
    lib = l;
    if (!starting) status = l.player;
    // drawn even if the page is not on the document yet: an answer from this device can come first
    draw(whole(l));
    sugs.ready();
    if (l.import?.running) followImport();
    shown(behind);
  }, (e) => {
    page.querySelector(".mu-main").replaceChildren(says(el("p", { className: "mu-empty" }), `The library did not open: ${e}`));
  });
}

// `then` once the window has shown what was drawn, so nothing asked for next delays it; a window that
// shows nothing (hidden, or slow) is waited for a moment only. Not at all if the person has left since
function shown(then) {
  const mine = page;
  let late = 0;
  const go = () => { if (!late) return; clearTimeout(late); late = 0; if (page === mine && lib) then(); };
  late = setTimeout(go, 250);
  requestAnimationFrame(() => setTimeout(go));
}

// what the first screen does not wait for
function behind() {
  ask({ do: "podcasts" }).then((p) => { podcasts = p.feeds; if (page?.isConnected) drawSide(whole(lib)); }, () => {}); // the rest of the library stands; it is under Recent errors
  ask({ do: "servers" }).then((p) => { servers = p.servers; if (page?.isConnected) drawSide(whole(lib)); }, () => {}); // the same
  ask({ do: "prefs" }).then((p) => { lookups = p.lookups && p.covers === true; if (page?.isConnected && lib && view.kind === "home") drawHome(); }, () => {}); // the look-ups stay off; under Recent errors
  // lyrics and covers for what has none (when the person has look-ups on), behind the first screen
  if (!spaceId()) ask({ do: "lookup" }).then(followLookup, () => {}); // no look-up runs that can be followed
  // what other devices added, behind the first screen
  refresh();
}

// what others added, taken in. A device new to a family is given its keys by the next one that has
// them: looked for again a few times
function refresh(tries = 0) {
  const space = spaceId();
  let missed = false;
  ask({ do: "refresh" }).catch(() => { missed = true; }).then(() => reread()).then((n) => {
    lib = n;
    if (page?.isConnected) draw(whole(n));
    if (missed && space && tries < 5) setTimeout(() => { if (page?.isConnected && spaceId() === space) refresh(tries + 1); }, 5000 * 2 ** tries);
  }, () => {}); // what was drawn stays; under Recent errors
}

function draw(l) {
  try {
    drawSide(l);
    drawMain(l);
    drawBar();
    const t = page.__t0;
    // the first drawing alone: one after it can come before the window shows either
    if (t !== undefined && window.__music.before < 0 && !l.pending) window.__music.before = window.__music.answered, requestAnimationFrame(() => { window.__music.first = performance.now() - t; });
  } catch (e) {
    console.error(e);
    page.querySelector(".mu-main").replaceChildren(el("p", { className: "mu-empty", text: "Part of the library could not be shown." }));
  }
}

// ---- Import

// the menu opens under the button that asked for it, kept inside the window
// the speaker picker: this device, and the speakers found on this network when it was opened
let castTo = "";
let castWas = "";
function speakerMenu(button) {
  document.querySelector(".mu-pop")?.remove();
  const pop = el("div", { className: "mu-pop", role: "menu" }, el("button", { type: "button", role: "menuitem", text: "This device", onclick: () => { pop.remove(); ask({ do: "castStop" }).then(() => { castTo = ""; drawBar(); }, fail); } }), el("p", { className: "mu-modal-note", text: "Looking for speakers…" }));
  page.append(pop);
  const r = button.getBoundingClientRect();
  pop.style.left = `max(8px, min(${r.left}px, calc(100vw - 240px)))`;
  pop.style.top = `${Math.max(8, r.top - pop.offsetHeight - 8)}px`;
  const away = (e) => { if (!pop.contains(e.target)) { pop.remove(); document.removeEventListener("click", away, true); } };
  setTimeout(() => document.addEventListener("click", away, true));
  ask({ do: "outputs" }).then((o) => {
    // the menu closed meanwhile: nothing to draw into
    if (!pop.isConnected) return;
    pop.querySelector("p").remove();
    if (!o.found.length) pop.append(el("p", { className: "mu-modal-note", text: "No speakers found on this network." }));
    for (const s of o.found) pop.append(el("button", { type: "button", role: "menuitem", text: s.name + (s.sonos ? " (Sonos)" : ""), onclick: () => { pop.remove(); ask({ do: "castStart", id: s.id }).then(() => { castTo = s.name; drawBar(); }, fail); } }));
    pop.style.top = `${Math.max(8, r.top - pop.offsetHeight - 8)}px`;
  }, (e) => { if (pop.isConnected) says(pop.querySelector("p"), e); });
}

// the kit's menu at a button; asked for when Music is first drawn, so it is here at the first press
let kitMenu = null;
const readMenu = () => (kitMenu ? Promise.resolve(kitMenu) : import("../../kit/menu.js").then((m) => (kitMenu = m.menu)));
function menu(button, items) {
  const list = items.filter(Boolean);
  if (kitMenu) kitMenu(button, list);
  else readMenu().then((open) => { if (button.isConnected) open(button, list); }, fail);
}

// A change to the playlists: on the page at once where its outcome is known, then kept. Refused,
// the page goes back to what is kept and says why. `here(library, id)`: the library with it done.
let edits = 0;
const keeping = new Set();
function keep(going) { edits++; keeping.add(going); going.catch(() => {}).then(() => keeping.delete(going)); return going; } // the caller has the error
// The library as the app has it now. An answer from before a change made here is asked for again:
// what the person just did never goes back on the page
async function reread() {
  for (;;) {
    const at = edits, space = spaceId();
    await Promise.allSettled([...keeping]);
    const l = await ask({ do: "open" });
    if (at === edits && space === spaceId()) { base = `${scheme}${l.token}/`; return l; }
  }
}
function change(op, here) {
  const redraw = () => { if (!page?.isConnected) return; drawSide(whole(lib)); drawMain(); };
  const made = op.op === "new" || op.op === "newFolder";
  if (!made) { lib = here(whole(lib)); redraw(); }
  return keep(ask({ do: "playlist", ...op })).then((r) => { if (made) { lib = here(whole(lib), r.id); chip = "playlists"; redraw(); } // where the new one is seen
    return r; },
    (e) => { fail(e); reread().then((l) => { lib = l; redraw(); }, () => {}); return null; }); // what was refused is said; what is drawn stays
}
const lists = playlists({ library: () => whole(lib), change, menu, show: (v) => show(v), trash: toTrash, trashes: (id) => may() && Boolean(lib?.songs.some((s) => s.id === id)), keeps: (id) => !spaceId() && Boolean(lib?.songs.some((s) => s.id === id)), radio: radioOf, queueing });

// a song to Trash and back: on the page at once, then kept; the library as it then is says the rest
function trashed(action, here) {
  const redraw = () => { if (!page?.isConnected) return; drawSide(whole(lib)); drawMain(); };
  const again = () => reread().then((l) => { lib = l; redraw(); }, () => {}); // drawn as it stands until the next opening
  if (here) { lib = here(whole(lib)); redraw(); }
  return keep(ask(action)).then(() => { again(); return true; }, (e) => { fail(e); again(); return false; });
}
function toTrash(id) {
  const title = songs().get(id)?.title;
  const less = (x) => ({ ...x, tracks: x.tracks.filter((t) => t !== id) });
  const some = (x) => x.tracks.length > 0;
  trashed({ do: "remove", track: id }, (l) => ({ ...l, songs: l.songs.filter((s) => s.id !== id), albums: l.albums.map(less).filter(some), artists: l.artists.map(less).filter(some), trash: l.trash + 1 }))
    .then((done) => { if (done) toast(`${title ?? "The song"} moved to Trash`, "", () => trashed({ do: "restore", track: id })); });
}
function trashView() {
  const list = el("div", { className: "mu-gone" });
  let shown = [];
  // asked first, and only what is on the page: a song that comes to Trash meanwhile stays
  const empty = el("c-button", { label: "Empty Trash", variant: "secondary", size: "small", hidden: true, onclick: () => {
    const ids = shown;
    confirmPopup({ title: "Empty Trash?", text: `${plural(ids.length, "song")} will be deleted for good ${lib?.space?.shared ? "for everyone here" : "on all your devices"}. The space is free after 30 days.`, yes: "Empty Trash",
      onyes: async () => { await trashed({ do: "emptyTrash", tracks: ids }); read(); } });
  } });
  const body = el("div", { className: "mu-podcast" }, el("div", { className: "mu-trashtop" }, el("h1", { className: "mu-h1", text: "Trash" }), empty), list);
  const mine = view;
  const none = { name: "none", draw: () => el("p", { className: "mu-empty", text: "Trash is empty." }) };
  const read = () => ask({ do: "trash" }).then((r) => {
    if (view !== mine) return;
    shown = r.songs.map((s) => s.id);
    empty.hidden = !shown.length || lib?.space?.empties === false;
    fill(list, r.songs.length ? r.songs.map((s) => ({ name: s.id, of: [s.title, s.artist, s.art], draw: () => {
      const back = el("c-button", { label: "Put back", variant: "secondary", size: "small", hidden: !may(), onclick: () => { back.disabled = true; trashed({ do: "restore", track: s.id }).then((done) => { back.disabled = done; read(); }); } });
      return el("div", { className: "mu-gonerow" }, cover(s.title, s.art), el("span", {}, el("b", { text: s.title }), el("small", { text: s.artist || "Unknown artist" })), back);
    } })) : [none]);
  }, (e) => list.replaceChildren(says(el("p", { className: "mu-empty" }), e)));
  body.__again = () => { read(); }; // the page is drawn: what is there now
  return body;
}

function openMenu(button) {
  const run = (folders) => ask({ do: "importPick", folders }).then((s) => { lib = { ...lib, import: s }; if (s.running) followImport(); else drawMain(); }, fail);
  menu(button, [
    may() && { label: "Add songs…", onpick: () => run(false) },
    may() && { label: "Add a folder…", onpick: () => run(true) },
    { label: "Import a playlist…", onpick: playlistImport },
    { label: "Follow a podcast…", onpick: podcastFollow },
    { label: "Add a server…", onpick: serverAdd },
    { label: "Internet Archive…", onpick: () => show({ kind: "archive" }) }]);
}

// the look-ups run behind the screen; what they found is drawn when they end
let looking = false;
function followLookup(s) {
  if (looking || !s?.running) return;
  looking = true;
  let covers = 0;
  const anew = () => reread().then((l) => { lib = l; if (page?.isConnected) draw(whole(l)); });
  const step = () => ask({ do: "lookupState" }).then((n) => {
    // each cover as it comes
    if (n.running) { if (n.covers > covers) { covers = n.covers; anew().catch(() => {}); } return setTimeout(step, 3000); } // drawn with the next one, or at the end
    looking = false;
    if (n.lyrics || n.covers) return anew();
  }).catch(() => { looking = false; }); // what it found is drawn at the next opening
  setTimeout(step, 3000);
}

let following = false;
function followImport() {
  if (following) return;
  following = true;
  const step = () => ask({ do: "importState" }).then((s) => {
    lib = { ...lib, import: s };
    if (page?.isConnected) drawNote();
    if (s.running) return setTimeout(step, 700);
    following = false;
    ask({ do: "lookup" }).then(followLookup, () => {}); // no look-up runs that can be followed
    return reread().then((l) => { lib = l; if (page?.isConnected) draw(whole(l)); });
  }).catch((e) => { following = false; fail(e); });
  step();
}

function drawNote() {
  const s = lib.import;
  const note = page.querySelector(".mu-note");
  if (!note) return;
  if (s.running) note.textContent = s.noRoom ? "This device’s disk is nearly full, so adding waits for your boxes" : `Adding ${s.done + 1} of ${s.total}…`;
  else if (s.failed?.length || s.there) note.textContent = [`${plural(s.added, "song")} added`, s.there ? `${s.there} here already` : null,
    s.failed?.length ? `${s.failed.length} not taken: ${s.failed.slice(0, 3).map((f) => `${f.file} (${f.why})`).join(", ")}${s.failed.length > 3 ? "…" : ""}` : null].filter(Boolean).join("; ");
  else note.textContent = "";
}

// what the family's library will not take, or has no room for: said until it is seen
const LATE = { add: "adding", edit: "what you changed in", trash: "moving to Trash", restore: "putting back", empty: "deleting for good" };
function drawLate() {
  const at = page.querySelector(".mu-late");
  if (!at) return;
  const { refused = [], full } = lib?.notSent ?? {};
  const lines = refused.map((r) => `${LATE[r.what] ?? LATE.edit} “${r.song || "a song"}”`);
  const seen = () => ask({ do: "notSentSeen" }).then(() => { lib = { ...lib, notSent: null }; if (page?.isConnected) drawLate(); }, fail);
  fill(at, !lines.length && !full ? [] : [{ name: "late", of: [lines, full], draw: () => el("div", { className: "mu-ask line", role: "status" },
    el("p", {}, el("b", { text: lines.length ? "You can no longer change the shared music." : "The family’s boxes are full." }), " ",
      el("small", { text: lines.length ? `Not done: ${lines.slice(0, 5).join(", ")}${lines.length > 5 ? ` and ${lines.length - 5} more` : ""}.` : "Your changes are on this device, and go to the others once there is room." })),
    lines.length ? el("c-button", { size: "small", variant: "secondary", label: "Copy", onclick: () => copyText(lines.join("\n")) }) : null,
    el("c-button", { size: "small", variant: "secondary", label: "OK", onclick: seen })) }]);
}

// ---- the sidebar

function savedItems(l) {
  const saved = {
    albums: l.albums.map((a) => ({ key: `a:${a.id}`, name: a.title, sub: `Album · ${a.artist || "Unknown artist"}`, art: a.art, to: { kind: "album", id: a.id } })).concat(l.saved.map((r) => ({ key: `s:${r.source}/${r.id}`, name: r.title, sub: `Album · ${r.by || "Unknown artist"}`, art: r.art, to: { kind: "record", source: r.source, id: r.id, found: r } }))),
    playlists: l.playlists.map((p) => ({ key: `p:${p.id}`, name: p.name, sub: `Playlist · ${plural(p.tracks.length, "song")}`, art: artsOf(l, p.tracks), to: { kind: "playlist", id: p.id } })),
    artists: l.artists.map((a) => ({ key: `r:${a.id}`, name: a.name, sub: "Artist", art: artOf(l, a.tracks), round: true, to: { kind: "artist", id: a.id } })),
    servers: servers.map((v) => ({ key: `v:${v.id}`, name: v.name, sub: v.http ? "Server · not encrypted" : "Server", to: { kind: "server", id: v.id } })),
    podcasts: podcasts.map((p) => ({ key: `c:${p.feed}`, name: p.title || p.feed, sub: "Podcast", art: `pc:${p.feed}`, to: { kind: "podcast", id: p.feed } })),
  };
  return saved[chip] ?? [];
}

// the folders the person opened or closed, on this device while the app runs
const shut = new Set();
// playlists as they stand in the sidebar: each folder with its own under it, then those in none
function inFolders(l) {
  const own = [...l.playlists].sort(lists.byName);
  const items = new Map(savedItems(l).map((i) => [i.to.id, i]));
  const of = (p, inside) => sideItem({ ...items.get(p.id), inside });
  return [...[...l.folders].sort(lists.byName).flatMap((f) => {
    const open = !shut.has(f.id);
    return [{ name: `f:${f.id}`, of: f.name, draw: () => el("div", { className: "mu-folder" },
      el("button", { type: "button", className: "mu-item", onclick: () => { if (!shut.delete(f.id)) shut.add(f.id); drawSide(whole(lib)); } },
        icon("folder"), el("b", { text: f.name })),
      round(`More for ${f.name}`, "more", (e) => lists.ofFolder(e.currentTarget, f))), again: (n) => { n.firstChild.ariaExpanded = String(open); } },
    ...(open ? own.filter((p) => p.folder === f.id).map((p) => of(p, true)) : [])];
  }), ...own.filter((p) => !p.folder).map((p) => of(p, false))];
}
const sideItem = (i) => ({ name: i.key, of: [i.name, i.sub, i.art], draw: () => el("button", { type: "button", className: "mu-item", onclick: () => show(i.to) },
  cover(i.name, i.art, i.round ? "round" : ""), el("span", {}, el("b", { text: i.name }), el("small", { text: i.sub }))),
again: (n) => { n.classList.toggle("in", Boolean(i.inside)); n.classList.toggle("on", view.kind === i.to.kind && view.id === i.to.id); } });

// nothing saved of a kind yet: what there is to press instead
const popular = () => shelves?.rows?.[0];
const makersOf = (items) => [...new Map(items.filter((r) => r.by).reverse().map((r) => [r.by, r])).values()].reverse();
function toBegin() {
  const start = (key, name, icon_, go) => ({ name: `start:${key}`, of: name, draw: () => el("button", { type: "button", className: "mu-item mu-begin", onclick: go }, el("i", {}, icon(icon_)), el("b", { text: name })) });
  const own = { playlists: () => [start("list", "New playlist", "plus", lists.fresh), start("import", "Import a playlist", "upload", playlistImport)],
    podcasts: () => [start("podcast", "Follow a podcast", "plus", podcastFollow)], servers: () => [start("server", "Add a server", "plus", serverAdd)] }[chip];
  if (own) return own();
  const row = popular(), items = (chip === "artists" ? makersOf(row?.items ?? []) : row?.items ?? []).slice(0, 12);
  if (!items.length) return may() ? [start("songs", "Add songs", "plus", (e) => openMenu(e.currentTarget))] : [];
  return [{ name: "head", of: row.title, draw: () => el("p", { className: "mu-empty small", text: row.title }) },
    ...items.map((r) => sideItem(chip === "artists" ? { key: `m:${r.source}/${r.by}`, name: r.by, sub: "Artist", art: r.art, round: true, to: { kind: "maker", source: r.source, name: r.by, id: r.by } }
      : { key: `s:${r.source}/${r.id}`, name: r.title, sub: `Album · ${r.by || "Unknown artist"}`, art: r.art, to: { kind: "record", source: r.source, id: r.id, found: r } }))];
}

// "Your library", in the sidebar and on a phone as a page
function libraryPanel() {
  const chips = ["playlists", "albums", "artists", "podcasts", "servers"].map((c) => el("button", { type: "button", className: "mu-chip", dataset: { chip: c }, text: c[0].toUpperCase() + c.slice(1), onclick: () => { chip = c; drawSide(lib ? whole(lib) : nothing()); } }));
  const items = el("div", { className: "mu-items" });
  const box = el("div", { className: "mu-panel mu-lib" },
    el("div", { className: "mu-libhead" }, el("span", { text: "Your library" }),
      round("New playlist or folder", "plus", (e) => lists.plus(e.currentTarget), "mu-plus")),
    el("div", { className: "mu-chips" }, ...chips), items,
    el("button", { type: "button", className: "mu-add", onclick: (e) => openMenu(e.currentTarget) }, icon("upload"), "Add music"),
    el("button", { type: "button", className: "mu-add mu-trash", onclick: () => show({ kind: "trash" }) }, icon("trash"), "Trash")); // a line of the sidebar, as the one above it
  let shown = null;
  box.__again = (l) => {
    box.querySelector(".mu-trash").hidden = !l.trash && view.kind !== "trash";
    for (const c of chips) { const on = c.dataset.chip === chip; c.classList.toggle("on", on); c.ariaPressed = String(on); }
    const list = chip === "playlists" ? inFolders(l) : savedItems(l).map(sideItem);
    fill(items, list.length ? list : toBegin());
    if (shown !== chip) items.scrollTop = 0;
    shown = chip;
  };
  return box;
}

function drawSide(l) {
  const side = page.querySelector(".mu-side");
  const tabs = page.querySelector(".mu-tabs");
  if (!side.firstChild) {
    side.append(el("div", { className: "mu-panel" }, el("button", { type: "button", className: "mu-nav", onclick: () => show({ kind: "home" }) }, icon("all"), el("span", { text: "Home" }))), libraryPanel());
    // on a phone the sidebar is a page of its own, and tabs at the foot go between them
    const tab = (name, text, onclick) => el("button", { type: "button", onclick }, icon(name, 20), el("span", { text }));
    tabs.append(tab("all", "Home", () => show({ kind: "home" })), tab("search", "Search", () => document.querySelector("c-header .search-open")?.click()),
      tab("music", "Library", () => show({ kind: "library" })));
  }
  side.querySelector(".mu-nav").classList.toggle("on", view.kind === "home");
  [view.kind === "home", view.kind === "search", !["home", "search"].includes(view.kind)].forEach((on, i) => { tabs.children[i].classList.toggle("on", on); tabs.children[i].ariaCurrent = on ? "page" : null; });
  for (const own of page.querySelectorAll(".mu-lib")) own.__again(l);
}

function show(v) {
  view = v;
  panel = null;
  open = false;
  if (v.kind !== "search") {
    query = "";
    const f = document.querySelector("c-header")?.searchField;
    if (f) f.value = "";
  }
  if (lib) { drawSide(whole(lib)); drawMain(); }
  drawBar();
}

// ---- the main panel

// A press shows at once (the song is in the bar, playing), then the app is asked; a press the app
// refuses puts the bar back and says why. The poll waits while one is being served, and of two
// presses the newest is the one that stands.
let starting = 0;
// the newest press's answer, and how many controls pressed since wait for it
let begun = Promise.resolve(), waiting = 0;
let newest = 0;
let settled = null;
// `from`: what it plays from, { name, to }, or nothing
function press(shown, action, from = null) {
  const mine = ++newest;
  noJump();
  if (!starting) settled = status;
  status = { ...(status ?? {}), playing: true, ms: 0, error: null, from, ...shown };
  outputError = "";
  starting++;
  drawBar();
  // a pause pressed meanwhile keeps its sign: it is sent once this has begun
  return begun = ask(from ? { ...action, from } : action).then((s) => { settled = s; if (mine === newest) status = waiting ? { ...s, playing: status.playing } : s; return mine === newest; },
    (e) => { if (mine === newest) { status = settled; outputError = e; } return false; })
    .then((stands) => { starting--; drawBar(); return stands; });
}
const ALL = { name: "Songs", to: { kind: "songs" } };

// ---- the queue, changed by hand

// what a menu offers for songs (`{ tracks }`) or a whole record (`{ source, id }`)
function queueing(what, name) { return [{ label: "Play next", onpick: () => enqueue(what, true, name) }, { label: "Add to queue", onpick: () => enqueue(what, false, name) }]; }
// after the song that plays, or after the last. A press still starting is waited for: they go into its queue
async function enqueue(what, next, name) {
  while (starting) await begun;
  if (!status?.queue?.length) return what.tracks ? play(what.tracks, 0) : startStream({ title: name, show: "", feed: "", episode: "", key: "", art: null }, { do: "cataloguePlay", source: what.source, id: what.id });
  const mine = ++presses;
  return ask({ do: "enqueue", ...what, next }).then((s) => {
    if (mine === presses) { status = jumpTo === null ? s : { ...s, ms: jumpTo }; drawBar(); }
    toast(next ? `${name ?? "The song"} plays next` : "Added to the queue");
  }, fail);
}
// the order the person made shows at once; `order` is by places, as the panel has them
function reorder(op, at, to) {
  const order = [...status.order], [i] = order.splice(at, 1), track = status.queue[i];
  let now = status.at;
  if (op === "move") { order.splice(to, 0, i); now = order.indexOf(status.order[now]); } else if (at < now) now--;
  // the song that plays gives way to the next: the app says which
  if (op === "move" || at !== status.at) status = { ...status, order, at: now };
  drawBar();
  return control(op, { at, to, track });
}
const takeOut = (at) => reorder("take", at);
const moveTo = (at, to) => { if (to !== at && to >= 0 && to < status.order.length) reorder("move", at, to); };
function play(ids, start, from) {
  const t0 = performance.now();
  const s = songs().get(ids[start]);
  const podcast = s?.record ? { title: s.title, show: s.artist, feed: "", episode: "", key: "", art: s.art, record: { source: s.record.source, id: s.record.id, song: s.song, title: s.record.title, by: s.record.by } } : null;
  press({ track: ids[start], podcast, length: s?.ms ?? null, queue: ids, order: ids.map((_, i) => i), at: start }, { do: "play", tracks: ids, start }, from)
    .then((stands) => { if (stands && window.__music.play < 0) window.__music.play = performance.now() - t0; });
}
// the same for what streams: an episode, a file of the Archive, a song of another server or of a record
function startStream(info, action, from) {
  return press({ track: "pending", podcast: info, length: info.seconds ? info.seconds * 1000 : null, queue: [], order: [], at: 0 }, action, from);
}

// a press about to come: what it would play is asked for ahead, so that it sounds at once
function ahead(f) {
  let timer = 0;
  return { onpointerenter: () => { timer = setTimeout(f, 120); }, onpointerleave: () => clearTimeout(timer), onpointerdown: f };
}
// Whether a press on what plays goes on with it or pauses it. A queue that has played to its end stands
// at its last song's start: what is pressed then begins anew
const goesOn = (is) => Boolean(is?.()) && (starting > 0 || status.playing || status.ms > 0 || status.at < (status.order?.length ?? 0) - 1);
// the large play button of a page: on what plays (`is`) it is a pause button while it sounds
function bigPlay(is, onplay, disabled = false) {
  const b = el("button", { type: "button", className: "mu-play", ariaLabel: "Play", disabled, onclick: () => (goesOn(is) ? toggle() : onplay()) }, icon("play"), icon("pause"));
  b.__mark = () => {
    const sounding = Boolean(status?.playing && is());
    b.classList.toggle("playing", sounding);
    const label = sounding ? "Pause" : "Play";
    if (b.ariaLabel !== label) b.ariaLabel = label;
  };
  return b;
}
// `item.is`: whether what plays is this. Its button is then a pause button while it sounds, and goes
// on with it when it does not; a card whose press plays it does the same
function tile(item, onclick, round, onplay, soon) {
  const inside = [cover(item.name, item.art, round ? "round" : ""), el("b", { text: item.name }), el("small", { text: item.sub })];
  if (!onplay) return el("button", { type: "button", className: "mu-card", onclick }, ...inside);
  const press = () => (goesOn(item.is) ? toggle() : onplay());
  const n = el("div", { className: "mu-card plays", ...(soon ? ahead(soon) : {}) }, el("button", { type: "button", className: "mu-open", onclick: onclick === onplay ? press : onclick }, ...inside),
    el("button", { type: "button", className: "mu-go", dataset: { label: item.name }, ariaLabel: `Play ${item.name}`, onclick: press, onfocus: soon ?? null }, icon("play"), icon("pause")));
  n.__is = item.is;
  n.__soon = soon;
  return n;
}

// a card of a row, as `fill` takes it; `more`: what else its buttons go by
const card = (key, item, onclick, round, onplay, more, soon) => ({ name: key, of: [item.name, item.sub, item.art, more], draw: () => tile(item, onclick, round, onplay, soon) });
// whether what plays is one of these songs, or of this record
const among = (ids) => () => ids.includes(nowId());
// whether what plays is of this list: a song of it, unless it was started from another list that has it too
const ofList = (ids, to) => () => { const f = status?.from?.to; return ids.includes(nowId()) && (!f || f.kind === to.kind && f.id === to.id); };
const ofRecord = (r) => () => { const p = status?.podcast?.record; return p?.source === r.source && p.id === r.id; };
// a card that is a list of the person's own: it opens at a press, and plays from its button
const listCard = (key, item, ids, to, round) => ({ ...card(key, { ...item, is: ofList(ids, to) }, () => show(to), round, ids.length ? () => play(ids, 0, { name: item.name, to }) : null, ids),
  again: (n) => { n.__more = ids.length ? (b) => menu(b, queueing({ tracks: ids }, item.name)) : null; } });

function shelf(title, cards, more) {
  if (!cards.length) return null;
  const row = fill(el("div", { className: "mu-cards" }), cards);
  const by = (way) => () => row.scrollBy({ left: way * row.clientWidth * 0.8, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  return el("section", { className: "mu-shelf" },
    el("div", { className: "mu-shelfhead" }, el("h2", { text: title }), more ? el("button", { type: "button", className: "mu-link", text: "Show all", onclick: more }) : null,
      cards.length > 4 ? el("span", { className: "mu-ways" }, round(`${title}: back`, "back", by(-1)),
        round(`${title}: more`, "back", by(1), "on")) : null),
    row);
}

// a row as a part of a page: its cards change in place, scrolled where the person left them
const shelfPart = (title, cards, more, name = title) => cards.length > 0 && { name: `shelf:${name}`, of: [title, Boolean(more), cards.length > 4],
  draw: () => shelf(title, cards, more), again: (n) => fill(n.querySelector(".mu-cards"), cards) };

const albumItem = (a) => ({ id: a.id, name: a.title, sub: [a.year, a.artist].filter(Boolean).join(" · ") || "Album", art: a.art });

// The page of `view`. One that stands already is only put right by what the library is now
// (`body.__again`); `fresh` makes it anew
function drawMain(l = lib ? whole(lib) : nothing(), fresh = false) {
  const main = page.querySelector(".mu-main");
  if (fresh || main.__view !== view || !main.__body?.isConnected) {
    main.__view = view;
    main.__body = ({ home: homeView, record: recordView, row: rowView, maker: makerView, archive: archiveView, archiveitem: archiveItemView, podcast: podcastView, episode: episodeView, server: serverView, serveralbum: serverAlbumView, album: albumView, playlist: playlistView, artist: artistView, songs: songsView, search: searchView, library: libraryView, trash: trashView, listening: listeningView }[view.kind] ?? homeView)(l);
    main.replaceChildren(el("p", { className: "mu-note", role: "status" }), el("div", { className: "mu-late" }), main.__body);
    main.scrollTop = 0;
  }
  if (!dragging) main.__body.__again?.(l); // a row in the hand: drawn when it is let go
  if (lib?.import) drawNote();
  drawLate();
  nearRows(main);
  markNow();
}

// asked where the first songs are added, off until the person turns it on;
// later in Music settings
function lookupChoice() {
  const label = "Look up covers and lyrics online";
  const t = el("c-toggle", { label, checked: lookups });
  t.addEventListener("change", (e) => {
    ask({ do: "prefs", lookups: e.detail, covers: e.detail }).then((p) => { t.checked = lookups = p.lookups && p.covers === true; }, (x) => { t.checked = lookups; fail(x); });
  });
  return el("div", { className: "mu-ask" }, t, el("span", {}, el("b", { text: label }), el("small", { text: "MusicBrainz, Cover Art Archive, LRCLIB" })));
}

// Home is a list of parts (`fill`): what did not change stays as it stands, scrolled where the person left it
function homeParts(l, played, now) {
  const recent = [...l.albums].sort((a, b) => (b.added ?? 0) - (a.added ?? 0));
  const quick = [...recent.slice(0, 4).map((a) => ({ name: a.title, art: a.art, to: { kind: "album", id: a.id } })),
    ...l.playlists.slice(0, 2).map((p) => ({ name: p.name, art: artsOf(l, p.tracks), to: { kind: "playlist", id: p.id } }))].slice(0, 6);
  const { rows = [], songs: some = [], asking = true } = now ?? {};
  // the first time: a row on its way has its place already, so what stands under it stays there
  const coming = (name, here) => asking && !here && { name: `coming:${name}`, draw: comingShelf };
  // the makers of what was played, then of what is popular: there is something to go on with from the first visit
  const makers = [...new Map([...played, ...some.map((x) => x.found), ...(rows[0]?.items ?? [])].filter((r) => r.by).reverse().map((r) => [r.by, r])).values()].reverse().slice(0, 6);
  const own = l.songs.length > 0 || played.length > 0;
  const listen = !own && !makers.length ? [] : [card("mix", { name: "Your mix", sub: own ? "From what you played" : "From what is popular", art: makers.map((r) => ({ name: r.by, art: r.art })) }, playMix, false, playMix),
    l.listened && card("most", { name: "Your listening", sub: "What you played most", art: l.songs.length ? artsOf(l, l.songs.map((x) => x.id)) : played[0]?.art }, () => show(LISTENING.to), false, playMost),
    ...makers.map((r) => card(`radio:${r.source}/${r.id}`, { name: `${r.by} radio`, sub: "Radio", art: r.art }, () => radioRecord(r), false, () => radioRecord(r), null, soonOf(r))),
    ...l.artists.slice(0, 6).map((a) => card(`radio:${a.id}`, { name: `${a.name} radio`, sub: "Radio", art: artOf(l, a.tracks) }, () => radioOwn(oneOf(a.tracks)), false, () => radioOwn(oneOf(a.tracks)), a.tracks))].filter(Boolean);
  const row = (r) => shelfPart(r.title, r.items.map(recordCard), () => show({ kind: "row", source: r.source, key: r.key, title: r.title }), `row:${r.source}:${r.key}`);
  return [
    // nothing of one's own and no row either: the songs of this computer are what there is
    l.space.shared && !l.space.ready ? { name: "family", of: l.space.canSetUp, draw: familyCard }
      : !l.songs.length && !rows.length && !asking && !l.pending && l.space.write && { name: "start", of: lookups, draw: startCard },
    !l.space.shared && l.covers === null && l.albums.some((a) => !a.art) && { name: "covers", draw: coversAsk },
    quick.length > 0 && { name: "quick", draw: () => el("div", { className: "mu-quick" }), again: (n) => fill(n, quick.map((q) => ({ name: `${q.to.kind}:${q.to.id}`, of: [q.name, q.art], draw: () => el("button", { type: "button", className: "mu-qt", onclick: () => show(q.to) }, cover(q.name, q.art), el("b", { text: q.name })) }))) },
    shelfPart("Mixes and radio", listen) || coming("listen", false),
    shelfPart("Popular songs", some.map((x) => { const id = `${x.found.source}/${x.found.id}/${x.id}`, go = () => radioRecord(x.found, x); return card(id, { name: x.title, sub: x.by, art: x.found.art, is: among([id]) }, go, false, go, null, soonOf(x.found, x)); }).map((c, i) => ({ ...c, again: (n) => { n.__more = (b) => songMenu(b, some[i].found, some[i]); } }))) || coming("songs", false),
    shelfPart("New episodes", (now?.episodes ?? []).map((e) => {
      const art_ = e.image ? `pc:${e.feed}` : null, go = () => playEpisode({ title: e.show, feed: e.feed, image: e.image }, e);
      if (e.image) images.set(art_, e.image);
      return card(`episode:${e.feed}/${e.id}`, { name: e.title, sub: `${e.show} · ${ofEpisode(e)}`, art: art_, is: ofThis(e.feed, e.id) }, () => show({ kind: "episode", id: e.feed, episode: e.id }), false, go, null, () => warmEpisode(e.feed, e.id));
    })),
    shelfPart("Played lately", played.slice(0, 20).map(recordCard)),
    shelfPart("Saved", l.saved.slice(0, 20).map(recordCard)),
    ...rows.slice(0, 2).map(row),
    coming("first", rows.length > 0), coming("second", rows.length > 1),
    shelfPart("Recently added", recent.slice(0, 12).map((a) => listCard(a.id, albumItem(a), a.tracks, { kind: "album", id: a.id })), recent.length > 12 ? () => show({ kind: "songs" }) : null),
    shelfPart("Artists", l.artists.slice(0, 12).map((a) => listCard(a.id, { name: a.name, sub: plural(a.tracks.length, "song"), art: artOf(l, a.tracks) }, a.tracks, { kind: "artist", id: a.id }, true))),
    shelfPart("Playlists", l.playlists.map((p) => listCard(p.id, { name: p.name, sub: plural(p.tracks.length, "song"), art: artsOf(l, p.tracks) }, p.tracks, { kind: "playlist", id: p.id }))),
    shelfPart("Songs", l.songs.slice(0, 12).map((x) => { const go = () => play(lib.songs.map((y) => y.id), lib.songs.findIndex((y) => y.id === x.id), ALL); return card(x.id, { name: x.title, sub: x.artist || "Unknown artist", art: x.art, is: among([x.id]) }, go, false, go); }), () => show({ kind: "songs" })),
    ...rows.slice(2).map(row)];
}

// asked once, when the first albums without a picture are there; the answer is kept, and changed in Music's settings
function coversAsk() {
  const answer = (on) => ask({ do: "prefs", covers: on }).then((p) => {
    lookups = p.lookups && p.covers === true;
    if (lib) lib = { ...lib, covers: on };
    if (page?.isConnected && lib && view.kind === "home") drawHome();
    if (on) return ask({ do: "lookup" }).then(followLookup);
  }).catch(fail);
  return el("div", { className: "mu-ask line", role: "group", ariaLabel: "Look up missing covers?" },
    el("p", {}, el("b", { text: "Look up missing covers?" }), " ", el("small", { text: "MusicBrainz and the Cover Art Archive learn which albums they are." })),
    el("c-button", { size: "small", label: "Yes", onclick: () => answer(true) }), el("c-button", { size: "small", variant: "secondary", label: "No", onclick: () => answer(false) }));
}

// the place of a row that is on its way, as high as the row
function comingShelf() {
  const n = shelf("\u00a0", Array.from({ length: 8 }, (_, i) => ({ name: String(i), draw: () => el("span", { className: "mu-card" }, el("i", { className: "mu-art" }), el("b", { text: "\u00a0" }), el("small", { text: "\u00a0" })) })));
  n.ariaHidden = "true";
  n.inert = true;
  n.classList.add("mu-coming");
  return n;
}

// a family's library nobody has started: its keys are made once, by someone who may add to it
function familyCard() {
  const b = el("c-button", { label: "Start the library", onclick: () => {
    b.disabled = true;
    ask({ do: "setUp" }).then(() => reread()).then((l) => { lib = l; if (page?.isConnected) draw(whole(l)); }, (e) => { b.disabled = false; fail(e); });
  } });
  return el("div", { className: "mu-start" }, el("h2", { text: "A library for everyone here" }),
    lib?.space?.canSetUp ? b : el("p", { text: "Someone who can add songs starts it." }));
}

function startCard() {
  return el("div", { className: "mu-start" }, el("h2", { text: "Add your music" }),
    el("p", { text: lib?.space?.shared ? "Songs and folders from this computer play for everyone here." : "Songs and folders from this computer play on every device." }),
    el("button", { type: "button", className: "mu-play wide", onclick: (e) => openMenu(e.currentTarget) }, icon("plus"), "Add songs"),
    lookups === null || lib?.space?.shared ? null : lookupChoice());
}

function homeView() {
  const home = el("div", { className: "mu-home" });
  // a press held keeps every row where it is: one that came just then would take the press from its card
  let held = false;
  home.addEventListener("pointerdown", () => { held = true; letGo(() => { held = false; if (home.isConnected && lib) drawHome(); }); });
  // a song played now is in the rows at the next visit: they do not move under the pointer that started it
  let played = null;
  // and so with what the catalogues say now: a row that stands stays for this visit, only longer at its end
  const stood = new Map();
  const stands = (name, items) => {
    const was = stood.get(name), key = (x) => `${x.source ?? x.found?.source}/${x.found?.id ?? ""}/${x.id}`;
    if (was?.length && !(items.length >= was.length && was.every((x, i) => key(x) === key(items[i])))) return was;
    stood.set(name, items);
    return items;
  };
  const steady = (h) => h && { ...h, songs: stands("songs", h.songs ?? []), episodes: stands("episodes", h.episodes ?? []), rows: h.rows.map((r) => ({ ...r, items: stands(`${r.source}:${r.key}`, r.items) })) };
  home.__again = (l) => { if (!held) { if (shelves) played ??= shelves.played ?? []; fill(home, homeParts(l, played ?? [], steady(shelves))); } return home; };
  home.__anew = () => { played = null; stood.clear(); };
  return home;
}
function drawHome() { page.querySelector(".mu-home")?.__again(whole(lib)); markNow(); }

// ---- records of the catalogues

const recordTile = (r) => { const n = tile({ name: r.title, sub: r.by, art: r.art, is: ofRecord(r) }, () => show({ kind: "record", source: r.source, id: r.id, found: r }), false, () => playRecord(r), soonOf(r)); n.__more = (b) => menu(b, queueing({ source: r.source, id: r.id }, r.title)); return n; };

const recordCard = (r) => ({ name: `${r.source}/${r.id}`, of: [r.title, r.by, r.art], draw: () => recordTile(r) });

// the same as a card or a row holds it, with what it is for `readyShown`
const soonOf = (r, song) => Object.assign(() => warmRecord(r, song), { what: { source: r.source, id: r.id, song: song?.id } });
// What is on the screen is made ready behind what plays, from the top, once the page stands still; what the
// pointer rests on is asked for at once (`ahead`). The next page's take the place of this one's
let showing = 0, shownLast = "";
const MOST_SHOWN = 8;
function readyShown() {
  clearTimeout(showing);
  showing = setTimeout(() => {
    const main = page?.isConnected && !open && !document.hidden && page.querySelector(".mu-main");
    if (!main) return;
    const box = main.getBoundingClientRect(), seen = [];
    for (const n of main.querySelectorAll(".mu-card.plays, .mu-table tbody tr")) {
      const what = (n.__soon ?? n.__song?.soon)?.what;
      if (!what) continue;
      const r = n.getBoundingClientRect();
      if (r.top >= box.bottom || seen.length === MOST_SHOWN) break;
      if (r.bottom > box.top && r.left < box.right && r.right > box.left) seen.push(what);
    }
    const now = JSON.stringify(seen);
    if (!seen.length || now === shownLast) return;
    shownLast = now;
    ask({ do: "catalogueWarm", shown: seen }).catch(() => { shownLast = ""; }); // a press asks for it then
  }, 400);
}
function warmRecord(r, song) {
  warmOnce(`${r.source}\n${r.id}\n${song?.id ?? ""}`, { do: "catalogueWarm", source: r.source, id: r.id, song: song?.id });
}
// the songs after the one that plays, for a press on Next: once it sounds, whose start comes
// first, and again when others follow
let nextAsked = "";
function warmNext(s) {
  if (!s?.playing || !s.ms || !s.podcast) return;
  const follow = s.order.slice(s.at + 1, s.at + 4).map((i) => s.queue[i]).join("\n");
  if (!follow || nextAsked === follow) return;
  nextAsked = follow;
  ask({ do: "catalogueWarm", next: true }).catch(() => {}); // the press asks for it then
}
// from its first song, or from `song` of it
function playRecord(r, song) {
  startStream({ title: song?.title ?? r.title, show: song?.by || r.by, feed: "", episode: "", key: "", art: r.art, seconds: song?.seconds, record: { source: r.source, id: r.id, song: song?.id, title: r.title, by: r.by } },
    { do: "cataloguePlay", source: r.source, id: r.id, song: song?.id }, { name: r.title, to: { kind: "record", source: r.source, id: r.id } }).then((stands) => { if (stands) readShelves(true); });
}

// A song that goes on into others like it, and the mix from what was played: the app finds what follows
function radioRecord(r, song) {
  startStream({ title: song?.title ?? r.title, show: song?.by || r.by, feed: "", episode: "", key: "", art: r.art, seconds: song?.seconds, record: { source: r.source, id: r.id, song: song?.id, title: r.title, by: r.by } },
    { do: "radio", source: r.source, id: r.id, song: song?.id }, { name: `${r.by || r.title} radio`, to: r.by ? { kind: "maker", source: r.source, name: r.by } : { kind: "record", source: r.source, id: r.id } }).then((stands) => { if (stands) readShelves(true); });
}
function radioOwn(id) {
  const s = songs().get(id), { by } = names({ track: id }, s);
  press({ track: id, podcast: null, length: s?.ms ?? null, queue: [id], order: [0], at: 0 }, { do: "radio", track: id }, { name: `${by?.name || s?.title || "A song"} radio`, to: by?.to ?? ALL.to });
}
function radioOf(id) { const s = songs().get(id); if (s?.record) radioRecord(s.record, { id: s.song, title: s.title, by: s.artist, seconds: s.ms ? s.ms / 1000 : null }); else radioOwn(id); }
const oneOf = (list) => list[Math.floor(Math.random() * list.length)];
function playMix() { startStream({ title: "Your mix", show: "", feed: "", episode: "", key: "", art: null }, { do: "radio" }, { name: "Your mix", to: { kind: "home" } }); }
const radioButton = (onclick) => round("Start radio", "radio", onclick);

// saved or no longer: on the page at once, then kept; refused, taken back
function save(r, on) {
  const same = (x) => x.source === r.source && x.id === r.id;
  const put = (yes) => { const l = whole(lib); lib = { ...l, saved: [...(yes ? [r] : []), ...l.saved.filter((x) => !same(x))] }; if (page?.isConnected) drawSide(whole(lib)); };
  put(on);
  return keep(ask({ do: "catalogueSave", source: r.source, id: r.id, on })).then(() => true, (e) => { put(!on); fail(e); return false; });
}
const isSaved = (r) => whole(lib).saved.some((x) => x.source === r.source && x.id === r.id);
function saveButton(r) {
  const b = sym("Save", "heart", "mu-save", false, () => { save(r, !isSaved(r)).then(say); say(); }, isSaved(r));
  const say = () => { const on = isSaved(r); if (b.pressed !== on) b.pressed = on; };
  b.__say = say;
  return b;
}

// what this device has of it at once, then what the source says, if the page still shows it
function kept(action, draw, wrong) {
  const mine = view;
  const here = () => view === mine && page?.isConnected;
  let drawn = false;
  const step = (k) => ask({ ...action, kept: k }).then((r) => { if (here()) drawn = draw(r) || drawn; return r; });
  step(true).then((r) => (r.old ? step(false) : r)).catch((e) => {
    if (!here() || drawn) return;
    wrong(e);
    // its source did not answer: it is asked again while the page stands there, so nobody has to
    const again = (e, rest) => { if (/ just now$/.test(String(e))) setTimeout(() => { if (here()) step(false).catch((e) => again(e, Math.min(rest * 2, 12000))); }, rest); };
    again(e, 1500);
  });
}

function recordView() {
  const { source, id } = view;
  const body = el("div", { className: "mu-record" });
  // the maker's others, under the songs, when they are here
  const more = el("div");
  let asked = "";
  const others = (r) => {
    if (!r.by || asked === r.by) return;
    asked = r.by;
    kept({ do: "catalogueArtist", source, name: r.by }, (a) => {
      if (!a.items) return false;
      const rest = a.items.filter((x) => x.id !== id);
      fill(more, [shelfPart(`More by ${r.by}`, rest.slice(0, 12).map(recordCard), rest.length > 6 ? () => show({ kind: "maker", source, name: r.by }) : null)]);
      return true;
    }, () => {}); // the record is here without them; under Recent errors
  };
  const now = { songs: null }; // as the playlist takes them
  const draw = (r, songs) => {
    now.songs = songs?.map((x) => freeOf(r, x));
    const time = songs?.reduce((t, x) => t + (x.seconds ?? 0), 0);
    const facts = songs ? `${r.by ? " · " : ""}${plural(songs.length, "song")}${time ? ` · ${minutes(time * 1000)}` : ""}` : "";
    fill(body, [
      { name: "head", of: [r.title, r.by, r.art], draw: () => {
        const head = el("div", { className: "mu-hero" }, cover(r.title, r.art), el("div", {}, el("span", { className: "kind", text: "Album" }), el("h1", { text: r.title }),
          el("span", { className: "by" }, r.by ? el("button", { type: "button", className: "mu-link", text: r.by, onclick: () => show({ kind: "maker", source, name: r.by }) }) : null, el("span"))));
        head.style.setProperty("--h", hue(r.title));
        return head;
      }, again: (n) => { n.querySelector(".by").lastChild.textContent = facts; } },
      { name: "actions", of: [r.title, r.by, r.art], draw: () => el("div", { className: "mu-actions" }, bigPlay(ofRecord(r), () => playRecord(r)), saveButton(r), radioButton(() => radioRecord(r)),
        round(`Add ${r.title} to a playlist`, "plus", (e) => { const all = now.songs ?? []; if (all.length) lists.addTo(e.currentTarget, all.map((x) => x.id), all); }),
        round(`More for ${r.title}`, "more", (e) => menu(e.currentTarget, queueing({ source, id }, r.title)))) },
      songs && tablePart(songs.map((x) => ({ key: `${source}/${id}/${x.id}`, title: x.title, sub: x.by || r.by, art: r.art, ms: x.seconds ? x.seconds * 1000 : null, play: () => playRecord(r, x), soon: soonOf(r, x), more: (b) => songMenu(b, r, x) }))),
      songs && r.licence && { name: "from", of: [r.licence, r.link], draw: () => el("p", { className: "mu-from", text: `${r.licence} · ${r.link.replace(/^https:\/\//, "")}` }) },
      { name: "more", draw: () => more }]);
    markNow();
  };
  body.__again = () => body.querySelector(".mu-save")?.__say();
  if (view.found) draw(view.found, null);
  kept({ do: "catalogueAlbum", source, id }, (a) => { if (!a.found) return false; draw(a.found, a.songs); others(a.found); if (a.songs?.length) warmRecord(a.found, a.songs[0]); return true; },
    (e) => body.append(says(el("p", { className: "mu-empty" }), e)));
  return body;
}

// what a song of a record offers, in its row and on Home
const songMenu = (b, r, x) => menu(b, [...queueing({ tracks: [freeOf(r, x).id] }, x.title), { label: "Start radio", onpick: () => radioRecord(r, x) },
  { label: "Add to a playlist…", onpick: () => { const f = freeOf(r, x); lists.addTo(b, [f.id], [f]); } },
  view.kind !== "record" ? { label: "Open the album", onpick: () => show({ kind: "record", source: r.source, id: r.id, found: r }) } : null]);

function grid(title, action, none) {
  const body = el("div", { className: "mu-podcast" });
  const list = el("div", { className: "mu-cards" });
  body.append(el("h1", { className: "mu-h1", text: title }), list);
  kept(action, (r) => { if (!r.items) return false; fill(list, r.items.length ? r.items.map(recordCard) : [{ name: "none", draw: () => el("p", { className: "mu-empty", text: none }) }]); markNow(); return true; },
    (e) => list.replaceChildren(says(el("p", { className: "mu-empty" }), e)));
  return body;
}
const rowView = () => grid(view.title, { do: "catalogueRow", source: view.source, key: view.key }, "Nothing here just now.");
const makerView = () => grid(view.name, { do: "catalogueArtist", source: view.source, name: view.name }, "Nothing else by them.");

const titleCell = (title, sub, pic, about) => el("td", {}, el("div", { className: "mu-rowtitle" }, pic, el("span", {}, el("b", { text: title }), el("small", { text: sub }), about ? el("span", { className: "mu-about", text: about, title: about }) : null)));

// songs in a table: { key, title, sub, art, ms, play, more }. A row stays while its song does; what it
// does and its number are the newest given
const tablePart = (rows) => ({ name: "table", draw: () => table(rows), again: (n) => fillRows(n, rows) });
function table(rows, what = "Title") {
  return fillRows(el("table", { className: "mu-table" },
    el("thead", {}, el("tr", {}, el("th", { text: what === "Title" ? "#" : "" }), el("th", { text: what }), el("th", { className: "r", text: "Time" }))), el("tbody")), rows);
}
function fillRows(t, rows) {
  t.__rows = rows;
  const times = new Map(); // a song may stand twice in a playlist
  const names = rows.map((s) => { times.set(s.key, (times.get(s.key) ?? 0) + 1); return `${s.key}\n${times.get(s.key)}`; });
  const [from, to] = t.__near = near(t), long = rows.length > LONG;
  const rest = (name, n) => long && { name, draw: () => el("tr", { className: "mu-rest", ariaHidden: "true" }, el("td", { colSpan: 3 })), again: (r) => { r.firstChild.style.height = `${n * (t.__high ?? ROW)}px`; } };
  if (long) t.ariaRowCount = String(rows.length + 1); else t.removeAttribute("aria-rowcount");
  const body = fill(t.tBodies[0], [rest("above", from), ...rows.slice(from, to).map((s, i) => {
    return { name: names[from + i], of: [s.title, s.sub, s.about, s.art, s.ms, s.sign, Boolean(s.more), Boolean(s.list)], draw: () => {
      const does = (what, ...x) => tr.__song[what](...x);
      const tr = el("tr", { dataset: { id: s.key }, tabIndex: 0, ...ahead(() => tr.__song.soon?.()), onclick: () => does("play"), onkeydown: (e) => { if (e.key === "Enter" && e.target === e.currentTarget) does("play"); } },
        numCell("", s.title, () => does("play")),
        titleCell(s.title, s.sub || (s.sign === undefined ? "Unknown artist" : ""), cover(s.of ?? s.title, s.art), s.about),
        el("td", { className: "r" }, el("span", { text: s.ms ? clock(s.ms) : "" }),
          s.more ? round(`More for ${s.title}`, "more", (e) => { e.stopPropagation(); does("more", e.currentTarget); }, "mu-more") : null,
          s.list ? mover(s.title, () => tr, () => tr.__at, (way) => putSong(tr.__song.list, tr.__at, tr.__at + way), (to) => putSong(tr.__song.list, tr.__at, to)) : null));
      return tr;
    } };
  }), rest("below", rows.length - to)]);
  rows.slice(from, to).forEach((s, i) => {
    const tr = body.children[i + (long ? 1 : 0)], num = tr.querySelector(".num"), n = from + i + 1, sign = s.sign ?? String(n); // an episode has none, or that it was heard
    tr.__song = s;
    tr.__at = s.at;
    if (long) tr.ariaRowIndex = String(n + 1); else tr.removeAttribute("aria-rowindex");
    if (num.textContent !== sign) num.textContent = sign;
  });
  return t;
}
// Of a long list only the rows near the window are drawn, and room is kept for the rest: with
// thousands on the page every press, every look at the pointer and every sync waits for them all
const LONG = 200, ROW = 56, AROUND = 40;
function near(t) {
  const n = t.__rows.length, main = t.closest(".mu-main");
  if (n <= LONG) return [0, n];
  const row = main && t.querySelector("tbody tr[data-id]");
  if (row?.offsetHeight) t.__high = row.getBoundingClientRect().height;
  const high = t.__high ?? ROW;
  const first = main ? Math.floor((main.getBoundingClientRect().top - t.tBodies[0].getBoundingClientRect().top) / high) : 0;
  const many = Math.ceil((main?.clientHeight || innerHeight) / high);
  // by steps of twenty: a scroll within them draws nothing
  const step = (i) => Math.max(0, Math.min(n, Math.round(i / 20) * 20));
  return [step(first - AROUND), Math.max(step(first + many + AROUND), 20)];
}
function nearRows(main) {
  if (dragging) return; // drawn when it is let go
  for (const t of main.querySelectorAll(".mu-table")) {
    if (!(t.__rows?.length > LONG)) continue;
    const high = t.__high, [from, to] = near(t);
    if (from === t.__near[0] && to === t.__near[1] && high === t.__high) continue;
    const stood = t.contains(document.activeElement);
    fillRows(t, t.__rows);
    // the row the keyboard stood on went out of the window: it goes on from the list, not from the page's top
    if (stood && !t.contains(document.activeElement)) main.focus({ preventScroll: true });
    markNow();
  }
}
addEventListener("resize", () => { const main = page?.isConnected && page.querySelector(".mu-main"); if (main) nearRows(main); });

// a gradient header, a play button and a track table, for an album, a playlist or an artist, as
// `of(library)` says it is; what it says when the thing is gone is `gone`
function listing(of, gone) {
  const body = el("div");
  body.__again = (l) => { const x = of(l); fill(body, x ? listed(x) : [{ name: "gone", draw: () => el("p", { className: "mu-empty", text: gone }) }]); };
  return body;
}
function listed({ kind, title, by, facts, art_, ids, list, keep: kept, parts = [] }) {
  const to = view, here_ = () => ({ name: title, to }); // this page
  const all = songs();
  // each with its place in a playlist, where a song may stand twice or be gone
  const rows = ids.map((id, at) => ({ ...all.get(id), at })).filter((r) => r.id);
  const here = rows.map((r) => r.id);
  const press = (n) => { n.__here = { here, list }; };
  const keeps = kept && !spaceId() && rows.some((r) => !r.record);
  return [
    { name: "head", of: [kind, title, by, art_], draw: () => {
      const head = el("div", { className: "mu-hero" }, cover(title, art_, ""),
        el("div", {}, el("span", { className: "kind", text: kind }), el("h1", { text: title }), el("span", { className: "by" }, by ? el("b", { text: by }) : null, el("span"))));
      head.style.setProperty("--h", hue(title));
      return head;
    }, again: (n) => { const f = n.querySelector(".by").lastChild; if (f.textContent !== facts) f.textContent = facts; } },
    { name: "actions", of: [title, kind, rows.length > 0, keeps], draw: () => {
      const n = el("div", { className: "mu-actions" },
        bigPlay(() => ofList(n.__here.here, to)(), () => play(n.__here.here, 0, here_()), !rows.length),
        rows.length ? radioButton(() => radioOf(oneOf(n.__here.here))) : null,
        list ? round(`More for ${title}`, "more", (e) => lists.ofPlaylist(e.currentTarget, n.__here.list)) : null,
        !list && rows.length && kind !== "Library" ? round(`Add ${title} to a playlist`, "plus", (e) => lists.addTo(e.currentTarget, n.__here.here)) : null,
        !list && rows.length ? round(`More for ${title}`, "more", (e) => menu(e.currentTarget, queueing({ tracks: n.__here.here }, title))) : null,
        // a catalogue's songs are not in storage, and a family's library is not kept yet: only the person's own
        keeps ? device.button([{ app: "music", id: kept, title }]) : null);
      return n;
    }, again: press },
    ...parts,
    tablePart(rows.map((s, i) => ({ at: list ? s.at : undefined, list, key: s.id, title: s.title, sub: s.artist, art: s.art, ms: s.ms, play: () => play(here, i, here_()), soon: s.record ? soonOf(s.record, { id: s.song }) : null, more: (b) => lists.ofSong(b, s.id, list, s.at) }))),
    !rows.length && { name: "none", draw: () => el("p", { className: "mu-empty", text: list ? "No songs yet. Add one from the menu at the end of its row." : "Nothing in here yet." }) }];
}

// the head of a page of the web's: a podcast, an item of the Archive, an album or a server
function webHead(kind, title, art_, by) {
  const head = el("div", { className: "mu-hero" }, art_ === undefined ? null : cover(title, art_), el("div", {}, el("span", { className: "kind", text: kind }), el("h1", { text: title }), by ? el("span", { className: "by" }, ...by) : null));
  head.style.setProperty("--h", hue(title));
  return head;
}

const warmEpisode = (feed, id) => warmOnce(`${feed}\n${id}`, { do: "podcastWarm", url: feed, episode: id });
// when it came out, how long it is, and where the person got to
const ofEpisode = (e) => [e.published ? new Date(e.published * 1000).toLocaleDateString() : "", e.seconds ? minutes(e.seconds * 1000) : "", !e.done && e.ms ? `at ${clock(e.ms)}` : ""].filter(Boolean).join(" · ");
const ofThis = (feed, id) => () => status?.podcast?.feed === feed && status.podcast.episode === id;
// what a podcast says of itself: its first lines, and the rest at a press
function said(text) {
  const p = el("p", { className: "mu-said short", text, title: text }), all = el("button", { type: "button", className: "mu-link", text: "Show all", onclick: () => { p.classList.remove("short"); p.title = ""; all.remove(); } });
  return el("div", { className: "mu-saying" }, p, text.length > 240 || text.split("\n").length > 3 ? all : null);
}
// one episode: what it is about, whole
function episodeView() {
  const body = el("div", { className: "mu-podcast" }), mine = view;
  ask({ do: "podcastEpisode", url: view.id, episode: view.episode }).then((s) => {
    if (view !== mine || !page?.isConnected) return;
    const e = s.episode, art_ = s.image ? `pc:${s.feed}` : null, facts = ofEpisode(e);
    if (s.image) images.set(art_, s.image);
    body.replaceChildren(webHead("Episode", e.title, art_, [el("button", { type: "button", className: "mu-link", text: s.title, onclick: () => show({ kind: "podcast", id: s.feed }) }), facts ? ` · ${facts}` : ""]),
      el("div", { className: "mu-actions" }, bigPlay(ofThis(s.feed, e.id), () => playEpisode(s, e))),
      el("p", { className: "mu-said", text: e.description }));
    ask({ do: "podcastChapters", url: s.feed, episode: e.id }).then(({ chapters }) => {
      if (view !== mine || !chapters.length) return;
      const is = ofThis(s.feed, e.id);
      body.append(el("section", { className: "mu-chapters" }, el("h2", { text: "Chapters" }), ...chapters.map((c) => el("button", { type: "button", className: "mu-q", // a row, as in the queue
        onclick: () => (is() ? control("seek", { ms: c.ms }).then(() => { if (!status.playing) control("play"); }) : playEpisode(s, e, c.ms)) }, el("span", { className: "mu-chaptime", text: clock(c.ms) }), el("b", { text: c.title })))));
    }).catch(() => {}); // the part is left out; under Recent errors
    warmEpisode(s.feed, e.id);
    markNow();
  }, (x) => { if (view === mine) body.replaceChildren(says(el("p", { className: "mu-empty" }), x)); });
  return body;
}

// a podcast: its episodes newest first, where the person got to, Play from there
function podcastView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Opening the feed…" }));
  const mine = view;
  ask({ do: "podcastShow", url: view.id }).then((s) => {
    if (view !== mine || !page?.isConnected) return;
    const art_ = s.image ? `pc:${s.feed}` : null;
    if (s.image) images.set(art_, s.image);
    const soon = (e) => warmEpisode(s.feed, e.id);
    // the large button's: the newest not heard to its end, from where the person got to
    const next = s.episodes.find((e) => !e.done) ?? s.episodes[0];
    body.replaceChildren(webHead("Podcast", s.title, art_, [el("b", { text: s.author || "" }), `${s.author ? " · " : ""}${plural(s.episodes.length, "episode")}`]),
      el("div", { className: "mu-actions" }, bigPlay(() => status?.podcast?.feed === s.feed, () => playEpisode(s, next), !next), followButton(s)), s.description ? said(s.description) : null,
      table(s.episodes.map((e) => ({ key: e.id, title: e.title, of: s.title, art: art_, ms: e.seconds ? e.seconds * 1000 : null, sign: e.done ? "✓" : "",
        sub: ofEpisode(e), about: e.about, more: (b) => menu(b, [{ label: "About this episode", onpick: () => show({ kind: "episode", id: s.feed, episode: e.id }) }]),
        play: () => playEpisode(s, e), soon: () => soon(e) })), "Episode"));
    if (next) soon(next); // as a record's first song
    markNow();
  }, (e) => { if (view === mine) body.replaceChildren(says(el("p", { className: "mu-empty" }), `The feed did not open: ${e}`)); });
  return body;
}
// followed or no longer: on the page at the press, then kept; refused, taken back. One after the other
function followButton(s) {
  let on = Boolean(s.followed), going = Promise.resolve();
  const say = (to) => { on = to; b.pressed = on; };
  const b = sym("Follow", "heart", "mu-save", false, () => {
    const to = !on;
    say(to);
    going = going.then(() => ask({ do: to ? "podcastFollow" : "podcastUnfollow", url: s.feed })).then(() => ask({ do: "podcasts" }))
      .then((p) => { podcasts = p.feeds; if (page?.isConnected) drawSide(whole(lib)); }, (e) => { say(!to); fail(e); });
  }, on);
  return b;
}

// the Internet Archive's audio: searched by the words typed (only those are sent), played from the Archive
function archiveView() {
  const list = el("div", { className: "mu-cards" }, el("p", { className: "mu-empty", text: "Search the Archive's free audio: live recordings, old records, spoken word." }));
  const find = el("input", { type: "search", className: "mu-name", placeholder: "Search the Internet Archive", ariaLabel: "Search the Internet Archive",
    onkeydown: (k) => { if (k.key === "Enter") look(); } });
  const look = () => {
      if (!find.value.trim()) return;
      list.replaceChildren(el("p", { className: "mu-empty", text: "Searching…" }));
      ask({ do: "archiveSearch", words: find.value }).then((r) => {
        list.replaceChildren(...(r.items.length ? r.items.map((i) => tile({ name: i.title, sub: i.creator, art: `ia-${i.id}` }, () => show({ kind: "archiveitem", id: i.id }))) : [el("p", { className: "mu-empty", text: "Nothing found." })]));
      }, (e) => list.replaceChildren(says(el("p", { className: "mu-empty" }), `The Archive did not answer: ${e}`)));
  };
  const body = el("div", { className: "mu-podcast" }, webHead("Free catalogue", "Internet Archive"), find, list);
  // from the player: what else is there of the maker of what plays
  if (view.words) { find.value = view.words; look(); }
  setTimeout(() => find.focus());
  return body;
}

// The files of the item on the page, for what follows the one that plays and for asking ahead
let itemFiles = null;
const warmed = new Set();
const archiveKey = (id, name) => `archive\n${id}\n${name}`;
// asked ahead: the file opened and its first seconds fetched, so the press has nothing to wait for
function warmOnce(key, action) {
  if (warmed.has(key)) return;
  warmed.add(key);
  ask(action).catch(() => warmed.delete(key)); // the press asks for it then
}
const warm = (id, name) => warmOnce(archiveKey(id, name), { do: "archiveWarm", id, file: name });
function playArchive(item, f) {
  startStream({ title: f.title, show: item.creator || item.title, feed: "", episode: "", key: archiveKey(item.id, f.name), art: `ia-${item.id}`, seconds: f.seconds },
    { do: "archivePlay", id: item.id, file: f.name }, { name: item.title, to: { kind: "archiveitem", id: item.id } });
  // the next file is asked ahead while this one plays: an item whose files are not all in the queue
  const at = itemFiles?.files.findIndex((x) => x.name === f.name) ?? -1;
  if (at >= 0 && itemFiles.files[at + 1]) warm(item.id, itemFiles.files[at + 1].name);
}
// a file of the Archive that has ended goes on to the next one of its item, where the queue does not
// have them all (an item that does not say how long its files are)
function followOn(was, now) {
  const key = was?.podcast?.key;
  if (!key?.startsWith("archive\n") || !was.playing || now?.playing || !was.length || was.ms < was.length - 2500 || !itemFiles) return;
  const [, id, name] = key.split("\n");
  const at = itemFiles.files.findIndex((x) => x.name === name);
  if (itemFiles.item.id === id && at >= 0 && itemFiles.files[at + 1]) playArchive(itemFiles.item, itemFiles.files[at + 1]);
}

function archiveItemView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Asking the Archive…" }));
  const mine = view;
  // one its makers gave freely is a record like any other: saved, in playlists, a radio
  ask({ do: "catalogueAlbum", source: "archive", id: view.id, kept: false }).then((a) => {
    if (view !== mine || !page?.isConnected) return;
    if (!a.found || !a.songs?.length) return files();
    view = { kind: "record", source: "archive", id: a.found.id, found: a.found };
    drawMain(undefined, true);
  }, () => { if (view === mine && page?.isConnected) files(); });
  const files = () => ask({ do: "archiveItem", id: mine.id }).then((r) => {
    if (view.kind !== "archiveitem" || view.id !== r.item.id) return;
    itemFiles = r;
    const art_ = `ia-${r.item.id}`;
    const has = () => { const k = status?.podcast?.key?.split("\n"); return k?.[0] === "archive" && k[1] === r.item.id; };
    body.replaceChildren(...[webHead("Internet Archive", r.item.title, art_, r.item.creator ? [el("button", { type: "button", className: "mu-link", text: r.item.creator, onclick: () => show({ kind: "archive", words: r.item.creator }) })] : null),
      r.files.length ? el("div", { className: "mu-actions" }, bigPlay(has, () => playArchive(r.item, r.files[0]))) : null,
      r.files.length ? table(r.files.map((f) => ({ key: archiveKey(r.item.id, f.name), title: f.title, sub: f.format, of: r.item.title, art: art_, ms: f.seconds ? f.seconds * 1000 : null, play: () => playArchive(r.item, f), soon: () => warm(r.item.id, f.name) })))
        : el("p", { className: "mu-empty", text: "This item has no audio files we can play." })].filter(Boolean));
    if (r.files.length) warm(r.item.id, r.files[0].name); // as a record's
    markNow();
  }, (e) => body.replaceChildren(says(el("p", { className: "mu-empty" }), `The Archive did not answer: ${e}`)));
  return body;
}

const serverArt = (id, x) => (x.cover ? `sv:${id}\n${x.cover}` : null);
const serverKey = (id, so) => `${id}\n${so.id}`;
const warmServer = (id, album, so) => warmOnce(serverKey(id, so), { do: "serverWarm", id, album: album ?? "", song: so.id });
// another Subsonic server: its newest albums, or a search of it; opening one lists its songs
function serverView() {
  const id = view.id;
  const name = servers.find((v) => v.id === id)?.name ?? "Server";
  const list = el("div", { className: "mu-cards" });
  const find = el("input", { type: "search", className: "mu-name", placeholder: `Search ${name}`, ariaLabel: `Search ${name}`, value: view.query ?? "",
    onkeydown: (k) => { if (k.key === "Enter") load(find.value); } });
  let turn = 0;
  const load = (query) => {
    const mine = ++turn;
    list.replaceChildren(el("p", { className: "mu-empty", text: "Asking the server…" }));
    ask({ do: "serverBrowse", id, query }).then((r) => {
      if (mine !== turn) return; // looked for something else since
      list.replaceChildren(
        ...r.albums.map((a) => tile({ name: a.name, sub: a.artist, art: serverArt(id, a) }, () => show({ kind: "serveralbum", id, album: a.id }))),
        ...r.songs.map((so) => { const go = () => serverPlay(id, null, so); return tile({ name: so.title, sub: so.artist, art: serverArt(id, so), is: among([serverKey(id, so)]) }, go, false, go, () => warmServer(id, null, so)); }));
      if (!r.albums.length && !r.songs.length) list.replaceChildren(el("p", { className: "mu-empty", text: "Nothing found." }));
      markNow();
    }, (e) => { if (mine === turn) list.replaceChildren(says(el("p", { className: "mu-empty" }), `The server did not answer: ${e}`)); });
  };
  const remove = () => confirmPopup({ title: `Remove ${name}?`, text: "Its albums stay on the server; only this link to it goes.", yes: "Remove", safe: true,
    onyes: () => ask({ do: "serverRemove", id }).then(() => ask({ do: "servers" })).then((p) => { servers = p.servers; drawSide(whole(lib)); show({ kind: "home" }); }, fail) });
  const body = el("div", { className: "mu-podcast" }, webHead("Server", name), find,
    el("div", { className: "mu-actions" }, round(`More for ${name}`, "more", (e) => menu(e.currentTarget, [{ label: "Remove this server…", onpick: remove }]))), list);
  load(find.value);
  return body;
}

function serverAlbumView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Asking the server…" }));
  const mine = view, { id } = view;
  ask({ do: "serverAlbum", id, album: view.album }).then((r) => {
    if (view !== mine || !page?.isConnected) return;
    const a = r.album, art_ = serverArt(id, a);
    const go = (so) => serverPlay(id, a.id, so, a.name);
    const rows = r.songs.map((so) => ({ key: serverKey(id, so), title: so.title, sub: so.artist || a.artist, of: a.name, art: art_, ms: so.seconds ? so.seconds * 1000 : null, play: () => go(so), soon: () => warmServer(id, a.id, so) }));
    body.replaceChildren(webHead("Album on a server", a.name, art_, [a.artist ? el("button", { type: "button", className: "mu-link", text: a.artist, onclick: () => show({ kind: "server", id, query: a.artist }) }) : null, a.year ? `${a.artist ? " · " : ""}${a.year}` : ""].filter(Boolean)),
      el("div", { className: "mu-actions" }, bigPlay(ofList(rows.map((s) => s.key), { kind: "serveralbum", id }), () => go(r.songs[0]), !rows.length)), table(rows));
    if (rows.length) rows[0].soon();
    markNow();
  }, (e) => { if (view === mine) body.replaceChildren(says(el("p", { className: "mu-empty" }), `The server did not answer: ${e}`)); });
  return body;
}

// a song of an album and those after it; one a search found, by itself
function serverPlay(id, album, so, name = so.album) {
  const of = album ?? so.albumId;
  startStream({ title: so.title, show: so.artist, feed: "", episode: "", key: serverKey(id, so), art: serverArt(id, so), seconds: so.seconds }, { do: "serverPlay", id, album: album ?? "", song: so.id }, of && name ? { name, to: { kind: "serveralbum", id, album: of } } : null);
}

// add a server: its address, the account and its password (checked once, then kept with the person's own records)
function serverAdd() {
  page.querySelector(".mu-modal")?.remove();
  const close = () => modal.remove();
  const f = (label, type, ph) => el("input", { type, className: "mu-name", placeholder: ph, ariaLabel: label, autocomplete: "off" });
  const [name, base, user, pass] = [f("Name", "text", "A name for it (optional)"), f("Address", "url", "https://… the server's address"), f("Account", "text", "Account"), f("Password", "password", "Password")];
  const note = el("p", { className: "mu-modal-note", text: "The password is kept with your own records and is never sent to the server: each request carries a one-time token made from it." });
  const go = () => {
    note.textContent = "Checking the server…";
    ask({ do: "serverAdd", name: name.value, base: base.value, user: user.value, password: pass.value }).then((r) => ask({ do: "servers" }).then((p) => { servers = p.servers; close(); chip = "servers"; show({ kind: "server", id: r.id }); }), (e) => { says(note, e); });
  };
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Add a server" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Add a server" }), round("Close", "x", close)),
      el("div", { className: "mu-modal-body" }, name, base, user, pass, note, el("div", { className: "mu-modal-row" }, el("button", { type: "button", className: "mu-play wide", text: "Add", onclick: go })))));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); if (e.key === "Enter") go(); });
  page.append(modal);
  base.focus();
}

function playEpisode(show, e, ms) {
  startStream({ title: e.title, show: show.title, feed: show.feed, episode: e.id, key: "", art: show.image ? `pc:${show.feed}` : null, seconds: e.seconds }, { do: "podcastPlay", url: show.feed, episode: e.id, ms }, { name: show.title, to: { kind: "podcast", id: show.feed } });
}

// follow a podcast by its feed's address, or choose from an OPML list
function podcastFollow() {
  page.querySelector(".mu-modal")?.remove();
  const close = () => modal.remove();
  const url = el("input", { type: "url", className: "mu-name", placeholder: "https://… the podcast's feed address", ariaLabel: "The podcast's feed address" });
  const body = el("div", { className: "mu-modal-body" });
  const follow = (u) => ask({ do: "podcastFollow", url: u }).then((s) => ask({ do: "podcasts" }).then((p) => { podcasts = p.feeds; close(); chip = "podcasts"; show({ kind: "podcast", id: s.feed }); }), fail);
  const opml = el("button", { type: "button", className: "mu-btn", text: "Choose an OPML file…", onclick: () => ask({ do: "playlistPick" }).then((f) => {
    if (!f?.text) return;
    ask({ do: "podcastList", text: f.text }).then((r) => {
      const boxes = r.feeds.map(() => el("input", { type: "checkbox", checked: true }));
      body.replaceChildren(el("p", { className: "mu-modal-note", text: `${plural(r.feeds.length, "podcast")} in that list.` }),
        el("div", { className: "mu-lines" }, ...r.feeds.map((x, i) => el("label", { className: "mu-line" }, boxes[i], el("span", {}, el("b", { text: x.title || x.feed }), el("small", { text: x.feed }))))),
        el("div", { className: "mu-modal-row" }, el("button", { type: "button", className: "mu-play wide", text: "Follow the chosen", onclick: async () => {
          for (let i = 0; i < r.feeds.length; i++) if (boxes[i].checked) await ask({ do: "podcastFollow", url: r.feeds[i].feed }).catch(fail);
          ask({ do: "podcasts" }).then((p) => { podcasts = p.feeds; close(); chip = "podcasts"; drawSide(whole(lib)); });
        } })));
    }, fail);
  }, fail) });
  // search the directory by name; only when asked, and only the words are sent
  const results = el("div", { className: "mu-lines" });
  const term = el("input", { type: "search", className: "mu-name", placeholder: "Or search by name", ariaLabel: "Search podcasts by name",
    onkeydown: (k) => {
      if (k.key !== "Enter") return;
      k.stopPropagation();
      if (!term.value.trim()) return;
      results.replaceChildren(el("p", { className: "mu-modal-note", text: "Searching…" }));
      ask({ do: "podcastSearch", term: term.value }).then((r) => {
        results.replaceChildren(...(r.found.length ? r.found.map((x) => el("button", { type: "button", className: "mu-line", onclick: () => follow(x.feed) }, el("span", {}, el("b", { text: x.title }), el("small", { text: x.author })))) : [el("p", { className: "mu-modal-note", text: "Nothing found." })]));
      }, (e) => results.replaceChildren(says(el("p", { className: "mu-modal-note" }), e)));
    } });
  body.append(url, term, results, el("div", { className: "mu-modal-row" }, opml, el("button", { type: "button", className: "mu-btn", text: "Follow", onclick: () => url.value.trim() && follow(url.value.trim()) })));
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Follow a podcast" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Follow a podcast" }), round("Close", "x", close)), body));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); if (e.key === "Enter" && e.target === url && url.value.trim()) follow(url.value.trim()); });
  page.append(modal);
  url.focus();
}

function albumView() {
  const { id } = view;
  return listing((l) => { const a = l.albums.find((x) => x.id === id);
    return a && { kind: "Album", keep: `a/${a.id}`, title: a.title, art_: a.art, ids: a.tracks, by: a.artist || "Unknown artist", facts: ` · ${[a.year, plural(a.tracks.length, "song"), minutes(a.ms)].filter(Boolean).join(" · ")}` }; }, "That album is not here any more.");
}
function playlistView() {
  const { id } = view;
  return listing((l) => { const p = l.playlists.find((x) => x.id === id);
    return p && { kind: "Playlist", keep: `p/${p.id}`, title: p.name, art_: artsOf(l, p.tracks), ids: p.tracks, list: p, facts: plural(p.tracks.length, "song") }; }, "That playlist is not here any more.");
}
function artistView() {
  const mine = view, { id } = view;
  let times = {}, asked = "";
  const body = listing((l) => { const a = l.artists.find((x) => x.id === id);
    if (!a) return null;
    if (l.listened && asked !== (asked = a.tracks.join())) ask({ do: "timesPlayed", tracks: a.tracks }).then((t) => { times = t; if (view === mine && page?.isConnected) drawMain(); }, () => {}); // only what stands first: without it every song is there all the same
    const own = new Set(a.tracks), all = songs(), n = (t) => times[t] ?? 0;
    const top = a.tracks.filter((t) => n(t) && all.has(t)).sort((x, y) => n(y) - n(x)).slice(0, 5);
    const from = { name: `Most played of ${a.name}`, to: { kind: "artist", id, top: true } };
    const albums = l.albums.filter((b) => b.tracks.some((t) => own.has(t))).sort((x, y) => (y.year ?? 0) - (x.year ?? 0));
    const parts = [
      top.length > 0 && headPart("Most played"),
      top.length > 0 && { ...tablePart(top.map((t, i) => { const s = all.get(t); return { key: t, title: s.title, sub: plural(n(t), "time"), art: s.art, ms: s.ms, play: () => play(top, i, from), more: (b) => lists.ofSong(b, t) }; })), name: "top" },
      shelfPart("Albums", albums.map((b) => listCard(b.id, albumItem(b), b.tracks, { kind: "album", id: b.id }))),
      (top.length > 0 || albums.length > 0) && headPart("Songs")];
    return { parts, kind: "Artist", title: a.name, art_: artOf(l, a.tracks), ids: a.tracks, facts: `${plural(a.albums, "album")} · ${plural(a.tracks.length, "song")}` }; }, "That artist is not here any more.");
  return body;
}
const headPart = (text) => ({ name: `h:${text}`, draw: () => el("h2", { className: "mu-part", text }) });

// What the person listened to: this month, a year, or ever. From their own devices alone (History)
const listenedIn = (when) => {
  const d = new Date(), at = (y, m) => Date.UTC(y, m, 1) / 1000;
  return when === "month" ? { from: at(d.getUTCFullYear(), d.getUTCMonth()) } : when === "ever" ? {} : { from: at(when, 0), until: at(when + 1, 0) };
};
const askListening = (when) => ask({ do: "listening", ...listenedIn(when) }).then((r) => {
  const known = new Set(far.map((s) => s.id)), more = r.songs.filter((s) => !known.has(s.id));
  if (more.length) far = [...far, ...more];
  return r;
});
const LISTENING = { name: "Most played", to: { kind: "listening" } };
const playMost = () => askListening("month").then((r) => (r.tracks.length ? r : askListening("ever"))).then((r) => (r.tracks.length ? play(r.tracks.map(([t]) => t), 0, LISTENING) : show(LISTENING.to)), fail);
function listeningView() {
  const mine = view, body = el("div");
  const year = new Date().getUTCFullYear();
  let when = "month", r = null;
  const read = (to) => { when = to; draw(); askListening(to).then((x) => { if (view !== mine || when !== to) return; r = x; draw(); markNow(); }, fail); };
  const draw = () => {
    const first = r?.first ? new Date(r.first * 1000).getUTCFullYear() : year;
    const times = [["month", "This month"], ...Array.from({ length: Math.min(year - first + 1, 6) }, (_, i) => [year - i, String(year - i)]), ["ever", "Ever"]];
    const all = songs(), top = (r?.tracks ?? []).filter(([t]) => all.has(t)), ids = top.map(([t]) => t);
    const l = whole(lib), sung = new Map(ids.map((t) => all.get(t)).reverse().map((s) => [s.artist, s]));
    const artists = (r?.artists ?? []).map(([name, n]) => {
      const own = l.artists.find((a) => a.name === name), rec = sung.get(name)?.record;
      const to = own ? { kind: "artist", id: own.id } : rec ? { kind: "maker", source: rec.source, name: rec.by || name } : null;
      return to && card(`artist:${name}`, { name, sub: plural(n, "time"), art: own ? artOf(l, own.tracks) : sung.get(name)?.art }, () => show(to), true);
    }).filter(Boolean);
    fill(body, [
      { name: "head", draw: () => webHead("From what you played", "Your listening", undefined, [""]), again: (n) => { n.querySelector(".by").textContent = r ? [plural(r.plays, "song"), minutes(r.minutes * 60_000), plural(r.days, "day")].join(" · ") : "\u00a0"; } },
      { name: "when", of: [times, when], draw: () => el("div", { className: "mu-chips mu-when" }, ...times.map(([k, text]) => el("button", { type: "button", className: `mu-chip${k === when ? " on" : ""}`, ariaPressed: String(k === when), text, onclick: () => read(k) }))) },
      { name: "actions", of: ids, draw: () => el("div", { className: "mu-actions" }, bigPlay(() => ofList(ids, LISTENING.to)(), () => play(ids, 0, LISTENING), !ids.length),
        ids.length ? round("Add these songs to a playlist", "plus", (e) => lists.addTo(e.currentTarget, ids, ids.map((t) => all.get(t)).filter((s) => s.record))) : null) },
      shelfPart("Artists", artists),
      ids.length > 0 && headPart("Songs"),
      ids.length > 0 && tablePart(top.map(([t, n], i) => { const s = all.get(t); return { key: t, title: s.title, sub: `${s.artist || "Unknown artist"} · ${plural(n, "time")}`, art: s.art, ms: s.ms, play: () => play(ids, i, LISTENING), soon: s.record ? soonOf(s.record, { id: s.song }) : null, more: (b) => lists.ofSong(b, t) }; })),
      r && !ids.length && { name: "none", of: r.paused, draw: () => el("p", { className: "mu-empty", text: r.paused ? "What you listen to is not kept: turn it on in Music's settings." : "Nothing here yet: a song counts once you heard half of it." }) }]);
  };
  body.__again = draw;
  read("month");
  return body;
}
// the sidebar's library as a page (a phone)
const libraryView = () => libraryPanel();
function songsView() {
  return listing((l) => ({ kind: "Library", keep: "all", title: "Songs", art_: artOf(l, l.songs.map((s) => s.id)), ids: l.songs.map((s) => s.id), facts: plural(l.songs.length, "song") }));
}
// What the words typed find: the person's own at once, then what the catalogues
// answer, joined with it: an album or artist that is in the library already
// stands once, as the person's own. What stands stays until the new is here.
const search = { turn: 0, sources: null, names: [], items: [] };
// "Your music": the words stay on this device, no catalogue is asked. Kept on this device
let ownNow = false;
const OWN = "commonty.music.own";
const ownOnly = () => { try { return localStorage.getItem(OWN) === "1"; } catch { return ownNow; } };
function searchIn(own) {
  ownNow = own;
  try { if (own) localStorage.setItem(OWN, "1"); else localStorage.removeItem(OWN); } catch { /* this run only */ }
  if (view.kind === "search" && page?.isConnected) drawMain(whole(lib), true);
}
function scope(then) {
  const one = (text, own) => el("button", { type: "button", className: `mu-chip${ownOnly() === own ? " on" : ""}`, ariaPressed: String(ownOnly() === own), text, onclick: () => { searchIn(own); then?.(); } }); // one of two, lit
  return el("div", { className: "mu-chips mu-scope", role: "group", ariaLabel: "Search in" }, one("Everything", false), one("Your music", true));
}
function searchView(l) {
  const body = el("div", { className: "mu-results" }, el("div", { className: "own" }), el("div", { className: "records", ariaLive: "polite" }));
  search.items = [];
  fillSearch(body, l);
  const all = el("div", {}, scope(), body);
  all.__again = (now) => { fillOwn(body, now); fillFound(body, now); };
  return all;
}

function fillSearch(body = page.querySelector(".mu-results"), l = whole(lib)) {
  const own = fillOwn(body, l);
  const words = query;
  const mine = search.turn = Math.max(search.turn + 1, Date.now());
  const here = () => mine === search.turn && view.kind === "search" && page?.isConnected;
  const list = body.lastChild;
  const none = () => el("p", { className: "mu-empty", text: `Nothing found for “${words}”.` });
  if (ownOnly()) { list.classList.remove("old"); search.items = []; if (!fillFound(body, l) && !own()) list.replaceChildren(none()); return; }
  const got = new Map();
  if (search.items.length) list.classList.add("old");
  const short = /^[ -~]$/.test(words); // one letter is only for the suggestions (`Shelf::search`): nothing was looked for
  if (list.querySelector(":scope > .mu-empty")) list.replaceChildren(); // said of the words before
  fillFound(body, l);
  const draw = (last) => {
    const items = [...got.values()].flatMap((r) => r.items);
    if (!items.length && !last) return;
    search.items = items;
    const some = fillFound(body, whole(lib));
    if (!some) list.replaceChildren(own() || short ? "" : [...got.values()].some((r) => r.late) ? el("p", { className: "mu-empty", text: "The free catalogue did not answer. Your own music is searched all the same." }) : none());
    list.classList.remove("old");
  };
  const sources = search.sources ? Promise.resolve(search.sources)
    : ask({ do: "catalogueSuggest", words: "" }).then((r) => (search.sources = [...new Set(r.genres.map((g) => g.source))]));
  // what this device has of these words, then the source itself
  sources.then((all) => Promise.all(all.map(async (source) => {
    for (const kept of [true, false]) {
      const r = await ask({ do: "catalogueSearch", source, words, turn: mine, kept }).catch(() => ({ items: [], late: true }));
      if (!here()) return;
      if (r.items.length || !kept) got.set(source, r.items.length ? r : { ...r, items: got.get(source)?.items ?? [] });
      draw(false);
    }
  }))).then(() => { if (here()) draw(true); }, () => { if (here()) draw(true); });
}

// the words as typed, else the names the suggestions found (a wrong letter)
const typedIn = (...x) => { const q = query.toLowerCase(); return x.some((s) => (s || "").toLowerCase().includes(q)); };
const ownOf = (list, exact, kind) => { const e = list.filter(exact); return e.length ? e : list.filter((x) => search.names.some((n) => !n.source && n.kind === kind && n.id === x.id)); };
// a name as two sources may write it: without its accents, signs and capitals
const plain = (s) => (s || "").normalize("NFKD").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

// Albums and artists: the library's, what was saved, and what the catalogues answered, each once. Whether there are any
function fillFound(body, l) {
  const albums = ownOf(l.albums, (a) => typedIn(a.title, a.artist), "album");
  const artists = ownOf(l.artists, (a) => typedIn(a.name), "artist");
  const had = new Set(albums.map((a) => `${plain(a.title)}\n${plain(a.artist)}`)), of = new Set(artists.map((a) => plain(a.name)));
  const all = [...new Map([...(ownOnly() ? [] : search.items), ...l.saved.filter((r) => typedIn(r.title, r.by))].reverse().map((r) => [`${r.source}/${r.id}`, r])).values()];
  const records = all.filter((r) => !had.has(`${plain(r.title)}\n${plain(r.by)}`));
  const makers = [...new Map(all.filter((r) => typedIn(r.by) && !of.has(plain(r.by))).reverse().map((r) => [plain(r.by), r])).values()].reverse();
  const cards = [...albums.map((a) => listCard(a.id, albumItem(a), a.tracks, { kind: "album", id: a.id })), ...records.map(recordCard)];
  const parts = [
    cards.length > 0 && { name: "title", draw: () => el("h2", { className: "mu-h2", text: "Albums" }) },
    cards.length > 0 && { name: "cards", draw: () => el("div", { className: "mu-cards all" }), again: (n) => fill(n, cards) },
    shelfPart("Artists", [...artists.map((a) => listCard(a.id, { name: a.name, sub: plural(a.tracks.length, "song"), art: artOf(l, a.tracks) }, a.tracks, { kind: "artist", id: a.id }, true)),
      ...makers.map((r) => card(`maker:${r.source}/${plain(r.by)}`, { name: r.by, sub: "Artist", art: r.art }, () => show({ kind: "maker", source: r.source, name: r.by }), true))]),
  ].filter(Boolean);
  if (parts.length) fill(body.lastChild, parts); else if (!body.lastChild.querySelector(":scope > .mu-empty")) body.lastChild.replaceChildren();
  markNow();
  return parts.length > 0;
}

// the person's own songs and playlists
function fillOwn(body, l) {
  const songs_ = ownOf(l.songs, (s) => typedIn(s.title, s.artist, s.album), "song");
  const lists = ownOf(l.playlists, (p) => typedIn(p.name), "playlist");
  const ids = songs_.map((s) => s.id);
  const parts = [
    songs_.length > 0 && { name: "songs", draw: () => el("section", {}, el("h2", { className: "mu-h2", text: "Your songs" }), table([])),
      again: (n) => fillRows(n.querySelector("table"), songs_.slice(0, 50).map((s, i) => ({ key: s.id, title: s.title, sub: s.artist, art: s.art, ms: s.ms, play: () => play(ids, i) }))) },
    shelfPart("Your playlists", lists.map((p) => listCard(p.id, { name: p.name, sub: plural(p.tracks.length, "song"), art: artsOf(l, p.tracks) }, p.tracks, { kind: "playlist", id: p.id }))),
  ].filter(Boolean);
  fill(body.firstChild, parts);
  markNow();
  return () => parts.length > 0;
}

// at each letter: the results behind the suggestions follow the words
function typed(text) {
  query = text.trim();
  search.names = [];
  if (lib && query && view.kind === "search") return fillSearch();
  if (!query && view.kind !== "search") return;
  view = { kind: query ? "search" : "home" };
  if (!lib) return; // drawn once the library is open
  drawSide(whole(lib));
  drawMain();
}
const remember = (words) => ask({ do: "catalogueRecent", op: "add", words }).catch(() => {}); // the search went on; under Recent errors
function searchFor(words) {
  const f = document.querySelector("c-header")?.searchField;
  if (f) f.value = words;
  if (words !== query || view.kind !== "search") typed(words);
  remember(words);
}

// a suggestion's own play, and where it opens; a name of the library has no source
function playName(n) {
  if (n.kind === "album" && n.source) return () => { remember(n.title); playRecord(n); };
  if (n.kind === "song") return () => chooseName(n);
  const from = n.kind === "album" ? lib?.albums.find((x) => x.id === n.id) : n.kind === "playlist" ? lib?.playlists.find((x) => x.id === n.id) : null;
  return from?.tracks.length ? () => { remember(n.title); play(from.tracks, 0, { name: n.title, to: { kind: n.kind, id: n.id } }); } : null;
}
function chooseName(n) {
  if (n.kind === "search") return searchFor(n.title);
  remember(n.title);
  if (n.kind === "song") return play(lib.songs.map((s) => s.id), lib.songs.findIndex((s) => s.id === n.id), ALL);
  if (n.kind === "artist" && n.source) return show({ kind: "maker", source: n.source, name: n.title });
  if (n.source) return show({ kind: "record", source: n.source, id: n.id, found: n });
  return show({ kind: n.kind, id: n.id });
}
const sugs = suggestions({ here: () => Boolean(page?.isConnected), opened: () => Boolean(page?.isConnected && lib), ask, cover, typed, ownOnly, scope, choose: chooseName, play: playName, search: searchFor,
  names: (words, found) => {
    if (words.trim() !== query) return;
    search.names = found;
    const body = page.querySelector(".mu-results");
    if (body && !body.firstChild.childElementCount) { fillOwn(body, whole(lib)); fillFound(body, whole(lib)); }
  },
  genre: (g) => show({ kind: "row", source: g.source, key: g.key, title: g.title }) });

// ---- the bar

// the row of the song (or episode, or file) playing is the one lit, whichever the list was drawn at;
// its number's place is a pause button while it sounds
const nowId = () => {
  const p = status?.podcast;
  if (p?.record) return `${p.record.source}/${p.record.id}/${p.record.song}`;
  return p ? p.key || p.episode : status?.track;
};
function markNow() {
  const id = nowId();
  // the rows of the song that plays, and those marked before: a press does not go through a long list
  for (const row of page?.querySelectorAll(`.mu-table tbody tr:is(.now, .playing${id ? `, [data-id="${CSS.escape(id)}"]` : ""})`) ?? []) {
    const now = row.dataset.id === id;
    const sounding = now && Boolean(status?.playing);
    row.classList.toggle("now", now);
    row.classList.toggle("playing", sounding);
    const b = row.querySelector(".mu-pc");
    const label = `${sounding ? "Pause" : "Play"} ${b?.dataset.label}`;
    if (b && b.ariaLabel !== label) b.ariaLabel = label;
  }
  for (const c of page?.querySelectorAll(".mu-card.plays") ?? []) {
    const sounding = Boolean(status?.playing && c.__is?.());
    c.classList.toggle("playing", sounding);
    const b = c.lastChild, label = `${sounding ? "Pause" : "Play"} ${b.dataset.label}`;
    if (b.ariaLabel !== label) b.ariaLabel = label;
  }
  page?.querySelector(".mu-actions .mu-play")?.__mark();
  readyShown();
}

// left of every song: its number and a play button, on the song that sounds a pause button;
// one press does what it says
function numCell(n, label, onPlay) {
  const b = el("button", { type: "button", className: "mu-pc", /* a row's own play button: no kit part sits inside a table row */ tabIndex: -1, dataset: { label }, ariaLabel: `Play ${label}`,
    onclick: (e) => { e.stopPropagation(); if (b.closest("tr")?.classList.contains("now")) toggle(); else onPlay(); } },
    icon("play"), icon("pause"));
  return el("td", { className: "n" }, el("span", { className: "num", text: String(n ?? "") }), b);
}

// why nothing plays, when no sound output opened: shown on the player until a song plays
let outputError = "";
// the bar is drawn again and again while it plays: one error is one failure
let barFailure = null;
const barError = (e) => (barFailure = barFailure?.text === String(e) ? barFailure : failure(e));

// how often a control was pressed: an answer to a look begun before the last press is old
let presses = 0;
// controls not answered yet, and how many have been
let controlling = 0, told = 0;
// what the controls ask of the app: the speaker when one is played to
function control(op, more = {}) {
  if (op === "next" || op === "previous" || op === "jump") noJump(); // it was for the song before
  const mine = ++presses;
  const send = () => castTo
    ? (op === "next" || op === "previous" ? ask({ do: "castStart", advance: op })
      : op === "seek" ? ask({ do: "castDo", op: "seek", ms: more.ms })
      : op === "play" || op === "pause" ? ask({ do: "castDo", op })
      : ask({ do: "control", op, ...more })).then(() => ask({ do: "status" }))
    : ask({ do: "control", op, ...more });
  // a song still starting would play on over it: sent after that, and not at all if another was pressed since
  const after = () => { const of = newest; waiting++; return begun.then(() => { waiting--; return of === newest ? send() : ask({ do: "status" }); }); };
  controlling++;
  const over = () => { controlling--; told++; };
  const done = starting ? after() : send();
  done.then(over, over);
  const take = (n) => { if (mine === presses) { status = jumpTo === null ? n : { ...n, ms: jumpTo }; drawBar(); } }; // an arrow pressed since goes on from where it is
  return done.then(take, (e) => { fail(e); return ask({ do: "status" }).then(take, () => {}); }); // the player is asked again within the second
}
// Play and Pause: shown at once, then asked; what the app says after stands
function toggle() {
  if (!status) return;
  const op = status.playing ? "pause" : "play";
  status = { ...status, playing: !status.playing };
  drawBar();
  return control(op);
}

// the bar is built when what it shows changes (the song, a panel, the speaker) and only
// updated in place otherwise: the button under the pointer is never replaced by a new one
let barShape = "";
let barBits = null;
// what the open player shows of the song (hub.js)
const around = hub({ ask, status: () => status, library: () => whole(lib), songs, fill, cover, lead: (x, c) => lead(x, c), round, recordCard, albumCard: (a) => listCard(a.id, albumItem(a), a.tracks, { kind: "album", id: a.id }),
  play, playRecord, jump: (at) => control("jump", { at }), seek: (ms) => control("seek", { ms }), clock, keep: (b) => keepPlaying(b), close: () => openPlayer(false), open: (v) => show(v) });
// the player over the page: a press in the bar beside the names and the cover opens it, and closes it again;
// those lead to their own pages
let open = false;
function openPlayer(on) { open = on; panel = null; barShape = ""; drawBar(); if (page) page.querySelector(on ? ".mu-down" : ".mu-up")?.focus(); }
// where the names in the player lead: the maker's page and the record's, each { name, to }
function names(s, cur) {
  const p = s?.podcast;
  if (p?.record) return { by: { name: p.show, to: { kind: "maker", source: p.record.source, name: p.show } }, of: p.record.title ? { name: p.record.title, to: { kind: "record", source: p.record.source, id: p.record.id } } : null };
  if (p?.feed) return { by: { name: p.show, to: { kind: "podcast", id: p.feed } } };
  // the item or the album it was started from, and what else there is of its maker where it is from
  const [at, id] = p?.key?.split("\n") ?? [], from = s?.from?.to ? s.from : null;
  if (at === "archive") {
    const item = { name: from?.to.kind === "archiveitem" ? from.name : p.show, to: { kind: "archiveitem", id } };
    return { of: item, by: p.show && p.show !== item.name ? { name: p.show, to: { kind: "archive", words: p.show } } : null };
  }
  if (p) return { of: from?.to.kind === "serveralbum" ? from : null, by: p.show && servers.some((v) => v.id === at) ? { name: p.show, to: { kind: "server", id: at, query: p.show } } : null };
  if (!cur) return {};
  const l = whole(lib);
  const has = (x) => x.tracks.includes(s.track);
  const artist = l.artists.find((a) => a.name === cur.artist && has(a)) ?? l.artists.find(has);
  const album = l.albums.find(has);
  return { by: artist && { name: cur.artist, to: { kind: "artist", id: artist.id } }, of: album && { name: album.title, to: { kind: "album", id: album.id } } };
}
// the list the song was started from: a playlist by the name it has now, and none that is gone
function fromOf(s) {
  const f = s?.from;
  if (!f?.to || !f.name) return null;
  if (f.to.kind !== "playlist") return f;
  const p = whole(lib).playlists.find((x) => x.id === f.to.id);
  return p ? { ...f, name: p.name } : null;
}
// the song that plays, to a playlist: one of the library or of a record
function keepPlaying(button) {
  const p = status?.podcast, r = p?.record;
  if (!r) return lists.addTo(button, [status.track]);
  const f = freeOf({ kind: "album", source: r.source, id: r.id, title: r.title, by: r.by, art: p.art }, { id: r.song, title: p.title, by: p.show, seconds: p.seconds ?? (status.length ? status.length / 1000 : null) });
  return lists.addTo(button, [f.id], [f]);
}
const lead = (x, className) => el("button", { type: "button", className: `mu-lead ${className}`, text: x.name, title: x.name, onclick: () => show(x.to) }); // a name in the text, not a button's look
let seeking = false;
// a symbol with its name; `pressed` true or false: one that stays on, shown by its colour and a dot
function sym(label, name, className, disabled, onclick, pressed = null) {
  const b = round(label, name, onclick, className, disabled);
  if (pressed !== null) b.pressed = pressed;
  return b;
}
// how loud, of 100, as this device has it; `before`: where it was when it was silenced
const LOUD = "commonty.music.volume";
const keptVolume = () => { try { const v = Number(localStorage.getItem(LOUD) ?? 100); return v >= 0 && v <= 100 ? Math.round(v) : 100; } catch { return 100; } };
let volume = keptVolume(), before = volume || 100;
const tellVolume = () => ask({ do: "control", op: "volume", to: volume });
function setVolume(to) {
  if (to) before = to;
  volume = to;
  try { localStorage.setItem(LOUD, String(to)); } catch { /* this run only */ }
  tellVolume().catch(fail);
  const at = page?.querySelector(".mu-loud"), mute = at?.querySelector("c-iconbutton");
  if (!at) return;
  const slider = at.querySelector("c-slider");
  if (slider.value !== to) slider.value = to;
  if (mute.icon !== (to ? "sound" : "mute")) at.replaceChild(muteButton(), mute);
}
const muteButton = () => sym(volume ? "Mute" : "Unmute", volume ? "sound" : "mute", "mu-mute", false, () => { const held = page.querySelector(".mu-mute")?.contains(document.activeElement); setVolume(volume ? 0 : before); if (held) page.querySelector(".mu-mute")?.focus(); });
const loud = () => el("div", { className: "mu-loud" }, muteButton(), el("c-slider", { bare: true, label: "Volume", value: volume, format: (v) => `${v}%`, oninput: (e) => setVolume(e.detail) }));
// the open player on the whole screen; the same press or Esc leaves it
function fullScreen() {
  if (document.fullscreenElement) return document.exitFullscreen().catch(fail);
  if (!open) openPlayer(true);
  return document.documentElement.requestFullscreen().catch(fail);
}
document.addEventListener("fullscreenchange", () => { if (page?.isConnected) drawBar(); });
// a button of the bar held down stays where it is until it is let go of: a new one in its place
// (another song began, a radio found more) would lose the press
let pressing = false;
function holdBar() {
  pressing = true;
  letGo(() => { pressing = false; if (page?.isConnected) drawBar(); });
}
// `then` once the pointer is let go of, after its click
function letGo(then) {
  const over = () => { removeEventListener("pointerup", over, true); removeEventListener("pointercancel", over, true); setTimeout(then); };
  addEventListener("pointerup", over, true);
  addEventListener("pointercancel", over, true);
}
// when the music stops by itself: after some minutes, or at the end of what plays
const sleepName = () => {
  const s = status?.sleep;
  if (!s) return "Sleep timer";
  if (s.at) return `Sleep timer: end of the ${s.at}`;
  const m = Math.max(1, Math.ceil(s.left / 60000));
  return `Sleep timer: ${m} minute${m === 1 ? "" : "s"} left`;
};
function sleepMenu(button) {
  const at = (label, how) => ({ label, onpick: () => control("sleep", how) });
  menu(button, [status?.sleep && at("Turn off", { at: "off" }), ...[15, 30, 45, 60, 90].map((m) => at(`${m} minutes`, { minutes: m })), at("End of the song", { at: "song" }), at("End of the album", { at: "album" })]);
}
// how fast episodes are said, at their own pitch: this device's, for all of them
const SPEEDS = [50, 80, 100, 120, 150, 180, 200, 250, 300], times = (s) => `${s / 100}×`;
function speedMenu(button) {
  menu(button, SPEEDS.map((s) => ({ label: times(s), checked: s === (status?.speed ?? 100), onpick: () => {
    if (status) { status = { ...status, speed: s }; drawBar(); }
    ask({ do: "sound", speed: s }).catch(fail);
  } })));
}
function drawBar() {
  const bar = page?.querySelector(".mu-bar");
  if (!bar) return;
  markNow();
  const s = status;
  const cur = s?.podcast ? { title: s.podcast.title, artist: s.podcast.show, art: s.podcast.art ?? null, lyrics: false } : s?.track ? songs().get(s.track) : null;
  const playing = Boolean(s?.playing);
  // a song no longer in the library: the bar is empty, unless it still sounds
  const on = Boolean(cur || (s?.track && playing));
  if (!on || (panel === "lyrics" && !cur?.lyrics)) panel = null;
  if (!on) open = false;
  bar.classList.toggle("open", open);
  page.classList.toggle("opened", open);
  for (const under of page.querySelectorAll(".mu-body, .mu-tabs")) under.inert = open;
  const full = Boolean(document.fullscreenElement);
  const { by, of } = on ? names(s, cur) : {}, from = on ? fromOf(s) : null, at = of ?? by; // `at`: where the title leads
  const shape = JSON.stringify([on, cur?.title, cur?.artist, cur?.art, by, of, from, Boolean(cur?.lyrics), s?.track, s?.at, Math.min(2, s?.queue?.length ?? 0), open || panel === "queue" ? s?.order?.map((i) => s.queue[i]) : 0, Boolean(s?.length), panel, open, full, s?.shuffle, s?.repeat, s?.podcast?.feed ? s.speed : 0, sleepName(), castTo, String(s?.error || outputError || "")]);
  if ((shape !== barShape && !pressing) || !bar.firstChild || !bar.contains(barBits?.big)) {
    barShape = shape;
    const big = el("button", { type: "button", className: "mu-ctl big", ariaLabel: "Play", disabled: !on, onclick: () => toggle() });
    const t1 = el("span", { text: "" });
    const t2 = el("span", { text: "" });
    const seek = el("input", { type: "range", className: "mu-seek", min: 0, max: 1000, value: 0, ariaLabel: "Position", disabled: !on || !s?.length,
      onpointerdown: () => { seeking = true; }, onchange: () => { seeking = false; control("seek", { ms: Math.round((seek.value / 1000) * (status?.length ?? 0)) }); } });
    // the next song of the same record: its cover stays
    const art_ = cur?.art ?? null;
    const pic = !cur ? null : art_ && barBits?.art === art_ && barBits.pic ? barBits.pic : cover((s.podcast?.feed ? by : of)?.name ?? cur.title, art_); // the initials of what it is from, as on its page
    barBits = { big, t1, t2, seek, playing: null, art: art_, pic };
    // a button in hand by the keyboard is so in the new bar too
    const named = (b) => b.ariaLabel || b.textContent, kind = (b) => (b.closest("c-iconbutton") ?? b).className;
    const held = bar.contains(document.activeElement) && document.activeElement.matches("button, input") ? [kind(document.activeElement), named(document.activeElement)] : null;
    bar.replaceChildren(
      el("div", { className: "mu-now" }, on ? el("button", { type: "button", className: "mu-up", ariaLabel: open ? "Close the player" : "Open the player", ariaExpanded: String(open), onclick: () => openPlayer(!open) }) : null,
        pic, // under `mu-up`: a press on it opens the player
        on && (s?.podcast ? s.podcast.record?.song : cur) ? round("Add this song to a playlist", "plus", (e) => keepPlaying(e.currentTarget), "mu-keep") : null,
        el("span", {}, el("b", {}, at && cur ? lead({ name: cur.title, to: at.to }, "title") : cur?.title ?? (on ? "A song no longer in your music" : "Nothing playing")), el("small", {}, by?.name ? lead(by, "by") : cur ? cur.artist || "Unknown artist" : ""), of ? lead(of, "of") : null,
          from ? el("small", { className: "mu-from-line", title: `Playing from ${from.name}` }, "Playing from ", lead(from, "from")) : null)),
      el("div", { className: "mu-mid" },
        el("div", { className: "mu-ctls" }, 
          sym("Shuffle", "shuffle", "mu-order", !on || !(s?.queue?.length > 1), () => control("shuffle", { on: !status?.shuffle }), Boolean(s?.shuffle)),
          sym("Previous", "previous", "mu-ctl2", !on, () => control("previous")), big, sym("Next", "next", "mu-ctl2", !on, () => control("next")),
          sym({ one: "Repeat one", all: "Repeat all" }[s?.repeat] ?? "Repeat", s?.repeat === "one" ? "repeat-one" : "repeat", "mu-order", !on || !s?.queue?.length,
            () => control("repeat", { mode: { off: "all", all: "one" }[status?.repeat ?? "off"] ?? "off" }), on && Boolean(s.repeat) && s.repeat !== "off")),
        el("div", { className: "mu-prog" }, t1, seek, t2)),
      el("div", { className: "mu-right" },
        s?.podcast?.feed ? null : sym("Lyrics", "lyrics", "mu-tab", !cur?.lyrics, () => togglePanel("lyrics"), panel === "lyrics"),
        sym("Queue", "queue", "mu-tab", !on || !s?.queue?.length, () => togglePanel("queue"), panel === "queue"),
        // in the place of the lyrics, which an episode has none of
        !castTo && s?.podcast?.feed ? el("button", { type: "button", className: "mu-speed", ariaLabel: `Speed ${times(s.speed ?? 100)}`, title: "Speed", text: times(s.speed ?? 100), onclick: (e) => speedMenu(e.currentTarget) }) : null, // the number is its sign
        castTo ? null : sym(sleepName(), "clock", "mu-sleep", !on, (e) => sleepMenu(e.currentTarget), Boolean(s?.sleep)),
        sym(castTo ? `Plays on ${castTo}` : "Where it plays", "speaker", "mu-out", false, (e) => speakerMenu(e.currentTarget), castTo ? true : null),
        castTo ? el("span", { className: "mu-castto", text: castTo }) : loud(),
        sym(full ? "Leave full screen" : "Full screen", "full", "mu-full", !on, fullScreen, full)),
      ...(s?.error || outputError ? [says(el("p", { className: "mu-error", role: "alert" }), barError(s?.error || outputError))] : []));
    carry(bar);
    if (held) {
      const alike = [...bar.querySelectorAll("button, input")].filter((b) => kind(b) === held[0]);
      (alike.find((b) => named(b) === held[1]) ?? (alike.length === 1 ? alike[0] : alike.find((b) => named(b).split(" ")[0] === held[1].split(" ")[0])))?.focus(); // Repeat, by its new name
    }
    drawPanel();
    around.show(page.querySelector(".mu-hub"), open ? { cur, by, of, from, at } : null);
  }
  around.tick();
  // what changes every second, in place
  const { big, t1, t2, seek } = barBits;
  if (barBits.playing !== playing) { barBits.playing = playing; big.ariaLabel = playing ? "Pause" : "Play"; big.replaceChildren(icon(playing ? "pause" : "play")); page.querySelector(".mu-panel-over")?.classList.toggle("playing", playing); }
  // the words in place, not a new node each second: all that watches the page's nodes would look at it again
  for (const [t, ms] of [[t1, s?.ms], [t2, s?.length]]) { const now = on ? clock(ms) : ""; if (t.firstChild) { if (t.firstChild.data !== now) t.firstChild.data = now; } else t.append(now); }
  if (!seeking) {
    seek.value = String(on && s.length ? Math.round((s.ms / s.length) * 1000) : 0);
    seek.style.setProperty("--p", `${on && s.length ? Math.min(100, (s.ms / s.length) * 100) : 0}%`);
  }
}

// several presses of an arrow, or one held down, are one jump
let jumpTo = null;
let jumping = 0;
function noJump() { clearTimeout(jumping); jumpTo = null; }
function jumpBy(ms) {
  if (!status?.track || !status.length) return;
  jumpTo = Math.max(0, Math.min(status.length - 1000, (jumpTo ?? status.ms) + ms));
  status = { ...status, ms: jumpTo };
  drawBar();
  clearTimeout(jumping);
  jumping = setTimeout(() => { const to = jumpTo; control("seek", { ms: to }).then(() => { if (jumpTo === to) jumpTo = null; }); }, 200);
}
// The keys. A keyboard's own media keys work wherever in Commonty one is; Space, the arrows left and
// right (5 seconds) and up and down (the songs) on Music's page, unless what has the focus takes them
// (a keyboard's one key for play and pause comes as MediaPlay)
const MEDIA = { MediaPlayPause: "toggle", MediaPlay: "toggle", MediaPause: "pause", MediaStop: "pause", MediaTrackNext: "next", MediaTrackPrevious: "previous" };
function keyed(e) {
  if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return false;
  const op = MEDIA[e.key];
  if (op) { if (!status?.track || e.repeat) return Boolean(status?.track); if (op === "toggle") toggle(); else control(op); return true; }
  if (![" ", "ArrowLeft", "ArrowRight", "ArrowDown", "ArrowUp"].includes(e.key)) return false;
  const at = e.target.closest ? e.target : document.body; // a key can come to the document itself
  if (!page?.isConnected || e.shiftKey || document.querySelector("[aria-modal=true], dialog[open], .c-layer") || at.closest("input:not(.mu-seek), textarea, select, [contenteditable], [role=listbox], [role=menu]")) return false;
  if (e.key === " ") {
    // a button the keyboard stands on is pressed by it, as everywhere
    if (!status?.track || at.closest("button, a")?.matches(":focus-visible")) return false;
    if (!e.repeat) toggle();
    return true;
  }
  if (e.key === "ArrowLeft" || e.key === "ArrowRight") { if (!status?.track || at.closest("[role=tablist], [role=radiogroup]")) return false; jumpBy(e.key === "ArrowLeft" ? -5000 : 5000); return true; }
  const row = e.key === "ArrowDown" || e.key === "ArrowUp" ? at.closest(".mu-table tbody tr") : null;
  const to = e.key === "ArrowDown" ? row?.nextElementSibling : row?.previousElementSibling;
  to?.focus();
  return Boolean(to);
}

// Queue and Lyrics: a press on the one open, a press anywhere outside it, and Esc close it. A press
// on the page under it does that alone: it plays and opens nothing (the bar's controls do as ever)
function togglePanel(name) { panel = panel === name ? null : name; barShape = ""; drawBar(); }
document.addEventListener("pointerdown", (e) => {
  if (!panel || !page?.isConnected || e.target.closest?.(".mu-panel-over, .mu-tab, .c-layer")) return;
  panel = null;
  barShape = "";
  drawBar();
  if (!e.target.closest?.(".mu-body, .mu-hub")) return;
  const stop = (c) => { if (!c.detail) return; /* a key's */ c.preventDefault(); c.stopPropagation(); };
  document.addEventListener("click", stop, { capture: true, once: true });
  // no click follows a press that became a drag or a scroll
  document.addEventListener("pointerdown", () => document.removeEventListener("click", stop, true), { capture: true, once: true });
}, true);
document.addEventListener("keydown", (e) => {
  if (keyed(e)) return e.preventDefault();
  if (e.key === "Escape" && document.fullscreenElement && page?.isConnected) return document.exitFullscreen().catch(fail);
  if (e.key === "Escape" && !panel && open && page?.isConnected) return openPlayer(false);
  if (e.key !== "Escape" || !panel || !page?.isConnected) return;
  panel = null;
  barShape = "";
  drawBar();
});

function drawPanel() {
  const was = page.querySelector(".mu-panel-over");
  if (dragging && panel === "queue" && status) return; // drawn when it is let go
  if (panel === "queue" && status) {
    const stands = was?.ariaLabel === "Queue";
    if (!stands) was?.remove();
    const box = stands ? was : el("aside", { ariaLabel: "Queue" });
    box.className = `mu-panel-over${status.playing ? " playing" : ""}`;
    const seen = (r) => { const p = box.getBoundingClientRect(), x = r.getBoundingClientRect(); return x.bottom > p.top && x.top < p.bottom; };
    const played = stands && box.__at !== status.at ? [...box.children].find((c) => c.__at === box.__at) : null;
    const follow = played && seen(played); // the song that plays stays in sight, unless one had scrolled away from it
    box.__at = status.at;
    const all = songs(), times = new Map(), last = status.order.length - 1;
    fill(box, [{ name: "head", draw: () => el("h2", { text: "Queue" }) }, ...status.order.map((i, n) => {
      const id = status.queue[i], s = all.get(id), q = queued[id];
      if (!s && !q) return null;
      times.set(id, (times.get(id) ?? 0) + 1); // a song may stand twice
      const [title, by, art] = s ? [s.title, s.artist, s.art] : [q.title, q.show, q.art];
      return { name: `${times.get(id)}\n${id}`, of: [title, by, art], draw: () => queueRow(title, by, art), again: (row) => {
        row.__at = n;
        row.firstChild.className = `mu-q${n === status.at ? " now" : ""}`;
        row.firstChild.__press = () => (n === status.at ? toggle() : control("jump", { at: i }));
        row.__more = (b) => menu(b, [n !== status.at && n !== status.at + 1 ? { label: "Play next", onpick: () => moveTo(n, n < status.at ? status.at : status.at + 1) } : null,
          n > 0 ? { label: "Move up", onpick: () => moveTo(n, n - 1) } : null, n < last ? { label: "Move down", onpick: () => moveTo(n, n + 1) } : null,
          { label: "Remove from the queue", onpick: () => takeOut(n) }]);
      } };
    })]);
    if (follow) [...box.children].find((c) => c.__at === status.at)?.scrollIntoView({ block: "nearest" });
    if (!stands) {
      page.append(box);
      // it opens where the music is, one song before it in sight
      const at = [...box.children].findIndex((c) => c.__at === status.at);
      if (at > 1) box.scrollTop = box.children[at - 1].offsetTop;
    }
    // songs of a record, or an episode: their names are asked for once
    if (status.queue.some((id) => !all.has(id) && !queued[id])) {
      const was = status.queue.join();
      ask({ do: "queued" }).then((q) => { const more = status?.queue.some((id) => q[id] && !queued[id]); queued = q; if (box.isConnected && more && status.queue.join() === was) drawPanel(); }, () => {}); // a song without its name is left out of the list
    }
    return;
  }
  was?.remove();
  if (!panel || !status) return;
  const box = el("aside", { className: "mu-panel-over", ariaLabel: "Lyrics" });
  if (status.track) {
    box.append(el("h2", { text: "Lyrics" }), el("p", { className: "mu-empty", text: "Opening…" }));
    const track = status.track;
    ask({ do: "lyrics", track }).then((l) => {
      // an answer for a song or a panel no longer there draws nothing
      if (!box.isConnected || status?.track !== track) return;
      // without a player's place the lines stand from the start
      const at = Number(status?.ms ?? 0);
      const lines = l.synced?.length ? l.synced.map(([ms, t]) => el("p", { className: at >= ms ? "past" : "", text: t })) : [el("p", { text: l.plain ?? "No lyrics for this song." })];
      box.querySelector("p")?.remove();
      box.append(...lines);
    }, (e) => says(box.querySelector("p"), `The lyrics did not open: ${e}`));
  }
  page.append(box);
}
// a song of the queue: a press plays it; by its handle, or the arrows on it, it is moved
let dragging = false;
function queueRow(title, by, art) {
  const press = el("button", { type: "button", className: "mu-q", onclick: () => press.__press() }, // a row of songs, not a button's look
    el("span", { className: "mu-qp" }, icon("play"), icon("pause")), cover(title, art), el("span", {}, el("b", { text: title }), el("small", { text: by })));
  const handle = mover(title, () => row, () => row.__at, (way) => moveTo(row.__at, row.__at + way), (to) => status?.order?.[row.__at] !== undefined && moveTo(row.__at, to));
  const row = el("div", { className: "mu-qrow" }, press, round(`Remove ${title} from the queue`, "x", () => takeOut(row.__at), "mu-qout"), handle);
  return row;
}
// what takes a row in hand: dragged to another place, or moved by the arrows on it
function mover(title, row, at, step, put) {
  const handle = round(`Move ${title} up or down`, "menu", (e) => e.stopPropagation(), "mu-qmove");
  handle.addEventListener("pointerdown", (e) => { if (e.button === 0) drag(e, row(), at, put); });
  handle.addEventListener("keydown", (e) => {
    const way = { ArrowUp: -1, ArrowDown: 1 }[e.key];
    if (!way) return;
    e.preventDefault();
    step(way);
    handle.querySelector("button")?.focus();
    row().scrollIntoView({ block: "nearest" });
  });
  return handle;
}
// a song of a playlist to another place in it: on the page at once, then kept
function putSong(list, at, to) {
  if (to === at || to < 0 || to >= list.tracks.length) return;
  lists.move(list, at, to);
}
// The others make way as the row passes them; it stays where it is in the page's own order of
// things, so the pointer keeps it. Let go, it is moved; Esc or a lost pointer puts it back
function drag(e, row, at, put_) {
  e.preventDefault();
  const box = row.closest(".mu-main") ?? row.parentElement; // what scrolls
  dragging = true;
  row.classList.add("held");
  const move = (m) => {
    const y = m.clientY, edge = box.getBoundingClientRect();
    if (y < edge.top + 40) box.scrollTop -= 16; else if (y > edge.bottom - 40) box.scrollTop += 16;
    const middle = (n) => { const r = n.getBoundingClientRect(); return r.top + r.height / 2; };
    for (let n; (n = row.nextElementSibling)?.__at !== undefined && y > middle(n);) row.before(n);
    for (let n; (n = row.previousElementSibling)?.__at !== undefined && y < middle(n);) row.after(n);
  };
  const end = (put) => {
    dragging = false;
    row.classList.remove("held");
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", up);
    removeEventListener("pointercancel", back);
    removeEventListener("keydown", key, true);
    const from = at(), before = row.previousElementSibling?.__at;
    const to = before === undefined ? 0 : before < from ? before + 1 : before;
    if (put && to !== from) put_(to);
    if (page?.isConnected) { drawPanel(); drawMain(); } // where it was, or is now
  };
  const up = () => end(true), back = () => end(false);
  const key = (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); back(); } };
  addEventListener("pointermove", move);
  addEventListener("pointerup", up);
  addEventListener("pointercancel", back);
  addEventListener("keydown", key, true);
}

// ---- a playlist from outside: read, matched to this library, looked over, saved

function playlistImport() {
  page.querySelector(".mu-modal")?.remove();
  const close = () => modal.remove();
  const text = el("textarea", { className: "mu-paste", rows: 8, placeholder: "Paste a list: “artist - title” lines, M3U, PLS, XSPF, a CSV from Exportify or TuneMyMusic, or Spotify's JSON", ariaLabel: "The playlist" });
  const body = el("div", { className: "mu-modal-body" });
  const read = (t) => ask({ do: "playlistRead", text: t }).then(review, fail);
  const pick = el("button", { type: "button", className: "mu-btn", text: "Choose a file…", onclick: () => ask({ do: "playlistPick" }).then((f) => { if (f?.text) { text.value = f.text; if (f.name && !name.value) name.value = f.name; read(f.text); } }, fail) });
  const name = el("input", { type: "text", className: "mu-name", placeholder: "Name of the playlist", ariaLabel: "Name of the playlist", maxLength: 100 });
  const go_ = el("button", { type: "button", className: "mu-btn", text: "Read", onclick: () => text.value.trim() && read(text.value) });
  body.append(text, el("div", { className: "mu-modal-row" }, pick, go_));
  function review(r) {
    if (r.name && !name.value) name.value = r.name;
    const boxes = r.lines.map((l) => el("input", { type: "checkbox", checked: Boolean(l.match), disabled: !l.match, ariaLabel: `Keep ${l.title}` }));
    const matched = r.lines.filter((l) => l.match).length;
    const rows = r.lines.map((l, i) => el("label", { className: `mu-line${l.match ? "" : " none"}` }, boxes[i],
      el("span", {}, el("b", { text: l.title }), el("small", { text: l.artist || "" })),
      el("span", { className: "mu-how", text: l.match ? `${l.match.title}${l.match.by ? ` · ${l.match.by}` : ""} — ${Math.round(l.match.sure / 10)}%` : "Not in your music" })));
    const save = el("button", { type: "button", className: "mu-play wide", text: "Save playlist", onclick: () => {
      const ids = r.lines.filter((_, i) => boxes[i].checked).map((l) => l.match.id);
      if (!name.value.trim()) return fail("Name the playlist");
      ask({ do: "playlistSave", name: name.value, tracks: ids }).then(() => reread()).then((l) => { lib = l; close(); draw(whole(l)); }, fail);
    } });
    body.replaceChildren(el("p", { className: "mu-modal-note", text: `${matched} of ${r.lines.length} songs are in your music; the rest are left out.` }), name,
      el("div", { className: "mu-lines" }, ...rows), el("div", { className: "mu-modal-row" }, el("button", { type: "button", className: "mu-btn", text: "Back", onclick: () => body.replaceChildren(text, el("div", { className: "mu-modal-row" }, pick, go_)) }), save));
  }
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Import a playlist" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Import a playlist" }), round("Close", "x", close)), body));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });
  page.append(modal);
  text.focus();
}

export const screens = { music };
