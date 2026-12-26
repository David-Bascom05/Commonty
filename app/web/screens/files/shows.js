// The viewers Files has of its own (kinds.js): each fills `stage` with the
// file `t`, throws or calls `cannot` when it cannot, and may return how it stops
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/code.js";
import { markdown } from "../../kit/markdown.js";
import { invoke } from "../../app.js";
import { play } from "../../shared/video/video.js";
import { languageOf } from "./kinds.js";
import { base, bytesOf, known, pictureOf } from "./store.js";

export async function picture(stage, t) {
  const src = pictureOf(await known(t));
  if (!src) throw new Error("not here");
  const img = el("img", { className: "fv-pic", src, alt: base(t.name) });
  await img.decode();
  stage.replaceChildren(img);
}

export async function video(stage, t, cannot) {
  const url = bytesOf(await known(t));
  if (!url) throw new Error("not here");
  const source = new MediaSource();
  const v = el("video", { className: "fv-video", controls: true, autoplay: true, playsInline: true, src: URL.createObjectURL(source) });
  stage.replaceChildren(v);
  return play(v, source, url, cannot);
}

// the file at `url` in the parts the app gives it in, while `go` says so
export async function fetched(url, go = () => true) {
  const parts = [];
  for (let at = 0, all = 1; go() && at < all;) {
    const r = await fetch(url, { headers: { Range: `bytes=${at}-` } });
    if (!r.ok) throw new Error("not here");
    const b = await r.arrayBuffer();
    if (!b.byteLength) throw new Error("not here");
    parts.push(b); at += b.byteLength;
    all = Number(r.headers.get("content-range")?.split("/")[1]) || at;
  }
  return parts;
}

// read a part at a time, then played: a song is a few megabytes
const SOUND = 300e6;
export async function audio(stage, asked, cannot) {
  const t = await known(asked), url = bytesOf(t);
  if (!url || t.size > SOUND) throw new Error("not here");
  let a = el("audio", { controls: true });
  stage.replaceChildren(a);
  let on = true;
  const stop = () => { on = false; a.onerror = null; a.pause(); if (a.src) URL.revokeObjectURL(a.src); a.removeAttribute("src"); };
  (async () => {
    const parts = await fetched(url, () => on);
    if (!on) return;
    // what it is first, then played: told to play at once, WebKit on Linux
    // loses the first two seconds, or says it cannot play it (2.52, 2026-12-26;
    // app/tauri/src/walk.rs, FileSound)
    a = el("audio", { controls: true, preload: "metadata", onerror: () => cannot(), src: URL.createObjectURL(new Blob(parts)) });
    a.addEventListener("loadedmetadata", () => { if (on) a.play().catch(() => {}); }, { once: true }); // stopped meanwhile, or not let play by itself: its own Play is there
    stage.replaceChildren(a);
  })().catch(() => { if (on) cannot(); });
  return stop;
}

export async function words({ name, namespace }) {
  const v = await invoke("open_thing", { name, namespace: namespace ?? null });
  if (v.text === null) throw new Error("not text");
  return v.text;
}
export const text = async (stage, t) => { stage.replaceChildren(el("div", { className: "fv-page plain", text: await words(t) })); };
export const code = async (stage, t) => { stage.replaceChildren(el("c-code", { className: "fv-page", text: await words(t), language: languageOf(t.name) })); };
export const markdownText = async (stage, t) => { stage.replaceChildren(el("article", { className: "fv-page md" }, markdown(await words(t)))); };
