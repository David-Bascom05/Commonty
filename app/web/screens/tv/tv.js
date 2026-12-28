// The app on a TV (docs/design/tv.md, On the TV): the code that lets it in,
// the films and photos it was given, and the player, all by a remote's arrows, OK and
// Back. Nothing is typed here but the TV's PIN, where it has one. The page asks the app one command, "tv".
"use strict";

import "../../kit/logo.js";
import "../../kit/button.js";
import { el, icon } from "../../kit/dom.js";
import { drawQr } from "../../kit/qr.js";
import { albumOpen, albumsPage, leavePhotos, photoKey, photoOpen, photosBack } from "./photos.js";
import { lockScreen } from "./pin.js";
import { focus, focused, move } from "./remote.js";
import { closePlayer, playerBack, playerKey, playing, playFilm, stoppedAt } from "./player.js";

const ask = (action) => window.__TAURI__.core.invoke("tv", { action });
const base = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
const view = document.getElementById("view");
// not answered: what is shown stays, and it is asked again
const logged = (e) => console.info(String(e));

// what the app last said, the films and the albums, which of the two is
// shown, and the title open over them
let shows = null, films = [], albums = [], tab = "films", open = null;
// the app's own rule (progress.rs): less is barely begun, and so near its end
// it was seen
const STARTED = 30;
const seen = (at, of) => of > 0 && (at > of * 0.95 || of - at < 120);

const minutes = (ms) => {
  const m = Math.round(ms / 60000);
  return m >= 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} m` : `${Math.max(1, m)} m`;
};
const clock = (t) => {
  const s = Math.max(0, Math.floor(t)), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${x}` : `${m}:${x}`;
};

// where `f` was stopped, on this TV or another device
function placeOf(f) {
  return f.place?.started ? { at: f.place.at, of: f.place.of, when: f.place.when } : null;
}
const image = (item, kind = "p") => (item ? el("img", { src: `${base}${kind}/${item}`, alt: "", loading: "lazy", decoding: "async", onerror: (e) => e.target.remove() }) : null);
const bar = (p) => {
  if (!p?.of) return null;
  const i = el("i");
  i.style.width = `${Math.min(100, Math.round((100 * p.at) / p.of))}%`;
  return el("span", { className: "tv-bar" }, i);
};
const about = (t) => [t.year, t.kind === "show" ? `${t.files.length} episode${t.files.length === 1 ? "" : "s"}` : minutes(t.files[0].ms)].filter(Boolean).join(" · ");
const label = (f) => (f.season !== null && f.episode !== null ? `S${f.season} E${f.episode}` : "");

// ---- letting it in

function letIn(s) {
  const said = s.said ? el("p", { className: "tv-said", role: "status", text: s.said }) : null;
  if (s.state === "check") {
    return el("section", { className: "tv-gate" }, el("div", { className: "tv-words" },
      el("c-logo", { tone: "light" }), said,
      el("h1", { text: `Let this TV into ${s.name}'s films?` }),
      el("p", { text: "Look at the device that read the code. If it shows these six digits, press Approve there." }),
      el("code", { className: "tv-digits", text: s.check })));
  }
  if (!s.code) {
    return el("section", { className: "tv-gate" }, el("div", { className: "tv-words" },
      el("c-logo", { tone: "light" }), said, el("h1", { text: "Waiting for a connection" }),
      el("p", { text: "The code that lets this TV in appears once it is online." })));
  }
  const qr = el("canvas", { role: "img", ariaLabel: "QR code of the code beside it" });
  if (s.qr.length) drawQr(qr, s.qr);
  return el("section", { className: "tv-gate" },
    el("div", { className: "tv-words" },
      el("c-logo", { tone: "light" }), said,
      el("h1", { text: "Let this TV in" }),
      el("p", { text: "In Commonty on your phone or computer: Settings, Account, Add a device. Scan this, or type:" }),
      el("code", { text: s.code }),
      el("p", { className: "tv-small", text: "Anyone at this TV can then play your films and series. It opens nothing else unless you choose it." })),
    s.qr.length ? qr : null);
}

