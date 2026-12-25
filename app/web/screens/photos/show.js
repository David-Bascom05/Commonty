// An album's slideshow: its photos one after another, over the page
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { screenUrl, decoded } from "./photos.js";

const EVERY = 4000;

export function slideshow(ids) {
  let at = 0, timer = 0, playing = true;
  const stage = el("div", { className: "ph-show-stage" });
  const close = () => { clearTimeout(timer); document.removeEventListener("keydown", keys, true); box.remove(); };
  const draw = async () => {
    clearTimeout(timer);
    const want = at;
    const img = await decoded(screenUrl(ids[at]));
    if (!box.isConnected) return close();
    if (want !== at) return;
    if (img) stage.replaceChildren(img.isConnected ? img.cloneNode() : img);
    if (playing) timer = setTimeout(() => step(1), img ? EVERY : 0);
  };
  const step = (by) => { at = (at + by + ids.length) % ids.length; draw(); };
  let play = iconButton("Pause", "pause", () => toggle());
  const toggle = () => {
    playing = !playing;
    const next = iconButton(playing ? "Pause" : "Play", playing ? "pause" : "play", () => toggle());
    play.replaceWith(next);
    play = next;
    draw();
  };
  const bar = el("div", { className: "ph-show-bar" }, play, iconButton("Close", "x", close));
  const keys = (e) => {
    if (!box.isConnected) return close();
    const act = { Escape: close, ArrowRight: () => step(1), ArrowLeft: () => step(-1), " ": toggle }[e.key];
    if (act) { e.preventDefault(); e.stopPropagation(); act(); }
  };
  const box = el("div", { className: "ph-show", role: "dialog", ariaModal: "true", ariaLabel: "Slideshow" }, bar, stage);
  stage.addEventListener("click", (e) => step(e.clientX < innerWidth / 3 ? -1 : 1));
  (document.getElementById("view") ?? document.body).append(box);
  document.addEventListener("keydown", keys, true);
  box.querySelector("button")?.focus();
  draw();
}
