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

let sound = false; // for as long as the app is open

// The film of `id` over `place`, one at a time; `over`: the element it covers,
// when that is not all of `place`. Gives back what ends it
let now = null;
function film(place, id, { over = null, quiet = true, ended = () => {} } = {}) {
  now?.stop();
  if (!window.MediaSource) { ended(); return null; }
  const source = new MediaSource(), src = URL.createObjectURL(source);
  const v = el("video", { className: "ph-moment", playsInline: true, autoplay: true, src, ariaHidden: "true" });
  v.muted = quiet || !sound;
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
    ended();
  } };
  now = one;
  // over the picture only once it moves: nothing blank in between
  v.addEventListener("playing", () => v.classList.add("on"), { once: true });
  // the player leaves its stream open, so the window never says it has ended
  // it waits for more at its end, a little sooner where its sound is the shorter
  const nearly = (by) => () => { if (v.currentTime > v.duration - by) one.stop(); };
  v.addEventListener("timeupdate", nearly(0.05));
  v.addEventListener("waiting", nearly(0.5));
  // sound the window does not allow is a film that stands still: none then
  v.addEventListener("canplay", () => v.play().catch(() => one.stop()), { once: true });
  place.append(v);
  end = play(v, source, videoUrl(id), () => one.stop(), (deg) => { if (deg) one.stop(); });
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
    wait = setTimeout(async () => { if (await themselves && at === b && b.isConnected && !b.classList.contains("picked")) film(b, b.dataset.id); }, REST);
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
    wait = setTimeout(async () => { const id = shown?.id; if (await themselves && from && shown?.id === id && over(stage)) held = film(stage, id, { over: over(stage) }); }, REST + 150);
  });
  stage.addEventListener("pointermove", (e) => { if (from && !held && Math.hypot(e.clientX - from[0], e.clientY - from[1]) > 8) end(); });
  // a held finger is the film's, not a menu's
  stage.addEventListener("contextmenu", (e) => { if (held) e.preventDefault(); });
});

const views = ["timeline", "favourites", "search", "hidden", "trash"];
addViewAct({ title: "Play", icon: "play", views, bar: true, fits: (one) => Boolean(one.entry.film),
  does: ({ one }) => { const s = stageOf(); if (now?.id === one.id && !now.quiet) now.stop(); else if (s && over(s)) film(s, one.id, { over: over(s), quiet: false }); } });
addViewAct({ title: "Sound", icon: () => (sound ? "sound" : "mute"), views, bar: true, fits: (one) => Boolean(one.entry.film), on: () => sound,
  does: ({ one }) => { sound = !sound; if (now && !now.quiet) now.v.muted = !sound; drawAgain(one.id); } });

// a part of it saved: what is left out is not in the file (photos_live.rs)
const save = (id, what) => invoke("photos", { action: { do: "download", id, what } }).then((r) => { if (r?.saved) toast("Saved"); }, fail);
addViewAct({ title: "Save as", icon: "download", views, fits: (one) => Boolean(one.entry.film), does: async ({ one: { id } }) => {
  const { menu } = await import("../../kit/menu.js"), from = document.querySelector(".ph-viewer [aria-label='More']");
  if (from) menu(from, [["Picture", "still"], ["Film", "film"], ["Film without sound", "quiet"]].map(([label, what]) => ({ label, onpick: () => save(id, what) })), { label: "Save as" });
} });