// ---- the films

const top = () => view.querySelector(".tv-top");
let turning = null;
// the title that has the focus, said above the rows
function tell(t, f) {
  const box = top();
  if (!box) return;
  const p = f && placeOf(f);
  box.querySelector(".tv-about").replaceChildren(
    el("h1", { text: t.name }),
    el("p", { className: "tv-meta", text: [about(t), p?.of ? `${minutes((p.of - p.at) * 1000)} left` : ""].filter(Boolean).join(" · ") }),
    el("p", { className: "tv-text", text: t.overview }));
  clearTimeout(turning);
  // not for each title an arrow held down goes past
  turning = setTimeout(() => box.querySelector(".tv-back").replaceChildren(...[image(t.backdrop)].filter(Boolean)), 200);
}

function card(t, f, line) {
  const p = f && placeOf(f);
  const c = el("button", { type: "button", className: "tv-card", /* a poster to press */ ariaLabel: t.name, dataset: { key: `${line}/${t.id}` },
    onfocus: () => tell(t, f), onclick: () => openTitle(t) },
  el("b", { text: t.name }), image(t.poster), bar(p));
  return c;
}

// the file a title's Play starts: a film's, a series' episode part-way seen,
// or the first after the last one watched
function nextOf(t) {
  const part = t.files.find((f) => placeOf(f));
  if (part) return part;
  const last = t.files.findLastIndex((f) => f.place?.done);
  return t.files[last + 1] ?? t.files[0];
}

// a line of the library is as many cards as go side by side: whole lines are
// quicker to go through than one with everything in it
const ACROSS = 7;
function library() {
  const newest = (a, b) => b.added - a.added;
  const last = (f) => placeOf(f).when ?? 0;
  const going = films.map((t) => [t, t.files.find((f) => placeOf(f))]).filter(([, f]) => f).sort(([, a], [, b]) => last(b) - last(a));
  const lines = (name, list) => {
    if (!list.length) return [];
    const out = [];
    for (let i = 0; i < list.length; i += ACROSS) {
      out.push(el("section", { className: "tv-line" }, i ? null : el("h2", { text: name }),
        el("div", { className: "tv-row", dataset: { line: "" } }, ...list.slice(i, i + ACROSS).map(([t, f]) => card(t, f, name)))));
    }
    return out;
  };
  const row = (list) => list.map((t) => [t, null]);
  const of = (kind) => films.filter((t) => (t.kind === "show") === (kind === "show")).sort((a, b) => a.name.localeCompare(b.name));
  return el("section", { className: "tv-library" }, tabs(),
    el("div", { className: "tv-top" }, el("div", { className: "tv-back" }), el("div", { className: "tv-about" })),
    el("div", { className: "tv-lines" },
      ...lines("Continue watching", going.slice(0, ACROSS)),
      ...lines("Recently added", row([...films].sort(newest).slice(0, ACROSS))),
      ...lines("Films", row(of("film"))),
      ...lines("Series", row(of("show")))));
}

// from the films to the photos and back, where the TV has both
function tabs() {
  if (!films.length || !albums.length) return null;
  const one = (name, text) => el("button", { type: "button", className: "tv-tab", /* one of the TV's two halves */ ariaPressed: String(tab === name), dataset: { key: `tab/${name}` }, text,
    onclick: () => { if (tab !== name) { tab = name; draw(); } } });
  return el("div", { className: "tv-tabs", dataset: { line: "" } }, one("films", "Films"), one("photos", "Photos"));
}
const photos = () => el("section", { className: "tv-library" }, tabs() ?? el("h1", { className: "tv-head", text: "Photos" }),
  albumsPage(albums, { image: (kind, id) => image(id, kind), play: watch }));

