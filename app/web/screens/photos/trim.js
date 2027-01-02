// Cutting a video shorter (docs/design/photos-editor.md): two ends on one bar.
// Nothing is made again, so it begins at one of the pictures that stand by
// themselves, and the left end goes from one of those to the next. Saved
// beside the video, which stays as it is. Loaded by photos.js only.
"use strict";

import "../../kit/button.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { ready, videoUrl, forgetMonths, nowIn, hiddenView, leftHidden } from "./photos.js";
import { playIn } from "./viewer.js";
import { deskView } from "./editordesk.js";
import { phoneView } from "./editorphone.js";
import { phonePages } from "./phone.js";
import { TABS } from "./tabs.js";

// 83 400 ms: "1:23.4"
export const clock = (ms) => { const t = Math.round(ms / 100); return `${Math.floor(t / 600)}:${String(Math.floor(t / 10) % 60).padStart(2, "0")}.${t % 10}`; };
// where the left end goes when it is put at `v`: the nearest it can begin at
// before `end`, and by a key (`step` is its way) one further than `was`
export function begins(starts, v, was, end, step = 0) {
  const can = starts.filter((s) => s < end);
  if (step > 0) return can.find((s) => s > was) ?? was;
  if (step < 0) return can.findLast((s) => s < was) ?? was;
  return can.reduce((a, s) => (Math.abs(s - v) < Math.abs(a - v) ? s : a), can[0] ?? 0);
}

