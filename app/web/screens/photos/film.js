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
.ph-film-set .size { font-size: var(--t-sm); color: var(--ink-3); }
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

// Another moment of the film as a photo of its own, or all of it in one
// picture, where what moves is drawn out (a long exposure). Beside the photo,
// which stays as it is
export async function moment({ id, entry }) {
  const long = el("canvas"), small = [];
  let p = null, over = false, way = "one";
  const see = el("div", { className: "see" }, el("img", { src: tileUrl(id), alt: "" }));
  const at = el("c-slider", { label: "Moment", min: 0, max: 0, step: 1, value: 0, format: (k) => secs(small[k]?.t ?? 0) });
  const size = el("div", { className: "size" });
  const show = () => {
    const c = way === "one" ? small[at.value]?.c : long;
    if (c) see.replaceChildren(c);
  };
  at.addEventListener("input", show);
  const ways = el("c-tabs", { tabs: [{ key: "one", label: "One moment" }, { key: "all", label: "Long exposure" }], active: way, onchange: (e) => { way = e.detail; at.hidden = way !== "one"; show(); } });
  // its whole size, as it passes by once more
  const drawn = async () => {
    const { v, close } = await opened(id);
    try {
      const c = el("canvas", { width: v.videoWidth, height: v.videoHeight }), g = c.getContext("2d");
      const from = small[0].t, to = small.at(-1).t;
      if (way === "one") {
        const want = small[at.value].t;
        let best = Infinity;
        await through(v, Math.max(from, want - 0.2), Math.min(to + 0.02, want + 0.1), 0.001, (t) => { if (Math.abs(t - want) < best) { best = Math.abs(t - want); g.drawImage(v, 0, 0); } });
      } else await mean(v, c, from, to + 0.02);
      return c.toDataURL("image/jpeg", 0.95).split(",")[1];
    } finally { close(); }
  };
  const save = el("c-button", { label: "Save as a photo", size: "small", disabled: true, onclick: async () => {
    save.disabled = true;
    try {
      await invoke("photos", { action: { do: "moment", id, picture: await drawn(), at: way === "one" ? Math.round(small[at.value].t * 1000) : null } });
      p.close();
      toast("Saved beside this photo");
    } catch (e) { save.disabled = false; fail(e); }
  } });
  p = popup({ title: "Another moment", className: "small", onclose: () => { over = true; },
    body: el("div", { className: "ph-film-set" }, see, ways, at, size),
    foot: [el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => p.close() }), save] });
  try {
    const { v, close } = await opened(id);
    try {
      const { from, to } = settled(entry.film, v.duration), k = Math.min(1, 480 / Math.max(v.videoWidth, v.videoHeight));
      const some = () => el("canvas", { width: Math.round(v.videoWidth * k), height: Math.round(v.videoHeight * k) });
      [long.width, long.height] = [some().width, some().height];
      const all = sum(long);
      await through(v, from, to, Math.max(1 / 30, (to - from) / 90), (t) => {
        if (over) return;
        const c = some();
        c.getContext("2d").drawImage(v, 0, 0, c.width, c.height);
        small.push({ t, c });
        all.add(c);
      });
      if (!small.length) throw "This film can't be played here";
      all.done();
      size.textContent = `${v.videoWidth} × ${v.videoHeight}${v.videoWidth * v.videoHeight < entry.w * entry.h ? ", smaller than the photo" : ""}`;
    } finally { close(); }
  } catch (e) { p.close(); if (!over) fail(e); return; }
  if (over) return;
  // the range's own end, and its middle first
  at.input.max = small.length - 1;
  at.value = Math.floor(small.length / 2);
  save.disabled = false;
  show();
}
// pictures of one size added up by their light, and their mean drawn in `c`
function sum(c) {
  const g = c.getContext("2d", { willReadFrequently: true }), light = new Float32Array(c.width * c.height * 3);
  let n = 0;
  return {
    add(from) {
      g.drawImage(from, 0, 0, c.width, c.height);
      const d = g.getImageData(0, 0, c.width, c.height).data;
      for (let i = 0, k = 0; i < d.length; i += 4) { light[k++] += d[i] * d[i]; light[k++] += d[i + 1] * d[i + 1]; light[k++] += d[i + 2] * d[i + 2]; }
      n++;
    },
    done() {
      const out = g.createImageData(c.width, c.height), d = out.data;
      for (let i = 0, k = 0; i < d.length; i += 4) { for (let j = 0; j < 3; j++) d[i + j] = Math.round(Math.sqrt(light[k++] / Math.max(1, n))); d[i + 3] = 255; }
      g.putImageData(out, 0, 0);
    },
  };
}
async function mean(v, c, from, to) { const all = sum(c); await through(v, from, to, 1 / 30, () => all.add(v)); all.done(); }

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