function empty(s) {
  return el("section", { className: "tv-gate" }, el("div", { className: "tv-words" }, el("c-logo", { tone: "light" }),
    s.number === null
      ? [el("h1", { text: "Getting your films" }), el("p", { text: `They come from ${s.name}'s devices, the next time one is open.` })]
      : [el("h1", { text: "No films yet" }), el("p", { text: "Add films to Movies on your computer. They then show here." })]));
}

// the page drawn again for what is there now, the focus where it was
function draw() {
  const key = document.activeElement?.dataset?.key;
  open = null;
  leavePhotos();
  if (!albums.length || (tab !== "photos" && !films.length)) tab = films.length ? "films" : "photos";
  view.replaceChildren(films.length || albums.length ? (tab === "photos" ? photos() : library()) : empty(shows));
  const same = key && [...view.querySelectorAll("[data-key]")].find((c) => c.dataset.key === key);
  if (same) focus(same); else focus(view.querySelector(".tv-lines button")) ?? focused(view);
}

// ---- one title

function openTitle(t) {
  const from = document.activeElement?.dataset?.key;
  const page = el("section", { className: "tv-title" });
  open = { t, from, page };
  drawTitle();
  view.querySelector(".tv-library").hidden = true;
  view.append(page);
  focused(page);
}

function drawTitle() {
  const { t, page } = open;
  const f = nextOf(t), p = placeOf(f);
  const press = (text, variant, from, name) => {
    const b = el("c-button", { label: text, variant, icon: from === null ? undefined : "play", onclick: () => start(t, f, from) });
    b.dataset.play = name;
    return b;
  };
  const ep = t.kind === "show" && label(f) ? ` ${label(f)}` : "";
  const seasons = new Map();
  if (t.kind === "show") for (const e of t.files) seasons.set(e.season, [...(seasons.get(e.season) ?? []), e]);
  page.replaceChildren(
    el("div", { className: "tv-back" }, image(t.backdrop)),
    el("div", { className: "tv-about" },
      el("h1", { text: t.name }), el("p", { className: "tv-meta", text: about(t) }), el("p", { className: "tv-text", text: t.overview }),
      el("div", { className: "tv-acts", dataset: { line: "" } },
        press(p ? `Resume${ep} at ${clock(p.at)}` : `Play${ep}`, "primary", p?.at ?? 0, "on"),
        p ? press("Play from the start", "secondary", 0, "start") : null)),
    ...[...seasons].map(([n, list]) => el("section", { className: "tv-line" },
      el("h2", { text: n === null ? "Episodes" : n === 0 ? "Specials" : `Season ${n}` }),
      el("div", { className: "tv-row", dataset: { line: "" } }, ...list.map((e) => el("button", { type: "button", className: "tv-card wide", /* an episode's picture to press */ dataset: { file: e.id },
        onclick: () => start(t, e, placeOf(e)?.at ?? 0) },
      el("span", { className: "tv-still" }, icon("play"), image(e.still), bar(placeOf(e))),
      el("span", { className: "tv-name", text: [e.episode === null ? "" : `E${e.episode}`, e.name].filter(Boolean).join(" · ") })))))));
}

function start(t, f, at) {
  const pressed = document.activeElement;
  const again = pressed?.dataset?.file ? `[data-file="${CSS.escape(f.id)}"]` : ".tv-acts button";
  playFilm({ t, f, at, ask, url: `${base}v/${encodeURIComponent(f.id)}`, name: [t.name, t.kind === "show" ? label(f) : ""].filter(Boolean).join(" · "),
    // kept by the app, for this TV and the person's other devices
    place: (secs, of) => {
      const at = Math.floor(secs), done = seen(secs, of);
      f.place = { at, of: Math.floor(of) || null, when: Math.floor(Date.now() / 1000), done, started: !done && at > STARTED };
      ask({ do: "place", file: f.id, at }).catch(logged);
    },
    closed: () => {
      ask({ do: "stop" }).catch(() => {}); // it only lets memory go
      if (!open) return;
      drawTitle();
      focus(open.page.querySelector(again) ?? focused(open.page));
    } });
}

