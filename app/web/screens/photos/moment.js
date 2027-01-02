// A Live Photo's or motion photo's film over its picture
// (docs/design/photos-live.md): in the grid under the mouse, for one photo
// while it is held, and with the button Play. Without sound until the person
// turns it on. A film that can't be played leaves the picture as it is.
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke, toast } from "../../app.js";
import { play, release } from "../../shared/video/video.js";
import { addViewAct, drawAgain, onShown } from "./one.js";
import { videoUrl } from "./photos.js";
import { pen } from "./pen.js";

let sound = false; // for as long as the app is open

// from where to where it plays, in seconds
export const settled = (how, long) => { const [a, b] = how?.trim ?? [0, Infinity], to = Math.min(long, b / 1000); return { from: Math.max(0, Math.min(a / 1000, to - 0.1)), to }; };

// The film of `id` over `place`, one at a time; `over`: the element it covers,
// when that is not all of `place`; `how`: as its settings have it (film.js).
// Gives back what ends it. No place: what plays ends
let now = null;
export function film(place, id, { over = null, quiet = true, how = null } = {}) {
  now?.stop();
  if (!place) return null;
  if (!window.MediaSource) { return null; }
  const source = new MediaSource(), src = URL.createObjectURL(source);
  const v = el("video", { className: "ph-moment", playsInline: true, autoplay: true, src, ariaHidden: "true" });
  v.muted = quiet || !sound || how?.sound === false;
  const back = how?.effect === "bounce" ? backwards(v) : null;
  const lay = () => {
    const a = place.getBoundingClientRect(), b = over.getBoundingClientRect();
    Object.assign(v.style, { inset: "auto", left: `${b.left - a.left}px`, top: `${b.top - a.top}px`, width: `${b.width}px`, height: `${b.height}px` });
  };
  // the picture moves while it plays: the strip under it comes, the window changes
  const room = over && new ResizeObserver(lay);
  if (over) { lay(); room.observe(place); room.observe(over); }
  let end = null;
  const one = { id, v, quiet, stop() {
    if (now !== one) return;
    now = null;
    end?.();
    room?.disconnect();
    release(v);
    v.remove();
    back?.stop();
  } };
  now = one;
  // over the picture only once it moves: nothing blank in between
  v.addEventListener("playing", () => v.classList.add("on"), { once: true });
  // the player leaves its stream open, so the window never says it has ended
  // it waits for more at its end, a little sooner where its sound is the shorter
  // (begun anew for one that goes on)
  const ends = () => {
    if (!how?.effect) { one.stop(); return; }
    const again = () => { if (now === one) { v.currentTime = settled(how, v.duration).from; v.play().catch(() => one.stop()); } };
    if (back) { if (!back.going) { v.pause(); back.play(again); } } else again();
  };
  const nearly = (by) => () => { if (!back?.going && v.currentTime > settled(how, v.duration).to - by) ends(); };
  v.addEventListener("timeupdate", nearly(0.05));
  v.addEventListener("waiting", nearly(0.5));
  v.addEventListener("loadedmetadata", () => { const { from } = settled(how, v.duration); if (from) v.currentTime = from; }, { once: true });
  // sound the window does not allow is a film that stands still: none then
  v.addEventListener("canplay", () => v.play().catch(() => one.stop()), { once: true });
  place.append(v);
  end = play(v, source, videoUrl(id), () => one.stop(), (deg) => { if (deg) one.stop(); });
  return one;
}

// A film's way back: its pictures are kept as they pass, and drawn over it the
// other way round. The window plays none backwards
const KEPT = 90, WIDE = 960;
function backwards(v) {
  const all = [], c = el("canvas", { className: "ph-moment", ariaHidden: "true" });
  let over = false, whole = false, last = -1, next = 0;
  const pass = async () => {
    if (over) return;
    next = requestAnimationFrame(pass);
    const t = v.currentTime;
    if (whole || one.going || v.paused || v.seeking || !v.videoWidth || t - last < 0.04 || all.length >= KEPT) return;
    last = t;
    const k = Math.min(1, WIDE / Math.max(v.videoWidth, v.videoHeight));
    try {
      const b = await createImageBitmap(v, { resizeWidth: Math.round(v.videoWidth * k), resizeHeight: Math.round(v.videoHeight * k) });
      if (over) b.close(); else all.push([t, b]);
    } catch { /* this one is left out */ }
  };
  const one = {
    going: false,
    play(then) {
      whole = one.going = true;
      if (over || all.length < 2) { one.going = false; then(); return; }
      all.sort((a, b) => a[0] - b[0]);
      c.style.cssText = v.style.cssText;
      [c.width, c.height] = [all[0][1].width, all[0][1].height];
      const g = pen(c), end = all.at(-1)[0], began = performance.now();
      let at = all.length - 1;
      const draw = () => {
        if (over) return;
        const t = end - (performance.now() - began) / 1000;
        while (at > 0 && all[at][0] > t) at--;
        g.drawImage(all[at][1], 0, 0);
        c.classList.add("on");
        if (at > 0) { requestAnimationFrame(draw); return; }
        one.going = false;
        then();
        // not away before the film stands at its beginning
        v.addEventListener("seeked", () => c.classList.remove("on"), { once: true });
      };
      v.after(c);
      draw();
    },
    stop() { over = true; cancelAnimationFrame(next); c.remove(); for (const [, b] of all) b.close(); all.length = 0; },
  };
  next = requestAnimationFrame(pass);
  return one;
}

