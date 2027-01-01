// The bar of a video that is looked at (docs/design/photos-everyday.md): one
// for every video, turned or not, for the window's own differs from system to
// system and turns with a turned picture. Play, the way through it, the time,
// the sound and the whole screen. Space plays and stops it, `m` is the sound
"use strict";

import { el, icon } from "../../kit/dom.js";
import { iconButton } from "./parts.js";

export const clock = (t) => { const s = Math.floor(t || 0), two = (n) => String(n).padStart(2, "0"), h = Math.floor(s / 3600); return `${h ? `${h}:${two(Math.floor(s / 60) % 60)}` : Math.floor(s / 60)}:${two(s % 60)}`; };
// for who does not see it: "1 minute 5 seconds of 2 minutes"
const words = (t) => { const s = Math.floor(t || 0), m = Math.floor(s / 60), of = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`; return [m && of(m, "minute"), (s % 60 || !m) && of(s % 60, "second")].filter(Boolean).join(" "); };
let quiet = false; // the sound was taken away: so it stays for the next one

// for the video `v`, the whole screen for `whole`. `leave()` once it is gone
export function filmBar(v, whole) {
  v.controls = false;
  v.muted = quiet;
  const ours = new AbortController(), on = (t, name, f) => t.addEventListener(name, f, { signal: ours.signal });
  const put = (b, label, glyph, key) => { b.ariaLabel = label; b.title = key ? `${label} (${key})` : label; b.replaceChildren(icon(glyph, 20)); };
  // the end: a stream is left open there, so the video itself never says it
  // has ended, only that it waits for more. Told as "filmend"; played again
  // it is from the start
  const over = () => v.ended || (Number.isFinite(v.duration) && v.duration > 0 && v.duration - v.currentTime < 0.3);
  const plays = () => {
    if (!v.paused) { v.pause(); return; }
    if (over()) v.currentTime = 0;
    v.play().catch(() => { /* taken away meanwhile, or the window wants a press first: it stays stopped */ });
  };
  const play = iconButton("Pause", "pause", plays, { key: "Space" });
  const sound = iconButton("Mute", "sound", () => { quiet = v.muted = !v.muted; }, { key: "m" });
  const full = iconButton("Full screen", "full", () => (document.fullscreenElement ? document.exitFullscreen() : whole.requestFullscreen()).catch((e) => console.info("photos: full screen", e)));
  full.hidden = !document.fullscreenEnabled;
  const time = el("span", { className: "ph-time", text: "0:00" });
  // a hundredth of a second a step: an arrow on it goes five seconds (below)
  const way = el("input", { type: "range", className: "ph-seek", min: 0, max: 0, step: 0.01, value: 0, ariaLabel: "Position", oninput: () => { v.currentTime = Number(way.value); shows(); } }); // the way through it: the kit has no slider
  const shows = () => {
    const long = Number.isFinite(v.duration) ? v.duration : 0;
    way.max = String(long);
    if (!v.seeking) way.value = String(v.currentTime);
    way.style.setProperty("--played", `${long ? (Number(way.value) / long) * 100 : 0}%`);
    way.ariaValueText = `${words(Number(way.value))} of ${words(long)}`;
    time.textContent = `${clock(Number(way.value))} / ${clock(long)}`;
  };
  for (const name of ["timeupdate", "durationchange", "seeked", "loadedmetadata"]) on(v, name, shows);
  const state = () => put(play, v.paused ? "Play" : "Pause", v.paused ? "play" : "pause", "Space");
  for (const name of ["play", "pause"]) on(v, name, state);
  for (const name of ["waiting", "ended"]) on(v, name, () => { if (v.seeking || v.loop || !over()) return; v.pause(); state(); v.dispatchEvent(new Event("filmend")); });
  on(v, "volumechange", () => put(sound, v.muted ? "Sound on" : "Mute", v.muted ? "mute" : "sound", "m"));
  on(document, "fullscreenchange", () => put(full, document.fullscreenElement ? "Leave full screen" : "Full screen", "full"));
  // the mouse pressed on the picture itself; a finger's tap brings the bars
  let finger = false;
  on(v, "pointerdown", (e) => { finger = e.pointerType === "touch"; });
  on(v, "click", () => { if (!finger) plays(); });
  on(way, "keydown", (e) => {
    const by = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5 }[e.key];
    if (!by) return;
    e.preventDefault();
    e.stopPropagation(); // not the next photo
    v.currentTime = Math.min(v.duration || 0, Math.max(0, v.currentTime + by));
  });
  on(document, "keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.repeat || !v.isConnected || e.target.closest?.("button, input:not([type=range]), textarea, select, [contenteditable], .c-veil, [role=menu]")) return;
    if (e.key === " ") plays(); else if (e.key.toLowerCase() === "m") sound.click(); else return;
    e.preventDefault();
  });
  state();
  put(sound, quiet ? "Sound on" : "Mute", quiet ? "mute" : "sound", "m");
  shows();
  return { el: el("div", { className: "ph-controls" }, play, way, time, sound, full), leave: () => ours.abort() };
}
