// Music (docs/design/music.md, The screens): the dark layout David approved
// (2026-12-20, "Music: Spotify-like"): a sidebar of two panels (Home and
// Radio; Your library with its saved albums, playlists and artists), the
// main panel (Home with its tiles and shelves, an album, a playlist or an
// artist under a gradient header) and the bar at the foot. The library's
// first screen is drawn from this device in one call; the player is the
// app's (Rust), this page only asks it and shows what it says.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";
import { popup } from "../../kit/popup.js";

const scheme = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
const ask = (action) => {
  const r = invoke("music", { action });
  // how many answers had come when the first screen was drawn (the walk: only the library's own)
  r.then(() => { window.__music.answered++; }, () => {});
  return r;
};

// the last answer, drawn at once on the next visit; the session's token
let lib = null;
let base = null;
export function forgetSession() {
  lib = null; base = null; status = null; panel = null; view = { kind: "home" }; query = ""; podcasts = []; servers = []; lookups = null; castTo = "";
  stopPolling();
}
// a lock ends the session: what it held is let go (app.js tells every screen by this event)
window.addEventListener("commonty-locked", forgetSession);
const art = (name) => (name && base ? `${base}mu/${name}` : null);
// what timing the walk reads
window.__music = { first: -1, play: -1, answered: 0, before: -1 };

const nothing = () => ({ songs: [], albums: [], artists: [], playlists: [], stars: [], loose: [], trash: 0, import: { running: false, failed: [] }, player: null });
const whole = (l) => ({ ...nothing(), ...l });

const clock = (ms) => {
  const s = Math.max(0, Math.floor((ms || 0) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
const minutes = (ms) => {
  const m = Math.round((ms || 0) / 60000);
  return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;
};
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
  box.style.setProperty("--h", hue(name || ""));
  const url = art(art_);
  if (url) box.append(el("img", { src: url, alt: "", decoding: "async" }));
  else box.append(el("b", { text: initials(name || "") }));
  return box;
}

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
// how loud this device plays (0 to 100): its own, kept here and told to the app
let volume = (() => { const v = Number(localStorage.getItem("commonty.music.volume")); return Number.isFinite(v) && v >= 0 && v <= 100 && localStorage.getItem("commonty.music.volume") !== null ? v : 100; })();

const byId = (list) => new Map(list.map((x) => [x.id, x]));
const songs = () => byId(lib.songs);

function stopPolling() { if (poll) { clearInterval(poll); poll = null; } }
function startPolling() {
  stopPolling();
  poll = setInterval(() => {
    if (!page?.isConnected) return stopPolling();
    ask({ do: "status" }).then(async (s) => {
      // casting: the bar shows the speaker's place, and the next song follows the one that ended
      if (castTo && s) {
        const k = await ask({ do: "castStatus" }).catch(() => null);
        if (!k) { outputError = `Lost ${castTo}: it stopped answering, so the music is back on this device.`; castTo = ""; ask({ do: "castStop" }).catch(() => {}); } else {
          const ended = castWas === "PLAYING" && (k.state === "STOPPED" || k.state === "NO_MEDIA_PRESENT") && k.length && k.ms >= k.length - 3000;
          castWas = k.state;
          s = { ...s, playing: k.state === "PLAYING" || k.state === "TRANSITIONING", ms: k.ms ?? s.ms, length: k.length ?? s.length };
          if (ended) { castWas = ""; ask({ do: "castStart", advance: "next" }).catch(() => {}); }
        }
      }
      status = s;
      drawBar();
      // where the person has got to in a podcast episode, kept every 15 seconds
      if (s?.podcast && s.playing && ++ticks % 15 === 0) ask({ do: "podcastPlace" }).catch(() => {});
    }, () => {});
  }, 1000);
}

export const music = {
  frame: "app",
  service: "Music",
  search: true,
  placeholder: "What do you want to play?",
  render(params = {}) {
    const t0 = performance.now();
    view = params.view ?? view;
    page = el("div", { className: "mu-page" },
      el("div", { className: "mu-body" }, el("nav", { className: "mu-side", ariaLabel: "Music" }), el("main", { className: "mu-main" })),
      el("footer", { className: "mu-bar" }));
    page.__t0 = t0;
    draw(lib ? whole(lib) : { ...nothing(), pending: true });
    load();
    startPolling();
    return page;
  },
  leave() { stopPolling(); },
  onSearch(text) { query = text.trim(); view = query ? { kind: "search" } : { kind: "home" }; if (page?.isConnected && lib) drawMain(); },
  // another device changed the library (the change feed)
  changed(services) {
    if (!services.includes("music") || !page?.isConnected) return;
    ask({ do: "refresh" }).then(() => ask({ do: "open" })).then((l) => { lib = l; draw(whole(l)); }, () => {});
  },
};

function load() {
  ask({ do: "open", volume }).then((l) => {
    base = `${scheme}${l.token}/`;
    lib = l;
    status = l.player;
    ask({ do: "podcasts" }).then((p) => { podcasts = p.feeds; if (page?.isConnected) drawSide(whole(lib)); }, () => {});
    ask({ do: "servers" }).then((p) => { servers = p.servers; if (page?.isConnected) drawSide(whole(lib)); }, () => {});
    // drawn even if the page is not on the document yet: an answer from this device can come first
    draw(whole(l));
    if (l.import?.running) followImport();
    // lyrics and covers for what has none (when the person has look-ups on), behind the first screen
    ask({ do: "prefs" }).then((p) => { lookups = p.lookups; if (page?.isConnected && lib && !lib.songs.length) drawMain(); }, () => {});
    ask({ do: "lookup" }).then(followLookup, () => {});
    // what other devices added, behind the first screen
    ask({ do: "refresh" }).then(() => ask({ do: "open" })).then((n) => {
      if (JSON.stringify({ ...n, player: 0, import: 0 }) !== JSON.stringify({ ...lib, player: 0, import: 0 })) { lib = n; if (page?.isConnected) draw(whole(n)); }
    }, () => {});
  }, (e) => {
    page.querySelector(".mu-main").replaceChildren(el("p", { className: "mu-empty", text: `The library did not open: ${e}` }));
  });
}

function draw(l) {
  try {
    drawSide(l);
    drawMain(l);
    drawBar();
    const t = page.__t0;
    if (t !== undefined && window.__music.first < 0 && !l.pending) window.__music.before = window.__music.answered, requestAnimationFrame(() => { window.__music.first = performance.now() - t; });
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
  pop.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - 240))}px`;
  pop.style.top = `${Math.max(8, r.top - pop.offsetHeight - 8)}px`;
  const away = (e) => { if (!pop.contains(e.target)) { pop.remove(); document.removeEventListener("click", away, true); } };
  setTimeout(() => document.addEventListener("click", away, true));
  ask({ do: "outputs" }).then((o) => {
    pop.querySelector("p").remove();
    if (!o.found.length) pop.append(el("p", { className: "mu-modal-note", text: "No speakers found on this network." }));
    for (const s of o.found) pop.append(el("button", { type: "button", role: "menuitem", text: s.name + (s.sonos ? " (Sonos)" : ""), onclick: () => { pop.remove(); ask({ do: "castStart", id: s.id }).then(() => { castTo = s.name; drawBar(); }, fail); } }));
    pop.style.top = `${Math.max(8, r.top - pop.offsetHeight - 8)}px`;
  }, (e) => { pop.querySelector("p").textContent = String(e); });
}

function openMenu(button) {
  const pop = importMenu();
  page.append(pop);
  const r = button.getBoundingClientRect();
  pop.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - pop.offsetWidth - 8))}px`;
  pop.style.top = `${Math.min(r.bottom + 4, window.innerHeight - pop.offsetHeight - 8)}px`;
  return pop;
}