// whether they play by themselves (Settings of Photos); asked as each page opens
let themselves = Promise.resolve(false);
const ask = () => { themselves = invoke("photos", { action: { do: "switches" } }).then((l) => l.find((x) => x.key === "live")?.on !== false, () => false); };

const REST = 200; // ms the mouse is still on a tile, or a finger on a photo
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

// the grid's: under the mouse. A finger held there selects (select.js)
export function underMouse(scroller) {
  ask();
  let at = null, wait = 0;
  const off = () => { clearTimeout(wait); at = null; if (now?.quiet) now.stop(); };
  scroller.addEventListener("pointerover", (e) => {
    const b = e.target.closest?.(".ph-tile");
    if (b === at) return;
    off();
    if (e.pointerType !== "mouse" || e.buttons || !b || b.dataset.film === undefined || still()) return;
    at = b;
    wait = setTimeout(async () => { if (await themselves && at === b && b.isConnected && !b.classList.contains("picked")) film(b, b.dataset.id, { how: JSON.parse(b.dataset.film || "null") }); }, REST);
  });
  scroller.addEventListener("pointerleave", off);
  scroller.addEventListener("pointerdown", off);
  scroller.addEventListener("scroll", off, { passive: true });
}

// one photo's: while it is held, and with its button
let shown = null;
const stageOf = () => document.querySelector(".ph-viewer .ph-stage");
const over = (stage) => stage.querySelector("canvas, img");
onShown((one) => {
  if (now && now.id !== one?.id) now.stop();
  if (one && !shown) ask();
  shown = one;
  const stage = one && stageOf();
  if (!stage || stage.dataset.moments !== undefined) return;
  stage.dataset.moments = "";
  let wait = 0, from = null, held = null;
  const end = () => { clearTimeout(wait); from = null; held?.stop(); held = null; };
  stage.addEventListener("pointerdown", (e) => {
    end();
    if (!shown?.entry.film || e.button || !e.isPrimary || stage.classList.contains("zoomed") || e.target.closest("button, video")) return;
    from = [e.clientX, e.clientY];
    for (const t of ["pointerup", "pointercancel"]) addEventListener(t, end, { once: true });
    wait = setTimeout(async () => { const id = shown?.id; if (await themselves && from && shown?.id === id && over(stage)) held = film(stage, id, { over: over(stage), how: shown.entry.film }); }, REST + 150);
  });
  stage.addEventListener("pointermove", (e) => { if (from && !held && Math.hypot(e.clientX - from[0], e.clientY - from[1]) > 8) end(); });
  // a held finger is the film's, not a menu's
  stage.addEventListener("contextmenu", (e) => { if (held) e.preventDefault(); });
});

const views = ["timeline", "favourites", "search", "hidden", "trash"];
addViewAct({ title: "Play", icon: "play", views, bar: true, fits: (one) => Boolean(one.entry.film),
  does: ({ one }) => { const s = stageOf(); if (now?.id === one.id && !now.quiet) now.stop(); else if (s && over(s)) film(s, one.id, { over: over(s), quiet: false, how: one.entry.film }); } });
addViewAct({ title: "Sound", icon: () => (sound ? "sound" : "mute"), views, bar: true, fits: (one) => Boolean(one.entry.film), on: () => sound,
  does: ({ one }) => { sound = !sound; if (now && !now.quiet) now.v.muted = !sound || one.entry.film.sound === false; drawAgain(one.id); } });

// a part of it saved: what is left out is not in the file (photos_live.rs)
const save = (id, what) => invoke("photos", { action: { do: "download", id, what } }).then((r) => { if (r?.saved) toast("Saved"); }, fail);
addViewAct({ title: "Save as", icon: "download", views, fits: (one) => Boolean(one.entry.film), does: async ({ one: { id, entry } }) => {
  const { menu } = await import("../../kit/menu.js"), from = document.querySelector(".ph-viewer [aria-label='More']");
  if (from) menu(from, [["Picture", "still"], ["Film", "film"], ["Film without sound", "quiet"]].map(([label, what]) => ({ label, onpick: () => save(id, what) })).concat({ label: "GIF", onpick: () => import("./film.js").then((m) => m.gif(id, entry.film)).catch(fail) }), { label: "Save as" });
} });
addViewAct({ title: "Film", icon: "film", views: views.slice(0, 4), fits: (one) => Boolean(one.entry.film), does: async ({ one }) => (await import("./film.js")).plays(one) });
addViewAct({ title: "Another moment", icon: "camera", views: views.slice(0, 3), fits: (one) => Boolean(one.entry.film), does: async ({ one }) => (await import("./film.js")).moment(one) });