// a photo album's video: nothing of it is kept
const watch = (p, name, closed) => playFilm({ f: { id: p.id, container: "mp4", ms: p.ms, subtitles: [] }, at: 0, ask, url: `${base}v/${p.id}`, name, place: null,
  cannot: "This TV cannot play this video. Open it on your phone or computer.",
  closed: () => { ask({ do: "stopVideo" }).catch(() => {}); /* it only lets memory go */ closed(); } });

function closeTitle() {
  const { from } = open;
  open = null;
  // it may have been played: Continue watching says so
  view.replaceChildren(library());
  const same = [...view.querySelectorAll("[data-key]")].find((c) => c.dataset.key === from);
  if (same) focus(same); else focused(view);
}

// ---- the remote

const root = () => open?.page ?? view;
// the remote's Back (MainActivity asks): whether it was for the page
window.__back = () => {
  if (playing()) { playerBack(); return true; }
  if (open) { closeTitle(); return true; }
  return photosBack();
};
document.addEventListener("keydown", (e) => {
  if (playing()) { if (playerKey(e)) e.preventDefault(); return; }
  if (photoOpen() && photoKey(e)) { e.preventDefault(); return; }
  if (e.key.startsWith("Arrow")) { e.preventDefault(); move(root(), e.key); }
  else if (locked?.key(e.key)) e.preventDefault();
  // held down, OK is one press
  else if (e.key === "Enter" && e.repeat) e.preventDefault();
  else if (e.key === "Escape" && window.__back()) e.preventDefault();
});

// ---- the PIN: asked for again once nobody is there. The app takes it as
// locked where it has one, and only then

const AWAY_MS = 30 * 60000;
let locked = null, used = Date.now();
const leave = () => ask({ do: "lock", ...stoppedAt() }).then(look).catch(logged);
document.addEventListener("visibilitychange", () => { if (document.hidden) leave(); });
document.addEventListener("keydown", () => { used = Date.now(); }, true);
setInterval(() => {
  if (playing() && !stoppedAt().paused) used = Date.now();
  else if (Date.now() - used > AWAY_MS) { used = Date.now(); leave(); }
}, 15000);

// ---- what the app says, asked from its memory

let drawn = "";
async function look() {
  const s = await ask({ do: "shows" });
  const same = JSON.stringify(s);
  if (same === drawn) return;
  if (s.state === "in") {
    // a newer list waits for the film that plays, and for the title that is open
    if (shows?.state === "in" && (playing() || open || albumOpen())) return;
    // one that does not read takes nothing from the other
    const of = (what) => (s.number === null ? {} : ask({ do: what }).catch((e) => { logged(e); return {}; }));
    [films, albums] = [(await of("films")).titles ?? [], ((await of("albums")).albums ?? []).filter((a) => a.photos.length)];
    [shows, locked] = [s, null];
    draw();
  } else if (s.state === "locked" && locked) {
    locked.say(s.wait);
  } else {
    // removed: what it showed goes at once
    closePlayer(false);
    leavePhotos();
    [films, albums, open, shows, locked] = [[], [], null, s, null];
    if (s.state === "locked") {
      locked = lockScreen(s.wait, (pin) => ask({ do: "unlock", pin }).then(async (r) => { await look(); return r.ok; }));
      view.replaceChildren(locked.page);
      focused(view);
    } else view.replaceChildren(letIn(s));
  }
  drawn = same;
}
const rest = (ms) => new Promise((done) => setTimeout(done, ms));
(async () => { for (;;) { await look().catch(logged); await rest(1000); } })();
// the TV's own work, a step at a time while the page is there: its code, its
// letter, a newer list
(async () => { for (;;) { const s = await ask({ do: "step" }).catch(logged); await rest(s?.ms ?? 5000); } })();