function importMenu() {
  const run = (folders) => ask({ do: "importPick", folders }).then((s) => { lib = { ...lib, import: s }; if (s.running) followImport(); else drawMain(); }, fail);
  const pop = el("div", { className: "mu-pop", role: "menu" },
    el("button", { type: "button", role: "menuitem", text: "Add songs…", onclick: () => { pop.remove(); run(false); } }),
    el("button", { type: "button", role: "menuitem", text: "Add a folder…", onclick: () => { pop.remove(); run(true); } }),
    el("button", { type: "button", role: "menuitem", text: "New playlist…", onclick: () => { pop.remove(); newPlaylist(); } }),
    el("button", { type: "button", role: "menuitem", text: "Import a playlist…", onclick: () => { pop.remove(); playlistImport(); } }),
    el("button", { type: "button", role: "menuitem", text: "Follow a podcast…", onclick: () => { pop.remove(); podcastFollow(); } }),
    el("button", { type: "button", role: "menuitem", text: "Add a server…", onclick: () => { pop.remove(); serverAdd(); } }),
    el("button", { type: "button", role: "menuitem", text: "Internet Archive…", onclick: () => { pop.remove(); show({ kind: "archive" }); } }));
  const away = (e) => { if (!pop.contains(e.target)) { pop.remove(); document.removeEventListener("click", away, true); } };
  setTimeout(() => document.addEventListener("click", away, true));
  return pop;
}

// the look-ups run behind the screen; what they found is drawn when they end
let looking = false;
function followLookup(s) {
  if (looking || !s?.running) return;
  looking = true;
  const step = () => ask({ do: "lookupState" }).then((n) => {
    if (n.running) return setTimeout(step, 3000);
    looking = false;
    if (n.lyrics || n.covers) return ask({ do: "open" }).then((l) => { lib = l; if (page?.isConnected) draw(whole(l)); });
  }).catch(() => { looking = false; });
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
    return ask({ do: "open" }).then((l) => { lib = l; if (page?.isConnected) draw(whole(l)); });
  }).catch((e) => { following = false; fail(e); });
  step();
}

function drawNote() {
  const s = lib.import;
  const note = page.querySelector(".mu-note");
  if (!note) return;
  if (s.running) note.textContent = `Adding ${s.done + 1} of ${s.total}…`;
  else if (s.failed?.length) note.textContent = `${plural(s.added, "song")} added; ${s.failed.length} not taken: ${s.failed.slice(0, 3).map((f) => `${f.file} (${f.why})`).join(", ")}${s.failed.length > 3 ? "…" : ""}`;
  else note.textContent = "";
}

// ---- changes by hand
// Each shows at once in this page's copy of the library, then is written to the
// app in the order it was made: nothing waits for the app, a sync or the boxes.
// A change the app refuses is taken back, with what it said. When the last
// write is done the app's own copy is read once, and drawn if it differs.

let writes = 0;
let chain = Promise.resolve();
function write(action, takeBack) {
  writes++;
  const done = chain.then(() => ask(action));
  chain = done.then(() => {}, () => {}).then(() => { if (--writes === 0) settle(); });
  done.then((r) => {
    if (r && r.ok === false) { takeBack?.(); fail(r.failed?.[0]?.why ?? "That did not work"); }
  }, (e) => { takeBack?.(); fail(e); });
}
function settle() {
  ask({ do: "open" }).then((l) => {
    if (writes || !lib) return;
    const bare = (x) => JSON.stringify({ ...x, player: 0, import: 0 });
    if (bare(l) === bare(lib)) return;
    lib = { ...l, import: lib.import ?? l.import };
    if (page?.isConnected) redraw();
  }, () => {});
}
// the page drawn again from the library, where it was scrolled to
function redraw(keepPlace = true) {
  if (!page?.isConnected || !lib) return;
  const main = page.querySelector(".mu-main");
  const top = main.scrollTop;
  draw(whole(lib));
  if (keepPlace) main.scrollTop = top;
}

// stars
const starKey = (kind, id) => `${{ track: "t", album: "al", artist: "ar" }[kind]}:${id}`;
const isStar = (kind, id) => (lib?.stars ?? []).includes(starKey(kind, id));
function setStar(kind, id, on) {
  const k = starKey(kind, id);
  lib = { ...lib, stars: [...(lib.stars ?? []).filter((x) => x !== k), ...(on ? [k] : [])] };
  syncStars();
}
function toggleStar(kind, id) {
  const on = !isStar(kind, id);
  setStar(kind, id, on);
  write({ do: "star", kind, id, on }, () => setStar(kind, id, !on));
}
function starButton(kind, id, name, extra = "") {
  const b = el("button", { type: "button", className: `mu-star ${extra}`.trim(), dataset: { kind, id, name }, onclick: (e) => { e.stopPropagation(); toggleStar(kind, id); } });
  showStar(b);
  return b;
}
function showStar(b) {
  const on = isStar(b.dataset.kind, b.dataset.id);
  b.classList.toggle("on", on);
  b.ariaPressed = String(on);
  b.ariaLabel = `${on ? "Unstar" : "Star"} ${b.dataset.name}`;
  b.title = on ? "Starred" : "Star";
  b.replaceChildren(icon(on ? "starred" : "star"));
}
const syncStars = () => { for (const b of page?.querySelectorAll(".mu-star[data-kind]") ?? []) showStar(b); };

// Trash and back
function takeOut(ids) {
  const gone = new Set(ids);
  const saved = { songs: lib.songs.filter((s) => gone.has(s.id)), albums: [], artists: [] };
  if (!saved.songs.length) return null;
  const ms = new Map(saved.songs.map((s) => [s.id, s.ms || 0]));
  const cut = (list, bucket, fix) => list.flatMap((x) => {
    if (!x.tracks.some((t) => gone.has(t))) return [x];
    bucket.push(x);
    const tracks = x.tracks.filter((t) => !gone.has(t));
    return tracks.length ? [fix({ ...x, tracks }, x)] : [];
  });
  lib = { ...lib,
    songs: lib.songs.filter((s) => !gone.has(s.id)),
    albums: cut(lib.albums, saved.albums, (a, old) => ({ ...a, ms: Math.max(0, (old.ms || 0) - old.tracks.filter((t) => gone.has(t)).reduce((n, t) => n + (ms.get(t) || 0), 0)) })),
    artists: cut(lib.artists, saved.artists, (a) => a) };
  return saved;
}
function bringBack(saved) {
  const have = new Set(lib.songs.map((s) => s.id));
  const songs = [...lib.songs, ...saved.songs.filter((s) => !have.has(s.id))].sort((a, b) => (a.title || "").toLowerCase().localeCompare((b.title || "").toLowerCase()));
  const put = (list, back) => [...new Map([...list, ...back].map((x) => [x.id, x])).values()];
  lib = { ...lib, songs, albums: put(lib.albums, saved.albums), artists: put(lib.artists, saved.artists) };
}
// a view of something that is gone goes home
function stillThere() {
  const here = { album: lib.albums, artist: lib.artists, playlist: lib.playlists }[view.kind];
  if (here && !here.some((x) => x.id === view.id)) { view = { kind: "home" }; return false; }
  return true;
}
function removeSongs(ids, what) {
  const saved = takeOut(ids);
  if (!saved) return;
  const there = stillThere();
  redraw(there);
  write({ do: "remove", tracks: ids }, () => { bringBack(saved); redraw(); });
  toast(`${what} removed`, "long", { label: "Undo", run: () => { bringBack(saved); redraw(); write({ do: "restore", tracks: ids }); } });
}

