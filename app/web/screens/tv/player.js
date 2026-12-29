// A film on a TV, by a remote: OK pauses, left and right go back and on, down
// opens the subtitles, Back ends it. The bytes come in ranges as Photos'
// videos do (shared/video/video.js); nothing is saved.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { langName, parseVtt } from "../movies/subtitles.js";
import { play as playVideo } from "../../shared/video/video.js";
import { focus, focused, move } from "./remote.js";

// how long the bar stays once nothing is pressed, and how long after the last
// press of an arrow the film goes there
const IDLE_MS = 3500, SETTLE_MS = 450;
// a place is worth keeping from here on, in seconds in, and is kept as often
// as on the other devices (progress.rs) while the film plays
const STARTED = 30, SAVE_EVERY = 120000;
let now = null;
// the subtitles last chosen: the next episode has them too
let language = null;
export const playing = () => now !== null;

const clock = (t) => {
  const s = Math.max(0, Math.floor(t || 0)), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${x}` : `${m}:${x}`;
};

const CAST = "This TV cannot play this film as it is stored. Open it on your phone or computer and cast it to this TV.";
// `place`: told where it was stopped; none, and that is kept nowhere
export function playFilm({ f, at, ask, url, name, place, closed, cannot = CAST }) {
  closePlayer(false);
  const plays = ["mp4", "m4v", "mov"].includes(f.container) && window.MediaSource;
  const source = plays ? new MediaSource() : null;
  const video = el("video", { className: "tv-video", playsInline: true, preload: "auto", ...(source ? { src: URL.createObjectURL(source) } : {}) });
  const words = el("p", { className: "tv-cue" });
  const gone = el("i"), time = el("span", { className: "tv-time" }), mark = el("span", { className: "tv-state" });
  const subs = el("p", { className: "tv-hint" });
  const over = el("div", { className: "tv-controls" }, el("h1", { text: name }),
    el("div", { className: "tv-seek" }, mark, el("span", { className: "tv-bar" }, gone), time), subs);
  const wait = el("p", { className: "tv-wait", role: "status", text: "Loading", hidden: true });
  const page = el("section", { className: "tv-player" }, video, words, wait, over);
  const p = now = { page, video, ask, f, place, closed, menu: null, stop: () => {}, cues: [], chosen: -1, target: null, held: 0, refused: false, of: () => (Number.isFinite(video.duration) && video.duration) || f.ms / 1000 };
  document.body.append(page);
  document.getElementById("view").inert = true;

  p.paint = () => {
    const t = p.target ?? video.currentTime;
    gone.style.width = `${Math.min(100, (100 * t) / (p.of() || 1))}%`;
    time.textContent = `${clock(t)} / ${clock(p.of())}`;
    mark.replaceChildren(icon(video.paused ? "play" : "pause", 22));
    subs.replaceChildren(...(f.subtitles.length ? [icon("down", 16), `Subtitles: ${p.chosen < 0 ? "off" : langName(f.subtitles[p.chosen][0]) || `${p.chosen + 1}`}`] : []));
    const cue = p.cues.find((c) => c.from <= video.currentTime && video.currentTime < c.to);
    if (words.textContent !== (cue?.text ?? "")) words.textContent = cue?.text ?? "";
  };
  p.wake = () => {
    page.classList.remove("idle");
    clearTimeout(p.idle);
    p.idle = setTimeout(() => { if (!video.paused && !p.menu && p.target === null) page.classList.add("idle"); }, IDLE_MS);
    p.paint();
  };
  const refused = (why) => {
    if (now !== p) return;
    console.info(`the film: ${why}`);
    p.refused = true;
    wait.hidden = true;
    page.classList.add("refused");
    const back = el("c-button", { label: "Back", onclick: () => closePlayer(true) });
    over.replaceChildren(el("h1", { text: name }), el("p", { text: cannot }), el("div", { dataset: { line: "" } }, back));
    focused(over);
  };
  // the film's own time, and what waits for bytes says so after a moment
  for (const k of ["timeupdate", "play", "pause", "seeked", "durationchange"]) video.addEventListener(k, () => { if (now === p && !p.refused) p.paint(); });
  let slow = null;
  const waits = () => { clearTimeout(slow); slow = setTimeout(() => { if (now === p && !p.refused && video.readyState < 3) wait.hidden = false; }, 600); };
  for (const k of ["waiting", "seeking"]) video.addEventListener(k, waits);
  for (const k of ["playing", "canplay", "seeked"]) video.addEventListener(k, () => { clearTimeout(slow); wait.hidden = true; });
  video.addEventListener("pause", () => { p.wake(); keep(p); });
  p.saving = setInterval(() => { if (!video.paused) keep(p); }, SAVE_EVERY);
  // the last of it is shown, and nothing comes after: the engine waits there
  // for more, as nobody tells it that this was all
  const ended = () => { if (now === p && !p.refused && !video.paused && p.target === null && p.of() - video.currentTime < 0.5) closePlayer(true); };
  for (const k of ["ended", "waiting", "timeupdate"]) video.addEventListener(k, ended);
  if (!plays) { refused(f.container); return; }
  waits();
  p.stop = playVideo(video, source, url, refused);
  const same = language === null ? -1 : f.subtitles.findIndex(([l]) => l === language);
  if (same >= 0) choose(p, same);
  // where it starts. A pause pressed while the engine goes there can leave it
  // at 0:00 instead, so once there it is looked at again
  p.from = at;
  const go = () => { if (p.from && video.currentTime < p.from - 1) video.currentTime = p.from; };
  video.addEventListener("loadedmetadata", go, { once: true });
  video.addEventListener("seeked", () => { go(); if (video.currentTime >= p.from - 1) p.from = 0; });
  p.wake();
}

// where the film is now, told; not twice the same, and not where it barely began
function keep(p) {
  const at = p.target ?? p.video.currentTime;
  if (now !== p || !p.place || p.refused || Math.floor(at) <= STARTED || Math.floor(at) === p.kept) return;
  p.kept = Math.floor(at);
  p.place(at, p.of());
}
// the same, for the app to keep as it locks
export const stoppedAt = () => {
  const at = now ? Math.floor(now.target ?? now.video.currentTime) : 0;
  return at > STARTED && now.place && !now.refused ? { file: now.f.id, at, paused: now.video.paused } : { paused: now?.video.paused };
};
// the remote's Home, or the TV switched off: nobody watches any more
document.addEventListener("visibilitychange", () => { if (document.hidden) now?.video.pause(); });

// `tell`: whoever opened it hears where it was
export function closePlayer(tell = true) {
  const p = now;
  if (!p) return;
  if (tell) keep(p);
  now = null;
  clearTimeout(p.idle);
  clearInterval(p.saving);
  clearTimeout(p.settle);
  p.stop();
  p.page.remove();
  document.getElementById("view").inert = false;
  if (tell) p.closed();
}

// one step back or on; held down, or pressed again and again, larger ones
function step(p, way, held) {
  p.held = held ? p.held + 1 : 0;
  const by = p.held > 20 ? 60 : p.held > 6 ? 30 : 10;
  p.target = Math.min(Math.max(0, (p.target ?? p.video.currentTime) + way * by), Math.max(0, p.of() - 1));
  clearTimeout(p.settle);
  p.settle = setTimeout(() => { p.from = 0; p.video.currentTime = p.target; p.target = null; p.wake(); if (p.video.paused) keep(p); }, SETTLE_MS);
  p.wake();
}

const toggle = (p) => { if (p.video.paused) p.video.play().catch((e) => console.info(String(e))); else p.video.pause(); p.wake(); };

function menu(p) {
  const pick = (n, text) => el("div", { dataset: { line: "" } }, el("button", { type: "button", className: "tv-choice", /* a line of a menu */ ariaPressed: String(p.chosen === n), dataset: p.chosen === n ? { first: "" } : {},
    onclick: () => { closeMenu(p); language = n < 0 ? null : p.f.subtitles[n][0]; choose(p, n); } }, text, p.chosen === n ? icon("check", 16) : null));
  p.menu = el("div", { className: "tv-menu", role: "group", ariaLabel: "Subtitles" }, pick(-1, "Off"),
    ...p.f.subtitles.map(([lang], n) => pick(n, langName(lang) || `Subtitles ${n + 1}`)));
  p.page.append(p.menu);
  focused(p.menu);
  p.wake();
}
function closeMenu(p) { p.menu?.remove(); p.menu = null; p.wake(); }

async function choose(p, n) {
  [p.chosen, p.cues] = [n, []];
  p.wake();
  if (n < 0) return;
  let cues = null;
  try { cues = parseVtt((await p.ask({ do: "subtitles", item: p.f.subtitles[n][1] })).vtt); } catch (e) { console.info(String(e)); }
  if (now !== p || p.chosen !== n) return;
  if (cues) p.cues = cues; else p.chosen = -1;
  p.wake();
}

// Back: the menu first, then the film
export function playerBack() {
  if (now.menu) closeMenu(now); else closePlayer(true);
}

// a key while a film is there; whether it was used
export function playerKey(e) {
  const p = now;
  if (p.refused) { if (e.key === "Escape") playerBack(); return e.key.startsWith("Arrow") || e.key === "Escape"; }
  if (e.key === "Escape" || e.key === "MediaStop") { if (e.key === "MediaStop") closePlayer(true); else playerBack(); return true; }
  if (p.menu) {
    if (e.key.startsWith("Arrow")) { move(p.menu, e.key); p.wake(); return true; }
    return e.key === "Enter" && e.repeat;
  }
  switch (e.key) {
    case "Enter": case " ": case "MediaPlayPause": if (!e.repeat) toggle(p); return true;
    case "MediaPlay": if (p.video.paused) toggle(p); return true;
    case "MediaPause": if (!p.video.paused) toggle(p); return true;
    case "ArrowLeft": case "MediaRewind": step(p, -1, e.repeat); return true;
    case "ArrowRight": case "MediaFastForward": step(p, 1, e.repeat); return true;
    case "ArrowDown": if (p.f.subtitles.length) menu(p); else p.wake(); return true;
    case "ArrowUp": p.wake(); return true;
    default: return false;
  }
}
