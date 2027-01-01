// How a Live Photo's film plays (docs/design/photos-live.md): once, over and
// over, or there and back, and from where to where; and a GIF of it. The
// settings are kept in the photo's edit, and the film stays as it was taken.
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { adopt } from "../../kit/style.js";
import { fail, invoke, toast } from "../../app.js";
import { play, release } from "../../shared/video/video.js";
import { film, settled } from "./moment.js";
import { tileUrl, videoUrl } from "./photos.js";

adopt("ph-film-set", `
.ph-film-set { display: grid; gap: 16px; }
.ph-film-set .see { position: relative; aspect-ratio: 4 / 3; max-height: 40vh; margin: 0 auto; width: 100%; overflow: hidden; border-radius: var(--r, 8px); background: #000; }
.ph-film-set .see > * { position: absolute; inset: 0; width: 100%; height: 100%; object-fit: contain; }
.ph-film-set .line { display: flex; align-items: center; justify-content: space-between; font-size: var(--t-sm); font-weight: 600; }
`);

const LEAST = 0.1, secs = (s) => `${s.toFixed(1)} s`;

// the film of `id` in a player nobody sees, ready to be looked at anywhere
async function opened(id) {
  const source = new MediaSource(), v = el("video", { muted: true, playsInline: true, src: URL.createObjectURL(source), ariaHidden: "true" });
  v.style.cssText = "position:fixed;left:0;top:0;width:2px;height:2px;opacity:0;pointer-events:none";
  document.body.append(v);
  let stop = null;
  const close = () => { stop?.(); release(v); v.remove(); };
  try {
    await new Promise((ok, no) => {
      v.addEventListener("loadeddata", ok, { once: true });
      stop = play(v, source, videoUrl(id), () => no("This film can't be played here"), (deg) => { if (deg) no("This film can't be played here"); });
      setTimeout(no, 20000, "This film can't be played here");
    });
    v.pause();
    return { v, close };
  } catch (e) { close(); throw e; }
}
// each picture of it between these, `apart` seconds, as it plays through once:
// the player is slow to jump from one to the next
const through = (v, from, to, apart, draw) => new Promise((ok, no) => {
  let next = from, stood = 0, last = -1;
  const look = () => {
    const t = v.currentTime;
    if (t !== last) { last = t; stood = performance.now(); }
    if (!v.seeking && t >= next && t < to) { draw(t); next = Math.max(next + apart, t + apart / 2); }
    if (t >= to - 0.02 || (t > to - 0.5 && performance.now() - stood > 500)) { v.pause(); ok(); return; }
    if (performance.now() - stood > 10000) { no("This film can't be played here"); return; }
    requestAnimationFrame(look);
  };
  stood = performance.now();
  if (Math.abs(v.currentTime - from) > 0.02) v.currentTime = from;
  v.play().then(look, no);
});

// 12 pictures a second and 480 points wide: what a GIF is good for
export async function gif(id, how) {
  const { v, close } = await opened(id);
  try {
    const { from, to } = settled(how, v.duration), apart = Math.max(1 / 12, (to - from) / 60);
    const k = Math.min(1, 480 / Math.max(v.videoWidth, v.videoHeight));
    const c = el("canvas", { width: Math.round(v.videoWidth * k), height: Math.round(v.videoHeight * k) }), g = c.getContext("2d"), all = [];
    await through(v, from, to, apart, () => { g.drawImage(v, 0, 0, c.width, c.height); all.push(c.toDataURL("image/jpeg", 0.92).split(",")[1]); });
    if (!all.length) throw "This film can't be played here";
    const back = how.effect === "bounce" ? all.slice(1, -1).reverse() : [];
    const r = await invoke("photos", { action: { do: "download", id, what: "gif", ms: Math.round(((to - from) * 1000) / all.length), frames: [...all, ...back] } });
    if (r?.saved) toast("Saved");
  } finally { close(); }
}

// the one dialog of it; `one`: the photo shown (one.js)
export async function plays({ id, entry }) {
  let long;
  try { const f = await opened(id); long = f.v.duration; f.close(); } catch (e) { fail(e); return; }
  const was = entry.film, how = { effect: was.effect ?? null, trim: was.trim ?? null, sound: was.sound !== false };
  const see = el("div", { className: "see" }, el("img", { src: tileUrl(id), alt: "" }));
  let over = false;
  const show = () => { if (!over && see.isConnected) film(see, id, { how: { ...how, effect: how.effect ?? "loop" } }); };
  const effects = el("c-tabs", { tabs: [["once", "Once"], ["loop", "Loop"], ["bounce", "Back and forth"]].map(([key, label]) => ({ key, label })), active: how.effect ?? "once", onchange: (e) => { how.effect = e.detail === "once" ? null : e.detail; show(); } });
  const end = Math.floor(long * 10) / 10, { from, to } = settled(how, end);
  const first = el("c-slider", { label: "Start", min: 0, max: end, step: 0.1, value: from, format: secs });
  const last = el("c-slider", { label: "End", min: 0, max: end, step: 0.1, value: to, format: secs });
  const cut = (moved, other, way) => () => {
    if (last.value - first.value < LEAST) { moved.value = Math.min(end, Math.max(0, moved.value)); other.value = Math.min(end, Math.max(0, moved.value + way * LEAST)); if (last.value - first.value < LEAST - 1e-6) moved.value = other.value - way * LEAST; }
    how.trim = first.value <= 0 && last.value >= end ? null : [Math.round(first.value * 1000), Math.round(last.value * 1000)];
  };
  first.addEventListener("input", cut(first, last, 1));
  last.addEventListener("input", cut(last, first, -1));
  for (const s of [first, last]) s.addEventListener("change", show);
  const sound = el("c-toggle", { label: "Sound", checked: how.sound, onchange: (e) => { how.sound = e.detail; } });
  const save = el("c-button", { label: "Save", size: "small", onclick: async () => {
    save.disabled = true;
    try { entry.film = await invoke("photos", { action: { do: "motion", id, set: how } }); p.close(); toast("Saved"); } catch (e) { save.disabled = false; fail(e); }
  } });
  const p = popup({ title: "Film", className: "small", onclose: () => { over = true; film(null); },
    body: el("div", { className: "ph-film-set" }, see, effects, first, last, el("div", { className: "line" }, el("span", { text: "Sound" }), sound)),
    foot: [el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => p.close() }), save] });
  show();
}