// playlists by hand
const newId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
const playlist = (id) => lib.playlists.find((p) => p.id === id);
const changeList = (id, f) => { lib = { ...lib, playlists: lib.playlists.map((p) => (p.id === id ? f({ ...p }) : p)) }; };
const saveList = (p, deleted = false) => ({ do: "playlistSet", id: p.id, name: p.name, tracks: p.tracks, deleted });

// a name asked for in the kit's popup
function nameDialog({ title, name, yes }, done) {
  const field = el("c-field", { label: "Name", placeholder: "Name of the playlist", value: name });
  const ok = () => {
    const v = field.value.trim();
    if (!v) return;
    if ([...v].length > 100) return fail("A name has 100 letters at most");
    p.close();
    done(v);
  };
  field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); ok(); } });
  const p = popup({ title, className: "small", body: field,
    foot: [el("c-button", { label: "Cancel", variant: "secondary", onclick: () => p.close() }), el("c-button", { label: yes, onclick: ok })] });
  field.input?.select();
}
function newPlaylist(first = []) {
  const taken = new Set(lib.playlists.map((p) => p.name));
  let n = lib.playlists.length + 1;
  while (taken.has(`My playlist ${n}`)) n++;
  nameDialog({ title: "New playlist", name: `My playlist ${n}`, yes: "Create" }, (name) => {
    const p = { id: newId(), name, tracks: [...first] };
    lib = { ...lib, playlists: [...lib.playlists, p] };
    chip = "playlists";
    show({ kind: "playlist", id: p.id });
    write(saveList(p), () => { lib = { ...lib, playlists: lib.playlists.filter((x) => x.id !== p.id) }; stillThere(); redraw(false); });
  });
}
function renamePlaylist(id) {
  const p = playlist(id);
  if (!p) return;
  nameDialog({ title: "Rename playlist", name: p.name, yes: "Save" }, (name) => {
    changeList(id, (x) => ({ ...x, name }));
    redraw();
    write(saveList(playlist(id)), () => { changeList(id, (x) => ({ ...x, name: p.name })); redraw(); });
  });
}
// the songs of a playlist set to `tracks`
function setTracks(id, tracks) {
  const p = playlist(id);
  if (!p) return;
  const was = p.tracks;
  changeList(id, (x) => ({ ...x, tracks }));
  redraw();
  write(saveList(playlist(id)), () => { changeList(id, (x) => ({ ...x, tracks: was })); redraw(); });
}
function addToPlaylist(id, ids) {
  const p = playlist(id);
  if (!p) return;
  const fresh = ids.filter((t, i) => !p.tracks.includes(t) && ids.indexOf(t) === i);
  if (!fresh.length) return toast(`Already in ${p.name}`);
  const was = p.tracks;
  setTracks(id, [...was, ...fresh]);
  toast(`Added to ${p.name}`, "long", { label: "Undo", run: () => setTracks(id, was) });
}
function moveInPlaylist(id, at, by) {
  const p = playlist(id);
  const to = at + by;
  if (!p || to < 0 || to >= p.tracks.length) return;
  const tracks = [...p.tracks];
  [tracks[at], tracks[to]] = [tracks[to], tracks[at]];
  setTracks(id, tracks);
  page.querySelector(`.mu-table tr[data-at="${to}"]`)?.focus();
}
function takeOutOfPlaylist(id, at) {
  const p = playlist(id);
  if (!p) return;
  const was = p.tracks;
  setTracks(id, was.filter((_, k) => k !== at));
  toast("Taken out of the playlist", "long", { label: "Undo", run: () => setTracks(id, was) });
}
function deletePlaylist(id) {
  const p = playlist(id);
  if (!p) return;
  lib = { ...lib, playlists: lib.playlists.filter((x) => x.id !== id) };
  const there = stillThere();
  redraw(there);
  const back = () => { lib = { ...lib, playlists: [...lib.playlists, p] }; redraw(); };
  write(saveList(p, true), back);
  toast(`${p.name} deleted`, "long", { label: "Undo", run: () => { back(); write(saveList(p, false)); } });
}