export const photoTrim = {
  frame: "app",
  service: "Photos",
  sub: true,
  render(p) {
    nowIn(hiddenView(p.view));
    const back = () => go("photo", { id: p.id, media: 1, view: p.view, month: p.month, from: p.from });
    photoTrim.back = () => { back(); return true; };
    let over = false, film = null, from = 0, to = 0, stop = null, video = null, tick = 0, saving = false;
    const stage = el("div", { className: "ph-ed-stage" });
    let view = null, bar = [];
    const put = (...tools) => { bar = tools; if (tools.length) view.put(view.phone ? [[time], tools.filter((t) => t !== time)] : tools); };
    const kept = el("i"), here = el("b"), time = el("span", { className: "ph-trim-time", role: "status" });
    const end = (label) => el("c-slider", { bare: true, label, min: 0, max: film.duration, step: 1, format: clock });
    let left, right;
    const toggle = iconButton("Play", "play", () => {
      if (!video.paused) { video.pause(); return; }
      if (now() < from - 50 || now() >= to - 50) video.currentTime = from / 1000;
      video.play();
    }, { key: "Space" });
    const save = el("c-button", { label: "Save", size: "tiny", disabled: true, onclick: async () => {
      saving = true;
      draw();
      save.label = "Saving";
      video?.pause();
      try {
        const made = await invoke("photos", { action: { do: "trim", id: p.id, from, to } });
        forgetMonths();
        toast("Saved as a new video");
        if (!over) go("photo", { id: made.id, media: 1, view: p.view === "hidden" ? "hidden" : "timeline", month: p.month });
      } catch (e) { fail(e); }
      saving = false;
      save.label = "Save";
      if (!over) draw();
    } });
    const now = () => (video?.currentTime ?? 0) * 1000;
    // a place on the bar: the ends' own middle is there
    const at = (ms) => { const r = matchMedia("(pointer: coarse)").matches ? 12 : 9; return `calc(${r}px + ${ms / film.duration} * (100% - ${2 * r}px))`; };
    function draw() {
      if (!film) return;
      left.value = from;
      right.value = to;
      // where both are at one place, the one that can go further is on top
      left.style.zIndex = from > film.duration / 2 ? 1 : 0;
      kept.style.left = at(from);
      kept.style.width = `calc(${(to - from) / film.duration} * (100% - ${matchMedia("(pointer: coarse)").matches ? 24 : 18}px))`;
      here.style.left = at(Math.min(film.duration, now()));
      time.textContent = `${clock(from)} – ${clock(to)}`;
      left.disabled = right.disabled = saving;
      save.disabled = saving || (from === 0 && to === film.duration);
    }
    const shows = () => { const on = video && !video.paused; toggle.ariaLabel = toggle.title = on ? "Pause" : "Play"; toggle.replaceChildren(icon(on ? "pause" : "play", 20)); };
    // the picture goes with the end that is moved
    const look = (ms) => { video?.pause(); if (video) video.currentTime = ms / 1000; draw(); };
    const runs = () => {
      cancelAnimationFrame(tick);
      if (over) return;
      if (video && !video.paused && now() >= to - 20) { video.pause(); video.currentTime = Math.max(from, to - 40) / 1000; }
      here.style.left = at(Math.min(film.duration, now()));
      if (video && !video.paused) tick = requestAnimationFrame(runs);
    };
    function controls() {
      left = end("Start");
      right = end("End");
      let way = 0; // a key's, for the next input
      left.addEventListener("keydown", (e) => { way = { ArrowRight: 1, ArrowUp: 1, PageUp: 1, ArrowLeft: -1, ArrowDown: -1, PageDown: -1 }[e.key] ?? 0; if (way) { e.preventDefault(); from = begins(film.starts, 0, from, to, way); look(from); } });
      left.addEventListener("input", (e) => { from = begins(film.starts, e.detail, from, to); look(from); });
      right.addEventListener("keydown", (e) => { const by = { ArrowRight: 100, ArrowUp: 100, PageUp: 1000, ArrowLeft: -100, ArrowDown: -100, PageDown: -1000 }[e.key]; if (by) { e.preventDefault(); ends(to + by); } });
      right.addEventListener("input", (e) => ends(e.detail));
      put(toggle, el("div", { className: "ph-trim" }, kept, here, left, right), time);
      draw();
    }
    const ends = (v) => { to = Math.min(film.duration, Math.max(from + Math.min(100, film.duration - from), v)); look(Math.max(from, to - 40)); };
    const keys = (e) => {
      if (e.key === " " && film && video && !e.target.closest?.("button, c-button, textarea")) { e.preventDefault(); toggle.click(); }
      else if (e.key === "Escape" && !e.defaultPrevented && !document.querySelector(".c-veil")) { e.preventDefault(); back(); }
    };
    document.addEventListener("keydown", keys);
    photoTrim.leave = () => { over = true; cancelAnimationFrame(tick); document.removeEventListener("keydown", keys); phonePages.removeEventListener("change", arrange); stop?.(); leftHidden(); };
    ready().then(() => {
      if (over) return;
      stop = playIn(stage, videoUrl(p.id), p.id, performance.now(), { id: p.id });
      video = stage.querySelector("video");
      if (!video) return;
      video.controls = false;
      video.addEventListener("click", () => film && toggle.click());
      for (const t of ["play", "pause"]) video.addEventListener(t, () => { shows(); if (film) runs(); });
      video.addEventListener("seeked", () => { if (film) runs(); });
      shows();
      return invoke("photos", { action: { do: "trim", id: p.id } }).then((f) => {
        if (over) return;
        film = f;
        to = film.duration;
        controls();
        runs();
      });
    }).catch((e) => { if (!over) { time.textContent = "This video can't be trimmed"; put(time); fail(e); } });
    // what else takes a video is in the editor
    const more = TABS.filter((t) => t.film).map((t) => iconButton(t.name, t.icon, () => go("photoEdit", { id: p.id, media: 1, view: p.view, month: p.month, from: p.from })));
    const page = el("div"), cancel = iconButton("Cancel", "x", back, { key: "Esc" });
    function arrange() {
      view = (phonePages.matches ? phoneView : deskView)({ stage, cancel, steps: more, save });
      page.className = `ph-edit ph-trims c-dark${view.phone ? " phone" : ""}`;
      page.replaceChildren(...view.nodes);
      put(...bar);
    }
    arrange();
    phonePages.addEventListener("change", arrange);
    return page;
  },
};