// a menu at a button: items [{ text, run, disabled }]
function popMenu(button, items) {
  document.querySelector(".mu-pop")?.remove();
  const pop = el("div", { className: "mu-pop", role: "menu" },
    ...items.filter(Boolean).map((i) => el("button", { type: "button", role: "menuitem", text: i.text, disabled: i.disabled, onclick: () => { pop.remove(); i.run(); } })));
  page.append(pop);
  const r = button.getBoundingClientRect();
  pop.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - pop.offsetWidth - 8))}px`;
  pop.style.top = `${Math.max(8, Math.min(r.bottom + 4, window.innerHeight - pop.offsetHeight - 8))}px`;
  const away = (e) => { if (!pop.contains(e.target)) { pop.remove(); document.removeEventListener("click", away, true); } };
  setTimeout(() => document.addEventListener("click", away, true));
  pop.addEventListener("keydown", (e) => { if (e.key === "Escape") { pop.remove(); button.focus(); } });
  pop.querySelector("button:not(:disabled)")?.focus();
  return pop;
}
function playlistMenu(button, ids) {
  popMenu(button, [...lib.playlists.map((p) => ({ text: p.name, run: () => addToPlaylist(p.id, ids) })), { text: "New playlist…", run: () => newPlaylist(ids) }]);
}
function songMenu(button, s, ctx) {
  popMenu(button, [
    { text: "Add to playlist…", run: () => playlistMenu(button, [s.id]) },
    ctx.list ? { text: "Move up", disabled: ctx.at === 0, run: () => moveInPlaylist(ctx.list, ctx.at, -1) } : null,
    ctx.list ? { text: "Move down", disabled: ctx.at >= playlist(ctx.list).tracks.length - 1, run: () => moveInPlaylist(ctx.list, ctx.at, 1) } : null,
    ctx.list ? { text: "Take out of this playlist", run: () => takeOutOfPlaylist(ctx.list, ctx.at) } : null,
    { text: "Remove from your music", run: () => removeSongs([s.id], `“${s.title}”`) },
  ]);
}

// how loud, on this device: shown and heard at once, the app told behind it
let volDrag = false;
let loud = 60;
let volSending = false;
let volAgain = false;
const volButton = el("button", { type: "button", className: "mu-ctl", onclick: () => setVolume(volume === 0 ? loud : 0) });
const volRange = el("input", { type: "range", className: "mu-seek mu-vol", min: 0, max: 100, step: 1, ariaLabel: "Volume", oninput: () => setVolume(Number(volRange.value)) });
const volBox = el("span", { className: "mu-volume" }, volButton, volRange);
volRange.addEventListener("pointerdown", () => { volDrag = true; });
window.addEventListener("pointerup", () => { volDrag = false; });
function showVolume() {
  volRange.value = String(volume);
  volRange.style.setProperty("--p", `${volume}%`);
  volButton.replaceChildren(icon(volume === 0 ? "mute" : "sound"));
  volButton.ariaLabel = volume === 0 ? "Unmute" : "Mute";
  volRange.disabled = volButton.disabled = Boolean(castTo);
  volBox.title = castTo ? "The volume is set on the speaker" : "";
}
function setVolume(v) {
  volume = Math.max(0, Math.min(100, Math.round(v)));
  if (volume > 0) loud = volume;
  localStorage.setItem("commonty.music.volume", String(volume));
  showVolume();
  const send = () => {
    volSending = true;
    ask({ do: "control", op: "volume", value: volume }).catch(() => {}).then(() => { volSending = false; if (volAgain) { volAgain = false; send(); } });
  };
  if (volSending) volAgain = true; else send();
}

// ---- the sidebar

function savedItems(l) {
  const lists = {
    albums: l.albums.map((a) => ({ key: `a:${a.id}`, name: a.title, sub: `Album · ${a.artist || "Unknown artist"}`, art: a.art, to: { kind: "album", id: a.id } })),
    playlists: l.playlists.map((p) => ({ key: `p:${p.id}`, name: p.name, sub: `Playlist · ${plural(p.tracks.length, "song")}`, to: { kind: "playlist", id: p.id } })),
    artists: l.artists.map((a) => ({ key: `r:${a.id}`, name: a.name, sub: "Artist", round: true, to: { kind: "artist", id: a.id } })),
    servers: servers.map((v) => ({ key: `v:${v.id}`, name: v.name, sub: v.http ? "Server · not encrypted" : "Server", to: { kind: "server", id: v.id } })),
    podcasts: podcasts.map((p) => ({ key: `c:${p.feed}`, name: p.title || p.feed, sub: "Podcast", to: { kind: "podcast", id: p.feed } })),
  };
  return lists[chip] ?? [];
}

function drawSide(l) {
  const side = page.querySelector(".mu-side");
  const nav = (name, on, text, onclick) => el("button", { type: "button", className: `mu-nav${on ? " on" : ""}`, onclick },
    icon(name), el("span", { text }));
  const chips = ["playlists", "albums", "artists", "podcasts", "servers"].map((c) => el("button", { type: "button", className: `mu-chip${chip === c ? " on" : ""}`, ariaPressed: String(chip === c),
    text: c[0].toUpperCase() + c.slice(1), onclick: () => { chip = c; drawSide(lib ? whole(lib) : l); } }));
  const items = savedItems(l).map((i) => el("button", { type: "button", className: `mu-item${view.kind === i.to.kind && view.id === i.to.id ? " on" : ""}`, onclick: () => show(i.to) },
    cover(i.name, i.art, i.round ? "round" : ""), el("span", {}, el("b", { text: i.name }), el("small", { text: i.sub }))));
  side.replaceChildren(
    el("div", { className: "mu-panel" },
      nav("all", view.kind === "home", "Home", () => show({ kind: "home" })),
      nav("sound", view.kind === "radio", "Radio", () => show({ kind: "radio" })),
      nav("star", view.kind === "starred", "Starred", () => show({ kind: "starred" })),
      nav("clock", view.kind === "history", "Listening", () => show({ kind: "history" }))),
    el("div", { className: "mu-panel mu-lib" },
      el("div", { className: "mu-libhead" }, el("span", { text: "Your library" }),
        el("button", { type: "button", className: "mu-plus", ariaLabel: "Add music", text: "+", onclick: (e) => openMenu(e.currentTarget) })),
      el("div", { className: "mu-chips" }, ...chips),
      chip === "playlists" ? el("button", { type: "button", className: "mu-btn mu-newlist", text: "New playlist", onclick: () => newPlaylist() }) : null,
      el("div", { className: "mu-items" }, ...items, items.length ? null : el("p", { className: "mu-empty small", text: "Nothing saved here yet." })),
      el("button", { type: "button", className: "mu-settings", onclick: () => go("settings", { tab: "music" }) }, icon("gear"), "Music settings")));
}

function show(v) {
  view = v;
  panel = null;
  if (v.kind !== "search") query = "";
  if (lib) { drawSide(whole(lib)); drawMain(); }
}

// ---- the main panel

function play(ids, start) {
  const t0 = performance.now();
  ask({ do: "play", tracks: ids, start }).then((s) => {
    outputError = "";
    status = s;
    drawBar();
    drawMain();
    if (window.__music.play < 0) window.__music.play = performance.now() - t0;
  }, (e) => { outputError = String(e); drawBar(); });
}

function tile(item, onclick, round) {
  return el("button", { type: "button", className: "mu-card", onclick }, cover(item.name, item.art, round ? "round" : ""),
    el("b", { text: item.name }), el("small", { text: item.sub }));
}

function shelf(title, cards, more) {
  if (!cards.length) return null;
  return el("section", { className: "mu-shelf" },
    el("div", { className: "mu-shelfhead" }, el("h2", { text: title }), more ? el("button", { type: "button", className: "mu-link", text: "Show all", onclick: more }) : null),
    el("div", { className: "mu-cards" }, ...cards));
}

const albumItem = (a) => ({ id: a.id, name: a.title, sub: [a.year, a.artist].filter(Boolean).join(" · ") || "Album", art: a.art });

function drawMain(l = lib ? whole(lib) : nothing()) {
  const main = page.querySelector(".mu-main");
  const note = el("p", { className: "mu-note", role: "status" });
  const body = { home: homeView, radio: radioView, history: historyView, archive: archiveView, archiveitem: archiveItemView, podcast: podcastView, server: serverView, serveralbum: serverAlbumView, album: albumView, playlist: playlistView, artist: artistView, songs: songsView, starred: starredView, search: searchView }[view.kind] ?? homeView;
  main.replaceChildren(note, ...[body(l)].flat().filter(Boolean));
  if (lib?.import) drawNote();
  main.scrollTop = 0;
}

// asked where the first songs are added, off until the person turns it on;
// later in Settings, Music
function lookupChoice() {
  const label = "Look up covers and lyrics online";
  const t = el("c-toggle", { label, checked: lookups });
  t.addEventListener("change", (e) => {
    ask({ do: "prefs", lookups: e.detail }).then((p) => { t.checked = lookups = p.lookups; }, (x) => { t.checked = lookups; fail(x); });
  });
  return el("div", { className: "mu-ask" }, t, el("span", {}, el("b", { text: label }), el("small", { text: "MusicBrainz, Cover Art Archive, LRCLIB" })));
}

function homeView(l) {
  const empty = !l.songs.length;
  const recent = [...l.albums].sort((a, b) => (b.added ?? 0) - (a.added ?? 0));
  const quick = [...recent.slice(0, 4).map((a) => ({ name: a.title, art: a.art, go: () => show({ kind: "album", id: a.id }) })),
    ...l.playlists.slice(0, 2).map((p) => ({ name: p.name, go: () => show({ kind: "playlist", id: p.id }) }))].slice(0, 6);
  return [
    el("div", { className: "mu-homehead" },
      el("div", { className: "mu-chips" }, el("button", { type: "button", className: "mu-chip on", text: "Music", ariaPressed: "true" })),
      el("span", { className: "grow" }),
      el("button", { type: "button", className: "mu-btn", text: "Add music", onclick: (e) => openMenu(e.currentTarget) })),
    empty ? el("div", { className: "mu-start" }, el("h2", { text: l.pending ? "Opening your music…" : "Add your music" }),
      el("p", { text: l.pending ? "" : "Songs and folders from this computer play on every device." }),
      l.pending ? null : el("button", { type: "button", className: "mu-play wide", onclick: (e) => openMenu(e.currentTarget) }, icon("plus"), "Add songs"),
      l.pending || lookups === null ? null : lookupChoice()) : null,
    quick.length ? el("div", { className: "mu-quick" }, ...quick.map((q) => el("button", { type: "button", className: "mu-qt", onclick: q.go }, cover(q.name, q.art), el("b", { text: q.name })))) : null,
    shelf("Recently added", recent.slice(0, 12).map((a) => tile(albumItem(a), () => show({ kind: "album", id: a.id }))), recent.length > 12 ? () => show({ kind: "songs" }) : null),
    shelf("Artists", l.artists.slice(0, 12).map((a) => tile({ name: a.name, sub: plural(a.tracks.length, "song") }, () => show({ kind: "artist", id: a.id }), true))),
    shelf("Playlists", l.playlists.map((p) => tile({ name: p.name, sub: plural(p.tracks.length, "song") }, () => show({ kind: "playlist", id: p.id })))),
    l.songs.length ? shelf("Songs", l.songs.slice(0, 12).map((s) => tile({ name: s.title, sub: s.artist || "Unknown artist", art: s.art }, () => play(l.songs.map((x) => x.id), l.songs.indexOf(s)))), () => show({ kind: "songs" })) : null,
  ];
}

// a gradient header, a play button and a track table, for an album, a playlist or an artist
// "Keep on this device": an album or playlist downloaded for offline, and how far it is
function keepButton(group, ids) {
  const b = el("button", { type: "button", className: "mu-keep", text: "Keep on this device" });
  const note = el("small", { className: "mu-keepnote" });
  const draw = () => ask({ do: "downloads" }).then((d) => {
    const mine = d.groups.find((g) => g.group === group);
    const doing = d.doing?.group === group ? d.doing : null;
    b.disabled = false;
    if (doing?.failed) { b.textContent = "Keep on this device"; note.textContent = `Could not keep it: ${doing.failed}`; b.onclick = () => ask({ do: "downloadRemove", group }).then(draw); return; }
    if (doing) { b.textContent = "Keeping…"; b.disabled = true; note.textContent = `${doing.done} of ${doing.of} songs`; setTimeout(() => b.isConnected && draw(), 1500); return; }
    if (d.doing) { b.disabled = true; note.textContent = "Another album is being kept"; setTimeout(() => b.isConnected && draw(), 3000); return; }
    if (mine) {
      b.textContent = "Remove from this device";
      note.textContent = `${mine.whole} of ${mine.songs} songs here · ${(mine.bytes / 1048576).toFixed(0)} MB`;
      b.onclick = () => ask({ do: "downloadRemove", group }).then(draw, (e) => { note.textContent = String(e); });
    } else {
      b.textContent = "Keep on this device";
      note.textContent = "";
      b.onclick = () => ask({ do: "downloadStart", group, tracks: ids }).then(draw, (e) => { note.textContent = String(e); });
    }
  }, (e) => { note.textContent = String(e); });
  draw();
  return el("span", { className: "mu-keepbox" }, b, note);
}

// `group` is what Keep on this device keeps; `list` the playlist the rows are the songs of (they can be moved and taken out); `actions` what the header adds to Play
function listing({ kind, title, byline, art_, ids, hueOf, group, list = null, actions = [] }) {
  const all = songs();
  const entries = ids.map((id, at) => ({ s: all.get(id), at })).filter((e) => e.s);
  const rows = entries.map((e) => e.s);
  const head = el("div", { className: "mu-hero" }, cover(hueOf ?? title, art_, ""),
    el("div", {}, el("span", { className: "kind", text: kind }), el("h1", { text: title }), el("span", { className: "by" }, ...byline)));
  head.style.setProperty("--h", hue(hueOf ?? title));
  const playing = status?.track;
  const playAt = (i) => play(rows.map((r) => r.id), i);
  return [head,
    el("div", { className: "mu-actions" },
      el("button", { type: "button", className: "mu-play", ariaLabel: "Play", disabled: !rows.length, onclick: () => playAt(0) }, icon("play")), ...actions,
      ...(group ? [keepButton(group, rows.map((r) => r.id))] : [])),
    el("table", { className: "mu-table" },
      el("thead", {}, el("tr", {}, el("th", { text: "#" }), el("th", { text: "Title" }), el("th", {}), el("th", { className: "r", text: "Time" }))),
      el("tbody", {}, ...entries.map(({ s, at }, i) => {
        const more = el("button", { type: "button", className: "mu-star mu-more mu-hov", ariaLabel: `More for ${s.title}`, title: "More", onclick: (e) => { e.stopPropagation(); songMenu(e.currentTarget, s, { list, at }); } }, icon("more"));
        const star = starButton("track", s.id, s.title, "mu-hov");
        return el("tr", { className: s.id === playing ? "now" : "", dataset: { id: s.id, at }, tabIndex: 0, onclick: () => playAt(i),
          onkeydown: (e) => {
            if (e.target !== e.currentTarget) return;
            if (e.key === "Enter") playAt(i);
            else if (list && e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); moveInPlaylist(list, at, e.key === "ArrowUp" ? -1 : 1); }
            else if (e.key === "Delete" && list) takeOutOfPlaylist(list, at);
          } },
          el("td", { className: "n", text: String(i + 1) }),
          el("td", {}, el("b", { text: s.title }), el("small", { text: s.artist || "Unknown artist" })),
          el("td", { className: "act" }, star, more),
          el("td", { className: "r", text: clock(s.ms) }));
      }))),
    rows.length ? null : el("p", { className: "mu-empty", text: list ? "No songs in this playlist yet. Add some from a song's “…” menu." : "Nothing in here yet." })];
}

// a podcast: its episodes newest first, where the person got to, Play from there
function podcastView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Opening the feed…" }));
  ask({ do: "podcastShow", url: view.id }).then((s) => {
    if (view.kind !== "podcast" || view.id !== s.feed) return;
    const head = el("div", { className: "mu-hero" }, cover(s.title, null), el("div", {}, el("span", { className: "kind", text: "Podcast" }), el("h1", { text: s.title }),
      el("span", { className: "by" }, el("b", { text: s.author || "" }), ` · ${plural(s.episodes.length, "episode")}`)));
    head.style.setProperty("--h", hue(s.title));
    const playing = status?.podcast?.episode;
    const rows = s.episodes.map((e) => el("tr", { className: e.id === playing ? "now" : "", dataset: { id: e.id }, tabIndex: 0, onclick: () => playEpisode(s.feed, e.id), onkeydown: (k) => { if (k.key === "Enter") playEpisode(s.feed, e.id); } },
      el("td", { className: "n", text: e.done ? "✓" : "" }),
      el("td", {}, el("b", { text: e.title }), el("small", { text: [e.published ? new Date(e.published * 1000).toLocaleDateString() : "", e.seconds ? minutes(e.seconds * 1000) : "", !e.done && e.ms ? `at ${clock(e.ms)}` : ""].filter(Boolean).join(" · ") })),
      el("td", { className: "r", text: e.seconds ? clock(e.seconds * 1000) : "" })));
    body.replaceChildren(head,
      el("div", { className: "mu-actions" }, el("button", { type: "button", className: "mu-btn", text: s.followed ? "Unfollow" : "Follow", onclick: () =>
        ask({ do: s.followed ? "podcastUnfollow" : "podcastFollow", url: s.feed }).then(() => ask({ do: "podcasts" })).then((p) => { podcasts = p.feeds; drawSide(whole(lib)); drawMain(); }, fail) })),
      el("table", { className: "mu-table" }, el("thead", {}, el("tr", {}, el("th", { text: "" }), el("th", { text: "Episode" }), el("th", { className: "r", text: "Time" }))), el("tbody", {}, ...rows)));
  }, (e) => body.replaceChildren(el("p", { className: "mu-empty", text: `The feed did not open: ${e}` })));
  return body;
}

// what the person listened to: kept in their own storage, never sent anywhere; the year's recap at the end
function historyView() {
  const body = el("div", {}, el("p", { className: "mu-empty", text: "Loading…" }));
  const head = el("div", { className: "mu-hero" }, el("div", {}, el("span", { className: "kind", text: "Private" }), el("h1", { text: "Listening" })));
  head.style.setProperty("--h", hue("Listening"));
  const row = (s) => tile({ name: s.title, sub: [s.artist, s.plays ? plural(s.plays, "play") : ""].filter(Boolean).join(" · "), art: s.art }, () => play([s.id], 0));
  const names = (title, v) => v.length ? el("section", {}, el("h2", { text: title }), el("ol", {}, ...v.slice(0, 5).map((x) => el("li", { text: `${x.name} · ${plural(x.plays, "play")}` })))) : null;
  ask({ do: "history" }).then((h) => {
    const r = h.recap;
    body.replaceChildren(...[
      h.paused ? el("p", { className: "mu-empty", text: "History is paused in Music settings: nothing new is kept." }) : null,
      h.recent.length ? shelf("Played lately", h.recent.slice(0, 12).map(row)) : el("p", { className: "mu-empty", text: "Songs you play will be listed here. A song counts once you have heard over half of it." }),
      h.most.length ? shelf("Most played this month", h.most.slice(0, 12).map(row)) : null,
      r.plays ? el("section", { className: "mu-recap" }, el("h2", { text: `Your ${r.year}` }),
        el("p", { text: `${plural(r.plays, "play")} · ${plural(r.minutes, "minute")} · ${plural(r.days, "day")} with music` }),
        ...[names("Artists", r.artists), names("Albums", r.albums), names("Genres", r.genres)].filter(Boolean)) : null].filter(Boolean));
  }, (e) => body.replaceChildren(el("p", { className: "mu-empty", text: `Could not read the history: ${e}` })));
  return el("div", { className: "mu-podcast" }, head, body);
}

// internet radio: stations of the Radio Browser directory, searched by the words typed (only those are sent)
function radioView() {
  const list = el("div", { className: "mu-cards" }, el("p", { className: "mu-empty", text: "Search stations by name, or by a kind of music such as jazz or news." }));
  const find = el("input", { type: "search", className: "mu-name", placeholder: "Search radio stations", ariaLabel: "Search radio stations",
    onkeydown: (k) => {
      if (k.key !== "Enter" || !find.value.trim()) return;
      list.replaceChildren(el("p", { className: "mu-empty", text: "Searching…" }));
      ask({ do: "radioSearch", name: find.value }).then((r) => {
        list.replaceChildren(...(r.stations.length ? r.stations.map((st) => tile({ name: st.name, sub: [st.country, st.codec.toUpperCase(), st.kbps ? `${st.kbps} kbps` : ""].filter(Boolean).join(" · "), art: null },
          () => ask({ do: "radioPlay", id: st.id }).then((s) => { outputError = ""; status = s; drawBar(); }, (e) => { outputError = String(e); drawBar(); }))) : [el("p", { className: "mu-empty", text: "No stations found." })]));
      }, (e) => list.replaceChildren(el("p", { className: "mu-empty", text: `The directory did not answer: ${e}` })));
    } });
  const head = el("div", { className: "mu-hero" }, el("div", {}, el("span", { className: "kind", text: "Live" }), el("h1", { text: "Radio" })));
  head.style.setProperty("--h", hue("Radio"));
  setTimeout(() => find.focus());
  return el("div", { className: "mu-podcast" }, head, find, list);
}

// the Internet Archive's audio: searched by the words typed (only those are sent), played from the Archive
function archiveView() {
  const list = el("div", { className: "mu-cards" }, el("p", { className: "mu-empty", text: "Search the Archive's free audio: live recordings, old records, spoken word." }));
  const find = el("input", { type: "search", className: "mu-name", placeholder: "Search the Internet Archive", ariaLabel: "Search the Internet Archive",
    onkeydown: (k) => {
      if (k.key !== "Enter" || !find.value.trim()) return;
      list.replaceChildren(el("p", { className: "mu-empty", text: "Searching…" }));
      ask({ do: "archiveSearch", words: find.value }).then((r) => {
        list.replaceChildren(...(r.items.length ? r.items.map((i) => tile({ name: i.title, sub: i.creator, art: null }, () => show({ kind: "archiveitem", id: i.id }))) : [el("p", { className: "mu-empty", text: "Nothing found." })]));
      }, (e) => list.replaceChildren(el("p", { className: "mu-empty", text: `The Archive did not answer: ${e}` })));
    } });
  const head = el("div", { className: "mu-hero" }, el("div", {}, el("span", { className: "kind", text: "Free catalogue" }), el("h1", { text: "Internet Archive" })));
  head.style.setProperty("--h", hue("Internet Archive"));
  const body = el("div", { className: "mu-podcast" }, head, find, list);
  setTimeout(() => find.focus());
  return body;
}

function archiveItemView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Asking the Archive…" }));
  ask({ do: "archiveItem", id: view.id }).then((r) => {
    const head = el("div", { className: "mu-hero" }, cover(r.item.title, null), el("div", {}, el("span", { className: "kind", text: "Internet Archive" }), el("h1", { text: r.item.title }), el("span", { className: "by", text: r.item.creator })));
    head.style.setProperty("--h", hue(r.item.title));
    const play = (f) => ask({ do: "archivePlay", id: r.item.id, file: f.name }).then((s) => { outputError = ""; status = s; drawBar(); }, (e) => { outputError = String(e); drawBar(); });
    const rows = r.files.map((f) => el("tr", { tabIndex: 0, onclick: () => play(f), onkeydown: (k) => { if (k.key === "Enter") play(f); } },
      el("td", { className: "n", text: f.track ?? "" }), el("td", {}, el("b", { text: f.title }), el("small", { text: f.format })), el("td", { className: "r", text: f.seconds ? clock(f.seconds * 1000) : "" })));
    body.replaceChildren(head, rows.length ? el("table", { className: "mu-table" }, el("thead", {}, el("tr", {}, el("th", { text: "#" }), el("th", { text: "Title" }), el("th", { className: "r", text: "Time" }))), el("tbody", {}, ...rows))
      : el("p", { className: "mu-empty", text: "This item has no audio files we can play." }));
  }, (e) => body.replaceChildren(el("p", { className: "mu-empty", text: `The Archive did not answer: ${e}` })));
  return body;
}

// another Subsonic server: its newest albums, or a search of it; opening one lists its songs
function serverView() {
  const id = view.id;
  const name = servers.find((v) => v.id === id)?.name ?? "Server";
  const body = el("div", { className: "mu-podcast" });
  const list = el("div", { className: "mu-cards" });
  const find = el("input", { type: "search", className: "mu-name", placeholder: `Search ${name}`, ariaLabel: `Search ${name}`,
    onkeydown: (k) => { if (k.key === "Enter") load(find.value); } });
  const load = (query) => {
    list.replaceChildren(el("p", { className: "mu-empty", text: "Asking the server…" }));
    ask({ do: "serverBrowse", id, query }).then((r) => {
      list.replaceChildren(
        ...r.albums.map((a) => tile({ name: a.name, sub: a.artist, art: null }, () => show({ kind: "serveralbum", id, album: a.id }))),
        ...r.songs.map((so) => tile({ name: so.title, sub: so.artist, art: null }, () => serverPlay(id, null, so.id))));
      if (!r.albums.length && !r.songs.length) list.replaceChildren(el("p", { className: "mu-empty", text: "Nothing found." }));
    }, (e) => list.replaceChildren(el("p", { className: "mu-empty", text: `The server did not answer: ${e}` })));
  };
  const head = el("div", { className: "mu-hero" }, el("div", {}, el("span", { className: "kind", text: "Server" }), el("h1", { text: name })));
  head.style.setProperty("--h", hue(name));
  body.append(head, find,
    el("div", { className: "mu-actions" }, el("button", { type: "button", className: "mu-btn", text: "Remove this server", onclick: () => {
      if (!confirm(`Remove ${name}? Its albums stay on the server; only this link to it goes.`)) return;
      ask({ do: "serverRemove", id }).then(() => ask({ do: "servers" })).then((p) => { servers = p.servers; drawSide(whole(lib)); show({ kind: "home" }); }, fail);
    } })), list);
  load("");
  return body;
}

function serverAlbumView() {
  const body = el("div", { className: "mu-podcast" }, el("p", { className: "mu-empty", text: "Asking the server…" }));
  ask({ do: "serverAlbum", id: view.id, album: view.album }).then((r) => {
    const head = el("div", { className: "mu-hero" }, cover(r.album.name, null), el("div", {}, el("span", { className: "kind", text: "Album on a server" }), el("h1", { text: r.album.name }),
      el("span", { className: "by" }, el("b", { text: r.album.artist }), r.album.year ? ` · ${r.album.year}` : "")));
    head.style.setProperty("--h", hue(r.album.name));
    const rows = r.songs.map((so) => el("tr", { tabIndex: 0, onclick: () => serverPlay(view.id, r.album.id, so.id), onkeydown: (k) => { if (k.key === "Enter") serverPlay(view.id, r.album.id, so.id); } },
      el("td", { className: "n", text: so.track ?? "" }), el("td", {}, el("b", { text: so.title }), el("small", { text: so.artist })), el("td", { className: "r", text: so.seconds ? clock(so.seconds * 1000) : "" })));
    body.replaceChildren(head, el("table", { className: "mu-table" }, el("thead", {}, el("tr", {}, el("th", { text: "#" }), el("th", { text: "Title" }), el("th", { className: "r", text: "Time" }))), el("tbody", {}, ...rows)));
  }, (e) => body.replaceChildren(el("p", { className: "mu-empty", text: `The server did not answer: ${e}` })));
  return body;
}

function serverPlay(id, album, song) {
  ask({ do: "serverPlay", id, album: album ?? "", song }).then((s) => { outputError = ""; status = s; drawBar(); }, (e) => { outputError = String(e); drawBar(); });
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
    ask({ do: "serverAdd", name: name.value, base: base.value, user: user.value, password: pass.value }).then((r) => ask({ do: "servers" }).then((p) => { servers = p.servers; close(); chip = "servers"; show({ kind: "server", id: r.id }); }), (e) => { note.textContent = String(e); });
  };
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Add a server" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Add a server" }), el("button", { type: "button", className: "mu-ctl", ariaLabel: "Close", onclick: close }, icon("x"))),
      el("div", { className: "mu-modal-body" }, name, base, user, pass, note, el("div", { className: "mu-modal-row" }, el("button", { type: "button", className: "mu-play wide", text: "Add", onclick: go })))));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); if (e.key === "Enter") go(); });
  page.append(modal);
  base.focus();
}

function playEpisode(feed, episode) {
  ask({ do: "podcastPlay", url: feed, episode }).then((s) => { outputError = ""; status = s; drawBar(); drawMain(); }, (e) => { outputError = String(e); drawBar(); });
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
          for (let i = 0; i < r.feeds.length; i++) if (boxes[i].checked) await ask({ do: "podcastFollow", url: r.feeds[i].feed }).catch(() => {});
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
      }, (e) => results.replaceChildren(el("p", { className: "mu-modal-note", text: String(e) })));
    } });
  body.append(url, term, results, el("div", { className: "mu-modal-row" }, opml, el("button", { type: "button", className: "mu-btn", text: "Follow", onclick: () => url.value.trim() && follow(url.value.trim()) })));
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Follow a podcast" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Follow a podcast" }), el("button", { type: "button", className: "mu-ctl", ariaLabel: "Close", onclick: close }, icon("x"))), body));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); if (e.key === "Enter" && e.target === url && url.value.trim()) follow(url.value.trim()); });
  page.append(modal);
  url.focus();
}

function albumView(l) {
  const a = l.albums.find((x) => x.id === view.id);
  if (!a) return el("p", { className: "mu-empty", text: "That album is not here any more." });
  const add = el("button", { type: "button", className: "mu-btn", text: "Add to playlist", onclick: (e) => playlistMenu(e.currentTarget, a.tracks) });
  const remove = el("button", { type: "button", className: "mu-btn", text: "Remove album", onclick: () => removeSongs(a.tracks, `“${a.title}”`) });
  return listing({ kind: "Album", group: `album:${a.id}`, title: a.title, art_: a.art, ids: a.tracks, actions: [starButton("album", a.id, a.title, "big"), add, remove],
    byline: [el("b", { text: a.artist || "Unknown artist" }), ` · ${[a.year, plural(a.tracks.length, "song"), minutes(a.ms)].filter(Boolean).join(" · ")}`] });
}
function playlistView(l) {
  const p = l.playlists.find((x) => x.id === view.id);
  if (!p) return el("p", { className: "mu-empty", text: "That playlist is not here any more." });
  return listing({ kind: "Playlist", group: `playlist:${p.id}`, title: p.name, ids: p.tracks, list: p.id, byline: [plural(p.tracks.length, "song")],
    actions: [el("button", { type: "button", className: "mu-btn", text: "Rename", onclick: () => renamePlaylist(p.id) }),
      el("button", { type: "button", className: "mu-btn", text: "Delete playlist", onclick: () => deletePlaylist(p.id) })] });
}
function artistView(l) {
  const a = l.artists.find((x) => x.id === view.id);
  if (!a) return el("p", { className: "mu-empty", text: "That artist is not here any more." });
  return listing({ kind: "Artist", title: a.name, ids: a.tracks, actions: [starButton("artist", a.id, a.name, "big")], byline: [`${plural(a.albums, "album")} · ${plural(a.tracks.length, "song")}`] });
}
function starredView(l) {
  const mine = new Set(l.stars ?? []);
  const ids = l.songs.filter((s) => mine.has(`t:${s.id}`)).map((s) => s.id);
  const albums = l.albums.filter((a) => mine.has(`al:${a.id}`));
  return [...listing({ kind: "Playlist", title: "Starred", ids, byline: [plural(ids.length, "song")] }),
    shelf("Starred albums", albums.map((a) => tile(albumItem(a), () => show({ kind: "album", id: a.id }))))];
}
function songsView(l) {
  return listing({ kind: "Library", title: "Songs", ids: l.songs.map((s) => s.id), byline: [plural(l.songs.length, "song")] });
}
function searchView(l) {
  const q = query.toLowerCase();
  const has = (s) => [s.title, s.artist, s.album].some((x) => (x || "").toLowerCase().includes(q));
  const found = l.songs.filter(has);
  const albums = l.albums.filter((a) => `${a.title} ${a.artist}`.toLowerCase().includes(q));
  return [el("h1", { className: "mu-h1", text: `Results for “${query}”` }),
    shelf("Albums", albums.map((a) => tile(albumItem(a), () => show({ kind: "album", id: a.id })))),
    ...(found.length ? listing({ kind: "Songs", title: "Songs", ids: found.map((s) => s.id), byline: [plural(found.length, "match")] }).slice(2) : []),
    found.length || albums.length ? null : el("p", { className: "mu-empty", text: "Nothing in your music matches that." })];
}

// ---- the bar

// the row of the song (or episode) playing is the one lit, whichever the list was drawn at
function markNow() {
  const id = status?.podcast ? status.podcast.episode : status?.track;
  for (const row of page?.querySelectorAll(".mu-table tbody tr[data-id]") ?? []) row.classList.toggle("now", row.dataset.id === id);
}

// why nothing plays, when no sound output opened: shown on the player until a song plays
let outputError = "";

function drawBar() {
  const bar = page?.querySelector(".mu-bar");
  if (!bar) return;
  markNow();
  // the volume is being dragged: the bar is left as it is until it is let go
  if (volDrag) return;
  const s = status;
  const cur = s?.podcast ? { title: s.podcast.title, artist: s.podcast.show, art: null, lyrics: false } : s?.track ? songs().get(s.track) : null;
  const playing = Boolean(s?.playing);
  // a song no longer in the library: the bar is empty, unless it still sounds
  const on = Boolean(cur || (s?.track && playing));
  if (!on || (panel === "lyrics" && !cur?.lyrics)) panel = null;
  const btn = (label, name, onclick, extra = "") => el("button", { type: "button", className: `mu-ctl ${extra}`, ariaLabel: label, onclick, disabled: !on }, icon(name));
  const control = (op, more = {}) => () => {
    if (castTo) {
      // the speaker is what is played: the controls go to it
      const playingNow = Boolean(status?.playing);
      const go = op === "next" || op === "previous" ? ask({ do: "castStart", advance: op })
        : op === "seek" ? ask({ do: "castDo", op: "seek", ms: more.ms })
        : op === "toggle" || op === "play" || op === "pause" ? ask({ do: "castDo", op: op === "toggle" ? (playingNow ? "pause" : "play") : op })
        : ask({ do: "control", op, ...more });
      return go.then(() => ask({ do: "status" })).then((n) => { status = n; drawBar(); }, fail);
    }
    return ask({ do: "control", op, ...more }).then((n) => { status = n; drawBar(); }, fail);
  };
  const pct = on && s.length ? Math.min(100, (s.ms / s.length) * 100) : 0;
  const seek = el("input", { type: "range", className: "mu-seek", min: 0, max: 1000, value: on && s.length ? Math.round((s.ms / s.length) * 1000) : 0, ariaLabel: "Position", disabled: !on || !s.length,
    onchange: () => control("seek", { ms: Math.round((seek.value / 1000) * s.length) })() });
  seek.style.setProperty("--p", `${pct}%`);
  bar.replaceChildren(
    el("div", { className: "mu-now" }, cur ? cover(cur.title, cur.art) : null,
      el("span", {}, el("b", { text: cur?.title ?? (on ? "A song no longer in your music" : "Nothing playing") }), el("small", { text: cur ? cur.artist || "Unknown artist" : "" }))),
    el("div", { className: "mu-mid" },
      el("div", { className: "mu-ctls" },
        btn("Previous", "previous", control("previous")),
        el("button", { type: "button", className: "mu-ctl big", ariaLabel: playing ? "Pause" : "Play", disabled: !on, onclick: control("toggle") }, icon(playing ? "pause" : "play")),
        btn("Next", "next", control("next"))),
      el("div", { className: "mu-prog" }, el("span", { text: on ? clock(s.ms) : "" }), seek, el("span", { text: on ? clock(s.length) : "" }))),
    el("div", { className: "mu-right" },
      el("button", { type: "button", className: `mu-tab${panel === "lyrics" ? " on" : ""}`, text: "Lyrics", disabled: !cur?.lyrics, onclick: () => { panel = panel === "lyrics" ? null : "lyrics"; drawPanel(); } }),
      el("button", { type: "button", className: `mu-tab${panel === "queue" ? " on" : ""}`, text: "Queue", disabled: !on || !s.queue?.length, onclick: () => { panel = panel === "queue" ? null : "queue"; drawPanel(); } }),
      volBox,
      el("button", { type: "button", className: "mu-out", title: "Where it plays", ariaLabel: "Choose where it plays", text: castTo ? `On ${castTo}` : "This device", onclick: (e) => speakerMenu(e.currentTarget) })),
    ...(s?.error || outputError ? [el("p", { className: "mu-error", role: "alert", text: s?.error || outputError })] : []));
  showVolume();
  drawPanel();
}

function drawPanel() {
  page.querySelector(".mu-panel-over")?.remove();
  if (!panel || !status) return;
  const box = el("aside", { className: "mu-panel-over", ariaLabel: panel === "queue" ? "Queue" : "Lyrics" });
  if (panel === "queue") {
    const all = songs();
    box.append(el("h2", { text: "Queue" }), ...status.order.map((i, n) => {
      const s = all.get(status.queue[i]);
      return s ? el("button", { type: "button", className: `mu-q${n === status.at ? " now" : ""}`, onclick: () => play(status.queue, i) }, el("b", { text: s.title }), el("small", { text: s.artist })) : null;
    }));
  } else if (status.track) {
    box.append(el("h2", { text: "Lyrics" }), el("p", { className: "mu-empty", text: "Opening…" }));
    ask({ do: "lyrics", track: status.track }).then((l) => {
      const lines = l.synced?.length ? l.synced.map(([ms, t]) => el("p", { className: Number(status.ms) >= ms ? "past" : "", text: t })) : [el("p", { text: l.plain ?? "No lyrics for this song." })];
      box.querySelector("p")?.remove();
      box.append(...lines);
    }, () => {});
  }
  page.append(box);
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
      ask({ do: "playlistSave", name: name.value, tracks: ids }).then(() => ask({ do: "open" })).then((l) => { lib = l; close(); draw(whole(l)); }, fail);
    } });
    body.replaceChildren(el("p", { className: "mu-modal-note", text: `${matched} of ${r.lines.length} songs are in your music; the rest are left out.` }), name,
      el("div", { className: "mu-lines" }, ...rows), el("div", { className: "mu-modal-row" }, el("button", { type: "button", className: "mu-btn", text: "Back", onclick: () => body.replaceChildren(text, el("div", { className: "mu-modal-row" }, pick, go_)) }), save));
  }
  const modal = el("div", { className: "mu-modal", role: "dialog", ariaModal: "true", ariaLabel: "Import a playlist" },
    el("div", { className: "mu-modal-card" }, el("div", { className: "mu-modal-head" }, el("h2", { text: "Import a playlist" }), el("button", { type: "button", className: "mu-ctl", ariaLabel: "Close", onclick: close }, icon("x"))), body));
  modal.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); });
  page.append(modal);
  text.focus();
}

export const screens = { music };
